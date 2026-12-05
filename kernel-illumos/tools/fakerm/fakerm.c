/*
 * SPDX-FileCopyrightText: Copyright 2026 Edgecast Cloud LLC.
 * SPDX-License-Identifier: MIT
 *
 * Permission is hereby granted, free of charge, to any person obtaining a
 * copy of this software and associated documentation files (the "Software"),
 * to deal in the Software without restriction, including without limitation
 * the rights to use, copy, modify, merge, publish, distribute, sublicense,
 * and/or sell copies of the Software, and to permit persons to whom the
 * Software is furnished to do so, subject to the following conditions:
 *
 * The above copyright notice and this permission notice shall be included in
 * all copies or substantial portions of the Software.
 *
 * THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
 * IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
 * FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL
 * THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
 * LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
 * FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
 * DEALINGS IN THE SOFTWARE.
 */

/*
 * A stand-in for the driver, preloaded into nvsmi and uvmtest by their
 * tests.  It decodes ioctl commands the way nvidia_ioctl() and uvm_ioctl()
 * do and answers the calls the tools make.  FAKERM_MODE selects what the answers look like.
 */

#include <sys/types.h>
#include <sys/ioccom.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "nvtypes.h"
#include "nvmisc.h"
#include "nvstatus.h"
#include "nvos.h"
#include "nv-ioctl.h"
#include "nv_escape.h"
#include "class/cl0000.h"
#include "class/cl0080.h"
#include "class/cl2080.h"
#include "ctrl/ctrl0000/ctrl0000gpu.h"
#include "ctrl/ctrl2080/ctrl2080fb.h"
#include "ctrl/ctrl2080/ctrl2080gpu.h"
#include "ctrl/ctrl2080/ctrl2080gpumon.h"
#include "ctrl/ctrl2080/ctrl2080perf.h"
#include "ctrl/ctrl2080/ctrl2080thermal.h"
#include "uvm_linux_ioctl.h"
#include "uvm_ioctl.h"
#include "uvm_test_ioctl.h"

#define CTL_PATH    "/dev/nvidiactl"
#define GPU_PATH    "/dev/nvidia0"
#define UVM_PATH    "/dev/nvidia-uvm"
#define GPU_ID      0x100U
#define H_CLIENT    0xc1d00001U
#define H_DEVICE    0xcaf00001U
#define H_SUBDEVICE 0xcaf00002U
#define OTHER_PID   4242U

static int ctl_fds[16];
static int client_fd = -1, hold_fd = -1;
static int have_client, have_device, have_subdevice;
static int uvm_fd = -1, uvm_initialized, uvm_registered;
static const NvU8 gpu_uuid[NV_UUID_LEN] = {
    'G', 'P', 'U', '-', 'f', 'a', 'k', 'e', '-', 'u', 'u', 'i', 'd', '-', '0', '1'
};

static int
mode_is(const char *want)
{
    const char *mode = getenv("FAKERM_MODE");

    return (mode != NULL && strcmp(mode, want) == 0);
}

static int
is_ctl(int fd)
{
    for (size_t i = 0; i < sizeof (ctl_fds) / sizeof (ctl_fds[0]); i++)
    {
        if (ctl_fds[i] == fd + 1)
            return (1);
    }
    return (0);
}

static int
fake_open(const char *path)
{
    int fd;

    /* Like nv_is_gpu_accessible(), RM wants the GPU node open. */
    if (strcmp(path, GPU_PATH) == 0)
    {
        if (mode_is("startfail"))
        {
            errno = EIO;
            return (-1);
        }
        hold_fd = dup(STDERR_FILENO);
        return (hold_fd);
    }

    if (strcmp(path, UVM_PATH) == 0)
    {
        uvm_fd = dup(STDERR_FILENO);
        return (uvm_fd);
    }

    if (strcmp(path, CTL_PATH) != 0)
        return (-2);

    fd = dup(STDERR_FILENO);
    for (size_t i = 0; fd >= 0 && i < sizeof (ctl_fds) / sizeof (ctl_fds[0]); i++)
    {
        if (ctl_fds[i] == 0 || ctl_fds[i] == fd + 1)
        {
            ctl_fds[i] = fd + 1;
            break;
        }
    }
    return (fd);
}

int
open(const char *path, int flags, ...)
{
    int (*real)(const char *, int, ...) = dlsym(RTLD_NEXT, "open");
    int fd = fake_open(path);
    mode_t perm;
    va_list ap;

    if (fd != -2)
        return (fd);
    va_start(ap, flags);
    perm = va_arg(ap, mode_t);
    va_end(ap);
    return (real(path, flags, perm));
}

static void
version(nv_ioctl_rm_api_version_t *v, int *err)
{
    v->reply = NV_RM_API_VERSION_REPLY_RECOGNIZED;
    if (mode_is("badversion"))
    {
        (void) strcpy(v->versionString, "999.99");
        *err = EINVAL;
    }
    else if (v->cmd != NV_RM_API_VERSION_CMD_STRICT ||
        strcmp(v->versionString, FAKERM_VERSION) != 0)
    {
        (void) strcpy(v->versionString, FAKERM_VERSION);
        *err = EINVAL;
    }
}

static void
alloc(int fd, NVOS21_PARAMETERS *a)
{
    a->status = NV_ERR_INVALID_ARGUMENT;

    switch (a->hClass)
    {
        case NV01_ROOT_CLIENT:
            if (have_client || a->hRoot != 0 || a->hObjectNew != 0 ||
                a->paramsSize != sizeof (NvHandle))
                return;
            *(NvHandle *)a->pAllocParms = H_CLIENT;
            a->hObjectNew = H_CLIENT;
            client_fd = fd;
            have_client = 1;
            break;
        case NV01_DEVICE_0:
            if (!have_client || have_device || fd != client_fd ||
                a->hRoot != H_CLIENT || a->hObjectParent != H_CLIENT ||
                a->paramsSize != sizeof (NV0080_ALLOC_PARAMETERS) ||
                ((NV0080_ALLOC_PARAMETERS *)a->pAllocParms)->deviceId != 0)
                return;
            if (hold_fd == -1)
            {
                a->status = NV_ERR_INSUFFICIENT_PERMISSIONS;
                return;
            }
            a->hObjectNew = H_DEVICE;
            have_device = 1;
            break;
        case NV20_SUBDEVICE_0:
            if (!have_device || have_subdevice || a->hRoot != H_CLIENT ||
                a->hObjectParent != H_DEVICE ||
                a->paramsSize != sizeof (NV2080_ALLOC_PARAMETERS) ||
                ((NV2080_ALLOC_PARAMETERS *)a->pAllocParms)->subDeviceId != 0)
                return;
            a->hObjectNew = H_SUBDEVICE;
            have_subdevice = 1;
            break;
        default:
            return;
    }
    a->status = NV_OK;
}

static void
rm_free(NVOS00_PARAMETERS *f)
{
    f->status = NV_ERR_OBJECT_NOT_FOUND;

    if (f->hRoot != H_CLIENT)
        return;
    if (f->hObjectOld == H_SUBDEVICE && have_subdevice)
        have_subdevice = 0;
    else if (f->hObjectOld == H_DEVICE && have_device && !have_subdevice)
        have_device = 0;
    else if (f->hObjectOld == H_CLIENT && have_client && !have_device)
        have_client = 0;
    else
        return;
    f->status = NV_OK;
}

#define PARAMS(type, p)                                 \
    type *p = (type *)c->params;                        \
    if (c->paramsSize != sizeof (type))                 \
    {                                                   \
        c->status = NV_ERR_INVALID_PARAM_STRUCT;        \
        return;                                         \
    }

static void
control_client(NVOS54_PARAMETERS *c)
{
    switch (c->cmd)
    {
        case NV0000_CTRL_CMD_GPU_GET_PROBED_IDS:
        {
            PARAMS(NV0000_CTRL_GPU_GET_PROBED_IDS_PARAMS, p);
            (void) memset(p, 0xff, sizeof (*p));
            if (!mode_is("nogpu"))
                p->gpuIds[0] = GPU_ID;
            break;
        }
        case NV0000_CTRL_CMD_GPU_GET_PCI_INFO:
        {
            PARAMS(NV0000_CTRL_GPU_GET_PCI_INFO_PARAMS, p);
            if (p->gpuId != GPU_ID)
            {
                c->status = NV_ERR_INVALID_ARGUMENT;
                return;
            }
            p->domain = 0;
            p->bus = 1;
            p->slot = 0;
            break;
        }
        case NV0000_CTRL_CMD_GPU_GET_ID_INFO_V2:
        {
            PARAMS(NV0000_CTRL_GPU_GET_ID_INFO_V2_PARAMS, p);
            if (p->gpuId != GPU_ID || hold_fd == -1)
            {
                c->status = NV_ERR_INVALID_ARGUMENT;
                return;
            }
            p->deviceInstance = 0;
            p->subDeviceInstance = 0;
            break;
        }
        case NV0000_CTRL_CMD_GPU_GET_UUID_FROM_GPU_ID:
        {
            PARAMS(NV0000_CTRL_GPU_GET_UUID_FROM_GPU_ID_PARAMS, p);
            if (p->gpuId != GPU_ID || p->flags !=
                (DRF_DEF(0000_CTRL_CMD, _GPU_GET_UUID_FROM_GPU_ID_FLAGS,
                _FORMAT, _BINARY) |
                DRF_DEF(0000_CTRL_CMD, _GPU_GET_UUID_FROM_GPU_ID_FLAGS,
                _TYPE, _SHA1)))
            {
                c->status = NV_ERR_INVALID_ARGUMENT;
                return;
            }
            (void) memcpy(p->gpuUuid, gpu_uuid, sizeof (gpu_uuid));
            p->uuidStrLen = mode_is("baduuid") ? 0xffffffffU :
                sizeof (gpu_uuid);
            break;
        }
        default:
            c->status = NV_ERR_NOT_SUPPORTED;
            return;
    }
    c->status = NV_OK;
}

static void
control_subdevice(NVOS54_PARAMETERS *c)
{
    int hostile = mode_is("hostile");
    int soc = mode_is("soc");

    switch (c->cmd)
    {
        case NV2080_CTRL_CMD_GPU_GET_NAME_STRING:
        {
            PARAMS(NV2080_CTRL_GPU_GET_NAME_STRING_PARAMS, p);
            if (hostile)
                (void) memset(p->gpuNameString.ascii, 0x1b,
                    sizeof (p->gpuNameString.ascii));
            else
                (void) strcpy((char *)p->gpuNameString.ascii, "NVIDIA Fake");
            break;
        }
        case NV2080_CTRL_CMD_FB_GET_INFO_V2:
        {
            PARAMS(NV2080_CTRL_FB_GET_INFO_V2_PARAMS, p);
            if (p->fbInfoListSize == 0 ||
                p->fbInfoListSize > NV2080_CTRL_FB_INFO_MAX_LIST_SIZE)
            {
                c->status = NV_ERR_INVALID_ARGUMENT;
                return;
            }
            for (NvU32 i = 0; i < p->fbInfoListSize; i++)
            {
                switch (p->fbInfoList[i].index)
                {
                    case NV2080_CTRL_FB_INFO_INDEX_IS_ZERO_FB:
                        p->fbInfoList[i].data = soc;
                        break;
                    case NV2080_CTRL_FB_INFO_INDEX_TOTAL_RAM_SIZE:
                        p->fbInfoList[i].data = 8192 * 1024;
                        break;
                    case NV2080_CTRL_FB_INFO_INDEX_HEAP_SIZE:
                        p->fbInfoList[i].data = 8000 * 1024;
                        break;
                    case NV2080_CTRL_FB_INFO_INDEX_HEAP_FREE:
                        p->fbInfoList[i].data = 7000 * 1024;
                        if (hostile)
                            p->fbInfoList[i].index++;
                        break;
                    default:
                        c->status = NV_ERR_INVALID_ARGUMENT;
                        return;
                }
            }
            break;
        }
        case NV2080_CTRL_CMD_THERMAL_SYSTEM_EXECUTE_V2:
        {
            PARAMS(NV2080_CTRL_THERMAL_SYSTEM_EXECUTE_V2_PARAMS, p);
            if (soc)
            {
                c->status = NV_ERR_NOT_SUPPORTED;
                return;
            }
            if (p->clientAPIVersion != THERMAL_SYSTEM_API_VER ||
                p->clientAPIRevision != THERMAL_SYSTEM_API_REV ||
                p->clientInstructionSizeOf != sizeof (p->instructionList[0]) ||
                p->instructionListSize != 2 ||
                p->instructionList[0].opcode !=
                NV2080_CTRL_THERMAL_SYSTEM_GET_INFO_SENSORS_AVAILABLE_OPCODE ||
                p->instructionList[1].opcode !=
                NV2080_CTRL_THERMAL_SYSTEM_GET_STATUS_SENSOR_READING_OPCODE)
            {
                c->status = NV_ERR_INVALID_ARGUMENT;
                return;
            }
            p->instructionList[0].executed = 1;
            p->instructionList[0].result = NV_OK;
            p->instructionList[0].operands.getInfoSensorsAvailable
                .availableSensors = 1;
            p->instructionList[1].executed = 1;
            p->instructionList[1].result = NV_OK;
            p->instructionList[1].operands.getStatusSensorReading.value =
                hostile ? 100000 : 45;
            p->successfulInstructions = 2;
            break;
        }
        case NV2080_CTRL_CMD_PERF_GET_GPUMON_PERFMON_UTIL_SAMPLES_V2:
        {
            PARAMS(NV2080_CTRL_PERF_GET_GPUMON_PERFMON_UTIL_SAMPLES_V2_PARAMS, p);
            if (soc)
            {
                c->status = NV_ERR_NOT_SUPPORTED;
                return;
            }
            if (p->type != NV2080_CTRL_GPUMON_SAMPLE_TYPE_PERFMON_UTIL ||
                p->bufSize != NV2080_CTRL_PERF_GPUMON_PERFMON_UTIL_BUFFER_SIZE)
            {
                c->status = NV_ERR_INVALID_ARGUMENT;
                return;
            }
            p->count = hostile ? 0xffffffffU : 2;
            p->tracker = hostile ? 0xffffffffU : 2;
            p->samples[0].base.timeStamp = 1000;
            p->samples[0].gr.util = 9900;
            p->samples[1].base.timeStamp = 2000;
            p->samples[1].gr.util = hostile ? 0xffffffffU : 1234;
            p->samples[1].fb.util = 567;
            break;
        }
        case NV2080_CTRL_CMD_GPU_GET_PIDS:
        {
            PARAMS(NV2080_CTRL_GPU_GET_PIDS_PARAMS, p);
            if (p->idType != NV2080_CTRL_GPU_GET_PIDS_ID_TYPE_CLASS ||
                p->id != NV20_SUBDEVICE_0)
            {
                c->status = NV_ERR_INVALID_ARGUMENT;
                return;
            }
            p->pidTbl[0] = (NvU32)getpid();
            p->pidTbl[1] = OTHER_PID;
            p->pidTblCount = hostile ? 0xffffffffU : 2;
            break;
        }
        case NV2080_CTRL_CMD_GPU_GET_PID_INFO:
        {
            PARAMS(NV2080_CTRL_GPU_GET_PID_INFO_PARAMS, p);
            if (p->pidInfoListCount == 0 ||
                p->pidInfoListCount > NV2080_CTRL_GPU_GET_PID_INFO_MAX_COUNT)
            {
                c->status = NV_ERR_INVALID_ARGUMENT;
                return;
            }
            for (NvU32 i = 0; i < p->pidInfoListCount; i++)
            {
                p->pidInfoList[i].result = NV_OK;
                p->pidInfoList[i].data.vidMemUsage.memPrivate =
                    (p->pidInfoList[i].pid == OTHER_PID) ? 512ULL << 20 : 0;
            }
            break;
        }
        default:
            c->status = NV_ERR_NOT_SUPPORTED;
            return;
    }
    c->status = NV_OK;
}

static void
control(int fd, NVOS54_PARAMETERS *c)
{
    c->status = NV_ERR_INVALID_OBJECT_HANDLE;

    if (!have_client || fd != client_fd || c->hClient != H_CLIENT)
        return;
    if (c->hObject == H_CLIENT)
        control_client(c);
    else if (c->hObject == H_SUBDEVICE && have_subdevice)
        control_subdevice(c);
}

#define UVM_SIMPLE(test)                                \
    case test:                                          \
        ((test##_PARAMS *)arg)->rmStatus = status;      \
        break

#define UVM_WITH_UUID(test, p)                          \
    test##_PARAMS *p = arg;                             \
    p->rmStatus = (memcmp(p->gpu_uuid.uuid, gpu_uuid,   \
        sizeof (gpu_uuid)) == 0) ? status : NV_ERR_INVALID_DEVICE

/* UVM commands are plain numbers and carry no size. */
static int
uvm_ioctl(unsigned int cmd, void *arg)
{
    /* What __UVM_ROUTE_CMD_STACK() returns before the VA space exists. */
    NV_STATUS status = uvm_registered ? NV_OK : NV_ERR_ILLEGAL_ACTION;

    switch (cmd)
    {
        case UVM_INITIALIZE:
        {
            UVM_INITIALIZE_PARAMS *p = arg;

            p->rmStatus = (p->flags == 0) ? NV_OK : NV_ERR_INVALID_ARGUMENT;
            uvm_initialized = (p->rmStatus == NV_OK);
            return (0);
        }
        case UVM_REGISTER_GPU:
        {
            UVM_REGISTER_GPU_PARAMS *p = arg;

            if (!uvm_initialized)
                p->rmStatus = NV_ERR_ILLEGAL_ACTION;
            else if (memcmp(p->gpu_uuid.uuid, gpu_uuid, sizeof (gpu_uuid)) != 0)
                p->rmStatus = NV_ERR_GPU_UUID_NOT_FOUND;
            else if (hold_fd == -1)
                p->rmStatus = NV_ERR_INSUFFICIENT_PERMISSIONS;
            else if (p->rmCtrlFd != client_fd || p->hClient != H_CLIENT ||
                p->hSmcPartRef != 0)
                p->rmStatus = NV_ERR_INVALID_ARGUMENT;
            else
                p->rmStatus = NV_OK;
            uvm_registered = (p->rmStatus == NV_OK);
            return (0);
        }
        case UVM_UNREGISTER_GPU:
        {
            UVM_UNREGISTER_GPU_PARAMS *p = arg;

            p->rmStatus = uvm_registered ? NV_OK : NV_ERR_INVALID_DEVICE;
            uvm_registered = 0;
            return (0);
        }
    }

    /* uvm_test_ioctl() without uvm_enable_builtin_tests. */
    if (mode_is("uvmdisabled"))
    {
        errno = ENOSYS;
        return (-1);
    }

    switch (cmd)
    {
        case UVM_TEST_GET_GPU_REF_COUNT:
        {
            UVM_WITH_UUID(UVM_TEST_GET_GPU_REF_COUNT, p);
            p->ref_count = 1;
            break;
        }
        case UVM_TEST_PMM_QUERY:
        {
            UVM_WITH_UUID(UVM_TEST_PMM_QUERY, p);
            p->value = (p->key == UVM_TEST_CHUNK_SIZE_GET_USER_SIZE) ?
                0x211000 : 0;
            break;
        }
        case UVM_TEST_PMM_QUERY_PMA_STATS:
        {
            UVM_WITH_UUID(UVM_TEST_PMM_QUERY_PMA_STATS, p);
            break;
        }
        case UVM_TEST_GET_GPU_TIME:
        {
            UVM_WITH_UUID(UVM_TEST_GET_GPU_TIME, p);
            p->timestamp_ns = 123456789;
            break;
        }
        case UVM_TEST_CE_SANITY:
            ((UVM_TEST_CE_SANITY_PARAMS *)arg)->rmStatus =
                mode_is("uvmfail") ? NV_ERR_INVALID_STATE : status;
            break;
        case UVM_TEST_MEM_SANITY:
            ((UVM_TEST_MEM_SANITY_PARAMS *)arg)->rmStatus =
                mode_is("uvmunsupported") ? NV_ERR_NOT_SUPPORTED : status;
            break;
        UVM_SIMPLE(UVM_TEST_RNG_SANITY);
        UVM_SIMPLE(UVM_TEST_RB_TREE_DIRECTED);
        UVM_SIMPLE(UVM_TEST_RANGE_TREE_DIRECTED);
        UVM_SIMPLE(UVM_TEST_RANGE_ALLOCATOR_SANITY);
        UVM_SIMPLE(UVM_TEST_PERF_UTILS_SANITY);
        UVM_SIMPLE(UVM_TEST_KVMALLOC);
        UVM_SIMPLE(UVM_TEST_PAGE_TREE);
        UVM_SIMPLE(UVM_TEST_RM_MEM_SANITY);
        UVM_SIMPLE(UVM_TEST_HOST_SANITY);
        UVM_SIMPLE(UVM_TEST_TRACKER_SANITY);
        UVM_SIMPLE(UVM_TEST_PUSH_SANITY);
        default:
            errno = EINVAL;
            return (-1);
    }
    return (0);
}

int
ioctl(int fd, int request, ...)
{
    uint32_t cmd = (uint32_t)request;
    size_t size = (cmd >> 16) & 0x3fffU;
    size_t want;
    void *arg;
    va_list ap;
    int err = 0;

    va_start(ap, request);
    arg = va_arg(ap, void *);
    va_end(ap);

    if (fd == uvm_fd)
    {
        if (uvm_ioctl(cmd, arg) != 0)
            return (-1);
        return (0);
    }

    if (!is_ctl(fd) || ((cmd >> 8) & 0xffU) != NV_IOCTL_MAGIC ||
        (cmd & 0xc0000000U) != 0xc0000000U)
    {
        errno = ENOTTY;
        return (-1);
    }

    switch (cmd & 0xffU)
    {
        case NV_ESC_CHECK_VERSION_STR:
            want = sizeof (nv_ioctl_rm_api_version_t);
            break;
        case NV_ESC_IOCTL_XFER_CMD:
            want = sizeof (nv_ioctl_xfer_t);
            break;
        case NV_ESC_STATUS_CODE:
            want = sizeof (nv_ioctl_status_code_t);
            break;
        case NV_ESC_RM_ALLOC:
            want = sizeof (NVOS21_PARAMETERS);
            break;
        case NV_ESC_RM_FREE:
            want = sizeof (NVOS00_PARAMETERS);
            break;
        case NV_ESC_RM_CONTROL:
            want = sizeof (NVOS54_PARAMETERS);
            break;
        default:
            want = 0;
            break;
    }
    if (want == 0 || size != want)
    {
        errno = EINVAL;
        return (-1);
    }

    switch (cmd & 0xffU)
    {
        case NV_ESC_CHECK_VERSION_STR:
            version(arg, &err);
            break;
        case NV_ESC_IOCTL_XFER_CMD:
        {
            nv_ioctl_xfer_t *x = arg;
            nv_ioctl_card_info_t *ci = (nv_ioctl_card_info_t *)x->ptr;

            if (x->cmd != NV_ESC_CARD_INFO || x->size == 0 ||
                x->size % sizeof (*ci) != 0)
            {
                err = EINVAL;
                break;
            }
            (void) memset(ci, 0, x->size);
            ci[0].valid = NV_TRUE;
            ci[0].gpu_id = GPU_ID;
            ci[0].minor_number = mode_is("badminor") ? 0xffffffffU : 0;
            break;
        }
        case NV_ESC_STATUS_CODE:
            ((nv_ioctl_status_code_t *)arg)->status = NV_ERR_GPU_IS_LOST;
            break;
        case NV_ESC_RM_ALLOC:
            alloc(fd, arg);
            break;
        case NV_ESC_RM_FREE:
            rm_free(arg);
            break;
        case NV_ESC_RM_CONTROL:
            control(fd, arg);
            break;
    }

    if (err != 0)
    {
        errno = err;
        return (-1);
    }
    return (0);
}

static void __attribute__((destructor))
report(void)
{
    (void) fprintf(stderr, "fakerm: %s\n",
        (have_client || have_device || have_subdevice || uvm_registered) ?
        "objects leaked" : "no objects left");
}

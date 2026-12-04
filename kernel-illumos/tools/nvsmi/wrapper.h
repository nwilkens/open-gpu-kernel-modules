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

#include <sys/types.h>
#include <sys/ioccom.h>

#include "nvtypes.h"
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

/*
 * _IOWR() and the buffer size use sizeof, which bindgen cannot evaluate in a
 * macro, so the compiler evaluates them here.
 */
enum nvsmi_ioc {
    NVSMI_IOC_CHECK_VERSION_STR = _IOWR(NV_IOCTL_MAGIC,
        NV_ESC_CHECK_VERSION_STR, nv_ioctl_rm_api_version_t),
    NVSMI_IOC_XFER = _IOWR(NV_IOCTL_MAGIC,
        NV_ESC_IOCTL_XFER_CMD, nv_ioctl_xfer_t),
    NVSMI_IOC_STATUS_CODE = _IOWR(NV_IOCTL_MAGIC,
        NV_ESC_STATUS_CODE, nv_ioctl_status_code_t),
    NVSMI_IOC_RM_ALLOC = _IOWR(NV_IOCTL_MAGIC,
        NV_ESC_RM_ALLOC, NVOS21_PARAMETERS),
    NVSMI_IOC_RM_FREE = _IOWR(NV_IOCTL_MAGIC,
        NV_ESC_RM_FREE, NVOS00_PARAMETERS),
    NVSMI_IOC_RM_CONTROL = _IOWR(NV_IOCTL_MAGIC,
        NV_ESC_RM_CONTROL, NVOS54_PARAMETERS)
};

enum nvsmi_size {
    NVSMI_PERFMON_UTIL_BUFFER_SIZE =
        NV2080_CTRL_PERF_GPUMON_PERFMON_UTIL_BUFFER_SIZE
};

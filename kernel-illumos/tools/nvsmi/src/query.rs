// SPDX-FileCopyrightText: Copyright 2026 Edgecast Cloud LLC.
// SPDX-License-Identifier: MIT
//
// Permission is hereby granted, free of charge, to any person obtaining a
// copy of this software and associated documentation files (the "Software"),
// to deal in the Software without restriction, including without limitation
// the rights to use, copy, modify, merge, publish, distribute, sublicense,
// and/or sell copies of the Software, and to permit persons to whom the
// Software is furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in
// all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL
// THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
// FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
// DEALINGS IN THE SOFTWARE.

//! The individual queries.  Everything the driver returns is validated
//! before it is used as a count or an index.

use crate::cmd;
use crate::rm::{c_text, Object, Rm, RmError};
use crate::status::{Status, NV_ERR_NOT_SUPPORTED, NV_OK};
use crate::sys;

pub struct Probed {
    pub ids: Vec<u32>,
    pub excluded: Vec<u32>,
}

pub fn probed_ids(rm: &Rm) -> Result<Probed, RmError> {
    let mut p: sys::NV0000_CTRL_GPU_GET_PROBED_IDS_PARAMS = sys::zeroed();
    rm.control(rm.client(), cmd!(NV0000_CTRL_CMD_GPU_GET_PROBED_IDS), &mut p)?;
    let valid = |ids: &[u32]| -> Vec<u32> {
        ids.iter()
            .copied()
            .take_while(|id| *id != sys::NV0000_CTRL_GPU_INVALID_ID)
            .collect()
    };
    Ok(Probed {
        ids: valid(&p.gpuIds),
        excluded: valid(&p.excludedGpuIds),
    })
}

#[derive(Clone, Copy)]
pub struct PciAddr {
    pub domain: u32,
    pub bus: u8,
    pub slot: u8,
}

pub fn pci_addr(rm: &Rm, gpu_id: u32) -> Result<PciAddr, RmError> {
    let mut p: sys::NV0000_CTRL_GPU_GET_PCI_INFO_PARAMS = sys::zeroed();
    p.gpuId = gpu_id;
    rm.control(rm.client(), cmd!(NV0000_CTRL_CMD_GPU_GET_PCI_INFO), &mut p)?;
    let bus = u8::try_from(p.bus).map_err(|_| RmError::Invalid("PCI bus"))?;
    let slot = u8::try_from(p.slot).map_err(|_| RmError::Invalid("PCI slot"))?;
    Ok(PciAddr {
        domain: p.domain,
        bus,
        slot,
    })
}

pub struct IdInfo {
    pub device_instance: u32,
    pub subdevice_instance: u32,
}

pub fn id_info(rm: &Rm, gpu_id: u32) -> Result<IdInfo, RmError> {
    let mut p: sys::NV0000_CTRL_GPU_GET_ID_INFO_V2_PARAMS = sys::zeroed();
    p.gpuId = gpu_id;
    rm.control(
        rm.client(),
        cmd!(NV0000_CTRL_CMD_GPU_GET_ID_INFO_V2),
        &mut p,
    )?;
    Ok(IdInfo {
        device_instance: p.deviceInstance,
        subdevice_instance: p.subDeviceInstance,
    })
}

pub fn name(subdev: &Object) -> Result<String, RmError> {
    let mut p: sys::NV2080_CTRL_GPU_GET_NAME_STRING_PARAMS = sys::zeroed();
    subdev.control(cmd!(NV2080_CTRL_CMD_GPU_GET_NAME_STRING), &mut p)?;
    Ok(c_text(p.gpuNameString.ascii))
}

fn fb_info<const N: usize>(subdev: &Object, indices: [u32; N]) -> Result<[u32; N], RmError> {
    let mut p: sys::NV2080_CTRL_FB_GET_INFO_V2_PARAMS = sys::zeroed();
    const { assert!(N <= sys::NV2080_CTRL_FB_INFO_MAX_LIST_SIZE as usize) };
    p.fbInfoListSize = N as u32;
    for (entry, index) in p.fbInfoList.iter_mut().zip(indices) {
        entry.index = index;
    }
    subdev.control(cmd!(NV2080_CTRL_CMD_FB_GET_INFO_V2), &mut p)?;
    let mut data = [0; N];
    for ((entry, index), out) in p.fbInfoList.iter().zip(indices).zip(&mut data) {
        if entry.index != index {
            return Err(RmError::Invalid("FB info index"));
        }
        *out = entry.data;
    }
    Ok(data)
}

pub struct Memory {
    pub total_kb: u64,
    pub used_kb: u64,
}

/// Returns None for a GPU with no framebuffer of its own.  The heap indices
/// are not queried on such a GPU.
pub fn memory(subdev: &Object) -> Result<Option<Memory>, RmError> {
    let [zero_fb] = fb_info(subdev, [sys::NV2080_CTRL_FB_INFO_INDEX_IS_ZERO_FB])?;
    if zero_fb != 0 {
        return Ok(None);
    }
    let [total, heap, free] = fb_info(
        subdev,
        [
            sys::NV2080_CTRL_FB_INFO_INDEX_TOTAL_RAM_SIZE,
            sys::NV2080_CTRL_FB_INFO_INDEX_HEAP_SIZE,
            sys::NV2080_CTRL_FB_INFO_INDEX_HEAP_FREE,
        ],
    )?;
    if free > heap.min(total) {
        return Err(RmError::Invalid("FB sizes"));
    }
    Ok(Some(Memory {
        total_kb: total.into(),
        used_kb: (total - free).into(),
    }))
}

pub fn temperature(subdev: &Object) -> Result<i32, RmError> {
    let mut p: sys::NV2080_CTRL_THERMAL_SYSTEM_EXECUTE_V2_PARAMS = sys::zeroed();
    p.clientAPIVersion = sys::THERMAL_SYSTEM_API_VER;
    p.clientAPIRevision = sys::THERMAL_SYSTEM_API_REV;
    p.clientInstructionSizeOf = size_of::<sys::NV2080_CTRL_THERMAL_SYSTEM_INSTRUCTION>() as u32;
    p.executeFlags = sys::NV2080_CTRL_THERMAL_SYSTEM_EXECUTE_FLAGS_IGNORE_FAIL;
    p.instructionListSize = 2;
    p.instructionList[0].opcode = sys::NV2080_CTRL_THERMAL_SYSTEM_GET_INFO_SENSORS_AVAILABLE_OPCODE;
    p.instructionList[1].opcode = sys::NV2080_CTRL_THERMAL_SYSTEM_GET_STATUS_SENSOR_READING_OPCODE;
    p.instructionList[1].operands.getStatusSensorReading.sensorIndex = 0;
    subdev.control(cmd!(NV2080_CTRL_CMD_THERMAL_SYSTEM_EXECUTE_V2), &mut p)?;

    let [count, reading, ..] = &p.instructionList;
    if count.executed != 0 && count.result == NV_OK && sys::sensors_available(&count.operands) == 0
    {
        return Err(RmError::Status(Status(NV_ERR_NOT_SUPPORTED)));
    }
    if reading.executed == 0 {
        return Err(RmError::Status(Status(NV_ERR_NOT_SUPPORTED)));
    }
    if reading.result != NV_OK {
        return Err(RmError::Status(Status(reading.result)));
    }
    let value = sys::sensor_reading(&reading.operands);
    if !(-273..=1000).contains(&value) {
        return Err(RmError::Invalid("temperature"));
    }
    Ok(value)
}

/// Percentages, from the newest sample in the driver's ring buffer.
pub struct Utilisation {
    pub gpu: u32,
    pub memory: u32,
}

pub fn utilisation(subdev: &Object) -> Result<Option<Utilisation>, RmError> {
    let mut p: Box<sys::NV2080_CTRL_PERF_GET_GPUMON_PERFMON_UTIL_SAMPLES_V2_PARAMS> =
        Box::new(sys::zeroed());
    p.type_ = sys::NV2080_CTRL_GPUMON_SAMPLE_TYPE_PERFMON_UTIL as u8;
    p.bufSize = sys::NVSMI_PERFMON_UTIL_BUFFER_SIZE as u32;
    subdev.control(
        cmd!(NV2080_CTRL_CMD_PERF_GET_GPUMON_PERFMON_UTIL_SAMPLES_V2),
        &mut *p,
    )?;

    // The count and tracker fields are not trusted; the whole fixed-size
    // buffer is scanned and unused entries have a zero timestamp.
    let Some(newest) = p
        .samples
        .iter()
        .filter(|s| s.base.timeStamp != 0)
        .max_by_key(|s| s.base.timeStamp)
    else {
        return Ok(None);
    };
    // The driver reports hundredths of a percent.
    if newest.gr.util > 10000 || newest.fb.util > 10000 {
        return Err(RmError::Invalid("utilisation"));
    }
    Ok(Some(Utilisation {
        gpu: newest.gr.util / 100,
        memory: newest.fb.util / 100,
    }))
}

pub struct Process {
    pub pid: u32,
    pub memory_bytes: Result<u64, RmError>,
}

/// Processes that hold a subdevice of this GPU, with the memory RM accounts
/// to each.
pub fn processes(subdev: &Object) -> Result<Vec<Process>, RmError> {
    let mut pids: Box<sys::NV2080_CTRL_GPU_GET_PIDS_PARAMS> = Box::new(sys::zeroed());
    pids.idType = sys::NV2080_CTRL_GPU_GET_PIDS_ID_TYPE_CLASS;
    pids.id = sys::NV20_SUBDEVICE_0;
    subdev.control(cmd!(NV2080_CTRL_CMD_GPU_GET_PIDS), &mut *pids)?;
    let pids = usize::try_from(pids.pidTblCount)
        .ok()
        .and_then(|count| pids.pidTbl.get(..count))
        .ok_or(RmError::Invalid("PID count"))?;

    let mut out = Vec::with_capacity(pids.len());
    let mut info: Box<sys::NV2080_CTRL_GPU_GET_PID_INFO_PARAMS> = Box::new(sys::zeroed());
    for chunk in pids.chunks(info.pidInfoList.len()) {
        *info = sys::zeroed();
        info.pidInfoListCount = chunk.len() as u32;
        for (entry, pid) in info.pidInfoList.iter_mut().zip(chunk) {
            entry.pid = *pid;
            entry.index = sys::NV2080_CTRL_GPU_PID_INFO_INDEX_VIDEO_MEMORY_USAGE;
        }
        let result = subdev.control(cmd!(NV2080_CTRL_CMD_GPU_GET_PID_INFO), &mut *info);
        for (entry, pid) in info.pidInfoList.iter().zip(chunk) {
            let memory_bytes = match result {
                Err(e) => Err(e),
                Ok(()) if entry.pid != *pid => Err(RmError::Invalid("PID info")),
                Ok(()) if entry.result != NV_OK => Err(RmError::Status(Status(entry.result))),
                Ok(()) => {
                    let usage = sys::vid_mem_usage(&entry.data);
                    usage
                        .memPrivate
                        .checked_add(usage.memSharedOwned)
                        .ok_or(RmError::Invalid("memory usage"))
                }
            };
            out.push(Process {
                pid: *pid,
                memory_bytes,
            });
        }
    }
    Ok(out)
}

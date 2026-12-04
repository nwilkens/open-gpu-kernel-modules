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

//! nvsmi: query NVIDIA GPUs through the RM control interface of the NVIDIA
//! open kernel driver on illumos.

mod ffi;
mod query;
mod rm;
mod status;
mod sys;

use std::process::ExitCode;

use rm::{Rm, RmError};

const USAGE: &str = "usage: nvsmi [-v]\n  -v  print each driver call and its status on stderr";

fn field<T>(result: &Result<T, RmError>, show: impl FnOnce(&T) -> String) -> String {
    match result {
        Ok(value) => show(value),
        Err(e) if e.unsupported() => "n/a".to_string(),
        Err(e) => format!("error: {e}"),
    }
}

fn mib(kb: u64) -> u64 {
    kb / 1024
}

/// Returns whether the GPU could be queried.
fn show_gpu(rm: &Rm, gpu_id: u32) -> bool {
    let pci = query::pci_addr(rm, gpu_id);
    let address = field(&pci, |p| {
        format!("{:04x}:{:02x}:{:02x}", p.domain, p.bus, p.slot)
    });
    println!("GPU {gpu_id:#x}  PCI {address}");

    let _hold = match rm.open_gpu(gpu_id) {
        Ok(hold) => hold,
        Err(e) => {
            println!("  not available: {e}");
            if let Ok(p) = pci {
                let status = rm.adapter_status(p.domain, p.bus, p.slot);
                println!("  adapter status: {}", field(&status, |s| s.to_string()));
            }
            return false;
        }
    };

    let ids = match query::id_info(rm, gpu_id) {
        Ok(ids) => ids,
        Err(e) => {
            println!("  NV0000_CTRL_CMD_GPU_GET_ID_INFO_V2: {e}");
            return false;
        }
    };

    let mut dev_params: sys::NV0080_ALLOC_PARAMETERS = sys::zeroed();
    dev_params.deviceId = ids.device_instance;
    let device = match rm.alloc(rm.client(), cmd!(NV01_DEVICE_0), &mut dev_params) {
        Ok(device) => device,
        Err(e) => {
            println!("  NV01_DEVICE_0: {e}");
            return false;
        }
    };

    let mut sub_params: sys::NV2080_ALLOC_PARAMETERS = sys::zeroed();
    sub_params.subDeviceId = ids.subdevice_instance;
    let subdev = match rm.alloc(device.handle(), cmd!(NV20_SUBDEVICE_0), &mut sub_params) {
        Ok(subdev) => subdev,
        Err(e) => {
            println!("  NV20_SUBDEVICE_0: {e}");
            return false;
        }
    };

    println!(
        "  product      {}",
        field(&query::name(&subdev), |n| n.clone())
    );
    println!(
        "  memory       {}",
        field(&query::memory(&subdev), |m| match m {
            Some(m) => format!(
                "{} MiB used / {} MiB total",
                mib(m.used_kb),
                mib(m.total_kb)
            ),
            None => "n/a (no framebuffer, the GPU uses system memory)".to_string(),
        })
    );
    println!(
        "  temperature  {}",
        field(&query::temperature(&subdev), |t| format!("{t} C"))
    );
    println!(
        "  utilisation  {}",
        field(&query::utilisation(&subdev), |u| match u {
            Some(u) => format!("gpu {}%  memory {}%", u.gpu, u.memory),
            None => "no samples".to_string(),
        })
    );

    match query::processes(&subdev) {
        Err(e) if e.unsupported() => println!("  processes    n/a"),
        Err(e) => println!("  processes    error: {e}"),
        Ok(list) => {
            println!("  processes    {}", list.len());
            for p in list {
                let own = if p.pid == std::process::id() {
                    "  (nvsmi)"
                } else {
                    ""
                };
                println!(
                    "    pid {:<8} {}{own}",
                    p.pid,
                    field(&p.memory_bytes, |b| format!("{} MiB", mib(b / 1024)))
                );
            }
        }
    }
    true
}

fn run(verbose: bool) -> Result<bool, String> {
    let rm = Rm::open(verbose)?;
    println!("driver       {}", rm::BUILD_VERSION);

    let probed = query::probed_ids(&rm).map_err(|e| format!("GPU_GET_PROBED_IDS: {e}"))?;
    for id in &probed.excluded {
        println!("GPU {id:#x}  excluded");
    }
    if probed.ids.is_empty() {
        return Err("the driver has no GPUs".to_string());
    }

    let mut queried = false;
    for id in probed.ids {
        println!();
        queried |= show_gpu(&rm, id);
    }
    Ok(queried)
}

fn main() -> ExitCode {
    let mut verbose = false;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "-v" => verbose = true,
            "-h" | "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    }

    match run(verbose) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => {
            eprintln!("nvsmi: no GPU could be queried");
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("nvsmi: {e}");
            ExitCode::FAILURE
        }
    }
}

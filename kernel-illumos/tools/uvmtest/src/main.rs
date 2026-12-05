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

//! uvmtest: run a chosen set of the UVM builtin tests on an NVIDIA GPU.
//!
//! The tests are part of the nvidia_uvm kernel module and are refused
//! unless uvm_enable_builtin_tests=1; is set in nvidia_uvm.conf.

use std::process::ExitCode;

use nvrm::rm::{Rm, RmError, Uuid};
use nvrm::status::{Status, NV_OK};
use nvrm::sys::{self, UvmParams};
use nvrm::uvm::{self, Uvm};

const USAGE: &str = "usage: uvmtest [-v] [-k] --list | --all-safe | TEST...
  --list      list the tests, least invasive first
  --all-safe  run every listed test in that order
  -k          keep going after a test fails
  -v          print each driver call and its status on stderr";

type Run = fn(&Uvm, &Uuid) -> Result<String, RmError>;

struct Test {
    name: &'static str,
    group: &'static str,
    about: &'static str,
    run: Run,
}

fn simple<P: UvmParams>(uvm: &Uvm, _: &Uuid) -> Result<String, RmError> {
    let mut p: P = sys::zeroed();
    uvm.call(&mut p)?;
    Ok(String::new())
}

fn gpu_ref_count(uvm: &Uvm, uuid: &Uuid) -> Result<String, RmError> {
    let mut p: sys::UVM_TEST_GET_GPU_REF_COUNT_PARAMS = sys::zeroed();
    p.gpu_uuid.uuid = *uuid;
    uvm.call(&mut p)?;
    if p.ref_count == 0 {
        return Err(RmError::Invalid("UVM does not hold the GPU"));
    }
    Ok(format!("ref_count={}", p.ref_count))
}

fn pmm_query(uvm: &Uvm, uuid: &Uuid) -> Result<String, RmError> {
    let mut p: sys::UVM_TEST_PMM_QUERY_PARAMS = sys::zeroed();
    p.gpu_uuid.uuid = *uuid;
    p.key = sys::NVRM_PMM_QUERY_USER_SIZE as u64;
    uvm.call(&mut p)?;
    Ok(format!("user chunk sizes={:#x}", p.value))
}

fn pma_stats(uvm: &Uvm, uuid: &Uuid) -> Result<String, RmError> {
    let mut p: sys::UVM_TEST_PMM_QUERY_PMA_STATS_PARAMS = sys::zeroed();
    p.gpu_uuid.uuid = *uuid;
    uvm.call(&mut p)?;
    Ok(format!(
        "free 64K pages={} free 2M pages={}",
        p.pma_stats.numFreePages64k, p.pma_stats.numFreePages2m
    ))
}

fn gpu_time(uvm: &Uvm, uuid: &Uuid) -> Result<String, RmError> {
    let mut p: sys::UVM_TEST_GET_GPU_TIME_PARAMS = sys::zeroed();
    p.gpu_uuid.uuid = *uuid;
    uvm.call(&mut p)?;
    Ok(format!("timestamp={} ns", p.timestamp_ns))
}

fn range_allocator(uvm: &Uvm, _: &Uuid) -> Result<String, RmError> {
    let mut p: sys::UVM_TEST_RANGE_ALLOCATOR_SANITY_PARAMS = sys::zeroed();
    p.seed = 1;
    p.iters = 1000;
    uvm.call(&mut p)?;
    Ok(String::new())
}

const STATE: &str = "state";
const CPU: &str = "cpu";
const GPU: &str = "gpu";

/// Least invasive first.  uvmtest runs tests in this order whatever order
/// they are named in.
const TESTS: &[Test] = &[
    Test {
        name: "gpu_ref_count",
        group: STATE,
        about: "UVM's reference count on the GPU",
        run: gpu_ref_count,
    },
    Test {
        name: "pmm_query",
        group: STATE,
        about: "chunk sizes of the GPU physical memory manager",
        run: pmm_query,
    },
    Test {
        name: "pma_stats",
        group: STATE,
        about: "free pages in RM's physical memory allocator",
        run: pma_stats,
    },
    Test {
        name: "gpu_time",
        group: STATE,
        about: "read the GPU's timer",
        run: gpu_time,
    },
    Test {
        name: "rng_sanity",
        group: CPU,
        about: "test random number generator",
        run: simple::<sys::UVM_TEST_RNG_SANITY_PARAMS>,
    },
    Test {
        name: "rb_tree_directed",
        group: CPU,
        about: "red-black tree",
        run: simple::<sys::UVM_TEST_RB_TREE_DIRECTED_PARAMS>,
    },
    Test {
        name: "range_tree_directed",
        group: CPU,
        about: "range tree",
        run: simple::<sys::UVM_TEST_RANGE_TREE_DIRECTED_PARAMS>,
    },
    Test {
        name: "range_allocator_sanity",
        group: CPU,
        about: "range allocator",
        run: range_allocator,
    },
    Test {
        name: "perf_utils_sanity",
        group: CPU,
        about: "saturating counters and perf trees",
        run: simple::<sys::UVM_TEST_PERF_UTILS_SANITY_PARAMS>,
    },
    Test {
        name: "kvmalloc",
        group: CPU,
        about: "kernel memory allocation wrappers",
        run: simple::<sys::UVM_TEST_KVMALLOC_PARAMS>,
    },
    Test {
        name: "page_tree",
        group: CPU,
        about: "GPU page table code on a fake GPU, no hardware access",
        run: simple::<sys::UVM_TEST_PAGE_TREE_PARAMS>,
    },
    Test {
        name: "rm_mem_sanity",
        group: GPU,
        about: "allocate RM memory and map it on the CPU and the GPU",
        run: simple::<sys::UVM_TEST_RM_MEM_SANITY_PARAMS>,
    },
    Test {
        name: "host_sanity",
        group: GPU,
        about: "semaphore release, acquire and timestamp through a channel",
        run: simple::<sys::UVM_TEST_HOST_SANITY_PARAMS>,
    },
    Test {
        name: "tracker_sanity",
        group: GPU,
        about: "track pushes to completion",
        run: simple::<sys::UVM_TEST_TRACKER_SANITY_PARAMS>,
    },
    Test {
        name: "push_sanity",
        group: GPU,
        about: "pushbuffer use, inline data, concurrent pushes",
        run: simple::<sys::UVM_TEST_PUSH_SANITY_PARAMS>,
    },
    Test {
        name: "ce_sanity",
        group: GPU,
        about: "copy engine memcopy, memset and semaphores",
        run: simple::<sys::UVM_TEST_CE_SANITY_PARAMS>,
    },
    Test {
        name: "mem_sanity",
        group: GPU,
        about: "UVM kernel memory, mapped on the GPU and written by it",
        run: simple::<sys::UVM_TEST_MEM_SANITY_PARAMS>,
    },
];

fn list() {
    for t in TESTS {
        println!("{:<24}{:<7}{}", t.name, t.group, t.about);
    }
}

/// Returns whether every test passed or was unsupported.
fn run(selected: &[&Test], verbose: bool, keep_going: bool) -> Result<bool, String> {
    let rm = Rm::open(verbose)?;
    let probed = rm
        .probed_ids()
        .map_err(|e| format!("GPU_GET_PROBED_IDS: {e}"))?;
    let gpu_id = *probed.ids.first().ok_or("the driver has no GPUs")?;

    // RM gives UVM the GPU only if this process holds the GPU node open.
    let _hold = rm
        .open_gpu(gpu_id)
        .map_err(|e| format!("GPU {gpu_id:#x}: {e}"))?;
    let uuid = rm
        .gpu_uuid(gpu_id)
        .map_err(|e| format!("GPU_GET_UUID_FROM_GPU_ID: {e}"))?;

    let mut uvm = Uvm::open(verbose)?;
    let uuid = uvm.register_gpu(&uuid, &rm).map_err(|e| {
        if uvm::not_privileged(&e) {
            "UVM_REGISTER_GPU: the sys_config privilege is required".to_string()
        } else {
            format!("UVM_REGISTER_GPU: {e}")
        }
    })?;
    let hex: String = uuid.iter().map(|b| format!("{b:02x}")).collect();
    println!("GPU {gpu_id:#x}  UUID {hex}");

    let mut ok = true;
    for t in selected {
        match (t.run)(&uvm, &uuid) {
            Ok(detail) => {
                let line = format!("PASS  {:<24}{}  {detail}", t.name, Status(NV_OK));
                println!("{}", line.trim_end());
            }
            Err(e) if uvm::tests_disabled(&e) => {
                return Err(
                    "the builtin tests are disabled; set uvm_enable_builtin_tests=1; \
                     in nvidia_uvm.conf and reload nvidia_uvm"
                        .to_string(),
                );
            }
            Err(e) if e.unsupported() => println!("n/a   {:<24}{e}", t.name),
            Err(e) => {
                println!("FAIL  {:<24}{e}", t.name);
                ok = false;
                if !keep_going {
                    println!("stopped at the first failure; -k keeps going");
                    break;
                }
            }
        }
    }
    Ok(ok)
}

fn main() -> ExitCode {
    let mut verbose = false;
    let mut keep_going = false;
    let mut all = false;
    let mut names = Vec::new();
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "-v" => verbose = true,
            "-k" => keep_going = true,
            "--all-safe" => all = true,
            "--list" => {
                list();
                return ExitCode::SUCCESS;
            }
            "-h" | "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            name if !name.starts_with('-') => names.push(name.to_string()),
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    }

    if let Some(unknown) = names.iter().find(|n| TESTS.iter().all(|t| t.name != *n)) {
        eprintln!("uvmtest: no test named {unknown}; see uvmtest --list");
        return ExitCode::from(2);
    }
    let selected: Vec<&Test> = TESTS
        .iter()
        .filter(|t| all || names.iter().any(|n| n == t.name))
        .collect();
    if selected.is_empty() {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }

    match run(&selected, verbose, keep_going) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("uvmtest: {e}");
            ExitCode::FAILURE
        }
    }
}

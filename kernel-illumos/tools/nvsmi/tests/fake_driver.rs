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

//! Runs the nvsmi binary against tests/fakerm.c, preloaded in place of the
//! driver.

#![cfg(target_os = "illumos")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

fn shim() -> &'static Path {
    static SHIM: OnceLock<PathBuf> = OnceLock::new();
    SHIM.get_or_init(|| {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let nv_root = std::env::var("NV_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|_| manifest.join("../../.."));
        let lib = Path::new(env!("CARGO_TARGET_TMPDIR")).join("libfakerm.so");
        let status = Command::new("gcc")
            .args(["-m64", "-std=gnu11", "-O1", "-Wall", "-Wextra", "-Werror"])
            .args(["-fPIC", "-shared", "-o"])
            .arg(&lib)
            .arg(manifest.join("tests/fakerm.c"))
            .arg(format!(
                "-DFAKERM_VERSION=\"{}\"",
                env!("NVSMI_DRIVER_VERSION")
            ))
            .arg(format!(
                "-I{}",
                nv_root.join("src/common/sdk/nvidia/inc").display()
            ))
            .arg(format!(
                "-I{}",
                nv_root.join("kernel-open/common/inc").display()
            ))
            .arg(format!(
                "-I{}",
                nv_root
                    .join("src/nvidia/arch/nvalloc/unix/include")
                    .display()
            ))
            .status()
            .expect("cannot run gcc");
        assert!(status.success(), "building fakerm.c failed");
        lib
    })
}

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn nvsmi(mode: &str, args: &[&str]) -> Run {
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(env!("CARGO_BIN_EXE_nvsmi"))
        .args(args)
        .env("LD_PRELOAD_64", shim())
        .env("FAKERM_MODE", mode)
        .output()
        .expect("cannot run nvsmi");
    let run = Run {
        code: status.code(),
        stdout: String::from_utf8(stdout).unwrap(),
        stderr: String::from_utf8(stderr).unwrap(),
    };
    assert!(
        run.stderr.contains("fakerm: no objects left"),
        "objects leaked or nvsmi died:\n{}",
        run.stderr
    );
    run
}

fn line<'a>(run: &'a Run, label: &str) -> &'a str {
    run.stdout
        .lines()
        .find_map(|l| l.trim_start().strip_prefix(label))
        .unwrap_or_else(|| panic!("no {label:?} line in:\n{}", run.stdout))
        .trim()
}

#[test]
fn discrete_gpu() {
    let run = nvsmi("dgpu", &[]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(line(&run, "driver"), env!("NVSMI_DRIVER_VERSION"));
    assert_eq!(line(&run, "GPU 0x100"), "PCI 0000:01:00");
    assert_eq!(line(&run, "product"), "NVIDIA Fake");
    assert_eq!(line(&run, "memory"), "1192 MiB used / 8192 MiB total");
    assert_eq!(line(&run, "temperature"), "45 C");
    assert_eq!(line(&run, "utilisation"), "gpu 12%  memory 5%");
    assert_eq!(line(&run, "processes"), "2");
    assert_eq!(line(&run, "pid 4242"), "512 MiB");
}

#[test]
fn soc_gpu_without_framebuffer() {
    let run = nvsmi("soc", &[]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(line(&run, "memory").starts_with("n/a"));
    assert_eq!(line(&run, "temperature"), "n/a");
    assert_eq!(line(&run, "utilisation"), "n/a");
}

#[test]
fn hostile_replies_are_rejected() {
    let run = nvsmi("hostile", &[]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(line(&run, "product"), "?".repeat(64));
    for label in ["memory", "temperature", "utilisation", "processes"] {
        assert!(
            line(&run, label).starts_with("error: invalid data from driver"),
            "{label}: {}",
            line(&run, label)
        );
    }
}

#[test]
fn version_mismatch_is_refused() {
    let run = nvsmi("badversion", &[]);
    assert_eq!(run.code, Some(1));
    assert!(run.stderr.contains("driver is version 999.99"), "{}", run.stderr);
    assert!(run.stdout.is_empty());
}

#[test]
fn gpu_that_cannot_start() {
    let run = nvsmi("startfail", &[]);
    assert_eq!(run.code, Some(1));
    assert_eq!(line(&run, "adapter status:"), "NV_ERR_GPU_IS_LOST");
    assert!(run.stderr.contains("no GPU could be queried"));
}

#[test]
fn bad_minor_number_is_rejected() {
    let run = nvsmi("badminor", &[]);
    assert_eq!(run.code, Some(1));
    assert_eq!(
        line(&run, "not available:"),
        "invalid data from driver: minor number"
    );
}

#[test]
fn no_gpus() {
    let run = nvsmi("nogpu", &[]);
    assert_eq!(run.code, Some(1));
    assert!(run.stderr.contains("the driver has no GPUs"));
}

#[test]
fn verbose_traces_every_call() {
    let run = nvsmi("dgpu", &["-v"]);
    assert_eq!(run.code, Some(0));
    for call in [
        "NV_ESC_CHECK_VERSION_STR",
        "NV_ESC_RM_ALLOC NV01_ROOT_CLIENT(0x41)",
        "NV0000_CTRL_CMD_GPU_GET_PROBED_IDS(0x214)",
        "NV_ESC_IOCTL_XFER_CMD NV_ESC_CARD_INFO gpuId=0x100: minor=0",
        "open /dev/nvidia0: ok",
        "NV_ESC_RM_ALLOC NV20_SUBDEVICE_0(0x2080)",
        "NV2080_CTRL_CMD_GPU_GET_NAME_STRING(0x20800110)",
        "NV_ESC_RM_FREE hRoot=0xc1d00001 hParent=0x0 hObjectOld=0xc1d00001: NV_OK",
    ] {
        assert!(run.stderr.contains(call), "no {call:?} in:\n{}", run.stderr);
    }
}

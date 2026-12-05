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

//! Builds fakerm.c and runs a tool with it preloaded in place of the
//! driver.  Included by the integration tests of nvsmi and uvmtest.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

fn shim() -> &'static Path {
    static SHIM: OnceLock<PathBuf> = OnceLock::new();
    SHIM.get_or_init(|| {
        let tools = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let nv_root = std::env::var("NV_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|_| tools.join("../.."));
        let lib = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(concat!("libfakerm-", env!("CARGO_PKG_NAME"), ".so"));
        let mut gcc = Command::new("gcc");
        gcc.args(["-m64", "-std=gnu11", "-O1", "-Wall", "-Wextra", "-Werror"])
            .args(["-fPIC", "-shared", "-o"])
            .arg(&lib)
            .arg(tools.join("fakerm/fakerm.c"))
            .arg(format!(
                "-DFAKERM_VERSION=\"{}\"",
                nvrm::rm::BUILD_VERSION
            ));
        for dir in [
            "src/common/sdk/nvidia/inc",
            "kernel-open/common/inc",
            "src/nvidia/arch/nvalloc/unix/include",
            "kernel-open/nvidia-uvm",
        ] {
            gcc.arg(format!("-I{}", nv_root.join(dir).display()));
        }
        let status = gcc.status().expect("cannot run gcc");
        assert!(status.success(), "building fakerm.c failed");
        lib
    })
}

pub struct Run {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

pub fn run(bin: &str, mode: &str, args: &[&str]) -> Run {
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(bin)
        .args(args)
        .env("LD_PRELOAD_64", shim())
        .env("FAKERM_MODE", mode)
        .output()
        .expect("cannot run the tool");
    let run = Run {
        code: status.code(),
        stdout: String::from_utf8(stdout).unwrap(),
        stderr: String::from_utf8(stderr).unwrap(),
    };
    assert!(
        run.stderr.contains("fakerm: no objects left"),
        "objects leaked or the tool died:\n{}",
        run.stderr
    );
    run
}

/// The rest of the output line that starts with `label`.
pub fn line<'a>(run: &'a Run, label: &str) -> &'a str {
    run.stdout
        .lines()
        .find_map(|l| l.trim_start().strip_prefix(label))
        .unwrap_or_else(|| panic!("no {label:?} line in:\n{}", run.stdout))
        .trim()
}

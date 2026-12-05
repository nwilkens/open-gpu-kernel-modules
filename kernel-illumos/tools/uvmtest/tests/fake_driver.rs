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

//! Runs the uvmtest binary against fakerm/fakerm.c, preloaded in place of
//! the driver.

#![cfg(target_os = "illumos")]

#[path = "../../fakerm/harness.rs"]
mod harness;

use harness::{line, Run};

fn uvmtest(mode: &str, args: &[&str]) -> Run {
    harness::run(env!("CARGO_BIN_EXE_uvmtest"), mode, args)
}

#[test]
fn all_safe_passes() {
    let run = uvmtest("dgpu", &["--all-safe"]);
    assert_eq!(run.code, Some(0), "{}\n{}", run.stdout, run.stderr);
    assert_eq!(
        line(&run, "GPU 0x100"),
        "UUID 4750552d66616b652d757569642d3031"
    );
    assert_eq!(line(&run, "PASS  gpu_ref_count"), "NV_OK  ref_count=1");
    assert_eq!(line(&run, "PASS  gpu_time"), "NV_OK  timestamp=123456789 ns");
    assert_eq!(line(&run, "PASS  ce_sanity"), "NV_OK");
    let listed = uvmtest("dgpu", &["--list"]).stdout.lines().count();
    let passed = run.stdout.lines().filter(|l| l.starts_with("PASS")).count();
    assert_eq!(passed, listed);
}

#[test]
fn tests_run_least_invasive_first() {
    let run = uvmtest("dgpu", &["ce_sanity", "gpu_time"]);
    assert_eq!(run.code, Some(0));
    let order: Vec<&str> = run
        .stdout
        .lines()
        .filter_map(|l| l.strip_prefix("PASS  "))
        .filter_map(|l| l.split_whitespace().next())
        .collect();
    assert_eq!(order, ["gpu_time", "ce_sanity"]);
}

#[test]
fn stops_at_the_first_failure() {
    let run = uvmtest("uvmfail", &["--all-safe"]);
    assert_eq!(run.code, Some(1));
    assert_eq!(line(&run, "FAIL  ce_sanity"), "NV_ERR_INVALID_STATE");
    assert!(!run.stdout.contains("  mem_sanity"), "{}", run.stdout);
}

#[test]
fn keeps_going_when_asked() {
    let run = uvmtest("uvmfail", &["-k", "--all-safe"]);
    assert_eq!(run.code, Some(1));
    assert_eq!(line(&run, "PASS  mem_sanity"), "NV_OK");
}

#[test]
fn unsupported_is_not_a_failure() {
    let run = uvmtest("uvmunsupported", &["mem_sanity"]);
    assert_eq!(run.code, Some(0));
    assert_eq!(line(&run, "n/a   mem_sanity"), "NV_ERR_NOT_SUPPORTED");
}

#[test]
fn disabled_tests_are_reported() {
    let run = uvmtest("uvmdisabled", &["rng_sanity"]);
    assert_eq!(run.code, Some(1));
    assert!(
        run.stderr.contains("uvm_enable_builtin_tests=1;"),
        "{}",
        run.stderr
    );
}

#[test]
fn bad_uuid_length_is_rejected() {
    let run = uvmtest("baduuid", &["rng_sanity"]);
    assert_eq!(run.code, Some(1));
    assert!(
        run.stderr.contains("invalid data from driver: UUID length"),
        "{}",
        run.stderr
    );
}

#[test]
fn unknown_test_is_a_usage_error() {
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_uvmtest"))
        .arg("channel_sanity")
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(2));
}

#[test]
fn verbose_traces_the_sequence() {
    let run = uvmtest("dgpu", &["-v", "rng_sanity"]);
    assert_eq!(run.code, Some(0));
    let calls = [
        "open /dev/nvidia0: ok",
        "NV0000_CTRL_CMD_GPU_GET_UUID_FROM_GPU_ID(0x275)",
        "ioctl UVM_INITIALIZE(0x30000001) size=16: NV_OK",
        "ioctl UVM_REGISTER_GPU(0x25)",
        "ioctl UVM_TEST_RNG_SANITY(0xc9) size=4: NV_OK",
        "ioctl UVM_UNREGISTER_GPU(0x26)",
        "NV_ESC_RM_FREE",
    ];
    let mut at = 0;
    for call in calls {
        at += run.stderr[at..]
            .find(call)
            .unwrap_or_else(|| panic!("no {call:?} in order in:\n{}", run.stderr));
    }
}

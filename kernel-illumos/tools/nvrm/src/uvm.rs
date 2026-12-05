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

//! UVM client.  Every call checks the ioctl result and the NV_STATUS that
//! UVM returns in the argument structure.

use std::fs::File;

use crate::ffi;
use crate::rm::{check, open_rw, outcome, Rm, RmError, Uuid};
use crate::sys::{self, UvmParams};

pub const UVM_PATH: &str = "/dev/nvidia-uvm";

pub struct Uvm {
    dev: File,
    verbose: bool,
    registered: Option<Uuid>,
}

impl Uvm {
    /// Opens the UVM node and creates the VA space of this descriptor.
    pub fn open(verbose: bool) -> Result<Uvm, String> {
        let dev = open_rw(UVM_PATH).map_err(|e| format!("{UVM_PATH}: {e}"))?;
        let uvm = Uvm {
            dev,
            verbose,
            registered: None,
        };
        let mut init: sys::UVM_INITIALIZE_PARAMS = sys::zeroed();
        uvm.call(&mut init)
            .map_err(|e| format!("UVM_INITIALIZE: {e}"))?;
        Ok(uvm)
    }

    pub fn call<P: UvmParams>(&self, params: &mut P) -> Result<(), RmError> {
        let result = check(ffi::uvm_call(&self.dev, params));
        if self.verbose {
            eprintln!(
                "nvrm: ioctl {}({:#x}) size={}: {}",
                P::NAME,
                P::REQUEST,
                size_of::<P>(),
                outcome(&result)
            );
        }
        result
    }

    /// Registers the GPU with the VA space, which makes UVM retain the GPU
    /// and, for the first user, create its channels on it.  The calling
    /// process must hold the GPU's own device node open.
    pub fn register_gpu(&mut self, uuid: &Uuid, rm: &Rm) -> Result<Uuid, RmError> {
        let mut p: sys::UVM_REGISTER_GPU_PARAMS = sys::zeroed();
        p.gpu_uuid.uuid = *uuid;
        p.rmCtrlFd = rm.ctl_fd();
        p.hClient = rm.client();
        self.call(&mut p)?;
        self.registered = Some(p.gpu_uuid.uuid);
        Ok(p.gpu_uuid.uuid)
    }
}

impl Drop for Uvm {
    fn drop(&mut self) {
        if let Some(uuid) = self.registered {
            let mut p: sys::UVM_UNREGISTER_GPU_PARAMS = sys::zeroed();
            p.gpu_uuid.uuid = uuid;
            let _ = self.call(&mut p);
        }
    }
}

/// UVM answers a test ioctl with ENOSYS unless uvm_enable_builtin_tests is
/// set.
pub fn tests_disabled(e: &RmError) -> bool {
    matches!(e, RmError::Os(errno) if *errno == libc::ENOSYS)
}

/// With the tests enabled, every UVM ioctl needs the sys_config privilege.
pub fn not_privileged(e: &RmError) -> bool {
    matches!(e, RmError::Os(errno) if *errno == libc::EPERM)
}

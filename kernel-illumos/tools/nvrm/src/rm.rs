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

//! Safe RM client: every call checks the ioctl result and the RM status,
//! and objects are freed when they go out of scope.

use std::fmt;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::{AsRawFd, RawFd};

use crate::ffi;
use crate::status::{Status, NV_ERR_NOT_SUPPORTED, NV_OK};
use crate::sys::{self, Pod};

pub const CTL_PATH: &str = "/dev/nvidiactl";
const GPU_PATH_PREFIX: &str = "/dev/nvidia";
pub const BUILD_VERSION: &str = env!("NVRM_DRIVER_VERSION");

#[derive(Clone, Copy)]
pub enum RmError {
    /// errno from ioctl(2) or open(2).
    Os(i32),
    Status(Status),
    /// The driver returned data that fails validation.
    Invalid(&'static str),
}

impl RmError {
    pub fn unsupported(&self) -> bool {
        matches!(self, RmError::Status(s) if s.0 == NV_ERR_NOT_SUPPORTED)
    }
}

impl fmt::Display for RmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RmError::Os(errno) => io::Error::from_raw_os_error(*errno).fmt(f),
            RmError::Status(s) => s.fmt(f),
            RmError::Invalid(what) => write!(f, "invalid data from driver: {what}"),
        }
    }
}

pub struct Cmd {
    pub id: u32,
    pub name: &'static str,
}

#[macro_export]
macro_rules! cmd {
    ($name:ident) => {
        $crate::rm::Cmd {
            id: $crate::sys::$name,
            name: stringify!($name),
        }
    };
}

pub(crate) fn os_error(e: io::Error) -> RmError {
    RmError::Os(e.raw_os_error().unwrap_or(0))
}

pub(crate) fn check(result: io::Result<u32>) -> Result<(), RmError> {
    match result {
        Err(e) => Err(os_error(e)),
        Ok(NV_OK) => Ok(()),
        Ok(status) => Err(RmError::Status(Status(status))),
    }
}

pub(crate) fn outcome<T>(result: &Result<T, RmError>) -> String {
    match result {
        Ok(_) => Status(NV_OK).to_string(),
        Err(e) => e.to_string(),
    }
}

/// Text from a fixed-size driver buffer: stops at the first NUL or the end
/// of the buffer, and keeps only printable ASCII.
pub fn c_text(bytes: impl IntoIterator<Item = u8>) -> String {
    bytes
        .into_iter()
        .take_while(|b| *b != 0)
        .map(|b| {
            if b.is_ascii_graphic() || b == b' ' {
                b as char
            } else {
                '?'
            }
        })
        .collect::<String>()
        .trim()
        .to_string()
}

/// The 16-byte GPU UUID that UVM identifies a GPU by.
pub type Uuid = [u8; 16];

pub struct Probed {
    pub ids: Vec<u32>,
    pub excluded: Vec<u32>,
}

pub struct Rm {
    ctl: File,
    client: u32,
    verbose: bool,
}

/// An RM object, freed on drop.
pub struct Object<'a> {
    rm: &'a Rm,
    parent: u32,
    handle: u32,
}

impl Rm {
    /// Opens the control node, checks that the driver is the version these
    /// bindings were generated from, and allocates the root client.
    pub fn open(verbose: bool) -> Result<Rm, String> {
        let ctl = open_rw(CTL_PATH).map_err(|e| format!("{CTL_PATH}: {e}"))?;

        let (rc, reply) = ffi::check_version(&ctl, BUILD_VERSION.as_bytes());
        let driver = c_text(reply.versionString.iter().map(|c| *c as u8));
        if verbose {
            let result = match &rc {
                Ok(()) => "ok".to_string(),
                Err(e) => e.to_string(),
            };
            eprintln!(
                "nvrm: NV_ESC_CHECK_VERSION_STR version={BUILD_VERSION} \
                 reply={} driver={driver:?}: {result}",
                reply.reply
            );
        }
        if reply.reply != sys::NV_RM_API_VERSION_REPLY_RECOGNIZED {
            return Err(match rc {
                Err(e) => format!("version check: {e}"),
                Ok(()) => "version check: no reply from driver".to_string(),
            });
        }
        if rc.is_err() {
            return Err(format!(
                "driver is version {driver}, this tool was built for {BUILD_VERSION}"
            ));
        }

        let mut rm = Rm {
            ctl,
            client: 0,
            verbose,
        };
        let mut handle: sys::NvU32 = 0;
        rm.client = rm
            .alloc_raw(0, 0, cmd!(NV01_ROOT_CLIENT), &mut handle)
            .map_err(|e| format!("NV01_ROOT_CLIENT: {e}"))?;
        Ok(rm)
    }

    pub fn client(&self) -> u32 {
        self.client
    }

    /// The control node descriptor, which UVM_REGISTER_GPU asks for.
    pub fn ctl_fd(&self) -> RawFd {
        self.ctl.as_raw_fd()
    }

    pub fn probed_ids(&self) -> Result<Probed, RmError> {
        let mut p: sys::NV0000_CTRL_GPU_GET_PROBED_IDS_PARAMS = sys::zeroed();
        self.control(
            self.client,
            cmd!(NV0000_CTRL_CMD_GPU_GET_PROBED_IDS),
            &mut p,
        )?;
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

    /// The binary SHA-1 GID, which is what nvUvmInterfaceRegisterGpu() and
    /// nvidia_dev_get_uuid() compare against.
    pub fn gpu_uuid(&self, gpu_id: u32) -> Result<Uuid, RmError> {
        let mut p: Box<sys::NV0000_CTRL_GPU_GET_UUID_FROM_GPU_ID_PARAMS> = Box::new(sys::zeroed());
        p.gpuId = gpu_id;
        p.flags = sys::NVRM_UUID_FLAGS_BINARY_SHA1 as u32;
        self.control(
            self.client,
            cmd!(NV0000_CTRL_CMD_GPU_GET_UUID_FROM_GPU_ID),
            &mut *p,
        )?;
        if p.uuidStrLen as usize != size_of::<Uuid>() {
            return Err(RmError::Invalid("UUID length"));
        }
        let mut uuid = Uuid::default();
        uuid.copy_from_slice(&p.gpuUuid[..size_of::<Uuid>()]);
        Ok(uuid)
    }

    fn alloc_raw<P: Pod>(
        &self,
        root: u32,
        parent: u32,
        class: Cmd,
        params: &mut P,
    ) -> Result<u32, RmError> {
        let mut handle = 0;
        let result = match ffi::rm_alloc(&self.ctl, root, parent, class.id, params) {
            Err(e) => Err(os_error(e)),
            Ok((status, new)) => {
                handle = new;
                match check(Ok(status)) {
                    Ok(()) if new == 0 => Err(RmError::Invalid("null object handle")),
                    other => other,
                }
            }
        };
        if self.verbose {
            eprintln!(
                "nvrm: NV_ESC_RM_ALLOC {}({:#x}) hRoot={root:#x} hParent={parent:#x} \
                 hObjectNew={handle:#x}: {}",
                class.name,
                class.id,
                outcome(&result)
            );
        }
        result.map(|()| handle)
    }

    pub fn alloc<P: Pod>(
        &self,
        parent: u32,
        class: Cmd,
        params: &mut P,
    ) -> Result<Object<'_>, RmError> {
        let handle = self.alloc_raw(self.client, parent, class, params)?;
        Ok(Object {
            rm: self,
            parent,
            handle,
        })
    }

    fn free(&self, parent: u32, handle: u32) {
        let result = check(ffi::rm_free(&self.ctl, self.client, parent, handle));
        if self.verbose {
            eprintln!(
                "nvrm: NV_ESC_RM_FREE hRoot={:#x} hParent={parent:#x} hObjectOld={handle:#x}: {}",
                self.client,
                outcome(&result)
            );
        }
    }

    pub fn control<P: Pod>(&self, object: u32, cmd: Cmd, params: &mut P) -> Result<(), RmError> {
        let result = check(ffi::rm_control(
            &self.ctl,
            self.client,
            object,
            cmd.id,
            params,
        ));
        if self.verbose {
            eprintln!(
                "nvrm: NV_ESC_RM_CONTROL {}({:#x}) hClient={:#x} hObject={object:#x} \
                 paramsSize={}: {}",
                cmd.name,
                cmd.id,
                self.client,
                size_of::<P>(),
                outcome(&result)
            );
        }
        result
    }

    /// The minor number of the GPU's own device node.
    fn gpu_minor(&self, gpu_id: u32) -> Result<u32, RmError> {
        let result = ffi::card_info(&self.ctl).map_err(os_error).and_then(|cards| {
            let card = cards
                .iter()
                .find(|c| c.valid != 0 && c.gpu_id == gpu_id)
                .ok_or(RmError::Invalid("GPU is not in the card list"))?;
            if card.minor_number >= sys::NV_MAX_DEVICES {
                return Err(RmError::Invalid("minor number"));
            }
            Ok(card.minor_number)
        });
        if self.verbose {
            let outcome = match &result {
                Ok(minor) => format!("minor={minor}"),
                Err(e) => e.to_string(),
            };
            eprintln!("nvrm: NV_ESC_IOCTL_XFER_CMD NV_ESC_CARD_INFO gpuId={gpu_id:#x}: {outcome}");
        }
        result
    }

    /// Opens the GPU's own device node, which starts the GPU if needed and
    /// keeps it running until the file is closed.  RM allocates a device
    /// only for a process that holds this node open.
    pub fn open_gpu(&self, gpu_id: u32) -> Result<File, RmError> {
        let minor = self.gpu_minor(gpu_id)?;
        let path = format!("{GPU_PATH_PREFIX}{minor}");
        let result = open_rw(&path);
        if self.verbose {
            let outcome = match &result {
                Ok(_) => "ok".to_string(),
                Err(e) => e.to_string(),
            };
            eprintln!("nvrm: open {path}: {outcome}");
        }
        result.map_err(os_error)
    }

    /// The status the driver recorded when it last tried to start the GPU.
    pub fn adapter_status(&self, domain: u32, bus: u8, slot: u8) -> Result<Status, RmError> {
        let result = ffi::status_code(&self.ctl, domain, bus, slot);
        if self.verbose {
            let outcome = match &result {
                Ok(status) => Status(*status).to_string(),
                Err(e) => e.to_string(),
            };
            eprintln!(
                "nvrm: NV_ESC_STATUS_CODE {domain:04x}:{bus:02x}:{slot:02x}: status={outcome}"
            );
        }
        result.map(Status).map_err(os_error)
    }
}

impl Drop for Rm {
    fn drop(&mut self) {
        if self.client != 0 {
            self.free(0, self.client);
        }
    }
}

impl Object<'_> {
    pub fn handle(&self) -> u32 {
        self.handle
    }

    pub fn control<P: Pod>(&self, cmd: Cmd, params: &mut P) -> Result<(), RmError> {
        self.rm.control(self.handle, cmd, params)
    }
}

impl Drop for Object<'_> {
    fn drop(&mut self) {
        self.rm.free(self.parent, self.handle);
    }
}

pub(crate) fn open_rw(path: &str) -> io::Result<File> {
    OpenOptions::new().read(true).write(true).open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c_text_stops_at_nul_or_end() {
        assert_eq!(c_text(*b"GB10\0junk"), "GB10");
        assert_eq!(c_text(*b"no terminator"), "no terminator");
        assert_eq!(c_text([0u8; 4]), "");
    }

    #[test]
    fn c_text_drops_control_bytes() {
        assert_eq!(c_text(*b" a\x1b[31m\xff\n"), "a?[31m??");
    }

    #[test]
    fn only_not_supported_is_unsupported() {
        assert!(RmError::Status(Status(NV_ERR_NOT_SUPPORTED)).unsupported());
        assert!(!RmError::Status(Status(crate::status::NV_ERR_GENERIC)).unsupported());
        assert!(!RmError::Os(libc::ENOTSUP).unsupported());
    }
}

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

//! The ioctl(2) calls.  Each function builds the argument structure itself,
//! so the sizes and pointers the driver sees are always consistent.

#![allow(unsafe_code)]

use std::fs::File;
use std::io;
use std::mem::size_of;
use std::os::fd::AsRawFd;

use crate::status::NV_ERR_GENERIC;
use crate::sys::{self, Pod, UvmParams};

/// # Safety
///
/// `request` must be the ioctl defined for `T`, and any user pointer stored
/// in `arg` must be valid for the length stored beside it.
unsafe fn ioctl<T: Pod>(dev: &File, request: libc::c_int, arg: &mut T) -> io::Result<()> {
    // SAFETY: the driver copies sizeof (T) bytes in and out of `arg`.
    let rc = unsafe { libc::ioctl(dev.as_raw_fd(), request, std::ptr::from_mut(arg)) };
    if rc == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn param_size<T>() -> u32 {
    const { assert!(size_of::<T>() <= u32::MAX as usize) };
    size_of::<T>() as u32
}

/// The driver fills in the reply even when it refuses the version, so the
/// reply is returned along with the ioctl result.
pub fn check_version(
    dev: &File,
    version: &[u8],
) -> (io::Result<()>, sys::nv_ioctl_rm_api_version_t) {
    let mut api: sys::nv_ioctl_rm_api_version_t = sys::zeroed();
    api.cmd = sys::NV_RM_API_VERSION_CMD_STRICT;
    let max = api.versionString.len() - 1;
    for (dst, src) in api.versionString[..max].iter_mut().zip(version) {
        *dst = *src as _;
    }
    // SAFETY: the request is the one defined for this type.
    let rc = unsafe { ioctl(dev, sys::NVRM_IOC_CHECK_VERSION_STR, &mut api) };
    (rc, api)
}

pub type CardInfo = [sys::nv_ioctl_card_info_t; sys::NV_MAX_DEVICES as usize];

/// One entry per GPU the driver has attached; unused entries are not valid.
/// The array is too large for the size field of an illumos ioctl command,
/// so it goes through NV_ESC_IOCTL_XFER_CMD.
pub fn card_info(dev: &File) -> io::Result<Box<CardInfo>> {
    let mut cards: Box<CardInfo> = Box::new(sys::zeroed());
    let mut xfer: sys::nv_ioctl_xfer_t = sys::zeroed();
    xfer.cmd = sys::NV_ESC_CARD_INFO;
    xfer.size = param_size::<CardInfo>();
    xfer.ptr = std::ptr::from_mut(&mut *cards).cast();
    // SAFETY: the request is the one defined for this type, and ptr points
    // to size bytes that stay borrowed for the call.
    unsafe { ioctl(dev, sys::NVRM_IOC_XFER, &mut xfer) }?;
    Ok(cards)
}

pub fn status_code(dev: &File, domain: u32, bus: u8, slot: u8) -> io::Result<u32> {
    let mut api: sys::nv_ioctl_status_code_t = sys::zeroed();
    api.domain = domain;
    api.bus = bus;
    api.slot = slot;
    api.status = NV_ERR_GENERIC;
    // SAFETY: the request is the one defined for this type.
    unsafe { ioctl(dev, sys::NVRM_IOC_STATUS_CODE, &mut api) }?;
    Ok(api.status)
}

/// Returns the RM status and the handle of the new object.
pub fn rm_alloc<P: Pod>(
    dev: &File,
    root: u32,
    parent: u32,
    class: u32,
    params: &mut P,
) -> io::Result<(u32, u32)> {
    let mut api: sys::NVOS21_PARAMETERS = sys::zeroed();
    api.hRoot = root;
    api.hObjectParent = parent;
    api.hClass = class;
    api.pAllocParms = std::ptr::from_mut(params).cast();
    api.paramsSize = param_size::<P>();
    api.status = NV_ERR_GENERIC;
    // SAFETY: the request is the one defined for this type, and pAllocParms
    // points to paramsSize bytes that stay borrowed for the call.
    unsafe { ioctl(dev, sys::NVRM_IOC_RM_ALLOC, &mut api) }?;
    Ok((api.status, api.hObjectNew))
}

pub fn rm_free(dev: &File, root: u32, parent: u32, object: u32) -> io::Result<u32> {
    let mut api: sys::NVOS00_PARAMETERS = sys::zeroed();
    api.hRoot = root;
    api.hObjectParent = parent;
    api.hObjectOld = object;
    api.status = NV_ERR_GENERIC;
    // SAFETY: the request is the one defined for this type.
    unsafe { ioctl(dev, sys::NVRM_IOC_RM_FREE, &mut api) }?;
    Ok(api.status)
}

pub fn rm_control<P: Pod>(
    dev: &File,
    client: u32,
    object: u32,
    cmd: u32,
    params: &mut P,
) -> io::Result<u32> {
    let mut api: sys::NVOS54_PARAMETERS = sys::zeroed();
    api.hClient = client;
    api.hObject = object;
    api.cmd = cmd;
    api.params = std::ptr::from_mut(params).cast();
    api.paramsSize = param_size::<P>();
    api.status = NV_ERR_GENERIC;
    // SAFETY: the request is the one defined for this type, and params
    // points to paramsSize bytes that stay borrowed for the call.
    unsafe { ioctl(dev, sys::NVRM_IOC_RM_CONTROL, &mut api) }?;
    Ok(api.status)
}

/// Returns the NV_STATUS that UVM stored in the structure.
pub fn uvm_call<P: UvmParams>(dev: &File, params: &mut P) -> io::Result<u32> {
    params.set_status(NV_ERR_GENERIC);
    // SAFETY: P::REQUEST is the command UVM defines for P, and UVM copies
    // sizeof (P) bytes; build.rs generates both from the UVM headers.
    unsafe { ioctl(dev, P::REQUEST as libc::c_int, params) }?;
    Ok(params.status())
}

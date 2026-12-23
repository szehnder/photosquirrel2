//! Windows volume identity (ADR-0139): the mount point of a folder, its serial number (the recorded UUID), label and
//! filesystem, whether it is a network drive, and the storage seek-penalty property for the device class. Nothing
//! here opens a file of the volume (the volume itself is opened with no access rights for the one query) or starts
//! a program. Every failure degrades to "not known".
#![allow(unsafe_code)]

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use ps_model::DeviceClass;
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDriveTypeW,
    GetVolumeInformationW, GetVolumeNameForVolumeMountPointW, GetVolumePathNameW, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery,
    STORAGE_PROPERTY_QUERY, StorageDeviceSeekPenaltyProperty,
};

use super::VolumeInfo;

/// `GetDriveTypeW`: a network drive.
const DRIVE_REMOTE: u32 = 4;
/// Room for any path the calls below return (`MAX_PATH` + 1 is the documented maximum for labels and names).
const BUF: usize = 1024;

fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

fn text(buf: &[u16]) -> String {
    let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// The mount point of the volume `path` is on (`E:\\`, `C:\\mnt\\usb\\`, `\\\\nas\\photos\\`), NUL-terminated.
fn mount_point(path: &Path) -> Option<Vec<u16>> {
    let p = wide(path.as_os_str());
    let mut root = vec![0u16; BUF];
    // SAFETY: `p` is NUL-terminated and `root` is writable for the length given.
    let ok = unsafe { GetVolumePathNameW(p.as_ptr(), root.as_mut_ptr(), BUF as u32) };
    (ok != 0).then_some(root)
}

/// Serial number, label and filesystem name of the volume mounted at `root`.
fn information(root: &[u16]) -> Option<(u32, String, String)> {
    let mut label = [0u16; 262];
    let mut fs = [0u16; 262];
    let mut serial = 0u32;
    // SAFETY: `root` is NUL-terminated; the buffers are writable for the lengths given; the unused outputs are null,
    // which the call allows.
    let ok = unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            &mut serial,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            fs.as_mut_ptr(),
            fs.len() as u32,
        )
    };
    (ok != 0).then(|| (serial, text(&label), text(&fs)))
}

fn serial_text(serial: u32) -> String {
    format!("{:04X}-{:04X}", serial >> 16, serial & 0xffff)
}

/// `\\\\?\\Volume{GUID}\\` of the volume mounted at `root`; none for network drives.
fn guid_path(root: &[u16]) -> Option<String> {
    let mut name = [0u16; 64];
    // SAFETY: `root` is NUL-terminated and `name` is writable for the length given (50 is the documented need).
    let ok = unsafe {
        GetVolumeNameForVolumeMountPointW(root.as_ptr(), name.as_mut_ptr(), name.len() as u32)
    };
    (ok != 0).then(|| text(&name))
}

/// Whether reads on the volume pay for seeks (a spinning disk), from the storage stack. The volume is opened with no
/// access rights, which needs no privilege and cannot read or write it.
fn seek_penalty(guid_path: &str) -> Option<bool> {
    let device: Vec<u16> = guid_path
        .trim_end_matches('\\')
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: `device` is NUL-terminated; no security attributes or template are passed.
    let handle = unsafe {
        CreateFileW(
            device.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return None;
    }
    // SAFETY: both structs are plain data for which all-zero is a valid value.
    let mut query: STORAGE_PROPERTY_QUERY = unsafe { std::mem::zeroed() };
    query.PropertyId = StorageDeviceSeekPenaltyProperty;
    query.QueryType = PropertyStandardQuery;
    // SAFETY: as above.
    let mut out: DEVICE_SEEK_PENALTY_DESCRIPTOR = unsafe { std::mem::zeroed() };
    let mut returned = 0u32;
    // SAFETY: `handle` is open; the in and out buffers are valid for the sizes given; no overlapped I/O.
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&raw const query).cast(),
            std::mem::size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            (&raw mut out).cast(),
            std::mem::size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>() as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    // SAFETY: `handle` was opened above and is closed once.
    unsafe { CloseHandle(handle) };
    (ok != 0 && returned as usize >= std::mem::size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>())
        .then_some(out.IncursSeekPenalty)
}

pub fn volume_info(path: &Path) -> VolumeInfo {
    let Some(root) = mount_point(path) else {
        return VolumeInfo::default();
    };
    let info = information(&root);
    // SAFETY: `root` is NUL-terminated.
    let remote = unsafe { GetDriveTypeW(root.as_ptr()) } == DRIVE_REMOTE;
    let guid = (!remote).then(|| guid_path(&root)).flatten();
    let class = if remote {
        DeviceClass::Network
    } else {
        match guid.as_deref().and_then(seek_penalty) {
            Some(true) => DeviceClass::Rotational,
            Some(false) => DeviceClass::SolidState,
            None => DeviceClass::Unknown,
        }
    };
    VolumeInfo {
        uuid: info.as_ref().map(|(serial, _, _)| serial_text(*serial)),
        fs_type: info
            .as_ref()
            .map(|(_, _, fs)| fs.to_lowercase())
            .filter(|f| !f.is_empty()),
        device: guid.or_else(|| Some(text(&root))),
        class,
        ids: None,
        label: info.map(|(_, label, _)| label).filter(|l| !l.is_empty()),
    }
}

pub fn volume_uuid(path: &Path) -> Option<String> {
    let root = mount_point(path)?;
    information(&root).map(|(serial, _, _)| serial_text(serial))
}

#[cfg(test)]
mod tests {
    #[test]
    fn serial_numbers_read_as_windows_shows_them() {
        assert_eq!(super::serial_text(0x1234_ABCD), "1234-ABCD");
        assert_eq!(super::serial_text(0x0000_00FF), "0000-00FF");
    }
}

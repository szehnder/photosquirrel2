//! macOS volume identity (ADR-0139): `statfs` and `getattrlist` for the UUID, label, type and device, the I/O
//! registry for the medium type. Nothing here opens a file of the volume or starts a program.
#![allow(unsafe_code)]

use std::ffi::{CStr, CString, c_char, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use ps_model::DeviceClass;

use super::VolumeInfo;

const ATTR_BIT_MAP_COUNT: u16 = 5;
const ATTR_CMN_RETURNED_ATTRS: u32 = 0x8000_0000;
const ATTR_VOL_INFO: u32 = 0x8000_0000;
const ATTR_VOL_NAME: u32 = 0x0000_2000;
const ATTR_VOL_UUID: u32 = 0x0004_0000;
/// `statfs` `f_flags`: the filesystem is on this machine.
const MNT_LOCAL: u32 = 0x0000_1000;

pub fn volume_info(path: &Path) -> VolumeInfo {
    let Ok(st) = rustix::fs::statfs(path) else {
        return VolumeInfo::default();
    };
    let fs_type = c_text(&st.f_fstypename);
    let device = c_text(&st.f_mntfromname);
    #[allow(clippy::unnecessary_cast)]
    let local = (st.f_flags as u32) & MNT_LOCAL != 0;
    let (uuid, label) = uuid_and_label(path);
    let class = if local {
        device
            .strip_prefix("/dev/")
            .and_then(medium_type)
            .unwrap_or_default()
    } else {
        DeviceClass::Network
    };
    VolumeInfo {
        uuid,
        fs_type: (!fs_type.is_empty()).then_some(fs_type),
        device: (!device.is_empty()).then_some(device),
        class,
        ids: None,
        label,
    }
}

pub fn volume_uuid(path: &Path) -> Option<String> {
    uuid_and_label(path).0
}

/// A NUL-terminated C array as text.
fn c_text(buf: &[c_char]) -> String {
    let bytes: Vec<u8> = buf
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The UUID and name of the volume `path` is on. A filesystem leaves out what it does not have (the returned
/// attribute set says which), and an all-zero UUID is none.
fn uuid_and_label(path: &Path) -> (Option<String>, Option<String>) {
    let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
        return (None, None);
    };
    #[repr(C)]
    struct AttrList {
        bitmapcount: u16,
        reserved: u16,
        commonattr: u32,
        volattr: u32,
        dirattr: u32,
        fileattr: u32,
        forkattr: u32,
    }
    let mut list = AttrList {
        bitmapcount: ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: ATTR_CMN_RETURNED_ATTRS,
        volattr: ATTR_VOL_INFO | ATTR_VOL_NAME | ATTR_VOL_UUID,
        dirattr: 0,
        fileattr: 0,
        forkattr: 0,
    };
    // u32 words keep the buffer aligned for the kernel's 4-byte packed layout.
    let mut words = [0u32; 320];
    // SAFETY: `c_path` is a NUL-terminated string, `list` is a valid `struct attrlist` and `words` is a writable
    // buffer of the size given; the kernel writes at most that many bytes.
    let rc = unsafe {
        libc::getattrlist(
            c_path.as_ptr(),
            (&raw mut list).cast::<c_void>(),
            words.as_mut_ptr().cast::<c_void>(),
            std::mem::size_of_val(&words),
            0,
        )
    };
    if rc != 0 {
        return (None, None);
    }
    let buf: Vec<u8> = words.iter().flat_map(|w| w.to_ne_bytes()).collect();
    parse_attrs(&buf)
}

fn u32_at(buf: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(buf.get(at..at + 4)?.try_into().ok()?))
}

/// The reply to the request above: total length, the returned attribute set (5 words), then, when returned, the
/// name as an offset/length reference and the 16 UUID bytes.
fn parse_attrs(buf: &[u8]) -> (Option<String>, Option<String>) {
    let total = u32_at(buf, 0).map_or(0, |n| n as usize).min(buf.len());
    let buf = &buf[..total];
    let Some(returned_vol) = u32_at(buf, 8) else {
        return (None, None);
    };
    let mut at = 4 + 20;
    let mut label = None;
    if returned_vol & ATTR_VOL_NAME != 0 {
        if let (Some(off), Some(len)) = (u32_at(buf, at), u32_at(buf, at + 4)) {
            let start = at.saturating_add(off as i32 as usize);
            label = buf
                .get(start..start.saturating_add(len as usize))
                .map(|b| {
                    let end = b.iter().position(|c| *c == 0).unwrap_or(b.len());
                    String::from_utf8_lossy(&b[..end]).into_owned()
                })
                .filter(|l| !l.is_empty());
        }
        at += 8;
    }
    let mut uuid = None;
    if returned_vol & ATTR_VOL_UUID != 0
        && let Some(b) = buf.get(at..at + 16)
        && b.iter().any(|x| *x != 0)
    {
        let hex: Vec<String> = b.iter().map(|x| format!("{x:02X}")).collect();
        uuid = Some(format!(
            "{}-{}-{}-{}-{}",
            hex[0..4].concat(),
            hex[4..6].concat(),
            hex[6..8].concat(),
            hex[8..10].concat(),
            hex[10..16].concat()
        ));
    }
    (uuid, label)
}

const UTF8: u32 = 0x0800_0100;
const ITERATE_RECURSIVELY_TO_PARENTS: u32 = 0x1 | 0x2;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOBSDNameMatching(main_port: u32, options: u32, bsd_name: *const c_char) -> *const c_void;
    fn IOServiceGetMatchingService(main_port: u32, matching: *const c_void) -> u32;
    fn IORegistryEntrySearchCFProperty(
        entry: u32,
        plane: *const c_char,
        key: *const c_void,
        allocator: *const c_void,
        options: u32,
    ) -> *const c_void;
    fn IOObjectRelease(object: u32) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithCString(
        alloc: *const c_void,
        text: *const c_char,
        encoding: u32,
    ) -> *const c_void;
    fn CFGetTypeID(cf: *const c_void) -> usize;
    fn CFDictionaryGetTypeID() -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFDictionaryGetValue(dict: *const c_void, key: *const c_void) -> *const c_void;
    fn CFStringGetCString(text: *const c_void, buf: *mut c_char, size: isize, encoding: u32) -> u8;
    fn CFRelease(cf: *const c_void);
}

/// Solid state or rotational, from the `Medium Type` of the `Device Characteristics` of the BSD device `bsd`
/// (`disk4s1`) or one of its parents in the I/O registry. `None`: not said (disk images, some USB bridges).
fn medium_type(bsd: &str) -> Option<DeviceClass> {
    let name = CString::new(bsd).ok()?;
    // SAFETY: every pointer passed is a valid NUL-terminated string or an object this function created or was
    // handed by the call before; each created or copied object is released exactly once below, and
    // `IOServiceGetMatchingService` consumes the matching dictionary. Values got from a dictionary are borrowed and
    // used only while the dictionary is alive, after their type was checked.
    unsafe {
        let matching = IOBSDNameMatching(0, 0, name.as_ptr());
        if matching.is_null() {
            return None;
        }
        let service = IOServiceGetMatchingService(0, matching);
        if service == 0 {
            return None;
        }
        let key =
            CFStringCreateWithCString(std::ptr::null(), c"Device Characteristics".as_ptr(), UTF8);
        let medium = CFStringCreateWithCString(std::ptr::null(), c"Medium Type".as_ptr(), UTF8);
        let mut class = None;
        if !key.is_null() && !medium.is_null() {
            let found = IORegistryEntrySearchCFProperty(
                service,
                c"IOService".as_ptr(),
                key,
                std::ptr::null(),
                ITERATE_RECURSIVELY_TO_PARENTS,
            );
            if !found.is_null() {
                if CFGetTypeID(found) == CFDictionaryGetTypeID() {
                    let value = CFDictionaryGetValue(found, medium);
                    if !value.is_null() && CFGetTypeID(value) == CFStringGetTypeID() {
                        let mut buf = [0 as c_char; 64];
                        if CFStringGetCString(value, buf.as_mut_ptr(), buf.len() as isize, UTF8)
                            != 0
                        {
                            class = match CStr::from_ptr(buf.as_ptr()).to_bytes() {
                                b"Solid State" => Some(DeviceClass::SolidState),
                                b"Rotational" => Some(DeviceClass::Rotational),
                                _ => None,
                            };
                        }
                    }
                }
                CFRelease(found);
            }
        }
        if !key.is_null() {
            CFRelease(key);
        }
        if !medium.is_null() {
            CFRelease(medium);
        }
        IOObjectRelease(service);
        class
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(vol: u32, body: &[u8]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&((24 + body.len()) as u32).to_ne_bytes());
        for w in [ATTR_CMN_RETURNED_ATTRS, vol, 0, 0, 0] {
            b.extend_from_slice(&w.to_ne_bytes());
        }
        b.extend_from_slice(body);
        b
    }

    #[test]
    fn attribute_replies_are_parsed_by_what_was_returned() {
        // Name and UUID: the reference (offset from itself, length with the NUL), the UUID, then the name bytes.
        let mut body = Vec::new();
        body.extend_from_slice(&24i32.to_ne_bytes());
        body.extend_from_slice(&7u32.to_ne_bytes());
        body.extend_from_slice(&[0x58, 0x1C, 0xAE, 0x12, 0x92, 0x0E, 0x37, 0x6E]);
        body.extend_from_slice(&[0x9D, 0xF4, 0xA7, 0xCA, 0x5F, 0x4B, 0x7B, 0xBB]);
        body.extend_from_slice(b"PS ONE\0\0");
        let (uuid, label) = parse_attrs(&reply(ATTR_VOL_NAME | ATTR_VOL_UUID, &body));
        assert_eq!(
            uuid.as_deref(),
            Some("581CAE12-920E-376E-9DF4-A7CA5F4B7BBB")
        );
        assert_eq!(label.as_deref(), Some("PS ONE"));
        // A filesystem without a UUID returns the name only.
        let mut body = Vec::new();
        body.extend_from_slice(&8i32.to_ne_bytes());
        body.extend_from_slice(&4u32.to_ne_bytes());
        body.extend_from_slice(b"nas\0");
        assert_eq!(
            parse_attrs(&reply(ATTR_VOL_NAME, &body)),
            (None, Some("nas".into()))
        );
        // An all-zero UUID is none; a short or empty reply is nothing.
        assert_eq!(parse_attrs(&reply(ATTR_VOL_UUID, &[0; 16])), (None, None));
        assert_eq!(parse_attrs(&reply(ATTR_VOL_UUID, &[1; 3])), (None, None));
        assert_eq!(parse_attrs(&[]), (None, None));
    }
}

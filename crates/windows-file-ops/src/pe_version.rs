//! Minimal platform boundary for fixed PE file version resources.
use std::{ffi::c_void, io, os::windows::ffi::OsStrExt, path::Path};
#[link(name = "version")]
unsafe extern "system" {
    fn GetFileVersionInfoSizeW(filename: *const u16, handle: *mut u32) -> u32;
    fn GetFileVersionInfoW(filename: *const u16, handle: u32, len: u32, data: *mut c_void) -> i32;
    fn VerQueryValueW(
        block: *const c_void,
        sub_block: *const u16,
        value: *mut *mut c_void,
        len: *mut u32,
    ) -> i32;
}
pub fn pe_file_version(path: &Path) -> io::Result<String> {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(io::Error::other("invalid runtime path"));
    }
    wide.push(0);
    let mut handle = 0;
    // SAFETY: Wide string is NUL terminated, handle is writable.
    let len = unsafe { GetFileVersionInfoSizeW(wide.as_ptr(), &mut handle) };
    if len == 0 || len > 4 * 1024 * 1024 {
        return Err(io::Error::other("runtime has no valid version resource"));
    }
    let mut bytes = vec![0u8; len as usize];
    // SAFETY: Buffer capacity is exactly len bytes, path remains live.
    if unsafe { GetFileVersionInfoW(wide.as_ptr(), 0, len, bytes.as_mut_ptr().cast()) } == 0 {
        return Err(io::Error::other("unable to read runtime version"));
    }
    let root = [b'\\' as u16, 0];
    let mut ptr = std::ptr::null_mut();
    let mut n = 0;
    // SAFETY: Query only the validated local version resource. Pointer bounds are checked before use.
    if unsafe { VerQueryValueW(bytes.as_ptr().cast(), root.as_ptr(), &mut ptr, &mut n) } == 0
        || n < 52
        || ptr.is_null()
    {
        return Err(io::Error::other("missing PE fixed version"));
    }
    let off = (ptr as usize)
        .checked_sub(bytes.as_ptr() as usize)
        .ok_or_else(|| io::Error::other("invalid version pointer"))?;
    let data = bytes
        .get(
            off..off
                .checked_add(52)
                .ok_or_else(|| io::Error::other("version offset overflow"))?,
        )
        .ok_or_else(|| io::Error::other("invalid version size"))?;
    let word = |i: usize| u32::from_le_bytes(data[i..i + 4].try_into().unwrap());
    if word(0) != 0xfeef04bd {
        return Err(io::Error::other("invalid version signature"));
    }
    let a = word(8);
    let b = word(12);
    Ok(format!(
        "{}.{}.{}.{}",
        a >> 16,
        a & 0xffff,
        b >> 16,
        b & 0xffff
    ))
}

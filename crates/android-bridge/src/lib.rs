//! Android's JVM owns the descriptors and bitmaps for the duration of each call.
#![cfg(target_os = "android")]

use nefkon_core::decode;
use std::{ffi::c_void, fs::File, io::BufReader, os::fd::BorrowedFd, ptr};

type Handle = *mut c_void;

#[repr(C)]
#[derive(Default)]
struct Info {
    width: u32,
    height: u32,
    stride: u32,
    format: i32,
    flags: u32,
}

#[link(name = "jnigraphics")]
unsafe extern "C" {
    fn AndroidBitmap_getInfo(env: Handle, bitmap: Handle, info: *mut Info) -> i32;
    fn AndroidBitmap_lockPixels(env: Handle, bitmap: Handle, pixels: *mut Handle) -> i32;
    fn AndroidBitmap_unlockPixels(env: Handle, bitmap: Handle) -> i32;
}

// Returns the valid top-left rectangle as width << 16 | height. Zero means unsupported.
// SAFETY: JNI passes a writable, exclusively owned software bitmap and an open descriptor.
#[unsafe(no_mangle)]
unsafe extern "system" fn Java_io_github_quentincrane_nefkon_Native_decode(
    env: Handle,
    _receiver: Handle,
    fd: i32,
    bitmap: Handle,
    mode: i32,
) -> i32 {
    if fd < 0 || bitmap.is_null() {
        return 0;
    }
    std::panic::catch_unwind(|| {
        let mut info = Info::default();
        if unsafe { AndroidBitmap_getInfo(env, bitmap, &mut info) } != 0
            || info.format != 1
            || !(1..=4096).contains(&info.width)
            || !(1..=4096).contains(&info.height)
            || info.stride < info.width * 4
        {
            return 0;
        }
        // Duplicating does not extend the Kotlin borrow or transfer its ownership.
        let Ok(owned) = (unsafe { BorrowedFd::borrow_raw(fd) }).try_clone_to_owned() else {
            return 0;
        };
        let input = BufReader::new(File::from(owned));
        let decoded = match mode {
            0 => decode::small_raw_thumbnail_from(input),
            1 | 2 => decode::embedded_preview(input, mode == 2),
            _ => return 0,
        };
        let Ok(mut image) = decoded else { return 0 };
        if image.width() > info.width || image.height() > info.height {
            image = image.thumbnail(info.width, info.height);
        }
        let rgba = image.into_rgba8();
        let (width, height) = rgba.dimensions();
        if width == 0 || height == 0 {
            return 0;
        }
        let mut pixels = ptr::null_mut();
        // All fallible work happens before locking. Copy only the valid rectangle by stride.
        unsafe {
            if AndroidBitmap_lockPixels(env, bitmap, &mut pixels) != 0 {
                return 0;
            }
            for (y, row) in rgba.as_raw().chunks_exact(width as usize * 4).enumerate() {
                ptr::copy_nonoverlapping(
                    row.as_ptr(),
                    pixels.cast::<u8>().add(y * info.stride as usize),
                    row.len(),
                );
            }
            if AndroidBitmap_unlockPixels(env, bitmap) != 0 {
                return 0;
            }
        }
        ((width << 16) | height) as i32
    })
    .unwrap_or(0)
}

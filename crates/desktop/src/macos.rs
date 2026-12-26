use super::Screen;
use std::{
    ffi::{CString, c_char},
    os::unix::ffi::OsStrExt,
    path::Path,
};

unsafe extern "C" {
    fn nk_jpeg_thumbnail(path: *const c_char, rgba: *mut u8, edge: usize, size: *mut usize)
    -> bool;
    fn nk_screens(out: *mut i32, capacity: usize) -> usize;
    fn nk_window(name: *const c_char, rect: *mut i32, move_it: bool) -> bool;
}

/// Returns oriented, tightly packed RGBA8 for gallery use only.
pub fn jpeg_thumbnail(path: &Path) -> Option<([usize; 2], Vec<u8>)> {
    const EDGE: usize = 200;
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut rgba = vec![0; EDGE * EDGE * 4];
    let mut size = [0; 2];
    // SAFETY: the synchronous decoder checks both dimensions against EDGE
    // before drawing. No buffer is retained beyond the call.
    if !unsafe { nk_jpeg_thumbnail(path.as_ptr(), rgba.as_mut_ptr(), EDGE, size.as_mut_ptr()) } {
        return None;
    }
    rgba.truncate(size[0] * size[1] * 4);
    Some((size, rgba))
}

pub fn screens() -> Vec<Screen> {
    // SAFETY: zero capacity only queries the count. The second call writes
    // at most capacity rectangles, even if a display connects in between.
    let count = unsafe { nk_screens(std::ptr::null_mut(), 0) };
    let mut bounds = vec![[0i32; 4]; count];
    let actual = unsafe { nk_screens(bounds.as_mut_ptr().cast(), count) };
    bounds.truncate(actual);
    bounds
        .into_iter()
        .enumerate()
        .map(|(i, work)| Screen {
            work,
            primary: i == 0,
        })
        .collect()
}

fn window(title: &str, bounds: &mut [i32; 4], move_it: bool) -> bool {
    let Ok(name) = CString::new(title) else {
        return false;
    };
    // SAFETY: both pointers stay live for this synchronous main-thread call.
    unsafe { nk_window(name.as_ptr(), bounds.as_mut_ptr(), move_it) }
}

pub fn rect(title: &str) -> Option<[i32; 4]> {
    let mut bounds = [0; 4];
    window(title, &mut bounds, false).then_some(bounds)
}

pub fn move_window(title: &str, mut bounds: [i32; 4]) -> bool {
    window(title, &mut bounds, true)
}

/// Refresh command availability and drain the native photo menu on the UI thread.
pub fn photo_menu(title: &str, copy: bool, paste: bool) -> (bool, bool) {
    unsafe extern "C" {
        fn nk_photo_menu(name: *const c_char, copy: bool, paste: bool) -> u8;
    }
    let Ok(title) = CString::new(title) else {
        return (false, false);
    };
    // SAFETY: AppKit consumes this string synchronously, retaining only a
    // weak window reference. Calls off the main thread are ignored.
    let actions = unsafe { nk_photo_menu(title.as_ptr(), copy, paste) };
    (actions & 1 != 0, actions & 2 != 0)
}

pub fn raw_available() -> bool {
    unsafe extern "C" {
        fn nk_raw_available() -> bool;
    }
    // SAFETY: checks only the current OS version.
    unsafe { nk_raw_available() }
}

/// Develop an oriented sRGB16 image. A zero edge requests full resolution.
pub fn raw_rgb16(path: &Path, edge: u32) -> Option<([u32; 2], Vec<u16>)> {
    use std::ffi::c_void;
    unsafe extern "C" {
        fn nk_raw_open(path: *const c_char, edge: u32, size: *mut usize) -> *mut c_void;
        fn nk_raw_render(handle: *mut c_void, rgba: *mut u16, length: usize) -> bool;
    }
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut size = [0; 2];
    // SAFETY: the URL is copied synchronously. The native side caps dimensions
    // at 32768 and area at 100 MP before returning the retained image.
    let image = unsafe { nk_raw_open(path.as_ptr(), edge, size.as_mut_ptr()) };
    if image.is_null() {
        return None;
    }
    let pixels = size[0] * size[1];
    let mut buf = Vec::new();
    if buf.try_reserve_exact(pixels * 4).is_err() {
        // SAFETY: null destination releases the retained image without rendering.
        unsafe {
            nk_raw_render(image, std::ptr::null_mut(), 0);
        }
        return None;
    }
    buf.resize(pixels * 4, 0);
    // SAFETY: consumes the retained image exactly once, checks the destination
    // length and waits for the render task to finish before returning.
    if !unsafe { nk_raw_render(image, buf.as_mut_ptr(), buf.len()) } {
        return None;
    }
    for i in 0..pixels {
        buf.copy_within(i * 4..i * 4 + 3, i * 3);
    }
    buf.truncate(pixels * 3);
    Some((size.map(|n| n as u32), buf))
}

/// Subsample only the JPEG payload of a RAW. Orientation comes from the outer TIFF.
pub fn embedded_preview(jpeg: &[u8], edge: usize) -> Option<([u32; 2], Vec<u8>)> {
    unsafe extern "C" {
        fn nk_embedded(
            data: *const u8,
            len: usize,
            rgba: *mut u8,
            edge: usize,
            size: *mut usize,
        ) -> bool;
    }
    if !(1..=2048).contains(&edge) || !jpeg.starts_with(&[0xff, 0xd8, 0xff]) {
        return None;
    }
    let mut rgba = vec![0; edge * edge * 4];
    let mut size = [0; 2];
    // SAFETY: the compressed data and output live until the synchronous call
    // returns. The decoder bounds both dimensions before drawing.
    if !unsafe {
        nk_embedded(
            jpeg.as_ptr(),
            jpeg.len(),
            rgba.as_mut_ptr(),
            edge,
            size.as_mut_ptr(),
        )
    } {
        return None;
    }
    rgba.truncate(size[0] * size[1] * 4);
    Some((size.map(|n| n as u32), rgba))
}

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

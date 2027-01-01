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

/// Read the macOS accessibility preference without changing it. The native
/// bridge reports unknown when it cannot query AppKit on the UI thread.
pub fn client_area_animations_enabled() -> Option<bool> {
    unsafe extern "C" {
        fn nk_reduced_motion() -> i32;
    }
    // SAFETY: no argument or retained reference; AppKit rejects off-main-thread calls.
    match unsafe { nk_reduced_motion() } {
        0 => Some(true),
        1 => Some(false),
        _ => None,
    }
}

/// Matches NKWindowState in macos_titlebar.m. Values are copied by AppKit.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct WindowState {
    pub studio: bool,
    pub toolbar: bool,
    pub menus: bool,
    pub focus: bool,
    pub enabled: bool,
    pub selected: bool,
    pub paste: bool,
    pub edited: bool,
    pub page: u8,
    pub left: bool,
    pub right: bool,
    pub browser_docked: bool,
    pub inspector_docked: bool,
    pub undo: bool,
    pub redo: bool,
    pub rotate: bool,
    pub hidden: u8,
    pub file: bool,
    pub count: usize,
}
#[derive(Default)]
pub struct Titlebar {
    last: Option<WindowState>,
    path: std::path::PathBuf,
    status: String,
}
impl Titlebar {
    /// Must run on the UI thread before the first native viewport is created.
    /// Changes only this application's AppKit automatic tab policy.
    pub fn disable_automatic_window_tabbing() {
        unsafe extern "C" {
            fn nk_disable_automatic_window_tabbing();
        }
        // SAFETY: no raw arguments; the native bridge checks the main thread.
        unsafe { nk_disable_automatic_window_tabbing() }
    }

    pub fn separate_settings(&self) -> bool {
        unsafe extern "C" {
            fn nk_separate_settings() -> bool;
        }
        // SAFETY: no raw arguments, and AppKit checks the UI thread.
        unsafe { nk_separate_settings() }
    }

    /// Page order mirrors Page::ALL. None selects the embedded tab strip.
    pub fn settings_page(&self, page: u8, save: &mut bool) -> Option<u8> {
        unsafe extern "C" {
            fn nk_settings_page(current: u8, save: *mut bool) -> u8;
        }
        // SAFETY: AppKit checks the main thread and uses the flag synchronously.
        let selected = unsafe { nk_settings_page(page, save) };
        (selected != u8::MAX).then_some(selected)
    }

    pub fn customize(&self) {
        unsafe extern "C" {
            fn nk_customize_toolbar();
        }
        // SAFETY: no raw arguments. AppKit checks the main thread and active window.
        unsafe { nk_customize_toolbar() };
    }

    /// Only send changes to the native controls. Draining an idle event queue
    /// does not allocate, update the toolbar, read a file, or schedule a frame.
    pub fn update(&mut self, state: WindowState, path: &Path, status: &str) -> (bool, String) {
        unsafe extern "C" {
            fn nk_titlebar(
                name: *const c_char,
                state: *const WindowState,
                path: *const c_char,
                status: *const c_char,
                action: *mut u8,
                capacity: usize,
            ) -> bool;
        }
        let new_path = self.last.is_none_or(|last| last.file != state.file) || self.path != path;
        let changed = new_path || self.last != Some(state) || self.status != status;
        let file =
            new_path.then(|| CString::new(path.to_string_lossy().as_bytes()).unwrap_or_default());
        let message = changed.then(|| CString::new(status).unwrap_or_default());
        let mut action = [0; 32];
        // SAFETY: no references escape the synchronous main-thread call.
        // All strings are nul-terminated and the output capacity is exact.
        let active = unsafe {
            nk_titlebar(
                c"NefKon".as_ptr(),
                if changed { &state } else { std::ptr::null() },
                file.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                message.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                action.as_mut_ptr(),
                action.len(),
            )
        };
        if active || !state.studio {
            if new_path {
                self.path = path.to_owned();
            }
            if changed {
                self.status.clear();
                self.status.push_str(status);
            }
            self.last = Some(state);
        } else {
            self.last = None;
        }
        let end = action.iter().position(|&v| v == 0).unwrap_or(0);
        (active, String::from_utf8_lossy(&action[..end]).into_owned())
    }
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
    raw_rgb16_with_dimensions(path, edge).map(|(size, _, pixels)| (size, pixels))
}

/// Oriented output size, native sensor raster size, and RGB16 samples.
pub fn raw_rgb16_with_dimensions(path: &Path, edge: u32) -> Option<([u32; 2], [u32; 2], Vec<u16>)> {
    raw_rgb16_impl(path, edge, edge == 0)
}

fn raw_rgb16_impl(path: &Path, edge: u32, shrink: bool) -> Option<([u32; 2], [u32; 2], Vec<u16>)> {
    use std::ffi::c_void;
    unsafe extern "C" {
        fn nk_raw_open(path: *const c_char, edge: u32, size: *mut usize) -> *mut c_void;
        fn nk_raw_render(handle: *mut c_void, rgba: *mut u16, length: usize) -> bool;
    }
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut size = [0; 4];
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
    pack_rgb16(&mut buf)?;
    // In-place conversion leaves the former alpha channel in spare capacity.
    // Release it before Prepared retains this buffer: on Apple Silicon a
    // full 20 MP RAW otherwise keeps 39.4 MiB of unused allocation alive.
    // Leave the frequently rebuilt preview allocation unchanged; reducing
    // its smaller capacity did not show a clear latency benefit on M4.
    if shrink {
        buf.shrink_to_fit();
    }
    let [w, h, nw, nh] = size.map(|n| n as u32);
    Some(([w, h], [nw, nh], buf))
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

fn pack_rgb16(buf: &mut Vec<u16>) -> Option<()> {
    unsafe extern "C" {
        fn nk_pack_rgb16(rgba: *mut u16, pixels: usize) -> bool;
    }
    let pixels = buf.len() / 4;
    // SAFETY: buffer contains at least four u16s per pixel, exclusively
    // borrowed until the synchronous in-place compaction completes.
    if pixels == 0 || !unsafe { nk_pack_rgb16(buf.as_mut_ptr(), pixels) } {
        return None;
    }
    buf.truncate(pixels * 3);
    Some(())
}

/// Rotate four-channel pixels without changing color space or alpha.
pub fn rotate_rgba(src: &[u8], dst: &mut [u8], [w, h]: [u32; 2], clockwise: bool) -> bool {
    unsafe extern "C" {
        fn nk_rotate_rgba(
            src: *const u8,
            dst: *mut u8,
            w: usize,
            h: usize,
            clockwise: bool,
        ) -> bool;
    }
    let (w, h) = (w as usize, h as usize);
    if w == 0
        || h == 0
        || w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(src.len())
        || dst.len() != src.len()
    {
        return false;
    }
    // SAFETY: two distinct, equally sized packed images with checked extents.
    unsafe { nk_rotate_rgba(src.as_ptr(), dst.as_mut_ptr(), w, h, clockwise) }
}

#[test]
fn accelerate_preserves_channels_and_corner_positions() {
    for n in [1, 3, 12, 17, 513, 100003] {
        let mut pixels: Vec<u16> = (0..n * 4).map(|i| (i * 109) as u16).collect();
        let expected: Vec<u16> = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| p[..3].iter().copied())
            .collect();
        pack_rgb16(&mut pixels).unwrap();
        assert_eq!(pixels, expected);
    }
    let src: Vec<u8> = (0..24).collect();
    for (cw, order) in [(true, [3, 0, 4, 1, 5, 2]), (false, [2, 5, 1, 4, 0, 3])] {
        let mut got = [0u8; 24];
        assert!(rotate_rgba(&src, &mut got, [3, 2], cw));
        for (p, i) in got.as_chunks::<4>().0.iter().zip(order) {
            assert_eq!(p, &src[4 * i..4 * i + 4]);
        }
    }
    assert!(!rotate_rgba(&src, &mut [0; 24], [4, 2], false));
    assert!(!rotate_rgba(&src, &mut [0; 23], [3, 2], true));
}

#[test]
#[ignore = "requires a local RAW supported by Core Image"]
fn mac_native_raw_capacity_cost() {
    use std::hash::{Hash, Hasher};
    let file = std::path::PathBuf::from(std::env::var_os("NEFKON_BENCH_NEF").unwrap());
    unsafe extern "C" {
        fn malloc_size(p: *const std::ffi::c_void) -> usize;
    }
    for edge in [2048, 0] {
        let mut expected = None;
        for i in 0..10 {
            // Alternate execution order pair-by-pair to reduce warm-up bias.
            let shrink = (i % 4 == 1) || (i % 4 == 2);
            let start = std::time::Instant::now();
            let (size, native, pixels) = raw_rgb16_impl(&file, edge, shrink).unwrap();
            let duration = start.elapsed();
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            size.hash(&mut hasher);
            native.hash(&mut hasher);
            pixels.hash(&mut hasher);
            let hash = hasher.finish();
            if let Some(expected) = expected {
                assert_eq!(hash, expected);
            } else {
                expected = Some(hash);
            }
            // SAFETY: Rust uses the system allocator on macOS. This live
            // allocation is nonempty and owned for the duration of the call.
            let usable = unsafe { malloc_size(pixels.as_ptr().cast()) };
            println!(
                "edge={edge} run={i} shrink={shrink} size={size:?} ms={:.3} capacity={} allocation={} hash={hash:016x}",
                duration.as_secs_f64() * 1e3,
                pixels.capacity() * 2,
                usable
            );
        }
        let (size, native, base) = raw_rgb16_impl(&file, edge, false).unwrap();
        let (new_size, new_native, actual) = raw_rgb16_with_dimensions(&file, edge).unwrap();
        assert_eq!((size, native), (new_size, new_native));
        if edge == 0 {
            assert_eq!(actual.capacity(), actual.len());
        } else {
            assert_eq!(actual.capacity(), base.capacity());
        }
        assert!(base == actual, "RGB16 values differ for edge={edge}");
    }
}

#[test]
fn native_toolbar_ignores_repeated_status_and_history_updates() {
    unsafe extern "C" {
        fn nk_toolbar_requires_update(a: *const WindowState, b: *const WindowState) -> bool;
    }
    let base = WindowState {
        studio: true,
        toolbar: true,
        enabled: true,
        selected: true,
        browser_docked: true,
        inspector_docked: true,
        page: 1,
        count: 3,
        ..Default::default()
    };
    let changed = |next: WindowState| {
        // SAFETY: layout matches the C definition and both values are alive.
        unsafe { nk_toolbar_requires_update(&base, &next) }
    };
    assert!(!changed(base));
    assert!(!changed(WindowState {
        edited: true,
        undo: true,
        redo: true,
        paste: true,
        menus: true,
        left: true,
        right: true,
        rotate: true,
        file: true,
        count: 4,
        ..base
    }));
    for next in [
        WindowState {
            studio: false,
            ..base
        },
        WindowState {
            toolbar: false,
            ..base
        },
        WindowState {
            focus: true,
            ..base
        },
        WindowState {
            enabled: false,
            ..base
        },
        WindowState {
            selected: false,
            ..base
        },
        WindowState { page: 2, ..base },
        WindowState {
            browser_docked: false,
            ..base
        },
        WindowState {
            inspector_docked: false,
            ..base
        },
        WindowState { hidden: 1, ..base },
        WindowState { count: 0, ..base },
    ] {
        assert!(changed(next));
    }
}

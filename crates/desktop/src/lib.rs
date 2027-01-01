//! Desktop work areas, own-process window positioning and local audio.
//! All application and image processing code keeps forbid(unsafe_code).
#![deny(unsafe_op_in_unsafe_fn)]
#[cfg_attr(target_os = "macos", path = "audio_macos.rs")]
pub mod audio;
pub mod printer;

/// Enumerate drive letters without probing the media or waking network shares.
pub fn drive_letters() -> u32 {
    #[cfg(windows)]
    // SAFETY: GetLogicalDrives takes no arguments and returns a bit mask by value.
    unsafe {
        windows_sys::Win32::Storage::FileSystem::GetLogicalDrives()
    }
    #[cfg(not(windows))]
    {
        0
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    pub work: [i32; 4],
    pub primary: bool,
}
#[cfg(target_os = "windows")]
mod native {
    use super::Screen;
    use std::ffi::c_void;
    type Handle = *mut c_void;
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct Rect {
        l: i32,
        t: i32,
        r: i32,
        b: i32,
    }
    impl Rect {
        fn array(self) -> [i32; 4] {
            [self.l, self.t, self.r - self.l, self.b - self.t]
        }
    }
    #[repr(C)]
    struct MonitorInfo {
        size: u32,
        monitor: Rect,
        work: Rect,
        flags: u32,
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumDisplayMonitors(
            hdc: Handle,
            clip: *const Rect,
            callback: unsafe extern "system" fn(Handle, Handle, *mut Rect, isize) -> i32,
            data: isize,
        ) -> i32;
        fn GetMonitorInfoW(m: Handle, info: *mut MonitorInfo) -> i32;
        fn EnumWindows(
            callback: unsafe extern "system" fn(Handle, isize) -> i32,
            data: isize,
        ) -> i32;
        fn GetWindowThreadProcessId(h: Handle, p: *mut u32) -> u32;
        fn IsWindowVisible(h: Handle) -> i32;
        fn IsZoomed(h: Handle) -> i32;
        fn IsIconic(h: Handle) -> i32;
        fn GetWindowTextW(h: Handle, s: *mut u16, n: i32) -> i32;
        fn GetWindowRect(h: Handle, r: *mut Rect) -> i32;
        fn SetWindowPos(
            h: Handle,
            after: Handle,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
    }
    // Native Snap Layout integration is deliberately limited to the maximum/restore
    // hit target. Do not replace winit's procedure or change the window styles.
    #[repr(C)]
    #[derive(Default)]
    struct Point {
        x: i32,
        y: i32,
    }
    type SubclassProc = unsafe extern "system" fn(Handle, u32, usize, isize, usize, usize) -> isize;
    #[link(name = "comctl32")]
    unsafe extern "system" {
        fn SetWindowSubclass(h: Handle, cb: SubclassProc, id: usize, data: usize) -> i32;
        fn RemoveWindowSubclass(h: Handle, cb: SubclassProc, id: usize) -> i32;
        fn DefSubclassProc(h: Handle, msg: u32, wp: usize, lp: isize) -> isize;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThreadId() -> u32;
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetClientRect(h: Handle, r: *mut Rect) -> i32;
        fn ScreenToClient(h: Handle, p: *mut Point) -> i32;
        fn GetWindowLongW(h: Handle, index: i32) -> i32;
        fn GetCursorPos(p: *mut Point) -> i32;
        fn GetDpiForSystem() -> u32;
        fn MonitorFromPoint(p: Point, flags: u32) -> Handle;
        fn SystemParametersInfoW(action: u32, param: u32, data: *mut c_void, flags: u32) -> i32;
        fn WindowFromPoint(p: Point) -> Handle;
        fn InvalidateRect(h: Handle, rect: *const Rect, erase: i32) -> i32;
        fn TrackMouseEvent(event: *mut TrackMouse) -> i32;
    }
    #[repr(C)]
    struct TrackMouse {
        size: u32,
        flags: u32,
        hwnd: Handle,
        hover_time: u32,
    }
    const SNAP_SUBCLASS: usize = 0x4E45464B;
    const WM_NCHITTEST: u32 = 0x84;
    const WM_NCDESTROY: u32 = 0x82;
    const WM_NCMOUSEMOVE: u32 = 0xA0;
    const WM_NCMOUSELEAVE: u32 = 0x2A2;
    const HTMAXBUTTON: isize = 9;
    // Right-relative geometry keeps hit testing aligned even during a resize.
    // Four unsigned 16-bit distances are packed into subclass data (no heap or pointer).
    fn pack_snap_rect(r: [i32; 4]) -> Option<usize> {
        if usize::BITS < 64 || r[0] <= r[2] || r[3] <= r[1] {
            return None;
        }
        let values = r.map(u16::try_from);
        let [Ok(a), Ok(b), Ok(c), Ok(d)] = values else {
            return None;
        };
        usize::try_from(u64::from(a) | u64::from(b) << 16 | u64::from(c) << 32 | u64::from(d) << 48)
            .ok()
    }
    fn unpack_snap_rect(data: usize, client: Rect) -> Rect {
        let d = data as u64;
        Rect {
            l: client.r - (d as u16 as i32),
            t: client.t + ((d >> 16) as u16 as i32),
            r: client.r - ((d >> 32) as u16 as i32),
            b: client.t + ((d >> 48) as u16 as i32),
        }
    }
    fn contains(r: Rect, p: &Point) -> bool {
        p.x >= r.l && p.x < r.r && p.y >= r.t && p.y < r.b
    }
    fn snap_target(h: Handle, data: usize, mut p: Point) -> bool {
        let mut client = Rect::default();
        // SAFETY: HWND is owned by the subclass/current process; output buffers are valid.
        // Fullscreen/non-resizable windows have no WS_MAXIMIZEBOX / WS_SIZEBOX.
        let style = unsafe { GetWindowLongW(h, -16) } as u32;
        if style & 0x0001_0000 == 0 || style & 0x0004_0000 == 0 {
            return false;
        }
        if unsafe { GetClientRect(h, &mut client) } == 0
            || unsafe { ScreenToClient(h, &mut p) } == 0
        {
            return false;
        }
        contains(client, &p) && contains(unpack_snap_rect(data, client), &p)
    }
    // SAFETY: Installed only on the current GUI thread. No Rust pointers, allocations, locks,
    // egui calls, or retained stack references in this native callback.
    unsafe extern "system" fn snap_cb(
        h: Handle,
        msg: u32,
        wp: usize,
        lp: isize,
        id: usize,
        data: usize,
    ) -> isize {
        if msg == WM_NCHITTEST {
            // GET_X/Y_LPARAM sign extension for monitors with negative coordinates.
            let p = Point {
                x: lp as i16 as i32,
                y: (lp >> 16) as i16 as i32,
            };
            if snap_target(h, data, p) {
                return HTMAXBUTTON;
            }
        } else if msg == WM_NCMOUSEMOVE && wp as isize == HTMAXBUTTON {
            let mut tracking = TrackMouse {
                size: std::mem::size_of::<TrackMouse>() as u32,
                flags: 0x12,
                hwnd: h,
                hover_time: 0,
            };
            // SAFETY: initialized TRACKMOUSEEVENT with TME_NONCLIENT | TME_LEAVE.
            unsafe {
                TrackMouseEvent(&mut tracking);
                InvalidateRect(h, std::ptr::null(), 0);
            }
        } else if msg == WM_NCMOUSELEAVE {
            // SAFETY: request a paint after pointer leaves the non-client region.
            unsafe {
                InvalidateRect(h, std::ptr::null(), 0);
            }
        } else if msg == WM_NCDESTROY {
            // SAFETY: remove exactly this callback, not winit's window procedure.
            unsafe {
                RemoveWindowSubclass(h, snap_cb, id);
            }
        }
        // SAFETY: always continue the existing subclass chain. Windows owns native
        // maximize click and Snap Layout processing; no synthetic input or UI events.
        unsafe { DefSubclassProc(h, msg, wp, lp) }
    }
    pub fn configure_snap_target(title: &str, rect: Option<[i32; 4]>) -> Option<bool> {
        let h = hwnd(title)?;
        // SAFETY: Windows subclass helpers must execute on the owning GUI thread.
        if unsafe { GetWindowThreadProcessId(h, std::ptr::null_mut()) }
            != unsafe { GetCurrentThreadId() }
        {
            return Some(false);
        }
        let Some(data) = rect.and_then(pack_snap_rect) else {
            // SAFETY: exact own same-thread HWND; remove this one callback only.
            unsafe {
                RemoveWindowSubclass(h, snap_cb, SNAP_SUBCLASS);
            }
            return Some(false);
        };
        // Attribute 33 is only supported on Windows 11+. Keep Win10 and failed DWM
        // configurations on the existing egui maximize click behavior.
        if rounded_window_preference(title).is_none() {
            return Some(false);
        }
        // SAFETY: the callback and ID are constant, data is a packed integer, and
        // repeated calls update the data associated with the same subclass instance.
        Some(unsafe { SetWindowSubclass(h, snap_cb, SNAP_SUBCLASS, data) } != 0)
    }

    #[link(name = "shcore")]
    unsafe extern "system" {
        fn GetScaleFactorForMonitor(h: Handle, factor: *mut i32) -> i32;
    }
    pub fn screen_dpi_scale(work: [i32; 4]) -> f32 {
        // SAFETY: MonitorFromPoint maps the center of a physical workarea to its
        // closest HMONITOR. GetScaleFactorForMonitor returns a scale percentage.
        let p = Point {
            x: work[0].saturating_add(work[2] / 2),
            y: work[1].saturating_add(work[3] / 2),
        };
        let monitor = unsafe { MonitorFromPoint(p, 2) };
        let mut factor = 0;
        if !monitor.is_null()
            && unsafe { GetScaleFactorForMonitor(monitor, &mut factor) } >= 0
            && (50..=800).contains(&factor)
        {
            factor as f32 / 100.
        } else {
            primary_dpi_scale()
        }
    }
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            hwnd: Handle,
            verb: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show: i32,
        ) -> Handle;
    }
    fn reserved_shell_component(part: &[u16]) -> bool {
        let text = String::from_utf16_lossy(part);
        let stem = text
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end_matches(' ')
            .to_ascii_uppercase();
        matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$" | "CONIN$" | "CONOUT$"
        ) || ["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(prefix).is_some_and(|suffix| {
                matches!(
                    suffix,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        })
    }
    fn shell_path(path: &std::path::Path) -> std::io::Result<Vec<u16>> {
        use std::os::windows::ffi::OsStrExt;
        let input: Vec<_> = path.as_os_str().encode_wide().collect();
        if input.contains(&0) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "path contains NUL",
            ));
        }
        // File I/O accepts extended syntax, Explorer/registered app often doesn't.
        // Strip only ordinary verbatim DOS and UNC forms; don't reinterpret device/volume syntax.
        let dos: Vec<_> = r"\\?\".encode_utf16().collect();
        let unc: Vec<_> = r"\\?\UNC\".encode_utf16().collect();
        let device: Vec<_> = r"\\.\".encode_utf16().collect();
        if input.starts_with(&device) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "device namespace is not a shell file",
            ));
        }
        let unc_prefix = input.get(..unc.len()).is_some_and(|p| {
            p.iter()
                .zip(&unc)
                .all(|(&a, &b)| a == b || (97..=122).contains(&a) && a - 32 == b)
        });
        let mut output = if unc_prefix {
            let mut v = vec![92, 92];
            v.extend(&input[unc.len()..]);
            v
        } else if input.starts_with(&dos) && input.get(5) == Some(&58) && input.get(6) == Some(&92)
        {
            input[dos.len()..].to_vec()
        } else if input.starts_with(&dos) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "unsupported extended shell path",
            ));
        } else {
            input
        };
        // A verbatim path can refer to names the ordinary shell normalizes away.
        // Refuse them rather than direct the shell to a different file.
        if output
            .split(|c| *c == 92 || *c == 47)
            .any(|part| matches!(part.last(), Some(32 | 46)) || reserved_shell_component(part))
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "shell cannot safely normalize trailing dot/space or DOS device alias",
            ));
        }
        output.push(0);
        Ok(output)
    }
    pub fn open_shell_path(path: &std::path::Path) -> std::io::Result<()> {
        let absolute = std::path::absolute(path)?;
        let file = shell_path(&absolute)?;
        // SAFETY: null optional args and a live, NUL-terminated UTF16 path. No
        // command shell or string-built command line; Windows selects association.
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                std::ptr::null(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
            )
        } as isize;
        if result > 32 {
            Ok(())
        } else {
            Err(std::io::Error::other(format!(
                "Windows shell failed to open the path ({result})"
            )))
        }
    }
    #[cfg(test)]
    #[test]
    fn shell_dos_unc_paths_preserve_unicode_and_refuse_ambiguous_names() {
        use std::path::Path;
        let decode = |s| {
            String::from_utf16_lossy(&shell_path(Path::new(s)).unwrap())
                .trim_end_matches('\0')
                .to_owned()
        };
        assert_eq!(
            decode(r"\\?\C:\照片\我的 视频.mp4"),
            r"C:\照片\我的 视频.mp4"
        );
        assert_eq!(
            decode(r"\\?\UNC\SERVER\share\照片.mp4"),
            r"\\SERVER\share\照片.mp4"
        );
        assert!(shell_path(Path::new(r"\\?\C:\file.")).is_err());
        assert!(shell_path(Path::new(r"\\?\Volume{abc}\a")).is_err());
        // Reserved DOS device names are normal names under verbatim NT paths;
        // stripping the prefix must not reinterpret them as devices.
        for path in [
            r"\\?\C:\NUL.jpg",
            r"\\?\C:\Aux\image.jpg",
            r"\\?\C:\COM1.tif",
            r"\\?\C:\LPT².jpg",
            r"\\?\C:\CONIN$",
            r"\\.\NUL",
        ] {
            assert!(shell_path(Path::new(path)).is_err(), "{path}");
        }
        assert_eq!(
            decode(r"\\?\unc\SERVER\share\照片.mp4"),
            r"\\SERVER\share\照片.mp4"
        );
    }
    pub fn primary_dpi_scale() -> f32 {
        // SAFETY: read-only Win32 query, no input pointers.
        (unsafe { GetDpiForSystem() } as f32 / 96.).max(1.)
    }
    /// Read the OS cursor, transformed into the exact current process window's
    /// client coordinates. Unlike the queued GUI hover position, this remains
    /// current when a pointer move and wheel message arrive in adjacent frames.
    pub fn window_pointer_client(title: &str) -> Option<[i32; 2]> {
        let h = hwnd(title)?;
        let mut p = Point::default();
        // SAFETY: output is a valid Point and the HWND belongs to this process.
        if unsafe { GetCursorPos(&mut p) } == 0 || unsafe { ScreenToClient(h, &mut p) } == 0 {
            return None;
        }
        Some([p.x, p.y])
    }
    pub fn snap_target_hovered(title: &str, rect: [i32; 4]) -> bool {
        let Some(h) = hwnd(title) else {
            return false;
        };
        let Some(data) = pack_snap_rect(rect) else {
            return false;
        };
        let mut p = Point::default();
        // SAFETY: query pointer; WindowFromPoint prevents hover behind other windows.
        if unsafe { GetCursorPos(&mut p) } == 0 {
            return false;
        }
        if unsafe { WindowFromPoint(Point { x: p.x, y: p.y }) } != h {
            return false;
        }
        snap_target(h, data, p)
    }
    #[cfg(all(test, target_pointer_width = "64"))]
    mod snap_tests {
        use super::*;
        #[test]
        fn right_relative_snap_rect_tracks_resize_and_excludes_other_buttons() {
            let data = pack_snap_rect([92, 5, 46, 32]).unwrap();
            for width in [640, 1920] {
                let client = Rect {
                    l: 0,
                    t: 0,
                    r: width,
                    b: 480,
                };
                let r = unpack_snap_rect(data, client);
                assert!(contains(
                    r,
                    &Point {
                        x: width - 69,
                        y: 16
                    }
                ));
                assert!(!contains(
                    r,
                    &Point {
                        x: width - 23,
                        y: 16
                    }
                ));
                assert!(!contains(
                    r,
                    &Point {
                        x: width - 115,
                        y: 16
                    }
                ));
                assert!(!contains(
                    r,
                    &Point {
                        x: width - 69,
                        y: 2
                    }
                ));
            }
            assert!(pack_snap_rect([-1, 0, 0, 20]).is_none());
            assert!(pack_snap_rect([4, 0, 4, 20]).is_none());
        }
    }
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWCP_ROUND: i32 = 2;
    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(h: Handle, attribute: u32, value: *const c_void, size: u32)
        -> i32;
        fn DwmGetWindowAttribute(h: Handle, attribute: u32, value: *mut c_void, size: u32) -> i32;
    }
    // SAFETY: Windows invokes this callback synchronously with the caller-owned Vec pointer.
    unsafe extern "system" fn monitor_cb(m: Handle, _: Handle, _: *mut Rect, data: isize) -> i32 {
        let mut info = MonitorInfo {
            size: std::mem::size_of::<MonitorInfo>() as u32,
            monitor: Rect::default(),
            work: Rect::default(),
            flags: 0,
        };
        // SAFETY: initialized MONITORINFO has exactly the ABI size and a writable address.
        if unsafe { GetMonitorInfoW(m, &mut info) } != 0 {
            unsafe { &mut *(data as *mut Vec<Screen>) }.push(Screen {
                work: info.work.array(),
                primary: info.flags & 1 != 0,
            });
        }
        1
    }
    pub fn screens() -> Vec<Screen> {
        let mut out = Vec::<Screen>::new();
        // SAFETY: no clipping or HDC, callback accepts live Vec for this synchronous call.
        unsafe {
            EnumDisplayMonitors(
                std::ptr::null_mut(),
                std::ptr::null(),
                monitor_cb,
                (&mut out as *mut Vec<Screen>) as isize,
            );
        }
        out.sort_by_key(|s| (s.work[0], s.work[1]));
        out
    }
    struct Find<'a> {
        title: &'a str,
        hwnd: Handle,
    }
    // SAFETY: EnumWindows invokes synchronously; the caller-owned Find remains live.
    unsafe extern "system" fn window_cb(h: Handle, data: isize) -> i32 {
        // SAFETY: caller is the synchronous EnumWindows invocation below.
        let f = unsafe { &mut *(data as *mut Find<'_>) };
        let mut pid = 0;
        // SAFETY: local PID variable is writable; hwnd received from the OS.
        unsafe {
            GetWindowThreadProcessId(h, &mut pid);
        }
        if pid != std::process::id() || unsafe { IsWindowVisible(h) } == 0 {
            return 1;
        }
        // SAFETY: buffer is writable and length is supplied in UTF-16 units.
        let mut name = [0u16; 256];
        let n = unsafe { GetWindowTextW(h, name.as_mut_ptr(), name.len() as i32) };
        if n > 0 && String::from_utf16_lossy(&name[..n as usize]) == f.title {
            f.hwnd = h;
            0
        } else {
            1
        }
    }
    fn hwnd(title: &str) -> Option<Handle> {
        let mut f = Find {
            title,
            hwnd: std::ptr::null_mut(),
        };
        // SAFETY: stack Find lives until enumeration returns and the callback never retains it.
        unsafe {
            EnumWindows(window_cb, (&mut f as *mut Find<'_>) as isize);
        }
        (!f.hwnd.is_null()).then_some(f.hwnd)
    }
    pub fn client_area_animations_enabled() -> Option<bool> {
        const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
        let mut enabled = 0i32;
        // SAFETY: SPI_GETCLIENTAREAANIMATION reads a system bool into the caller's
        // initialized writable BOOL buffer. This never modifies OS settings.
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                (&mut enabled as *mut i32).cast(),
                0,
            )
        };
        (ok != 0).then_some(enabled != 0)
    }
    pub fn prefer_rounded_window(title: &str) -> Option<bool> {
        let h = hwnd(title)?;
        let preference = DWMWCP_ROUND;
        // SAFETY: exact-title own-process visible HWND; pointer references an initialized
        // DWM_WINDOW_CORNER_PREFERENCE (32-bit enum). Unsupported OS returns a failure HRESULT.
        let hr = unsafe {
            DwmSetWindowAttribute(
                h,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&preference as *const i32).cast(),
                std::mem::size_of::<i32>() as u32,
            )
        };
        Some(hr >= 0)
    }
    pub fn rounded_window_preference(title: &str) -> Option<bool> {
        let h = hwnd(title)?;
        let mut preference = 0i32;
        // SAFETY: same owned HWND lookup; writable enum-sized output buffer.
        let hr = unsafe {
            DwmGetWindowAttribute(
                h,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&mut preference as *mut i32).cast(),
                std::mem::size_of::<i32>() as u32,
            )
        };
        (hr >= 0).then_some(preference == DWMWCP_ROUND)
    }
    pub fn window_can_recover(title: &str) -> bool {
        let Some(h) = hwnd(title) else {
            return false;
        };
        // SAFETY: read-only own window queries; don't unmaximize or restore minimized windows.
        unsafe { IsZoomed(h) == 0 && IsIconic(h) == 0 }
    }
    pub fn rect(title: &str) -> Option<[i32; 4]> {
        let mut r = Rect::default();
        let h = hwnd(title)?;
        // SAFETY: stack RECT is valid and the OS validates HWND.
        (unsafe { GetWindowRect(h, &mut r) } != 0).then_some(r.array())
    }
    pub fn move_window(title: &str, r: [i32; 4]) -> bool {
        let Some(h) = hwnd(title) else { return false };
        // SAFETY: HWND was found by exact title + current process id; Win32 validates transient handles.
        // SWP_ASYNCWINDOWPOS | SWP_NOZORDER | SWP_NOACTIVATE, own process only.
        (unsafe { SetWindowPos(h, std::ptr::null_mut(), r[0], r[1], r[2], r[3], 0x4014) }) != 0
    }
}
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod native;
#[cfg(target_os = "macos")]
pub use native::{
    Titlebar, WindowState, embedded_preview, jpeg_thumbnail, raw_available, raw_rgb16,
    raw_rgb16_with_dimensions, rotate_rgba,
};

#[cfg(not(any(windows, target_os = "macos")))]
mod native {
    use super::Screen;
    pub fn screens() -> Vec<Screen> {
        vec![]
    }
    pub fn rect(_: &str) -> Option<[i32; 4]> {
        None
    }
    pub fn move_window(_: &str, _: [i32; 4]) -> bool {
        false
    }
}

pub use native::{move_window, rect, screens};

/// Request native DWM rounding for a visible window owned by this process, matching its exact title.
/// Windows 11 may decline rounding (e.g. maximized, snapped or unsupported graphics modes).
/// None: no matching visible window (or other platform); Some(false): unsupported or failed.
/// Some(true): DWM accepted the preference, not a guarantee of actual corner appearance.
#[cfg(windows)]
pub use native::prefer_rounded_window;
#[cfg(not(windows))]
pub fn prefer_rounded_window(_: &str) -> Option<bool> {
    None
}

/// Read back whether DWM stores the explicit rounded preference; None if unavailable.
/// This checks the preference, not physical corner clipping.
#[cfg(windows)]
pub use native::rounded_window_preference;
#[cfg(not(windows))]
pub fn rounded_window_preference(_: &str) -> Option<bool> {
    None
}

#[cfg(windows)]
pub use native::{configure_snap_target, snap_target_hovered};

/// Read the host accessibility preference for client-area animations (no settings change).
/// None if the OS did not return a value or if called from an unsupported platform.
#[cfg(windows)]
pub use native::client_area_animations_enabled;
#[cfg(target_os = "macos")]
pub use native::client_area_animations_enabled;
#[cfg(not(any(windows, target_os = "macos")))]
pub fn client_area_animations_enabled() -> Option<bool> {
    None
}

#[cfg(windows)]
pub use native::{primary_dpi_scale, window_pointer_client};

#[cfg(windows)]
pub use native::{open_shell_path, screen_dpi_scale};

#[cfg(windows)]
pub use native::window_can_recover;
#[cfg(not(windows))]
pub fn window_can_recover(_: &str) -> bool {
    true
}

/// File's volume serial and Win32 file index, queried without reading file contents.
/// Use with length/mtime (not as a content hash). Some non-NTFS/network filesystems
/// do not provide persistent IDs; return None on an unavailable or zero index.
#[cfg(windows)]
pub fn file_identity(path: &std::path::Path) -> Option<(u64, u64)> {
    file_identity_from_handle(&open_metadata_handle(path)?)
}
#[cfg(windows)]
fn open_metadata_handle(path: &std::path::Path) -> Option<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .access_mode(0)
        .share_mode(7)
        .open(path)
        .ok()
}
/// Read the identity of the exact already-open object, not a pathname that
/// may have been replaced since the handle was opened. No pixel data read.
#[cfg(windows)]
pub fn file_identity_from_handle(file: &std::fs::File) -> Option<(u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: caller owns a valid open file; output is writable Win32 storage.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle() as _, &mut info) } == 0 {
        return None;
    }
    let id = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    (id != 0).then_some((u64::from(info.dwVolumeSerialNumber), id))
}
/// Snapshot metadata and identity via one metadata-only shared handle.
/// Replacement of the pathname cannot mix metadata from one object and the ID
/// of another. In-place writes can still occur; this is not a content snapshot.
#[cfg(windows)]
pub fn file_snapshot(path: &std::path::Path) -> Option<(std::fs::Metadata, (u64, u64))> {
    let f = open_metadata_handle(path)?;
    Some((f.metadata().ok()?, file_identity_from_handle(&f)?))
}
/// Metadata, optional file identity, and optional NTFS change time.
pub type FileSnapshot = (std::fs::Metadata, Option<(u64, u64)>, Option<i64>);

/// Metadata, identity (when supported), and NTFS-style change time from one
/// open metadata-only shared handle. ChangeTime is the raw 100ns FILETIME,
/// not LastWriteTime; it is optional on unsupported filesystems/drivers.
/// Neither file contents nor other application locks are required.
#[cfg(windows)]
pub fn file_snapshot_with_change(path: &std::path::Path) -> Option<FileSnapshot> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_BASIC_INFO, FILE_READ_ATTRIBUTES, FileBasicInfo, GetFileInformationByHandleEx,
    };
    // Attribute-only access, shared read/write/delete. If a provider denies
    // FILE_READ_ATTRIBUTES, preserve the prior metadata-only fallback; all
    // returned observations still come from the same successfully opened handle.
    let f = std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(7)
        .open(path)
        .ok()
        .or_else(|| open_metadata_handle(path))?;
    let metadata = f.metadata().ok()?;
    let identity = file_identity_from_handle(&f);
    let mut basic = FILE_BASIC_INFO::default();
    // SAFETY: f owns a valid Windows file handle, basic is initialized and writable
    // for exactly the SDK-defined FILE_BASIC_INFO structure size.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            f.as_raw_handle() as _,
            FileBasicInfo,
            (&mut basic as *mut FILE_BASIC_INFO).cast(),
            std::mem::size_of::<FILE_BASIC_INFO>() as u32,
        )
    };
    let change = (ok != 0 && basic.ChangeTime > 0).then_some(basic.ChangeTime);
    Some((metadata, identity, change))
}
#[cfg(not(windows))]
pub fn file_snapshot_with_change(_: &std::path::Path) -> Option<FileSnapshot> {
    None
}
#[cfg(not(windows))]
pub fn file_identity(_: &std::path::Path) -> Option<(u64, u64)> {
    None
}
#[cfg(not(windows))]
pub fn file_identity_from_handle(_: &std::fs::File) -> Option<(u64, u64)> {
    None
}
#[cfg(not(windows))]
pub fn file_snapshot(_: &std::path::Path) -> Option<(std::fs::Metadata, (u64, u64))> {
    None
}
#[cfg(all(test, windows))]
#[test]
fn file_identity_detects_replacement_with_equal_length_and_payload() {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "nefkon-file-identity-{}-{stamp}",
        std::process::id()
    ));
    std::fs::create_dir(&root).unwrap();
    let a = root.join("a.raw");
    let b = root.join("b.raw");
    std::fs::write(&a, b"same").unwrap();
    std::fs::write(&b, b"same").unwrap();
    let first = file_identity(&a).unwrap();
    let second = file_identity(&b).unwrap();
    assert_eq!(first.0, second.0);
    assert_ne!(first, second);
    assert_eq!(file_identity(&a), Some(first));
    let old = open_metadata_handle(&a).unwrap();
    assert_eq!(file_snapshot(&a).unwrap().1, first);
    assert_eq!(file_snapshot(&a).unwrap().0.len(), 4);
    std::fs::rename(&b, &a).unwrap();
    assert_eq!(file_identity(&a), Some(second));
    assert_eq!(file_identity_from_handle(&old), Some(first));
    assert_eq!(file_snapshot(&a).unwrap().1, second);
    drop(old);
    std::fs::remove_file(&a).unwrap();
    std::fs::remove_dir(&root).unwrap();
}

#[cfg(windows)]
mod windows_thumbnail;
#[cfg(windows)]
pub use windows_thumbnail::raster_thumbnail;
#[cfg(not(windows))]
pub fn raster_thumbnail(_: &std::path::Path, _: [u32; 2]) -> Option<([usize; 2], Vec<u8>)> {
    None
}

#[cfg(all(test, windows))]
#[test]
fn change_time_detects_same_length_rewrite_with_restored_mtime() {
    use std::{
        fs::{FileTimes, OpenOptions},
        io::Write,
        time::{Duration, SystemTime, UNIX_EPOCH},
    };
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "nefkon-change-time-{}-{stamp}.tmp",
        std::process::id()
    ));
    let fixed = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let write_fixed = |data: &[u8], create: bool| {
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(create)
            .open(&path)
            .unwrap();
        f.write_all(data).unwrap();
        f.sync_all().unwrap();
        f.set_times(FileTimes::new().set_modified(fixed)).unwrap();
    };
    write_fixed(b"abcd", true);
    let (before, id, change) = file_snapshot_with_change(&path).unwrap();
    // Ensure OS timestamp granularity cannot collapse the two actual writes.
    std::thread::sleep(Duration::from_millis(100));
    write_fixed(b"WXYZ", false);
    let (after, id2, change2) = file_snapshot_with_change(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(bytes, b"WXYZ");
    assert_eq!(before.len(), after.len());
    assert_eq!(before.modified().unwrap(), after.modified().unwrap());
    assert!(id.is_some() && id == id2);
    assert!(
        change.is_some() && change2.is_some(),
        "requires a temp filesystem supporting ChangeTime"
    );
    assert_ne!(
        change, change2,
        "same length, same ID, same restored mtime must have changed ChangeTime"
    );
}

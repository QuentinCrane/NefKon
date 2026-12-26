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
    embedded_preview, jpeg_thumbnail, photo_menu, raw_available, raw_rgb16, rotate_rgba,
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

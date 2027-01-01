//! Desktop differences shared by the three workspaces.
use std::{
    borrow::Cow,
    io,
    path::{Path, PathBuf},
    process::Command,
};

pub fn window_icon() -> eframe::egui::IconData {
    // Keep the bundle's multi-resolution Dock icon. Otherwise eframe replaces
    // it with the unpadded desktop PNG on the first frame.
    #[cfg(target_os = "macos")]
    if std::env::current_exe().is_ok_and(|exe| {
        exe.parent()
            .is_some_and(|dir| dir.ends_with("Contents/MacOS"))
    }) {
        return eframe::egui::IconData::default();
    }
    eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/icons/nefkon.png"))
        .expect("valid application icon")
}

pub fn initial_size() -> [f32; 2] {
    #[cfg(target_os = "macos")]
    if let Some(screen) = nefkon_desktop::screens().first() {
        // AppKit visibleFrame excludes the menu bar and Dock, but includes
        // the window title bar. These values are points, not Retina pixels.
        return [
            (screen.work[2] - 40).clamp(920, 1540) as f32,
            (screen.work[3] - 64).clamp(620, 920) as f32,
        ];
    }
    #[cfg(target_os = "windows")]
    if let Some(screen) = nefkon_desktop::screens().into_iter().find(|s| s.primary) {
        return initial_windows_size(screen.work, nefkon_desktop::screen_dpi_scale(screen.work));
    }
    [1540., 920.]
}

/// The normal design minimum, capped to the primary monitor's usable physical
/// workarea converted to egui points. Avoid a fixed larger min that defeats fit.
pub fn minimum_size() -> [f32; 2] {
    #[cfg(target_os = "windows")]
    if let Some(screen) = nefkon_desktop::screens().into_iter().find(|s| s.primary) {
        return minimum_windows_size(screen.work, nefkon_desktop::screen_dpi_scale(screen.work));
    }
    // On Retina 920 x 620 points prevents even the existing compact layout
    // from being reached in a half-screen window. Its floating side panels
    // and wrapping controls can operate at 640 x 360 points.
    if cfg!(target_os = "macos") { [640., 360.] } else if cfg!(windows) { [640., 400.] } else { [920., 620.] }
}
#[cfg(any(test, target_os = "windows"))]
fn minimum_windows_size(work: [i32; 4], dpi: f32) -> [f32; 2] {
    let scale = if dpi.is_finite() {
        dpi.clamp(0.5, 8.)
    } else {
        1.
    };
    let fit = initial_windows_size(work, scale);
    // The floating-panel layout remains usable below the old 920 x 620
    // minimum. Leave room for half-width and quarter-height Snap destinations,
    // with physical caps for high-DPI displays.
    let half = |size: i32| (size.max(1) as f32 * 0.5 - 8.).max(1.) / scale;
    [
        640_f32.min(fit[0]).min(960. / scale).min(half(work[2])),
        400_f32.min(fit[1]).min(640. / scale).min(half(work[3])),
    ]
}
/// Egui's monitor size is expressed in app points, while winit accepts the
/// minimum in app points and converts it back to physical pixels. Follow the
/// *current* monitor rather than retaining the primary monitor's DPI minimum
/// when a window is dragged to a different screen. Do not rescale the user's
/// preferences or repeatedly issue unchanged native commands.
#[cfg(windows)]
pub(super) fn sync_windows_minimum(ctx: &eframe::egui::Context) {
    use eframe::egui::{Id, ViewportCommand, vec2};
    let ppp = ctx.pixels_per_point().clamp(0.5, 16.);
    let Some((monitor, native)) = ctx.input(|input| {
        let info = input.viewport();
        Some((info.monitor_size?, info.native_pixels_per_point?))
    }) else { return };
    if !monitor.is_finite() || !native.is_finite() || monitor.x <= 0. || monitor.y <= 0. || native <= 0. {
        return;
    }
    // The viewport reports the full monitor, not the work area. Allow a
    // conservative 64 physical pixels for ordinary taskbars/window framing.
    let width = (monitor.x * ppp).round() as i32;
    let height = ((monitor.y * ppp).round() as i32 - 64).max(1);
    let min = minimum_windows_size([0, 0, width, height], native);
    let physical = [(min[0] * native).round() as u32, (min[1] * native).round() as u32];
    let key = Id::new("win-adaptive-minimum-physical");
    let changed = ctx.data_mut(|data| {
        let changed = data.get_temp::<[u32; 2]>(key) != Some(physical);
        if changed { data.insert_temp(key, physical); }
        changed
    });
    if changed {
        ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(vec2(physical[0] as f32 / ppp, physical[1] as f32 / ppp)));
    }
}

#[test]
fn scaled_windows_minimum_allows_720p_physical_window() {
    for dpi in [1., 1.25, 1.5, 1.75, 2., 2.5, 3.] {
        let min = minimum_windows_size([0, 0, 1920, 1032], dpi);
        assert!(min[0] * dpi <= 952.1 && min[1] * dpi <= 508.1);
        assert!(min[0] > 0. && min[1] > 0.);
    }
    for dpi in [1., 1.25, 1.5, 2., 3.] {
        for work in [[0, 40, 2560, 1400], [0, 0, 1366, 728], [-1920, 0, 1920, 1032]] {
            let min = minimum_windows_size(work, dpi);
            assert!(min[0] * dpi <= work[2] as f32 / 2.);
            assert!(min[1] * dpi <= work[3] as f32 / 2.);
        }
    }
    let min = minimum_windows_size([0, 40, 2560, 1400], 1.25);
    assert_eq!(min, [640., 400.]);
}
#[cfg(any(test, target_os = "windows"))]
fn initial_windows_size(work: [i32; 4], dpi: f32) -> [f32; 2] {
    let scale = if dpi.is_finite() {
        dpi.clamp(0.5, 8.)
    } else {
        1.
    };
    // Working-area coordinates are physical pixels. Allow tiny workareas to
    // use a smaller layout; the window must not be forced off-screen by min size.
    let x = (work[2].max(1) as f32 / scale - 24.).max(1.);
    let y = (work[3].max(1) as f32 / scale - 36.).max(1.);
    [x.min(1540.), y.min(920.)]
}
#[cfg(test)]
#[test]
fn windows_initial_size_fits_scaled_1080p_workarea() {
    for dpi in [1., 1.25, 1.5, 1.75, 2., 2.5, 3.] {
        for work in [
            [0, 0, 1920, 1032],
            [0, 0, 1366, 728],
            [-1920, -1080, 1920, 1032],
        ] {
            let size = initial_windows_size(work, dpi);
            assert!(size[0] * dpi <= work[2] as f32);
            assert!(size[1] * dpi <= work[3] as f32);
        }
    }
}
pub fn start_folder() -> PathBuf {
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::home_dir() {
        return home.join("Pictures");
    }
    if Path::new("samples").is_dir() {
        "samples".into()
    } else {
        ".".into()
    }
}

pub fn shortcut(text: &str) -> Cow<'_, str> {
    if cfg!(target_os = "macos") && (text.contains("Ctrl") || text.contains("Alt+")) {
        text.replace("Ctrl+Y", "Cmd+Shift+Z")
            .replace("Ctrl", "Cmd")
            .replace("Alt+", "Option+")
            .into()
    } else {
        text.into()
    }
}

pub fn srgb_profile() -> io::Result<Option<Vec<u8>>> {
    #[cfg(target_os = "macos")]
    let path = Some(PathBuf::from(
        "/System/Library/ColorSync/Profiles/sRGB Profile.icc",
    ));
    #[cfg(not(target_os = "macos"))]
    let path = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .map(|dir| dir.join("System32/spool/drivers/color/sRGB Color Space Profile.icm"));
    path.map(std::fs::read).transpose()
}

pub fn open_local(path: &Path) -> io::Result<()> {
    #[cfg(target_os = "windows")]
    return nefkon_desktop::open_shell_path(path);
    #[cfg(target_os = "macos")]
    return launch_open(Command::new("/usr/bin/open").arg(std::path::absolute(path)?));
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    Command::new("xdg-open")
        .arg(std::path::absolute(path)?)
        .spawn()
        .map(drop)
}
#[cfg(target_os = "macos")]
fn launch_open(cmd: &mut Command) -> io::Result<()> {
    let mut child = cmd.spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub fn open_with(app: &Path, photo: &Path) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        if !app.is_absolute()
            || !app.is_dir()
            || !app
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("app"))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "请选择本机现有的 .app 绝对路径",
            ));
        }
        launch_open(
            Command::new("/usr/bin/open")
                .arg("-a")
                .arg(app)
                .arg(std::path::absolute(photo)?),
        )
    }
    #[cfg(not(target_os = "macos"))]
    {
        if !app.is_absolute()
            || !app.is_file()
            || !app
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "请选择本机存在的绝对 .exe 路径",
            ));
        }
        Command::new(app).arg(photo).spawn().map(drop)
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn mac_shortcuts_and_color_profile() {
        assert_eq!(shortcut("撤销 Ctrl+Z"), "撤销 Cmd+Z");
        assert_eq!(shortcut("Ctrl+Y"), "Cmd+Shift+Z");
        assert_eq!(shortcut("Alt+9"), "Option+9");
        let profile = srgb_profile().unwrap().unwrap();
        assert_eq!(&profile[36..40], b"acsp");
        assert_eq!(&profile[16..20], b"RGB ");
        assert!(open_with(Path::new("relative.app"), Path::new("photo.jpg")).is_err());
    }
    #[test]
    fn colorsync_profile_survives_jpeg_and_tiff_export() {
        use image::ImageDecoder;
        let temp = tempfile::tempdir().unwrap();
        let profile = srgb_profile().unwrap().unwrap();
        for ext in ["jpg", "tif"] {
            let path = temp.path().join(format!("样片.{ext}"));
            let pixels = nefkon_core::Rgb16::new(128, 96);
            nefkon_core::output::export(&path, pixels, Some(profile.clone())).unwrap();
            let embedded = if ext == "tif" {
                nefkon_core::verify::Reference::open(&path).unwrap().icc
            } else {
                image::ImageReader::open(path)
                    .unwrap()
                    .into_decoder()
                    .unwrap()
                    .icc_profile()
                    .unwrap()
            };
            assert_eq!(embedded.as_ref(), Some(&profile));
        }
    }

    #[test]
    fn viewer_reuses_only_matching_single_view_textures() {
        use crate::{Mode, PreviewState, Workspace, egui, jobs};
        use std::sync::{Arc, mpsc};
        let ctx = egui::Context::default();
        let tmp = tempfile::tempdir().unwrap();
        let photo = tmp.path().join("source.NEF");
        std::fs::write(&photo, b"synthetic texture test").unwrap();
        let mut ws = Workspace::new(&ctx, tmp.path().to_owned(), Mode::Independent, None);
        ws.selected = Some(photo.clone());
        let (tx, rx) = mpsc::channel();
        ws.jobs.events = rx;
        let mut upload = |size, color| {
            ws.id += 1;
            let frame = jobs::Frame {
                image: Arc::new(egui::ColorImage::filled(size, color)),
                label: String::new(),
                histogram: Box::new([[0; 256]; 3]),
                native: false,
                source_dimensions: None,
                resolved_edits: None,
                source: None,
                stamp: None,
                mask_preview: None,
            };
            tx.send(jobs::Event::Preview(
                ws.id,
                photo.clone(),
                frame,
                Box::default(),
                PreviewState::Ready,
            ))
            .unwrap();
            ws.receive(&ctx);
            let id = ws.canvas.as_ref().unwrap().id();
            let delta = ctx.tex_manager().write().take_delta();
            let update = delta.set.iter().find(|(key, _)| *key == id).unwrap();
            assert_eq!(update.1.image.size(), size);
            assert_eq!(ws.preview_pixels.as_ref().unwrap().pixels[0], color);
            (id, update.1.pos)
        };
        let (id, origin) = upload([120, 80], egui::Color32::BLACK);
        assert_eq!(origin, None);
        assert_eq!(upload([120, 80], egui::Color32::WHITE), (id, Some([0, 0])));
        let (new_id, origin) = upload([80, 120], egui::Color32::RED);
        assert_ne!(new_id, id);
        assert_eq!(origin, None);
    }
}

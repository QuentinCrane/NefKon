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
    [1540., 920.]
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
    #[cfg(target_os = "macos")]
    let mut cmd = Command::new("/usr/bin/open");
    #[cfg(not(target_os = "macos"))]
    let mut cmd = Command::new("explorer.exe");
    cmd.arg(std::path::absolute(path)?);
    #[cfg(target_os = "macos")]
    return launch_open(&mut cmd);
    #[cfg(not(target_os = "macos"))]
    cmd.spawn().map(drop)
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
        let mut ws = Workspace::new(&ctx, "missing-test-folder".into(), Mode::Independent, None);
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
                stamp: None,
            };
            tx.send(jobs::Event::Preview(
                ws.id,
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

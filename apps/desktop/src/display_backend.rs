//! Windows presentation backend preference, independent of RAW and AI compute.
//! Keep it in its own atomic file so older versions can still read their
//! existing strict preferences.toml without an unknown-field error.
use eframe::egui::{Context, Id, Ui};
use std::{
    ffi::OsString,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const FILE: &str = "windows-display-backend.txt";
const CHOICE: &str = "windows-display-backend-choice";
const ACTIVE: &str = "windows-display-backend-active";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Renderer {
    #[default]
    Dx12,
    Vulkan,
}
impl Renderer {
    fn label(self) -> &'static str {
        match self {
            Self::Dx12 => "DirectX 12",
            Self::Vulkan => "Vulkan",
        }
    }
    fn bytes(self) -> &'static [u8] {
        match self {
            Self::Dx12 => b"dx12\n",
            Self::Vulkan => b"vulkan\n",
        }
    }
}
fn config_path(prefs: &Path) -> PathBuf {
    prefs.with_file_name(FILE)
}
fn load(prefs: &Path) -> io::Result<Renderer> {
    let file = config_path(prefs);
    let meta = match fs::symlink_metadata(&file) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Renderer::default()),
        Err(error) => return Err(error),
    };
    if !meta.is_file() || meta.len() > 32 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid display backend preference",
        ));
    }
    let mut text = String::new();
    fs::File::open(file)?.take(33).read_to_string(&mut text)?;
    match text.trim() {
        "dx12" => Ok(Renderer::Dx12),
        "vulkan" => Ok(Renderer::Vulkan),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unknown display backend preference",
        )),
    }
}
fn save(prefs: &Path, renderer: Renderer) -> io::Result<()> {
    let file = config_path(prefs);
    let parent = file
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    match fs::symlink_metadata(&file) {
        Ok(meta) if !meta.is_file() || meta.len() > 4096 => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid display backend destination",
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(renderer.bytes())?;
    tmp.as_file().sync_all()?;
    tmp.persist(file).map_err(|e| e.error)?;
    Ok(())
}

/// Only parse the early configuration location; leave every other argument
/// unchanged for the real workspace parser. The explicit path is resolved
/// before WGPU initialization, never from the user's default profile when an
/// isolated --settings-dir is given.
fn early_path(args: impl IntoIterator<Item = OsString>) -> Option<PathBuf> {
    let mut args = args.into_iter();
    let mut selected = None;
    while let Some(arg) = args.next() {
        if arg == "--settings-dir" {
            selected = args
                .next()
                .map(|p| PathBuf::from(p).join("preferences.toml"));
            continue;
        }
        if arg == "--capture-ui" {
            let _ = args.next();
            continue;
        }
        if !arg.to_str().is_some_and(|s| s.starts_with("--")) {
            break;
        }
    }
    selected
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Plan {
    Dx12,
    Vulkan,
    Environment,
    GeneralFallback,
}
impl Plan {
    pub(super) fn backends(self) -> Option<wgpu::Backends> {
        match self {
            Self::Dx12 => Some(wgpu::Backends::DX12),
            Self::Vulkan => Some(wgpu::Backends::VULKAN),
            _ => None,
        }
    }
    pub(super) fn fallback(self) -> Option<&'static str> {
        match self {
            Self::Vulkan => Some("dx12"),
            Self::Dx12 => Some("1"),
            _ => None,
        }
    }
}
fn choose(saved: Renderer, explicit_backend: bool, fallback: Option<&str>) -> Plan {
    if explicit_backend {
        return Plan::Environment;
    }
    match fallback {
        Some("dx12") => Plan::Dx12,
        Some(_) => Plan::GeneralFallback,
        None => match saved {
            Renderer::Dx12 => Plan::Dx12,
            Renderer::Vulkan => Plan::Vulkan,
        },
    }
}
pub(super) fn startup_plan() -> Plan {
    let prefs =
        early_path(std::env::args_os().skip(1)).or_else(nefkon_core::preferences::default_path);
    let saved = prefs
        .as_deref()
        .and_then(|p| load(p).ok())
        .unwrap_or_default();
    choose(
        saved,
        std::env::var_os("WGPU_BACKEND").is_some(),
        std::env::var("NEFKON_WGPU_FALLBACK").ok().as_deref(),
    )
}

#[derive(Clone)]
struct Active {
    label: String,
    device: String,
    fallback: bool,
}
pub(super) fn record_active(ctx: &Context, adapter: &wgpu::Adapter) {
    let info = adapter.get_info();
    let label = match info.backend {
        wgpu::Backend::Dx12 => "DirectX 12".to_owned(),
        wgpu::Backend::Vulkan => "Vulkan".to_owned(),
        _ => format!("{:?}", info.backend),
    };
    let fallback = std::env::var_os("NEFKON_WGPU_FALLBACK").is_some();
    super::startup_trace(&format!("display renderer={label} device={}", info.name));
    ctx.data_mut(|d| {
        d.insert_temp(
            Id::new(ACTIVE),
            Active {
                label,
                device: info.name,
                fallback,
            },
        )
    });
}

#[derive(Clone)]
struct ChoiceState {
    renderer: Renderer,
    error: Option<String>,
}
fn initial_choice(prefs: Option<&Path>) -> ChoiceState {
    match prefs.map(load).transpose() {
        Ok(choice) => ChoiceState {
            renderer: choice.unwrap_or_default(),
            error: None,
        },
        Err(error) => ChoiceState {
            renderer: Renderer::default(),
            error: Some(error.to_string()),
        },
    }
}
pub(super) fn settings_ui(ui: &mut Ui, prefs: Option<&Path>, reference: bool) {
    let key = Id::new(CHOICE);
    let mut state = ui
        .ctx()
        .data(|d| d.get_temp::<ChoiceState>(key))
        .unwrap_or_else(|| initial_choice(prefs));
    let mut next = state.renderer;
    let mut clicked = false;
    ui.horizontal_wrapped(|ui| {
        for renderer in [Renderer::Dx12, Renderer::Vulkan] {
            let response = ui.selectable_label(next == renderer, renderer.label());
            let tip = match renderer {
                Renderer::Dx12 => "默认兼容模式",
                Renderer::Vulkan => "可选快速启动模式",
            };
            if response.on_hover_text(tip).clicked() {
                next = renderer;
                clicked = true;
            }
        }
    });
    if next != state.renderer || (clicked && state.error.is_some()) {
        let result = if reference {
            Ok(())
        } else {
            prefs
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::NotFound, "missing settings directory")
                })
                .and_then(|p| save(p, next))
        };
        match result {
            Ok(()) => {
                state.renderer = next;
                state.error = None;
            }
            Err(error) => state.error = Some(error.to_string()),
        }
    }
    let active = ui.ctx().data(|d| d.get_temp::<Active>(Id::new(ACTIVE)));
    if let Some(active) = active {
        let caption =
            if active.fallback && state.renderer == Renderer::Vulkan && active.label != "Vulkan" {
                format!("当前：{} · Vulkan 启动未成功", active.label)
            } else {
                format!("当前：{} · 更改后重启生效", active.label)
            };
        ui.small(caption).on_hover_text(active.device);
    } else {
        ui.small("重启生效");
    }
    if let Some(error) = &state.error {
        ui.colored_label(ui.visuals().error_fg_color, "图形设置异常")
            .on_hover_text(error);
    }
    ui.ctx().data_mut(|d| d.insert_temp(key, state));
}
pub(super) fn reset(ctx: &Context, prefs: &Path) -> io::Result<()> {
    if config_path(prefs).exists() {
        save(prefs, Renderer::default())?;
    }
    ctx.data_mut(|d| d.remove::<ChoiceState>(Id::new(CHOICE)));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backend_choice_falls_back_only_before_workspace_creation() {
        assert_eq!(choose(Renderer::default(), false, None), Plan::Dx12);
        assert_eq!(choose(Renderer::Vulkan, false, None), Plan::Vulkan);
        assert_eq!(choose(Renderer::Vulkan, true, None), Plan::Environment);
        assert_eq!(choose(Renderer::Vulkan, false, Some("dx12")), Plan::Dx12);
        assert_eq!(
            choose(Renderer::Vulkan, false, Some("1")),
            Plan::GeneralFallback
        );
        assert_eq!(Plan::Vulkan.fallback(), Some("dx12"));
        assert_eq!(Plan::Dx12.fallback(), Some("1"));
        assert_eq!(Plan::GeneralFallback.fallback(), None);
        assert_eq!(Plan::Environment.fallback(), None);
    }
    #[test]
    fn isolated_choice_does_not_modify_shared_preferences() {
        let dir = tempfile::tempdir().unwrap();
        let prefs = dir.path().join("preferences.toml");
        fs::write(&prefs, b"unchanged preference fixture").unwrap();
        assert_eq!(load(&prefs).unwrap(), Renderer::Dx12);
        save(&prefs, Renderer::Vulkan).unwrap();
        assert_eq!(load(&prefs).unwrap(), Renderer::Vulkan);
        let ctx = Context::default();
        reset(&ctx, &prefs).unwrap();
        assert_eq!(load(&prefs).unwrap(), Renderer::Dx12);
        assert_eq!(fs::read(&prefs).unwrap(), b"unchanged preference fixture");
        fs::write(config_path(&prefs), "unknown").unwrap();
        assert!(load(&prefs).is_err());
        assert_eq!(
            early_path(
                [
                    "--capture-ui",
                    "file.png",
                    "--settings-dir",
                    "isolated",
                    "photo.NEF"
                ]
                .map(OsString::from)
            ),
            Some(PathBuf::from("isolated").join("preferences.toml"))
        );
        assert_eq!(
            early_path(["photo.NEF", "--settings-dir", "ignored"].map(OsString::from)),
            None
        );
    }
}

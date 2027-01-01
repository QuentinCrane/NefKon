#![forbid(unsafe_code)]
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
mod apple_raw;
#[cfg(test)]
mod benchmark;
mod browser;
mod camera_fit;
mod chrome;
mod components;
mod cull;
mod export_progress;
mod folder_tree;
mod gallery_ui;
mod grade;
mod jobs;
mod lightroom;
mod auto_tone_ui;
mod input_edit;
mod exposure_feedback;
mod local_tools;
mod loupe;
#[cfg(all(test, target_os = "macos"))]
mod mac_tests;
#[cfg(target_os = "macos")]
mod mac_titlebar;
mod mask_ui;
mod menu_style;
mod menus;
mod monitors;
mod motion;
mod native_controls;
mod platform;
#[cfg(windows)]
mod display_backend;
#[cfg(any(windows, target_os = "macos"))]
mod provider_ui;
mod quick_export;
mod raster_reduce;
mod review;
mod settings_ui;
mod shooting;
mod sidecar;
mod slides;
mod smart_mask;
mod studio;
mod thumbnails;
mod tool_habits;
mod tool_order;
mod ui_scale;
#[cfg(windows)]
mod updates;
#[cfg(target_os = "windows")]
mod window_chrome;
use nefkon_core::preferences::{AdjustmentLayout, CommandIcon};
use ui_scale::FloatingPanel;
mod utility;
use components::{Appearance, Module};
use eframe::egui::{self, Color32, Context, Key, RichText, TextureHandle, Ui, Vec2, vec2};
use jobs::{Event, Jobs, PreviewState, Request};
use nefkon_core::{
    catalog::{self, Edits, Filter, Item},
    decode,
    engine::{Mode, Registry},
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering},
};

const ACCENT: Color32 = studio::ORANGE;
const INK: Color32 = Color32::from_gray(0);
const PANEL: Color32 = Color32::from_gray(51);
const FIELD: Color32 = Color32::from_gray(25);
const DIVIDER: Color32 = Color32::from_gray(79);

fn ai_retry_target(current: Edits, failed: Edits) -> Edits {
    Edits {
        ai_denoise: failed.ai_denoise,
        ai_model: failed.ai_model,
        ai_detail: failed.ai_detail,
        ai_last_amount: failed.ai_last_amount,
        raw_denoise: 0,
        ..current
    }
}
#[derive(Clone)]
struct InfoProbe<T: Clone + Send + Sync + 'static> {
    path: PathBuf,
    value: Arc<std::sync::Mutex<Option<T>>>,
}
/// Background read with one bounded cache slot per inspector field. No I/O
/// while egui owns its input/data locks, and the stale photo cannot publish
/// into the current photo's slot.
fn inspector_probe<T: Clone + Send + Sync + 'static>(
    ctx: &Context,
    id: egui::Id,
    path: &Path,
    read: impl FnOnce(&Path) -> T + Send + 'static,
) -> Option<T> {
    let existing = ctx.data(|d| d.get_temp::<InfoProbe<T>>(id));
    let probe = if let Some(probe) = existing.filter(|p| p.path == path) {
        probe
    } else {
        let probe = InfoProbe {
            path: path.to_owned(),
            value: Arc::new(std::sync::Mutex::new(None)),
        };
        ctx.data_mut(|d| d.insert_temp(id, probe.clone()));
        let worker = probe.clone();
        let wake = ctx.clone();
        std::thread::spawn(move || {
            let result = read(&worker.path);
            if let Ok(mut value) = worker.value.lock() {
                *value = Some(result);
            }
            wake.request_repaint();
        });
        probe
    };

    probe.value.lock().ok()?.clone()
}
fn ai_error_summary(error: &str) -> &'static str {
    let lower = error.to_lowercase();
    if lower.contains("model") && (lower.contains("not found") || lower.contains("unavailable")) {
        "模型文件不可用"
    } else if lower.contains("runtime unavailable") || lower.contains("python") {
        "AI 运行环境不可用"
    } else if lower.contains("nikon z30") || lower.contains("unsupported cfa") {
        "暂不支持此 RAW"
    } else if lower.contains("provider") || lower.contains("cuda") || lower.contains("coreml") {
        "AI 计算设备不可用"
    } else if lower.contains("out of memory") || lower.contains("allocation") {
        "显存或内存不足"
    } else {
        "AI 计算未完成"
    }
}
fn ai_trace(id: u64, event: &str) {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    if let Some(path) = std::env::var_os("NEFKON_AI_TRACE") {
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(
                file,
                "{}\t{}\t{}",
                START
                    .get_or_init(std::time::Instant::now)
                    .elapsed()
                    .as_millis(),
                id,
                event
            );
        }
    }
}
#[derive(Clone)]
struct AiScreenshot(PathBuf);
fn ai_capture(ctx: &Context, id: u64, stage: &str) {
    if let Some(root) = std::env::var_os("NEFKON_AI_CAPTURE_DIR") {
        let root = PathBuf::from(root);
        if root.is_dir() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::new(
                AiScreenshot(root.join(format!("{stage}-{id}.png"))),
            )));
        }
    }
}
fn receive_ai_captures(ctx: &Context) {
    if std::env::var_os("NEFKON_AI_CAPTURE_DIR").is_none() {
        return;
    }
    let shots = ctx.input(|i| {
        i.events
            .iter()
            .filter_map(|event| {
                if let egui::Event::Screenshot {
                    user_data, image, ..
                } = event
                {
                    user_data
                        .data
                        .as_ref()
                        .and_then(|data| data.downcast_ref::<AiScreenshot>())
                        .map(|out| (out.0.clone(), image.clone()))
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    });
    for (path, img) in shots {
        use image::ImageEncoder;
        if let Ok(file) = std::fs::File::create_new(path) {
            let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            let _ = image::codecs::png::PngEncoder::new(file).write_image(
                &bytes,
                img.size[0] as u32,
                img.size[1] as u32,
                image::ExtendedColorType::Rgba8,
            );
        }
    }
}
fn startup_trace(phase: &str) {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    static SEEN: std::sync::OnceLock<std::sync::Mutex<HashSet<String>>> =
        std::sync::OnceLock::new();
    if let Some(path) = std::env::var_os("NEFKON_STARTUP_TRACE") {
        if !SEEN
            .get_or_init(Default::default)
            .lock()
            .unwrap()
            .insert(phase.to_owned())
        {
            return;
        }
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let elapsed = START
                .get_or_init(std::time::Instant::now)
                .elapsed()
                .as_millis();
            let _ = writeln!(file, "{elapsed}\t{phase}");
        }
    }
}
#[cfg(target_os = "macos")]
const WORKSPACE_TITLE: &str = "NefKon";
#[cfg(not(target_os = "macos"))]
const WORKSPACE_TITLE: &str = "NefKon   /   影像工作区";

fn valid_requested_window_size((w, h): (f32, f32)) -> bool {
    w.is_finite() && h.is_finite() && (640. ..=3840.).contains(&w) && (360. ..=2160.).contains(&h)
}

#[test]
fn startup_window_size_accepts_compact_physical_measurements() {
    for size in [(800., 600.), (940., 625.), (1280., 720.), (640., 360.)] {
        assert!(valid_requested_window_size(size));
    }
    for size in [(639., 600.), (800., 359.), (f32::NAN, 600.), (f32::INFINITY, 600.)] {
        assert!(!valid_requested_window_size(size));
    }
}

fn main() -> eframe::Result {
    #[cfg(target_os = "macos")]
    nefkon_desktop::Titlebar::disable_automatic_window_tabbing();
    startup_trace("process entry");
    #[cfg(windows)]
    let display_plan = display_backend::startup_plan();
    let constructed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let creator_flag = constructed.clone();
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_icon(platform::window_icon())
            .with_inner_size(platform::initial_size())
            .with_min_inner_size(platform::minimum_size()),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    #[cfg(target_os = "macos")]
    let opts = eframe::NativeOptions {
        viewport: opts
            .viewport
            .with_decorations(true)
            .with_titlebar_shown(true)
            .with_titlebar_buttons_shown(true)
            .with_title_shown(true)
            .with_fullsize_content_view(false)
            .with_movable_by_background(false),
        ..opts
    };
    #[cfg(target_os = "windows")]
    let opts = eframe::NativeOptions {
        viewport: window_chrome::viewport(opts.viewport),
        ..opts
    };
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    let opts = {
        let mut opts = opts;
        // The default 8192 limit downsamples 8256-wide Nikon originals at 1:1.
        if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut opts.wgpu_options.wgpu_setup {
            #[cfg(windows)]
            if let Some(backends) = display_plan.backends() {
                setup.instance_descriptor.backends = backends;
                startup_trace(match display_plan {
                    display_backend::Plan::Vulkan => "Vulkan preferred",
                    _ => "DX12 preferred",
                });
            }
            let default_descriptor = setup.device_descriptor.clone();
            setup.device_descriptor = Arc::new(move |adapter| {
                let mut desc = default_descriptor(adapter);
                desc.required_limits.max_texture_dimension_2d =
                    adapter.limits().max_texture_dimension_2d.min(16384);
                desc
            });
        }
        opts
    };
    let result = eframe::run_native(
        WORKSPACE_TITLE,
        opts,
        Box::new(move |cc| {
            creator_flag.store(true, Ordering::Release);
            startup_trace("app creator entered");
            let ctx = &cc.egui_ctx;
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            if let Some(state) = &cc.wgpu_render_state {
                #[cfg(windows)]
                display_backend::record_active(ctx, &state.adapter);
                // The first viewer request can precede winit's first input event.
                ctx.input_mut(|i| {
                    i.max_texture_side = state.device.limits().max_texture_dimension_2d as usize
                });
            }
            ctx.set_theme(egui::ThemePreference::Dark);
            let mut fonts = egui::FontDefinitions::default();
            #[cfg(target_os = "macos")]
            let system_cjk = std::fs::read("/System/Library/Fonts/STHeiti Light.ttc").ok();
            #[cfg(target_os = "windows")]
            let system_cjk = std::env::var_os("WINDIR").and_then(|dir| {
                let dir = PathBuf::from(dir).join("Fonts");
                ["msyh.ttc", "msyh.ttf", "Deng.ttf", "simsun.ttc"]
                    .into_iter()
                    .find_map(|name| std::fs::read(dir.join(name)).ok())
            });
            #[cfg(not(any(target_os = "windows", target_os = "macos")))]
            let system_cjk = None::<Vec<u8>>;
            if let Some(bytes) = system_cjk {
                fonts.font_data.insert(
                    "system-cjk".into(),
                    egui::FontData::from_owned(bytes).into(),
                );
                for family in fonts.families.values_mut() {
                    family.push("system-cjk".into());
                }
            }
            let mut card_fonts = fonts.families[&egui::FontFamily::Proportional].clone();
            if fonts.font_data.contains_key("system-cjk") {
                card_fonts.retain(|name| name != "system-cjk");
                card_fonts.insert(0, "system-cjk".into());
            }
            fonts.families.insert(shooting::font_family(), card_fonts);
            ctx.set_fonts(fonts);
            ctx.options_mut(|o| o.zoom_with_keyboard = false);
            let mut style = (*ctx.style()).clone();
            style.spacing.item_spacing = vec2(5., 5.);
            style.spacing.interact_size = vec2(36., 22.);
            style.spacing.button_padding = vec2(7., 3.);
            style.visuals = egui::Visuals::dark();
            style.visuals.panel_fill = PANEL;
            style.visuals.window_fill = PANEL;
            style.visuals.extreme_bg_color = FIELD;
            style.visuals.faint_bg_color = Color32::from_gray(37);
            style.visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1_f32, DIVIDER);
            style.visuals.widgets.noninteractive.fg_stroke =
                egui::Stroke::new(1_f32, Color32::from_gray(205));
            for w in [
                &mut style.visuals.widgets.inactive,
                &mut style.visuals.widgets.hovered,
                &mut style.visuals.widgets.active,
                &mut style.visuals.widgets.open,
            ] {
                w.corner_radius = egui::CornerRadius::same(2);
            }
            style.visuals.selection.bg_fill = Color32::from_rgb(100, 80, 32);
            style.visuals.selection.stroke.color = ACCENT;
            style.visuals.widgets.active.fg_stroke.color = Color32::WHITE;
            motion::configure_style(&mut style);
            ctx.set_style_of(egui::Theme::Dark, style);
            let mut args = std::env::args_os().skip(1);
            let mut mode = if cfg!(windows) {
                Mode::CameraMatched
            } else {
                Mode::Independent
            };
            let mut explicit_engine = false;
            let mut view = ViewMode::Single;
            let mut full = false;
            let mut startup_settings = false;
            let mut capture = None;
            let mut capture_size = None;
            let mut window_size = None;
            let mut capture_menu = false;
            let mut workshop_menus = false;
            let mut capture_exit = false;
            let mut restore_monitors = false;
            let mut settings_dir = None;
            let mut first = None;
            let mut appearance = Appearance::Studio;
            let mut appearance_override = false;
            let mut startup_percent = None;
            let mut startup_scale = None;
            let mut panel_override = None;
            while let Some(arg) = args.next() {
                if arg == "--adjustments=lightroom" {
                    panel_override = Some(AdjustmentLayout::Lightroom);
                } else if arg == "--adjustments=workshop" {
                    panel_override = Some(AdjustmentLayout::Workshop);
                } else if arg == "--ui=reference" {
                    appearance = Appearance::Reference;
                    appearance_override = true;
                } else if arg == "--ui=classic" {
                    appearance = Appearance::Classic;
                    appearance_override = true;
                } else if arg == "--ui=studio" {
                    appearance = Appearance::Studio;
                    appearance_override = true;
                } else if arg == "--engine=alternate"
                    || (cfg!(target_os = "macos") && arg == "--engine=core-image")
                {
                    mode = Mode::AlternateRequired;
                    #[cfg(target_os = "macos")]
                    if arg == "--engine=core-image" {
                        mode = Mode::CoreImage;
                    }
                    explicit_engine = true;
                } else if arg == "--engine=auto" {
                    mode = Mode::Auto;
                    explicit_engine = true;
                } else if arg == "--engine=rust" || arg == "--engine=independent" {
                    mode = Mode::Independent;
                    explicit_engine = true;
                } else if arg == "--engine=camera" {
                    mode = Mode::CameraMatched;
                    explicit_engine = true;
                } else if arg == "--settings" {
                    startup_settings = true;
                } else if arg == "--full-frame" {
                    full = true;
                } else if arg.to_str().is_some_and(|s| s.starts_with("--view=")) {
                    view = arg
                        .to_str()
                        .and_then(|s| s.strip_prefix("--view="))
                        .and_then(ViewMode::parse)
                        .unwrap_or_default();
                } else if let Some(value) = arg.to_str().and_then(|s| s.strip_prefix("--ui-scale="))
                {
                    startup_scale = value.parse::<u16>().ok().filter(|v| {
                        (nefkon_core::preferences::MIN_UI_SCALE
                            ..=nefkon_core::preferences::MAX_UI_SCALE)
                            .contains(v)
                    });
                } else if let Some(percent) =
                    arg.to_str().and_then(|s| s.strip_prefix("--zoom-percent="))
                {
                    startup_percent = percent
                        .parse::<f32>()
                        .ok()
                        .filter(|x| x.is_finite() && (5.0..=100.).contains(x));
                } else if let Some(size) =
                    arg.to_str().and_then(|s| s.strip_prefix("--window-size="))
                {
                    window_size = size
                        .split_once('x')
                        .and_then(|(w, h)| Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?)));
                } else if let Some(size) =
                    arg.to_str().and_then(|s| s.strip_prefix("--capture-size="))
                {
                    capture_size = size
                        .split_once('x')
                        .and_then(|(w, h)| Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?)));
                } else if arg == "--restore-multi-layout" {
                    restore_monitors = true;
                } else if arg == "--settings-dir" {
                    settings_dir = args.next().map(PathBuf::from);
                } else if arg == "--workshop-menus" {
                    workshop_menus = true;
                } else if arg == "--capture-file-menu" || arg == "--capture-menu" {
                    capture_menu = true;
                } else if arg == "--capture-exit" {
                    capture_exit = true;
                } else if arg == "--capture-ui" {
                    capture = args.next().map(PathBuf::from);
                } else {
                    first = Some(arg);
                    break;
                }
            }
            let dir = first
                .map(PathBuf::from)
                .unwrap_or_else(platform::start_folder);
            let requested_window_size = window_size
                .or(capture_size)
                .filter(|size| valid_requested_window_size(*size));
            if workshop_menus {
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("workshop-menus"), true));
            }
            components::set_mode(ctx, appearance);
            #[cfg(windows)]
            let private_manifest = std::env::current_exe().ok().and_then(|p| {
                p.parent()
                    .map(|dir| dir.join(nefkon_core::local_provider::PRIVATE_CONFIG_NAME))
            });
            #[cfg(windows)]
            let use_normal_settings = settings_dir.is_none();
            let preference_path = settings_dir
                .map(|p| p.join("preferences.toml"))
                .or_else(nefkon_core::preferences::default_path);
            #[cfg(windows)]
            let provider_state = nefkon_core::local_provider::load_unified(
                preference_path.as_deref(),
                private_manifest.as_deref(),
                use_normal_settings,
            );
            #[cfg(windows)]
            let engines = {
                let legacy = Registry::configured();
                if legacy.alternate_id().is_some() {
                    legacy
                } else {
                    match &provider_state {
                        nefkon_core::local_provider::State::Ready(p) => {
                            Registry::with_local_provider(p.clone()).unwrap_or_default()
                        }
                        _ => Registry::default(),
                    }
                }
            };
            #[cfg(target_os = "macos")]
            let provider_state =
                nefkon_core::local_provider::load(preference_path.as_deref(), None);
            #[cfg(target_os = "macos")]
            let engines = {
                let base = match &provider_state {
                    nefkon_core::local_provider::State::Ready(p) => {
                        Registry::with_local_provider(p.clone()).unwrap_or_default()
                    }
                    _ => Registry::default(),
                };
                apple_raw::registry(base)
            };
            #[cfg(any(windows, target_os = "macos"))]
            if !explicit_engine
                && provider_state.ready_path().is_some()
                && !preference_path.as_ref().is_some_and(|p| p.exists())
            {
                mode = Mode::Auto;
            }
            startup_trace("before workspace");
            #[cfg(any(windows, target_os = "macos"))]
            let mut workspace = Workspace::new_with_registry(ctx, dir, mode, capture, engines);
            #[cfg(not(any(windows, target_os = "macos")))]
            let mut workspace = Workspace::new(ctx, dir, mode, capture);
            #[cfg(any(windows, target_os = "macos"))]
            {
                workspace.local_provider_ui = provider_ui::ProviderUi::with_state(provider_state);
            }
            startup_trace("after workspace");
            workspace.reference_layout = capture_size.is_some();
            workspace.requested_window_size = requested_window_size;
            workspace.capture_menu = capture_menu && workspace.capture.is_some();
            workspace.capture_exit = capture_exit && workspace.capture.is_some();
            workspace.preference_path = preference_path;
            // Explicit command-line engine or capture mode takes priority over persisted defaults.
            if !workspace.reference_layout {
                workspace.load_preferences(ctx, mode == Mode::Auto);
                if explicit_engine && workspace.mode != mode {
                    workspace.mode = mode;
                    workspace.canvas = None;
                    workspace.request();
                }
                workspace.load_albums();
                if workspace.capture.is_none() {
                    workspace.load_sync_mode();
                    workspace.restore_batch();
                }
                workspace
                    .utility
                    .configure_queue(workspace.preference_path.as_deref());
            }

            // Explicit UI mode is a session/test override, never a preference write.
            if appearance_override {
                components::set_mode(ctx, appearance);
            }
            if let Some(layout) = panel_override {
                workspace.adjustment_layout = layout;
            }
            if let Some(scale) = startup_scale.or(workspace.reference_layout.then_some(100)) {
                workspace.ui_scale = scale;
            }
            // Before the first input pass there is no previous viewport to rescale.
            ctx.options_mut(|o| o.zoom_factor = f32::from(workspace.ui_scale) / 100.);
            workspace.set_view(view);
            if view == ViewMode::Single
                && let Some(pct) = startup_percent
            {
                workspace.source_zoom(pct);
            }
            workspace.startup_full = full;
            if startup_settings && (workspace.capture.is_none() || cfg!(windows)) {
                workspace.open_settings(ctx);
            }
            Ok({
                if restore_monitors {
                    workspace.queue_restore();
                }
                startup_trace("creator completed");
                Box::new(workspace)
            })
        }),
    );
    // Winit cannot safely recreate the event loop in the same process.
    // Before the workspace creator only, try Vulkan → DX12 → normal WGPU
    // selection. Do not restart active edits or override explicit WGPU_BACKEND.
    #[cfg(windows)]
    if result.is_err() && !constructed.load(Ordering::Acquire)
        && let Some(fallback) = display_plan.fallback()
    {
        startup_trace(match display_plan {
            display_backend::Plan::Vulkan => "Vulkan initialization failed; DX12 relaunch",
            _ => "DX12 initialization failed; fallback relaunch",
        });
        if let Ok(exe) = std::env::current_exe()
            && std::process::Command::new(exe)
                .args(std::env::args_os().skip(1))
                .env("NEFKON_WGPU_FALLBACK", fallback)
                .spawn()
                .is_ok()
        {
            return Ok(());
        }
    }
    result
}

#[derive(Default)]
struct History {
    undo: Vec<Edits>,
    redo: Vec<Edits>,
    gesture: bool,
}
impl History {
    fn push(&mut self, previous: Edits, pointer: bool) {
        if !pointer || !self.gesture {
            if self.undo.len() == 128 {
                self.undo.remove(0);
            }
            self.undo.push(previous);
        }
        self.redo.clear();
        self.gesture = pointer;
    }
    fn step(&mut self, now: Edits, redo: bool) -> Option<Edits> {
        self.gesture = false;
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        let e = from.pop()?;
        to.push(now);
        Some(e)
    }
}
#[derive(Default, PartialEq, Eq, Hash)]
enum Inspector {
    #[default]
    Adjust,
    Info,
    Metadata,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum GalleryLayout {
    Grid,
    Horizontal,
    Vertical,
    List,
}
/// Fixed-size cells let us skip both painting and widget construction off screen.
struct GalleryGeometry {
    cols: usize,
    step: Vec2,
    tile: Vec2,
    size: Vec2,
    range: std::ops::Range<usize>,
}

impl GalleryGeometry {
    fn new(
        layout: GalleryLayout,
        tile: Vec2,
        gap: Vec2,
        viewport: egui::Rect,
        count: usize,
    ) -> Self {
        let step = tile + gap;
        let cols = match layout {
            GalleryLayout::Horizontal => count.max(1),
            GalleryLayout::Grid => (((viewport.width() + gap.x) / step.x).floor() as usize)
                .max(1)
                .min(count.max(1)),
            _ => 1,
        };
        let rows = count.div_ceil(cols);
        let size = (vec2(cols as f32, rows as f32) * step - gap).max(Vec2::ZERO);
        let (start, end, span, per_line) = if layout == GalleryLayout::Horizontal {
            (viewport.left(), viewport.right(), step.x, 1)
        } else {
            (viewport.top(), viewport.bottom(), step.y, cols)
        };
        let first = (start / span).floor() as usize * per_line;
        let last = (end / span).ceil() as usize * per_line;
        let range = if count <= 32 {
            0..count
        } else {
            first.min(count)..last.min(count)
        };
        Self {
            cols,
            step,
            tile,
            size,
            range,
        }
    }

    fn rect(&self, origin: egui::Pos2, index: usize) -> egui::Rect {
        let cell = vec2((index % self.cols) as f32, (index / self.cols) as f32);
        egui::Rect::from_min_size(origin + cell * self.step, self.tile)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ViewMode {
    Grid,
    List,
    #[default]
    Single,
    Two,
    Four,
    BeforeAfter,
}
impl ViewMode {
    fn name(self) -> &'static str {
        match self {
            Self::Grid => "缩略图网格",
            Self::List => "缩略图列表",
            Self::Single => "图像查看器",
            Self::Two => "两张图像",
            Self::Four => "四张图像",
            Self::BeforeAfter => "调整前后",
        }
    }
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "grid" => Self::Grid,
            "list" => Self::List,
            "single" => Self::Single,
            "two" => Self::Two,
            "four" => Self::Four,
            "before" => Self::BeforeAfter,
            _ => return None,
        })
    }
    fn count(self) -> usize {
        match self {
            Self::Two | Self::BeforeAfter => 2,
            Self::Four => 4,
            _ => 0,
        }
    }
}
#[derive(Clone, PartialEq)]
struct CompareStamp {
    path: PathBuf,
    edits: Edits,
    mode: Mode,
    embedded: bool,
    full_pixels: bool,
}
// Only share an exact, source-bound result. AI and raster mask assets require
// their own cryptographic validation; SDK grain may be stochastic.
#[derive(Clone)]
struct CompareMainFrame {
    request: CompareStamp,
    source: Option<jobs::FileStamp>,
}
impl CompareMainFrame {
    fn eligible(edit: &Edits) -> bool {
        let effective = edit.effective();
        !edit.masks.contains_raster()
            && effective.ai_denoise == 0
            && effective.native_grain.is_none()
    }
    fn matches(&self, requested: &CompareStamp) -> bool {
        self.request == *requested
    }
    fn current_source(&self) -> bool {
        self.source.is_some() && jobs::FileStamp::read(&self.request.path) == self.source
    }
}
#[test]
fn comparison_exact_frame_identity_rejects_different_quality_and_replaced_source() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("comparison.NEF");
    std::fs::write(&path, b"original sample").unwrap();
    let request = CompareStamp {
        path: path.clone(), edits: Edits::default(), mode: Mode::AlternateRequired,
        embedded: false, full_pixels: true,
    };
    let main = CompareMainFrame { request: request.clone(), source: jobs::FileStamp::read(&path) };
    assert!(main.matches(&request));
    assert!(main.current_source());
    assert!(!main.matches(&CompareStamp { full_pixels: false, ..request.clone() }));
    assert!(!main.matches(&CompareStamp { edits: Edits { ev: 1., ..Edits::default() }, ..request.clone() }));
    assert!(!CompareMainFrame::eligible(&Edits { ai_denoise: 10, ..Edits::default() }));
    assert!(!CompareMainFrame::eligible(&Edits { native_grain: Some([2, 0]), ..Edits::default() }));
    std::fs::write(&path, b"changed source and length").unwrap();
    assert!(!main.current_source());
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct PaneView {
    native: bool,
    zoom: f32,
    // Displacement from the image centre as a fraction of the oriented raster.
    offset: Vec2,
    // A normalized anchor survives replacement of the fitted preview by
    // full-resolution pixels and differing Retina/Windows DPI.
    anchor: Option<ZoomAnchor>,
}
impl Default for PaneView {
    fn default() -> Self {
        Self {
            native: false,
            zoom: 1.,
            offset: Vec2::ZERO,
            anchor: None,
        }
    }
}
impl PaneView {
    fn image_rect(self, area: egui::Rect, src: Vec2, dpi: f32, ready: bool) -> egui::Rect {
        let fit = (area.shrink(4.).size() / src).min_elem().max(0.);
        let scale = match (self.native, ready) {
            (true, true) => self.zoom / dpi,
            (true, false) => fit,
            (false, _) => fit * self.zoom,
        };
        let size = src * scale;
        let limit = ((size - area.size()) * 0.5).max(Vec2::ZERO);
        let offset = self.anchor.filter(|_| !self.native || ready).map_or(self.offset, |anchor| {
            Vec2::splat(0.5) - anchor.center(size, area.size())
        });
        let shift = (offset * size).clamp(-limit, limit);
        let mut min = area.center() + shift - size * 0.5;
        if self.native && ready {
            min = (min * dpi).round() / dpi;
        }
        egui::Rect::from_min_size(min, size)
    }

    fn toggle_original(self, anchor: ZoomAnchor) -> Self {
        if self.native || (self.zoom-1.).abs()>1e-5 {
            Self::default()
        } else {
            Self { native: true, anchor: Some(anchor), ..Default::default() }
        }
    }

    #[allow(clippy::too_many_arguments, reason = "one comparison viewport geometry and zoom operation")]
    fn wheel(self, ratio: f32, anchor: ZoomAnchor, area: egui::Rect, src: Vec2, source: Option<Vec2>, dpi: f32, ready: bool) -> Self {
        if !ratio.is_finite() || ratio<=0. {return self;}
        if self.native {
            // A rapid wheel gesture while full pixels load updates the desired
            // scale and normalized anchor, without restarting the worker.
            let source=if ready {Some(src)} else {source};
            let target=(self.zoom*ratio).clamp(0.01,5.);
            if ratio<1. && source.is_some_and(|size|target<=(area.shrink(4.).size()/size).min_elem()*dpi) {return Self::default();}
            Self{zoom:target,anchor:Some(anchor),..self}
        } else {
            let target=(self.zoom*ratio).clamp(1.,5.);
            if target<=1. {return Self::default();}
            if let Some(source)=source {
                let fit=(area.shrink(4.).size()/source).min_elem()*dpi;
                if target*fit>=1. {
                    return Self{native:true,zoom:(target*fit).clamp(0.01,5.),anchor:Some(anchor),..self};
                }
            }
            Self{zoom:target,anchor:Some(anchor),..self}
        }
    }

    fn dragged(self, area: egui::Rect, image: egui::Rect, delta: Vec2) -> Vec2 {
        let size = image.size().max(Vec2::splat(1.));
        let limit = ((size - area.size()) * 0.5).max(Vec2::ZERO) / size;
        let current = self.anchor.map_or(self.offset, |anchor| Vec2::splat(0.5)-anchor.center(size, area.size()));
        (current.clamp(-limit, limit) + delta / size).clamp(-limit, limit)
    }
}
#[derive(Default)]
struct ComparePane {
    path: Option<PathBuf>,
    meta: Option<nefkon_core::photo::Photo>,
    stamp: Option<CompareStamp>,
    waiting_main: Option<CompareStamp>,
    request: u64,
    ticket: Arc<()>,
    texture: Option<TextureHandle>,
    label: String,
    histogram: Option<Box<[[u32; 256]; 3]>>,
    failed: bool,
    native_ready: bool,
    resolved_edits: Option<Box<Edits>>,
    view: PaneView,
}
impl ComparePane {
    fn for_path(path: Option<PathBuf>) -> Self {
        Self {
            meta: path.as_ref().and_then(|p| nefkon_core::photo::read(p).ok()),
            path,
            ..Default::default()
        }
    }
}
struct CompareView {
    kind: ViewMode,
    panes: Vec<ComparePane>,
    active: usize,
    linked: bool,
    before: Edits,
    before_original: bool,
    before_rebuilt: bool,
}
impl CompareView {
    fn baseline_short(&self) -> &'static str {
        if self.before_original {
            "无调整"
        } else if self.before_rebuilt {
            "已更新快照"
        } else {
            "进入时快照"
        }
    }
    fn baseline_caption(&self) -> String {
        if self.before_original {
            "无调整 · 当前显影方式".into()
        } else {
            format!(
                "{} {}",
                self.baseline_short(),
                self.panes.first().and_then(|p| p.path.as_deref())
                    .map_or_else(|| format!("{:+.2} EV", self.before.effective().ev),
                        |p| input_edit::exposure_caption(p, self.before.effective().ev))
            )
        }
    }
    fn baseline_controls(&mut self, ui: &mut Ui, current: Edits) {
        ui.label("同图前后 · 左图基准");
        ui.radio_value(
            &mut self.before_original,
            false,
            if self.before_rebuilt {
                "保留已更新快照"
            } else {
                "进入时快照"
            },
        );
        ui.radio_value(&mut self.before_original, true, "无调整基准")
            .on_hover_text("使用当前显影方式，从默认无编辑配方生成；不修改照片或当前编辑。");
        if ui.button("以当前设置更新快照").clicked() {
            self.before = current;
            self.before_original = false;
            self.before_rebuilt = true;
        }
    }
    fn sync_view(&mut self, native: bool, zoom: f32) {
        let active = &mut self.panes[self.active].view;
        active.native = native;
        active.zoom = zoom;
        if self.linked {
            let view = *active;
            for pane in &mut self.panes {
                pane.view = view;
            }
        }
    }

    fn pan(&mut self, index: usize, offset: Vec2) {
        for (i, pane) in self.panes.iter_mut().enumerate() {
            if self.linked || index == i {
                pane.view.offset = offset;
                pane.view.anchor = None;
            }
        }
    }

    fn set_viewport(&mut self, index: usize, viewport: PaneView) {
        for (i,pane) in self.panes.iter_mut().enumerate() {
            if self.linked || i == index {
                pane.view = viewport;
            }
        }
    }
}
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum CanvasTool {
    #[default]
    None,
    Gray,
    Crop,
    Local,
    Retouch,
    Mask,
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct ZoomAnchor {
    photo: Vec2,
    viewport: Vec2, // Normalized pointer position in the viewport.
}

impl ZoomAnchor {
    fn center(self, shown: Vec2, available: Vec2) -> Vec2 {
        // A fitted axis remains centered. Otherwise preserve the anchored image point.
        single_center(
            self.photo
                + (Vec2::splat(0.5) - self.viewport) * available / shown.max(Vec2::splat(1.)),
            shown,
            available,
        )
    }
    #[cfg(test)]
    fn offset(self, shown: Vec2, available: Vec2) -> Vec2 {
        // Preserve the point under the cursor. A fitted axis remains centered.
        (self.photo * shown - self.viewport * available)
            .clamp(Vec2::ZERO, (shown - available).max(Vec2::ZERO))
    }
}

// One normalized photo center, independent of scrollbar, DPI, and raster replacement.
fn single_center(center: Vec2, shown: Vec2, available: Vec2) -> Vec2 {
    let half = (available / shown.max(Vec2::splat(1.)) * 0.5).min(Vec2::splat(0.5));
    center.clamp(half, Vec2::splat(1.) - half)
}
fn single_image_rect(viewport: egui::Rect, shown: Vec2, center: Vec2) -> egui::Rect {
    let center = single_center(center, shown, viewport.size());
    egui::Rect::from_center_size(
        viewport.center() + (Vec2::splat(0.5) - center) * shown,
        shown,
    )
}
fn single_drag(center: Vec2, delta: Vec2, shown: Vec2, available: Vec2) -> Vec2 {
    // Response drag_delta is logical-screen displacement since the last frame.
    // Divide exactly once by the displayed dimensions so movement is 1:1.
    single_center(
        center - delta / shown.max(Vec2::splat(1.)),
        shown,
        available,
    )
}
fn oriented_metadata_size(meta: &nefkon_core::photo::Photo, edits: Edits) -> Option<Vec2> {
    let [w,h]=meta.image_dimensions()?;
    let mut size=vec2(w as f32,h as f32);
    if (meta.orientation>=5) ^ (edits.turns%2==1) {size=vec2(size.y,size.x);}
    let [l,t,r,b]=edits.crop;
    size.x *= 1.-l-r;
    size.y *= 1.-t-b;
    (size.x>0. && size.y>0.).then(||size.round())
}
fn image_anchor(pointer: egui::Pos2, image: egui::Rect, viewport: egui::Rect) -> ZoomAnchor {
    ZoomAnchor {
        photo: ((pointer - image.min) / image.size().max(Vec2::splat(1.)))
            .clamp(Vec2::ZERO, Vec2::splat(1.)),
        viewport: ((pointer - viewport.min) / viewport.size().max(Vec2::splat(1.)))
            .clamp(Vec2::ZERO, Vec2::splat(1.)),
    }
}
fn wheel_scale(unit: egui::MouseWheelUnit, delta: f32) -> f32 {
    let log = match unit {
        egui::MouseWheelUnit::Line => delta * 1.25_f32.ln(),
        egui::MouseWheelUnit::Point => delta * 0.005,
        egui::MouseWheelUnit::Page => delta * 0.7,
    };
    log.clamp(-0.9, 0.9).exp()
}

/// An initial denoise or model change is only committed after complete pixels arrive.
#[derive(Clone)]
struct PendingAi {
    path: PathBuf,
    before: Edits,
    target: Edits,
    id: u64,
    native_requested: bool,
    previous_ready: bool,
}
impl PendingAi {
    fn matches_completed(
        &self,
        id: u64,
        selected: Option<&PathBuf>,
        current: Edits,
        shown: &Edits,
    ) -> bool {
        self.id == id
            && selected == Some(&self.path)
            && current.appearance() == self.before.appearance()
            && shown.ai_denoise > 0
            && shown.appearance() == self.target.effective().appearance()
    }
}
/// Physical wheel over the canvas is reciprocal magnification; native Mac
/// point scroll is panning. Nothing over a sidebar or other widget is consumed.
fn viewer_wheel(
    events: &[egui::Event],
    mods: egui::Modifiers,
    mac: bool,
    on_image: bool,
) -> (f32, Vec2, bool) {
    if !on_image {
        return (1., Vec2::ZERO, false);
    }
    let mut ratio = 1.;
    let mut pan = Vec2::ZERO;
    let mut used = false;
    if mods.is_none() {
        for event in events {
            if let egui::Event::MouseWheel { unit, delta, .. } = event {
                if mac && *unit == egui::MouseWheelUnit::Point {
                    pan += *delta;
                    used = true;
                } else if delta.y != 0. {
                    ratio *= wheel_scale(*unit, delta.y);
                    used = true;
                }
            }
        }
    }
    if !mods.shift && !mods.alt && !mods.command && !mods.ctrl {
        for event in events {
            if let egui::Event::Zoom(f) = event
                && f.is_finite()
                && *f > 0.
            {
                ratio *= *f;
                used = true;
            }
        }
    }
    (ratio, pan, used)
}
/// Resolve a wheel's target separately from the hover/click state. Windows can
/// deliver an accurate screen wheel destination before egui sees PointerMoved.
/// Reject stale canvas hover when the actual pointer is already over a panel.
fn viewer_wheel_point(
    queued: Option<egui::Pos2>,
    current: Option<egui::Pos2>,
    viewport: egui::Rect,
    image: egui::Rect,
) -> Option<egui::Pos2> {
    current
        .or(queued)
        .filter(|p| viewport.contains(*p) && image.contains(*p))
}
fn viewer_shift_preview(mods: egui::Modifiers) -> bool {
    mods.shift && !mods.ctrl && !mods.alt && !mods.command && !mods.mac_cmd
}
fn viewer_drag_delta(ui: &Ui, response: &egui::Response) -> Vec2 {
    // Egui Context input is an exclusive lock. Compute response fallback
    // outside it, and on first drag include movement below the threshold.
    let fallback = response.drag_delta();
    if response.drag_started() {
        ui.input(|i| {
            i.pointer
                .press_origin()
                .zip(i.pointer.interact_pos())
                .map_or(fallback, |(a, b)| b - a)
        })
    } else {
        fallback
    }
}
#[derive(Clone)]
struct AdjustmentClipboard {
    source: PathBuf,
    edits: Edits,
}

impl AdjustmentClipboard {
    fn allows_local_paste(&self, target: &Path, fields: Option<catalog::PasteFields>) -> bool {
        !self.edits.masks.contains_raster()
            || fields.is_some_and(|f| !f.local)
            || self.source == target
    }

    fn transfer(&self, target: &Path, before: Edits, fields: Option<catalog::PasteFields>) -> (Edits, bool) {
        let mut after = if let Some(which) = fields {
            which.apply(before, self.edits)
        } else {
            Edits {
                rating: before.rating,
                label: before.label,
                protected: before.protected,
                camera_fit: before.camera_fit,
                ..self.edits
            }
        };
        let preserved = catalog::preserve_raw_authoring(
            &before, &mut after, Some(decode::is_raw(&self.source)), decode::is_raw(target)
        );
        (after, preserved)
    }

    /// The one-click previous-photo action has no module picker. Preserve the
    /// local adjustment group when the previous photo owns a semantic raster.
    fn transfer_previous(&self, target: &Path, before: Edits) -> (Edits, bool, bool) {
        let (mut after, raw_preserved) = self.transfer(target, before, None);
        let local_preserved = !self.allows_local_paste(target, None);
        if local_preserved {
            after.local = before.local;
            after.patches = before.patches;
            after.masks = before.masks;
            after.disabled_groups = (after.disabled_groups & !32) | (before.disabled_groups & 32);
        }
        (after, raw_preserved, local_preserved)
    }
}


#[test]
fn clipboard_binds_mask_to_source_and_keeps_target_raw_authoring() {
    use nefkon_core::masks::{MaskOp, MaskShape};
    let mut source = Edits {
        native_picture: 3,
        native_wb: 4,
        native_kelvin: 6500,
        ev: 0.3,
        warmth: 0.2,
        ..Default::default()
    };
    let layer = source.masks.add_layer().unwrap();
    source.masks.push_component(layer, MaskOp::Add, MaskShape::Raster { content_sha256: [4;32] }).unwrap();
    let clipboard = AdjustmentClipboard { source: PathBuf::from("same.NEF"), edits: source };
    let target = Path::new("other.JPG");
    assert!(!clipboard.allows_local_paste(target, None));
    assert!(clipboard.allows_local_paste(Path::new("same.NEF"), None));
    let fields = catalog::PasteFields{local:false,..catalog::PasteFields::all()};
    assert!(clipboard.allows_local_paste(target, Some(fields)));
    let before = Edits { rating: 4, native_wb: 4, native_kelvin: 3700, ..Default::default() };
    let (after,preserved) = clipboard.transfer(target, before, Some(fields));
    assert!(preserved);
    assert_eq!(after.ev, source.ev);
    assert_eq!(after.warmth, source.warmth);
    assert_eq!(after.native_kelvin, before.native_kelvin);
    assert_eq!(after.rating, before.rating);
    assert_eq!(after.masks, before.masks);
    let mut before = before;
    let layer = before.masks.add_layer().unwrap();
    before.masks.layers[layer].adjustments.ev = 0.2;
    before.masks.push_component(layer, MaskOp::Add, MaskShape::Linear {
        start: [0.2, 0.5], end: [0.8, 0.5]
    }).unwrap();
    before.disabled_groups |= 32;
    let (after, raw, local) = clipboard.transfer_previous(target, before);
    assert!(raw && local);
    assert_eq!(after.ev, source.ev);
    assert_eq!(after.masks, before.masks);
    assert_eq!(after.disabled_groups & 32, before.disabled_groups & 32);
    assert_eq!(after.native_kelvin, before.native_kelvin);
    assert_eq!(after.rating, before.rating);
}

struct Workspace {
    next_photo: Option<PathBuf>,
    jobs: Jobs,
    engines: Registry,
    mode: Mode,
    dir: String,
    current_dir: PathBuf,
    tree: folder_tree::FolderTree,
    browser: browser::Browser,
    reveal_selected: bool,
    gallery_ui: gallery_ui::GalleryUi,
    #[cfg(target_os = "macos")]
    mac_chrome: mac_titlebar::Chrome,
    menu_icon: Option<TextureHandle>,
    export_dialog: Option<quick_export::QuickExport>,
    favorites: Vec<PathBuf>,
    show_navigation: bool,
    show_toolbar: bool,
    icons_only: bool,
    hidden_commands: Vec<CommandIcon>,
    show_navigator: bool,
    show_favorites: bool,
    show_albums: bool,
    navigator_open: bool,
    favorites_open: bool,
    folders_open: bool,
    show_inspector: bool,
    show_strip: bool,
    strip_vertical: bool,
    list_view: bool,
    show_overlay: bool,
    inspector: Inspector,
    histogram_open: bool,
    viewer_histogram: bool,
    viewer_channel: usize,
    full_bars_since: std::time::Instant,
    capture: Option<PathBuf>,
    capture_sent: bool,
    capture_menu: bool,
    requested_window_size: Option<(f32, f32)>,

    capture_exit: bool,
    reference_layout: bool,
    panel_width: f32,
    panel_ratios: [f32; 2],
    capture_attempts: u8,
    capture_last: std::time::Instant,
    files: catalog::GalleryFiles,
    visible: Vec<Item>,
    thumbs: thumbnails::Thumbnails,
    selected: Option<PathBuf>,
    marked: HashSet<PathBuf>,
    edits: HashMap<PathBuf, Edits>,
    snapshots: HashMap<PathBuf, nefkon_core::recipe::Snapshot>,
    dirty: std::collections::HashSet<PathBuf>,
    history: HashMap<PathBuf, History>,
    small_export: bool,
    changed: std::time::Instant,
    save_error: bool,
    filter: Filter,
    filter_open: bool,
    meta: Option<nefkon_core::photo::Photo>,
    show_focus: bool,
    shown_edits: Edits,
    compare_main_frame: Option<CompareMainFrame>,
    preview_pixels: Option<Arc<egui::ColorImage>>,
    exposure_feedback: Option<(u64, TextureHandle)>,
    show_grid: bool,
    show_focus_center: bool,
    show_focus_box: bool,
    hist_channel: u8,
    cursor_rgb: Option<[u8; 3]>,
    canvas_tool: CanvasTool,
    local_index: usize,
    patch_index: usize,
    patch_source: Option<[f32; 2]>,
    local_drag: Option<local_tools::Drag>,
    masks_ui: mask_ui::State,
    crop_start: Option<egui::Pos2>,
    curve_channel: usize,
    curve_drag: Option<usize>,
    free_curve_index: usize,
    curve_popup: bool,
    reference: Option<(String, TextureHandle)>,
    canvas: Option<TextureHandle>,
    canvas_native: bool,
    preview_state: PreviewState,
    ai_pending: Option<PendingAi>,
    auto_tone: auto_tone_ui::State,
    ai_progress: Option<(u64, nefkon_core::engine::AiProgress)>,
    ai_error: Option<(PathBuf, Edits, String)>,
    histogram: [[u32; 256]; 3],
    info: String,
    shown_source: Option<nefkon_core::engine::Source>,
    status: String,
    status_shown: String,
    status_since: std::time::Instant,
    id: u64,
    grid: bool,
    compare_view: Option<CompareView>,
    loupe: loupe::Loupe,
    compare_serial: u64,
    full_frame: bool,
    startup_full: bool,
    utility: utility::Utility,
    xmp_editors: HashMap<PathBuf, utility::XmpEditor>,
    sidecar_review: Option<sidecar::Review>,
    sync: sidecar::Settings,
    preference_path: Option<PathBuf>,
    preference_dialog: bool,
    #[cfg(any(windows, target_os = "macos"))]
    local_provider_ui: provider_ui::ProviderUi,
    native_capability_reader: native_controls::Reader,
    review_selection: Option<Filter>,
    culling: Option<cull::Session>,
    monitors: monitors::Desktop,
    album_book: nefkon_core::albums::Book,
    album_name: String,
    active_album: Option<String>,
    slide_run: Option<slides::Run>,
    ui_scale: u16,
    floating_panel: Option<FloatingPanel>,
    ui_scale_error: Option<String>,
    thumb_size: f32,
    embedded: bool,
    zoom: f32,
    native_zoom: bool,
    exporting: bool,
    camera_tool: camera_fit::CameraTool,
    pending_batch: Option<jobs::Batch>,
    batch_error: Option<String>,
    clipboard: Option<AdjustmentClipboard>,
    paste_fields: catalog::PasteFields,
    grade: grade::BatchGrade,
    version_name: String,
    version_list: Vec<String>,
    tool_search: String,
    tool_search_open: bool,
    focus_tool_search: bool,
    last_tool_query: String,
    basic_open: bool,
    adjustment_layout: AdjustmentLayout,
    tool_order: Vec<tool_order::Block>,
    tool_habits: tool_habits::ToolHabits,
    advanced_tools: bool,
    sorting_tools: bool,
    curve_open: bool,
    nav_path_open: bool,
    choose_folder: bool,
    fixed_zoom_percent: Option<f32>,
    shown_percent: Option<f32>,
    single_fit_percent: Option<f32>,
    fitted_sdk_edge:u32,
    fitted_sdk_changed:std::time::Instant,
    zoom_anchor: Option<ZoomAnchor>,
    single_center: Vec2,
    shift_restore: Option<(bool, Option<f32>, f32, Vec2)>,
}

fn nx_check(ui: &mut Ui, checked: &mut bool, label: &str) -> egui::Response {
    let accent = ui.visuals().selection.stroke.color;
    let shown = if *checked {
        accent
    } else {
        Color32::from_gray(80)
    };
    ui.scope(|ui| {
        ui.spacing_mut().icon_width = 13.;
        ui.spacing_mut().icon_width_inner = 8.;
        let desk = components::studio(ui.ctx());
        let widgets = &mut ui.visuals_mut().widgets;
        widgets.inactive.bg_fill = shown;
        widgets.inactive.fg_stroke = egui::Stroke::new(1.5_f32, Color32::from_gray(18));
        widgets.inactive.bg_stroke = egui::Stroke::new(1_f32, Color32::from_gray(92));
        widgets.hovered.bg_fill = shown;
        widgets.hovered.fg_stroke = egui::Stroke::new(1.5_f32, Color32::from_gray(18));
        widgets.hovered.bg_stroke = egui::Stroke::new(1_f32, accent);
        widgets.active.bg_fill = shown;
        widgets.active.fg_stroke = egui::Stroke::new(1.5_f32, Color32::from_gray(18));
        if desk {
            widgets.inactive.bg_fill = Color32::TRANSPARENT;
            widgets.inactive.fg_stroke = egui::Stroke::new(1.6_f32, accent);
            widgets.inactive.bg_stroke = egui::Stroke::new(1_f32, Color32::from_gray(99));
            widgets.inactive.corner_radius = egui::CornerRadius::same(3);
            widgets.hovered.corner_radius = egui::CornerRadius::same(3);
        }
        let r = ui.checkbox(checked, "");
        r.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *checked, label)
        });
        r.on_hover_text(label)
    })
    .inner
}
fn group_switch(ui: &mut Ui, e: &mut Edits, bit: u8, label: &str) {
    let mut active = ui.is_enabled() && e.disabled_groups & bit == 0;
    if nx_check(ui, &mut active, label).changed() {
        if active {
            e.disabled_groups &= !bit;
        } else {
            e.disabled_groups |= bit;
        }
    }
}
fn image_histogram(img: &egui::ColorImage) -> [[u32; 256]; 3] {
    use rayon::prelude::*;
    img.pixels
        .par_chunks(65536)
        .map(histogram_block)
        .reduce_with(merge_histograms)
        .unwrap_or([[0; 256]; 3])
}

fn histogram_block(block: &[Color32]) -> [[u32; 256]; 3] {
    let mut counts = [[0; 256]; 3];
    for p in block {
        let [r, g, b, _] = p.to_array();
        counts[0][r as usize] += 1;
        counts[1][g as usize] += 1;
        counts[2][b as usize] += 1;
    }
    counts
}

fn merge_histograms(mut a: [[u32; 256]; 3], b: [[u32; 256]; 3]) -> [[u32; 256]; 3] {
    for (x, y) in a.as_flattened_mut().iter_mut().zip(b.as_flattened()) {
        *x += *y;
    }
    a
}

fn viewer_hist(
    ui: &mut Ui,
    area: egui::Rect,
    bins: &[[u32; 256]; 3],
    channel: usize,
    caption: &str,
) {
    let width = (area.width() * 0.23)
        .clamp(76., 180.)
        .min(area.width() - 8.);
    let height = (width * 0.5).min(area.height() * 0.3);
    if width < 32. || height < 16. {
        return;
    }
    let rect = egui::Rect::from_min_size(
        egui::pos2(area.right() - width - 5., area.top() + 5.),
        vec2(width, height),
    );
    let r = ui.allocate_rect(rect, egui::Sense::hover());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Image, true, caption));
    let p = ui.painter().with_clip_rect(rect);
    p.rect_filled(rect, 0., Color32::from_black_alpha(195));
    for i in 1..4 {
        p.vline(
            rect.left() + width * (i as f32) / 4.,
            rect.y_range(),
            (0.6, Color32::from_gray(65)),
        );
    }
    let peak = bins
        .iter()
        .enumerate()
        .filter(|(i, _)| channel == 0 || *i + 1 == channel)
        .flat_map(|(_, v)| v.iter())
        .copied()
        .max()
        .unwrap_or(1)
        .max(1) as f32;
    let colors = [Color32::RED, Color32::GREEN, Color32::BLUE];
    for (i, values) in bins.iter().enumerate() {
        if channel != 0 && channel != i + 1 {
            continue;
        }
        let mut mesh = egui::Mesh::default();
        for (j, &n) in values.iter().enumerate() {
            let x = rect.left() + width * j as f32 / 255.;
            let h = height * (n as f32 / peak).sqrt();
            let color = colors[i].additive();
            mesh.colored_vertex(egui::pos2(x, rect.bottom()), color);
            mesh.colored_vertex(egui::pos2(x, rect.bottom() - h), color);
            if j != 0 {
                let k = (2 * j) as u32;
                mesh.add_triangle(k - 2, k - 1, k);
                mesh.add_triangle(k, k - 1, k + 1);
            }
        }
        p.add(egui::Shape::mesh(mesh));
    }
    p.rect_stroke(rect, 0., (1., Color32::GRAY), egui::StrokeKind::Inside);
    p.text(
        rect.left_top() + vec2(3., 2.),
        egui::Align2::LEFT_TOP,
        caption,
        egui::FontId::proportional(10.),
        Color32::LIGHT_GRAY,
    );
}
fn section(ui: &mut Ui, module: Module, body: impl FnOnce(&mut Ui)) {
    components::section(ui, module, body);
}
fn exposure_slider(ui: &mut Ui, label: &str, edit: &mut Edits, raw: bool) {
    let before = edit.ev;
    let p = input_edit::ExposurePresentation::for_raw(raw);
    nx_slider(ui, if raw { label } else { p.label }, p.key, &mut edit.ev, -p.range, p.range, p.factor, p.step);
    if edit.ev != before {
        edit.disabled_groups &= !4;
    }
}
#[allow(
    clippy::too_many_arguments,
    reason = "one compact numeric control contract"
)]
fn nx_slider(
    ui: &mut Ui,
    label: &str,
    key: &str,
    v: &mut f32,
    lo: f32,
    hi: f32,
    factor: f32,
    step: f32,
) {
    if ui
        .ctx()
        .data(|d| d.get_temp::<bool>(egui::Id::new("lr-adjustment-style")))
        .unwrap_or(false)
    {
        components::lightroom_slider(ui, label, key, v, lo, hi, factor, step);
    } else {
        components::studio_slider(ui, label, key, v, lo, hi, factor, step);
    }
}
#[derive(Clone, Copy)]
enum EditIcon {
    Gray,
    Retouch,
    Local,
    Mask,
    Crop,
    Rotate,
    Grid,
}
fn edit_icon(ui: &mut Ui, kind: EditIcon, label: &str, enabled: bool, active: bool) -> bool {
    ui.add_enabled_ui(enabled, |ui| {
        let studio = components::modern(ui.ctx());
        let (r, response) = ui.allocate_exact_size(
            if components::studio(ui.ctx()) {
                vec2(27., 27.)
            } else if studio {
                vec2(32., 29.)
            } else {
                vec2(28., 26.)
            },
            egui::Sense::click(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
        });
        let p = ui.painter();
        if studio {
            components::icon_surface(ui, &response, active);
        } else if response.hovered() || response.has_focus() {
            p.rect_filled(r, 2., Color32::from_gray(66));
        }
        let c = if studio && active && enabled {
            ACCENT
        } else {
            Color32::from_gray(if enabled { 195 } else { 104 })
        };
        let s = egui::Stroke::new(1.8_f32, c);
        let at = |x, y| r.center() + vec2(x, y);
        match kind {
            EditIcon::Gray => {
                p.line_segment([at(-8., 8.), at(6., -6.)], s);
                p.line_segment([at(-6., 9.), at(8., -5.)], s);
                p.line_segment([at(1., -7.), at(8., 0.)], s);
                p.circle_filled(at(6., -6.), 2.5, c);
                p.line_segment([at(-9., 3.), at(-9., 9.)], s);
            }
            EditIcon::Retouch => {
                p.line_segment([at(-5., 5.), at(5., -5.)], egui::Stroke::new(7_f32, c));
                p.circle_filled(at(-5., 5.), 3.5, c);
                p.circle_filled(at(5., -5.), 3.5, c);
                for d in [-2., 2.] {
                    p.line_segment([at(d - 2., -d - 2.), at(d + 2., -d + 2.)], (1., FIELD));
                }
                for (x, y) in [(-5., 5.), (5., -5.), (0., 0.)] {
                    p.circle_filled(at(x, y), 0.8, FIELD);
                }
            }
            EditIcon::Local => {
                p.circle_filled(at(-8., -6.), 2.4, c);
                p.line_segment([at(-6., -6.), at(-3., -6.)], (1.2, c));
                p.line_segment([at(-3., -6.), at(-3., 6.)], (1.2, c));
                for (y, x) in [(-6., 2.), (0., 6.), (6., 4.)] {
                    p.line_segment([at(-3., y), at(9., y)], (1.2, c));
                    p.circle_filled(at(x, y), 1.9, c);
                }
            }
            EditIcon::Mask => {
                p.circle_stroke(r.center(), 8., s);
                for n in 0..8 {
                    let a = n as f32 * std::f32::consts::TAU / 8.;
                    p.circle_filled(r.center() + vec2(a.cos(), a.sin()) * 5., 1.1, c);
                }
            }
            EditIcon::Crop => {
                p.line_segment([at(-5., -9.), at(-5., 5.)], s);
                p.line_segment([at(-5., 5.), at(9., 5.)], s);
                p.line_segment([at(5., 9.), at(5., -5.)], s);
                p.line_segment([at(5., -5.), at(-9., -5.)], s);
            }
            EditIcon::Rotate => {
                let arc = (0..=18)
                    .map(|n| {
                        let a = -0.95 - n as f32 * 0.25;
                        at(7.5 * a.cos(), 7.5 * a.sin())
                    })
                    .collect();
                p.add(egui::Shape::line(arc, s));
                p.add(egui::Shape::convex_polygon(
                    vec![at(1., -4.), at(8., -2.), at(7., -9.)],
                    c,
                    egui::Stroke::NONE,
                ));
                p.rect_stroke(
                    egui::Rect::from_center_size(at(2., 2.), vec2(8., 6.)),
                    0.,
                    (1.2, c),
                    egui::StrokeKind::Inside,
                );
            }
            EditIcon::Grid => {
                p.rect_stroke(
                    egui::Rect::from_center_size(r.center(), vec2(15., 15.)),
                    0.,
                    s,
                    egui::StrokeKind::Inside,
                );
                p.line_segment([at(-7., 0.), at(7., 0.)], s);
                p.line_segment([at(0., -7.), at(0., 7.)], s);
            }
        }
        response
            .on_hover_text(platform::shortcut(label).as_ref())
            .clicked()
    })
    .inner
}
#[derive(Clone, Copy)]
enum ToolbarIcon {
    Undo,
    Redo,
    RotateLeft,
    RotateRight,
    Film,
    FilmPosition,
    Pair,
    Focus,
    Grid,
    Info,
    Histogram,
}
fn toolbar_icon(ui: &mut Ui, kind: ToolbarIcon, label: &str, active: bool) -> bool {
    let (r, response) = ui.allocate_exact_size(vec2(27., 23.), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    let p = ui.painter();
    let c = if !ui.is_enabled() {
        Color32::from_gray(87)
    } else if active {
        ui.visuals().selection.stroke.color
    } else {
        Color32::from_gray(177)
    };
    let ctr = r.center();
    if components::modern(ui.ctx()) {
        components::icon_surface(ui, &response, active);
    } else if response.hovered() || response.has_focus() {
        p.rect_filled(r, 1., Color32::from_gray(69));
    }
    let s = egui::Stroke::new(1.6_f32, c);
    let point = |x, y| ctr + vec2(x, y);
    match kind {
        ToolbarIcon::Undo | ToolbarIcon::Redo => {
            let d = if matches!(kind, ToolbarIcon::Undo) {
                1.
            } else {
                -1.
            };
            let curve = [
                (-7., -3.),
                (-2., -3.),
                (2., -3.),
                (5., -1.),
                (5., 3.),
                (2., 5.),
                (-1., 5.),
            ];
            p.add(egui::Shape::line(
                curve.into_iter().map(|(x, y)| point(x * d, y)).collect(),
                s,
            ));
            p.line_segment([point(-7. * d, -3.), point(-3. * d, -7.)], s);
            p.line_segment([point(-7. * d, -3.), point(-3. * d, 1.)], s);
        }
        ToolbarIcon::RotateLeft | ToolbarIcon::RotateRight => {
            let d = if matches!(kind, ToolbarIcon::RotateLeft) {
                1.
            } else {
                -1.
            };
            if components::reference(ui.ctx()) {
                let gray = if response.hovered() { 85 } else { 66 };
                p.rect_filled(r, 2., Color32::from_gray(gray));
            }
            let arc = [
                (-6., -2.),
                (-4., -5.),
                (0., -7.),
                (4., -5.),
                (7., -1.),
                (5., 3.),
                (1., 6.),
                (-3., 5.),
            ];
            p.add(egui::Shape::line(
                arc.into_iter().map(|(x, y)| point(x * d, y)).collect(),
                s,
            ));
            p.line_segment([point(-6. * d, -2.), point(-8. * d, -5.)], s);
            p.line_segment([point(-6. * d, -2.), point(-2. * d, -1.)], s);
        }
        ToolbarIcon::Film => {
            p.rect_filled(
                egui::Rect::from_min_size(point(-8., -7.), vec2(12., 9.)),
                0.,
                c,
            );
            p.rect_filled(
                egui::Rect::from_min_size(point(-3., -2.), vec2(12., 9.)),
                0.,
                c,
            );
        }
        ToolbarIcon::FilmPosition => {
            let rect = egui::Rect::from_center_size(ctr, vec2(18., 14.));
            p.rect_stroke(rect, 0., s, egui::StrokeKind::Inside);
            p.line_segment([point(-3., -7.), point(-3., 7.)], s);
            p.line_segment([point(-8., 0.), point(-3., 0.)], s);
        }
        ToolbarIcon::Pair => {
            p.rect_filled(
                egui::Rect::from_min_size(point(-8., -8.), vec2(12., 10.)),
                0.,
                c,
            );
            p.rect_stroke(
                egui::Rect::from_min_size(point(-2., -2.), vec2(12., 10.)),
                0.,
                s,
                egui::StrokeKind::Inside,
            );
        }
        ToolbarIcon::Focus => {
            for (x, y, sx, sy) in [
                (-9., -7., 1., 1.),
                (9., -7., -1., 1.),
                (-9., 7., 1., -1.),
                (9., 7., -1., -1.),
            ] {
                p.line_segment([point(x + sx * 5., y), point(x, y)], s);
                p.line_segment([point(x, y), point(x, y + sy * 4.)], s);
            }
            p.circle_filled(ctr, 1.3, c);
        }
        ToolbarIcon::Grid => {
            let rect = egui::Rect::from_min_size(point(-9., -8.), vec2(18., 16.));
            p.rect_stroke(rect, 0., s, egui::StrokeKind::Inside);
            for j in [-3., 3.] {
                p.line_segment([point(j, -8.), point(j, 8.)], s);
                p.line_segment([point(-9., j), point(9., j)], s);
            }
        }
        ToolbarIcon::Info => {
            p.rect_filled(egui::Rect::from_center_size(ctr, vec2(17., 18.)), 2., c);
            p.text(
                ctr,
                egui::Align2::CENTER_CENTER,
                "i",
                egui::FontId::proportional(14.),
                Color32::from_gray(33),
            );
        }
        ToolbarIcon::Histogram => {
            for (i, h) in [5., 11., 16., 9., 13.].into_iter().enumerate() {
                let x = -9. + 4. * i as f32;
                p.rect_filled(
                    egui::Rect::from_min_size(point(x, 8. - h), vec2(3., h)),
                    0.,
                    c,
                );
            }
        }
    }
    response
        .on_hover_text(platform::shortcut(label).as_ref())
        .clicked()
}
#[allow(clippy::too_many_arguments, reason = "shared viewing-option flags")]
fn viewer_marks(
    p: &egui::Painter,
    image: egui::Rect,
    meta: Option<&nefkon_core::photo::Photo>,
    e: &Edits,
    grid: bool,
    focus: bool,
    area: bool,
    center: bool,
) {
    let p = p.with_clip_rect(image);
    if grid {
        for i in [1. / 3., 2. / 3.] {
            let x = image.left() + image.width() * i;
            let y = image.top() + image.height() * i;
            p.vline(x, image.y_range(), (1., Color32::from_white_alpha(100)));
            p.hline(image.x_range(), y, (1., Color32::from_white_alpha(100)));
        }
    }
    if !focus {
        return;
    }
    if let Some(g) = meta.and_then(|m| m.focus.and_then(|f| f.geometry(m.orientation, e))) {
        let xy = |x, y| image.min + vec2(x * image.width(), y * image.height());
        let c = Color32::from_rgb(255, 60, 58);
        if area {
            let b = g.bounds;
            let r = egui::Rect::from_min_max(xy(b[0], b[1]), xy(b[2], b[3]));
            p.rect_stroke(r, 0., (3., Color32::BLACK), egui::StrokeKind::Inside);
            p.rect_stroke(r, 0., (1.5, c), egui::StrokeKind::Inside);
        }
        if center && let Some(v) = g.point {
            let q = xy(v[0], v[1]);
            for wh in [vec2(4., 0.), vec2(0., 4.)] {
                p.line_segment([q - wh, q + wh], (3., Color32::BLACK));
                p.line_segment([q - wh, q + wh], (1.2, c));
            }
        }
    }
}
fn viewer_mode_icon(ui: &mut Ui, mode: ViewMode, active: bool) -> bool {
    if components::reference(ui.ctx()) {
        return chrome::mode_button(ui, mode, active);
    }
    let (rect, r) = ui.allocate_exact_size(vec2(27., 25.), egui::Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, mode.name()));
    let p = ui.painter();
    let c = if active {
        ui.visuals().selection.stroke.color
    } else {
        Color32::from_gray(185)
    };
    if components::modern(ui.ctx()) {
        components::icon_surface(ui, &r, active);
    } else if r.hovered() || r.has_focus() || active {
        p.rect_filled(rect, 2., Color32::from_gray(68));
    }
    let b = egui::Rect::from_center_size(rect.center(), vec2(18., 15.));
    let s = egui::Stroke::new(1.3_f32, c);
    let draw = |x: f32, y: f32, w: f32, h: f32| {
        p.rect_stroke(
            egui::Rect::from_min_size(b.min + vec2(x, y), vec2(w, h)),
            0.,
            s,
            egui::StrokeKind::Inside,
        )
    };
    match mode {
        ViewMode::Grid => {
            for y in [0., 8.] {
                for x in [0., 7., 14.] {
                    draw(x, y, 5., 6.);
                }
            }
        }
        ViewMode::List => {
            for y in [0., 5., 10.] {
                draw(0., y, 4., 4.);
                p.line_segment([b.min + vec2(6., y + 2.), b.min + vec2(18., y + 2.)], s);
            }
        }
        ViewMode::Single => {
            draw(0., 0., 18., 15.);
        }
        ViewMode::Two | ViewMode::BeforeAfter => {
            draw(0., 0., 8., 15.);
            draw(10., 0., 8., 15.);
            if mode == ViewMode::BeforeAfter {
                p.line_segment([b.min + vec2(2., 6.), b.min + vec2(6., 9.)], s);
                p.line_segment([b.min + vec2(12., 9.), b.min + vec2(16., 6.)], s);
            }
        }
        ViewMode::Four => {
            for y in [0., 8.] {
                for x in [0., 10.] {
                    draw(x, y, 8., 7.);
                }
            }
        }
    }
    r.on_hover_text(mode.name()).clicked()
}
fn command_icon(
    ui: &mut Ui,
    kind: CommandIcon,
    label: &str,
    enabled: bool,
    icons_only: bool,
) -> bool {
    ui.add_enabled_ui(enabled, |ui| {
        let reference = components::reference(ui.ctx());
        let (r, response) = ui.allocate_exact_size(
            if icons_only {
                vec2(48., 30.)
            } else if reference {
                vec2(
                    match kind {
                        CommandIcon::PixelShift => 68.,
                        CommandIcon::PictureControl => 54.,
                        CommandIcon::Import | CommandIcon::Export => 60.,
                        _ => 48.,
                    },
                    53.,
                )
            } else if components::modern(ui.ctx()) {
                vec2(70., 52.)
            } else {
                vec2(59., 47.)
            },
            egui::Sense::click(),
        );
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
        let p = ui.painter();
        if response.hovered() || response.has_focus() {
            p.rect_filled(r, 2., Color32::from_gray(70));
        }
        // Disabled controls already inherit egui's reduced opacity.
        let c = Color32::from_gray(if reference && response.hovered() {
            245
        } else {
            200
        });
        let s = egui::Stroke::new(2_f32, c);
        let ctr = egui::pos2(
            r.center().x,
            r.top()
                + if icons_only {
                    15.
                } else if reference {
                    19.
                } else {
                    16.
                },
        );
        let at = |x, y| ctr + vec2(x, y);
        let box_at = |x, y, w, h| {
            p.rect_stroke(
                egui::Rect::from_min_size(at(x, y), vec2(w, h)),
                0.,
                s,
                egui::StrokeKind::Inside,
            )
        };
        match kind {
            CommandIcon::Export if reference => {
                p.add(egui::Shape::line(
                    vec![
                        at(-2., -3.),
                        at(-2., -9.),
                        at(5., -9.),
                        at(10., -4.),
                        at(10., 9.),
                        at(-2., 9.),
                        at(-2., 4.),
                    ],
                    (1.3, c),
                ));
                p.line_segment([at(-11., 0.), at(4., 0.)], s);
                p.add(egui::Shape::convex_polygon(
                    vec![at(0., -5.), at(5., 0.), at(0., 5.)],
                    c,
                    egui::Stroke::NONE,
                ));
            }
            CommandIcon::Import | CommandIcon::Export => {
                p.line_segment([at(-9., 4.), at(-9., 9.)], s);
                p.line_segment([at(-9., 9.), at(9., 9.)], s);
                p.line_segment([at(9., 9.), at(9., 4.)], s);
                let d = if matches!(kind, CommandIcon::Import) {
                    1.
                } else {
                    -1.
                };
                p.line_segment([at(0., -10. * d), at(0., 5. * d)], s);
                p.line_segment([at(-5., 0. * d), at(0., 5. * d)], s);
                p.line_segment([at(0., 5. * d), at(5., 0.)], s);
            }
            CommandIcon::Print => {
                box_at(-10., -3., 20., 12.);
                box_at(-6., -11., 12., 8.);
                box_at(-6., 3., 12., 9.);
                p.circle_filled(at(7., 0.), 1.3, c);
            }
            CommandIcon::Slides => {
                box_at(-11., -9., 20., 15.);
                p.line_segment([at(-8., 9.), at(10., 9.)], s);
                p.line_segment([at(-8., 12.), at(10., 12.)], s);
                p.add(egui::Shape::convex_polygon(
                    vec![at(-3., -5.), at(-3., 3.), at(4., -1.)],
                    c,
                    egui::Stroke::NONE,
                ));
            }
            CommandIcon::External if reference => {
                p.rect_filled(
                    egui::Rect::from_center_size(at(-2., -2.), vec2(19., 18.)),
                    4.,
                    c,
                );
                p.text(
                    at(-2., -2.),
                    egui::Align2::CENTER_CENTER,
                    "APP",
                    egui::FontId::proportional(8.),
                    PANEL,
                );
                p.add(egui::Shape::line(
                    vec![at(10., -3.), at(13., 0.), at(16., -3.)],
                    (1., c),
                ));
                p.line_segment([at(-14., 11.), at(-7., 4.)], s);
            }
            CommandIcon::External => {
                box_at(-10., -6., 14., 15.);
                p.line_segment([at(0., 0.), at(10., -10.)], s);
                p.line_segment([at(3., -10.), at(10., -10.)], s);
                p.line_segment([at(10., -10.), at(10., -3.)], s);
            }
            CommandIcon::Video if reference => {
                box_at(-10., -9., 20., 17.);
                for y in [-7., 4.] {
                    for x in [-7., -2., 3.] {
                        p.rect_filled(egui::Rect::from_min_size(at(x, y), vec2(3., 2.)), 0., c);
                    }
                }
                p.add(egui::Shape::convex_polygon(
                    vec![at(-3., -4.), at(-3., 3.), at(3., -0.5)],
                    c,
                    egui::Stroke::NONE,
                ));
                p.circle_filled(at(8., 6.), 5., PANEL);
                p.circle_stroke(at(8., 6.), 3.5, (1., c));
                p.circle_filled(at(8., 6.), 1., c);
            }
            CommandIcon::Video => {
                box_at(-10., -9., 20., 18.);
                p.line_segment([at(-3., -5.), at(5., 0.)], s);
                p.line_segment([at(5., 0.), at(-3., 5.)], s);
                p.line_segment([at(-3., 5.), at(-3., -5.)], s);
            }
            CommandIcon::PixelShift => {
                box_at(-19., -10., 14., 12.);
                box_at(-15., -6., 14., 12.);
                p.rect_filled(
                    egui::Rect::from_min_size(at(-10., -3.), vec2(32., 13.)),
                    0.,
                    PANEL,
                );
                p.text(
                    at(6., 3.),
                    egui::Align2::CENTER_CENTER,
                    "PIXEL",
                    egui::FontId::proportional(10.),
                    c,
                );
            }
            CommandIcon::PictureControl => {
                box_at(-19., -9., 21., 18.);
                p.add(egui::Shape::line(
                    vec![at(-16., 4.), at(-10., -3.), at(-5., 2.), at(-2., -1.)],
                    (1.5, c),
                ));
                p.text(
                    at(9., 0.),
                    egui::Align2::CENTER_CENTER,
                    "C",
                    egui::FontId::proportional(20.),
                    c,
                );
                p.add(egui::Shape::line(
                    vec![at(16., -1.), at(19., 2.), at(22., -1.)],
                    (1., c),
                ));
            }
        }
        if !icons_only {
            let caption = if reference {
                match kind {
                    CommandIcon::Video => "视频信息",
                    CommandIcon::PictureControl => "自定义优化\n校准",
                    _ => label,
                }
            } else {
                label
            };
            if reference && matches!(kind, CommandIcon::PictureControl) {
                for (line, text) in caption.lines().enumerate() {
                    p.text(
                        egui::pos2(r.center().x, r.bottom() - 15. + line as f32 * 10.),
                        egui::Align2::CENTER_CENTER,
                        text,
                        egui::FontId::proportional(8.5),
                        c,
                    );
                }
            } else {
                p.text(
                    egui::pos2(r.center().x, r.bottom() - if reference { 10. } else { 7. }),
                    egui::Align2::CENTER_CENTER,
                    caption,
                    egui::FontId::proportional(10.),
                    c,
                );
            }
        }
        let hint = match kind {
            CommandIcon::PixelShift => "像素变化合并尚不可用",
            CommandIcon::PictureControl => "尚不支持导入或导出原厂优化校准",
            CommandIcon::Import => "从文件夹导入照片",
            CommandIcon::Video => "查看视频信息",
            CommandIcon::Export => "打开高级导出设置",
            _ => label,
        };
        response
            .on_hover_text(hint)
            .on_disabled_hover_text(hint)
            .clicked()
    })
    .inner
}
fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn histogram_caption(
    selected: bool,
    ready: bool,
    has_image: bool,
    state: PreviewState,
    after: bool,
    embedded: bool,
) -> &'static str {
    if !selected {
        return "未选择照片 · RGB";
    }
    if state == PreviewState::Failed {
        return if has_image {
            "载入失败 · 上一帧 RGB"
        } else {
            "载入失败 · 无统计"
        };
    }
    if !ready {
        return if has_image {
            "计算中 · 已显示帧 RGB"
        } else {
            "计算中 · 等待当前预览"
        };
    }
    if embedded {
        return "内嵌预览 · RGB";
    }
    if after {
        "调整后（当前）· RGB"
    } else {
        "当前预览 · RGB"
    }
}

fn actual_raw_caption(
    state: PreviewState,
    source: Option<&nefkon_core::engine::Source>,
) -> &'static str {
    if state == PreviewState::Loading {
        return "正在显影";
    }
    if state == PreviewState::Failed {
        return "载入失败";
    }
    match source {
        Some(s) if s.provider.ends_with(" AI") => {
            if s.fallback
                .is_some_and(|reason| reason.contains("approximated"))
            {
                match s.provider {
                    "Greycard AI" => "Greycard AI · 原厂近似",
                    "RawNIND AI" => "RawNIND AI · 原厂近似",
                    _ => "Nonlocal AI · 原厂近似",
                }
            } else {
                s.provider
            }
        }
        Some(s)
            if s.fallback
                .is_some_and(|reason| reason.contains("approximated")) =>
        {
            "Rust 近似"
        }
        Some(s) if s.fallback.is_some() => "Rust 回退",
        Some(s) if s.provider == "local RGB16 + Rust raster" => "本地显影 · 独立后处理",
        Some(s) if s.provider == "local RGB16 worker" => "本地外部显影",
        Some(s) if s.provider != "rust" => s.provider,
        _ => "独立 sRGB",
    }
}
#[cfg(test)]
#[test]
fn histogram_labels_do_not_treat_interim_or_failed_frames_as_ready() {
    assert_eq!(
        histogram_caption(true, true, true, PreviewState::Ready, true, false),
        "调整后（当前）· RGB"
    );
    assert_eq!(
        histogram_caption(true, false, true, PreviewState::Loading, true, false),
        "计算中 · 已显示帧 RGB"
    );
    assert_eq!(
        histogram_caption(true, false, false, PreviewState::Loading, false, false),
        "计算中 · 等待当前预览"
    );
    assert_eq!(
        histogram_caption(true, false, true, PreviewState::Failed, true, false),
        "载入失败 · 上一帧 RGB"
    );
    assert_eq!(
        histogram_caption(true, true, true, PreviewState::Ready, false, true),
        "内嵌预览 · RGB"
    );
    assert_eq!(
        histogram_caption(false, false, false, PreviewState::Loading, false, false),
        "未选择照片 · RGB"
    );
}
#[cfg(test)]
#[test]
fn same_photo_comparison_captions_keep_a_snapshot_and_describe_the_actual_baseline() {
    let a = Edits {
        ev: -2.45,
        ..Default::default()
    };
    let mut view = CompareView {
        kind: ViewMode::BeforeAfter,
        panes: vec![],
        active: 1,
        linked: true,
        before: a,
        before_original: false,
        before_rebuilt: false,
    };
    assert_eq!(view.baseline_caption(), "进入时快照 -2.45 EV");
    view.before_original = true;
    assert_eq!(view.baseline_caption(), "无调整 · 当前显影方式");
    assert_eq!(view.before, a);
    view.before_original = false;
    view.before_rebuilt = true;
    view.before.ev = 1.5;
    assert_eq!(view.baseline_caption(), "已更新快照 +1.50 EV");
}
#[cfg(test)]
#[test]
fn source_caption_uses_completed_result_not_requested_mode() {
    use nefkon_core::engine::Source;
    let local = Source {
        provider: "local RGB16 worker",
        fallback: None,
    };
    let fallback = Source {
        provider: "rust",
        fallback: Some("external worker failed"),
    };
    let hybrid = Source {
        provider: "local RGB16 + Rust raster",
        fallback: None,
    };
    assert_eq!(
        actual_raw_caption(PreviewState::Ready, Some(&hybrid)),
        "本地显影 · 独立后处理"
    );
    assert_eq!(
        actual_raw_caption(PreviewState::Ready, Some(&local)),
        "本地外部显影"
    );
    assert_eq!(
        actual_raw_caption(PreviewState::Ready, Some(&fallback)),
        "Rust 回退"
    );
    assert_eq!(
        actual_raw_caption(PreviewState::Loading, Some(&local)),
        "正在显影"
    );
    assert_eq!(
        actual_raw_caption(PreviewState::Failed, Some(&local)),
        "载入失败"
    );
}
impl Workspace {
    #[cfg(any(not(any(windows, target_os = "macos")), test))]
    fn new(ctx: &Context, dir: PathBuf, mode: Mode, capture: Option<PathBuf>) -> Self {
        #[cfg(target_os = "macos")]
        let engines = apple_raw::registry(Registry::default());
        #[cfg(not(target_os = "macos"))]
        let engines = Registry::configured();
        Self::new_with_registry(ctx, dir, mode, capture, engines)
    }
    fn new_with_registry(
        ctx: &Context,
        dir: PathBuf,
        mode: Mode,
        capture: Option<PathBuf>,
        engines: Registry,
    ) -> Self {
        let mut w = Self {
            jobs: Jobs::start(ctx, engines.clone()),

            next_photo: None,
            engines,
            mode,
            dir: String::new(),
            current_dir: PathBuf::new(),
            tree: folder_tree::FolderTree::new(ctx),
            browser: browser::Browser::new(ctx),
            reveal_selected: false,
            gallery_ui: Default::default(),
            #[cfg(target_os = "macos")]
            mac_chrome: Default::default(),
            menu_icon: None,
            export_dialog: None,
            favorites: Vec::new(),
            show_navigation: true,
            show_toolbar: true,
            icons_only: false,
            hidden_commands: Vec::new(),
            show_navigator: true,
            show_favorites: true,
            show_albums: true,
            navigator_open: true,
            favorites_open: false,
            folders_open: true,
            show_inspector: true,
            show_strip: true,
            strip_vertical: !components::studio(ctx),
            list_view: false,
            show_overlay: !components::studio(ctx),
            inspector: Inspector::Adjust,
            histogram_open: components::studio(ctx),
            viewer_histogram: false,
            viewer_channel: 0,
            full_bars_since: std::time::Instant::now(),
            capture,
            capture_sent: false,
            capture_menu: false,
            requested_window_size: None,

            capture_exit: false,
            reference_layout: false,
            panel_width: 0.,
            panel_ratios: [0.167, 0.24],
            capture_attempts: 0,
            capture_last: std::time::Instant::now(),
            files: catalog::GalleryFiles::default(),
            visible: vec![],
            thumbs: thumbnails::Thumbnails::new(ctx),
            selected: None,
            marked: HashSet::new(),
            edits: HashMap::new(),
            snapshots: HashMap::new(),
            dirty: Default::default(),
            history: HashMap::new(),
            small_export: false,
            changed: std::time::Instant::now(),
            save_error: false,
            filter_open: false,
            filter: Filter {
                pair: true,
                ..Default::default()
            },
            meta: None,
            show_focus: !components::modern(ctx),
            shown_edits: Edits::default(),
            compare_main_frame: None,
            preview_pixels: None,
            exposure_feedback: None,
            show_grid: false,
            show_focus_center: true,
            show_focus_box: true,
            hist_channel: 0,
            cursor_rgb: None,
            canvas_tool: CanvasTool::None,
            local_index: 0,
            patch_index: 0,
            patch_source: None,
            local_drag: None,
            masks_ui: mask_ui::State::default(),
            crop_start: None,
            curve_channel: 0,
            curve_drag: None,
            free_curve_index: 0,
            curve_popup: false,
            reference: None,
            canvas: None,
            canvas_native: false,
            preview_state: PreviewState::Loading,
            ai_pending: None,
            auto_tone: Default::default(),
            ai_progress: None,
            ai_error: None,
            histogram: [[0; 256]; 3],
            info: String::new(),
            shown_source: None,
            status: String::new(),
            status_shown: String::new(),
            status_since: std::time::Instant::now(),
            id: 0,
            grid: false,
            compare_view: None,
            loupe: Default::default(),
            compare_serial: 0,
            full_frame: false,
            startup_full: false,
            utility: utility::Utility::default(),
            xmp_editors: HashMap::new(),
            sidecar_review: None,
            sync: Default::default(),
            preference_path: None,
            preference_dialog: false,
            #[cfg(any(windows, target_os = "macos"))]
            local_provider_ui: Default::default(),
            native_capability_reader: Default::default(),
            review_selection: None,
            culling: None,
            monitors: monitors::Desktop::default(),
            album_book: Default::default(),
            album_name: String::new(),
            active_album: None,
            slide_run: None,
            ui_scale: nefkon_core::preferences::DEFAULT_UI_SCALE,
            floating_panel: None,
            ui_scale_error: None,
            thumb_size: 168.,
            embedded: false,
            zoom: 1.,
            native_zoom: false,
            exporting: false,
            camera_tool: Default::default(),
            pending_batch: None,
            batch_error: None,
            clipboard: None,
            paste_fields: Default::default(),
            grade: Default::default(),
            version_name: String::new(),
            version_list: vec![],
            tool_search: String::new(),
            tool_search_open: false,
            focus_tool_search: false,
            last_tool_query: String::new(),
            basic_open: true,
            adjustment_layout: AdjustmentLayout::Workshop,
            tool_order: tool_order::Block::ALL.to_vec(),
            tool_habits: tool_habits::ToolHabits::default(),
            advanced_tools: false,
            sorting_tools: false,
            curve_open: true,
            nav_path_open: false,
            choose_folder: false,
            fixed_zoom_percent: None,
            shown_percent: None,
            single_fit_percent: None,
            fitted_sdk_edge:2048,
            fitted_sdk_changed:std::time::Instant::now(),
            zoom_anchor: None,
            single_center: Vec2::splat(0.5),
            shift_restore: None,
        };
        w.open(dir);
        w
    }

    fn flush(&mut self) -> bool {
        if self.dirty.is_empty() {
            return true;
        }
        let mut errors = Vec::new();
        let mut sync_message = None;
        let mut pending = Vec::new();
        for path in self.dirty.clone() {
            let result = self
                .snapshots
                .get(&path)
                .ok_or_else(|| "无法覆盖损坏或未知版本的记录".to_owned())
                .and_then(|s| {
                    nefkon_core::recipe::save(&path, s, self.edits[&path])
                        .map_err(|e| e.to_string())
                });
            match result {
                Ok(s) => {
                    self.snapshots.insert(path.clone(), s);
                    self.dirty.remove(&path);
                    match self.auto_sync(&path, false) {
                        Ok(Some(s)) => sync_message = Some(s),
                        Err(e) => pending.push(format!("{} · {e}", name(&path))),
                        _ => {}
                    }
                }
                Err(e) => errors.push(format!("{}: {e}", name(&path))),
            }
        }
        if !pending.is_empty() {
            self.sync.notice = Some(format!(
                "本地已保存，{} 张尼康记录待处理。{}",
                pending.len(),
                pending[0]
            ));
            sync_message = Some("本地已保存，尼康记录待核对".into());
        }
        self.save_error = !errors.is_empty();
        self.status = if self.save_error {
            format!("独立记录未保存：{}", errors.join("；"))
        } else {
            sync_message.unwrap_or_else(|| "已保存到 NefKon Edits；原图和尼康记录未改动。".into())
        };
        !self.save_error
    }
    fn open(&mut self, dir: PathBuf) {
        if !self.flush() {
            return;
        }
        self.list_directory(dir, None);
    }

    fn scan_folder_checked(
        dir: PathBuf,
    ) -> std::result::Result<browser::FolderContents, (String, bool)> {
        let target = dir.clone();
        Self::scan_folder(dir).map_err(|e| {
            let missing = e
                .downcast_ref::<std::io::Error>()
                .is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound)
                || !target.exists();
            (e.to_string(), missing)
        })
    }

    fn clear_offline_folder(&mut self, detail: &str) {
        self.browser.cancel();
        self.culling = None;
        self.files.clear();
        self.visible.clear();
        self.active_album = None;
        self.marked.clear();
        self.edits.clear();
        self.history.clear();
        self.grade.reset_folder();
        self.snapshots.clear();
        self.dirty.clear();
        self.save_error = false;
        self.thumbs.clear();
        self.reference = None;
        self.compare_view = None;
        self.selected = None;
        self.canvas = None;
        self.info.clear();
        self.status = format!("无法打开目录，存储介质可能已拔出或路径不存在。{detail}");
    }

    fn scan_folder(mut dir: PathBuf) -> nefkon_core::Result<browser::FolderContents> {
        let mut file = None;
        if dir.is_file() {
            file = dir.file_name().map(|n| n.to_owned());
            dir.pop();
        }
        let expanded = if dir.is_absolute() {
            dir
        } else {
            std::env::current_dir().unwrap_or_default().join(dir)
        };
        let mut files = catalog::scan(&expanded)?;
        let focus = file.map(|n| expanded.join(n));
        browser::include_explicit_dot_photos(&expanded, &mut files, focus.iter().cloned());
        Ok((expanded, files, focus))
    }

    fn reset_folder(&mut self, expanded: PathBuf) {
        self.culling = None;
        self.files.clear();
        self.active_album = None;
        self.marked.clear();
        self.edits.clear();
        self.history.clear();
        self.grade.reset_folder();
        self.snapshots.clear();
        self.save_error = false;
        self.thumbs.clear();
        self.reference = None;
        self.compare_view = None;
        self.dir = expanded.display().to_string();
        self.current_dir = expanded.clone();
        self.tree.select(&expanded);
        self.status.clear();
        self.canvas = None;
        self.info.clear();
        self.histogram = [[0; 256]; 3];
    }

    fn refresh(&mut self) {
        self.refresh_focused(None);
    }
    fn refresh_focused(&mut self, focus: Option<&Path>) {
        self.thumbs.invalidate_order();
        self.reveal_selected = true;
        self.visible = self.files.visible(&self.edits, &self.filter);
        if self.visible.is_empty() {
            self.thumbs.plan(&self.visible, 0..0, None);
        }
        if !self.marked.is_empty() {
            let visible: HashSet<_> = self.visible.iter().map(|i| &i.path).collect();
            self.marked.retain(|p| visible.contains(p));
        }
        if let Some(path) = focus
            && let Some(item) = self
                .visible
                .iter()
                .find(|v| v.path == path || v.jpeg.as_deref() == Some(path))
        {
            self.select(Some(item.path.clone()));
            return;
        }
        if !self
            .visible
            .iter()
            .any(|v| Some(&v.path) == self.selected.as_ref())
        {
            let first = self
                .visible
                .iter()
                .find(|v| self.marked.is_empty() || self.marked.contains(&v.path));
            self.select(first.map(|v| v.path.clone()));
        }
    }

    fn select(&mut self, path: Option<PathBuf>) {
        if self.selected != path {
            if self.auto_tone.busy() && self.status == "正在自动分析照片…" { self.status.clear(); }
            self.auto_tone.cancel();
            self.masks_ui.photo_changed();
            self.ai_pending = None;
            self.ai_progress = None;
            self.ai_error = None;
            self.loupe = Default::default();
            self.shown_edits = Edits::default();
        }
        self.reveal_selected = true;
        self.gallery_ui.align_page = false;
        self.single_center = Vec2::splat(0.5);
        self.zoom_anchor = (cfg!(target_os = "macos")
            && self.native_zoom
            && self.selected.is_none()
            && path.is_some())
        .then_some(ZoomAnchor {
            photo: Vec2::splat(0.5),
            viewport: Vec2::splat(0.5),
        });
        self.shift_restore = None;
        self.fixed_zoom_percent = None;
        self.shown_percent = None;
        self.single_fit_percent = None;
        self.fitted_sdk_edge=2048;
        self.fitted_sdk_changed=std::time::Instant::now();
        if let Some(v) = self.compare_view.as_mut() {
            let view = v.panes[v.active].view;
            if v.kind == ViewMode::BeforeAfter {
                if v.panes.first().is_some_and(|p| p.path != path) {
                    v.before_rebuilt = false;
                    v.before = path
                        .as_ref()
                        .and_then(|p| self.edits.get(p))
                        .copied()
                        .unwrap_or_default()
                        .appearance();
                }
                for pane in &mut v.panes {
                    if pane.path != path {
                        let saved = pane.view;
                        *pane = ComparePane::for_path(path.clone());
                        pane.view = saved;
                    }
                }
            } else if v.panes[v.active].path != path {
                v.panes[v.active] = ComparePane::for_path(path.clone());
                v.panes[v.active].view = view;
            }
        }
        self.meta = path.as_ref().and_then(|p| nefkon_core::photo::read(p).ok());
        self.preview_pixels = None;
        self.exposure_feedback = None;
        self.cursor_rgb = None;
        self.finish_canvas_tool();
        self.camera_tool.leave();
        let previous = self.selected.clone();
        self.selected = path;
        {
            self.next_photo = None;
        }
        // Also serve the navigator when the filmstrip is hidden.
        if let Some(path) = self.selected.as_deref()
            && let Some(index) = self.visible.iter().position(|v| v.path == path)
        {
            self.thumbs
                .plan(&self.visible, index..index + 1, Some(path));
            {
                let reverse = self
                    .visible
                    .get(index + 1)
                    .is_some_and(|v| Some(&v.path) == previous.as_ref());
                self.next_photo = index
                    .checked_add_signed(if reverse { -1 } else { 1 })
                    .and_then(|i| self.visible.get(i))
                    .filter(|v| decode::is_raw(&v.path))
                    .map(|v| v.path.clone());
            }
        }
        self.check_selected_sync();
        self.version_list = self
            .selected
            .as_ref()
            .and_then(|p| nefkon_core::recipe::versions(p).ok())
            .unwrap_or_default();
        self.version_name.clear();
        self.canvas = None;
        self.histogram = [[0; 256]; 3];
        self.info.clear();
        self.zoom = 1.;
        if let Some(v) = &self.compare_view {
            let view = v.panes[v.active].view;
            self.native_zoom = view.native;
            self.zoom = view.zoom;
        }
        self.request();
    }

    fn history_step(&mut self, redo: bool) {
        if let Some(path) = self.selected.clone()
            && let Some(h) = self.history.get_mut(&path)
            && let Some(e) = h.step(self.edits[&path], redo)
        {
            self.edits.insert(path.clone(), e);
            self.dirty.insert(path);
            self.changed = std::time::Instant::now();
            self.save_error = false;
            self.request();
            self.refresh();
            self.status = if redo {
                "已重做编辑"
            } else {
                "已撤销编辑"
            }
            .into();
        }
    }
    fn request(&mut self) {
        // Zoom may change while the initial full-frame AI inference is running.
        // Do not restart that inference; subsequent display quality comes from its cache.
        if let Some(p) = &self.ai_pending
            && self.selected.as_ref() == Some(&p.path)
            && self
                .edits
                .get(&p.path)
                .copied()
                .unwrap_or_default()
                .appearance()
                == p.before.appearance()
        {
            return;
        }
        self.ai_pending = None;
        self.request_render(None);
    }
    fn request_render(&mut self, override_edit: Option<Edits>) {
        self.id += 1;
        self.compare_main_frame = None;
        let full_pixels = self.native_zoom || self.loupe.detail_full_pixels();
        self.canvas_native &= self.canvas.is_some() && full_pixels;
        self.preview_state = PreviewState::Loading;
        if self.canvas.is_none() {
            self.shown_source = None;
        }
        self.ai_progress = None;
        self.jobs.generation.store(self.id, Ordering::Release);
        if let Some(path) = self.selected.clone() {
            let edit =
                override_edit.unwrap_or_else(|| *self.edits.entry(path.clone()).or_default());
            if decode::is_raw(&path) && edit.effective().ai_denoise > 0 && !self.embedded {
                ai_trace(
                    self.id,
                    &format!("request model={} amount={}", edit.ai_model, edit.ai_denoise),
                );
                self.ai_progress = Some((self.id, nefkon_core::engine::AiProgress::Preparing));
            }
            if self.canvas.is_none() && !self.embedded && decode::is_raw(&path) {
                let _ = self.jobs.interim.send((self.id, path.clone()));
            }
            if std::env::var_os("NEFKON_PREVIEW_TRACE").is_some() {
                jobs::preview_trace("request", self.id, &path, &format!("ev={:+.2}", edit.ev));
            }
            let mask_overlay = if self.canvas_tool == CanvasTool::Mask && !self.embedded {
                self.masks_ui.request(&edit)
            } else {
                None
            };
            self.masks_ui.invalidate_preview();
            let adaptive = !full_pixels && mask_overlay.is_none() && self.current_view()==ViewMode::Single
                && self.reference.is_none() && self.zoom<=1.001 && self.fixed_zoom_percent.is_none()
                && !self.loupe.active();
            let preview_edge = if adaptive { self.fitted_sdk_edge } else { 2048 };
            if (full_pixels || preview_edge == 2048)
                && mask_overlay.is_none()
                && CompareMainFrame::eligible(&edit)
            {
                self.compare_main_frame = Some(CompareMainFrame {
                    request: CompareStamp {
                        path: path.clone(), edits: edit.appearance(), mode: self.mode,
                        embedded: self.embedded, full_pixels,
                    },
                    source: None,
                });
            }
            let _ = self.jobs.preview.send(Request {
                preview_edge,
                id: self.id,
                path,
                edit,
                embedded: self.embedded,
                full_pixels,
                mode: self.mode,
                mask_overlay,
            });
        }
    }
    fn begin_ai(&mut self, ctx: &Context, before: Edits, target: Edits) {
        let Some(path) = self.selected.clone() else {
            return;
        };
        if !decode::is_raw(&path) || target.ai_denoise == 0 || target.validate().is_err() || self.ai_pending.is_some() {
            return;
        }
        // Release any resident smart-mask inference session before a new AI denoise job.
        smart_mask::retire();
        self.ai_error = None;
        self.ai_pending = Some(PendingAi {
            path,
            before,
            target,
            id: self.id + 1,
            native_requested: self.native_zoom,
            previous_ready: self.preview_state == PreviewState::Ready && self.canvas.is_some(),
        });
        self.finish_canvas_tool();
        self.status = "正在去杂色".into();
        self.request_render(Some(target));
        ctx.request_repaint();
    }
    fn ai_initial_busy(&self) -> bool {
        if !self.selected.as_deref().is_some_and(decode::is_raw) {
            return false;
        }
        if self.ai_pending.is_some() {
            return true;
        }
        let Some((id, _)) = self.ai_progress else {
            return false;
        };
        if id != self.id || self.preview_state != PreviewState::Loading {
            return false;
        }
        let edit = self.selected.as_ref().and_then(|p| self.edits.get(p));
        edit.is_some_and(|e| {
            e.effective().ai_denoise > 0
                && (self.shown_edits.ai_denoise == 0 || self.shown_edits.ai_model != e.ai_model)
        })
    }
    fn cancel_ai(&mut self, ctx: &Context) {
        self.ai_error = None;
        if let Some(pending) = self.ai_pending.take() {
            ai_trace(self.id, "cancel pending");
            self.id += 1;
            self.jobs.generation.store(self.id, Ordering::Release);
            self.ai_progress = None;
            if pending.previous_ready && self.canvas.is_some() {
                self.preview_state = PreviewState::Ready;
            } else {
                self.request();
            }
            self.status = "已取消去杂色".into();
            ctx.request_repaint();
        } else if let Some(path) = &self.selected
            && decode::is_raw(path)
        {
            let mut edit = self.edits.get(path).copied().unwrap_or_default();
            if edit.ai_denoise > 0 {
                edit.ai_last_amount = edit.ai_denoise;
                edit.ai_denoise = 0;
                self.change_edit(ctx, edit);
            }
        }
    }
    fn receive(&mut self, ctx: &Context) {
        self.thumbs.receive(ctx);
        while let Ok(event) = self.jobs.events.try_recv() {
            match event {
                Event::AiProgress(id, progress)
                    if id == self.id && self.selected.as_deref().is_some_and(decode::is_raw) => {

                    ai_trace(id, &format!("progress {progress:?}"));
                    if self.ai_pending.is_some()
                        && matches!(progress,nefkon_core::engine::AiProgress::Inference{done,total:Some(total)} if done>0&&done<total)
                    {
                        let key = egui::Id::new("ai-capture-progress-request");
                        let first = ctx.data_mut(|d| {
                            if d.get_temp::<u64>(key) == Some(id) {
                                false
                            } else {
                                d.insert_temp(key, id);
                                true
                            }
                        });
                        if first {
                            ai_capture(ctx, id, "processing");
                        }
                    }
                    self.ai_progress = Some((id, progress));
                    ctx.request_repaint();
                }
                Event::Preview(id, path, frame, shown, state)
                    if id == self.id && self.selected.as_ref() == Some(&path) =>
                {
                    // A camera preview can finish after the actual RAW or an error.
                    // Never downgrade a completed image or hide a development error.
                    let interim = state == PreviewState::Loading;
                    if (interim && !path.is_file())
                        || frame
                            .stamp
                            .is_some_and(|stamp| jobs::FileStamp::read(&path) != Some(stamp))
                    {
                        jobs::preview_trace(
                            "reject-source-change",
                            id,
                            &path,
                            "file disappeared or changed",
                        );
                        if !interim && path.is_file() {
                            self.ai_pending = None;
                            self.request_render(None);
                        }
                        continue;
                    }
                    if interim
                        && (self.canvas.is_some() || self.preview_state == PreviewState::Ready)
                    {
                        jobs::preview_trace(
                            "reject-interim",
                            id,
                            &path,
                            "after completed/retained frame",
                        );
                        continue;
                    }
                    if std::env::var_os("NEFKON_PREVIEW_TRACE").is_some() {
                        jobs::preview_trace(
                            "accept",
                            id,
                            &path,
                            &format!(
                                "{state:?} ev={:+.2} {}x{} hist={}",
                                shown.ev,
                                frame.image.size[0],
                                frame.image.size[1],
                                frame.histogram[0]
                                    .iter()
                                    .map(|x| u64::from(*x))
                                    .sum::<u64>()
                            ),
                        );
                    }
                    let mut refresh_ai_quality = false;
                    if !interim {
                        self.ai_progress = None;
                        if let Some(p) = self.ai_pending.take() {
                            if p.matches_completed(
                                id,
                                self.selected.as_ref(),
                                self.edits.get(&p.path).copied().unwrap_or_default(),
                                &shown,
                            ) {
                                let current = self.edits.get(&p.path).copied().unwrap_or_default();
                                let target = Edits {
                                    rating: current.rating,
                                    label: current.label,
                                    protected: current.protected,
                                    ..p.target
                                };
                                self.history
                                    .entry(p.path.clone())
                                    .or_default()
                                    .push(current, false);
                                self.edits.insert(p.path.clone(), target);
                                self.dirty.insert(p.path.clone());
                                self.changed = std::time::Instant::now();
                                self.save_error = false;
                                self.ai_error = None;
                                self.status = "去杂色已完成".into();
                                ai_trace(id, "commit complete");
                                ai_capture(ctx, id, "completed");
                                refresh_ai_quality = p.native_requested != self.native_zoom;
                                let _ = self.tool_habits.record(
                                    tool_order::Block::Detail,
                                    &p.before,
                                    &p.target,
                                    self.preference_path.as_deref(),
                                );
                                ctx.request_repaint_after(std::time::Duration::from_millis(450));
                            } else {
                                // A real adjustment changed during the pending render; do not publish its stale pixels.
                                self.request_render(None);
                                continue;
                            }
                        }
                    }
                    let failed = interim && self.preview_state == PreviewState::Failed;
                    let jobs::Frame {
                        image: img,
                        histogram,
                        label: info,
                        native,
                        source_dimensions,
                        resolved_edits,
                        source,
                        stamp,
                        mask_preview,
                    } = frame;
                    if state == PreviewState::Ready && self.canvas_tool == CanvasTool::Mask {
                        self.masks_ui.accept_preview(ctx, mask_preview);
                    }
                    if state == PreviewState::Ready
                        && let (Some(path), Some(current)) = (self.selected.as_deref(), stamp)
                    {
                        self.thumbs.sync_stamp(path, current);
                    }
                    if state == PreviewState::Ready
                        && let Some(meta) = &mut self.meta
                    {
                        meta.dimensions = meta.dimensions.or(source_dimensions);
                    }
                    self.canvas_native = native;
                    if state == PreviewState::Ready {
                        self.shown_source = source;
                        if let Some(main) = &mut self.compare_main_frame
                            && main.request.full_pixels == native
                        {
                            main.source = stamp;
                        }
                        startup_trace("first preview ready");
                    }
                    if !failed {
                        self.preview_state = state;
                    }

                    if state == PreviewState::Ready
                        && let Some(next) = self.next_photo.take()
                    {
                        let enabled = !self.grid
                            && !self.native_zoom
                            && !self.embedded
                            && self.compare_view.is_none()
                            && self.mode == Mode::Independent
                            && !self.exporting
                            && self.selected.as_deref().is_some_and(decode::is_raw)
                            && std::env::var_os("NEFKON_DISABLE_READ_AHEAD").is_none();
                        self.jobs.plan_next(
                            ctx,
                            enabled.then(|| {
                                let edit = self.edits.get(&next).copied().unwrap_or_default();
                                (next, edit)
                            }),
                        );
                    }
                    if state == PreviewState::Ready && decode::is_raw(&path) && shown.ai_denoise > 0 {
                        ai_trace(
                            id,
                            &format!(
                                "ready model={} amount={} {info}",
                                shown.ai_model, shown.ai_denoise
                            ),
                        );
                    }
                    if state == PreviewState::Ready
                        && decode::is_raw(&path)
                        && self.shown_edits.ai_denoise > 0
                        && shown.ai_denoise == 0
                    {
                        ai_trace(id, "ready AI off");
                    }
                    self.shown_edits = resolved_edits.map_or(*shown, |e| *e);
                    self.exposure_feedback = None;
                    self.preview_pixels = Some(img.clone());
                    self.histogram = *histogram;
                    let options = if native {
                        egui::TextureOptions {
                            minification: egui::TextureFilter::Linear,
                            ..egui::TextureOptions::NEAREST
                        }
                    } else {
                        egui::TextureOptions::LINEAR
                    };
                    // A full set allocates a new GPU texture in egui-wgpu.
                    // Update in place on slider drags, never a detached compare pane.
                    if self.compare_view.is_none()
                        && let Some(texture) = &mut self.canvas
                        && self
                            .reference
                            .as_ref()
                            .is_none_or(|(_, pinned)| pinned.id() != texture.id())
                        && texture.size() == img.size
                    {
                        texture.set_partial([0, 0], img, options);
                    } else {
                        self.canvas = Some(ctx.load_texture("viewer", img, options));
                    }
                    self.info = if failed {
                        format!("{info}   {}", self.info)
                    } else {
                        info
                    };
                    if refresh_ai_quality {
                        self.request();
                    }
                }
                Event::Preview(id, path, _, _, state) => {
                    if std::env::var_os("NEFKON_PREVIEW_TRACE").is_some() {
                        jobs::preview_trace(
                            "reject",
                            id,
                            &path,
                            &format!("{state:?} current={}", self.id),
                        );
                    }
                }
                Event::Offline(id, path, dir_missing) if id == self.id => {
                    self.ai_pending = None;
                    self.ai_progress = None;
                    self.ai_error = None;
                    self.zoom_anchor = None;
                    self.preview_state = PreviewState::Failed;
                    self.canvas = None;
                    self.thumbs.evict(&path);
                    if dir_missing
                        && !self.current_dir.as_os_str().is_empty()
                        && path.starts_with(&self.current_dir)
                    {
                        self.clear_offline_folder("存储介质已拔出，请重新连接后刷新目录");
                        self.info = "照片文件不存在或存储介质已拔出，请重新连接后刷新目录".into();
                    } else {
                        self.info = "照片文件不存在或已移出目录，请刷新目录".into();
                    }
                }
                Event::Failed(id, err) if id == self.id => {
                    if self.selected.as_deref().is_some_and(decode::is_raw) {
                        ai_trace(id, &format!("failed: {}", ai_error_summary(&err)));
                    }
                    self.ai_progress = None;
                    if let Some(p) = self.ai_pending.take() {
                        self.ai_error = Some((p.path, p.target, err.clone()));
                        self.status = "去杂色失败".into();
                        if p.previous_ready && self.canvas.is_some() {
                            self.preview_state = PreviewState::Ready;
                            continue;
                        } else {
                            self.request_render(None);
                            continue;
                        }
                    } else if let Some(path) = self.selected.clone()
                        && decode::is_raw(&path)
                        && let Some(edit) = self.edits.get(&path).copied()
                        && edit.ai_denoise > 0
                    {
                        self.ai_error = Some((path, edit, err.clone()));
                    }
                    self.zoom_anchor = None;
                    self.preview_state = PreviewState::Failed;
                    // Model, provider and sidecar errors may contain "not found".
                    // Only an absent selected source can clear the photo/thumbnail.
                    let offline = self.selected.as_ref().is_some_and(|path| {
                        std::fs::metadata(path).is_err_and(|e| {
                            e.kind() == std::io::ErrorKind::NotFound
                                || matches!(e.raw_os_error(), Some(3 | 6 | 21))
                        })
                    });
                    if offline {
                        self.canvas = None;
                        if let Some(path) = self.selected.clone() {
                            self.thumbs.evict(&path);
                        }
                        self.info = "照片文件不存在或存储介质已拔出，请重新连接后刷新目录".into();
                        continue;
                    }
                    let reason = if err.contains("HighEfficency") || err.contains("HighEfficiency")
                    {
                        "独立引擎暂不支持此 NEF 的高效率压缩格式"
                    } else if self.mode.requires_specific_engine()
                        && self
                            .selected
                            .as_ref()
                            .and_then(|p| self.edits.get(p))
                            .is_some_and(|e| e.camera_fit.is_some())
                    {
                        "此照片使用了机内观感估算，请切回独立显影或先移除估算"
                    } else if err.contains("No decoder found") {
                        "无法识别此照片，请检查文件是否完整或格式是否受支持"
                    } else {
                        &err
                    };
                    let preview = if self.canvas.is_some() && self.info.starts_with("NEF 内嵌预览")
                    {
                        "NEF 内嵌预览 · "
                    } else {
                        ""
                    };
                    self.info = format!("{preview}载入失败  {reason}");
                }
                Event::Comparison(id, result) => {
                    if let Some(run) = self.slide_run.as_mut()
                        && run.owns(id)
                    {
                        run.receive(id, ctx, result);
                        continue;
                    }
                    if let Some(pane) = self
                        .compare_view
                        .as_mut()
                        .and_then(|v| v.panes.iter_mut().find(|p| p.request == id))
                        .or_else(|| self.loupe.pending(id))
                    {
                        match result {
                            Ok(frame) => {
                                if let Some(meta) = &mut pane.meta {
                                    meta.dimensions = meta.dimensions.or(frame.source_dimensions);
                                }
                                pane.native_ready = frame.native;
                                pane.histogram = Some(frame.histogram);
                                pane.resolved_edits = frame.resolved_edits;
                                let options = if frame.native {
                                    egui::TextureOptions {
                                        minification: egui::TextureFilter::Linear,
                                        ..egui::TextureOptions::NEAREST
                                    }
                                } else {
                                    egui::TextureOptions::LINEAR
                                };
                                pane.texture = Some(ctx.load_texture(
                                    format!("compare_{id}"),
                                    frame.image,
                                    options,
                                ));
                                pane.label = frame.label;
                                pane.failed = false;
                            }
                            Err(e) => {
                                pane.label = e;
                                pane.failed = true;
                            }
                        }
                    }
                }
                Event::BatchDone(msg, pending) => {
                    self.pending_batch = pending;
                    if self.batch_path().is_some() {
                        self.restore_batch();
                    }
                    if let Some(p) = &mut self.jobs.progress {
                        p.finish(&msg, None);
                    }
                    self.exporting = false;
                    self.status = msg;
                }
                Event::Export(msg) => {
                    if let Some(p) = &mut self.jobs.progress {
                        p.finish(&msg, None);
                    }
                    self.exporting = false;
                    self.status = msg;
                }
                _ => {}
            }
        }
    }

    fn current_view(&self) -> ViewMode {
        if self.grid {
            if self.list_view {
                ViewMode::List
            } else {
                ViewMode::Grid
            }
        } else if let Some(v) = &self.compare_view {
            v.kind
        } else {
            ViewMode::Single
        }
    }
    fn set_view(&mut self, kind: ViewMode) {
        if kind != ViewMode::Single {
            self.finish_canvas_tool();
        }
        if self.current_view() == kind && self.reference.is_none() {
            return;
        }
        if let Some((native, fixed, factor, center)) = self.shift_restore.take() {
            self.zoom_anchor = None;
            if self.native_zoom != native {
                self.native_zoom = native;
                self.request();
            }
            self.fixed_zoom_percent = fixed;
            self.zoom = factor;
            self.single_center = center;
        }
        self.zoom_anchor = None;
        self.single_center = Vec2::splat(0.5);
        self.loupe = Default::default();
        self.reference = None;
        self.compare_view = None;
        if kind != ViewMode::Single {
            self.fixed_zoom_percent = None;
            self.shown_percent = None;
        }
        if matches!(kind, ViewMode::Grid | ViewMode::List) && self.native_zoom {
            self.native_zoom = false;
            self.zoom = 1.;
            self.request();
        }
        self.grid = matches!(kind, ViewMode::Grid | ViewMode::List);
        self.list_view = kind == ViewMode::List;
        self.reveal_selected = true;
        let n = kind.count();
        if n > 0 {
            self.marked.clear();
            let start = self
                .visible
                .iter()
                .position(|v| Some(&v.path) == self.selected.as_ref())
                .unwrap_or(0);
            let paths: Vec<_> = if kind == ViewMode::BeforeAfter {
                vec![self.selected.clone(), self.selected.clone()]
            } else {
                (0..n)
                    .map(|i| {
                        if i >= self.visible.len() {
                            None
                        } else {
                            self.visible
                                .get((start + i) % self.visible.len())
                                .map(|v| v.path.clone())
                        }
                    })
                    .collect()
            };
            self.compare_view = Some(CompareView {
                kind,
                panes: paths.into_iter().map(ComparePane::for_path).collect(),
                active: if kind == ViewMode::BeforeAfter { 1 } else { 0 },
                linked: true,
                before: self
                    .selected
                    .as_ref()
                    .and_then(|p| self.edits.get(p))
                    .copied()
                    .unwrap_or_default()
                    .appearance(),
                before_original: false,
                before_rebuilt: false,
            });
        }
    }
    fn comparison_update(&mut self, ctx: &Context) {
        self.comparison_update_with_reuse(ctx, true);
    }
    fn comparison_update_with_reuse(&mut self, ctx: &Context, allow_reuse: bool) {
        let Some(v) = self.compare_view.as_mut() else {
            return;
        };
        v.sync_view(self.native_zoom, self.zoom);
        for (i, pane) in v.panes.iter_mut().enumerate() {
            if i == v.active {
                continue;
            }
            let Some(path) = pane.path.clone() else {
                continue;
            };
            let edits = if v.kind == ViewMode::BeforeAfter {
                if v.before_original {
                    Edits::default()
                } else {
                    v.before
                }
            } else {
                self.edits.get(&path).copied().unwrap_or_default()
            };
            let stamp = CompareStamp {
                path: path.clone(),
                edits: edits.appearance(),
                mode: self.mode,
                embedded: self.embedded,
                full_pixels: pane.view.native,
            };
            if pane.stamp.as_ref() == Some(&stamp) {
                continue;
            }
            // The main texture is immutable throughout comparison mode: receive()
            // always creates a fresh texture when a comparison exists. Frozen
            // baseline stays immutable when an edit on the right is changed.
            if allow_reuse
                && v.kind == ViewMode::BeforeAfter
                && let Some(main) = &self.compare_main_frame
                && main.matches(&stamp)
                && self.selected.as_ref() == Some(&path)
            {
                if self.preview_state == PreviewState::Loading {
                    // Don't launch a second expensive, identical RAW develop.
                    // Main worker completion wakes the UI and retries this slot.
                    if pane.waiting_main.as_ref() != Some(&stamp) {
                        let compatible = pane.stamp.as_ref().is_some_and(|old| {
                            old.path == stamp.path && old.edits == stamp.edits
                                && old.mode == stamp.mode && old.embedded == stamp.embedded
                        });
                        self.compare_serial += 1;
                        pane.request = self.compare_serial;
                        pane.ticket = Arc::new(());
                        if !compatible {
                            pane.texture = None;
                            pane.histogram = None;
                        }
                        pane.waiting_main = Some(stamp);
                        pane.stamp = None;
                        pane.label.clear();
                        pane.failed = false;
                        pane.native_ready = false;
                    }
                    continue;
                }
                if self.preview_state == PreviewState::Ready
                    && self.canvas_native == stamp.full_pixels
                    && main.current_source()
                    && let Some(texture) = &self.canvas
                {
                    pane.ticket = Arc::new(());
                    pane.request = 0;
                    pane.waiting_main = None;
                    pane.stamp = Some(stamp);
                    pane.texture = Some(texture.clone());
                    pane.histogram = Some(Box::new(self.histogram));
                    pane.resolved_edits = (self.mode == Mode::CameraMatched)
                        .then(|| Box::new(self.shown_edits));
                    pane.label = self.info.clone();
                    pane.failed = false;
                    pane.native_ready = self.canvas_native;
                    jobs::preview_trace("compare-reuse", self.id, &path, "exact main frame");
                    continue;
                }
            }
            pane.waiting_main = None;
            let same_photo = pane.stamp.as_ref().is_some_and(|old| {
                old.path == stamp.path && old.edits == stamp.edits && old.mode == stamp.mode && old.embedded == stamp.embedded
            });
            self.compare_serial += 1;
            pane.request = self.compare_serial;
            if !same_photo { pane.texture = None; }
            pane.failed = false;
            pane.label.clear();
            pane.stamp = Some(stamp);
            pane.ticket = Arc::new(());
            pane.native_ready = false;
            let _ = self.jobs.comparison.send((
                Request {
                preview_edge: 2048,
                    id: pane.request,
                    path,
                    edit: edits,
                    embedded: self.embedded,
                    full_pixels: pane.view.native,
                    mode: self.mode,
                    mask_overlay: None,
                },
                Arc::downgrade(&pane.ticket),
            ));
            ctx.request_repaint_after(std::time::Duration::from_millis(70));
        }
    }
    fn comparison_ready(&self) -> bool {
        self.compare_view.as_ref().is_none_or(|v| {
            v.panes
                .iter()
                .enumerate()
                .all(|(i, p)| i == v.active || p.path.is_none() || p.failed || (p.texture.is_some() && (p.request==0 || !p.label.is_empty())))
        })
    }
    fn activate_comparison_pane(&mut self, i: usize) {
        let Some(v) = self.compare_view.as_mut() else {
            return;
        };
        if v.kind == ViewMode::BeforeAfter || i == v.active || i >= v.panes.len() {
            return;
        }
        let old = &mut v.panes[v.active];
        if let Some(path) = old.path.clone()
            && self.canvas.is_some()
            && self.preview_state == PreviewState::Ready
        {
            old.stamp = Some(CompareStamp {
                path: path.clone(),
                edits: self
                    .edits
                    .get(&path)
                    .copied()
                    .unwrap_or_default()
                    .appearance(),
                mode: self.mode,
                embedded: self.embedded,
                full_pixels: self.native_zoom,
            });
            old.native_ready = self.canvas_native;
            old.texture = self.canvas.clone();
            old.histogram = Some(Box::new(self.histogram));
            old.label = self.info.clone();
            old.failed = false;
        }
        v.active = i;
        let path = v.panes[i].path.clone();
        // The active slot is now served by the main preview worker.
        let pane = &mut v.panes[i];
        pane.ticket = Arc::new(());
        pane.request = 0;
        pane.stamp = None;
        pane.waiting_main = None;
        pane.texture = None;
        pane.failed = false;
        self.marked.clear();
        self.select(path);
    }
    fn compare_area(&mut self, ui: &mut Ui, only: Option<usize>) {
        let Some(view) = self.compare_view.as_ref() else {
            return;
        };
        let n = view.panes.len();
        let available = ui.available_size().max(vec2(1., 1.));
        let (area, _) = ui.allocate_exact_size(available, egui::Sense::hover());
        let rows = if n == 4 { 2 } else { 1 };
        let cell = if only.is_some() {
            area.size()
        } else {
            vec2(
                (area.width() - 4.) / 2.,
                (area.height() - 4. * (rows as f32 - 1.)) / rows as f32,
            )
        };
        let mut activated = None;
        let mut drag = None;
        let mut zoom_action = None;
        let dpi = ui.ctx().pixels_per_point();
        #[cfg(target_os = "windows")]
        let wheel_pointer = if ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::MouseWheel{..}))) {
            nefkon_desktop::window_pointer_client("NefKon   /   影像工作区")
                .map(|[x,y]| ui.ctx().viewport_rect().min + vec2(x as f32,y as f32)/dpi)
        } else {None};
        #[cfg(not(target_os = "windows"))]
        let wheel_pointer = None;
        let plain = self.canvas_tool == CanvasTool::None && self.review_selection.is_none()
            && !self.preference_dialog && self.export_dialog.is_none() && !self.utility.dialog_open()
            && !self.curve_popup;
        for i in 0..n {
            if only.is_some_and(|k| k != i) {
                continue;
            }
            let pane = &view.panes[i];
            let active = i == view.active;
            let top = if only.is_some() {
                area.min
            } else {
                area.min
                    + vec2(
                        (i % 2) as f32 * (cell.x + 4.),
                        (i / 2) as f32 * (cell.y + 4.),
                    )
            };
            let rect = egui::Rect::from_min_size(top, cell);
            let header = egui::Rect::from_min_size(top, vec2(cell.x, 26.));
            let content = egui::Rect::from_min_max(header.left_bottom(), rect.max);
            let painter = ui.painter().with_clip_rect(rect);
            painter.rect_filled(rect, 0., INK);
            let pane_motion = motion::progress(
                ui.ctx(),
                ui.id().with(("comparison-selection", i)),
                active,
                motion::Token::Selection,
            );
            painter.rect_filled(
                header,
                0.,
                motion::color(Color32::from_gray(35), Color32::from_gray(45), pane_motion),
            );
            let caption = if view.kind == ViewMode::BeforeAfter && i == 0 {
                format!("调整前 · {}", view.baseline_caption())
            } else if view.kind == ViewMode::BeforeAfter {
                "调整后 · 当前配方".to_string()
            } else {
                format!(
                    "{}  ·  {}",
                    i + 1,
                    pane.path
                        .as_deref()
                        .map(name)
                        .unwrap_or_else(|| "未选照片".into())
                )
            };
            let texture = if active {
                self.canvas.as_ref()
            } else {
                pane.texture.as_ref()
            };
            let response = ui.interact(
                content,
                egui::Id::new(("compare-pane", i)),
                egui::Sense::click_and_drag(),
            );
            if response.clicked() && view.kind != ViewMode::BeforeAfter && !active {
                activated = Some(i);
            }
            let native_ready = if active {
                self.canvas_native
            } else {
                pane.native_ready
            };
            if let Some(t) = texture {
                let dst = pane.view.image_rect(
                    content,
                    t.size_vec2(),
                    dpi,
                    native_ready,
                );
                if plain {
                    if response.hovered() {
                        ui.ctx().set_cursor_icon(if response.dragged() {egui::CursorIcon::Grabbing}
                            else if pane.view.native || pane.view.zoom>1. {egui::CursorIcon::ZoomOut}
                            else {egui::CursorIcon::ZoomIn});
                    }
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button,true,
                        if view.kind == ViewMode::BeforeAfter { if active {"调整后画布，点击切换原尺寸"}else{"调整前画布，点击切换原尺寸"} } else {"对比画布，点击切换原尺寸"}));
                    if response.clicked() && (view.kind == ViewMode::BeforeAfter || active)
                        && let Some(pt) = response.interact_pointer_pos().filter(|p| dst.contains(*p))
                        && components::first_action(ui.ctx(),response.id.with("click-zoom"))
                    {
                        zoom_action=Some((i, pane.view.toggle_original(image_anchor(pt,dst,content))));
                    }
                    let hover = ui.input(|input| input.pointer.hover_pos()).filter(|p|content.contains(*p)&&dst.contains(*p));
                    if let Some(point) = viewer_wheel_point(hover,wheel_pointer,content,dst)
                        && !egui::Popup::is_any_open(ui.ctx())
                    {
                        let (ratio,pan)=ui.input_mut(|input|{
                            let (ratio,pan,used)=viewer_wheel(&input.events,input.modifiers,cfg!(target_os="macos"),true);
                            if used {input.raw_scroll_delta=Vec2::ZERO;input.smooth_scroll_delta=Vec2::ZERO;}
                            (ratio,pan)
                        });
                        if (ratio-1.).abs()>1e-5 && components::first_action(ui.ctx(),response.id.with("wheel")) {
                            // Relative FIT magnification preserves the preview; once native
                            // is requested, the ratio represents physical source pixels.
                            let meta=if active {self.meta.as_ref()} else {pane.meta.as_ref()};
                            let edits=if active {self.shown_edits} else {pane.resolved_edits.as_deref().copied().or_else(||pane.stamp.as_ref().map(|s|s.edits.effective())).unwrap_or_default()};
                            let source=meta.and_then(|meta|oriented_metadata_size(meta,edits.effective()));
                            zoom_action=Some((i,pane.view.wheel(ratio,image_anchor(point,dst,content),content,t.size_vec2(),source,dpi,native_ready)));
                        } else if pan!=Vec2::ZERO && (!pane.view.native||native_ready)
                            && components::first_action(ui.ctx(), response.id.with("wheel-pan")) {
                            drag=Some((i,pane.view.dragged(content,dst,pan)));
                        }
                    }
                }
                if plain && response.dragged()
                    && (!pane.view.native || native_ready)
                    && components::first_action(ui.ctx(), response.id)
                {
                    drag = Some((i, pane.view.dragged(content, dst, viewer_drag_delta(ui, &response))));
                }
                let appearance = motion::reveal(
                    ui.ctx(),
                    ui.id().with(("comparison-image", i)),
                    egui::Id::new((&pane.path, view.kind as u8)),
                    motion::Token::Image,
                );
                painter.with_clip_rect(content).image(
                    t.id(),
                    dst,
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                    Color32::from_white_alpha((255. * (0.75 + 0.25 * appearance)) as u8),
                );
                let edits = if active {
                    self.shown_edits
                } else {
                    pane.resolved_edits
                        .as_deref()
                        .copied()
                        .or_else(|| {
                            pane.stamp.as_ref().map(|v| {
                                if v.embedded {
                                    Edits::default()
                                } else {
                                    v.edits.effective()
                                }
                            })
                        })
                        .unwrap_or_default()
                };
                let meta = if active {
                    self.meta.as_ref()
                } else {
                    pane.meta.as_ref()
                };
                viewer_marks(
                    &painter.with_clip_rect(content),
                    dst,
                    meta,
                    &edits,
                    self.show_grid,
                    self.show_focus,
                    self.show_focus_box,
                    self.show_focus_center,
                );
                if self.viewer_histogram
                    && let Some(counts) = if active {
                        Some(&self.histogram)
                    } else {
                        pane.histogram.as_deref()
                    }
                {
                    let caption = if active && self.preview_state != PreviewState::Ready {
                        "已显示帧 RGB"
                    } else if view.kind == ViewMode::BeforeAfter {
                        if active {
                            "调整后 RGB"
                        } else {
                            "基准 RGB"
                        }
                    } else {
                        "此图 RGB"
                    };
                    viewer_hist(ui, content, counts, self.viewer_channel, caption);
                }
                if self.show_overlay {
                    shooting::card(ui, content, meta, i);
                }
            } else {
                let label = if pane.path.is_none() {
                    "从胶片选择照片"
                } else if active && self.preview_state == PreviewState::Failed {
                    &self.info
                } else if pane.failed {
                    pane.label.as_str()
                } else {
                    "正在生成预览…"
                };
                painter.text(
                    content.center(),
                    egui::Align2::CENTER_CENTER,
                    label,
                    egui::FontId::proportional(12.),
                    Color32::LIGHT_GRAY,
                );
            }
            painter.rect_stroke(
                rect,
                0.,
                (
                    1. + pane_motion,
                    motion::color(DIVIDER, ACCENT, pane_motion),
                ),
                egui::StrokeKind::Inside,
            );
            let mut status = if pane.path.is_none() {
                "空白".to_string()
            } else if pane.failed || (active && self.preview_state == PreviewState::Failed) {
                "失败".into()
            } else if texture.is_none() || (active && self.preview_state == PreviewState::Loading) {
                "加载中".into()
            } else if !active && pane.request!=0 && pane.label.is_empty() {
                "加载中 · 当前预览".into()
            } else if let Some(t) = texture
                && pane.view.native
                && native_ready
            {
                let size = t.size();
                format!(
                    "已就绪 {:.0}% {}×{}",
                    pane.view.zoom * 100.,
                    size[0],
                    size[1]
                )
            } else if pane.view.native {
                "纹理受限 · 适窗预览".into()
            } else {
                "已就绪".into()
            };
            if self.embedded && pane.path.as_deref().is_some_and(decode::is_raw) {
                status.insert_str(0, "内嵌预览 · ");
            }
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(header.shrink2(vec2(4., 2.))),
                |ui| {
                    let label = format!("{caption}  [{status}]");
                    if view.kind == ViewMode::BeforeAfter {
                        ui.add(
                            egui::Label::new(RichText::new(label).color(if active {
                                ACCENT
                            } else {
                                Color32::LIGHT_GRAY
                            }))
                            .truncate(),
                        );
                    } else if ui
                        .add_sized(
                            [header.width() - 8., 22.],
                            egui::Button::new(label)
                                .selected(active)
                                .frame(false)
                                .truncate(),
                        )
                        .clicked()
                    {
                        activated = Some(i);
                    }
                },
            );
        }
        if let Some((i, viewport)) = zoom_action {
            self.apply_comparison_viewport(i, viewport);
            ui.ctx().request_repaint();
        } else if let Some((i, offset)) = drag {
            self.compare_view.as_mut().unwrap().pan(i, offset);
            ui.ctx().request_repaint();
        }
        if let Some(i) = activated {
            self.activate_comparison_pane(i);
        }
    }
    fn apply_comparison_viewport(&mut self, index: usize, viewport: PaneView) {
        let Some(view)=&mut self.compare_view else{return;};
        view.set_viewport(index,viewport);
        let active=view.panes[view.active].view;
        let changed=self.native_zoom != active.native;
        self.native_zoom=active.native;
        self.zoom=active.zoom;
        self.shown_percent=None;
        self.fixed_zoom_percent=None;
        if changed {self.request();}
    }

    fn toggle_full_frame(&mut self, ctx: &Context) {
        self.full_bars_since = std::time::Instant::now();
        self.full_frame = !self.full_frame;
        if self.full_frame && self.grid {
            self.set_view(ViewMode::Single);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.full_frame));
    }
    fn change_edit(&mut self, ctx: &Context, edit: Edits) {
        self.change_edit_gesture(ctx, edit, false);
    }
    fn change_edit_gesture(&mut self, ctx: &Context, edit: Edits, pointer: bool) {
        let Some(path) = self.selected.clone() else {
            return;
        };
        let before = self.edits.get(&path).copied().unwrap_or_default();
        if edit == before || edit.validate().is_err() {
            return;
        }
        self.history
            .entry(path.clone())
            .or_default()
            .push(before, pointer);
        self.dirty.insert(path.clone());
        self.edits.insert(path, edit);
        self.changed = std::time::Instant::now();
        self.save_error = false;
        self.request();
        ctx.request_repaint_after(std::time::Duration::from_millis(450));
    }
    fn can_rotate(&self) -> bool {
        self.selected.is_some()
            && (!self.embedded || self.marked_paths().iter().all(|p| !decode::is_raw(p)))
    }
    fn rotate_selected(&mut self, ctx: &Context, steps: u8) {
        if !self.can_rotate() {
            return;
        }
        for path in self.marked_paths() {
            let before = self.edits.get(&path).copied().unwrap_or_default();
            let mut edit = before;
            edit.rotate(steps);
            edit.bypass = false;
            self.history
                .entry(path.clone())
                .or_default()
                .push(before, false);
            self.edits.insert(path.clone(), edit);
            self.dirty.insert(path);
        }
        if let Err(e) = self
            .tool_habits
            .record_action(tool_order::Block::Crop, self.preference_path.as_deref())
        {
            self.status = format!("工具推荐保存失败：{e}");
        }
        self.changed = std::time::Instant::now();
        self.save_error = false;
        self.request();
        ctx.request_repaint_after(std::time::Duration::from_millis(450));
    }
    fn curve_editor(&mut self, ui: &mut Ui, e: &mut Edits) {
        ui.horizontal(|ui| {
            if self.adjustment_layout == AdjustmentLayout::Lightroom && ui.available_width() >= 220.
            {
                for (i, (label, color)) in [
                    ("RGB", Color32::LIGHT_GRAY),
                    ("红色", Color32::LIGHT_RED),
                    ("绿色", Color32::LIGHT_GREEN),
                    ("蓝色", Color32::LIGHT_BLUE),
                ]
                .into_iter()
                .enumerate()
                {
                    let selected = self.curve_channel == i;
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(20., 23.), egui::Sense::click());
                    let r = rect.center();
                    ui.painter().circle_filled(r, 5., color);
                    if selected || response.has_focus() || response.hovered() {
                        ui.painter().circle_stroke(
                            r,
                            8.,
                            (
                                1.25,
                                if selected {
                                    ACCENT
                                } else {
                                    Color32::LIGHT_GRAY
                                },
                            ),
                        );
                    }
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::Button,
                            true,
                            selected,
                            format!("曲线 {label}"),
                        )
                    });
                    if response.on_hover_text(label).clicked() {
                        self.curve_channel = i;
                    }
                }
            } else {
                egui::ComboBox::from_id_salt("curve_channel")
                    .width(72.)
                    .selected_text(["RGB", "红色", "绿色", "蓝色"][self.curve_channel])
                    .show_ui(ui, |ui| {
                        for (i, n) in ["RGB", "红色", "绿色", "蓝色"].into_iter().enumerate()
                        {
                            ui.selectable_value(&mut self.curve_channel, i, n);
                        }
                    });
            }
            if ui.small_button("重设当前曲线").clicked() {
                e.curves[self.curve_channel] = [0.; 3];
                e.free_curves[self.curve_channel] = catalog::FreeCurve::default();
                if e.free_curves.iter().all(|c| !c.active && c.count == 0) {
                    e.smooth_curves = false;
                }
            }
        });
        let ch = self.curve_channel;
        let fresh = e.free_curves == [catalog::FreeCurve::default(); 4] && e.curves == [[0.; 3]; 4];
        if ui
            .checkbox(&mut e.free_curves[ch].active, "自由节点曲线")
            .changed()
            && e.free_curves[ch].active
            && e.free_curves[ch].count == 0
        {
            if fresh {
                e.smooth_curves = true;
            } else if e.curves[ch] != [0.; 3] {
                for (i, v) in e.curves[ch].into_iter().enumerate() {
                    let x = (i + 1) as f32 / 4.;
                    e.free_curves[ch].insert([x, x + v]);
                }
            }
        }
        if e.free_curves.iter().any(|c| c.active) {
            ui.checkbox(&mut e.smooth_curves, "平滑曲线")
                .on_hover_text("为四通道启用自然三次样条，先应用分通道曲线，再应用 RGB 总曲线。关闭可恢复旧版线性插值和处理顺序。");
        }
        let sz = ui.available_width().clamp(80., 220.);
        let (r, response) = ui.allocate_exact_size(vec2(sz, sz), egui::Sense::click_and_drag());
        let p = ui.painter();
        p.rect_filled(r, 0., Color32::from_gray(16));
        for i in 0..=4 {
            let x = r.left() + r.width() * i as f32 / 4.;
            let y = r.top() + r.height() * i as f32 / 4.;
            p.vline(x, r.y_range(), (1., Color32::from_gray(65)));
            p.hline(r.x_range(), y, (1., Color32::from_gray(65)));
        }
        if self.adjustment_layout == AdjustmentLayout::Lightroom {
            p.line_segment(
                [r.left_bottom(), r.right_top()],
                (1., Color32::from_gray(82)),
            );
        }
        if e.free_curves[ch].active {
            let color = [
                Color32::LIGHT_GRAY,
                Color32::LIGHT_RED,
                Color32::LIGHT_GREEN,
                Color32::LIGHT_BLUE,
            ][ch];
            let c = &mut e.free_curves[ch];
            let graph = |node: [f32; 2]| {
                egui::pos2(
                    r.left() + r.width() * node[0],
                    r.bottom() - r.height() * node[1],
                )
            };
            let pts: Vec<_> = if e.smooth_curves
                && let Some(curve) = nefkon_core::render::NaturalCurve::new(c)
            {
                (0..=256)
                    .map(|i| {
                        let x = f64::from(i) / 256.;
                        graph([x as f32, curve.value(x) as f32])
                    })
                    .collect()
            } else {
                [[0., 0.]]
                    .into_iter()
                    .chain(c.nodes[..c.count as usize].iter().copied())
                    .chain([[1., 1.]])
                    .map(graph)
                    .collect()
            };
            p.add(egui::Shape::line(pts, (1.8, color)));
            for (i, node) in c.nodes[..c.count as usize].iter().copied().enumerate() {
                p.circle_filled(
                    graph(node),
                    if i == self.free_curve_index { 5. } else { 3.5 },
                    if i == self.free_curve_index {
                        ACCENT
                    } else {
                        color
                    },
                );
            }
            if let Some(q) = response.interact_pointer_pos()
                && (response.drag_started() || response.clicked() || response.dragged())
            {
                let xy = [
                    ((q.x - r.left()) / r.width()).clamp(0.005, 0.995),
                    ((r.bottom() - q.y) / r.height()).clamp(0., 1.),
                ];
                if response.drag_started() || response.clicked() {
                    let nearest = c.nodes[..c.count as usize]
                        .iter()
                        .copied()
                        .enumerate()
                        .find(|(_, v)| graph(*v).distance(q) < 10.)
                        .map(|(i, _)| i);
                    self.curve_drag = nearest.or_else(|| c.insert(xy));
                    if let Some(i) = self.curve_drag {
                        self.free_curve_index = i;
                    }
                }
                if let Some(i) = self.curve_drag {
                    c.move_node(i, xy);
                }
            }
            if response.drag_stopped() {
                self.curve_drag = None;
            }
            ui.horizontal_wrapped(|ui| {
                if ui.button("添加自由节点").clicked() {
                    for x in [0.5, 0.25, 0.75, 0.125, 0.375, 0.625, 0.875, 0.95] {
                        if let Some(i) = c.insert([x, x]) {
                            self.free_curve_index = i;
                            break;
                        }
                    }
                }
                if ui
                    .add_enabled(c.count > 0, egui::Button::new("删除自由节点"))
                    .clicked()
                {
                    c.remove(self.free_curve_index);
                    self.free_curve_index = self
                        .free_curve_index
                        .min(c.count.saturating_sub(1) as usize);
                }
            });
            ui.horizontal_wrapped(|ui| {
                for i in 0..c.count as usize {
                    ui.selectable_value(&mut self.free_curve_index, i, format!("点 {}", i + 1));
                }
            });
            let i = self
                .free_curve_index
                .min(c.count.saturating_sub(1) as usize);
            if c.count > 0 {
                self.free_curve_index = i;
                let mut xy = c.nodes[i];
                nx_slider(
                    ui,
                    "节点输入",
                    "自由曲线输入",
                    &mut xy[0],
                    0.5,
                    99.5,
                    100.,
                    0.5,
                );
                nx_slider(
                    ui,
                    "节点输出",
                    "自由曲线输出",
                    &mut xy[1],
                    0.,
                    100.,
                    100.,
                    0.5,
                );
                c.move_node(i, xy);
            }
        } else {
            let ch = self.curve_channel;
            let cv = e.curves[ch];
            let loc = |i: usize, y: f32| {
                egui::pos2(
                    r.left() + r.width() * i as f32 / 4.,
                    r.bottom() - r.height() * y.clamp(0., 1.),
                )
            };
            let mut points = vec![loc(0, 0.)];
            for (i, v) in cv.into_iter().enumerate() {
                points.push(loc(i + 1, (i + 1) as f32 / 4. + v));
            }
            points.push(loc(4, 1.));
            let color = [
                Color32::LIGHT_GRAY,
                Color32::LIGHT_RED,
                Color32::LIGHT_GREEN,
                Color32::LIGHT_BLUE,
            ][ch];
            p.add(egui::Shape::line(points.clone(), (1.8, color)));
            for q in points.iter().skip(1).take(3) {
                p.circle_filled(*q, 4., color);
            }
            if let Some(q) = response.interact_pointer_pos()
                && (response.drag_started() || response.clicked() || response.dragged())
            {
                if response.drag_started() || response.clicked() || self.curve_drag.is_none() {
                    let nr = ((q.x - r.left()) / r.width() * 4.).round().clamp(1., 3.) as usize;
                    self.curve_drag = Some(nr - 1);
                }
                if let Some(i) = self.curve_drag {
                    let y = ((r.bottom() - q.y) / r.height()).clamp(0., 1.);
                    e.curves[ch][i] = (y - (i + 1) as f32 / 4.).clamp(-0.25, 0.25);
                }
            }
            if response.drag_stopped() {
                self.curve_drag = None;
            }
            ui.collapsing("锚点数值编辑", |ui| {
                for (i, n) in ["曲线点25%", "曲线点50%", "曲线点75%"]
                    .into_iter()
                    .enumerate()
                {
                    nx_slider(ui, n, n, &mut e.curves[ch][i], -25., 25., 100., 1.);
                }
            });
        }
        nx_slider(
            ui,
            "曲线中点",
            "曲线中点",
            &mut e.mid,
            -100.,
            100.,
            100.,
            1.,
        );
        nx_slider(
            ui,
            "输入黑电平",
            "输入黑电平",
            &mut e.levels[0],
            0.,
            49.,
            100.,
            1.,
        );
        nx_slider(
            ui,
            "输入白电平内缩",
            "输入白电平内缩",
            &mut e.levels[1],
            0.,
            49.,
            100.,
            1.,
        );
        ui.weak("独立 RGB 四通道、固定锚点或自由节点线性插值与色阶；不是原厂曲线。");
    }
    fn finish_canvas_tool(&mut self) {
        self.canvas_tool = CanvasTool::None;
        self.patch_source = None;
        self.crop_start = None;
        self.local_drag = None;
        self.masks_ui.clear();
    }
    fn activate_canvas_tool(&mut self, tool: CanvasTool) {
        self.set_view(ViewMode::Single);
        self.finish_canvas_tool();
        self.canvas_tool = tool;
        if tool == CanvasTool::Mask {
            self.request();
        }
    }
    fn toggle_canvas_tool(&mut self, tool: CanvasTool) {
        if self.canvas_tool == tool {
            self.finish_canvas_tool();
        } else {
            self.activate_canvas_tool(tool);
        }
    }
    fn local_drag_interaction(
        &mut self,
        ui: &Ui,
        rect: egui::Rect,
        response: &egui::Response,
        edit: Edits,
        clones: bool,
    ) -> (bool, Option<(local_tools::Handle, [f32; 2])>) {
        let clip = ui.clip_rect();
        let primary = egui::PointerButton::Primary;
        if response.drag_started_by(primary)
            && self.preview_state == PreviewState::Ready
            && (!clones || self.patch_source.is_none())
            && let Some(press) = ui.input(|i| i.pointer.press_origin())
        {
            self.local_drag =
                local_tools::Drag::start(edit, self.shown_edits, rect, clip, press, clones);
            if let Some(drag) = self.local_drag.as_ref() {
                if clones {
                    self.patch_index = drag.handle().index();
                } else {
                    self.local_index = drag.handle().index();
                }
            }
        }
        let Some(mut drag) = self.local_drag.take() else {
            return (
                response.dragged_by(primary) || response.drag_stopped_by(primary),
                None,
            );
        };
        if !drag.valid(&edit, &self.shown_edits, rect) {
            self.status = "照片预览或调整已变化，请重新拖动".into();
            return (true, None);
        }
        if response.dragged_by(primary) || response.drag_stopped_by(primary) {
            let pointer = response
                .interact_pointer_pos()
                .or_else(|| ui.input(|i| i.pointer.latest_pos()));
            drag.sample(pointer, clip);
        }
        let draft = drag.draft();
        if response.drag_stopped_by(primary) {
            if ui.input(|i| i.pointer.primary_released() && i.focused)
                && let Some(after) = drag.commit(edit, &self.shown_edits, rect)
            {
                self.change_edit(ui.ctx(), after);
            }
        } else if ui.input(|i| i.pointer.primary_down() && i.focused) {
            self.local_drag = Some(drag);
        }
        (true, draft)
    }
    fn canvas_interaction(&mut self, ui: &Ui, r: egui::Rect, response: &egui::Response) {
        if let Some(pos) = ui
            .input(|i| i.pointer.hover_pos())
            .filter(|p| r.contains(*p) && ui.clip_rect().contains(*p))
        {
            if let Some(img) = &self.preview_pixels {
                let xx = ((pos.x - r.left()) / r.width() * img.size[0] as f32).floor() as usize;
                let yy = ((pos.y - r.top()) / r.height() * img.size[1] as f32).floor() as usize;
                if let Some(px) = img
                    .pixels
                    .get(yy.min(img.size[1] - 1) * img.size[0] + xx.min(img.size[0] - 1))
                {
                    let [r, g, b, _] = px.to_array();
                    self.cursor_rgb = Some([r, g, b]);
                }
            }
        } else {
            self.cursor_rgb = None;
        }
        let Some(path) = self.selected.clone() else {
            return;
        };
        if self.embedded && decode::is_raw(&path) {
            self.local_drag = None;
            self.masks_ui.clear();
            return;
        }
        if self.canvas_tool == CanvasTool::Mask {
            let edit = self.edits.get(&path).copied().unwrap_or_default();
            if (!decode::is_raw(&path) || self.mode != Mode::AlternateRequired)
                && let Some(after) = self.masks_ui.canvas(
                    ui,
                    r,
                    response,
                    (edit, self.shown_edits),
                    self.preview_state == PreviewState::Ready,
                    &mut self.status,
                )
            {
                self.change_edit(ui.ctx(), after);
            }
            return;
        }
        if self.canvas_tool == CanvasTool::Gray
            && response.clicked()
            && let Some(rgb) = self.cursor_rgb
        {
            let mut e = self.edits.get(&path).copied().unwrap_or_default();
            if let Some((w, t)) = nefkon_core::render::gray_balance(rgb, e.warmth, e.tint) {
                e.warmth = w;
                e.tint = t;
                e.bypass = false;
                self.change_edit(ui.ctx(), e);
                self.finish_canvas_tool();
            } else {
                self.status = "灰点样本太暗或已剪裁，请选择中间亮度灰点".into();
            }
        }
        if self.canvas_tool == CanvasTool::Retouch {
            let mut e = self.edits.get(&path).copied().unwrap_or_default();
            let (dragged, draft) = self.local_drag_interaction(ui, r, response, e, true);
            let painter = ui.painter().with_clip_rect(r);
            let [l, t, rr, b] = self.shown_edits.independent_effective().crop;
            let scale = (r.width() / (1. - l - rr)).min(r.height() / (1. - t - b));
            let to_screen = |point| local_tools::to_screen(point, &self.shown_edits, r);
            let displayed = |handle, point| {
                draft
                    .filter(|(h, _)| *h == handle)
                    .map_or(point, |(_, p)| p)
            };
            for (i, p) in e.patches.iter().enumerate().filter(|(_, p)| p.active) {
                let source = to_screen(displayed(local_tools::Handle::CloneSource(i), p.source));
                let target = to_screen(displayed(local_tools::Handle::CloneTarget(i), p.target));
                let color = if i == self.patch_index {
                    ACCENT
                } else {
                    Color32::LIGHT_GRAY
                };
                // A crop may hide only one endpoint. The remaining handle is
                // still drawn and can be selected or moved independently.
                for center in [source, target].into_iter().flatten() {
                    painter.circle_stroke(center, p.radius * scale, (1_f32, color));
                    painter.circle_filled(center, 4., color);
                }
                if let (Some(s), Some(t)) = (source, target) {
                    painter.line_segment([s, t], (1_f32, color));
                }
            }
            if let Some(p) = self.patch_source.and_then(to_screen) {
                painter.circle_filled(p, 4., ACCENT);
            }
            if !dragged
                && response.clicked()
                && self.preview_state == PreviewState::Ready
                && let Some(pos) = response.interact_pointer_pos()
                && let Some(point) =
                    local_tools::to_source(pos, &self.shown_edits, r, ui.clip_rect())
            {
                if let Some(source) = self.patch_source.take() {
                    if let Some(i) = local_tools::add_clone(&mut e, source, point) {
                        self.patch_index = i;
                        self.change_edit(ui.ctx(), e);
                    } else {
                        self.status = "最多八个独立克隆补丁".into();
                    }
                } else if !ui.input(|i| i.modifiers.shift)
                    && let Some((handle, _)) = local_tools::closest_handle(
                        &e,
                        &self.shown_edits,
                        r,
                        ui.clip_rect(),
                        pos,
                        true,
                    )
                {
                    self.patch_index = handle.index();
                } else if e.patches.iter().all(|p| p.active) {
                    self.status = "最多八个独立克隆补丁，请先删除一个补丁".into();
                } else {
                    self.patch_source = Some(point);
                }
            }
        }
        if self.canvas_tool == CanvasTool::Local {
            let mut e = self.edits.get(&path).copied().unwrap_or_default();
            let (dragged, draft) = self.local_drag_interaction(ui, r, response, e, false);
            let [l, t, rr, b] = self.shown_edits.independent_effective().crop;
            let radius_scale = (r.width() / (1. - l - rr)).min(r.height() / (1. - t - b));
            let painter = ui.painter().with_clip_rect(r);
            for (i, p) in e.local.iter().enumerate().filter(|(_, p)| p.active) {
                let point = draft
                    .filter(|(h, _)| *h == local_tools::Handle::Control(i))
                    .map_or(p.position, |(_, p)| p);
                if let Some(pt) = local_tools::to_screen(point, &self.shown_edits, r) {
                    let color = if i == self.local_index {
                        ACCENT
                    } else {
                        Color32::LIGHT_GRAY
                    };
                    painter.circle_stroke(
                        pt,
                        p.radius * radius_scale,
                        egui::Stroke::new(1.2_f32, color),
                    );
                    painter.circle_filled(pt, 4., color);
                    painter.text(
                        pt + vec2(7., -7.),
                        egui::Align2::LEFT_BOTTOM,
                        format!("{}", i + 1),
                        egui::FontId::proportional(11.),
                        color,
                    );
                }
            }
            if !dragged
                && response.clicked()
                && self.preview_state == PreviewState::Ready
                && let Some(pos) = response.interact_pointer_pos()
                && let Some(point) =
                    local_tools::to_source(pos, &self.shown_edits, r, ui.clip_rect())
            {
                if let Some((handle, _)) = local_tools::closest_handle(
                    &e,
                    &self.shown_edits,
                    r,
                    ui.clip_rect(),
                    pos,
                    false,
                ) {
                    self.local_index = handle.index();
                } else if let Some(i) = local_tools::add_control(&mut e, point) {
                    self.local_index = i;
                    self.change_edit(ui.ctx(), e);
                } else {
                    self.status = "最多八个独立局部控制点，请先删除一个控制点".into();
                }
            }
        }
        if self.canvas_tool == CanvasTool::Crop {
            if response.drag_started() {
                self.crop_start = response.interact_pointer_pos().filter(|p| r.contains(*p));
            }
            if let (Some(a), Some(b)) = (self.crop_start, response.interact_pointer_pos()) {
                let sel = egui::Rect::from_two_pos(a, b).intersect(r);
                ui.painter().with_clip_rect(r).rect_stroke(
                    sel,
                    0.,
                    (2., ACCENT),
                    egui::StrokeKind::Inside,
                );
                if response.drag_stopped() {
                    self.finish_canvas_tool();
                    if sel.width() > r.width() * 0.04 && sel.height() > r.height() * 0.04 {
                        let [l, t, rr, b] = self.shown_edits.crop;
                        let w = 1. - l - rr;
                        let h = 1. - t - b;
                        let mut e = self.edits.get(&path).copied().unwrap_or_default();
                        e.disabled_groups &= !16;
                        e.crop = [
                            l + (sel.left() - r.left()) / r.width() * w,
                            t + (sel.top() - r.top()) / r.height() * h,
                            rr + (r.right() - sel.right()) / r.width() * w,
                            b + (r.bottom() - sel.bottom()) / r.height() * h,
                        ];
                        e.bypass = false;
                        self.change_edit(ui.ctx(), e);
                    }
                }
            }
        }
    }
    fn review_bar(&mut self, ui: &mut Ui, ctx: &Context, i: usize, compact: bool) {
        let edit = self
            .selected
            .as_ref()
            .and_then(|p| self.edits.get(p))
            .copied()
            .unwrap_or_default();
        let review = ui
            .add_enabled_ui(self.selected.is_some(), |ui| {
                chrome::review(ui, edit, self.cursor_rgb)
            })
            .inner;
        if let Some(change) = review {
            self.apply_review(ctx, change);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if chrome::arrow(ui, "下一项", false, i < self.visible.len()) {
                self.step_photo(1);
            }
            ui.add_sized(
                [
                    if components::studio(ctx) {
                        if self.visible.len() >= 1000 { 80. } else { 58. }
                    } else if compact {
                        46.
                    } else {
                        80.
                    },
                    21.,
                ],
                egui::Label::new(if self.visible.is_empty() {
                    String::new()
                } else {
                    format!("{i} / {}", self.visible.len())
                }),
            );
            if chrome::arrow(ui, "上一项", true, i > 1) {
                self.step_photo(-1);
            }
            if self.selected.is_some() && ui.available_width() > 35. {
                let caption = if ui.available_width()
                    < if components::studio(ctx) { 78. } else { 116. }
                {
                    "…"
                } else if self.preview_state == PreviewState::Failed {
                    "载入失败"
                } else if self.embedded && self.selected.as_deref().is_some_and(decode::is_raw) {
                    "内嵌预览"
                } else if self.selected.as_deref().is_some_and(decode::is_raw) {
                    actual_raw_caption(self.preview_state, self.shown_source.as_ref())
                } else {
                    "独立 sRGB"
                };
                let status = ui
                    .menu_button(caption, |ui| {
                        motion::popup_entry(ui);
                        ui.label(&self.info);
                        ui.label(&self.status);
                        if self.selected.as_deref().is_some_and(decode::is_raw)
                            && ui.button("显影引擎与 SDK 设置…").clicked()
                        {
                            self.open_engine_settings(ctx);
                            ui.close();
                        }
                    })
                    .response;
                status.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &self.info)
                });
                status.on_hover_text(&self.info);
            }
            if !self.status.is_empty() && ui.available_width() > 43. {
                let response = ui
                    .menu_button("状态", |ui| {
                        motion::popup_entry(ui);
                        ui.label(&self.status);
                        ui.label(&self.info);
                    })
                    .response;
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &self.status)
                });
                response.on_hover_text(&self.status);
            }
        });
    }
    fn step_photo(&mut self, delta: isize) {
        if let Some(i) = self
            .visible
            .iter()
            .position(|v| Some(&v.path) == self.selected.as_ref())
        {
            let next = i.saturating_add_signed(delta).min(self.visible.len() - 1);
            if next != i {
                self.marked.clear();
                self.select(Some(self.visible[next].path.clone()));
            }
        }
    }
    fn album_path(&self) -> Option<PathBuf> {
        self.preference_path
            .as_ref()
            .map(|p| p.with_file_name("albums.toml"))
    }
    fn load_albums(&mut self) {
        if let Some(p) = self.album_path() {
            match nefkon_core::albums::load(&p) {
                Ok(b) => self.album_book = b,
                Err(e) => self.status = format!("相册索引读取失败：{e}"),
            }
        }
    }
    fn save_albums(&mut self) -> bool {
        if let Some(p) = self.album_path() {
            match nefkon_core::albums::save(&p, &self.album_book) {
                Ok(()) => true,
                Err(e) => {
                    self.status = format!("相册索引写入失败：{e}");
                    false
                }
            }
        } else {
            self.status = "无独立相册配置目录".into();
            false
        }
    }
    fn open_album(&mut self, name: &str) {
        if !self.flush() {
            return;
        }
        let Some(a) = self.album_book.albums.iter().find(|a| a.name == name) else {
            return;
        };
        let files = a
            .files
            .iter()
            .filter(|p| p.is_file())
            .cloned()
            .collect::<Vec<_>>();
        self.marked.clear();
        self.browser.cancel();
        self.culling = None;
        self.files.clear();
        self.active_album = Some(name.to_owned());
        self.edits.clear();
        self.history.clear();
        self.grade.reset_folder();
        self.snapshots.clear();
        self.save_error = false;
        self.thumbs.clear();
        self.reference = None;
        self.compare_view = None;
        self.canvas = None;
        self.info.clear();
        self.status = format!("相册：{name}，{} 张可访问照片", files.len());
        self.open_records(files, None);
    }
    fn set_protected(&mut self, ctx: &Context, value: bool) {
        self.apply_review(ctx, review::Change::Protect(value));
    }
    fn copy_current_adjustments(&mut self) {
        self.clipboard = self.selected.as_ref().and_then(|path| {
            self.edits.get(path).map(|edit| AdjustmentClipboard {
                source: path.clone(),
                edits: edit.appearance(),
            })
        });
    }
    fn paste_adjustments(&mut self, ctx: &Context) {
        self.paste_fields_to_selection(ctx, None);
    }
    fn paste_fields_to_selection(&mut self, ctx: &Context, fields: Option<catalog::PasteFields>) {
        let Some(clip) = self.clipboard.clone() else {
            return;
        };
        let selected_paths = self.marked_paths();
        if selected_paths.iter().any(|p| !clip.allows_local_paste(p, fields)) {
            self.status = "AI 蒙版仅适用于原照片；跨照片粘贴请取消勾选局部调整".into();
            return;
        }
        let mut changed = false;
        let mut raw_preserved = false;
        let mut mask_unavailable = false;
        for path in selected_paths {
            let before = self.edits.get(&path).copied().unwrap_or_default();
            let (e, preserved) = clip.transfer(&path, before, fields);
            raw_preserved |= preserved;
            if e != before && e.validate().is_ok() {
                if clip.edits.masks.contains_raster() && fields.is_none_or(|f| f.local)
                    && nefkon_core::mask_assets::verify_references(&path, &e).is_err()
                {
                    mask_unavailable = true;
                    continue;
                }
                self.history.entry(path.clone()).or_default().push(before, false);
                self.edits.insert(path.clone(), e);
                self.dirty.insert(path);
                changed = true;
            }
        }
        if changed {
            self.changed = std::time::Instant::now();
            self.save_error = false;
            self.request();
            ctx.request_repaint_after(std::time::Duration::from_millis(450));
        }
        if mask_unavailable {
            self.status = "AI 蒙版资源已变化，请重新识别".into();
        } else if raw_preserved {
            self.status = "已保留目标照片的 RAW 专属参数".into();
        }
    }
    fn load_preferences(&mut self, ctx: &Context, force_auto: bool) {
        let Some(path) = &self.preference_path else {
            return;
        };
        if !path.exists() {
            return;
        }
        match nefkon_core::preferences::load(path) {
            Ok(p) => self.apply_preferences(ctx, p, force_auto),
            Err(e) => self.status = format!("独立设置读取失败，保留原设置文件：{e}"),
        }
    }
    fn apply_preferences(
        &mut self,
        ctx: &Context,
        p: nefkon_core::preferences::Preferences,
        force_auto: bool,
    ) {
        components::set_mode(
            ctx,
            settings_ui::appearance_from_preference(p.workspace_appearance),
        );
        motion::set_reduced_motion(ctx, p.reduced_motion);
        self.show_navigation = p.show_navigation;
        self.show_toolbar = p.show_toolbar;
        self.icons_only = p.toolbar_icons_only;
        self.hidden_commands = p.hidden_commands;
        self.show_navigator = p.show_navigator;
        self.show_favorites = p.show_favorites;
        self.show_albums = p.show_albums;
        self.show_inspector = p.show_inspector;
        self.show_strip = p.show_strip;
        self.strip_vertical = p.strip_vertical;
        self.show_focus = p.show_focus;
        self.show_overlay = p.show_overlay;
        self.show_grid = p.show_grid;
        self.histogram_open = p.histogram_open;
        self.tool_order = tool_order::restore(&p.tool_order);
        self.tool_habits =
            tool_habits::ToolHabits::load(self.preference_path.as_deref(), &self.tool_order)
                .unwrap_or_default();
        self.adjustment_layout = p.adjustment_layout;
        self.thumb_size = p.thumb_size;
        self.ui_scale = p.ui_scale_percent;
        self.favorites = p.favorites;
        let mode = if self.mode.requires_specific_engine() {
            self.mode
        } else if force_auto || p.automatic_engine {
            Mode::Auto
        } else if p.camera_matched_engine {
            Mode::CameraMatched
        } else {
            Mode::Independent
        };
        if self.mode != mode {
            self.mode = mode;
            self.canvas = None;
            self.request();
        }
    }
    fn save_toolbar_state(&mut self) {
        if let Some(p) = &self.preference_path
            && let Err(e) =
                nefkon_core::preferences::update_toolbar(p, self.show_toolbar, self.icons_only)
        {
            self.status = format!("工具栏状态未保存：{e}");
        }
    }
    fn open_explorer(&mut self) {
        #[cfg(any(windows, target_os = "macos"))]
        if let Err(e) = platform::open_local(&self.current_dir) {
            self.status = format!("打开文件夹失败：{e}");
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            self.status = "当前平台未接入系统目录浏览器".into();
        }
    }
    fn request_folder_picker(&mut self, ctx: &Context) {
        self.choose_folder = true;
        ctx.request_repaint();
    }

    fn request_directory_input(&mut self, ctx: &egui::Context) {
        self.show_navigation = true;
        if ui_scale::floating_panels(ctx) {
            self.floating_panel = Some(FloatingPanel::Navigation);
        } else if ui_scale::single_panel(ctx) {
            self.show_inspector = false;
        }
        self.nav_path_open = true;
        ctx.memory_mut(|m| m.request_focus(egui::Id::new("directory_entry")));
    }
    fn batch_path(&self) -> Option<PathBuf> {
        self.preference_path
            .as_ref()
            .map(|p| p.with_file_name("pending-raw.toml"))
    }
    fn restore_batch(&mut self) {
        let Some(path) = self.batch_path() else {
            return;
        };
        self.batch_error = None;
        match utility::journal::Journal::restore::<jobs::Batch>(&path) {
            Ok(batch) => self.pending_batch = batch,
            Err(e) => {
                self.batch_error = Some(format!(
                    "无法读取 RAW 导出队列，请先检查 {}。{e}",
                    path.display()
                ))
            }
        }
    }
    fn retry_batch_ui(&mut self, ui: &mut Ui) {
        if let Some(error) = &self.batch_error {
            ui.colored_label(ACCENT, error);
            if ui.button("重新读取批量队列").clicked() {
                self.restore_batch();
            }
            return;
        }

        let Some(batch) = &self.pending_batch else {
            return;
        };
        let n = batch.items.len();
        ui.label(format!(
            "上批剩余 {n} 张 · {} · {} · 沿用原目录和调整。",
            batch.ext,
            if batch.edge.is_some() {
                "长边最多 2000 像素"
            } else {
                "原尺寸"
            }
        ));
        ui.weak(if self.batch_path().is_some() {
            "重启后可在「编辑」中继续。如曾异常退出，请先核对最后一张输出。"
        } else {
            "仅当前会话可重试，关闭后清空。"
        });
        ui.collapsing("查看待处理文件", |ui| {
            egui::ScrollArea::vertical()
                .max_height(140.)
                .show(ui, |ui| {
                    for (_, path, edit) in &batch.items {
                        ui.label(format!(
                            "{:+.2} EV  {}",
                            edit.effective().ev,
                            path.display()
                        ));
                    }
                });
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!self.exporting, egui::Button::new("重试未完成项"))
                .clicked()
                && let Some(work) = self.pending_batch.take()
            {
                self.exporting = true;
                self.jobs.batch(work, self.batch_path(), true);
                self.status = format!("正在重试 {n} 张 RAW。");
            }
            if ui.button("放弃剩余队列").clicked() {
                if let (Some(path), Some(q)) = (self.batch_path(), &self.pending_batch)
                    && let Err(e) = utility::journal::Journal::discard(&path, q)
                {
                    self.batch_error = Some(format!("未清除队列。{e}"));
                } else {
                    self.pending_batch = None;
                }
            }
        });
    }

    #[cfg(test)]
    fn export_selected(&mut self, ext: &str) {
        if let Some(path) = self.selected.clone().filter(|p| decode::is_raw(p)) {
            let edit = self.edits.get(&path).copied().unwrap_or_default();
            self.start_quick_export(path, edit, self.mode, ext);
        }
    }
    fn start_quick_export(&mut self, path: PathBuf, edit: Edits, mode: Mode, ext: &str) {
        if self.exporting || self.utility.busy() {
            return;
        }
        self.jobs
            .export(path, edit, ext, self.small_export.then_some(2000), mode);
        self.exporting = true;
        self.status = "正在导出…".into();
    }
    fn navigation(&mut self, ui: &mut Ui) {
        let reference = components::reference(ui.ctx());
        let desk = components::studio(ui.ctx());
        if desk {
            studio::flat_controls(ui);
        }
        if self.show_navigator {
            if reference || desk {
                chrome::heading(ui, "导航", &mut self.navigator_open, 31.);
            } else {
                ui.horizontal(|ui| {
                    ui.strong("▼  导航");
                    if ui.small_button("◀").clicked() {
                        self.show_navigation = false;
                    }
                });
            }
            if (!reference && !desk) || self.navigator_open {
                let (rect, _) = ui.allocate_exact_size(
                    vec2(
                        ui.available_width(),
                        if desk {
                            (ui.ctx().content_rect().height() * 0.19).clamp(76., 140.)
                        } else if reference {
                            95.
                        } else {
                            118.
                        },
                    ),
                    egui::Sense::hover(),
                );
                ui.painter().rect_filled(
                    rect,
                    if desk { 7. } else { 0. },
                    if desk { studio::CANVAS } else { INK },
                );
                if let Some(t) = self.selected.as_ref().and_then(|p| self.thumbs.get(p)) {
                    let ts = t.size_vec2();
                    let sz = ts * (rect.shrink(6.).size() / ts).min_elem();
                    ui.painter().image(
                        t.id(),
                        egui::Rect::from_center_size(rect.center(), sz),
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                        Color32::WHITE,
                    );
                } else {
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        if self
                            .selected
                            .as_deref()
                            .is_some_and(|path| self.thumbs.failed(path))
                        {
                            "无法读取缩略图"
                        } else if self.selected.is_some() {
                            "正在读取缩略图…"
                        } else {
                            "未选择照片"
                        },
                        egui::FontId::proportional(12.),
                        Color32::GRAY,
                    );
                }
            }
            ui.separator();
        }
        let mut target = None;
        if self.show_favorites {
            if reference || desk {
                chrome::heading(ui, "收藏夹", &mut self.favorites_open, 23.);
            }
            if (!reference && !desk) || self.favorites_open {
                ui.horizontal(|ui| {
                    if !reference && !desk {
                        ui.strong("▼  收藏夹");
                    } else {
                        ui.label("收藏当前目录");
                    }
                    if ui
                        .add_enabled(
                            self.active_album.is_none()
                                && !self.favorites.contains(&self.current_dir),
                            egui::Button::new("+").small(),
                        )
                        .on_hover_text("将当前文件夹加入收藏夹")
                        .clicked()
                    {
                        self.toggle_favorite(self.current_dir.clone());
                    }
                });
                let mut remove = None;
                egui::ScrollArea::vertical()
                    .id_salt("favorite_list")
                    .max_height(150.)
                    .show(ui, |ui| {
                        for f in &self.favorites {
                            ui.horizontal(|ui| {
                                let label = if f.file_name().is_some() {
                                    name(f)
                                } else {
                                    f.display().to_string()
                                };
                                if ui
                                    .small_button("−")
                                    .on_hover_text(format!("从收藏夹移除 {}", f.display()))
                                    .clicked()
                                {
                                    remove = Some(f.clone());
                                }
                                if ui
                                    .add(
                                        egui::Button::new(label)
                                            .selected(f == &self.current_dir)
                                            .frame(false)
                                            .truncate(),
                                    )
                                    .on_hover_text(f.display().to_string())
                                    .clicked()
                                {
                                    target = Some(f.clone());
                                }
                            });
                        }
                    });
                if let Some(path) = remove {
                    self.toggle_favorite(path);
                }
                if self.favorites.is_empty() {
                    ui.weak("尚未收藏");
                }
            }
            ui.separator();
        }
        if self.show_albums {
            let mut album_pick = None;
            let mut draw = |ui: &mut Ui| {
                ui.collapsing("相册", |ui| {
                    utility::text_input(
                        ui,
                        ui.make_persistent_id("album-name"),
                        "新相册名称",
                        &mut self.album_name,
                    );
                    if ui.button("创建独立相册").clicked() {
                        match self.album_book.create(self.album_name.trim()) {
                            Ok(()) => {
                                self.album_name.clear();
                                self.save_albums();
                            }
                            Err(e) => self.status = e.to_string(),
                        }
                    }
                    let albums: Vec<_> = self
                        .album_book
                        .albums
                        .iter()
                        .map(|a| (a.name.clone(), a.files.len()))
                        .collect();
                    for (name, count) in albums {
                        ui.horizontal(|ui| {
                            let plus = ui.small_button("+");
                            plus.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::WidgetType::Button,
                                    true,
                                    format!("添加选中至{name}"),
                                )
                            });
                            if plus
                                .on_hover_text(format!("添加选中照片至{name}"))
                                .clicked()
                            {
                                let paths = self.marked_paths();
                                if let Ok(n) = self.album_book.add(&name, &paths)
                                    && self.save_albums()
                                {
                                    self.status = format!("已添加 {n} 张到相册 {name}");
                                }
                            }
                            if ui
                                .add(
                                    egui::Button::new(format!("{name} ({count})"))
                                        .frame(false)
                                        .selected(
                                            self.active_album.as_deref() == Some(name.as_str()),
                                        )
                                        .truncate(),
                                )
                                .clicked()
                            {
                                album_pick = Some(name.clone());
                            }
                        });
                    }
                    if let Some(a) = self.active_album.clone()
                        && ui.button("删除当前相册（不删除照片）").clicked()
                    {
                        self.album_book.delete(&a);
                        if self.save_albums() {
                            target = Some(self.current_dir.clone());
                        }
                    }
                });
            };
            if components::modern(ui.ctx()) {
                egui::TopBottomPanel::bottom("nav_albums")
                    .resizable(false)
                    .frame(
                        egui::Frame::new()
                            .fill(components::panel(ui.ctx()))
                            .inner_margin(3),
                    )
                    .show_inside(ui, |ui| draw(ui));
            } else {
                draw(ui);
            }
            if let Some(a) = album_pick {
                self.open_album(&a);
            }
        }
        if reference {
            chrome::heading(ui, "文件夹", &mut self.folders_open, 23.);
        } else {
            if !desk {
                ui.separator();
            }
            ui.horizontal(|ui| {
                if desk {
                    let width = (ui.available_width() - 122.).max(58.);
                    ui.allocate_ui(vec2(width, 24.), |ui| {
                        chrome::heading(ui, "文件夹", &mut self.folders_open, 24.)
                    });
                } else {
                    ui.strong("▼  文件夹");
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    studio::flat_controls(ui);
                    if ui
                        .button("浏览…")
                        .on_hover_text(platform::shortcut("选择照片文件夹  Ctrl+O").as_ref())
                        .clicked()
                    {
                        self.request_folder_picker(ui.ctx());
                    }
                    if components::modern(ui.ctx())
                        && ui
                            .small_button("···")
                            .on_hover_text("输入文件夹路径")
                            .clicked()
                    {
                        self.nav_path_open = !self.nav_path_open;
                    }
                    if ui.small_button("↑").on_hover_text("上一级").clicked() {
                        target = self.current_dir.parent().map(Path::to_path_buf);
                    }
                });
            });
        }
        if !components::modern(ui.ctx()) || self.nav_path_open {
            let input = ui.add(
                egui::TextEdit::singleline(&mut self.dir)
                    .id(egui::Id::new("directory_entry"))
                    .desired_width(ui.available_width())
                    .hint_text("照片目录 / 路径"),
            );
            ui.horizontal(|ui| {
                if ui.button("打开路径").clicked()
                    || input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
                {
                    target = Some(PathBuf::from(&self.dir));
                }
                if ui.small_button("↑ 上级").clicked() {
                    target = self.current_dir.parent().map(Path::to_path_buf);
                }
                if components::modern(ui.ctx()) && ui.small_button("收起路径").clicked() {
                    self.nav_path_open = false;
                }
            });
        }
        if (!reference && !desk) || self.folders_open {
            egui::Frame::new()
                .corner_radius(if desk { 7. } else { 0. })
                .fill(if desk { studio::STRIP } else { FIELD })
                .inner_margin(3.)
                .show(ui, |ui| {
                    if let Some(path) = self.tree.show(ui, &self.current_dir) {
                        target = Some(path);
                    }
                });
        }
        if let Some(p) = target {
            self.open(p);
        }
    }
    fn pin_reference(&mut self) {
        if self.reference.is_some() {
            self.reference = None;
            self.compare_view = None;
        } else if self.preview_state == PreviewState::Ready
            && let (Some(tex), Some(path)) = (&self.canvas, &self.selected)
        {
            self.compare_view = None;
            self.reference = Some((format!("{} · {}", name(path), self.info), tex.clone()));
            self.grid = false;
        }
    }
    fn original_display_size(&self) -> Option<Vec2> {
        // Physical source raster, never infer full RAW dimensions from a downsampled preview.
        if self.native_zoom && self.canvas_native {
            return self.canvas.as_ref().map(TextureHandle::size_vec2);
        }
        if let Some(size)=self.meta.as_ref().and_then(|m|oriented_metadata_size(m,self.shown_edits.effective())) {
            return Some(size);
        }
        if self.selected.as_ref().is_some_and(|p| !decode::is_raw(p)) {
            let words: Vec<_> = self.info.split_whitespace().collect();
            if let Some(idx) = words.iter().position(|s| *s == "×")
                && idx > 0
                && idx + 1 < words.len()
            {
                let w = words[idx - 1].parse::<f32>().ok()?;
                let h = words[idx + 1].parse::<f32>().ok()?;
                if w > 0. && h > 0. {
                    return Some(vec2(w, h));
                }
            }
        }
        None
    }
    fn fit_view(&mut self) {
        self.zoom_anchor = None;
        self.single_center = Vec2::splat(0.5);
        if let Some(v) = &mut self.compare_view {
            v.pan(v.active, Vec2::ZERO);
        }
        self.fixed_zoom_percent = None;
        self.zoom = 1.;
        if self.native_zoom {
            self.native_zoom = false;
            self.request();
        }
    }
    fn native_view(&mut self) {
        self.fixed_zoom_percent = None;
        self.zoom = 1.;
        if !self.native_zoom {
            if self.current_view() == ViewMode::Single && self.reference.is_none() {
                self.zoom_anchor.get_or_insert(ZoomAnchor {
                    photo: Vec2::splat(0.5),
                    viewport: Vec2::splat(0.5),
                });
            }
            self.native_zoom = true;
            self.request();
        }
    }
    fn source_zoom(&mut self, pct: f32) {
        self.zoom_anchor = None;
        if pct >= 100.
            || (self.native_zoom
                && self.current_view() == ViewMode::Single
                && self.reference.is_none())
        {
            if !self.native_zoom {
                self.native_view();
            }
            self.fixed_zoom_percent = None;
            self.zoom = (pct / 100.).clamp(0.01, 5.);
            return;
        }
        self.fixed_zoom_percent = Some(pct.clamp(0.1, 100.));
        self.zoom = 1.;
        if self.native_zoom {
            self.native_zoom = false;
            self.request();
        }
    }
    fn adjust_zoom(&mut self, ratio: f32) {
        if ratio < 1.
            && self.current_view() == ViewMode::Single
            && self.reference.is_none()
            && let Some(fit) = self.single_fit_percent
            && let Some(current) = self.shown_percent
            && current * ratio <= fit
        {
            self.fit_view();
            return;
        }
        if self.native_zoom && self.current_view() == ViewMode::Single && self.reference.is_none() {
            self.source_zoom(self.zoom * 100. * ratio);
        } else if self.native_zoom {
            self.zoom = (self.zoom * ratio).clamp(0.25, 5.);
        } else if self.current_view() == ViewMode::Single
            && self.reference.is_none()
            && self.original_display_size().is_some()
        {
            if let Some(pct) = self.fixed_zoom_percent.or(self.shown_percent) {
                self.source_zoom(pct * ratio);
            } else {
                self.zoom = (self.zoom * ratio).clamp(0.5, 5.);
            }
        } else {
            self.zoom = (self.zoom * ratio).clamp(0.5, 5.);
        }
    }
    fn single_wheel_zoom(
        &mut self,
        ratio: f32,
        shown: Vec2,
        available: Vec2,
        source: Option<Vec2>,
        ppp: f32,
        anchor: ZoomAnchor,
    ) {
        if !ratio.is_finite() || ratio <= 0. {
            return;
        }
        if let Some(src) = source {
            let fit = ((available / src).min_elem() * ppp * 100.).min(100.);
            let current = shown.x * ppp / src.x * 100.;
            let target = (current * ratio).min(500.);
            if ratio < 1. && target <= fit.max(0.1) {
                self.fit_view();
                return;
            }
            self.source_zoom(target.max(fit.min(500.)));
        } else {
            let target = (self.zoom * ratio).clamp(1., 5.);
            if target <= 1. {
                self.fit_view();
                return;
            }
            self.zoom = target;
        }
        self.zoom_anchor = Some(anchor);
    }
    fn viewer_bottom_tools(&mut self, ui: &mut Ui, ctx: &Context, reference: bool) {
        let studio = components::modern(ctx);
        let wide = reference && ui.available_width() >= 820.;
        let compact = reference && !wide;
        // Keep the rating controls centered on the window even with unequal side panels.
        let middle = if wide {
            ctx.content_rect()
                .center()
                .x
                .min(ui.available_rect_before_wrap().right() - 350.)
        } else {
            ui.available_rect_before_wrap().center().x
        };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = if wide { 9.5 } else { 3. };
            if !reference {
                if toolbar_icon(ui, ToolbarIcon::Film, "胶片", self.show_strip) {
                    self.show_strip = !self.show_strip;
                }
                if toolbar_icon(
                    ui,
                    ToolbarIcon::FilmPosition,
                    "切换胶片方向",
                    self.strip_vertical,
                ) {
                    self.strip_vertical = !self.strip_vertical;
                }
            }
            self.loupe_button(ui);
            if toolbar_icon(ui, ToolbarIcon::Pair, "合并 RAW + JPEG", self.filter.pair) {
                self.filter.pair = !self.filter.pair;
                self.refresh();
            }
            if toolbar_icon(ui, ToolbarIcon::Focus, "焦点显示", self.show_focus) {
                self.show_focus = !self.show_focus;
                self.status = if self.show_focus {
                    "已显示相机记录的焦点（有记录时）"
                } else {
                    "已隐藏焦点显示"
                }
                .into();
            }
            if toolbar_icon(ui, ToolbarIcon::Grid, "参考网格", self.show_grid) {
                self.show_grid = !self.show_grid;
                self.status = if self.show_grid {
                    "已显示参考网格"
                } else {
                    "已隐藏参考网格"
                }
                .into();
            }
            if toolbar_icon(ui, ToolbarIcon::Info, "拍摄信息", self.show_overlay) {
                self.show_overlay = !self.show_overlay;
            }
            if toolbar_icon(ui, ToolbarIcon::Histogram, "直方图", self.viewer_histogram) {
                self.viewer_histogram = !self.viewer_histogram;
            }
            let channels = ui
                .menu_button("", |ui| {
                    motion::popup_entry(ui);
                    for (i, label) in ["RGB", "红色通道", "绿色通道", "蓝色通道"]
                        .into_iter()
                        .enumerate()
                    {
                        if ui
                            .selectable_value(&mut self.viewer_channel, i, label)
                            .clicked()
                        {
                            self.viewer_histogram = true;
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text("图上直方图通道");
            chrome::triangle(
                ui.painter(),
                channels.rect.center(),
                true,
                false,
                Color32::from_gray(190),
            );
            if wide {
                ui.spacing_mut().item_spacing.x = 4.;
            }
            let direct_rotation = wide || (!reference && ui.available_width() > 310.);
            if direct_rotation {
                ui.separator();
                for (kind, label, turns) in [
                    (ToolbarIcon::RotateLeft, "逆时针旋转 90°", 3),
                    (ToolbarIcon::RotateRight, "顺时针旋转 90°", 1),
                ] {
                    if ui
                        .add_enabled_ui(self.can_rotate(), |ui| {
                            toolbar_icon(ui, kind, label, false)
                        })
                        .inner
                    {
                        self.rotate_selected(ctx, turns);
                    }
                }
            }
            ui.separator();
            let hist = self.selected.as_ref().and_then(|p| self.history.get(p));
            let undo = hist.is_some_and(|h| !h.undo.is_empty());
            let redo = hist.is_some_and(|h| !h.redo.is_empty());
            if ui
                .add_enabled_ui(undo, |ui| {
                    toolbar_icon(ui, ToolbarIcon::Undo, "撤销上一次编辑 Ctrl+Z", false)
                })
                .inner
            {
                self.history_step(false);
            }
            if ui
                .add_enabled_ui(redo, |ui| {
                    toolbar_icon(ui, ToolbarIcon::Redo, "重做上一次编辑 Ctrl+Y", false)
                })
                .inner
            {
                self.history_step(true);
            }
            ui.menu_button("更多", |ui| {
                motion::popup_entry(ui);
                ui.strong("对焦显示");
                if ui.checkbox(&mut self.show_focus_box, "对焦区域").changed() {
                    self.show_focus = self.show_focus_box || self.show_focus_center;
                }
                if ui
                    .checkbox(&mut self.show_focus_center, "记录中心点")
                    .changed()
                {
                    self.show_focus = self.show_focus_box || self.show_focus_center;
                }
                if !direct_rotation {
                    ui.separator();
                    ui.strong("照片方向");
                    if ui
                        .add_enabled(self.can_rotate(), egui::Button::new("逆时针旋转 90°"))
                        .clicked()
                    {
                        self.rotate_selected(ctx, 3);
                        ui.close();
                    }
                    if ui
                        .add_enabled(self.can_rotate(), egui::Button::new("顺时针旋转 90°"))
                        .clicked()
                    {
                        self.rotate_selected(ctx, 1);
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text("对焦样式和未显示的查看工具");
            let i = self
                .visible
                .iter()
                .position(|v| Some(&v.path) == self.selected.as_ref())
                .map(|v| v + 1)
                .unwrap_or(0);
            if compact {
                return;
            }
            if wide {
                let space = middle - ui.next_widget_position().x - 127.5;
                if space > 0. {
                    ui.add_space(space);
                }
                self.review_bar(ui, ctx, i, false);
                return;
            }
            if self.selected.is_some() {
                let e = self
                    .selected
                    .as_ref()
                    .and_then(|p| self.edits.get(p))
                    .copied()
                    .unwrap_or_default();
                ui.separator();
                if let Some(action) = review::controls(ui, e, false) {
                    self.apply_review(ctx, action);
                }
            }
            egui::Frame::new()
                .fill(FIELD)
                .inner_margin(3)
                .show(ui, |ui| {
                    if let Some([r, g, b]) = self.cursor_rgb {
                        ui.weak(format!("R:{r:3}  G:{g:3}  B:{b:3}"));
                    } else {
                        ui.weak("R:     G:     B:");
                    }
                });
            if studio && !self.exporting && !self.utility.busy() {
                let width = (ui.available_width() - 105.).max(20.);
                ui.scope(|ui| {
                    ui.set_max_width(width);
                    let label =
                        if !self.embedded && self.selected.as_deref().is_some_and(decode::is_raw) {
                            actual_raw_caption(self.preview_state, self.shown_source.as_ref())
                        } else if self.native_zoom && self.canvas_native {
                            "原尺寸纹理"
                        } else {
                            "本地图像"
                        };
                    let r = ui.add(egui::Label::new(label).truncate());
                    r.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &self.info)
                    });
                    r.on_hover_text(&self.info);
                    if !self.status.is_empty() {
                        let r = ui
                            .menu_button("状态", |ui| {
                                motion::popup_entry(ui);
                                ui.label(&self.status);
                                ui.label(&self.info);
                            })
                            .response;
                        r.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &self.status)
                        });
                        r.on_hover_text(&self.status);
                    }
                });
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(i < self.visible.len(), egui::Button::new("▶"))
                    .clicked()
                {
                    self.step_photo(1);
                }
                ui.label(format!("{i} / {}", self.visible.len()));
                if ui.add_enabled(i > 1, egui::Button::new("◀")).clicked() {
                    self.step_photo(-1);
                }
            });
        });
        if compact {
            ui.horizontal(|ui| {
                let i = self
                    .visible
                    .iter()
                    .position(|v| Some(&v.path) == self.selected.as_ref())
                    .map_or(0, |n| n + 1);
                self.review_bar(ui, ctx, i, true);
            });
        }
    }
    fn full_frame_bars(&mut self, ctx: &Context) {
        let screen = ctx.content_rect();
        let pos = ctx.input(|i| i.pointer.hover_pos());
        let grace = self.full_bars_since.elapsed().as_secs_f32() < 2.;
        if grace {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
        let w = screen.width();
        for top in [true, false] {
            let visible = grace
                || pos.is_some_and(|p| {
                    if top {
                        p.y <= screen.top() + 43.
                    } else {
                        p.y >= screen.bottom() - 43.
                    }
                })
                || egui::Popup::is_any_open(ctx);
            if !visible {
                continue;
            }
            egui::Area::new(egui::Id::new(("fullframe-viewer-tools", top)))
                .anchor(
                    if top {
                        egui::Align2::LEFT_TOP
                    } else {
                        egui::Align2::LEFT_BOTTOM
                    },
                    Vec2::ZERO,
                )
                .order(egui::Order::Foreground)
                .movable(false)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(PANEL)
                        .inner_margin(4)
                        .show(ui, |ui| {
                            ui.set_width((w - 8.).max(1.));
                            if top {
                                ui.horizontal_wrapped(|ui| {
                                    for v in [
                                        ViewMode::Grid,
                                        ViewMode::List,
                                        ViewMode::Single,
                                        ViewMode::Two,
                                        ViewMode::Four,
                                        ViewMode::BeforeAfter,
                                    ] {
                                        if viewer_mode_icon(ui, v, self.current_view() == v) {
                                            self.set_view(v);
                                        }
                                    }
                                    if ui.button("退出全屏 Esc").clicked() {
                                        self.toggle_full_frame(ctx);
                                    }
                                    self.zoom_row(ui, components::reference(ctx));
                                });
                            } else {
                                self.viewer_bottom_tools(ui, ctx, components::reference(ctx));
                            }
                        });
                });
        }
    }
    fn studio_viewer_tools(&mut self, ctx: &Context, ui: &mut Ui) {
        let reference = components::reference(ctx);
        let stacked = ui.available_width()
            < if self.compare_view.is_some() {
                805.
            } else {
                720.
            };
        ui.horizontal_wrapped(|ui| {
            if reference {
                ui.add_space(7.);
                ui.spacing_mut().interact_size.y = 23.;
            }
            ui.spacing_mut().item_spacing.x = 4.;
            for mode in [
                ViewMode::Grid,
                ViewMode::List,
                ViewMode::Single,
                ViewMode::Two,
                ViewMode::Four,
                ViewMode::BeforeAfter,
            ] {
                if viewer_mode_icon(
                    ui,
                    mode,
                    self.current_view() == mode && self.reference.is_none(),
                ) {
                    self.set_view(mode);
                }
            }
            ui.separator();
            if reference {
                ui.add_space(8.);
                if chrome::film(ui, self.show_strip) {
                    self.show_strip = !self.show_strip;
                }
                let menu = ui.menu_button("  ", |ui| {
                    motion::popup_entry(ui);
                    ui.checkbox(&mut self.show_strip, "显示胶片");
                    ui.selectable_value(&mut self.strip_vertical, true, "左侧胶片");
                    ui.selectable_value(&mut self.strip_vertical, false, "底部胶片");
                    if ui
                        .button(if self.reference.is_some() {
                            "退出对比"
                        } else {
                            "固定对比"
                        })
                        .clicked()
                    {
                        self.pin_reference();
                        ui.close();
                    }
                });
                let c = menu.response.rect.center();
                ui.painter().add(egui::Shape::line(
                    vec![c + vec2(-3., -1.), c + vec2(0., 2.), c + vec2(3., -1.)],
                    (1., Color32::LIGHT_GRAY),
                ));
                menu.response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "胶片显示窗格")
                });
                if chrome::expand(ui, "全屏", false) {
                    self.toggle_full_frame(ctx);
                }
            } else {
                let pin = ui.add_enabled(
                    self.canvas.is_some() || self.reference.is_some(),
                    egui::Button::new(if self.reference.is_some() {
                        "退出对比"
                    } else {
                        "固定对比"
                    })
                    .frame(false),
                );
                if pin.clicked() {
                    self.pin_reference();
                }
                if ui.button("⛶").on_hover_text("全屏 F").clicked() {
                    self.toggle_full_frame(ctx);
                }
            }
            ui.separator();
            if !stacked {
                self.filter_row(ui, reference);
                self.zoom_row(ui, reference);
            }
        });
        if stacked {
            ui.horizontal_wrapped(|ui| {
                self.filter_row(ui, reference);
                if ui.available_width() >= 235. {
                    self.zoom_row(ui, reference);
                } else {
                    ui.allocate_ui(vec2(230., 24.), |ui| self.zoom_row(ui, reference));
                }
            });
        }
    }
    fn filter_row(&mut self, ui: &mut Ui, reference: bool) {
        if reference {
            ui.add_space(13.);
        }
        let label = if reference {
            "   "
        } else if components::studio(ui.ctx()) {
            "筛选"
        } else {
            "筛选与排序"
        };
        let button = if components::studio(ui.ctx()) {
            let button = studio::Icon::Filter.named_button(
                ui,
                label,
                "筛选与排序",
                self.filter_open || self.filter.active(),
                true,
            );
            button.on_hover_text("筛选与排序")
        } else {
            ui.button(label)
        };
        if button.clicked() && components::first_action(ui.ctx(), button.id) {
            self.filter_open = !self.filter_open;
            if !self.filter_open {
                self.clear_filters();
            }
        }
        if reference {
            ui.add_space(9.);
            chrome::filter(ui, &button, self.filter_open || self.filter.active());
            button.on_hover_text("筛选与排序");
        }
        let old = self.filter.sort;
        egui::ComboBox::from_id_salt("studio-sort")
            .width(if reference { 96. } else { 72. })
            .selected_text(if reference {
                match self.filter.sort {
                    catalog::Sort::NameAsc => "↓ A-Z  名称",
                    catalog::Sort::NameDesc => "↑ Z-A  名称",
                    _ => self.filter.sort.label(),
                }
            } else {
                self.filter.sort.label()
            })
            .show_ui(ui, |ui| {
                for s in catalog::Sort::ALL {
                    ui.selectable_value(&mut self.filter.sort, s, s.label());
                }
            });
        if old != self.filter.sort {
            self.refresh();
        }
        if !components::studio(ui.ctx()) {
            self.compare_menu(ui);
        }
    }
    fn compare_menu(&mut self, ui: &mut Ui) {
        if let Some(v) = self.compare_view.as_mut() {
            let current = self
                .selected
                .as_ref()
                .and_then(|p| self.edits.get(p))
                .copied()
                .unwrap_or_default()
                .appearance();
            if v.kind == ViewMode::BeforeAfter {
                let label = format!("基准：{}", v.baseline_short());
                let button = studio::Icon::Options
                    .button(ui, &label, false, ui.available_size_before_wrap().x >= 485.)
                    .on_hover_text(label);
                egui::Popup::menu(&button).show(|ui| {
                    motion::popup_entry(ui);
                    v.baseline_controls(ui, current);
                    ui.separator();
                    ui.weak("左图为基准，右图用于当前编辑。");
                });
            }
            if studio::Icon::Link
                .button(
                    ui,
                    "联动缩放",
                    v.linked,
                    ui.available_size_before_wrap().x >= 347.,
                )
                .on_hover_text("联动缩放，同步相对位置与缩放比例")
                .clicked()
            {
                v.linked = !v.linked;
            }
        }
    }
    fn zoom_row(&mut self, ui: &mut Ui, reference: bool) {
        let show_ratio = ui.available_size_before_wrap().x >= 220.;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if reference {
                ui.add_space(12.);
                ui.spacing_mut().item_spacing.x = 7.;
                ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::from_gray(83);
            }
            if self.grid {
                ui.add(egui::Slider::new(&mut self.thumb_size, 90.0..=250.).text("缩略图尺寸"));
            } else {
                if self.selected.is_none() {
                    ui.disable();
                }
                if if reference {
                    chrome::zoom(ui, true)
                } else {
                    studio::Icon::Zoom(true)
                        .button(ui, "放大", false, false)
                        .on_hover_text("放大")
                        .clicked()
                } {
                    self.adjust_zoom(1.25);
                }
                if if reference {
                    chrome::zoom(ui, false)
                } else {
                    studio::Icon::Zoom(false)
                        .button(ui, "缩小", false, false)
                        .on_hover_text("缩小")
                        .clicked()
                } {
                    self.adjust_zoom(0.8);
                }
                let text = if self.selected.is_none() {
                    "—".into()
                } else if self.native_zoom && self.canvas_native {
                    format!("{:.0}%", self.zoom * 100.)
                } else if let Some(p) = self.shown_percent {
                    if reference && (p - p.round()).abs() >= 0.05 {
                        format!("{p:.1}%")
                    } else {
                        format!("{p:.0}%")
                    }
                } else {
                    format!("×{:.1}", self.zoom)
                };
                let source_available = self.current_view() == ViewMode::Single
                    && self.reference.is_none()
                    && self.original_display_size().is_some();
                let combo = egui::ComboBox::from_id_salt("studio-source-zoom")
                    .width(if reference { 63. } else { 51. })
                    .selected_text(&text)
                    .show_ui(ui, |ui| {
                        if ui.button("适合窗口").clicked() {
                            self.fit_view();
                            ui.close();
                        }
                        for p in [10., 13., 25., 50., 75., 150., 200., 400.] {
                            if ui
                                .add_enabled(
                                    source_available,
                                    egui::Button::new(format!("{p:.0}%")),
                                )
                                .clicked()
                            {
                                self.source_zoom(p);
                                ui.close();
                            }
                        }
                        if ui
                            .add_enabled(self.reference.is_none(), egui::Button::new("100% 原尺寸"))
                            .clicked()
                        {
                            self.native_view();
                            ui.close();
                        }
                        ui.weak("比例以已确认的源图像素为准；普通预览仍可能采用重采样纹理。");
                    });
                combo.response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        ui.is_enabled(),
                        format!("缩放倍率 {text}"),
                    )
                });
                combo
                    .response
                    .on_hover_text("源图物理像素比例；未确认原图尺寸时显示适窗倍率");
                let native = ui
                    .add_enabled_ui(self.reference.is_none(), |ui| {
                        if reference {
                            ui.button("×1")
                        } else {
                            studio::Icon::Pixels.named_button(
                                ui,
                                "1:1",
                                "100% 原尺寸",
                                self.native_zoom,
                                show_ratio,
                            )
                        }
                    })
                    .inner;
                if reference {
                    native.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            ui.is_enabled(),
                            "100% 原尺寸",
                        )
                    });
                }
                if native
                    .on_hover_text("载入原尺寸纹理，比较时可拖动查看细节")
                    .clicked()
                {
                    self.native_view();
                }
                if reference {
                    if chrome::expand(ui, "适合窗口", true) {
                        self.fit_view();
                    }
                    return;
                }
                let fit = studio::Icon::Fit.button(ui, "适合窗口", false, false);
                if fit.on_hover_text("适合窗口").clicked() {
                    self.fit_view();
                }
            }
        });
    }
    fn marked_paths(&self) -> Vec<PathBuf> {
        if self.marked.is_empty() {
            self.selected.clone().into_iter().collect()
        } else {
            self.visible
                .iter()
                .filter(|i| self.marked.contains(&i.path))
                .map(|i| i.path.clone())
                .collect()
        }
    }
    fn mark_matching(&mut self, predicate: impl Fn(&Item, &Edits) -> bool) {
        self.marked = self
            .visible
            .iter()
            .filter(|item| {
                predicate(
                    item,
                    self.edits.get(&item.path).unwrap_or(&Edits::default()),
                )
            })
            .map(|item| item.path.clone())
            .collect();
        if !self
            .selected
            .as_ref()
            .is_some_and(|p| self.marked.contains(p))
        {
            let target = self.visible.iter().find(|i| self.marked.contains(&i.path));
            self.select(target.map(|v| v.path.clone()));
        }
        self.status = format!("已选 {} 张", self.marked.len());
    }
    fn mark_all(&mut self) {
        self.mark_matching(|_, _| true);
    }
    fn mark_invert(&mut self) {
        let prior: HashSet<_> = self.marked_paths().into_iter().collect();
        self.mark_matching(|item, _| !prior.contains(&item.path));
    }
    fn gallery_pick(&mut self, path: PathBuf, m: egui::Modifiers) {
        if self.compare_view.is_some() {
            self.marked.clear();
            self.select(Some(path));
            return;
        }
        if m.shift {
            if let Some(a) = self
                .selected
                .as_ref()
                .and_then(|p| self.visible.iter().position(|i| &i.path == p))
                && let Some(b) = self.visible.iter().position(|i| i.path == path)
            {
                self.marked = self.visible[a.min(b)..=a.max(b)]
                    .iter()
                    .map(|i| i.path.clone())
                    .collect();
            }
        } else if m.command || m.ctrl {
            if self.marked.is_empty()
                && let Some(old) = self.selected.clone()
            {
                self.marked.insert(old);
            }
            if !self.marked.insert(path.clone()) {
                self.marked.remove(&path);
            }
            if self.marked.is_empty() {
                self.select(None);
                return;
            }
            if !self.marked.contains(&path) {
                if let Some(p) = self.visible.iter().find(|i| self.marked.contains(&i.path)) {
                    self.select(Some(p.path.clone()));
                }
                return;
            }
        } else {
            self.marked.clear();
        }
        self.select(Some(path));
    }
    fn gallery(&mut self, ui: &mut Ui, layout: GalleryLayout) {
        let mut pick = None;
        let mut pending_review = None;
        let interactive = ui.is_enabled();
        let desk = components::studio(ui.ctx());
        let film = layout == GalleryLayout::Vertical && components::reference(ui.ctx());
        let film_side = (ui.available_width() - 62.5).clamp(45., 310.);
        if film && self.files.is_empty() && self.active_album.is_none() && !self.browser.opening() {
            if let Some(folder) = self.tree.film_folders(ui, &self.current_dir, film_side) {
                self.open(folder);
            }
            return;
        }
        let tile = match layout {
            GalleryLayout::Vertical if film => vec2(ui.available_width() - 4., film_side + 92.),
            GalleryLayout::Grid => vec2(self.thumb_size, self.thumb_size * 0.79 + 12.),
            GalleryLayout::Horizontal if desk => {
                let h = (ui.available_height() - 6.).clamp(52., 144.);
                let width = if self.compact_film(ui.ctx()) {
                    (self.thumb_size * 0.58).clamp(75., 120.)
                } else {
                    (self.thumb_size * 0.76).clamp(89., 190.)
                };
                vec2(width, h)
            }
            GalleryLayout::Horizontal => vec2(126., 106.) * (self.thumb_size / 168.),
            GalleryLayout::Vertical => vec2(
                ui.available_width().max(90.) - 4.,
                (ui.available_width() * 0.88 + 20.).clamp(95., 230.),
            ),
            GalleryLayout::List => vec2(
                ui.available_width().max(90.) - 4.,
                (self.thumb_size * 0.32).clamp(30., 90.),
            ),
        };
        let scroll = match layout {
            GalleryLayout::Grid => egui::ScrollArea::vertical().id_salt("grid"),
            GalleryLayout::Horizontal => egui::ScrollArea::horizontal().id_salt("film_h"),
            _ => egui::ScrollArea::vertical().id_salt("film_v"),
        };
        scroll.show_viewport(ui, |ui, viewport| {
            let gap = if desk {
                vec2(7., 7.)
            } else {
                ui.spacing().item_spacing
            };
            let tile = if desk && layout == GalleryLayout::Grid {
                let cols = ((viewport.width() + gap.x) / (tile.x + gap.x))
                    .floor()
                    .max(1.);
                vec2(
                    ((viewport.width() + gap.x) / cols - gap.x).min(tile.x * 1.3),
                    tile.y,
                )
            } else {
                tile
            };
            let geometry = GalleryGeometry::new(layout, tile, gap, viewport, self.visible.len());
            let mut origin = ui.min_rect().min;
            if desk && layout == GalleryLayout::Horizontal {
                origin.x += ((viewport.width() - geometry.size.x) * 0.5).max(0.);
            }
            ui.set_min_size(geometry.size);
            if interactive {
                self.gallery_ui.columns = geometry.cols;
                self.gallery_ui.page = if layout == GalleryLayout::Horizontal {
                    (viewport.width() / geometry.step.x).floor() as usize
                } else {
                    ((viewport.height() / geometry.step.y).floor() as usize).max(1) * geometry.cols
                }
                .max(1);
            }
            if interactive
                && self.reveal_selected
                && let Some(selected) = &self.selected
                && let Some(i) = self.visible.iter().position(|item| &item.path == selected)
            {
                let target = geometry.rect(origin, i);
                // Keep the row under the pointer stable. A distant jump must not request
                // every intervening page while animating across a large gallery.
                if self.gallery_ui.align_page || !ui.clip_rect().intersects(target) {
                    ui.scroll_to_rect_animation(
                        target,
                        Some(if self.gallery_ui.align_page {
                            egui::Align::Min
                        } else {
                            egui::Align::Center
                        }),
                        egui::style::ScrollAnimation::none(),
                    );
                } else if !ui.clip_rect().contains_rect(target) {
                    ui.scroll_to_rect(target, None);
                }
            }
            let range = geometry.range.clone();
            self.thumbs
                .plan(&self.visible, range.clone(), self.selected.as_deref());
            for index in range {
                let item = &self.visible[index];
                let rect = geometry.rect(origin, index);
                let r = ui.interact(rect, ui.id().with(&item.path), egui::Sense::click());
                let active = self.selected.as_ref() == Some(&item.path);
                let selected = active || self.marked.contains(&item.path);
                let visual_slot = ui.id().with("gallery-row-feedback");
                let selected_motion = motion::bounded_progress(
                    ui.ctx(),
                    visual_slot,
                    r.id.with("selection"),
                    selected,
                    motion::Token::Selection,
                );
                let hover_motion = motion::bounded_progress(
                    ui.ctx(),
                    visual_slot,
                    r.id.with("hover"),
                    r.hovered() || r.has_focus(),
                    motion::Token::Hover,
                );
                let press_motion = motion::bounded_progress(
                    ui.ctx(),
                    visual_slot,
                    r.id.with("pressed"),
                    r.is_pointer_button_down_on(),
                    motion::Token::Hover,
                );
                let border_motion = selected_motion.max(hover_motion);
                let selection_color = if active || !selected {
                    ACCENT
                } else {
                    Color32::from_rgb(174, 105, 59)
                };
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        true,
                        format!("照片 {}", name(&item.path)),
                    )
                });
                let p = ui.painter();
                if film {
                    let frame = egui::Rect::from_min_size(
                        rect.min + vec2(30.5, 18.5),
                        Vec2::splat(film_side),
                    );
                    self.thumbnail_image(ui, &item.path, frame.shrink(5.));
                    if border_motion > 0.001 {
                        p.rect_stroke(
                            frame,
                            0.,
                            (
                                1. + 1.6 * selected_motion,
                                motion::color(
                                    Color32::TRANSPARENT,
                                    motion::color(
                                        Color32::GRAY,
                                        if active { Color32::WHITE } else { ACCENT },
                                        selected_motion,
                                    ),
                                    border_motion,
                                ),
                            ),
                            egui::StrokeKind::Inside,
                        );
                    }
                    let edit = self.edits.get(&item.path).copied().unwrap_or_default();
                    p.line_segment(
                        [
                            rect.left_bottom() + vec2(14., 1.),
                            rect.right_bottom() + vec2(-14., 1.),
                        ],
                        (1., Color32::from_gray(47)),
                    );
                    let start = frame.left_bottom() + vec2(4., 12.);
                    let width = (frame.width() - 8.).max(90.).min(rect.width() - 4.);
                    let tools = egui::Rect::from_center_size(
                        frame.center_bottom() + vec2(0., 12.),
                        vec2(width, 16.),
                    );
                    if self.gallery_ui.reviews
                        && let Some(action) = review::thumbnail(ui, &r, tools, &item.path, edit)
                    {
                        pending_review = Some((item.path.clone(), action));
                    }
                    if edit.protected {
                        p.text(
                            frame.right_top() + vec2(-2., 2.),
                            egui::Align2::RIGHT_TOP,
                            "保护",
                            egui::FontId::proportional(10.),
                            ACCENT,
                        );
                    }
                    let title = egui::Rect::from_min_size(
                        start + vec2(0., 10.),
                        vec2((film_side - 20.).max(90.), 20.),
                    );
                    if self.gallery_ui.names {
                        p.with_clip_rect(title).text(
                            title.left_center(),
                            egui::Align2::LEFT_CENTER,
                            name(&item.path),
                            egui::FontId::proportional(12.),
                            Color32::LIGHT_GRAY,
                        );
                    }
                    if edit.appearance() != Edits::default().appearance() {
                        let m = frame.right_bottom() + vec2(-11., 32.);
                        p.rect_stroke(
                            egui::Rect::from_center_size(m, Vec2::splat(11.)),
                            0.,
                            (1., Color32::GRAY),
                            egui::StrokeKind::Inside,
                        );
                        p.line_segment(
                            [m + vec2(-2., 2.), m + vec2(7., -7.)],
                            (2., Color32::LIGHT_GRAY),
                        );
                    }
                    let badge = frame.left_bottom() + vec2(4., 46.);
                    let raw = decode::is_raw(&item.path);
                    let format = if raw && item.jpeg.is_some() {
                        "RAW + JPEG"
                    } else if raw {
                        "RAW"
                    } else {
                        item.path
                            .extension()
                            .and_then(|e| e.to_str())
                            .unwrap_or("RGB")
                    };
                    if self.gallery_ui.formats {
                        chrome::format_badge(p, badge, &format.to_ascii_uppercase());
                    }
                    if r.clicked() || r.double_clicked() {
                        pick = Some((
                            item.path.clone(),
                            r.double_clicked(),
                            ui.input(|i| i.modifiers),
                        ));
                    }
                    continue;
                }
                let rest = if desk { Color32::TRANSPARENT } else { INK };
                let hover_fill = if desk {
                    Color32::from_gray(41)
                } else {
                    Color32::from_gray(31)
                };
                let selected_fill = if desk {
                    Color32::from_gray(47)
                } else {
                    Color32::from_gray(20)
                };
                let fill = motion::color(
                    motion::color(
                        motion::color(rest, hover_fill, hover_motion),
                        selected_fill,
                        selected_motion,
                    ),
                    Color32::from_gray(54),
                    0.45 * press_motion,
                );
                p.rect_filled(rect, if desk { 7. } else { 0. }, fill);
                let area = if layout == GalleryLayout::List {
                    egui::Rect::from_min_size(
                        rect.min + vec2(5., 5.),
                        vec2(62., rect.height() - 10.),
                    )
                } else {
                    let padding = if desk && layout == GalleryLayout::Horizontal {
                        6.
                    } else {
                        9.
                    };
                    let title = if self.gallery_ui.names || self.gallery_ui.formats {
                        19.
                    } else {
                        0.
                    };
                    rect.shrink2(vec2(padding, padding + title * 0.5))
                        .translate(vec2(0., -title * 0.5))
                };
                self.thumbnail_image(ui, &item.path, area);
                let mut label = if self.gallery_ui.names || layout == GalleryLayout::List {
                    name(&item.path)
                } else {
                    String::new()
                };
                if self.gallery_ui.formats {
                    if layout == GalleryLayout::List {
                        let extension = item
                            .path
                            .extension()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .to_ascii_uppercase();
                        label.push_str(&format!("     {extension}"));
                    }
                    if item.jpeg.is_some() {
                        label.push_str(" + JPEG");
                    }
                }
                if layout == GalleryLayout::List && self.gallery_ui.reviews {
                    let e = self.edits.get(&item.path).copied().unwrap_or_default();
                    label.push_str(&format!(
                        "     {}     {}",
                        review::RATINGS[(e.rating + 1) as usize],
                        review::LABELS[e.label as usize]
                    ));
                }
                let (origin, align) = if layout == GalleryLayout::List {
                    (
                        rect.left_center() + vec2(74., 0.),
                        egui::Align2::LEFT_CENTER,
                    )
                } else {
                    (
                        rect.center_bottom() - vec2(0., 5.),
                        egui::Align2::CENTER_BOTTOM,
                    )
                };
                let color = if selected {
                    Color32::WHITE
                } else {
                    Color32::LIGHT_GRAY
                };
                if desk && layout == GalleryLayout::Horizontal {
                    let mut job = egui::text::LayoutJob::simple(
                        label.clone(),
                        egui::FontId::proportional(12.),
                        color,
                        (rect.width() - 10.).max(8.),
                    );
                    job.wrap.max_rows = 1;
                    let galley = p.layout_job(job);
                    let top_left = origin - vec2(galley.size().x * 0.5, galley.size().y);
                    p.with_clip_rect(rect).galley(top_left, galley, color);
                    r.clone().on_hover_text(name(&item.path));
                } else {
                    p.with_clip_rect(rect).text(
                        origin,
                        align,
                        label,
                        egui::FontId::proportional(12.),
                        color,
                    );
                }
                let edit = self.edits.get(&item.path).copied().unwrap_or_default();
                if edit.protected {
                    p.text(
                        rect.left_bottom() - vec2(0., 6.),
                        egui::Align2::LEFT_BOTTOM,
                        "保护",
                        egui::FontId::proportional(10.),
                        ACCENT,
                    );
                }
                let tools = egui::Rect::from_min_size(
                    rect.min + vec2(4., 4.),
                    vec2((rect.width() - 8.).min(145.), 16.),
                );
                if self.gallery_ui.reviews
                    && let Some(action) = review::thumbnail(ui, &r, tools, &item.path, edit)
                {
                    pending_review = Some((item.path.clone(), action));
                }
                if border_motion > 0.001 {
                    p.rect_stroke(
                        if !desk && layout == GalleryLayout::Vertical {
                            area.expand(4.)
                        } else {
                            rect
                        },
                        if desk { 5. } else { 0. },
                        (
                            1. + if desk && !active { 0. } else { selected_motion },
                            motion::color(
                                Color32::TRANSPARENT,
                                motion::color(
                                    Color32::GRAY,
                                    if desk {
                                        selection_color
                                    } else if active {
                                        Color32::WHITE
                                    } else {
                                        ACCENT
                                    },
                                    selected_motion,
                                ),
                                border_motion,
                            ),
                        ),
                        egui::StrokeKind::Inside,
                    );
                }
                if r.clicked() || r.double_clicked() {
                    pick = Some((
                        item.path.clone(),
                        r.double_clicked(),
                        ui.input(|i| i.modifiers),
                    ));
                }
            }
        });
        if !interactive {
            return;
        }
        self.reveal_selected = false;
        self.gallery_ui.align_page = false;
        if let Some((path, action)) = pending_review {
            if !self.marked.contains(&path) || self.compare_view.is_some() {
                self.marked.clear();
            }
            if self.selected.as_ref() != Some(&path) {
                self.select(Some(path));
            }
            self.apply_review(ui.ctx(), action);
        } else if let Some((path, open, modifiers)) = pick {
            self.gallery_pick(path, modifiers);
            if open {
                self.grid = false;
            }
        }
    }

    fn histogram_ui(&self, ui: &mut Ui) {
        let desk = components::studio(ui.ctx());
        let normal_h = if desk {
            (ui.ctx().content_rect().height() * 0.14).clamp(58., 112.)
        } else {
            115.
        };
        let short = ui.ctx().content_rect().height() < 620.;
        let search_small = short && self.tool_search_open;
        let blend = motion::progress(
            ui.ctx(),
            ui.make_persistent_id("compact-search-histogram"),
            search_small,
            motion::Token::Disclosure,
        );
        let compact_h = if desk && ui_scale::compact_editor(ui.ctx()) {
            normal_h.min(44.)
        } else if short {
            normal_h.min(58.)
        } else {
            normal_h
        };
        // In short Windows Snap/720p layouts reserve vertical space for actual adjustments.
        #[cfg(windows)]
        let compact_h = if ui.ctx().content_rect().height() < 510. { compact_h.min(35.) } else { compact_h };
        let h = egui::lerp(compact_h..=38., blend);
        let ready = self.canvas.is_some() && self.preview_state == PreviewState::Ready;
        let after = self
            .compare_view
            .as_ref()
            .is_some_and(|v| v.kind == ViewMode::BeforeAfter)
            || self.loupe.active()
            || loupe::held_before_key(ui.ctx());
        let caption = histogram_caption(
            self.selected.is_some(),
            ready,
            self.canvas.is_some(),
            self.preview_state,
            after,
            self.embedded,
        );
        let source = if self.reference.is_some() || self.compare_view.is_some() {
            self.selected.as_deref().map(name)
        } else {
            None
        };
        let display = source.map_or(caption.to_owned(), |n| format!("{caption} · {n}"));
        ui.add(egui::Label::new(RichText::new(&display).weak()).truncate())
            .on_hover_text(display);
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), h), egui::Sense::hover());
        response.on_hover_text(
            "当前显示域 RGB 统计，不是 RAW 感光采样；局部调整前预览不替换右侧统计。",
        );
        let p = ui.painter();
        p.rect_filled(
            rect,
            if desk { 7. } else { 2. },
            if desk { studio::CANVAS } else { INK },
        );
        let rect = if desk { rect.shrink(6.) } else { rect };
        for i in 1..4 {
            let x = rect.left() + rect.width() * i as f32 / 4.;
            p.vline(x, rect.y_range(), (1., Color32::from_gray(55)));
        }
        let peak = (*self.histogram.iter().flatten().max().unwrap_or(&1)).max(1) as f32;
        for (index, (values, color)) in self
            .histogram
            .iter()
            .zip([
                Color32::LIGHT_RED,
                Color32::LIGHT_GREEN,
                Color32::LIGHT_BLUE,
            ])
            .enumerate()
        {
            if self.hist_channel != 0 && usize::from(self.hist_channel) != index + 1 {
                continue;
            }
            let line: Vec<_> = values
                .iter()
                .enumerate()
                .map(|(i, &n)| {
                    egui::pos2(
                        rect.left() + i as f32 * rect.width() / 255.,
                        rect.bottom() - rect.height() * (n as f32 / peak).sqrt(),
                    )
                })
                .collect();
            if desk {
                let mut mesh = egui::Mesh::default();
                for (j, &pt) in line.iter().enumerate() {
                    let shade = color.gamma_multiply(0.26).additive();
                    mesh.colored_vertex(egui::pos2(pt.x, rect.bottom()), shade);
                    mesh.colored_vertex(pt, shade);
                    if j > 0 {
                        let k = (j * 2) as u32;
                        mesh.add_triangle(k - 2, k - 1, k);
                        mesh.add_triangle(k, k - 1, k + 1);
                    }
                }
                p.add(egui::Shape::mesh(mesh));
            }
            p.add(egui::Shape::line(line, (1., color)));
        }
        if self.adjustment_layout == AdjustmentLayout::Lightroom && !search_small {
            if ready {
                // Show measured preview-channel endpoints, not sensor highlight recovery.
                let endpoint = |bin: usize| -> f64 {
                    let sum: u64 = self.histogram.iter().flatten().map(|&n| u64::from(n)).sum();
                    if sum == 0 {
                        0.
                    } else {
                        100. * self
                            .histogram
                            .iter()
                            .map(|v| u64::from(v[bin]))
                            .sum::<u64>() as f64
                            / sum as f64
                    }
                };
                let shadows = endpoint(0);
                let highlights = endpoint(255);
                for (x, amount, caption, color) in [
                    (rect.left() + 8., shadows, "黑端点", Color32::LIGHT_BLUE),
                    (rect.right() - 8., highlights, "白端点", Color32::LIGHT_RED),
                ] {
                    let top = egui::pos2(x, rect.top() + 3.);
                    let fill = if amount > 0. {
                        color
                    } else {
                        Color32::from_gray(85)
                    };
                    p.add(egui::Shape::convex_polygon(
                        vec![top, top + vec2(-4.5, 8.), top + vec2(4.5, 8.)],
                        fill,
                        egui::Stroke::NONE,
                    ));
                    let hit = egui::Rect::from_center_size(top + vec2(0., 4.), vec2(18., 18.));
                    ui.interact(
                        hit,
                        ui.make_persistent_id(("hist-endpoint", caption)),
                        egui::Sense::hover(),
                    )
                    .on_hover_text(format!(
                        "{caption}：{amount:.3}% 的显示域通道采样位于端值，不代表 RAW 饱和率"
                    ));
                }
            }
            if let Some(meta) = &self.meta {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 9.;
                    if let Some(iso) = meta.iso {
                        ui.weak(format!("ISO {iso}"));
                    }
                    if let Some(focal) = meta.focal {
                        ui.weak(format!("{focal:.0} mm"));
                    }
                    if let Some(ap) = meta.aperture {
                        ui.weak(format!("f/{ap:.1}"));
                    }
                    let shutter = shooting::shutter(meta);
                    if !shutter.is_empty() {
                        ui.weak(shutter);
                    }
                });
            }
        }
    }
    fn locate_tool(&mut self, ctx: &Context, query: &str) {
        self.reveal_inspector(ctx);
        self.inspector = Inspector::Adjust;
        self.tool_search_open = true;
        self.tool_search = query.into();
        self.focus_tool_search = query.is_empty();
        ctx.request_repaint();
    }

    fn inspector_ui(&mut self, ui: &mut Ui) {
        self.inspector_ui_layout(ui, false);
    }

    // On a floating panel the whole inspector is the scrollable body, including
    // its tall histogram and command header; no nested body scroll is needed.
    fn inspector_ui_layout(&mut self, ui: &mut Ui, whole_panel_scroll: bool) {
        if self.inspector != Inspector::Adjust || self.selected.is_none() {
            self.detail_hidden();
        }
        if components::reference(ui.ctx()) {
            ui.add_space(5.);
        }
        let desk = components::studio(ui.ctx());
        ui.horizontal(|ui| {
            if desk {
                studio::flat_controls(ui);
            }
            if ui
                .selectable_label(
                    !desk && self.histogram_open,
                    if self.histogram_open {
                        "▼  直方图"
                    } else {
                        "▶  直方图"
                    },
                )
                .clicked()
            {
                self.histogram_open = !self.histogram_open;
            }
            if self.inspector == Inspector::Adjust && ui.available_width() > 115. {
                let r = ui.add_sized(
                    [24., 21.],
                    egui::Button::new("")
                        .frame(false)
                        .selected(self.tool_search_open),
                );
                let center = r.rect.center() - vec2(1.5, 1.5);
                let color = if self.tool_search_open || r.has_focus() {
                    ACCENT
                } else {
                    Color32::from_gray(if r.hovered() { 245 } else { 202 })
                };
                ui.painter().circle_stroke(center, 4.6, (1.6, color));
                ui.painter().line_segment(
                    [center + vec2(3.2, 3.2), center + vec2(7., 7.)],
                    (1.8, color),
                );
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "搜索工具")
                });
                if r.on_hover_text(platform::shortcut("搜索调整工具 Ctrl+F").as_ref())
                    .clicked()
                {
                    self.tool_search_open = !self.tool_search_open;
                    if !self.tool_search_open {
                        self.tool_search.clear();
                        components::set_filter(ui.ctx(), "");
                    } else {
                        ui.ctx()
                            .memory_mut(|m| m.request_focus(egui::Id::new("tool_search")));
                    }
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                egui::ComboBox::from_id_salt("hist_channel")
                    .width(if components::reference(ui.ctx()) {
                        107.
                    } else {
                        94.
                    })
                    .selected_text(["RGB", "红色", "绿色", "蓝色"][usize::from(self.hist_channel)])
                    .show_ui(ui, |ui| {
                        for (i, n) in ["RGB", "红色", "绿色", "蓝色"].into_iter().enumerate()
                        {
                            ui.selectable_value(&mut self.hist_channel, i as u8, n);
                        }
                    });
            });
        });
        lightroom::animated_body(
            ui,
            ui.make_persistent_id("inspector-histogram-body"),
            self.histogram_open,
            |ui| self.histogram_ui(ui),
        );
        let reference = components::reference(ui.ctx());
        if reference {
            let area = ui.available_rect_before_wrap();
            ui.painter().rect_filled(
                egui::Rect::from_min_size(area.min - vec2(5., 1.), vec2(area.width() + 10., 35.)),
                0.,
                Color32::from_gray(12),
            );
            ui.add_space(4.);
        } else {
            ui.separator();
        }
        if self.adjustment_layout != AdjustmentLayout::Lightroom
            || self.inspector != Inspector::Adjust
        {
            ui.columns(3, |cols| {
                for (col, (value, name)) in cols.iter_mut().zip([
                    (Inspector::Adjust, "调整"),
                    (Inspector::Info, "信息"),
                    (Inspector::Metadata, "XMP/IPTC"),
                ]) {
                    let active = self.inspector == value;
                    let response = if reference {
                        let r = chrome::hit(col, name, vec2(col.available_width(), 30.), active);
                        let selected = motion::progress(
                            col.ctx(),
                            r.id.with("selected"),
                            active,
                            motion::Token::Selection,
                        );
                        let hover = motion::progress(
                            col.ctx(),
                            r.id.with("hover"),
                            r.hovered(),
                            motion::Token::Hover,
                        );
                        let fill = motion::color(
                            motion::color(Color32::from_gray(36), Color32::from_gray(48), hover),
                            PANEL,
                            selected,
                        );
                        col.painter().rect_filled(r.rect, 1., fill);
                        col.painter().text(
                            r.rect.center(),
                            egui::Align2::CENTER_CENTER,
                            name,
                            egui::FontId::proportional(12.),
                            if active || r.hovered() {
                                Color32::WHITE
                            } else {
                                Color32::from_gray(191)
                            },
                        );
                        if r.has_focus() {
                            col.painter().line_segment(
                                [r.rect.left_bottom(), r.rect.right_bottom()],
                                (1., ACCENT),
                            );
                        }
                        r
                    } else if components::mode(col.ctx()) == Appearance::Studio {
                        components::tab(col, &value, name, active)
                    } else {
                        col.add_sized(
                            [col.available_width(), 30.],
                            egui::Button::new(name)
                                .stroke(egui::Stroke::NONE)
                                .fill(if active {
                                    PANEL
                                } else {
                                    Color32::from_gray(36)
                                }),
                        )
                    };
                    if response.clicked() {
                        self.inspector = value;
                    }
                }
            });
        }
        if reference {
            ui.add_space(6.);
        } else {
            ui.separator();
        }
        if self.inspector == Inspector::Adjust {
            if let Some(path) = self.selected.clone() {
                let mut edit = self.edits.get(&path).copied().unwrap_or_default();
                let before = edit;
                self.edit_tools(ui, &mut edit, decode::is_raw(&path));
                if edit != before {
                    self.change_edit(ui.ctx(), edit);
                }
            }
            ui.separator();
        }
        if self.inspector == Inspector::Adjust && self.tool_search_open {
            ui.horizontal(|ui| {
                let id = egui::Id::new("tool_search");
                let search = ui.add(
                    egui::TextEdit::singleline(&mut self.tool_search)
                        .id(id)
                        .hint_text(platform::shortcut("搜索调整工具 · Ctrl+F").as_ref())
                        .desired_width((ui.available_width() - 27.).max(60.)),
                );
                if std::mem::take(&mut self.focus_tool_search) {
                    search.request_focus();
                }
                if (search.has_focus() || search.lost_focus())
                    && ui.input(|i| i.key_pressed(Key::Escape))
                {
                    self.tool_search.clear();
                    self.tool_search_open = false;
                    search.surrender_focus();
                }
                ui.input(|i| {
                    for a in
                        i.accesskit_action_requests(search.id, egui::accesskit::Action::SetValue)
                    {
                        if let Some(egui::accesskit::ActionData::Value(value)) = &a.data {
                            self.tool_search = value.to_string();
                        }
                    }
                });
                search.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "搜索调整工具")
                });
                if ui
                    .add(egui::Button::new("×").frame(false))
                    .on_hover_text("清除并显示全部工具")
                    .clicked()
                {
                    self.tool_search.clear();
                }
            });
            if self.tool_search.trim().is_empty() || ui.ctx().content_rect().height() >= 620. {
                ui.horizontal_wrapped(|ui| {
                    for (label, filter) in [
                        ("全部", ""),
                        ("曝光", "曝光"),
                        ("白平衡", "白平衡"),
                        ("曲线", "曲线"),
                        ("裁剪", "裁剪"),
                    ] {
                        if ui
                            .selectable_label(self.tool_search == filter, label)
                            .on_hover_text("仅显示相关工具；可随时恢复全部")
                            .clicked()
                        {
                            self.tool_search = filter.into();
                        }
                    }
                });
            }
            components::set_filter(ui.ctx(), &self.tool_search);
            if !self.tool_search.trim().is_empty() {
                let n = Module::ALL
                    .iter()
                    .filter(|m| m.matches(&self.tool_search))
                    .count();
                ui.weak(if n == 0 {
                    "无匹配工具，试试色温、曝光、裁剪。".into()
                } else {
                    if ui.ctx().content_rect().height() < 620. {
                        format!("{n} 组匹配")
                    } else {
                        format!("找到 {n} 组调整；清除搜索显示全部。")
                    }
                });
            }
            ui.separator();
        } else {
            components::set_filter(ui.ctx(), "");
        }
        ui.spacing_mut().scroll.floating = false;
        ui.spacing_mut().scroll.bar_width = if components::studio(ui.ctx()) {
            5.
        } else if components::modern(ui.ctx()) {
            9.
        } else {
            13.
        };
        ui.spacing_mut().scroll.bar_outer_margin = 0.;
        ui.spacing_mut().scroll.foreground_color = false;
        ui.spacing_mut().indent = 10.;
        let searching = components::filtering(ui.ctx());
        let mut scroll = egui::ScrollArea::vertical().id_salt((
            "inspector_scroll",
            &self.inspector,
            self.selected.is_none(),
            searching,
        ));
        if searching && self.last_tool_query != self.tool_search {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        if !whole_panel_scroll {
            self.last_tool_query.clone_from(&self.tool_search);
        }
        let footer = !whole_panel_scroll
            && self.inspector == Inspector::Adjust
            && self.selected.is_some()
            && ui.available_height() > 88.;
        if footer {
            scroll = scroll
                .max_height(ui.available_height() - 29.)
                .auto_shrink([false, false]);
        }
        let mut body = |ui: &mut Ui| {
            let page = motion::reveal(
                ui.ctx(),
                ui.make_persistent_id("inspector-page-motion"),
                egui::Id::new(&self.inspector),
                motion::Token::Page,
            );
            ui.multiply_opacity(0.72 + 0.28 * page);
            match self.inspector {
                Inspector::Adjust if searching => {
                    // Auto-expanded search matches must not change the regular panel's groups.
                    ui.push_id("filtered-tools", |ui| self.adjustment(ui));
                }
                Inspector::Adjust => self.adjustment(ui),
                Inspector::Info => {
                    self.photo_information(ui);
                }
                Inspector::Metadata => {
                    ui.strong("独立评级和标签");
                    if let Some(p) = &self.selected {
                        let e = self.edits.get(p).copied().unwrap_or_default();
                        self.inspector_review(ui, e);
                    }
                    if let Some(p) = self.selected.clone() {
                        self.xmp_editors
                            .entry(p.clone())
                            .or_insert_with(|| utility::XmpEditor::new(&p))
                            .ui(ui, &mut self.utility.presets);
                    }
                    ui.weak("尼康嵌入 XMP/IPTC、全部扩展字段及双向互通仍未实现。");
                }
            }
        };
        if whole_panel_scroll {
            body(ui);
        } else {
            scroll.show(ui, body);
        }
        if footer {
            self.develop_footer(ui);
        }
    }
    fn photo_information(&self, ui: &mut Ui) {
        let Some(path) = &self.selected else {
            ui.weak("未选择照片");
            return;
        };
        ui.strong(name(path));
        if let Some(Some(bytes)) =
            inspector_probe(ui.ctx(), egui::Id::new("info-size"), path, |p| {
                std::fs::metadata(p).ok().map(|m| m.len())
            })
        {
            ui.weak(format!("{:.2} MB", bytes as f64 / 1048576.));
        }
        if let Some(m) = &self.meta {
            egui::Grid::new("info_grid")
                .num_columns(2)
                .striped(true)
                .show(ui, |ui| {
                    for (k, v) in [
                        ("拍摄日期", shooting::timestamp(m)),
                        ("图像尺寸", shooting::image_size(m)),
                        ("照相机", m.model.clone()),
                        ("镜头", m.lens.clone()),
                        (
                            "焦距",
                            m.focal.map(|v| format!("{v:.1} mm")).unwrap_or_default(),
                        ),
                        (
                            "感光度",
                            m.iso.map(|v| format!("ISO {v}")).unwrap_or_default(),
                        ),
                        (
                            "光圈",
                            m.aperture.map(|v| format!("f/{v:.1}")).unwrap_or_default(),
                        ),
                        ("快门", shooting::shutter(m)),
                        ("拍摄曝光补偿", shooting::bias(m)),
                        ("拍摄白平衡", shooting::white_balance(m)),
                        ("拍摄优化校准（尼康）", shooting::picture_control(m)),
                    ] {
                        if v.is_empty() {
                            continue;
                        }
                        ui.weak(k);
                        ui.label(v);
                        ui.end_row();
                    }
                });
            if let Some(f) = m.focus {
                ui.separator();
                ui.label(format!(
                    "对焦区域  {}, {} · {} × {}",
                    f.center[0], f.center[1], f.size[0], f.size[1]
                ));
            }
        } else {
            ui.weak("没有可识别的拍摄信息");
        }
        ui.collapsing("GPS 拍摄位置（仅本机）", |ui| {
            let Some(result) = inspector_probe(ui.ctx(), egui::Id::new("info-gps"), path, |p| {
                nefkon_core::photo::read_gps(p).ok().flatten()
            }) else {
                ui.spinner();
                return;
            };
            if let Some(g) = result {
                ui.label(format!("纬度：{:.6}°", g.latitude));
                ui.label(format!("经度：{:.6}°", g.longitude));
                if let Some(h) = g.altitude_m {
                    ui.label(format!("海拔：{h:.1} m"));
                }
                ui.weak("仅从所选文件本地读取；不联网、不复制到普通导出。");
            } else {
                ui.weak("无可读取的标准 GPS 位置");
            }
        });
    }
    fn adjustment(&mut self, ui: &mut Ui) {
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                egui::Id::new("lr-adjustment-style"),
                self.adjustment_layout == AdjustmentLayout::Lightroom,
            )
        });
        if self.selected.is_some() {
            self.adjustment_controls(ui, self.selected.clone());
        } else if components::reference(ui.ctx()) {
            // Keep the empty inspector independent of the user's open groups and scroll state.
            ui.push_id("empty-inspector", |ui| {
                ui.add_enabled_ui(false, |ui| self.adjustment_controls(ui, None));
            });
        } else {
            ui.weak("请选择照片");
        }
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new("lr-adjustment-style"), false));
    }

    fn edit_manager(&mut self, ui: &mut Ui, edit: &mut Edits, empty: bool) {
        ui.horizontal(|ui| {
            if components::studio(ui.ctx()) {
                studio::flat_controls(ui);
            } else {
                ui.visuals_mut().widgets.inactive.bg_fill = Color32::from_gray(66);
                ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::from_gray(66);
            }
            egui::ComboBox::from_id_salt("adjust_manager")
                .width((ui.available_width() - 31.).clamp(80., 209.))
                .selected_text(if empty {
                    "原始值"
                } else if edit.bypass {
                    "调整前"
                } else {
                    "当前"
                })
                .show_ui(ui, |ui| {
                    if ui.button("保留当前").clicked() {
                        edit.bypass = false;
                        ui.close();
                    }
                    if ui.button("查看调整前（不丢弃）").clicked() {
                        edit.bypass = true;
                        ui.close();
                    }
                    if ui.button("恢复原始独立值").clicked() {
                        *edit = Edits {
                            rating: edit.rating,
                            label: edit.label,
                            protected: edit.protected,
                            ..Default::default()
                        };
                        ui.close();
                    }
                });
            let mut apply = !empty && !edit.bypass;
            if nx_check(ui, &mut apply, "启用当前调整")
                .on_hover_text("启用 / 隐藏当前独立调整（不删除设置）")
                .changed()
            {
                edit.bypass = !apply;
            }
        });
    }
    fn edit_tools(&mut self, ui: &mut Ui, edit: &mut Edits, raw: bool) {
        ui.horizontal(|ui| {
            if components::studio(ui.ctx()) {
                studio::flat_controls(ui);
            }
            ui.spacing_mut().item_spacing.x = 1.;
            if self.adjustment_layout == AdjustmentLayout::Lightroom {
                let enabled = !raw || !self.embedded;
                for (icon, label, tool) in [
                    (EditIcon::Crop, "裁剪工具", CanvasTool::Crop),
                    (EditIcon::Retouch, "独立克隆润饰", CanvasTool::Retouch),
                    (EditIcon::Mask, "蒙版", CanvasTool::Mask),
                ] {
                    if edit_icon(ui, icon, label, enabled, self.canvas_tool == tool) {
                        self.toggle_canvas_tool(tool);
                    }
                }
            } else {
                if edit_icon(
                    ui,
                    EditIcon::Gray,
                    "灰点",
                    !raw || !self.embedded,
                    self.canvas_tool == CanvasTool::Gray,
                ) {
                    self.toggle_canvas_tool(CanvasTool::Gray);
                }
                if edit_icon(
                    ui,
                    EditIcon::Retouch,
                    "独立克隆润饰",
                    !raw || !self.embedded,
                    self.canvas_tool == CanvasTool::Retouch,
                ) {
                    self.toggle_canvas_tool(CanvasTool::Retouch);
                }
                if edit_icon(
                    ui,
                    EditIcon::Local,
                    "独立控制点",
                    !raw || !self.embedded,
                    self.canvas_tool == CanvasTool::Local,
                ) {
                    self.toggle_canvas_tool(CanvasTool::Local);
                }
                if edit_icon(
                    ui,
                    EditIcon::Mask,
                    "蒙版",
                    !raw || !self.embedded,
                    self.canvas_tool == CanvasTool::Mask,
                ) {
                    self.toggle_canvas_tool(CanvasTool::Mask);
                }
                if edit_icon(
                    ui,
                    EditIcon::Crop,
                    "裁剪工具",
                    !raw || !self.embedded,
                    self.canvas_tool == CanvasTool::Crop,
                ) {
                    self.toggle_canvas_tool(CanvasTool::Crop);
                }
                if edit_icon(ui, EditIcon::Rotate, "旋转", !raw || !self.embedded, false) {
                    edit.rotate(1);
                }
                if !components::reference(ui.ctx())
                    && edit_icon(ui, EditIcon::Grid, "矫正网格", true, self.show_grid)
                {
                    self.show_grid = !self.show_grid;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.menu_button("⚙", |ui| {
                    motion::popup_entry(ui);
                    // Popup contents must not inherit the remaining workspace width.
                    ui.set_width((ui.ctx().content_rect().width() - 24.).clamp(112., 240.));
                    self.edit_manager(ui, edit, false);
                    if self.adjustment_layout == AdjustmentLayout::Lightroom {
                        ui.separator();
                        if ui.button("照片信息").clicked() {
                            self.inspector = Inspector::Info;
                            ui.close();
                        }
                        if ui.button("XMP/IPTC").clicked() {
                            self.inspector = Inspector::Metadata;
                            ui.close();
                        }
                        if ui.button("打开设置…").clicked() {
                            self.open_settings(ui.ctx());
                            ui.close();
                        }
                    }
                    ui.separator();
                    if components::studio(ui.ctx()) {
                        ui.add_enabled(false, egui::Checkbox::new(&mut false, "使用 HDR 进行调整"))
                            .on_disabled_hover_text("当前版本尚不支持 HDR 调整");
                    }
                    if components::reference(ui.ctx()) {
                        ui.checkbox(&mut self.show_grid, "矫正网格");
                        ui.checkbox(&mut self.tool_search_open, "搜索工具");
                    }
                    if self.meta.as_ref().is_some_and(|m| m.focus.is_some()) {
                        ui.checkbox(&mut self.show_focus, "显示相机记录的对焦区域");
                    }
                    if !self.monitors.open(monitors::Role::Inspector)
                        && ui.button("折叠调整区域").clicked()
                    {
                        self.show_inspector = false;
                        if self.floating_panel == Some(FloatingPanel::Inspector) {
                            self.floating_panel = None;
                        }
                        ui.close();
                    }
                });
            });
        });
    }
    fn ai_progress_ui(&self, ui: &mut Ui) {
        use nefkon_core::engine::AiProgress;
        let progress = self
            .ai_progress
            .map(|(_, p)| p)
            .unwrap_or(AiProgress::Preparing);
        let phase = match progress {
            AiProgress::Preparing => 0,
            AiProgress::Inference { .. } => 1,
            AiProgress::Finishing => 2,
            AiProgress::Cached => 3,
        };
        let amount = motion::reveal(
            ui.ctx(),
            ui.id().with("ai-phase"),
            egui::Id::new(phase),
            motion::Token::Popup,
        );
        ui.scope(|ui| {
            ui.multiply_opacity(0.75 + 0.25 * amount);
            match progress {
                AiProgress::Inference {
                    done,
                    total: Some(total),
                } if total > 0 => {
                    let fraction = (done as f32 / total as f32).clamp(0., 1.);
                    ui.add(egui::ProgressBar::new(fraction).text(format!(
                        "{} / {} 区块 · {:.0}%",
                        done,
                        total,
                        fraction * 100.
                    )));
                }
                stage => {
                    let label = match stage {
                        AiProgress::Preparing => "准备 RAW 和模型",
                        AiProgress::Inference { .. } => "正在处理整张照片",
                        AiProgress::Finishing => "正在生成完整照片",
                        AiProgress::Cached => "正在从缓存生成预览",
                    };
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(14.));
                        ui.label(label);
                    });
                }
            }
        });
    }
    fn ai_denoise_controls(&mut self, ui: &mut Ui, edit: &mut Edits, raw: bool, empty: bool) {
        if !raw {
            return;
        }
        #[cfg(test)]
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new("ai-amount-visible"), false));
        let eligible = !empty
            && !self.embedded
            && !edit.bypass
            && !self.mode.requires_specific_engine()
            && self.preview_state == PreviewState::Ready
            && self.canvas.is_some();
        let busy = self.ai_initial_busy();
        let ready = edit.ai_denoise > 0
            && self.shown_edits.ai_denoise > 0
            && self.shown_edits.ai_model == edit.ai_model
            && self.canvas.is_some();
        let label = if self.adjustment_layout == AdjustmentLayout::Lightroom {
            "去杂色"
        } else {
            "AI 去杂色"
        };
        if busy {
            ui.horizontal(|ui| {
                let checkbox = ui.add_enabled(false, egui::Checkbox::new(&mut true, label));
                checkbox.widget_info(|| {
                    egui::WidgetInfo::selected(egui::WidgetType::Checkbox, false, true, "AI 去杂色")
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let cancel = ui.button("取消");
                    #[cfg(test)]
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(egui::Id::new("ai-cancel-rect"), cancel.rect));
                    if cancel.clicked() {
                        self.cancel_ai(ui.ctx());
                    }
                });
            });
            self.ai_progress_ui(ui);
            return;
        }
        if let Some((path, target, error)) = self.ai_error.clone()
            && self.selected.as_ref() == Some(&path)
        {
            let can_retry = !empty
                && !self.embedded
                && !edit.bypass
                && !self.mode.requires_specific_engine()
                && path.is_file();
            let mut recover = false;
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(ACCENT, ai_error_summary(&error))
                    .on_hover_text(error);
                let retry = ui.add_enabled(can_retry, egui::Button::new("重试"));
                #[cfg(test)]
                ui.ctx()
                    .data_mut(|d| d.insert_temp(egui::Id::new("ai-retry-rect"), retry.rect));
                if retry.clicked() {
                    self.begin_ai(ui.ctx(), *edit, ai_retry_target(*edit, target));
                    recover = true;
                }
                if edit.ai_denoise > 0 {
                    let off = ui.button("关闭");
                    #[cfg(test)]
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(egui::Id::new("ai-failed-off-rect"), off.rect));
                    if off.clicked() {
                        edit.ai_last_amount = edit.ai_denoise;
                        edit.ai_denoise = 0;
                        self.ai_error = None;
                        recover = true;
                    }
                }
            });
            if recover {
                return;
            }
        }
        ui.add_enabled_ui(eligible, |ui| {
            let mut checked = ready;
            let checkbox = ui.checkbox(&mut checked, label);
            #[cfg(test)]
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::new("ai-check-rect"), checkbox.rect));
            checkbox.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::Checkbox,
                    ui.is_enabled(),
                    checked,
                    "AI 去杂色",
                )
            });
            if checkbox.changed() {
                if checked {
                    let mut target = *edit;
                    if target.ai_last_amount == 0 {
                        target.ai_last_amount = 50;
                        target.ai_detail = 15;
                    }
                    target.ai_denoise = target.ai_last_amount.max(1);
                    target.raw_denoise = 0;
                    self.begin_ai(ui.ctx(), *edit, target);
                } else if edit.ai_denoise > 0 {
                    edit.ai_last_amount = edit.ai_denoise;
                    edit.ai_denoise = 0;
                    self.ai_error = None;
                    // Do not render a bounded Amount slider in this same frame: 0 is off.
                    return;
                }
            }
            if self.ai_pending.is_some() {
                return;
            }
            if ready && edit.ai_denoise > 0 {
                #[cfg(test)]
                ui.ctx()
                    .data_mut(|d| d.insert_temp(egui::Id::new("ai-amount-visible"), true));
                if self.adjustment_layout == AdjustmentLayout::Workshop {
                    self.ai_loupe_button(ui);
                }
                let transition = motion::reveal(
                    ui.ctx(),
                    ui.id().with("ai-ready-controls"),
                    egui::Id::new((&self.selected, edit.ai_model)),
                    motion::Token::Page,
                );
                let mut amount = edit.ai_denoise as f32;
                ui.scope(|ui| {
                    ui.multiply_opacity(0.72 + 0.28 * transition);
                    nx_slider(ui, "强度", "AI 去杂色强度", &mut amount, 1., 100., 1., 1.);
                });
                let amount = amount.round() as u8;
                if amount != edit.ai_denoise {
                    edit.ai_denoise = amount;
                    edit.ai_last_amount = amount;
                }
            }
            egui::CollapsingHeader::new("去杂色选项")
                .id_salt("ai-advanced")
                .default_open(false)
                .show(ui, |ui| {
                    let names = ["RawNIND · 推荐", "Greycard · 均衡", "Nonlocal · 高画质"];
                    let mut model = edit.ai_model;
                    ui.horizontal(|ui| {
                        ui.label("模型");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            egui::ComboBox::from_id_salt("ai-model")
                                .width({
                                    let width = ui.available_width();
                                    if width.is_nan() {
                                        155.
                                    } else {
                                        width.clamp(80., 155.)
                                    }
                                })
                                .selected_text(names[model.min(2) as usize])
                                .show_ui(ui, |ui| {
                                    for (i, name) in names.into_iter().enumerate() {
                                        ui.selectable_value(&mut model, i as u8, name);
                                    }
                                });
                        });
                    });
                    if model != edit.ai_model {
                        if ready && edit.ai_denoise > 0 {
                            let mut target = *edit;
                            target.ai_model = model;
                            self.begin_ai(ui.ctx(), *edit, target);
                        } else {
                            edit.ai_model = model;
                        }
                    }
                    if ready && edit.ai_denoise > 0 && self.ai_pending.is_none() {
                        let mut detail = edit.ai_detail as f32;
                        nx_slider(ui, "保留纹理", "纹理", &mut detail, 0., 100., 1., 1.);
                        edit.ai_detail = detail.round() as u8;
                    }
                });
        });
        ui.separator();
    }
    fn adjustment_controls(&mut self, ui: &mut Ui, selection: Option<PathBuf>) {
        startup_trace("adjustments enter");
        let empty = selection.is_none();
        let raw = selection.as_deref().is_none_or(decode::is_raw);
        let mut edit = selection
            .as_ref()
            .map(|p| *self.edits.entry(p.clone()).or_default())
            .unwrap_or_default();
        let before = edit;
        if self.canvas_tool != CanvasTool::None {
            ui.horizontal_wrapped(|ui| {
                let hint = match self.canvas_tool {
                    CanvasTool::Gray => "灰点：点击画面中的中间亮度中性点",
                    CanvasTool::Retouch if self.patch_source.is_some() => "克隆：点击目标区域",
                    CanvasTool::Retouch => "克隆：点击来源或选择 / 拖动端点；Shift 点击新建来源",
                    CanvasTool::Local => "控制点：点击添加或选择，拖动位置后松手应用",
                    CanvasTool::Crop => "裁剪：在图像上拖出矩形",
                    CanvasTool::Mask => "蒙版：选择或绘制局部选区",
                    CanvasTool::None => "",
                };
                ui.colored_label(ACCENT, hint);
                if ui.small_button("结束工具 (Esc)").clicked() {
                    self.finish_canvas_tool();
                }
            });
        }
        if self.canvas_tool == CanvasTool::Mask && !empty {
            self.detail_hidden();
            let prior_preview = self.masks_ui.request(&edit);
            let mask_allowed = (!raw || (!self.embedded && self.mode != Mode::AlternateRequired))
                && !self.ai_initial_busy();
            ui.add_enabled_ui(mask_allowed, |ui| {
                self.masks_ui.panel(
                    ui,
                    &mut edit,
                    &mut self.status,
                    selection.as_deref(),
                    self.mode,
                    &self.engines,
                )
            });
            if raw && self.mode == Mode::AlternateRequired {
                ui.weak("纯外部显影模式不执行独立蒙版；切换自动或独立显影后编辑。");
            }
            let next_preview = self.masks_ui.request(&edit);
            if edit != before {
                mask_ui::State::activate(&mut edit);
                if edit.validate().is_ok() {
                    self.change_edit_gesture(
                        ui.ctx(),
                        edit,
                        ui.input(|i| i.pointer.primary_down()),
                    );
                } else {
                    self.status = "蒙版参数无效，请保留不同的渐变端点".into();
                }
            } else if prior_preview != next_preview {
                self.request();
            }
            return;
        }
        let searching = components::filtering(ui.ctx());
        let lr = self.adjustment_layout == AdjustmentLayout::Lightroom;
        let compact = !searching && lr;
        let inline_basic = compact;
        if !searching && !lr {
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 46.).max(80.) * 0.49;
                if studio::tab(
                    ui,
                    "常用",
                    "常用编辑工具",
                    !self.advanced_tools,
                    width,
                    Some(studio::Icon::Options),
                )
                .clicked()
                {
                    self.advanced_tools = false;
                }
                if studio::tab(
                    ui,
                    "全部工具",
                    "全部编辑工具",
                    self.advanced_tools,
                    width,
                    Some(studio::Icon::Mode(ViewMode::Grid)),
                )
                .clicked()
                {
                    self.advanced_tools = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.menu_button("...", |ui| {
                        motion::popup_entry(ui);
                        ui.strong("工具推荐");
                        if let Err(e) = self.tool_habits.controls(
                            ui,
                            &self.tool_order,
                            self.preference_path.as_deref(),
                        ) {
                            self.status = format!("工具推荐保存失败：{e}");
                        }
                        ui.separator();
                        if ui.button("工具管理").clicked() {
                            self.advanced_tools = true;
                            ui.close();
                        }
                    });
                });
            });
        }
        self.quick_treatments(ui, &mut edit, raw, empty);
        if raw && self.ai_initial_busy() && !components::visible(ui, Module::Detail) {
            self.ai_denoise_controls(ui, &mut edit, raw, empty);
        }
        let native_available = raw
            && !empty
            && self.engines.alternate_id() == Some("local RGB16 worker")
            && matches!(self.mode, Mode::Auto | Mode::AlternateRequired);
        let native_present =
            raw && !empty && (native_available || nefkon_core::native_raw::active(&edit));
        let native_view = self.native_capability_reader.refresh(
            ui.ctx(),
            &self.engines,
            selection.as_deref(),
            &edit,
            native_available,
        );
        let native_quick = native_present && !searching;
        if raw && !empty && (!searching || native_present) {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .link(actual_raw_caption(
                        self.preview_state,
                        self.shown_source.as_ref(),
                    ))
                    .on_hover_text("打开显影引擎与可选 SDK 设置")
                    .clicked()
                {
                    self.open_engine_settings(ui.ctx());
                }
                #[cfg(any(windows, target_os = "macos"))]
                if !native_present && !lr && ui.small_button("接入 SDK…").clicked() {
                    self.open_engine_settings(ui.ctx());
                }
                if edit.effective().ai_denoise > 0
                    || edit.effective().raw_denoise > 0
                    || edit.effective().camera_fit.is_some()
                {
                    ui.weak("独立传感器处理");
                }
                if native_present && let Some(message) = native_view.message() {
                    ui.weak(message);
                    if native_available
                        && message == "当前参数能力不可用"
                        && ui.small_button("重试").clicked()
                    {
                        self.native_capability_reader.retry();
                    }
                }
            });
        }
        if native_quick && !lr {
            let before = edit;
            ui.add_enabled_ui(
                !self.embedded && !self.ai_initial_busy() && !edit.bypass,
                |ui| {
                    section(ui, Module::Exposure, |ui| {
                        exposure_slider(ui, "曝光补偿 (EV)", &mut edit, raw)
                    });
                    section(ui, Module::WhiteBalance, |ui| {
                        native_controls::wb(ui, &mut edit, &native_view)
                    });
                },
            );
            if let Err(e) = self.tool_habits.record(
                tool_order::Block::Basic,
                &before,
                &edit,
                self.preference_path.as_deref(),
            ) {
                self.status = format!("工具推荐保存失败：{e}");
            }
        }
        if native_quick && !lr {
            let before = edit;
            ui.add_enabled_ui(
                !self.embedded && !self.ai_initial_busy() && !edit.bypass,
                |ui| {
                    section(ui, Module::Picture, |ui| {
                        native_controls::picture(ui, &mut edit, &native_view, false, true)
                    });
                },
            );
            if let Err(e) = self.tool_habits.record(
                tool_order::Block::Picture,
                &before,
                &edit,
                self.preference_path.as_deref(),
            ) {
                self.status = format!("工具推荐保存失败：{e}");
            }
        }
        if self.advanced_tools && !searching && !lr {
            egui::CollapsingHeader::new("工具管理与调色参考")
                .default_open(false)
                .show(ui, |ui| {
                    if !empty {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("设为调色样片").clicked() {
                                self.pin_grade();
                            }
                            if ui.button("批量调色…").clicked() {
                                self.open_grade();
                            }
                        });
                    }
                    self.tool_sorter(ui, inline_basic);
                    if let Err(e) = self.tool_habits.controls(
                        ui,
                        &self.tool_order,
                        self.preference_path.as_deref(),
                    ) {
                        self.status = format!("工具推荐保存失败：{e}");
                    }
                    if !components::studio(ui.ctx()) {
                        ui.add_enabled(false, egui::Checkbox::new(&mut false, "HDR 编辑"))
                            .on_disabled_hover_text("当前版本未支持 HDR 编辑");
                    }
                });
        }
        if searching && ui.ctx().content_rect().height() >= 620. {
            ui.weak("匹配的调整工具");
        }
        let mut detail_visible = false;
        ui.scope(|ui| {
            let transition = motion::reveal(ui.ctx(),ui.make_persistent_id("edit-tool-page"),egui::Id::new((self.advanced_tools, searching, self.adjustment_layout)),motion::Token::Page); ui.multiply_opacity(0.86 + 0.14 * transition);
            let old = self.mode;
            ui.add_enabled_ui(!raw || !self.embedded, |ui| {
for block in if lr { tool_order::lightroom_order(&self.tool_order) } else if self.sorting_tools {self.tool_order.clone()}else{self.tool_habits.order(&self.tool_order,inline_basic)}{
if !lr && !self.advanced_tools && !searching && !matches!(block,tool_order::Block::Basic|tool_order::Block::Detail|tool_order::Block::Crop|tool_order::Block::Lens) && !( !inline_basic && matches!(block,tool_order::Block::Picture|tool_order::Block::Color)) && !self.tool_habits.is_recommended(block) && !(block == tool_order::Block::Local && matches!(self.canvas_tool,CanvasTool::Local|CanvasTool::Retouch)){continue;}
let before_block=edit;
ui.push_id(block,|ui| {
    if block == tool_order::Block::Detail && components::visible(ui,Module::Detail) {
        let busy = self.ai_initial_busy();
        let has_ai_error = self.ai_error.as_ref().is_some_and(|(p,_,_)| selection.as_ref()==Some(p));
        lightroom::group_open(ui,compact,Module::Detail,if compact {"细节"} else {"调整细节 / 降噪与锐化"}, busy || has_ai_error, |ui| {
            detail_visible = true;
            self.detail_preview(ui);
            if raw {
                self.ai_denoise_controls(ui,&mut edit,raw,empty);
            }
            ui.add_enabled_ui(!busy, |ui| {
                if native_present { native_controls::details(ui,&mut edit,&native_view); }
                egui::CollapsingHeader::new("手动降噪与锐化")
                    .default_open(!raw || edit.raw_denoise>0 || edit.denoise!=0. || edit.sharpness!=0.)
                    .show(ui,|ui|{
                    if raw {
                        let mut strength=edit.raw_denoise as f32;
                        ui.add_enabled_ui(!self.mode.requires_specific_engine(),|ui|{nx_slider(ui,"RAW 降噪","RAW 降噪",&mut strength,0.,100.,1.,1.);});
                        if strength.round() as u8!=edit.raw_denoise{edit.raw_denoise=strength.round() as u8;if edit.raw_denoise>0{if edit.ai_denoise>0{edit.ai_last_amount=edit.ai_denoise;}edit.ai_denoise=0;}}
                    }
                    nx_slider(ui,"亮度降噪","降噪",&mut edit.denoise,0.,100.,100.,1.);
                    nx_slider(ui,"锐化","细节锐化",&mut edit.sharpness,-100.,100.,100.,1.);
                    if !lr {nx_slider(ui,"清晰度","细节清晰度",&mut edit.clarity,-100.,100.,100.,1.);}
                    });
                // Granular grain controls retain their existing independent algorithm.
                if !lr {
                    egui::CollapsingHeader::new("颗粒效果").default_open(edit.grain != 0.).show(ui,|ui|{
                        nx_slider(ui,"颗粒","独立颗粒",&mut edit.grain,0.,100.,100.,1.);
                        if ui.button("重新生成独立颗粒").clicked() {edit.grain_seed=edit.grain_seed.wrapping_add(1);}
                    });
                }
            });
        });
    } else {
        ui.add_enabled_ui(!self.ai_initial_busy(),|ui| match block {
tool_order::Block::Basic=>{
                if compact {
                    lightroom::header(ui,"基本",&mut self.basic_open);
                } else if !searching {
                    chrome::heading(ui,"基本编辑板块",&mut self.basic_open,21.);
                }
                if inline_basic {lightroom::animated_body(ui,ui.make_persistent_id("basic-body"),self.basic_open,|ui|{
                    if native_quick {
                        egui::CollapsingHeader::new("原厂基础调整").default_open(true).show(ui,|ui|{
                            ui.add_enabled_ui(!edit.bypass, |ui|{
                                exposure_slider(ui,"曝光度",&mut edit,raw);
                                native_controls::wb(ui,&mut edit,&native_view);
                                native_controls::picture(ui,&mut edit,&native_view,false,true);
                            });
                        });
                    }
                    self.basic_sliders(ui,&mut edit,native_quick,raw);
                });}
                if !inline_basic { lightroom::animated_body(ui,ui.make_persistent_id("basic-body"),self.basic_open||searching,|ui|{
                // Keep the primary tonal adjustment above the longer white-balance
                // disclosure, without changing the native shortcut or Lightroom order.
                if !native_quick { section(ui, Module::Exposure, |ui| {
                    if components::reference(ui.ctx()) {
                        let id=ui.make_persistent_id("reference-exposure");
                        let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(),id,true);
                        if searching {state.set_open(true);}
                        let mut clicked = false;
                        let mut header = state.show_header(ui, |ui|{
                                clicked = ui.add(egui::Button::new(RichText::new(if raw {"RAW 曝光补偿"} else {"后期曝光"}).strong()).frame(false)).clicked();
                                let (tag,_) = ui.allocate_exact_size(vec2(32.,14.),egui::Sense::hover());
                                chrome::format_badge(ui.painter(), tag.min, if raw {"RAW"} else {"RGB"});
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|group_switch(ui,&mut edit,4,if raw {"启用曝光补偿"}else{"启用后期曝光"}));
                            });
                        if clicked {header.toggle();}
                        header.body(|ui|{
                                if raw { egui::ComboBox::from_id_salt("exposure-value-source")
                                    .selected_text(if empty { "" } else if edit.ev.abs()<0.005 {"原始值"} else {"当前值"})
                                    .width((ui.available_width()-4.).max(46.))
                                    .show_ui(ui,|ui|{
                                        if ui.selectable_label(edit.ev.abs()<0.005,"原始值").on_hover_text("恢复本地配方的曝光补偿为 0.00 EV").clicked(){edit.ev=0.;edit.disabled_groups &= !4;}
                                        if edit.ev.abs()>=0.005 { ui.label(format!("当前值 {:+.2} EV",edit.ev)); }
                                    }); }
                                exposure_slider(ui, "", &mut edit, raw);
                            });
                        return;
                    }
                    if components::studio(ui.ctx()){
                        // Very narrow inspectors retain the familiar two-line group
                        // heading rather than squeezing the label or keyboard targets.
                        if ui.available_width()<205. {
                            ui.horizontal(|ui|{
                                ui.strong(if raw {"RAW 曝光补偿"} else {"后期曝光"});
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|group_switch(ui,&mut edit,4,if raw {"启用曝光补偿"}else{"启用后期曝光"}));
                            });
                            exposure_slider(ui,"EV",&mut edit,raw);
                            return;
                        }
                        let prior=edit.ev;
                        let p=input_edit::ExposurePresentation::for_raw(raw);
                        let mut active=ui.is_enabled() && edit.disabled_groups & 4 == 0;
                        let was_active=active;
                        components::studio_slider_with_leading(
                            ui, if raw {"曝光"} else {p.label}, p.key, &mut edit.ev,
                            -p.range,p.range,p.factor,p.step,
                            |ui| { let _ = nx_check(ui,&mut active,if raw {"启用曝光补偿"}else{"启用后期曝光"}); },
                        );
                        if edit.ev!=prior || (active && !was_active) {edit.disabled_groups &= !4;}
                        else if !active && was_active {edit.disabled_groups |= 4;}
                        return;
                    }
                    ui.horizontal(|ui| {
                        ui.strong(if raw {"RAW 曝光补偿"} else {"后期曝光"});
                        group_switch(ui, &mut edit, 4, if raw {"启用曝光补偿"}else{"启用后期曝光"});
                        ui.colored_label(ACCENT, if raw {format!("{:+.2} EV", edit.ev)} else {format!("{:+.1}", edit.ev*20.)});
                        if ui.small_button("重置").clicked() {
                            edit.ev = 0.;
                            edit.disabled_groups &= !4;
                        }
                    });
                    exposure_slider(ui, "曝光补偿 (EV)", &mut edit, raw);
                }); }
                if native_present && !native_quick {
                    section(ui,Module::WhiteBalance,|ui|native_controls::wb(ui,&mut edit,&native_view));
                }
                if !native_quick || self.advanced_tools || edit.warmth!=0. || edit.tint!=0. || edit.wb_preset!=0 || edit.wb_kelvin!=0 {
                section(ui, Module::WhiteBalance, |ui| {
                    let mut clicked = false;
                    let mut state=egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(),ui.make_persistent_id("nx_wb"),!self.advanced_tools||empty);
                    if components::filtering(ui.ctx()){state.set_open(true);}
                    let mut header=state.show_header(ui, |ui| {
                            clicked = ui.add(egui::Button::new(if !raw {"后期白平衡"}else if native_present {"独立 RGB 白平衡"}else{"白平衡"}).frame(false)).clicked();
                            if components::reference(ui.ctx()) {
                                let (tag,_) = ui.allocate_exact_size(vec2(32.,14.),egui::Sense::hover());
                                chrome::format_badge(ui.painter(), tag.min, if raw {"RAW"} else {"RGB"});
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| group_switch(ui, &mut edit, 2, "启用白平衡"),
                            );
                        });
                    if clicked {
                        header.toggle();
                    }
                    header.body(|ui| {
                        if raw {
                            self.white_balance_preset(ui,&mut edit,empty);
                            Self::kelvin(ui,&mut edit);
                        } else if edit.wb_preset != 0 || edit.wb_kelvin != 0 {
                            ui.weak("保留旧白平衡调整；可重设。");
                        }
                        if ui.small_button("设定灰点").on_hover_text("从照片取中性灰点；独立RGB白平衡以5500K为参考").clicked() {
                            self.activate_canvas_tool(CanvasTool::Gray);
                        }
                        nx_slider(
                            ui,
                            "色温（冷 / 暖）",
                            "冷 / 暖",
                            &mut edit.warmth,
                            -100.,
                            100.,
                            100.,
                            1.,
                        );
                        nx_slider(
                            ui,
                            "调色（绿 / 品红）",
                            "绿 / 品红",
                            &mut edit.tint,
                            -100.,
                            100.,
                            100.,
                            1.,
                        );
                        if ui.small_button("重设白平衡").clicked() {
                            edit.warmth = 0.;
                            edit.tint = 0.;edit.wb_preset=0;edit.wb_kelvin=0;
                        }
                    });
                });
                }
                }); }
},
tool_order::Block::Picture=>{
                if native_present {
                    section(ui,Module::Picture,|ui|native_controls::picture(ui,&mut edit,&native_view,true,!native_quick));
                }
                if !(native_present&&native_controls::flex_specific(ui.ctx()).is_some()) { section(ui, Module::Picture, |ui| {
                    let mut clicked = false;
                    let mut state=egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(),ui.make_persistent_id("nx_optimization"),!native_present);
                    if components::filtering(ui.ctx()){state.set_open(true);}
                    let mut header=state.show_header(ui, |ui| {
                            clicked = ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(if lr && !searching && raw {"显影与高级参数"}else if lr && !searching {"后期高级参数"}else if native_present {"独立色彩风格"}else{"色彩风格"}).strong(),
                                    )
                                    .frame(false),
                                )
                                .on_hover_text("NefKon 独立色彩风格，不等同于尼康原厂优化校准或 Lightroom 相机配对配置文件。")
                                .clicked();
                            let (tag,_) = ui.allocate_exact_size(vec2(32.,14.),egui::Sense::hover());
                            chrome::format_badge(ui.painter(), tag.min, if raw {"RAW"} else {"RGB"});
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| group_switch(ui, &mut edit, 1, "启用独立优化"),
                            );
                        });
                    if clicked {
                        header.toggle();
                    }
                    header.body(|ui| {
                        if components::reference(ui.ctx()){ui.spacing_mut().item_spacing.y=8.;ui.add_space(6.);}
                        if raw {egui::ComboBox::from_id_salt("independent_engine")
                            .width(ui.available_width())
                            .selected_text(if empty { "" } else { match self.mode {
                                Mode::Independent => "NefKon 独立显影",
                                Mode::CameraMatched => "机内色调基准 · Rust",
                                Mode::Auto => "自动选择（原厂优先）",
                                #[cfg(target_os = "macos")]
                                Mode::CoreImage => "Core Image",
                                Mode::AlternateRequired => self.engines.alternate_id().unwrap_or("外部引擎"),
                            }})
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.mode,
                                    Mode::CameraMatched,
                                    "机内色调基准 · Rust",
                                );
                                ui.selectable_value(
                                    &mut self.mode,
                                    Mode::Independent,
                                    "NefKon 独立显影",
                                );
                                ui.selectable_value(
                                    &mut self.mode,
                                    Mode::Auto,
                                    "自动选择（可回退到 Rust）",
                                );
                                #[cfg(target_os = "macos")]
                                if self.engines.has_core_image() {
                                    ui.selectable_value(&mut self.mode, Mode::CoreImage, "Core Image");
                                }
                                ui.add_enabled_ui(self.engines.alternate_id().is_some(), |ui| {
                                    ui.selectable_value(
                                        &mut self.mode,
                                        Mode::AlternateRequired,
                                        self.engines.alternate_id().unwrap_or("已授权外部引擎"),
                                    );
                                });
                            });
                        }else{ui.weak("可识别的 RGB 配置会转入 sRGB 工作空间。高级导出可自选输出配置。");}
                        if old != self.mode {
                            self.canvas = None;
                            self.request();
                        }
                        if !lr || searching || native_quick && !self.advanced_tools && edit.style == 0 {
                        let labels = &nefkon_core::looks::LOOKS;
                        let styles = egui::ComboBox::from_id_salt("independent_style")
                            .width(ui.available_width())
                            .selected_text(if empty { "" } else { nefkon_core::looks::get(edit.style).name_zh })
                            .show_ui(ui, |ui| {
                                for look in labels {
                                    ui.selectable_value(&mut edit.style, look.id, look.name_zh);
                                }
                            });
                        styles.response.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "选择照片风格")
                        });
                        }
                        egui::CollapsingHeader::new("高级设定")
                            .default_open(!empty && !components::studio(ui.ctx()))
                            .open(components::filtering(ui.ctx()).then_some(true))
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = if components::reference(ui.ctx()){5.}else{0.75};
                                nx_slider(
                                    ui,
                                    "快速锐化",
                                    "快速锐化",
                                    &mut edit.quick_sharp,
                                    -2.,
                                    2.,
                                    2.,
                                    0.1,
                                );
                                nx_slider(
                                    ui,
                                    "锐化",
                                    "锐化",
                                    &mut edit.sharpness,
                                    -3.,
                                    9.,
                                    3.,
                                    0.1,
                                );
                                nx_slider(
                                    ui,
                                    "中等锐化",
                                    "中等锐化",
                                    &mut edit.mid_sharp,
                                    -5.,
                                    5.,
                                    5.,
                                    0.1,
                                );
                                nx_slider(
                                    ui,
                                    "清晰度",
                                    "清晰度",
                                    &mut edit.clarity,
                                    -5.,
                                    5.,
                                    5.,
                                    0.1,
                                );
                                ui.horizontal(|ui| {
                                    let mut active = edit.disabled_groups & 8 == 0
                                        && (edit.curves != [[0.; 3]; 4]||edit.free_curves.iter().any(|c|c.active));
                                    if nx_check(ui, &mut active, "使用自定义色调曲线").changed()
                                    {
                                        if active {
                                            edit.disabled_groups &= !8;
                                            self.curve_popup = true;
                                        } else {
                                            edit.disabled_groups |= 8;
                                        }
                                    }
                                    if ui
                                        .add(egui::Button::new("自定义色调曲线…").frame(false))
                                        .clicked()
                                    {
                                        edit.disabled_groups &= !8;
                                        self.curve_popup = true;
                                    }
                                });
                                nx_slider(
                                    ui,
                                    "对比度",
                                    "对比度",
                                    &mut edit.contrast,
                                    -100.,
                                    100.,
                                    100.,
                                    1.,
                                );
                                nx_slider(
                                    ui,
                                    "亮部",
                                    "高光",
                                    &mut edit.highlights,
                                    -100.,
                                    100.,
                                    100.,
                                    1.,
                                );
                                nx_slider(
                                    ui,
                                    "阴影",
                                    "阴影",
                                    &mut edit.shadows,
                                    -100.,
                                    100.,
                                    100.,
                                    1.,
                                );
                                nx_slider(
                                    ui,
                                    "白电平",
                                    "白电平",
                                    &mut edit.tone_ends[1],
                                    -100.,
                                    100.,
                                    100.,
                                    1.,
                                );
                                nx_slider(
                                    ui,
                                    "黑电平",
                                    "黑电平",
                                    &mut edit.tone_ends[0],
                                    -100.,
                                    100.,
                                    100.,
                                    1.,
                                );
                                if ui.button("重设独立优化").clicked() {
                                    edit.style = 0;
                                    edit.quick_sharp = 0.;
                                    edit.sharpness = 0.;
                                    edit.mid_sharp = 0.;
                                    edit.clarity = 0.;
                                    edit.contrast = 0.;
                                    edit.highlights = 0.;
                                    edit.shadows = 0.;
                                    edit.tone_ends = [0.; 2];
                                }
                            });
                    });
                }); }
},
tool_order::Block::Dynamic=>{
                if lr {
                    lightroom::group(ui,compact,Module::Detail,"效果",|ui|{
                        nx_slider(ui,"颗粒","独立颗粒",&mut edit.grain,0.,100.,100.,1.);
                        if ui.button("重新生成独立颗粒").clicked(){edit.grain_seed=edit.grain_seed.wrapping_add(1);}
                    });
                }
                if native_present {section(ui,Module::Dynamic,|ui|native_controls::dynamic(ui,&mut edit,&native_view));}
                lightroom::group(ui,compact,Module::Dynamic,if compact {"亮暗平衡"} else {"独立亮暗平衡"},|ui| {
                        if inline_basic {nx_slider(ui,"亮度","亮度",&mut edit.brightness,-100.,100.,100.,1.);}
                        let dynamic_before = edit.dynamic_tone;
                        egui::ComboBox::from_id_salt("independent_dynamic_level")
                            .width(ui.available_width())
                            .selected_text(nefkon_core::looks::dynamic_level_name(edit.dynamic_tone))
                            .show_ui(ui, |ui| {
                                for (name, value) in nefkon_core::looks::DYNAMIC_LEVELS {
                                    if ui.selectable_value(&mut edit.dynamic_tone, value, name).clicked() {
                                        edit.dynamic_tone_explicit = true;
                                    }
                                }
                            });
                        nx_slider(
                            ui,
                            "亮暗平衡",
                            "亮暗平衡",
                            &mut edit.dynamic_tone,
                            0.,
                            100.,
                            100.,
                            1.,
                        );
                        if dynamic_before != edit.dynamic_tone { edit.dynamic_tone_explicit = true; }
                        ui.weak("提亮暗部、压低亮部，无需 HDR。");
                });
},
tool_order::Block::Color=>{
                if lr && inline_basic {
                    lightroom::group(ui,compact,Module::Color,"额外色调",|ui|{
                        nx_slider(ui,"亮度","亮度",&mut edit.brightness,-100.,100.,100.,1.);
                    });
                }
                if !inline_basic {
                lightroom::group(ui,compact,Module::Color,"亮度与色彩",|ui| {
                        nx_slider(
                            ui,
                            "亮度",
                            "亮度",
                            &mut edit.brightness,
                            -100.,
                            100.,
                            100.,
                            1.,
                        );
                        nx_slider(ui, "阴影", "阴影", &mut edit.shadows, -100., 100., 100., 1.);
                        nx_slider(
                            ui,
                            "高光",
                            "高光",
                            &mut edit.highlights,
                            -100.,
                            100.,
                            100.,
                            1.,
                        );
                        nx_slider(
                            ui,
                            "对比度",
                            "对比度",
                            &mut edit.contrast,
                            -100.,
                            100.,
                            100.,
                            1.,
                        );
                        nx_slider(
                            ui,
                            "饱和度",
                            "饱和度",
                            &mut edit.saturation,
                            -100.,
                            100.,
                            100.,
                            1.,
                        );
                        if ui.small_button("重置亮度与色彩").clicked() {
                            edit.brightness = 0.;
                            edit.shadows = 0.;
                            edit.highlights = 0.;
                            edit.contrast = 0.;
                            edit.saturation = 0.;
                        }
                        ui.weak("上方高级设定与这里共享同一独立参数；不叠加两套原厂算子。");
                });
                lightroom::group(ui,compact,Module::Dehaze,"去雾",|ui| {
                        nx_slider(
                            ui,
                            "独立去雾",
                            "去雾",
                            &mut edit.dehaze,
                            -100.,
                            100.,
                            100.,
                            1.,
                        );
                        ui.weak("显示域对比度近似，非原厂大气估计。");
                });
                }
},
tool_order::Block::Curve=>{
                if compact {
                    lightroom::header(ui,"色调曲线",&mut self.curve_open);
                    lightroom::animated_body(ui,ui.make_persistent_id("curve-body"),self.curve_open,|ui|{
                        lightroom::panel(ui.ctx()).inner_margin(8).show(ui,|ui|{
                            ui.set_min_width(ui.available_width());
                            studio::flat_controls(ui);
                            self.curve_editor(ui,&mut edit);
                        });
                    });
                }
                if !compact && components::visible(ui, Module::Curve) {
                    if !searching { lightroom::header(ui,"色调曲线",&mut self.curve_open); }
                    lightroom::animated_body(ui,ui.make_persistent_id("curve-body"),self.curve_open||searching,|ui| {
                        section(ui,Module::Curve,|ui| self.curve_editor(ui,&mut edit));
                    });
                }
},
tool_order::Block::Lch=>{
                if !compact { components::heading(ui,"色明度、色度和色相调整",&[Module::Lch]); }
                lightroom::group(ui,compact,Module::Lch,"色相与色度（独立）",|ui| {
                        nx_slider(
                            ui,
                            "色相旋转",
                            "色相旋转",
                            &mut edit.hue,
                            -180.,
                            180.,
                            1.,
                            1.,
                        );
                        nx_slider(
                            ui,
                            "颜色增强",
                            "颜色增强",
                            &mut edit.color_boost,
                            -100.,
                            100.,
                            100.,
                            1.,
                        );
                        ui.weak("独立对手色平面，不是 Nikon LCH。");
                        nx_slider(ui,"LCH 明度","LCH 明度",&mut edit.lch[0],-100.,100.,100.,1.);
                        nx_slider(ui,"LCH 色度","LCH 色度",&mut edit.lch[1],-100.,100.,100.,1.);
                        nx_slider(ui,"LCH 色相","LCH 色相",&mut edit.lch[2],-180.,180.,180.,1.);
                        ui.weak("独立 CIE Lab/LCh 色彩转换，非原厂 LCH 工具。");
                });
},
tool_order::Block::Portrait=>{
                if !compact { components::heading(ui,"人像增强",&[Module::PortraitNotice,Module::Portrait]); }
                lightroom::group(ui,compact,Module::PortraitNotice,"皮肤柔化 / 人像印象平衡",|ui| {
                        ui.weak("尚未实现可靠人脸分区及原厂算法");
                });
                lightroom::group(ui,compact,Module::Portrait,"人像增强（独立）",|ui| {
                        nx_slider(ui,"肤色色域柔化","肤色色域柔化",&mut edit.skin_softness,0.,100.,100.,1.);
                        nx_slider(ui,"肤色色域色调","肤色色域色调",&mut edit.skin_tone,-100.,100.,100.,1.);
                        ui.weak("独立肤色色域混合，不是人脸识别或原厂人像增强；色域相近背景也可能受到影响。");
                });
},
tool_order::Block::Detail=>{
    if native_present&&[Module::Dehaze,Module::Portrait,Module::PortraitNotice].iter().any(|m|components::visible(ui,*m)) {
        native_controls::details(ui,&mut edit,&native_view);
    }
},
tool_order::Block::Local=>{
                if !compact { components::heading(ui,"润饰",&[Module::Local]); }
                lightroom::group(ui,compact,Module::Local,"润饰画笔 / 色彩控制点",|ui| {
                        if ui.button("蒙版工具").clicked(){ self.activate_canvas_tool(CanvasTool::Mask); }
                        group_switch(ui, &mut edit, 32, "启用独立局部调整");
                        if ui.button("在图片中添加独立控制点").clicked() {
                            self.activate_canvas_tool(CanvasTool::Local);
                        }
                        if ui.button("添加中心控制点").clicked() {
                            if let Some(i) = local_tools::add_control(&mut edit, [0.5, 0.5]) {
                                self.local_index = i;
                            } else {
                                self.status = "最多八个独立局部控制点，请先删除一个控制点".into();
                            }
                        }
                        ui.horizontal_wrapped(|ui| {
                            for (i, _) in edit.local.iter().enumerate().filter(|(_, p)| p.active) {
                                ui.selectable_value(
                                    &mut self.local_index,
                                    i,
                                    format!("控制点 {}", i + 1),
                                );
                            }
                        });
                        if let Some(p) = edit.local.get_mut(self.local_index).filter(|p| p.active) {
                            nx_slider(
                                ui,
                                "位置 X",
                                "控制点 X",
                                &mut p.position[0],
                                0.,
                                100.,
                                100.,
                                1.,
                            );
                            nx_slider(
                                ui,
                                "位置 Y",
                                "控制点 Y",
                                &mut p.position[1],
                                0.,
                                100.,
                                100.,
                                1.,
                            );
                            nx_slider(ui, "范围", "控制点范围", &mut p.radius, 1., 50., 100., 1.);
                            nx_slider(ui, "局部曝光", "控制点曝光", &mut p.ev, -3., 3., 1., 0.05);
                            nx_slider(
                                ui,
                                "局部饱和度",
                                "控制点饱和度",
                                &mut p.saturation,
                                -100.,
                                100.,
                                100.,
                                1.,
                            );
                            if ui.button("删除本控制点").clicked() {
                                *p = catalog::LocalPoint::default();
                            }
                        }
                        ui.separator();
                        if ui.button("在图片中添加克隆补丁").clicked() {
                            self.activate_canvas_tool(CanvasTool::Retouch);
                        }
                        if ui.button("添加独立补丁").clicked() {
                            if let Some(i) = local_tools::add_clone(&mut edit, [0.4, 0.5], [0.5, 0.5]) {
                                self.patch_index = i;
                            } else {
                                self.status = "最多八个独立克隆补丁，请先删除一个补丁".into();
                            }
                        }
                        ui.horizontal_wrapped(|ui|for (i,_) in edit.patches.iter().enumerate().filter(|(_,p)|p.active){ui.selectable_value(&mut self.patch_index,i,format!("补丁 {}",i+1));});
                        if let Some(p)=edit.patches.get_mut(self.patch_index).filter(|p|p.active){
                            nx_slider(ui,"来源 X","克隆来源 X",&mut p.source[0],0.,100.,100.,1.);
                            nx_slider(ui,"来源 Y","克隆来源 Y",&mut p.source[1],0.,100.,100.,1.);
                            nx_slider(ui,"目标 X","克隆目标 X",&mut p.target[0],0.,100.,100.,1.);
                            nx_slider(ui,"目标 Y","克隆目标 Y",&mut p.target[1],0.,100.,100.,1.);
                            nx_slider(ui,"羽化半径","克隆范围",&mut p.radius,1.,25.,100.,1.);
                            if ui.button("删除本补丁").clicked(){*p=catalog::ClonePatch::default();}
                        }
                        ui.weak("独立圆形羽化蒙版与克隆补丁；原厂基于色彩邻域的控制点及内容修复算法未复现。");
                });
},
tool_order::Block::Crop=>{
                if !compact { components::heading(ui,"调整构图",&[Module::Crop,Module::Rotate,Module::Perspective]); }
                lightroom::group(ui,compact,Module::Crop,"裁剪",|ui| {
                        group_switch(ui, &mut edit, 16, "启用裁剪");
                        if let Some(tex) = &self.canvas {
                            let [l, t, r, b] = self.shown_edits.crop;
                            let dims = tex.size_vec2();
                            let ratio = dims.x / dims.y * (1. - t - b) / (1. - l - r);
                            ui.horizontal_wrapped(|ui| {
                                for (label, target) in [
                                    ("1:1", 1.),
                                    ("4:3", 4. / 3.),
                                    ("3:2", 1.5),
                                    ("16:9", 16. / 9.),
                                ] {
                                    if ui.small_button(label).clicked() {
                                        let x = if ratio > target {
                                            (1. - target / ratio) / 2.
                                        } else {
                                            0.
                                        };
                                        let y = if ratio < target {
                                            (1. - ratio / target) / 2.
                                        } else {
                                            0.
                                        };
                                        edit.crop =
                                            [x.min(0.47), y.min(0.47), x.min(0.47), y.min(0.47)];
                                        edit.disabled_groups &= !16;
                                    }
                                }
                            });
                        }
                        if ui.button("在图像上拖拽裁剪").clicked() {
                            self.activate_canvas_tool(CanvasTool::Crop);
                        }
                        for (i, label) in ["左", "上", "右", "下"].into_iter().enumerate() {
                            let hi = (0.95_f32.min(0.96 - edit.crop[(i + 2) % 4])) * 100.;
                            nx_slider(ui, label, label, &mut edit.crop[i], 0., hi, 100., 1.);
                        }
                        if ui.small_button("取消裁剪").clicked() {
                            edit.crop = [0.; 4];
                            edit.disabled_groups &= !16;
                            self.finish_canvas_tool();
                        }
                });
                lightroom::group(ui,compact,Module::Rotate,"矫正",|ui| {
                        ui.horizontal(|ui| {
                            if ui.button("顺时针90°").clicked() {
                                edit.rotate(1);
                            }
                            if ui.button("逆时针90°").clicked() {
                                edit.rotate(3);
                            }
                        });
                        nx_slider(
                            ui,
                            "矫正角度",
                            "矫正角度",
                            &mut edit.straighten,
                            -15.,
                            15.,
                            1.,
                            0.1,
                        );
                        ui.weak("保留画布，旋转外部无数据区域显示黑色。");
                        if ui.button("恢复方向").clicked() {
                            edit.rotate(4 - edit.turns);
                            edit.straighten = 0.;
                            edit.crop = [0.; 4];
                        }
                });
                if lr || self.advanced_tools || searching { lightroom::group(ui,compact,Module::Perspective,"透视控制",|ui| {
                        nx_slider(ui,"垂直透视","垂直透视",&mut edit.perspective[1],-100.,100.,100.,1.);
                        nx_slider(ui,"水平透视","水平透视",&mut edit.perspective[0],-100.,100.,100.,1.);
                        if ui.button("恢复独立透视").clicked(){edit.perspective=[0.;2];}
                        ui.weak("独立投影变换，保留原尺寸画布；无数据区域黑色。原厂透视校正未校准。");
                });
                }
},
tool_order::Block::Lens=>{
                let Some(path) = selection.as_ref() else { return; };
                if !compact { components::heading(ui,"相机和镜头校正",&[Module::Lens,Module::Negative]); }
                lightroom::group(ui,compact,Module::Lens,"相机校正 / 镜头校正",|ui| {
                        if raw {
                            let apple = self.mode.requires_specific_engine();
                            if apple {ui.weak("机内观感估算仅适用于独立显影。");}
                            if !apple || edit.camera_fit.is_some(){
                                self.camera_tool.controls(ui,path,&mut edit,self.embedded || apple);
                            }
                        }
                        nx_slider(ui,"独立畸变校正","独立畸变校正",&mut edit.distortion,-100.,100.,100.,1.);
                        nx_slider(ui,"独立暗角校正","独立暗角校正",&mut edit.vignette,-100.,100.,100.,1.);
                        if ui.button("恢复独立镜头校正").clicked(){edit.distortion=0.;edit.vignette=0.;}
                        ui.weak("手动畸变和暗角可以叠加。原厂镜头型号标定、摩尔纹、红眼、色差仍未实现。");
                });
                if lr || self.advanced_tools || searching { lightroom::group(ui,compact,Module::Negative,"负片转换",|ui| {
                        ui.checkbox(&mut edit.negative, "启用独立负片转换");
                        ui.weak("独立的显示域反相。原厂胶片基色、相机负片配置未复现。");
                });
                }
},
tool_order::Block::Version=>{
                let Some(path) = selection.as_ref() else { return; };
                components::heading(ui,"变更记录与版本",&[Module::Version]);
                if components::visible(ui,Module::Version) { components::collapse(ui,"独立版本历史",|ui|{
                    let counts=self.history.get(path).map(|h|(h.undo.len(),h.redo.len())).unwrap_or_default();
                    ui.label(format!("当前会话：{} 次可撤销，{} 次可重做",counts.0,counts.1));
                    utility::text_input(ui,ui.make_persistent_id("version-name"),"独立版本名称",&mut self.version_name);
                    if ui.button("保存当前为独立版本").clicked(){
                        match nefkon_core::recipe::save_version(path,self.version_name.trim(),edit.appearance()){
                            Ok(())=>{self.version_list=nefkon_core::recipe::versions(path).unwrap_or_default();self.status="独立版本已保存，原图未变".into();self.version_name.clear();}
                            Err(e)=>self.status=format!("版本保存失败：{e}"),
                        }
                    }
                    for name in self.version_list.clone(){ui.horizontal(|ui|{ui.label(&name);if ui.button(format!("应用版本 {name}")).clicked(){match nefkon_core::recipe::load_version(path,&name){Ok(saved)=>edit=Edits{rating:edit.rating,label:edit.label,protected:edit.protected,..saved},Err(e)=>self.status=format!("版本读取失败：{e}")}}});}
                    ui.weak("独立具名版本可在重启后继续使用；尼康原厂版本记录未写入。");
                });
                }
},
tool_order::Block::Output=>{
                let Some(path) = selection.as_ref() else { return; };
                components::heading(ui,if raw {"从原始采样导出"}else{"从图像像素导出"},&[Module::Output]);
                if components::visible(ui,Module::Output) {
                ui.checkbox(&mut self.small_export, "长边最多 2000 像素");
                ui.add_enabled_ui(!self.exporting, |ui| {
                    ui.horizontal(|ui| {
                        for (title, ext) in [("TIFF 16 位", "tif"), ("JPEG", "jpg")] {
                            if ui.button(title).clicked() {
                                self.jobs.export(
                                    path.clone(),
                                    edit,
                                    ext,
                                    self.small_export.then_some(2000),
                                    self.mode,
                                );
                                self.exporting = true;
                                self.status = "正在导出…".into();
                            }
                        }
                    });
                });
                ui.weak("保存到同目录的 NefKon Exports，保留已有文件。");
                }
},
tool_order::Block::Batch=>{
if let Some(path)=selection.as_ref() && components::visible(ui,Module::Batch) {components::collapse(ui,"批量导出与复制调整", |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("复制调整").clicked() {
                            self.clipboard = Some(AdjustmentClipboard {
                                source: path.clone(),
                                edits: edit.appearance(),
                            });
                        }
                        if ui
                            .add_enabled(self.clipboard.is_some(), egui::Button::new("粘贴调整"))
                            .clicked()
                            && let Some(c) = self.clipboard.as_ref()
                        {
                            if !c.allows_local_paste(path, None) {
                                self.status="AI 蒙版仅适用于原照片；跨照片粘贴请取消勾选局部调整".into();
                            } else {
                                let (candidate, preserved) = c.transfer(path, edit, None);
                                if c.edits.masks.contains_raster()
                                    && nefkon_core::mask_assets::verify_references(path, &candidate).is_err()
                                {
                                    self.status = "AI 蒙版资源已变化，请重新识别".into();
                                } else {
                                    edit = candidate;
                                    if preserved {
                                        self.status = "已保留目标照片的 RAW 专属参数".into();
                                    }
                                }
                            }
                        }
                    });
                    let n = self
                        .visible
                        .iter()
                        .filter(|v| decode::is_raw(&v.path))
                        .count();
                    ui.label(format!("按当前筛选导出 {n} 张 RAW，使用点击时各自的调整。"));
                    self.retry_batch_ui(ui);
                    ui.add_enabled_ui(n > 0 && !self.exporting && self.pending_batch.is_none() && self.batch_error.is_none(), |ui| {
                        ui.horizontal(|ui| {
                            for (title, ext) in [("批量 JPEG", "jpg"), ("批量 TIFF", "tif")] {
                                if ui.button(title).clicked() {
                                    let items = self
                                        .visible
                                        .iter()
                                        .filter(|v| decode::is_raw(&v.path))
                                        .enumerate()
                                        .map(|(i,v)| {
                                            (
                                                i+1,
                                                v.path.clone(),
                                                if v.path == *path {
                                                    edit
                                                } else {
                                                    self.edits
                                                        .get(&v.path)
                                                        .copied()
                                                        .unwrap_or_default()
                                                },
                                            )
                                        })
                                        .collect();
                                    self.jobs.batch(jobs::Batch {
                                        items, ext:ext.to_owned(),
                                        edge: self.small_export.then_some(2000),
                                        mode: self.mode,
                                    },self.batch_path(),false);
                                    self.exporting = true;
                                    self.status = format!("已排入 {n} 张 RAW。");
                                }
                            }
                        });
                    });
                });}
},
        });
    }
});
if !empty&& let Err(e)=self.tool_habits.record(block,&before_block,&edit,self.preference_path.as_deref()){self.status=format!("工具推荐保存失败：{e}");}
}
            });
        });
        if !detail_visible {
            self.detail_hidden();
        }
        if lr && !searching {
            egui::CollapsingHeader::new("工具管理")
                .default_open(false)
                .show(ui, |ui| {
                    self.tool_sorter(ui, true);
                    if !empty {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("设为调色样片").clicked() {
                                self.pin_grade();
                            }
                            if ui.button("批量调色…").clicked() {
                                self.open_grade();
                            }
                        });
                    }
                });
        }
        let Some(path) = selection else {
            return;
        };
        if raw && ui.checkbox(&mut self.embedded, "查看内嵌预览").changed() {
            self.finish_canvas_tool();
            self.canvas = None;
            self.request();
        }
        ui.separator();
        ui.strong("评级与标签");
        if self.inspector_review(ui, edit) {
            return;
        }
        ui.separator();
        ui.weak(format!("试用版 · {} · 原片不变", self.sync.label()));
        if !self.snapshots.contains_key(&path) {
            ui.colored_label(ACCENT, "此照片的记录不可读，仅可预览，无法保存调整。");
        }
        if self.save_error {
            if ui.button("重试保存").clicked() {
                self.flush();
            }
            if ui.button("放弃未保存的更改并重读").clicked() {
                self.dirty.clear();
                self.open(path.clone());
                return;
            }
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    self.history.get(&path).is_some_and(|h| !h.undo.is_empty()),
                    egui::Button::new("撤销"),
                )
                .clicked()
            {
                self.history_step(false);
            }
            if ui
                .add_enabled(
                    self.history.get(&path).is_some_and(|h| !h.redo.is_empty()),
                    egui::Button::new("重做"),
                )
                .clicked()
            {
                self.history_step(true);
            }
        });
        let held = ui.input(|i| i.pointer.primary_down());
        if !held && let Some(h) = self.history.get_mut(&path) {
            h.gesture = false;
        }
        if before.native_picture == edit.native_picture && before.style != edit.style {
            edit.native_picture = 0;
            edit.native_process = 0;
            edit.native_pc_contrast = None;
            edit.native_pc_saturation = None;
            edit.native_pc_brightness = None;
            edit.native_pc_hue = None;
            edit.native_pc_sharpness = None;
            edit.native_pc_clarity = None;
            edit.native_pc_mid_sharp = None;
            nefkon_core::flexible_color::clear(&mut edit);
        }

        if before.native_nr == edit.native_nr && before.denoise != edit.denoise {
            edit.native_nr = 0;
        }
        if before.native_dehaze == edit.native_dehaze && before.dehaze != edit.dehaze {
            edit.native_dehaze = None;
        }
        if before.native_grain == edit.native_grain && before.grain != edit.grain {
            edit.native_grain = None;
        }

        if before.native_wb == edit.native_wb
            && before.native_kelvin == edit.native_kelvin
            && (before.wb_preset != edit.wb_preset
                || before.wb_kelvin != edit.wb_kelvin
                || before.warmth != edit.warmth
                || before.tint != edit.tint)
        {
            edit.native_wb = 0;
            edit.native_kelvin = 0;
            edit.native_tint = None;
        }
        if before != edit {
            self.history
                .entry(path.clone())
                .or_default()
                .push(before, held);
            self.edits.insert(path.clone(), edit);
            self.dirty.insert(path);
            self.changed = std::time::Instant::now();
            self.save_error = false;
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(450));
            if before.appearance() != edit.appearance() {
                self.request();
            } else {
                self.refresh();
            }
        }
    }
}

fn fitted_sdk_preview_edge(drawable:Vec2,source:Vec2)->u32 {
    if !drawable.x.is_finite() || !drawable.y.is_finite() || !source.x.is_finite() || !source.y.is_finite()
        || source.min_elem()<=0. || drawable.min_elem()<=0. {return 2048;}
    let edge=(source.max_elem()*(drawable/source).min_elem().min(1.)).ceil() as u32;
    // One 256px step above actual fitted pixels; no unnecessary padding
    // when the physical display region is already an exact step.
    edge.div_ceil(256).saturating_mul(256).clamp(512,2048)
}
#[test]
fn fitted_sdk_edge_tracks_display_pixels_not_ui_scale() {
    assert_eq!(fitted_sdk_preview_edge(vec2(580.,400.),vec2(3712.,5568.)),512);
    assert_eq!(fitted_sdk_preview_edge(vec2(1200.,900.),vec2(3712.,5568.)),1024);
    assert_eq!(fitted_sdk_preview_edge(vec2(1800.,1340.),vec2(3712.,5568.)),1536);
    assert_eq!(fitted_sdk_preview_edge(vec2(3000.,2500.),vec2(3712.,5568.)),2048);
}
fn alt_pressed(input: &egui::InputState, key: Key) -> bool {
    input.events.iter().any(|event|matches!(event, egui::Event::Key{key:k,pressed:true,modifiers,..} if *k==key && modifiers.alt))
}

impl eframe::App for Workspace {
    fn on_exit(&mut self) {
        let _ = self.tool_habits.flush(self.preference_path.as_deref());
        // Platform termination need not deliver a window
        // close event. Flush edits made inside the last autosave interval.
        if !self.flush() {
            eprintln!("{}", self.status);
        }
    }
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        startup_trace("update entered");
        // Only the first update has a real monitor scale. The creator's
        // placeholder 1.0 would otherwise make 720p become 900p at 125%.
        if let Some((w, h)) = self.requested_window_size.take() {
            let dpi = ctx.pixels_per_point().max(0.5);
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(w / dpi, h / dpi)));
        }
        #[cfg(windows)]
        {
            platform::sync_windows_minimum(ctx);
            updates::poll(ctx);
        }
        self.thumbs.begin_frame();
        if let Some(err) = self.tool_habits.poll_error() {
            self.status = format!("工具推荐保存失败：{err}");
        }
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        motion::sync_os_setting(ctx);
        receive_ai_captures(ctx);
        motion::receive_probes(ctx);
        #[cfg(target_os = "windows")]
        window_chrome::round_window_once(ctx);
        if std::mem::take(&mut self.choose_folder) {
            #[cfg(any(windows, target_os = "macos"))]
            if let Some(folder) = rfd::FileDialog::new()
                .set_parent(_frame)
                .set_title("选择照片文件夹")
                .set_directory(&self.current_dir)
                .pick_folder()
            {
                self.open(folder);
            }
            #[cfg(not(any(windows, target_os = "macos")))]
            self.request_directory_input(ctx);
        }
        if self.slide_run.is_none() {
            self.scale_shortcuts(ctx);
        }
        self.receive(ctx);
        self.tick_exports(ctx);
        self.poll_camera(ctx);
        self.poll_open(ctx);
        self.folder_wait_ui(ctx);
        self.poll_subfolders();
        self.poll_auto_tone(ctx);
        if self.capture.is_some() && self.capture_sent {
            let shot = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Screenshot {
                        image, user_data, ..
                    } if user_data.data.is_none() => Some(image.clone()),
                    _ => None,
                })
            });
            if let (Some(path), Some(shot)) = (&self.capture, shot) {
                let result = (|| -> nefkon_core::Result<()> {
                    use image::ImageEncoder;
                    let f = std::fs::File::create_new(path)?;
                    let bytes: Vec<u8> = shot.pixels.iter().flat_map(|c| c.to_array()).collect();
                    image::codecs::png::PngEncoder::new(f).write_image(
                        &bytes,
                        shot.size[0].try_into()?,
                        shot.size[1].try_into()?,
                        image::ExtendedColorType::Rgba8,
                    )?;
                    Ok(())
                })();
                if let Err(e) = result {
                    self.status = format!("截图保存失败: {e}");
                }
                self.capture = None;
                if self.capture_exit {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        let shortcuts = self.slide_run.is_none()
            && !ctx.wants_keyboard_input()
            && self.review_selection.is_none()
            && !self.grade.active()
            && self.sidecar_review.is_none()
            && !self.sync.choosing
            && self.sync.notice.is_none()
            && self.settings_allow_shortcuts(ctx)
            && self.export_dialog.is_none()
            && !self.utility.dialog_open();
        #[cfg(target_os = "macos")]
        let (native_toolbar, copy, paste) = self.mac_titlebar(ctx, shortcuts);
        #[cfg(target_os = "macos")]
        let show_menus = !native_toolbar || self.mac_chrome.menus || self.capture_menu;
        #[cfg(not(target_os = "macos"))]
        let native_toolbar = false;
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let show_menus = true;
        #[cfg(target_os = "macos")]
        let (copy_photo, paste_photo) = {
            // Non-menu events (including accessibility keyboard input) can
            // arrive as clipboard events instead of key presses.
            ctx.input(|i| {
                let shifted = i.modifiers.command && i.modifiers.shift && !i.modifiers.alt;
                (
                    copy || (shifted && i.events.iter().any(|e| matches!(e, egui::Event::Copy))),
                    paste
                        || (shifted && i.events.iter().any(|e| matches!(e, egui::Event::Paste(_)))),
                )
            })
        };
        #[cfg(not(target_os = "macos"))]
        let (copy_photo, paste_photo) = ctx.input(|i| {
            let shifted = i.modifiers.command && i.modifiers.shift && !i.modifiers.alt;
            (
                shifted && i.events.iter().any(|e| matches!(e, egui::Event::Copy)),
                shifted && i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))),
            )
        });
        if shortcuts
            && ctx.input_mut(|i| {
                i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::S)
            })
        {
            self.save_as_current();
        }
        let save = shortcuts && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::S));
        if save && self.dirty.is_empty() {
            self.save_with_sync();
        }
        if !self.dirty.is_empty() {
            let close = ctx.input(|i| i.viewport().close_requested());

            if close
                || save
                || (!self.save_error
                    && self.changed.elapsed() >= std::time::Duration::from_millis(400))
            {
                if !self.flush() && close {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                }
            } else if !self.save_error {
                ctx.request_repaint_after(std::time::Duration::from_millis(420));
            }
        }
        if self.slide_run.is_some() {
            if let Some(s) = self.utility.poll(ctx) {
                self.status = s;
            }
            if (self.utility.busy() || self.exporting)
                && ctx.input(|i| i.viewport().close_requested())
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            self.export_bottom(ctx);
            self.play_slides(ctx);
            return;
        }
        if let Some(path) = ctx.input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()))
        {
            self.open(path);
        }
        if shortcuts && !egui::Popup::is_any_open(ctx) {
            self.selection_shortcuts(ctx);
            let change = ctx.input_mut(|i| {
                let bare = i.modifiers.is_none();
                if (bare
                    && (i.consume_key(egui::Modifiers::NONE, Key::Plus)
                        || i.consume_key(egui::Modifiers::NONE, Key::Equals)))
                    || (i.modifiers == egui::Modifiers::SHIFT
                        && i.consume_key(egui::Modifiers::SHIFT, Key::Plus))
                {
                    Some(1.25)
                } else if bare && i.consume_key(egui::Modifiers::NONE, Key::Minus) {
                    Some(0.8)
                } else {
                    None
                }
            });
            if let Some(ratio) = change {
                if self.grid {
                    self.thumb_size = (self.thumb_size * ratio).clamp(90., 250.);
                } else if self.selected.is_some() {
                    self.adjust_zoom(ratio);
                }
            }
        }
        if shortcuts {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::O)) {
                self.request_folder_picker(ctx);
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::L)) {
                self.request_directory_input(ctx);
            }
            if components::modern(ctx)
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::F))
            {
                self.locate_tool(ctx, "");
            }
            let (redo, undo) = ctx.input_mut(|i| {
                (
                    i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::Z)
                        || i.consume_key(egui::Modifiers::COMMAND, Key::Y),
                    i.consume_key(egui::Modifiers::COMMAND, Key::Z),
                )
            });
            if undo || redo {
                self.history_step(redo);
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::K)) {
                self.open_settings(ctx);
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::A)) {
                self.mark_all();
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::I)) {
                self.mark_invert();
            }
            if self.active_album.is_none()
                && !self.current_dir.as_os_str().is_empty()
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::N))
            {
                self.utility.new_folder(&self.current_dir);
            }
            if ctx.input(|i| i.key_pressed(Key::F2)) {
                self.rename_current();
            }
            if copy_photo
                || ctx.input_mut(|i| {
                    i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::C)
                })
            {
                self.copy_current_adjustments();
            }
            if (paste_photo
                || ctx.input_mut(|i| {
                    i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::V)
                }))
                && self.selected.is_some()
            {
                self.paste_adjustments(ctx);
            }
            if ctx.input_mut(|i| {
                i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::R)
            }) {
                self.rotate_selected(ctx, 3);
            } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::R)) {
                self.rotate_selected(ctx, 1);
            }
            if ctx.input_mut(|i| {
                i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::P)
                    || (self.selected.is_some() && i.consume_key(egui::Modifiers::COMMAND, Key::P))
            }) {
                self.utility.print(&self.current_dir);
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::E)) {
                self.open_export(ctx);
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::Q)) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            if ctx.input(|i| i.key_pressed(Key::F5)) {
                self.reload_gallery(ctx);
            }
            if ctx.input(|i| i.modifiers.is_none() && i.key_pressed(Key::F)) {
                self.toggle_full_frame(ctx);
            }
            if !egui::Popup::is_any_open(ctx)
                && !self.curve_popup
                && (self.canvas_tool != CanvasTool::None || self.full_frame)
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
            {
                if self.canvas_tool != CanvasTool::None {
                    self.finish_canvas_tool();
                    ctx.request_repaint();
                } else {
                    self.toggle_full_frame(ctx);
                }
            }
            self.gallery_keys(ctx, false);
            let (grid, viewer) =
                ctx.input(|i| (alt_pressed(i, Key::Num0), alt_pressed(i, Key::Num9)));
            if grid {
                self.set_view(ViewMode::Grid);
            } else if viewer {
                self.set_view(ViewMode::Single);
            }
        }
        if let Some(s) = self.utility.poll(ctx) {
            self.status = s;
        }
        if self.utility.busy()
            && !self.utility.exporting()
            && ctx.input(|i| i.viewport().close_requested())
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.status = "等待本地导入/打印任务结束后再关闭窗口".into();
        }
        if (self.exporting || self.utility.exporting())
            && ctx.input(|i| i.viewport().close_requested())
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.status = "等待当前导出结束后再关闭窗口".into();
        }
        if !self.full_frame {
            let reference = components::reference(ctx);
            let modern = components::modern_menus(ctx);
            let desk = components::studio(ctx);
            #[cfg(target_os = "windows")]
            let in_menu = window_chrome::title_bar(
                ctx,
                if modern {
                    menu_style::BAR
                } else {
                    Color32::from_gray(if reference { 62 } else { 57 })
                },
                |ui| {
                    if modern {
                        ui.spacing_mut().interact_size.y = 24.;
                    }
                    self.menu_bar(ctx, ui)
                },
            );
            startup_trace("titlebar done");
            #[cfg(not(target_os = "windows"))]
            let in_menu = show_menus
                && egui::TopBottomPanel::top("menus")
                    .frame(
                        egui::Frame::new()
                            .fill(if modern {
                                menu_style::BAR
                            } else {
                                Color32::from_gray(if reference { 62 } else { 57 })
                            })
                            .inner_margin(egui::Margin::symmetric(4, 1)),
                    )
                    .show(ctx, |ui| {
                        if modern {
                            ui.spacing_mut().interact_size.y = 24.;
                        } else if reference {
                            ui.spacing_mut().interact_size.y = 18.;
                            ui.spacing_mut().item_spacing.x = 0.;
                            ui.spacing_mut().button_padding = vec2(6., 1.);
                        }
                        self.menu_bar(ctx, ui)
                    })
                    .inner;
            if !native_toolbar {
                let toolbar_open = self.show_toolbar;
                let frame = egui::Frame::new()
                    .fill(if modern { menu_style::RAIL } else { PANEL })
                    .inner_margin(if desk {
                        egui::Margin::symmetric(6, 3)
                    } else if reference {
                        egui::Margin::symmetric(0, 1)
                    } else {
                        egui::Margin::symmetric(7, 5)
                    });
                let fallback_height = if self.icons_only || desk {
                    36.
                } else if reference && !modern {
                    55.
                } else {
                    57.
                };
                motion::slide_top(
                    ctx,
                    egui::Id::new(("command-bar-motion", modern, desk, reference)),
                    toolbar_open,
                    egui::TopBottomPanel::top("command_bar"),
                    frame,
                    fallback_height,
                    |ui| {
                        ui.horizontal(|ui| {
                            {
                                if reference {
                                    ui.spacing_mut().item_spacing.x = 4.;
                                }
                                let height = if self.icons_only || desk {
                                    30.
                                } else if reference && !modern {
                                    53.
                                } else {
                                    47.
                                };
                                let r = chrome::hit(ui, "收起工具栏", vec2(17., height), false);
                                let p = ui.painter();
                                if !modern {
                                    p.rect_filled(r.rect, 1., Color32::from_gray(86));
                                }
                                chrome::triangle(
                                    p,
                                    if modern {
                                        r.rect.center()
                                    } else {
                                        r.rect.center_bottom() - vec2(0., 11.)
                                    },
                                    true,
                                    true,
                                    Color32::from_gray(170),
                                );
                                if r.clicked() {
                                    self.show_toolbar = false;
                                    self.save_toolbar_state();
                                }
                            }
                            self.command_bar(ui);
                        });
                    },
                );
                if !toolbar_open {
                    egui::TopBottomPanel::top("show_toolbar")
                        .frame(egui::Frame::new().fill(PANEL))
                        .show(ctx, |ui| {
                            let r = chrome::hit(ui, "展开工具栏", vec2(18., 11.), false);
                            chrome::triangle(
                                ui.painter(),
                                r.rect.center(),
                                true,
                                false,
                                Color32::from_gray(180),
                            );
                            if r.clicked() {
                                self.show_toolbar = true;
                                self.save_toolbar_state();
                            }
                        });
                }
            }
            // Match the right-edge native collapse control. In OS fullscreen
            // AppKit auto-hides its chrome, so use this very same fixed anchor
            // for both directions instead of moving the user between two sides.
            #[cfg(target_os = "macos")]
            if native_toolbar && (!self.show_toolbar || ctx.input(|i| i.viewport().fullscreen.unwrap_or(false))) {
                egui::TopBottomPanel::top("native_toolbar_restore")
                    .frame(egui::Frame::new().fill(PANEL))
                    .show(ctx, |ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let label=if self.show_toolbar {"收起工具栏"} else {"展开工具栏"};
                            let r=chrome::hit(ui,label,vec2(26.,16.),false);
                            chrome::triangle(ui.painter(),r.rect.center(),true,self.show_toolbar,Color32::from_gray(180));
                            if r.on_hover_text(format!("{label}  ⌥⌘T")).clicked() {
                                self.show_toolbar = !self.show_toolbar;
                                self.save_toolbar_state();
                                ctx.request_repaint();
                            }
                        });
                    });
            }
            if !in_menu && self.export_width() > 0. {
                self.export_bottom(ctx);
            } else if !components::modern(ctx) || (self.utility.busy() && !self.utility.exporting())
            {
                egui::TopBottomPanel::bottom("status")
                    .frame(
                        egui::Frame::new()
                            .fill(PANEL)
                            .inner_margin(egui::Margin::symmetric(6, 3)),
                    )
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.add(egui::Label::new(&self.info).truncate())
                                .on_hover_text(&self.info);
                            if !self.status.is_empty() {
                                ui.separator();
                                ui.add(
                                    egui::Label::new(RichText::new(&self.status).color(ACCENT))
                                        .truncate(),
                                )
                                .on_hover_text(&self.status);
                            }
                        });
                    });
            }
            let width = ctx.content_rect().width();
            let studio = components::modern(ctx);
            let lr_layout = self.adjustment_layout == AdjustmentLayout::Lightroom;
            let right_ratio = if lr_layout && desk {
                0.22
            } else if desk {
                0.25
            } else if studio {
                0.167
            } else {
                0.24
            };
            let left_ratio = if desk {
                0.176
            } else if studio {
                0.167
            } else {
                0.197
            };
            let film_ratio = if studio { 0.147 } else { 0.152 };
            let resized = (self.panel_width - width).abs() > 0.5;
            self.panel_width = if reference { width } else { 0. };
            let right_edge;
            let left_edge;
            // Keep a usable canvas when large controls leave too little space for both panels.
            let single_side = ui_scale::single_panel(ctx);
            let floating = ui_scale::floating_panels(ctx);
            if !floating {
                self.floating_panel = None;
            }
            let inspector =
                !floating && self.show_inspector && !self.monitors.open(monitors::Role::Inspector);
            if !inspector
                && self.floating_panel != Some(FloatingPanel::Inspector)
                && !self.monitors.open(monitors::Role::Inspector)
            {
                self.detail_hidden();
            }
            let navigation = !floating
                && self.show_navigation
                && !self.monitors.open(monitors::Role::Browser)
                && (!single_side || !inspector);
            let compact_layout = desk && ui_scale::compact_editor(ctx);
            {
                let side = egui::SidePanel::right(if desk {
                    if compact_layout {
                        "studio-adjust-compact"
                    } else if lr_layout {
                        "studio-adjust-lightroom"
                    } else {
                        "studio-adjust"
                    }
                } else {
                    "adjust"
                })
                .default_width((width * right_ratio).clamp(
                    if desk && lr_layout {
                        266.
                    } else if desk {
                        studio::INSPECTOR_MIN
                    } else if reference {
                        246.
                    } else if studio {
                        225.
                    } else {
                        280.
                    },
                    if desk && lr_layout {
                        330.
                    } else if desk {
                        360.
                    } else {
                        480.
                    },
                ))
                .min_width(if desk && lr_layout {
                    266.
                } else if desk {
                    studio::INSPECTOR_MIN
                } else if reference {
                    246.
                } else if studio {
                    225.
                } else {
                    260.
                })
                .max_width(if desk {
                    (width * 0.38).clamp(studio::INSPECTOR_MIN, 520.)
                } else {
                    620.
                });
                let side = if compact_layout {
                    side.min_width(244.)
                        .max_width((width * 0.32).clamp(252., 310.))
                        .default_width(252.)
                } else if reference && resized {
                    side.exact_width(
                        (width * self.panel_ratios[1]).clamp(246., (width * 0.33).max(246.)),
                    )
                } else if self.reference_layout && !reference && !desk {
                    side.exact_width(width * right_ratio)
                } else {
                    side
                };
                let frame = egui::Frame::new()
                    .fill(components::panel(ctx))
                    .inner_margin(if desk { 8 } else { 5 });
                let panel = motion::slide_side(
                    ctx,
                    egui::Id::new(("inspector-motion", desk, reference)),
                    true,
                    inspector,
                    side,
                    frame,
                    (width * right_ratio).clamp(246., 480.),
                    |ui| self.inspector_ui(ui),
                );
                right_edge = ctx.available_rect().right();
                if let Some(panel) = panel
                    && reference
                    && !resized
                    && ctx.input(|i| i.pointer.primary_down())
                {
                    self.panel_ratios[1] = panel.response.rect.width() / width;
                }
            }
            {
                let side = egui::SidePanel::left(if desk { "studio-nav" } else { "folder_nav" })
                    .default_width((width * left_ratio).clamp(
                        if reference { 155. } else { 180. },
                        if desk { 285. } else { 355. },
                    ))
                    .min_width(155.)
                    .max_width(if desk {
                        (width * 0.26).clamp(175., 390.)
                    } else {
                        430.
                    });
                let side = if reference && resized {
                    side.exact_width(
                        (width * self.panel_ratios[0]).clamp(155., (width * 0.28).max(155.)),
                    )
                } else if self.reference_layout && !reference && !desk {
                    side.exact_width(width * left_ratio)
                } else {
                    side
                };
                let frame = egui::Frame::new()
                    .fill(components::panel(ctx))
                    .inner_margin(if desk { 8 } else { 5 });
                let panel = motion::slide_side(
                    ctx,
                    egui::Id::new(("navigation-motion", desk, reference)),
                    false,
                    navigation,
                    side,
                    frame,
                    (width * left_ratio).clamp(155., 355.),
                    |ui| self.navigation(ui),
                );
                left_edge = ctx.available_rect().left();
                if let Some(panel) = panel
                    && reference
                    && !resized
                    && ctx.input(|i| i.pointer.primary_down())
                {
                    self.panel_ratios[0] = panel.response.rect.width() / width;
                }
            }
            if studio && (!desk || !self.show_toolbar || (cfg!(target_os = "macos") && floating)) {
                let y = ctx.content_rect().center().y - 24.;
                for (id, x, left, active) in [
                    (
                        "left-fold",
                        left_edge,
                        true,
                        navigation || self.floating_panel == Some(FloatingPanel::Navigation),
                    ),
                    (
                        "right-fold",
                        right_edge,
                        false,
                        inspector || self.floating_panel == Some(FloatingPanel::Inspector),
                    ),
                ] {
                    let y = if reference {
                        ctx.content_rect().center().y + 14.
                    } else {
                        y
                    };
                    let point = egui::pos2(
                        if reference {
                            if left { x + 2. } else { x - 14. }
                        } else if left {
                            x - 5.
                        } else {
                            x - 7.
                        }
                        .clamp(ctx.content_rect().left(), ctx.content_rect().right() - 13.),
                        y,
                    );
                    let arrow = if left == active { "‹" } else { "›" };
                    let hit = egui::Area::new(egui::Id::new(id))
                        .order(egui::Order::Foreground)
                        .fixed_pos(point)
                        .movable(false)
                        .show(ctx, |ui| {
                            if reference {
                                let r = chrome::hit(
                                    ui,
                                    if left {
                                        "折叠或展开导航栏"
                                    } else {
                                        "折叠或展开调整栏"
                                    },
                                    vec2(11., 48.),
                                    false,
                                );
                                ui.painter().rect_filled(r.rect, 2., Color32::from_gray(85));
                                chrome::triangle(
                                    ui.painter(),
                                    r.rect.center(),
                                    false,
                                    left == active,
                                    Color32::from_gray(153),
                                );
                                return r.clicked();
                            }
                            let r = ui.add_sized(
                                [12., 48.],
                                egui::Button::new(arrow).fill(Color32::from_gray(74)),
                            );
                            r.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::WidgetType::Button,
                                    true,
                                    if left {
                                        "折叠或展开导航栏"
                                    } else {
                                        "折叠或展开调整栏"
                                    },
                                )
                            });
                            r.clicked()
                        })
                        .inner;
                    if hit {
                        if floating {
                            self.floating_panel = (!active).then_some(if left {
                                FloatingPanel::Navigation
                            } else {
                                FloatingPanel::Inspector
                            });
                        } else if left {
                            self.show_navigation = !navigation;
                            if single_side && self.show_navigation {
                                self.show_inspector = false;
                            }
                        } else {
                            self.show_inspector = !self.show_inspector;
                        }
                    }
                }
            }
            if let Some(panel) = self.floating_panel {
                self.floating_panel_window(ctx, panel, desk);
            }
            egui::TopBottomPanel::top("viewer_tools")
                .frame(
                    egui::Frame::new()
                        .fill(if desk { studio::BAR } else { PANEL })
                        .inner_margin(if reference {
                            egui::Margin::symmetric(16, 1)
                        } else {
                            egui::Margin::symmetric(5, 4)
                        }),
                )
                .show(ctx, |ui| {
                    if studio {
                        if desk {
                            self.context_bar(ctx, ui);
                        } else {
                            self.studio_viewer_tools(ctx, ui);
                        }
                        if self.filter_open {
                            self.review_filters(ui);
                        }
                        return;
                    }
                    ui.horizontal_wrapped(|ui| {
                        if !self.show_navigation && ui.small_button("▶ 导航").clicked() {
                            self.show_navigation = true;
                        }
                        if !self.show_inspector && ui.small_button("调整 ◀").clicked() {
                            self.show_inspector = true;
                        }
                        for mode in [
                            ViewMode::Grid,
                            ViewMode::List,
                            ViewMode::Single,
                            ViewMode::Two,
                            ViewMode::Four,
                            ViewMode::BeforeAfter,
                        ] {
                            if viewer_mode_icon(
                                ui,
                                mode,
                                self.current_view() == mode && self.reference.is_none(),
                            ) {
                                self.set_view(mode);
                            }
                        }
                        if self.reference.is_some() {
                            if ui.button("退出对比").clicked() {
                                self.pin_reference();
                            }
                        } else if ui
                            .add_enabled(self.canvas.is_some(), egui::Button::new("固定对比"))
                            .clicked()
                        {
                            self.pin_reference();
                        }
                        if ui.button("全屏").clicked() {
                            self.toggle_full_frame(ctx);
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        let mut changed = ui
                            .checkbox(&mut self.filter.pair, "合并 RAW + JPEG")
                            .changed();
                        changed |= ui.checkbox(&mut self.filter.labels[1], "红标").changed();
                        changed |= ui.checkbox(&mut self.filter.ratings[4], "三星").changed();
                        if ui.button("清除筛选").clicked() {
                            self.filter.clear();
                            changed = true;
                        }
                        ui.menu_button("筛选与排序", |ui| {
                            motion::popup_entry(ui);
                            changed |= review::menu_filters(ui, &mut self.filter);
                            let old = self.filter.format;
                            egui::ComboBox::from_id_salt("format_filter")
                                .selected_text(self.filter.format.label())
                                .show_ui(ui, |ui| {
                                    for f in [
                                        catalog::FileFormat::All,
                                        catalog::FileFormat::Raw,
                                        catalog::FileFormat::Jpeg,
                                        catalog::FileFormat::Tiff,
                                        catalog::FileFormat::Png,
                                    ] {
                                        ui.selectable_value(&mut self.filter.format, f, f.label());
                                    }
                                });
                            changed |= old != self.filter.format;
                            let old_sort = self.filter.sort;
                            egui::ComboBox::from_id_salt("photo_sort")
                                .selected_text(self.filter.sort.label())
                                .show_ui(ui, |ui| {
                                    for s in catalog::Sort::ALL {
                                        ui.selectable_value(&mut self.filter.sort, s, s.label());
                                    }
                                });
                            changed |= old_sort != self.filter.sort;
                            let old_q = self.filter.search.clone();
                            utility::text_input(
                                ui,
                                ui.make_persistent_id("photo_search"),
                                "搜索文件名",
                                &mut self.filter.search,
                            );
                            changed |= old_q != self.filter.search;
                            ui.label(format!("已选 {} 张", self.marked_paths().len()));
                            if ui.button("关闭筛选菜单").clicked() {
                                ui.close();
                            }
                        });
                        if changed {
                            self.refresh();
                        }
                        ui.separator();
                        ui.label(format!(
                            "{} 项 / {} 个文件",
                            self.visible.len(),
                            self.files.len()
                        ));
                        ui.separator();
                        if self.grid {
                            ui.add(
                                egui::Slider::new(&mut self.thumb_size, 90.0..=250.)
                                    .text("缩略图尺寸"),
                            );
                        } else {
                            self.compare_menu(ui);
                            if ui.button("适合窗口").clicked() {
                                self.fit_view();
                            }
                            if ui
                                .add_enabled(
                                    self.reference.is_none(),
                                    egui::Button::new("100% 原尺寸"),
                                )
                                .clicked()
                            {
                                self.native_view();
                            }
                            if self.native_zoom {
                                ui.weak(if self.canvas_native {
                                    format!("{:.0}% 原尺寸纹理", self.zoom * 100.)
                                } else {
                                    "正在准备原尺寸纹理/受设备限制".into()
                                });
                            }

                            ui.add(
                                egui::Slider::new(&mut self.zoom, 1.0..=5.0)
                                    .show_value(false)
                                    .clamping(egui::SliderClamping::Always),
                            );
                            ui.weak(format!("×{:.1}", self.zoom));
                        }
                    });
                });
            egui::TopBottomPanel::bottom("viewer_bottom")
                .frame(
                    egui::Frame::new()
                        .fill(if desk { studio::BAR } else { PANEL })
                        .inner_margin(if reference {
                            egui::Margin {
                                left: 25,
                                right: 25,
                                top: 5,
                                bottom: 6,
                            }
                        } else {
                            egui::Margin::same(4)
                        }),
                )
                .show(ctx, |ui| {
                    if desk {
                        self.studio_footer(ctx, ui);
                    } else {
                        self.viewer_bottom_tools(ui, ctx, reference);
                    }
                });
            let strip_fits = if self.strip_vertical {
                right_edge - left_edge >= 445.
            } else {
                ctx.available_rect().height() >= 250.
            };
            let strip_open = !self.grid
                && self.show_strip
                && strip_fits
                && !self.monitors.open(monitors::Role::Browser);
            let film_width = (((width * film_ratio).clamp(115., if studio { 290. } else { 260. })
                * (self.thumb_size / 168.))
                .clamp(90., (right_edge - left_edge - 195.).clamp(95., 365.)))
                + if reference { 10. } else { 0. };
            motion::slide_side(
                ctx,
                egui::Id::new("film-side-motion"),
                false,
                strip_open && self.strip_vertical,
                egui::SidePanel::left("film_side").exact_width(film_width),
                egui::Frame::new()
                    .fill(if desk { studio::STRIP } else { INK })
                    .inner_margin(3),
                film_width,
                |ui| {
                    ui.set_min_width((film_width - 6.).max(1.));
                    self.gallery(ui, GalleryLayout::Vertical);
                },
            );
            let film_height = if desk {
                self.film_height(ctx)
            } else {
                (125. * self.thumb_size / 168.).clamp(72., 200.)
            };
            motion::slide_bottom(
                ctx,
                egui::Id::new("film-bottom-motion"),
                strip_open && !self.strip_vertical,
                egui::TopBottomPanel::bottom("film_bottom").exact_height(film_height),
                egui::Frame::new()
                    .fill(if desk { studio::STRIP } else { INK })
                    .inner_margin(4),
                film_height,
                |ui| self.gallery(ui, GalleryLayout::Horizontal),
            );
        }
        if self.full_frame {
            self.export_bottom(ctx);
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(if components::studio(ctx) && !self.full_frame {
                        studio::CANVAS
                    } else {
                        INK
                    })
                    .inner_margin(if components::reference(ctx) {
                        egui::Margin {
                            left: 5,
                            right: 21,
                            top: 5,
                            bottom: 5,
                        }
                    } else {
                        egui::Margin::same(5)
                    }),
            )
            .show(ctx, |ui| {
                let page_reveal = motion::reveal(
                    ctx,
                    egui::Id::new("workspace-view-mode"),
                    egui::Id::new(self.current_view() as u8),
                    motion::Token::Page,
                );
                motion::probe(ctx, "workspace-page", page_reveal);
                ui.multiply_opacity(0.76 + 0.24 * page_reveal);
                if self.visible.is_empty() {
                    self.empty_gallery(ui);
                } else if self.grid {
                    if self.list_view {
                        ui.label(RichText::new(self.list_heading()).color(Color32::LIGHT_GRAY));
                        ui.separator();
                    }
                    self.gallery(
                        ui,
                        if self.list_view {
                            GalleryLayout::List
                        } else {
                            GalleryLayout::Grid
                        },
                    );
                } else if self.compare_view.is_some() {
                    self.comparison_update(ctx);
                    self.compare_area(
                        ui,
                        self.monitors
                            .split_compare(self.current_view())
                            .then_some(0),
                    );
                } else if let Some((label, reference)) = &self.reference {
                    ui.columns(2, |cols| {
                        let render_pane = |ui: &mut Ui, t: &TextureHandle, label: &str| {
                            ui.label(label);
                            ui.separator();
                            let avail = ui.available_size().max(vec2(1., 1.));
                            let native = t.size_vec2();
                            let size = native * (avail / native).min_elem() * self.zoom;
                            egui::ScrollArea::both().id_salt(label).show(ui, |ui| {
                                let (r, _) =
                                    ui.allocate_exact_size(size.max(avail), egui::Sense::hover());
                                ui.painter().image(
                                    t.id(),
                                    egui::Rect::from_center_size(r.center(), size),
                                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                                    Color32::WHITE,
                                );
                            });
                        };
                        render_pane(&mut cols[0], reference, &format!("参考 · {label}"));
                        if let Some(t) = &self.canvas {
                            render_pane(
                                &mut cols[1],
                                t,
                                &format!(
                                    "当前 · {}",
                                    self.selected.as_deref().map(name).unwrap_or_default()
                                ),
                            );
                        } else {
                            cols[1].spinner();
                        }
                    });
                } else if let Some(tex) = self.canvas.clone() {
                    if self.preview_state == PreviewState::Failed {
                        let message = if self.info.starts_with("NEF 内嵌预览") {
                            "RAW 显影失败，当前仅显示内嵌预览"
                        } else {
                            "载入失败，当前显示上一次成功的预览"
                        };
                        ui.horizontal_wrapped(|ui| {
                            ui.colored_label(ACCENT, message).on_hover_text(&self.info);
                            #[cfg(target_os = "macos")]
                            if self.mode != Mode::CoreImage
                                && self.engines.has_core_image()
                                && self.selected.as_deref().is_some_and(decode::is_raw)
                                && ui
                                    .button("切换到 Core Image")
                                    .on_hover_text("本次会话的 RAW 预览和导出将改用 macOS 显影")
                                    .clicked()
                            {
                                self.mode = Mode::CoreImage;
                                self.canvas = None;
                                self.request();
                            }
                        });
                    }
                    let available = ui.available_size().max(Vec2::splat(1.));
                    let (viewport, response) =
                        ui.allocate_exact_size(available, egui::Sense::click_and_drag());
                    let size = tex.size_vec2();
                    let source = self.original_display_size();
                    let ppp = ctx.pixels_per_point();
                    self.single_fit_percent =
                        source.map(|src| ((available / src).min_elem() * ppp * 100.).min(100.));
                    // A fitted SDK preview only needs enough genuinely developed
                    // pixels to cover the drawable area. Quantize to avoid
                    // re-opening the SDK session for tiny window changes.
                    let edge=source.map_or(2048,|src|fitted_sdk_preview_edge(available*ppp,src));
                    if self.fitted_sdk_edge!=edge {
                        self.fitted_sdk_edge=edge;
                        self.fitted_sdk_changed=std::time::Instant::now();
                    }
                    let native_source=self.shown_source.as_ref().is_some_and(|s|
                        s.fallback.is_none() && s.provider=="local RGB16 worker");
                    if native_source && self.preview_state==PreviewState::Ready && !self.native_zoom
                        && !self.embedded && self.zoom<=1.001 && self.fixed_zoom_percent.is_none()
                        && edge>size.max_elem() as u32+2 {
                        let elapsed=self.fitted_sdk_changed.elapsed();
                        let delay=std::time::Duration::from_millis(180);
                        if elapsed>=delay {
                            self.request();
                        } else {
                            ctx.request_repaint_after(delay-elapsed);
                        }
                    }
                    let shown_size = |ws: &Self| {
                        if ws.native_zoom
                            && ws.preview_state != PreviewState::Failed
                            && let Some(src) = source
                        {
                            src * (ws.zoom / ppp)
                        } else if let (Some(percent), Some(src)) = (ws.fixed_zoom_percent, source) {
                            size * (src.x / size.x) * (percent / 100.) / ppp
                        } else {
                            size * (available / size)
                                .min_elem()
                                .min(source.map_or(1. / ppp, |src| src.x / size.x / ppp))
                                * ws.zoom
                        }
                    };
                    let shift = ui.input(|i| viewer_shift_preview(i.modifiers));
                    if !shift
                        && let Some((native, fixed, factor, center)) = self.shift_restore.take()
                    {
                        self.zoom_anchor = None;
                        if self.native_zoom != native {
                            self.native_zoom = native;
                            self.request();
                        }
                        self.fixed_zoom_percent = fixed;
                        self.zoom = factor;
                        self.single_center = center;
                    }
                    let mut shown = shown_size(self);
                    let mut trace_event: Option<(&str, Option<ZoomAnchor>)> = None;
                    if let Some(anchor) = self.zoom_anchor.take() {
                        self.single_center = anchor.center(shown, available);
                    }
                    self.single_center = single_center(self.single_center, shown, available);
                    let mut image_rect = single_image_rect(viewport, shown, self.single_center);
                    let fitted_size = size
                        * (available / size)
                            .min_elem()
                            .min(source.map_or(1. / ppp, |src| src.x / size.x / ppp));
                    let plain = self.canvas_tool == CanvasTool::None
                        && self.review_selection.is_none()
                        && !self.preference_dialog
                        && self.export_dialog.is_none()
                        && !self.utility.dialog_open()
                        && !self.curve_popup;
                    let inside = ui
                        .input(|i| i.pointer.hover_pos())
                        .filter(|p| viewport.contains(*p));
                    let on_image = inside.filter(|p| image_rect.contains(*p));
                    // Read current native pointer only on wheel frames, not every
                    // repaint. The client coordinates are physical pixels and use
                    // the same egui scale as the viewport.
                    #[cfg(target_os = "windows")]
                    let wheel_pointer = if ui.input(|i| {
                        i.events
                            .iter()
                            .any(|event| matches!(event, egui::Event::MouseWheel { .. }))
                    }) {
                        nefkon_desktop::window_pointer_client("NefKon   /   影像工作区")
                            .map(|[x, y]| ctx.viewport_rect().min + vec2(x as f32, y as f32) / ppp)
                    } else {
                        None
                    };
                    #[cfg(not(target_os = "windows"))]
                    let wheel_pointer = None;
                    let wheel_on_image =
                        viewer_wheel_point(on_image, wheel_pointer, viewport, image_rect);
                    if plain {
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Button,
                                true,
                                "照片画布，点击切换原尺寸",
                            )
                        });
                        if let Some(pt) = wheel_on_image
                            && !egui::Popup::is_any_open(ctx)
                        {
                            let anchor = image_anchor(pt, image_rect, viewport);
                            // Physical wheels zoom. On macOS keep precise two-finger Point scroll as pan;
                            // pinch is explicit magnification. No canvas ScrollArea/kinetic double-pan.
                            let (ratio, pan) = ui.input_mut(|i| {
                                let (ratio, pan, used) = viewer_wheel(
                                    &i.events,
                                    i.modifiers,
                                    cfg!(target_os = "macos"),
                                    true,
                                );
                                if used {
                                    i.raw_scroll_delta = Vec2::ZERO;
                                    i.smooth_scroll_delta = Vec2::ZERO;
                                }
                                (ratio, pan)
                            });
                            if (ratio - 1.).abs() > 1e-5
                                && components::first_action(ctx, response.id.with("wheel"))
                            {
                                self.single_wheel_zoom(
                                    ratio.clamp(0.25, 4.),
                                    shown,
                                    available,
                                    source,
                                    ppp,
                                    anchor,
                                );
                                trace_event = Some(("wheel", Some(anchor)));
                                ctx.request_repaint();
                            } else if pan != Vec2::ZERO
                                && components::first_action(ctx, response.id.with("pan"))
                            {
                                self.single_center =
                                    single_drag(self.single_center, pan, shown, available);
                            }
                            if shift
                                && self.shift_restore.is_none()
                                && source.is_some_and(|src| {
                                    (shown.x * ppp / src.x * 100. - 100.).abs() > 0.1
                                })
                            {
                                self.shift_restore = Some((
                                    self.native_zoom,
                                    self.fixed_zoom_percent,
                                    self.zoom,
                                    self.single_center,
                                ));
                                self.zoom_anchor = Some(anchor);
                                self.native_view();
                            }
                        }
                        let pt = on_image.or_else(|| {
                            response
                                .clicked()
                                .then_some(image_rect.center())
                                .filter(|_| response.interact_pointer_pos().is_none())
                        });
                        if !shift
                            && response.clicked()
                            && !response.double_clicked()
                            && components::first_action(ctx, response.id.with("click"))
                            && let Some(pt) = pt
                        {
                            if self.detail_canvas_pick(pt,image_rect) {
                                ctx.request_repaint();
                            } else if self.loupe.active() {
                                self.loupe.pin(pt, image_rect);
                            } else if shown.x > fitted_size.x * 1.001 {
                                self.fit_view();
                                trace_event = Some(("fit", None));
                            } else {
                                let anchor = image_anchor(pt, image_rect, viewport);
                                self.zoom_anchor = Some(anchor);
                                self.native_view();
                                trace_event = Some(("click", Some(anchor)));
                            }
                        }
                        if response.dragged()
                            && components::first_action(ctx, response.id.with("drag"))
                        {
                            self.zoom_anchor = None;
                            let delta = viewer_drag_delta(ui, &response);
                            self.single_center =
                                single_drag(self.single_center, delta, shown, available);
                            trace_event = Some(("drag", None));
                        }
                        // Apply interactive state in this same frame, before painting and updating percent.
                        shown = shown_size(self);
                        if let Some(anchor) = self.zoom_anchor.take() {
                            self.single_center = anchor.center(shown, available);
                        }
                        self.single_center = single_center(self.single_center, shown, available);
                        image_rect = single_image_rect(viewport, shown, self.single_center);
                        let cursor = if self.loupe.active() || self.detail_picking() {
                            egui::CursorIcon::Crosshair
                        } else if response.dragged() {
                            egui::CursorIcon::Grabbing
                        } else if shown.x > fitted_size.x * 1.001 {
                            egui::CursorIcon::ZoomOut
                        } else {
                            egui::CursorIcon::ZoomIn
                        };
                        if on_image.is_some() {
                            let hover = response.clone().on_hover_cursor(cursor);
                            if self.detail_picking() {
                                hover.on_hover_text("单击照片选择细节检视区域，不改变当前缩放");
                            } else if !self.loupe.active() && !ui.input(|i| i.key_down(Key::Backslash)) {
                                hover.on_hover_text("点击切换原尺寸；滚轮缩放；拖动平移；Shift 暂看细节；按住反斜杠查看调整前");
                            }
                        }
                    }
                    if let Some((event, anchor)) = trace_event
                        && let Some(path) = std::env::var_os("NEFKON_VIEWER_TRACE")
                    {
                        let a = anchor
                            .map(|a| {
                                format!(
                                    "{},{},{},{}",
                                    a.photo.x, a.photo.y, a.viewport.x, a.viewport.y
                                )
                            })
                            .unwrap_or_default();
                        if let Ok(mut f) = std::fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(path)
                        {
                            use std::io::Write;
                            let _ = writeln!(
                                f,
                                "{event},{},{},{},{},{},{},{},{},{},{},{ppp},{a}",
                                shown.x,
                                shown.y,
                                available.x,
                                available.y,
                                self.single_center.x,
                                self.single_center.y,
                                image_rect.min.x,
                                image_rect.min.y,
                                viewport.min.x,
                                viewport.min.y
                            );
                        }
                    }
                    let percent = source.map(|src| shown.x * ppp / src.x * 100.);
                    if self
                        .shown_percent
                        .zip(percent)
                        .is_none_or(|(a, b)| (a - b).abs() > 0.02)
                        && self.shown_percent != percent
                    {
                        self.shown_percent = percent;
                        ctx.request_repaint();
                    }
                    let visual_rect = motion::viewer_rect(
                        ctx,
                        egui::Id::new("single-view-motion"),
                        image_rect,
                        trace_event.is_some_and(|(kind, _)| matches!(kind, "click" | "fit")),
                        response.dragged()
                            || trace_event
                                .is_some_and(|(kind, _)| matches!(kind, "wheel" | "drag"))
                            || !plain,
                    );
                    let painter = ui.painter().with_clip_rect(viewport);
                    let entry = motion::reveal(
                        ctx,
                        egui::Id::new("viewer-photo-entry"),
                        egui::Id::new((&self.selected, self.current_view() as u8)),
                        motion::Token::Image,
                    );
                    let feedback = if self.preview_state == PreviewState::Loading
                        && self.changed.elapsed().as_secs_f32() < 3.
                        && !self.native_zoom && self.fixed_zoom_percent.is_none()
                        && self.zoom <= 1.001
                        && !self.embedded && self.canvas_tool == CanvasTool::None
                        && !self.loupe.active() && !self.ai_initial_busy()
                        && matches!(self.mode,Mode::Auto|Mode::AlternateRequired)
                        && self.shown_source.as_ref().is_some_and(|s|s.provider == "local RGB16 worker" && s.fallback.is_none())
                        && !ui.input(|i| i.key_down(Key::Backslash))
                        && let Some(path)=self.selected.as_ref()
                        && let Some(src)=self.preview_pixels.as_ref()
                        && let Some(edit)=self.edits.get(path)
                        && let Some(delta)=exposure_feedback::delta(self.shown_edits,*edit)
                    {
                        if self.exposure_feedback.as_ref().is_none_or(|(id,_)|*id!=self.id) {
                            let image=exposure_feedback::image(src,delta);
                            if let Some((id,texture)) = &mut self.exposure_feedback
                                && texture.size() == image.size
                            {
                                texture.set_partial([0,0],image,egui::TextureOptions::LINEAR);
                                *id=self.id;
                            } else {
                                let texture=ctx.load_texture("transient-exposure-feedback",image,egui::TextureOptions::LINEAR);
                                self.exposure_feedback=Some((self.id,texture));
                            }
                            ctx.request_repaint_after(std::time::Duration::from_secs(3));
                            if std::env::var_os("NEFKON_PREVIEW_TRACE").is_some() {
                                jobs::preview_trace("feedback",self.id,path,"fitted exposure feedback; verified frame pending");
                            }
                        }
                        self.exposure_feedback.as_ref().map(|(_,texture)|texture.id())
                    } else {
                        self.exposure_feedback=None;
                        None
                    };
                    painter.image(
                        feedback.unwrap_or(tex.id()),
                        visual_rect,
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                        Color32::from_white_alpha((255. * (0.75 + 0.25 * entry)) as u8),
                    );
                    if feedback.is_some() {
                        painter.text(viewport.left_bottom()+vec2(10.,-10.),
                            egui::Align2::LEFT_BOTTOM,"快速预览 · 原厂显影中",
                            egui::FontId::proportional(11.),Color32::from_gray(200));
                    }
                    viewer_marks(
                        &painter,
                        visual_rect,
                        self.meta.as_ref(),
                        &self.shown_edits,
                        self.show_grid,
                        self.show_focus,
                        self.show_focus_box,
                        self.show_focus_center,
                    );
                    if self.ai_initial_busy() {
                        let card = egui::Rect::from_center_size(viewport.center(), vec2(246., 68.));
                        painter.rect_filled(
                            card,
                            8.,
                            Color32::from_rgba_unmultiplied(25, 27, 30, 232),
                        );
                        painter.text(
                            card.left_top() + vec2(14., 15.),
                            egui::Align2::LEFT_TOP,
                            "正在去杂色",
                            egui::FontId::proportional(14.),
                            Color32::WHITE,
                        );
                        let rail = egui::Rect::from_min_size(
                            card.left_bottom() + vec2(14., -20.),
                            vec2(card.width() - 28., 6.),
                        );
                        painter.rect_filled(rail, 3., Color32::from_gray(72));
                        if let Some((
                            _,
                            nefkon_core::engine::AiProgress::Inference {
                                done,
                                total: Some(total),
                            },
                        )) = self.ai_progress
                            && total > 0
                        {
                            let fraction = (done as f32 / total as f32).clamp(0., 1.);
                            let fill = egui::Rect::from_min_size(
                                rail.min,
                                vec2(rail.width() * fraction, rail.height()),
                            );
                            painter.rect_filled(fill, 3., ACCENT);
                            painter.text(
                                card.right_top() + vec2(-14., 16.),
                                egui::Align2::RIGHT_TOP,
                                format!("{:.0}%", fraction * 100.),
                                egui::FontId::proportional(12.),
                                Color32::LIGHT_GRAY,
                            );
                        } else {
                            painter.text(
                                card.right_top() + vec2(-14., 16.),
                                egui::Align2::RIGHT_TOP,
                                "整张照片",
                                egui::FontId::proportional(11.),
                                Color32::LIGHT_GRAY,
                            );
                        }
                    }
                    if plain && !self.ai_initial_busy() {
                        self.draw_loupe(ui, &tex, viewport, visual_rect, response.hovered());
                    }
                    // Every edit tool keeps its original image coordinates, clipped to the canvas viewport.
                    ui.scope(|ui| {
                        ui.set_clip_rect(viewport.intersect(ui.clip_rect()));
                        if !self.ai_initial_busy() {
                            self.canvas_interaction(ui, image_rect, &response);
                        }
                    });
                    if self.viewer_histogram {
                        let caption = if self.preview_state != PreviewState::Ready { "已显示帧 RGB" }
                            else if self.loupe.active() || loupe::held_before_key(ctx) { "调整后 RGB" }
                            else { "当前预览 RGB" };
                        viewer_hist(ui, viewport, &self.histogram, self.viewer_channel, caption);
                    }
                    if self.show_overlay {
                        shooting::card(ui, viewport, self.meta.as_ref(), 0);
                    }
                } else if self.preview_state == PreviewState::Loading
                    && let Some(texture) = self.selected.as_deref().and_then(|p| self.thumbs.get(p))
                {
                    // Visual feedback only. Do not enable sampling/zoom or signal RAW readiness.
                    let area = ui.available_rect_before_wrap();
                    let size = texture.size_vec2();
                    let scale = (area.size() / size).min_elem().min(4.);
                    ui.painter().image(
                        texture.id(),
                        egui::Rect::from_center_size(area.center(), size * scale),
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                        Color32::WHITE,
                    );
                    ui.painter().text(
                        area.left_top() + vec2(10., 10.),
                        egui::Align2::LEFT_TOP,
                        "缩略图 · 正在载入预览…",
                        egui::FontId::proportional(13.),
                        Color32::LIGHT_GRAY,
                    );
                } else {
                    ui.centered_and_justified(|ui| {
                        if self.info.is_empty() {
                            ui.spinner();
                        } else {
                            ui.label(&self.info);
                        }
                    });
                }
            });
        #[cfg(target_os = "windows")]
        if !self.full_frame {
            startup_trace("resize edges enter");
            window_chrome::resize_edges(ctx);
            startup_trace("resize edges exit");
        }
        if self.full_frame {
            self.full_frame_bars(ctx);
        }
        if motion::window_retained(ctx, egui::Id::new("tone-curve-window"), self.curve_popup) {
            let mut open = self.curve_popup;
            let interactive = open;
            if let Some(path) = self.selected.clone() {
                let mut e = self.edits.get(&path).copied().unwrap_or_default();
                let before = e;
                egui::Window::new("自定义色调曲线（独立）")
                    .open(&mut open)
                    .default_width(340.)
                    .show(ctx, |ui| {
                        if !interactive {
                            ui.disable();
                        }
                        self.curve_editor(ui, &mut e);
                    });
                let held = ctx.input(|i| i.pointer.primary_down());
                if !held && let Some(h) = self.history.get_mut(&path) {
                    h.gesture = false;
                }
                if interactive && before != e {
                    self.change_edit_gesture(ctx, e, held);
                }
            } else {
                open = false;
            }
            self.curve_popup = open;
        }
        self.show_review_selection(ctx);
        self.culling_window(ctx);
        self.desktop_windows(ctx);
        self.thumbs.end_frame(self.selected.as_deref());
        self.show_quick_export(ctx);
        self.sidecar_window(ctx);
        self.grade_window(ctx);
        self.preferences_ui(ctx);
        let visible: Vec<_> = if self.utility.needs_paths() {
            self.visible.iter().map(|v| v.path.clone()).collect()
        } else {
            Vec::new()
        };
        if let Some(action) = self.utility.show(
            ctx,
            self.active_album.is_none().then_some(utility::FolderView {
                root: &self.current_dir,
                recursive: self.browser.recursive(),
                scanning: self.browser.scanning(),
            }),
            self.selected.as_deref(),
            &visible,
            &self.marked,
            &self.edits,
            self.mode,
            &self.engines,
        ) {
            match action {
                utility::Action::StartSlides(settings) => self.start_slides(ctx, settings),
                utility::Action::ShowSubfolders(true) => self.start_subfolders(ctx, false),
                utility::Action::ShowSubfolders(false) => self.stop_subfolders(),
                utility::Action::OpenFolder(path) => self.open(path),
                utility::Action::Relocated(moved) => {
                    let mut changed = false;
                    for (old, path) in &moved {
                        changed |= self.album_book.relocate(old, path);
                    }
                    if changed && !self.save_albums() {
                        self.utility.album_warning(&self.status);
                    }
                    if let Some((_, path)) = moved.into_iter().next() {
                        self.open(path);
                    }
                }
            }
        }
        if self.startup_full
            && (self.canvas.is_some() || self.preview_state == PreviewState::Failed)
            && self.comparison_ready()
        {
            self.startup_full = false;
            self.toggle_full_frame(ctx);
            self.capture_last = std::time::Instant::now();
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
            return;
        }
        if self.capture_menu {
            if egui::Popup::is_any_open(ctx) {
                self.capture_open_menu(ctx);
            }
            return;
        }
        let empty_ready =
            !self.browser.opening() && self.files.is_empty() && self.selected.is_none();
        if self.capture.is_some()
            && !self.startup_full
            && self.capture_last.elapsed() > std::time::Duration::from_millis(450)
            && (!self.capture_sent
                || self.capture_last.elapsed() > std::time::Duration::from_secs(3))
            && self.capture_attempts < 6
            && (empty_ready
                || (self.preview_state == PreviewState::Failed
                    && self.comparison_ready()
                    && self.capture_last.elapsed() > std::time::Duration::from_secs(1))
                || (self.canvas.is_some()
                    && self.comparison_ready()
                    && (self.thumbs.viewport_ready(&self.visible)
                        || self.changed.elapsed() > std::time::Duration::from_secs(7))
                    && self
                        .selected
                        .as_ref()
                        .is_some_and(|p| self.thumbs.get(p).is_some())
                    && (self.info.starts_with("RAW 显影")
                        || self.embedded
                        || self.selected.as_ref().is_some_and(|p| !decode::is_raw(p)))))
        {
            self.capture_sent = true;
            self.capture_attempts += 1;
            self.capture_last = std::time::Instant::now();
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        } else if self.capture.is_some() {
            if self.capture_exit && self.capture_last.elapsed() > std::time::Duration::from_secs(30)
            {
                eprintln!("截图超时：{}", self.info);
                self.capture = None;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else if self.capture_attempts < 6 || self.capture_exit {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn late_ai_result_cannot_change_newer_photo_or_same_photo_edit_and_recipe() {
        fn frame(color: Color32, label: &str) -> jobs::Frame {
            jobs::Frame {
                image: Arc::new(egui::ColorImage::filled([2, 1], color)),
                histogram: Box::new([[0; 256]; 3]),
                label: label.into(),
                native: false,
                source_dimensions: None,
                resolved_edits: None,
                source: None,
                stamp: None,
                mask_preview: None,
            }
        }
        for switch_photo in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let a = dir.path().join("A.NEF");
            let b = dir.path().join("B.NEF");
            std::fs::write(&a, b"disposable A").unwrap();
            std::fs::write(&b, b"disposable B").unwrap();
            let ctx = Context::default();
            let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
            let (send, receive) = std::sync::mpsc::channel();
            ws.jobs.events = receive;
            for path in [&a, &b] {
                let (snap, edit) = nefkon_core::recipe::load(path).unwrap();
                ws.snapshots.insert(path.clone(), snap);
                ws.edits.insert(path.clone(), edit.unwrap_or_default());
            }
            ws.select(Some(a.clone()));
            let before = Edits::default();
            let target = Edits {
                ai_denoise: 50,
                ai_last_amount: 50,
                ..before
            };
            ws.begin_ai(&ctx, before, target);
            let earlier = ws.id;
            assert!(ws.ai_pending.is_some());
            let selected = if switch_photo {
                ws.select(Some(b.clone()));
                b.clone()
            } else {
                a.clone()
            };
            let latest = Edits {
                ev: 1.4,
                rating: 3,
                ..before
            };
            ws.change_edit(&ctx, latest);
            let newer = ws.id;
            assert!(newer > earlier);
            send.send(Event::Preview(
                newer,
                selected.clone(),
                frame(Color32::RED, "newer"),
                Box::new(latest),
                PreviewState::Ready,
            ))
            .unwrap();
            ws.receive(&ctx);
            assert_eq!(ws.selected.as_ref(), Some(&selected));
            assert_eq!(ws.shown_edits, latest);
            assert_eq!(ws.info, "newer");
            assert!(ws.flush());
            let history = ws.history.get(&selected).unwrap().undo.clone();
            let dirty = ws.dirty.clone();
            let (_, saved_before) = nefkon_core::recipe::load(&selected).unwrap();
            assert_eq!(saved_before, Some(latest));
            // Deterministic order: A is delivered only after B and its save finish.
            send.send(Event::AiProgress(
                earlier,
                nefkon_core::engine::AiProgress::Finishing,
            ))
            .unwrap();
            send.send(Event::Preview(
                earlier,
                a.clone(),
                frame(Color32::BLUE, "stale"),
                Box::new(target),
                PreviewState::Ready,
            ))
            .unwrap();
            send.send(Event::Failed(earlier, "late failure".into()))
                .unwrap();
            ws.receive(&ctx);
            assert_eq!(ws.selected.as_ref(), Some(&selected));
            assert_eq!(ws.info, "newer");
            assert_eq!(ws.shown_edits, latest);
            assert_eq!(ws.preview_pixels.as_ref().unwrap().pixels[0], Color32::RED);
            assert_eq!(ws.edits[&selected], latest);
            assert_eq!(ws.history[&selected].undo, history);
            assert_eq!(ws.dirty, dirty);
            assert!(ws.ai_pending.is_none());
            assert!(ws.ai_error.is_none());
            assert!(ws.flush());
            assert_eq!(
                nefkon_core::recipe::load(&selected).unwrap().1,
                Some(latest)
            );
            if switch_photo {
                assert!(nefkon_core::recipe::load(&a).unwrap().1.is_none());
            }
            assert_eq!(std::fs::read(&a).unwrap(), b"disposable A");
            assert_eq!(std::fs::read(&b).unwrap(), b"disposable B");
        }
    }
    #[test]
    fn pending_ai_cannot_commit_an_obsolete_id_photo_or_edit() {
        let path = PathBuf::from("public.NEF");
        let before = Edits::default();
        let target = Edits {
            ai_denoise: 50,
            ai_last_amount: 50,
            ..before
        };
        let pending = PendingAi {
            path: path.clone(),
            before,
            target,
            id: 17,
            native_requested: false,
            previous_ready: false,
        };
        assert!(pending.matches_completed(17, Some(&path), before, &target));
        assert!(!pending.matches_completed(16, Some(&path), before, &target));
        assert!(!pending.matches_completed(17, None, before, &target));
        let changed = Edits { ev: 1., ..before };
        assert!(!pending.matches_completed(17, Some(&path), changed, &target));
        assert!(!pending.matches_completed(17, Some(&path), before, &before));
        assert!(!pending.matches_completed(
            17,
            Some(&path),
            before,
            &Edits {
                ai_denoise: 70,
                ..target
            }
        ));
        assert!(pending.matches_completed(
            17,
            Some(&path),
            Edits {
                rating: 4,
                ..before
            },
            &target
        ));
    }
    #[test]
    fn ai_checkbox_progress_cancel_and_amount_only_after_result_in_both_layouts() {
        use egui::{Event, Modifiers, PointerButton, RawInput};
        for layout in [AdjustmentLayout::Workshop, AdjustmentLayout::Lightroom] {
            let ctx = Context::default();
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("fixture.NEF");
            std::fs::write(&path, b"isolated fixture").unwrap();
            let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
            ws.selected = Some(path.clone());
            ws.adjustment_layout = layout;
            ws.preview_state = PreviewState::Ready;
            ws.canvas = Some(ctx.load_texture(
                "fixture",
                egui::ColorImage::new([1, 1], vec![Color32::BLACK]),
                egui::TextureOptions::LINEAR,
            ));
            let mut edit = Edits::default();
            let mut time = 0.;
            let mut frame = |ws: &mut Workspace, edit: &mut Edits, events| {
                time += 0.075;
                ctx.run(
                    RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(340., 420.),
                        )),
                        time: Some(time),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .show(ctx, |ui| ws.ai_denoise_controls(ui, edit, true, false));
                    },
                )
            };
            let flag = || {
                ctx.data(|d| d.get_temp::<bool>(egui::Id::new("ai-amount-visible")))
                    .unwrap_or(false)
            };
            let rect = |key| {
                ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new(key)))
                    .unwrap()
            };
            let press = |pos, pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            let _ = frame(&mut ws, &mut edit, vec![]);
            assert!(!flag() && ws.ai_pending.is_none() && edit.ai_denoise == 0);
            let checkbox = rect("ai-check-rect").center();
            let _ = frame(
                &mut ws,
                &mut edit,
                vec![Event::PointerMoved(checkbox), press(checkbox, true)],
            );
            let _ = frame(&mut ws, &mut edit, vec![press(checkbox, false)]);
            assert!(ws.ai_pending.is_some());
            assert_eq!(edit.ai_denoise, 0);
            let _ = frame(&mut ws, &mut edit, vec![]);
            assert!(!flag());
            let cancel = rect("ai-cancel-rect").center();
            let _ = frame(
                &mut ws,
                &mut edit,
                vec![Event::PointerMoved(cancel), press(cancel, true)],
            );
            let _ = frame(&mut ws, &mut edit, vec![press(cancel, false)]);
            assert!(ws.ai_pending.is_none());
            assert_eq!(edit.ai_denoise, 0);
            // Simulate complete pixels already accepted by receive(), which is tested separately.
            edit.ai_denoise = 50;
            edit.ai_last_amount = 50;
            ws.shown_edits = edit;
            ws.preview_state = PreviewState::Ready;
            let _ = frame(&mut ws, &mut edit, vec![]);
            assert!(flag());
            let checkbox = rect("ai-check-rect").center();
            let _ = frame(
                &mut ws,
                &mut edit,
                vec![Event::PointerMoved(checkbox), press(checkbox, true)],
            );
            let _ = frame(&mut ws, &mut edit, vec![press(checkbox, false)]);
            assert_eq!(edit.ai_denoise, 0);
            assert!(!flag());
            assert_eq!(std::fs::read(path).unwrap(), b"isolated fixture");
        }
    }
    #[test]
    fn failed_existing_ai_recipe_can_be_turned_off_even_without_ready_preview() {
        use egui::{Event, Modifiers, PointerButton, RawInput};
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fixture.NEF");
        std::fs::write(&path, b"test").unwrap();
        let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
        ws.selected = Some(path.clone());
        ws.preview_state = PreviewState::Failed;
        ws.canvas = None;
        let mut edit = Edits {
            ai_denoise: 65,
            ai_last_amount: 65,
            ..Default::default()
        };
        ws.ai_error = Some((path, edit, "model missing".into()));
        let mut time = 0.;
        let mut frame = |ws: &mut Workspace, edit: &mut Edits, events| {
            time += 0.08;
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(340., 160.),
                    )),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| ws.ai_denoise_controls(ui, edit, true, false));
                },
            );
        };
        frame(&mut ws, &mut edit, vec![]);
        let pt = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("ai-failed-off-rect")))
            .unwrap()
            .center();
        let press = |pressed| Event::PointerButton {
            pos: pt,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(
            &mut ws,
            &mut edit,
            vec![Event::PointerMoved(pt), press(true)],
        );
        frame(&mut ws, &mut edit, vec![press(false)]);
        assert_eq!(edit.ai_denoise, 0);
        assert_eq!(edit.ai_last_amount, 65);
        assert!(ws.ai_error.is_none());
    }
    #[test]
    fn ai_checkbox_off_stays_zero_even_in_same_frame_as_amount() {
        use egui::{Event, Modifiers, PointerButton, RawInput};
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
        ws.selected = Some(dir.path().join("public-test.NEF"));
        let mut edit = Edits {
            ai_denoise: 70,
            ai_last_amount: 70,
            ai_detail: 15,
            ..Default::default()
        };
        ws.shown_edits = edit;
        ws.preview_state = PreviewState::Ready;
        ws.canvas = Some(ctx.load_texture(
            "test",
            egui::ColorImage::new([1, 1], vec![Color32::BLACK]),
            egui::TextureOptions::LINEAR,
        ));
        let point = egui::pos2(16., 18.);
        for (n, events) in [
            vec![Event::PointerMoved(point)],
            vec![Event::PointerButton {
                pos: point,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
            vec![Event::PointerButton {
                pos: point,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        ]
        .into_iter()
        .enumerate()
        {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(340., 420.),
                    )),
                    time: Some(n as f64 / 60.),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| ws.ai_denoise_controls(ui, &mut edit, true, false));
                },
            );
        }
        assert_eq!(edit.ai_denoise, 0);
        assert_eq!(edit.ai_last_amount, 70);
    }
    #[test]
    fn shift_preview_is_standalone_and_pinch_routes_on_windows() {
        assert!(viewer_shift_preview(egui::Modifiers::SHIFT));
        assert!(!viewer_shift_preview(egui::Modifiers {
            shift: true,
            ctrl: true,
            ..Default::default()
        }));
        assert!(!viewer_shift_preview(egui::Modifiers {
            shift: true,
            alt: true,
            ..Default::default()
        }));
        let pinch = [egui::Event::Zoom(1.2)];
        assert_eq!(
            viewer_wheel(&pinch, egui::Modifiers::NONE, false, true),
            (1.2, Vec2::ZERO, true)
        );
        assert_eq!(
            viewer_wheel(&pinch, egui::Modifiers::NONE, false, false),
            (1., Vec2::ZERO, false)
        );
    }
    #[test]
    fn wheel_route_rejects_stale_queued_canvas_hover_and_uses_native_anchor() {
        let canvas = egui::Rect::from_min_size(egui::pos2(200., 100.), vec2(500., 400.));
        let image = canvas.expand(100.);
        let stale = Some(egui::pos2(300., 250.));
        let sidebar = Some(egui::pos2(780., 250.));
        assert_eq!(viewer_wheel_point(stale, sidebar, canvas, image), None);
        let actual = Some(egui::pos2(590., 320.));
        assert_eq!(viewer_wheel_point(stale, actual, canvas, image), actual);
        assert_eq!(viewer_wheel_point(None, actual, canvas, image), actual);
        assert_eq!(viewer_wheel_point(stale, None, canvas, image), stale);
    }
    #[test]
    fn ai_retry_preserves_new_adjustments_and_review() {
        let current = Edits {
            ev: 1.1,
            rating: 4,
            label: 2,
            ..Default::default()
        };
        let failed = Edits {
            ev: -0.5,
            ai_denoise: 50,
            ai_last_amount: 50,
            ai_detail: 15,
            ..Default::default()
        };
        let retry = ai_retry_target(current, failed);
        assert_eq!(retry.ev, 1.1);
        assert_eq!(retry.rating, 4);
        assert_eq!(retry.label, 2);
        assert_eq!(retry.ai_denoise, 50);
    }
    #[test]
    fn viewer_wheel_only_consumes_canvas_and_preserves_mac_precise_pan() {
        let wheel = [egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(0., 1.),
            modifiers: egui::Modifiers::NONE,
        }];
        assert_eq!(
            viewer_wheel(&wheel, egui::Modifiers::NONE, false, false),
            (1., Vec2::ZERO, false)
        );
        let (factor, pan, used) = viewer_wheel(&wheel, egui::Modifiers::NONE, false, true);
        assert!(used && factor > 1. && pan == Vec2::ZERO);
        let point = [egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(17., -25.),
            modifiers: egui::Modifiers::NONE,
        }];
        assert_eq!(
            viewer_wheel(&point, egui::Modifiers::NONE, true, true),
            (1., vec2(17., -25.), true)
        );
        assert_eq!(
            viewer_wheel(&point, egui::Modifiers::SHIFT, false, true),
            (1., Vec2::ZERO, false)
        );
    }
    #[test]
    fn viewer_real_egui_pointer_frames_accumulate_drag_without_jump() {
        use egui::{Event, Modifiers, PointerButton, RawInput};
        let ctx = Context::default();
        let start = egui::pos2(120., 100.);
        let mut displacement = Vec2::ZERO;
        let frames = [
            vec![Event::PointerMoved(start)],
            vec![Event::PointerButton {
                pos: start,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
            vec![Event::PointerMoved(start + vec2(20., -10.))],
            vec![Event::PointerMoved(start + vec2(45., -10.))],
            vec![Event::PointerMoved(start + vec2(60., -10.))],
        ];
        for (n, events) in frames.into_iter().enumerate() {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(400., 300.),
                    )),
                    time: Some(n as f64 / 60.),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (_, r) =
                            ui.allocate_exact_size(vec2(350., 250.), egui::Sense::click_and_drag());
                        if r.dragged() {
                            displacement += viewer_drag_delta(ui, &r);
                        }
                    });
                },
            );
        }
        assert!(
            (displacement - vec2(60., -10.)).length() < 0.01,
            "{displacement:?}"
        );
    }
    #[test]
    #[ignore = "requires NEFKON_BENCH_NEF public/sample RAW and configured local RawNIND model"]
    fn ai_gui_pipeline_cold_and_hot_real_raw() {
        use nefkon_core::engine::{AiControl, AiProgress, Quality};
        use std::cell::RefCell;
        let path = PathBuf::from(std::env::var_os("NEFKON_BENCH_NEF").expect("explicit sample"));
        let hash = std::fs::read(&path).unwrap();
        let registry = Registry::default();
        let collected = RefCell::new(Vec::new());
        let report = |p| {
            collected.borrow_mut().push(p);
        };
        let control = AiControl {
            cancelled: &|| false,
            progress: &report,
        };
        let mut first = None;
        for amount in [50_u8, 70, 30] {
            collected.borrow_mut().clear();
            let edit = Edits {
                ai_denoise: amount,
                ai_detail: 15,
                ..Default::default()
            };
            let t = std::time::Instant::now();
            let selection = registry.select(Mode::Independent, &path, &edit).unwrap();
            assert_eq!(selection.source.provider, "RawNIND AI");
            let prepared = selection
                .prepare_for_view_controlled(&path, Quality::Preview(2048), &control)
                .unwrap();
            let rgb = prepared.render(&edit).unwrap();
            let states = collected.borrow();
            println!(
                "AI_REAL amount={amount} seconds={:.3} progress={states:?}",
                t.elapsed().as_secs_f64()
            );
            if let Some(base) = first.as_ref() {
                assert!(states.contains(&AiProgress::Cached));
                assert!(
                    !states
                        .iter()
                        .any(|p| matches!(p, AiProgress::Inference { total: Some(_), .. }))
                );
                assert_ne!(base, &rgb);
            } else {
                assert!(states.iter().any(
                    |p| matches!(p,AiProgress::Inference{done,total:Some(total)} if done==total)
                ));
                first = Some(rgb);
            }
        }
        assert_eq!(std::fs::read(&path).unwrap(), hash);
    }
    #[test]
    #[ignore = "requires NEFKON_BENCH_NEF public/sample RAW and configured local RawNIND model"]
    fn ai_gui_pipeline_real_raw_cancellation() {
        use nefkon_core::engine::{AiControl, AiProgress, Quality};
        use std::cell::Cell;
        let path = PathBuf::from(std::env::var_os("NEFKON_BENCH_NEF").expect("explicit sample"));
        let hash = std::fs::read(&path).unwrap();
        let registry = Registry::default();
        let cancel = Cell::new(false);
        let report = |p| {
            if matches!(p,AiProgress::Inference{done,total:Some(_)} if done>0) {
                cancel.set(true);
                println!("AI_REAL cancelled at {p:?}");
            }
        };
        let control = AiControl {
            cancelled: &|| cancel.get(),
            progress: &report,
        };
        let edit = Edits {
            ai_denoise: 50,
            ai_detail: 15,
            ..Default::default()
        };
        let selected = registry.select(Mode::Independent, &path, &edit).unwrap();
        assert!(
            selected
                .prepare_for_view_controlled(&path, Quality::Preview(2048), &control)
                .is_err()
        );
        assert!(cancel.get());
        assert_eq!(std::fs::read(&path).unwrap(), hash);
    }
    #[test]
    fn ai_cancel_retains_completed_native_source_not_an_approximation_label() {
        let ctx = Context::default();
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("sample.NEF");
        std::fs::write(&path, b"fixture").unwrap();
        let mut ws = Workspace::new(&ctx, temp.path().to_owned(), Mode::Auto, None);
        ws.selected = Some(path);
        ws.canvas = Some(ctx.load_texture(
            "before",
            egui::ColorImage::filled([2, 2], Color32::RED),
            egui::TextureOptions::LINEAR,
        ));
        ws.preview_state = PreviewState::Ready;
        let native = nefkon_core::engine::Source {
            provider: "local RGB16 worker",
            fallback: None,
        };
        ws.shown_source = Some(native.clone());
        ws.begin_ai(
            &ctx,
            Edits::default(),
            Edits {
                ai_denoise: 50,
                ..Default::default()
            },
        );
        assert_eq!(ws.shown_source, Some(native.clone()));
        ws.cancel_ai(&ctx);
        assert_eq!(ws.preview_state, PreviewState::Ready);
        assert_eq!(ws.shown_source, Some(native));
    }
    #[test]
    fn delayed_embedded_preview_never_replaces_adjusted_pixels_or_masks_failure() {
        let ctx = Context::default();
        let mut ws = Workspace::new(&ctx, "missing-test-folder".into(), Mode::Independent, None);
        let (send, events) = std::sync::mpsc::channel();
        ws.jobs.events = events;
        let fixture = tempfile::tempdir().unwrap();
        let selected = fixture.path().join("selected-test.NEF");
        std::fs::write(&selected, b"fixture").unwrap();
        ws.selected = Some(selected.clone());
        let preview = |id, state, label: &str| {
            Event::Preview(
                id,
                if label == "same-id-wrong-file" {
                    PathBuf::from("other-source.NEF")
                } else {
                    selected.clone()
                },
                jobs::Frame {
                    image: Arc::new(egui::ColorImage::filled([3, 2], Color32::WHITE)),
                    label: label.into(),
                    histogram: Box::new([[0; 256]; 3]),
                    native: state == PreviewState::Ready,
                    source_dimensions: Some([4000 + id as u32, 3000]),
                    resolved_edits: None,
                    source: None,
                    stamp: None,
                    mask_preview: None,
                },
                Box::default(),
                state,
            )
        };
        ws.id = 2;
        ws.meta = Some(Default::default());
        send.send(preview(1, PreviewState::Ready, "old source"))
            .unwrap();
        send.send(preview(2, PreviewState::Ready, "RAW")).unwrap();
        send.send(preview(2, PreviewState::Ready, "same-id-wrong-file"))
            .unwrap();
        send.send(preview(2, PreviewState::Loading, "late"))
            .unwrap();
        send.send(preview(1, PreviewState::Ready, "stale")).unwrap();
        ws.receive(&ctx);
        assert_eq!(ws.info, "RAW");
        assert_eq!(ws.meta.as_ref().unwrap().dimensions, Some([4002, 3000]));
        assert!(ws.canvas_native && ws.preview_state == PreviewState::Ready);
        ws.canvas = None;
        ws.meta = Some(Default::default());
        ws.id = 3;
        ws.preview_state = PreviewState::Loading;
        send.send(Event::Failed(3, "unsupported".into())).unwrap();
        send.send(preview(3, PreviewState::Loading, "camera"))
            .unwrap();
        ws.receive(&ctx);
        assert!(ws.meta.as_ref().unwrap().dimensions.is_none());
        assert!(ws.canvas.is_some() && !ws.canvas_native);
        assert!(ws.preview_state == PreviewState::Failed);
        assert!(ws.info.contains("unsupported") && ws.info.contains("camera"));
    }

    #[test]
    fn large_gallery_only_draws_visible_cells_including_partial_rows() {
        let geometry = |layout, x, y, count| {
            GalleryGeometry::new(
                layout,
                vec2(95., 75.),
                vec2(5., 5.),
                egui::Rect::from_min_size(egui::pos2(x, y), vec2(396., 161.)),
                count,
            )
        };
        let grid = geometry(GalleryLayout::Grid, 0., 80001., 100_000);
        assert_eq!(grid.range, 4000..4012);
        assert_eq!(
            grid.rect(egui::Pos2::ZERO, 4003).min,
            egui::pos2(300., 80000.)
        );
        assert_eq!(
            geometry(GalleryLayout::Grid, 0., 80001., 4002).range,
            4000..4002
        );
        assert_eq!(
            geometry(GalleryLayout::Horizontal, 10005., 0., 100_000).range,
            100..105
        );
        for layout in [GalleryLayout::Vertical, GalleryLayout::List] {
            assert_eq!(geometry(layout, 0., 80001., 100_000).range, 1000..1003);
            assert_eq!(geometry(layout, 0., 80001., 40).range, 40..40);
        }
    }

    #[test]
    fn native_rect_tracks_physical_pixels_and_clips_pan() {
        let area = egui::Rect::from_min_size(egui::pos2(1., 5.), vec2(501., 403.));
        let src = vec2(3712., 5568.);
        let view = PaneView {
            native: true,
            ..Default::default()
        };
        for dpi in [1., 1.25, 1.5, 1.5625, 1.875, 2., 2.1875] {
            let image = view.image_rect(area, src, dpi, true);
            assert!((image.size() * dpi - src).length() < 0.01);
            let origin = image.min * dpi;
            assert!((origin - origin.round()).length() < 0.01);
            let offset = view.dragged(area, image, vec2(10000., -10000.));
            let edge = PaneView { offset, ..view }.image_rect(area, src, dpi, true);
            assert!((edge.left() - area.left()).abs() < 0.51);
            assert!((edge.bottom() - area.bottom()).abs() < 0.51);
            let limited = view.image_rect(area, src, dpi, false);
            assert!(area.contains_rect(limited));
            assert_eq!(view.dragged(area, limited, vec2(10., 50.)), Vec2::ZERO);
        }
    }

    #[test]
    fn comparison_anchor_uses_native_pixels_at_each_dpi_and_can_toggle_fit() {
        let area=egui::Rect::from_min_size(egui::pos2(20.,34.),vec2(600.,420.));
        let preview=vec2(1365.,2048.);
        let src=vec2(3712.,5568.);
        for dpi in [1.,1.25,1.5,2.,2.5] {
            let fit=PaneView::default().image_rect(area,preview,dpi,false);
            let point=fit.center()+vec2(18.,-25.);
            let anchor=image_anchor(point,fit,area);
            let native=PaneView::default().toggle_original(anchor);
            assert!(native.native);
            assert_eq!(native.image_rect(area,preview,dpi,false),fit);
            let actual=native.image_rect(area,src,dpi,true);
            assert!((actual.size()*dpi-src).length()<0.01);
            let mapped=actual.min+anchor.photo*actual.size();
            assert!(((mapped-point)*dpi).length()<1.0);
            let delta=vec2(9.,-6.);
            let dragged=PaneView {anchor:None, offset:native.dragged(area,actual,delta), ..native}.image_rect(area,src,dpi,true);
            assert!(((dragged.min-actual.min-delta)*dpi).length()<1.5);
            let wheel=native.wheel(1.25,anchor,area,src,Some(src),dpi,true);
            assert_eq!(wheel.zoom,1.25);
            assert_eq!(wheel.toggle_original(anchor),PaneView::default());
            let almost=PaneView { zoom:4.8, ..Default::default() };
            let small=vec2(1200.,1800.);
            let crossed=almost.wheel(1.25,anchor,area,preview,Some(small),dpi,true);
            assert!(crossed.native, "dpi={dpi}");
        }
    }

    #[test]
    fn before_after_canvas_click_and_wheel_route_to_linked_or_independent_panes() {
        let ctx=Context::default();
        let mut ws=Workspace::new(&ctx,PathBuf::from("missing-test-folder"),Mode::Independent,None);
        ws.set_view(ViewMode::BeforeAfter);
        let texture=ctx.load_texture("compare-fixture",egui::ColorImage::filled([900,600],Color32::WHITE),egui::TextureOptions::NEAREST);
        {
            let v=ws.compare_view.as_mut().unwrap();
            v.panes[0].texture=Some(texture.clone());
            v.panes[0].native_ready=true;
            v.panes[0].path=Some(PathBuf::from("fixture.NEF"));
            v.panes[1].path=Some(PathBuf::from("fixture.NEF"));
        }
        ws.canvas=Some(texture);
        ws.canvas_native=true;
        ws.preview_state=PreviewState::Ready;
        let frame=|ws:&mut Workspace,events| {
            let _=ctx.run(egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,vec2(720.,360.))),events,..Default::default()},|ctx|{
                egui::CentralPanel::default().show(ctx,|ui|ws.compare_area(ui,None));
            });
        };
        let click=|ws:&mut Workspace,point|{
            let press=|pressed|egui::Event::PointerButton{pos:point,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE};
            frame(ws,vec![egui::Event::PointerMoved(point),press(true)]);
            frame(ws,vec![press(false)]);
        };
        frame(&mut ws,vec![]);
        let left=egui::pos2(170.,180.); let right=egui::pos2(550.,180.);
        click(&mut ws,left);
        {let v=ws.compare_view.as_ref().unwrap();assert_eq!(v.active,1);assert!(v.panes.iter().all(|p|p.view.native));}
        assert!(ws.native_zoom);
        click(&mut ws,right);
        {let v=ws.compare_view.as_mut().unwrap();assert!(v.panes.iter().all(|p|!p.view.native));v.linked=false;}
        click(&mut ws,left);
        {let v=ws.compare_view.as_ref().unwrap();assert!(v.panes[0].view.native);assert!(!v.panes[1].view.native);assert_eq!(v.active,1);}
        assert!(!ws.native_zoom);
        let wheel=egui::Event::MouseWheel{unit:egui::MouseWheelUnit::Line,delta:vec2(0.,1.),modifiers:egui::Modifiers::NONE};
        frame(&mut ws,vec![egui::Event::PointerMoved(right),wheel]);
        {let v=ws.compare_view.as_ref().unwrap();assert_eq!(v.panes[1].view.zoom,1.25);assert_eq!(v.panes[0].view.zoom,1.);}
        click(&mut ws,left);
        {let v=ws.compare_view.as_ref().unwrap();assert!(!v.panes[0].view.native);assert_eq!(v.panes[1].view.zoom,1.25);}
    }

    #[test]
    fn comparison_drag_syncs_relative_position_and_can_be_unlinked() {
        let ctx = Context::default();
        let mut ws = Workspace::new(
            &ctx,
            PathBuf::from("missing-test-folder"),
            Mode::Independent,
            None,
        );
        ws.set_view(ViewMode::Two);
        let v = ws.compare_view.as_mut().unwrap();
        v.sync_view(true, 1.);
        for (i, pane) in v.panes.iter_mut().enumerate() {
            pane.path = Some(PathBuf::from(format!("{i}.NEF")));
        }
        let tex = ctx.load_texture(
            "test",
            egui::ColorImage::filled([900, 600], Color32::WHITE),
            egui::TextureOptions::NEAREST,
        );
        v.panes[1].texture = Some(tex.clone());
        v.panes[1].native_ready = true;
        ws.canvas = Some(tex);
        ws.canvas_native = true;
        ws.preview_state = PreviewState::Ready;
        let frame = |ws: &mut Workspace, events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(720., 360.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| ws.compare_area(ui, None));
                },
            );
        };
        let start = egui::pos2(550., 180.);
        let end = start + vec2(90., 30.);
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut ws, vec![]);
        frame(
            &mut ws,
            vec![egui::Event::PointerMoved(start), press(start, true)],
        );
        frame(&mut ws, vec![egui::Event::PointerMoved(end)]);
        frame(&mut ws, vec![press(end, false)]);
        let v = ws.compare_view.as_mut().unwrap();
        assert_eq!(v.active, 0);
        assert_eq!(v.panes[0].view.offset, vec2(0.1, 0.05));
        assert_eq!(v.panes[0].view, v.panes[1].view);
        v.linked = false;
        v.pan(0, Vec2::ZERO);
        v.sync_view(false, 1.);
        assert!(v.panes[1].view.native);
        assert_ne!(v.panes[0].view.offset, v.panes[1].view.offset);
        v.linked = true;
        v.sync_view(false, 1.);
        assert_eq!(v.panes[1].view, PaneView::default());
    }

    #[test]
    fn modes_cover_six_primary_views() {
        let all = [
            ("grid", 0),
            ("list", 0),
            ("single", 0),
            ("two", 2),
            ("four", 4),
            ("before", 2),
        ];
        for (code, count) in all {
            let m = ViewMode::parse(code).unwrap();
            assert_eq!(m.count(), count);
            assert!(!m.name().is_empty());
        }
        assert!(ViewMode::parse("fake").is_none());
    }
    #[test]
    fn styled_slider_accepts_pointer_and_keyboard() {
        let ctx = Context::default();
        let mut val = 0_f32;
        let frame = |events: Vec<egui::Event>, v: &mut f32| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(410., 150.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        nx_slider(ui, "test", "test", v, -100., 100., 1., 1.)
                    });
                },
            )
        };
        let out = frame(vec![], &mut val);
        let thumb = out
            .shapes
            .into_iter()
            .find_map(|s| match s.shape {
                egui::Shape::Circle(c) if (c.radius - 5.).abs() < 0.001 => Some(c.center),
                _ => None,
            })
            .expect("painted thumb");
        let p = thumb + vec2(70., 0.);
        let click = |pressed| egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(p), click(true)], &mut val);
        frame(vec![click(false)], &mut val);
        assert!(val > 20. && val < 90., "pointer changed to {val}");
        let old = val;
        frame(
            vec![egui::Event::Key {
                key: Key::ArrowRight,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            &mut val,
        );
        assert_eq!(val, old + 1.);
    }
    #[test]
    fn reference_slider_label_double_click_resets_only_after_second_click() {
        let ctx = Context::default();
        components::set_mode(&ctx, Appearance::Reference);
        let mut value = 0.42;
        let pos = egui::pos2(13., 15.);
        for (tick, down) in [None, Some(true), Some(false), Some(true), Some(false)]
            .into_iter()
            .enumerate()
        {
            let mut events = vec![egui::Event::PointerMoved(pos)];
            if let Some(pressed) = down {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(380., 140.),
                    )),
                    events,
                    time: Some(tick as f64 * 0.05),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        nx_slider(
                            ui, "Contrast", "Contrast", &mut value, -100., 100., 100., 1.,
                        )
                    });
                },
            );
            if tick == 2 {
                assert_eq!(value, 0.42);
            }
        }
        assert_eq!(value, 0.);
    }
    #[test]
    fn click_zoom_keeps_subject_under_pointer_and_clamps_letterbox_edges() {
        let available = vec2(900., 600.);
        let anchor = ZoomAnchor {
            photo: vec2(0.25, 0.75),
            viewport: vec2(0.25, 0.75),
        };
        let shown = vec2(4500., 3000.);
        assert_eq!(
            anchor.photo * shown - anchor.offset(shown, available),
            anchor.viewport * available
        );
        assert_eq!(anchor.offset(vec2(300., 1200.), available), vec2(0., 450.));
        let corner = ZoomAnchor {
            photo: vec2(0., 1.),
            viewport: vec2(0.18, 0.8),
        };
        assert_eq!(corner.offset(shown, available), vec2(0., 2400.));
    }

    #[test]
    fn single_view_anchor_is_stable_through_wheel_zoom_resize_and_dpi() {
        let viewport = egui::Rect::from_min_size(egui::pos2(140., 80.), vec2(900., 600.));
        let old = vec2(4500., 3000.);
        let current = single_image_rect(viewport, old, vec2(0.4, 0.65));
        let pt = viewport.min + vec2(240., 430.);
        let anchor = image_anchor(pt, current, viewport);
        for size in [old * 0.8, old * 1.2, old * 1.44] {
            let rect = single_image_rect(viewport, size, anchor.center(size, viewport.size()));
            let restored = rect.min + anchor.photo * rect.size();
            assert!((restored - pt).length() < 0.01, "{pt:?} -> {restored:?}");
        }
        let resized = egui::Rect::from_center_size(viewport.center(), vec2(760., 520.));
        let next = single_image_rect(resized, old * 0.5, vec2(0.4, 0.65));
        let norm = (resized.center() - next.min) / next.size();
        assert!((norm - vec2(0.4, 0.65)).length() < 0.001);
        assert!(
            (wheel_scale(egui::MouseWheelUnit::Line, 1.)
                * wheel_scale(egui::MouseWheelUnit::Line, -1.)
                - 1.)
                .abs()
                < 1e-6
        );
    }
    #[test]
    fn single_view_drag_has_exact_screen_displacement_and_no_blank_edges() {
        let viewport = egui::Rect::from_min_size(egui::pos2(70., 80.), vec2(900., 600.));
        for shown in [vec2(1800., 1200.), vec2(4500., 3000.), vec2(9000., 6000.)] {
            let initial = Vec2::splat(0.5);
            let before = single_image_rect(viewport, shown, initial);
            let delta = vec2(80., -47.);
            let moved = single_drag(initial, delta, shown, viewport.size());
            let after = single_image_rect(viewport, shown, moved);
            assert!((after.min - before.min - delta).length() < 0.01);
            let bound = single_drag(moved, vec2(99999., -99999.), shown, viewport.size());
            let limited = single_image_rect(viewport, shown, bound);
            assert!(
                (limited.left() - viewport.left()).abs() < 0.01
                    && (limited.bottom() - viewport.bottom()).abs() < 0.01
            );
        }
        let fitted = vec2(600., 400.);
        assert_eq!(
            single_drag(Vec2::splat(0.5), vec2(40., 80.), fitted, viewport.size()),
            Vec2::splat(0.5)
        );
    }
    #[test]
    fn one_drag_one_undo_and_branch() {
        let mut h = History::default();
        let e = Edits::default();
        let a = Edits { ev: 1., ..e };
        let b = Edits { ev: 2., ..e };
        h.push(e, true);
        h.push(a, true);
        assert_eq!(h.step(b, false), Some(e));
        assert_eq!(h.step(e, true), Some(b));
        assert_eq!(h.step(b, false), Some(e));
        h.push(e, false);
        assert_eq!(h.step(a, true), None);
    }
}

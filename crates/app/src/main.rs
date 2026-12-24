#![forbid(unsafe_code)]
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod chrome;
mod components;
mod jobs;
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

const GOLD: Color32 = Color32::from_rgb(252, 234, 23);
const INK: Color32 = Color32::from_gray(0);
const PANEL: Color32 = Color32::from_gray(51);
const FIELD: Color32 = Color32::from_gray(25);
const DIVIDER: Color32 = Color32::from_gray(79);

fn main() -> eframe::Result {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1540., 920.])
            .with_min_inner_size([920., 620.]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "NefKon   /   影像工作区",
        opts,
        Box::new(|cc| {
            let ctx = &cc.egui_ctx;
            ctx.set_theme(egui::ThemePreference::Dark);
            let mut fonts = egui::FontDefinitions::default();
            if let Ok(bytes) = std::fs::read("C:/Windows/Fonts/msyh.ttc") {
                fonts
                    .font_data
                    .insert("yahei".into(), egui::FontData::from_owned(bytes).into());
                for family in fonts.families.values_mut() {
                    family.push("yahei".into());
                }
            }
            ctx.set_fonts(fonts);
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
            style.visuals.selection.stroke.color = GOLD;
            style.visuals.widgets.active.fg_stroke.color = Color32::WHITE;
            ctx.set_style_of(egui::Theme::Dark, style);
            let mut args = std::env::args_os().skip(1);
            let mut mode = Mode::Independent;
            let mut view = ViewMode::Single;
            let mut full = false;
            let mut capture = None;
            let mut capture_size = None;
            let mut settings_dir = None;
            let mut first = None;
            let mut appearance = Appearance::Reference;
            let mut startup_percent = None;
            while let Some(arg) = args.next() {
                if arg == "--ui=reference" {
                    appearance = Appearance::Reference;
                } else if arg == "--ui=classic" {
                    appearance = Appearance::Classic;
                } else if arg == "--ui=studio" {
                    appearance = Appearance::Studio;
                } else if arg == "--engine=auto" {
                    mode = Mode::Auto;
                } else if arg == "--full-frame" {
                    full = true;
                } else if arg.to_str().is_some_and(|s| s.starts_with("--view=")) {
                    view = arg
                        .to_str()
                        .and_then(|s| s.strip_prefix("--view="))
                        .and_then(ViewMode::parse)
                        .unwrap_or_default();
                } else if let Some(percent) =
                    arg.to_str().and_then(|s| s.strip_prefix("--zoom-percent="))
                {
                    startup_percent = percent
                        .parse::<f32>()
                        .ok()
                        .filter(|x| x.is_finite() && (5.0..=100.).contains(x));
                } else if let Some(size) =
                    arg.to_str().and_then(|s| s.strip_prefix("--capture-size="))
                {
                    capture_size = size
                        .split_once('x')
                        .and_then(|(w, h)| Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?)));
                } else if arg == "--settings-dir" {
                    settings_dir = args.next().map(PathBuf::from);
                } else if arg == "--capture-ui" {
                    capture = args.next().map(PathBuf::from);
                } else {
                    first = Some(arg);
                    break;
                }
            }
            let dir = first.map(PathBuf::from).unwrap_or_else(|| {
                if Path::new("samples").is_dir() {
                    "samples".into()
                } else {
                    ".".into()
                }
            });
            if let Some((w, h)) =
                capture_size.filter(|(w, h)| *w >= 920. && *h >= 620. && *w <= 3840. && *h <= 2160.)
            {
                let dpi = ctx.pixels_per_point();
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(w / dpi, h / dpi)));
            }
            components::set_mode(ctx, appearance);
            let mut workspace = Workspace::new(ctx, dir, mode, capture);
            workspace.reference_layout = capture_size.is_some();
            workspace.preference_path = settings_dir
                .map(|p| p.join("preferences.toml"))
                .or_else(nefkon_core::preferences::default_path);
            // Explicit command-line engine or capture mode takes priority over persisted defaults.
            if !workspace.reference_layout {
                workspace.load_preferences(mode == Mode::Auto);
                workspace.load_albums();
            }

            workspace.set_view(view);
            if view == ViewMode::Single {
                workspace.fixed_zoom_percent = startup_percent;
            }
            workspace.startup_full = full;
            Ok(Box::new(workspace))
        }),
    )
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
#[derive(Default, PartialEq, Eq)]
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
#[derive(Clone, Copy, Debug, PartialEq)]
struct PaneView {
    native: bool,
    zoom: f32,
    // Displacement from the image centre as a fraction of the oriented raster.
    offset: Vec2,
}
impl Default for PaneView {
    fn default() -> Self {
        Self {
            native: false,
            zoom: 1.,
            offset: Vec2::ZERO,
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
        let shift = (self.offset * size).clamp(-limit, limit);
        let mut min = area.center() + shift - size * 0.5;
        if self.native && ready {
            min = (min * dpi).round() / dpi;
        }
        egui::Rect::from_min_size(min, size)
    }

    fn dragged(self, area: egui::Rect, image: egui::Rect, delta: Vec2) -> Vec2 {
        let size = image.size().max(Vec2::splat(1.));
        let limit = ((size - area.size()) * 0.5).max(Vec2::ZERO) / size;
        (self.offset.clamp(-limit, limit) + delta / size).clamp(-limit, limit)
    }
}
#[derive(Default)]
struct ComparePane {
    path: Option<PathBuf>,
    meta: Option<nefkon_core::photo::Photo>,
    stamp: Option<CompareStamp>,
    request: u64,
    ticket: Arc<()>,
    texture: Option<TextureHandle>,
    label: String,
    failed: bool,
    native_ready: bool,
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
}
impl CompareView {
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
}
struct SlideRun {
    seconds: u64,
    repeat: bool,
    paused: bool,
    last: std::time::Instant,
    return_view: ViewMode,
}
struct Workspace {
    jobs: Jobs,
    engines: Registry,
    mode: Mode,
    dir: String,
    current_dir: PathBuf,
    nav_dirs: Vec<PathBuf>,
    nav_siblings: Vec<PathBuf>,
    reveal_selected: bool,
    export_dialog: bool,
    favorites: Vec<PathBuf>,
    show_navigation: bool,
    show_toolbar: bool,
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
    capture: Option<PathBuf>,
    capture_sent: bool,
    reference_layout: bool,
    panel_width: f32,
    panel_ratios: [f32; 2],
    capture_attempts: u8,
    capture_last: std::time::Instant,
    files: Vec<PathBuf>,
    visible: Vec<Item>,
    thumbs: HashMap<PathBuf, TextureHandle>,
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
    meta: Option<nefkon_core::photo::Photo>,
    show_focus: bool,
    shown_edits: Edits,
    preview_pixels: Option<egui::ColorImage>,
    show_grid: bool,
    show_focus_center: bool,
    show_focus_box: bool,
    hist_channel: u8,
    cursor_rgb: Option<[u8; 3]>,
    canvas_tool: CanvasTool,
    local_index: usize,
    patch_index: usize,
    patch_source: Option<[f32; 2]>,
    crop_start: Option<egui::Pos2>,
    curve_channel: usize,
    curve_drag: Option<usize>,
    free_curve_index: usize,
    curve_popup: bool,
    reference: Option<(String, TextureHandle)>,
    canvas: Option<TextureHandle>,
    canvas_native: bool,
    preview_state: PreviewState,
    histogram: [[u32; 256]; 3],
    info: String,
    status: String,
    id: u64,
    grid: bool,
    compare_view: Option<CompareView>,
    compare_serial: u64,
    full_frame: bool,
    startup_full: bool,
    utility: utility::Utility,
    xmp_editors: HashMap<PathBuf, utility::XmpEditor>,
    preference_path: Option<PathBuf>,
    preference_dialog: bool,
    album_book: nefkon_core::albums::Book,
    album_name: String,
    active_album: Option<String>,
    slide_run: Option<SlideRun>,
    thumb_size: f32,
    embedded: bool,
    zoom: f32,
    native_zoom: bool,
    exporting: bool,
    batch_active: bool,
    clipboard: Option<Edits>,
    version_name: String,
    version_list: Vec<String>,
    tool_search: String,
    tool_search_open: bool,
    nav_path_open: bool,
    fixed_zoom_percent: Option<f32>,
    shown_percent: Option<f32>,
}

fn nx_check(ui: &mut Ui, checked: &mut bool, label: &str) -> egui::Response {
    let shown = if *checked {
        GOLD
    } else {
        Color32::from_gray(80)
    };
    ui.scope(|ui| {
        ui.spacing_mut().icon_width = 13.;
        ui.spacing_mut().icon_width_inner = 8.;
        let widgets = &mut ui.visuals_mut().widgets;
        widgets.inactive.bg_fill = shown;
        widgets.inactive.fg_stroke = egui::Stroke::new(1.5_f32, Color32::from_gray(18));
        widgets.inactive.bg_stroke = egui::Stroke::new(1_f32, Color32::from_gray(92));
        widgets.hovered.bg_fill = shown;
        widgets.hovered.fg_stroke = egui::Stroke::new(1.5_f32, Color32::from_gray(18));
        widgets.hovered.bg_stroke = egui::Stroke::new(1_f32, GOLD);
        widgets.active.bg_fill = shown;
        widgets.active.fg_stroke = egui::Stroke::new(1.5_f32, Color32::from_gray(18));
        let r = ui.checkbox(checked, "");
        r.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *checked, label)
        });
        r.on_hover_text(label)
    })
    .inner
}
fn group_switch(ui: &mut Ui, e: &mut Edits, bit: u8, label: &str) {
    let mut active = e.disabled_groups & bit == 0;
    if nx_check(ui, &mut active, label).changed() {
        if active {
            e.disabled_groups &= !bit;
        } else {
            e.disabled_groups |= bit;
        }
    }
}
fn section(ui: &mut Ui, module: Module, body: impl FnOnce(&mut Ui)) {
    components::section(ui, module, body);
}
#[allow(
    clippy::too_many_arguments,
    reason = "compact numeric control contract"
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
    if components::mode(ui.ctx()) == Appearance::Studio {
        components::studio_slider(ui, label, key, v, lo, hi, factor, step);
        return;
    }
    let original = *v;
    let mut display = *v * factor;
    let changed = ui
        .scope(|ui| {
            ui.spacing_mut().item_spacing.y = if components::reference(ui.ctx()) {
                2.6
            } else {
                1.
            };
            ui.spacing_mut().interact_size.y = 13.;
            ui.label(RichText::new(label).size(11.5));
            let width = (ui.available_width() - 80.).max(45.);
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{lo:.0}")).size(9.5).weak());
                ui.add_space(
                    (width
                        - 24.
                        - format!("{lo:.0}").len() as f32 * 3.
                        - format!("{hi:.0}").len() as f32 * 3.)
                        .max(0.),
                );
                ui.label(RichText::new(format!("{hi:.0}")).size(9.5).weak());
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().slider_width = width;
                ui.spacing_mut().slider_rail_height = 3.;
                ui.visuals_mut().widgets.inactive.bg_fill = Color32::from_gray(74);
                ui.visuals_mut().widgets.inactive.fg_stroke =
                    egui::Stroke::new(0_f32, Color32::from_gray(200));
                let r = ui.add(
                    egui::Slider::new(&mut display, lo..=hi)
                        .step_by(f64::from(step))
                        .show_value(false)
                        .clamping(egui::SliderClamping::Edits)
                        .handle_shape(egui::style::HandleShape::Circle),
                );
                r.widget_info(|| {
                    egui::WidgetInfo::slider(ui.is_enabled(), f64::from(display), key)
                });
                if r.is_pointer_button_down_on() || r.drag_started() {
                    r.request_focus();
                }
                // Retain all built-in slider behaviors and accessibility; repaint its visible rail and thumb.
                let rail = r.rect;
                let paint = ui.painter_at(rail.expand(1.));
                let radius = rail.height() / 2.5;
                let left = rail.left() + radius;
                let right = rail.right() - radius;
                let cy = rail.center().y + 1.;
                let x = egui::lerp(left..=right, ((display - lo) / (hi - lo)).clamp(0., 1.));
                let zero = egui::lerp(left..=right, ((0. - lo) / (hi - lo)).clamp(0., 1.));
                let active = r.dragged() || r.has_focus();
                let fill = if ui.is_enabled() {
                    Color32::from_gray(207)
                } else {
                    Color32::from_gray(100)
                };
                paint.rect_filled(rail.expand(1.), 0., FIELD);
                paint.line_segment(
                    [egui::pos2(left, cy), egui::pos2(right, cy)],
                    egui::Stroke::new(2.8_f32, Color32::from_gray(92)),
                );
                paint.line_segment(
                    [egui::pos2(zero, cy), egui::pos2(x, cy)],
                    egui::Stroke::new(2.8_f32, Color32::from_gray(125)),
                );
                let divisions = if key == "锐化" {
                    12
                } else if key == "中等锐化" || key == "清晰度" {
                    10
                } else if key == "快速锐化" {
                    4
                } else {
                    2
                };
                for j in 0..=divisions {
                    let tx = egui::lerp(left..=right, j as f32 / divisions as f32);
                    paint.circle_filled(egui::pos2(tx, cy - 5.), 1.15, Color32::from_gray(75));
                }
                paint.add(egui::Shape::convex_polygon(
                    vec![
                        egui::pos2(zero - 3., cy - 9.),
                        egui::pos2(zero + 3., cy - 9.),
                        egui::pos2(zero, cy - 6.),
                    ],
                    Color32::from_gray(89),
                    egui::Stroke::NONE,
                ));
                paint.circle_filled(egui::pos2(x, cy), 5.4, fill);
                if active {
                    paint.circle_stroke(egui::pos2(x, cy), 6.3, egui::Stroke::new(1_f32, GOLD));
                }
                let reset = r.double_clicked();
                if reset {
                    display = 0_f32.clamp(lo, hi);
                }
                ui.visuals_mut().widgets.inactive.bg_fill = Color32::from_gray(77);
                ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::from_gray(77);
                let value = ui.add_sized(
                    [51., 18.],
                    egui::DragValue::new(&mut display)
                        .range(lo..=hi)
                        .speed(f64::from(step))
                        .fixed_decimals(if step < 1. { 2 } else { 0 }),
                );
                let mut stepped = false;
                ui.spacing_mut().item_spacing.x = 2.;
                ui.vertical(|ui| {
                    ui.spacing_mut().interact_size.y = 8.;
                    ui.spacing_mut().button_padding = vec2(2., 0.);
                    ui.spacing_mut().item_spacing.y = 0.;
                    if ui
                        .add_sized([14., 9.], egui::Button::new(RichText::new("▲").size(7.)))
                        .clicked()
                    {
                        display = (display + step).min(hi);
                        stepped = true;
                    }
                    if ui
                        .add_sized([14., 9.], egui::Button::new(RichText::new("▼").size(7.)))
                        .clicked()
                    {
                        display = (display - step).max(lo);
                        stepped = true;
                    }
                });
                r.changed() || value.changed() || stepped || reset
            })
            .inner
        })
        .inner;
    let next = (display / factor).clamp(lo / factor, hi / factor);
    if changed && (next - original).abs() > 0.000001 {
        *v = next;
    }
}
#[derive(Clone, Copy)]
enum EditIcon {
    Gray,
    Retouch,
    Local,
    Crop,
    Rotate,
    Grid,
}
fn edit_icon(ui: &mut Ui, kind: EditIcon, label: &str, enabled: bool, active: bool) -> bool {
    ui.add_enabled_ui(enabled, |ui| {
        let studio = components::modern(ui.ctx());
        let (r, response) = ui.allocate_exact_size(
            if studio {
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
            GOLD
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
                p.line_segment([at(-3., -1.), at(1., 3.)], egui::Stroke::new(1_f32, FIELD));
            }
            EditIcon::Local => {
                p.circle_stroke(at(-7., -6.), 2.7, s);
                p.circle_stroke(at(6., 6.), 2.7, s);
                p.line_segment([at(-4., -6.), at(6., -6.)], s);
                p.line_segment([at(6., -6.), at(6., 3.)], s);
            }
            EditIcon::Crop => {
                p.line_segment([at(-5., -9.), at(-5., 5.)], s);
                p.line_segment([at(-5., 5.), at(9., 5.)], s);
                p.line_segment([at(5., 9.), at(5., -5.)], s);
                p.line_segment([at(5., -5.), at(-9., -5.)], s);
            }
            EditIcon::Rotate => {
                p.line_segment([at(-9., 2.), at(7., -3.)], s);
                p.line_segment([at(-9., 2.), at(8., 7.)], s);
                p.line_segment([at(6., -7.), at(9., -3.)], s);
                p.line_segment([at(9., -3.), at(4., -1.)], s);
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
        response.on_hover_text(label).clicked()
    })
    .inner
}
#[derive(Clone, Copy)]
enum ToolbarIcon {
    Undo,
    Redo,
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
        GOLD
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
    response.on_hover_text(label).clicked()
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
        GOLD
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
#[derive(Clone, Copy)]
enum CommandIcon {
    Import,
    Export,
    Print,
    Slides,
    External,
    Video,
    PixelShift,
    PictureControl,
}
fn command_icon(ui: &mut Ui, kind: CommandIcon, label: &str, enabled: bool) -> bool {
    ui.add_enabled_ui(enabled, |ui| {
        let reference = components::reference(ui.ctx());
        let (r, response) = ui.allocate_exact_size(
            if reference {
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
        let c = Color32::from_gray(if enabled || !reference { 200 } else { 148 });
        let s = egui::Stroke::new(2_f32, c);
        let ctr = egui::pos2(r.center().x, r.top() + if reference { 19. } else { 16. });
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
                box_at(-17., -10., 15., 13.);
                box_at(-13., -6., 15., 13.);
                p.text(
                    at(5., 4.),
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
        let caption = if reference {
            match kind {
                CommandIcon::Video => "视频信息",
                CommandIcon::PictureControl => "自定义优化\n校准",
                _ => label,
            }
        } else {
            label
        };
        p.text(
            egui::pos2(r.center().x, r.bottom() - if reference { 10. } else { 7. }),
            egui::Align2::CENTER_CENTER,
            caption,
            egui::FontId::proportional(
                if reference && matches!(kind, CommandIcon::PictureControl) {
                    8.5
                } else {
                    10.
                },
            ),
            c,
        );
        response.on_hover_text(label).clicked()
    })
    .inner
}
fn folder_row(ui: &mut Ui, path: &Path, indent: f32, selected: bool) -> bool {
    if components::modern(ui.ctx()) {
        let (r, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 23.), egui::Sense::click());
        let p = ui.painter();
        if selected || response.hovered() {
            p.rect_filled(r, 4., Color32::from_gray(if selected { 61 } else { 47 }));
        }
        if response.has_focus() {
            p.rect_stroke(r, 4., (1., GOLD), egui::StrokeKind::Inside);
        }
        let x = r.left() + indent.min((r.width() - 80.).max(0.)) + 4.;
        let cy = r.center().y;
        let c = egui::pos2(x + 4., cy);
        let points = if selected {
            [vec2(-3.5, -1.75), vec2(0., 1.75), vec2(3.5, -1.75)]
        } else {
            [vec2(-1.75, -3.5), vec2(1.75, 0.), vec2(-1.75, 3.5)]
        };
        for pair in points.windows(2) {
            p.line_segment([c + pair[0], c + pair[1]], (1.4, Color32::from_gray(171)));
        }
        let f = x + 13.;
        p.rect_filled(
            egui::Rect::from_min_size(egui::pos2(f, cy - 6.), vec2(7., 4.)),
            1.,
            Color32::from_rgb(197, 155, 66),
        );
        p.rect_filled(
            egui::Rect::from_min_size(egui::pos2(f, cy - 3.), vec2(14., 10.)),
            1.,
            Color32::from_rgb(224, 189, 92),
        );
        let label = if path.file_name().is_some() {
            name(path)
        } else {
            path.display().to_string()
        };
        let font = egui::FontId::proportional(12.);
        let color = if selected {
            Color32::WHITE
        } else {
            Color32::from_gray(208)
        };
        let max = (r.right() - f - 23.).max(1.);
        let mut short = label.clone();
        if p.layout_no_wrap(short.clone(), font.clone(), color)
            .size()
            .x
            > max
        {
            let mut chars: Vec<char> = short.chars().collect();
            while !chars.is_empty() {
                chars.pop();
                short = chars.iter().collect::<String>() + "…";
                if p.layout_no_wrap(short.clone(), font.clone(), color)
                    .size()
                    .x
                    <= max
                {
                    break;
                }
            }
        }
        p.with_clip_rect(r).text(
            egui::pos2(f + 20., cy),
            egui::Align2::LEFT_CENTER,
            short,
            font,
            color,
        );
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Button, true, selected, label.as_str())
        });
        return response.on_hover_text(path.display().to_string()).clicked();
    }
    ui.horizontal(|ui| {
        ui.add_space(indent);
        let (r, _) = ui.allocate_exact_size(vec2(15., 15.), egui::Sense::hover());
        let p = ui.painter();
        let left = r.left() + 1.;
        let top = r.top() + 3.;
        p.rect_filled(
            egui::Rect::from_min_size(egui::pos2(left, top), vec2(6., 4.)),
            1.,
            Color32::from_rgb(217, 176, 62),
        );
        p.rect_filled(
            egui::Rect::from_min_size(egui::pos2(left, top + 3.), vec2(13., 9.)),
            1.,
            Color32::from_rgb(239, 205, 91),
        );
        ui.add(
            egui::Button::new(if path.file_name().is_some() {
                name(path)
            } else {
                path.display().to_string()
            })
            .selected(selected)
            .frame(false)
            .truncate(),
        )
        .on_hover_text(path.display().to_string())
        .clicked()
    })
    .inner
}
fn folders(path: &Path) -> Vec<PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .take(400)
        .collect();
    v.sort_by_key(|x| name(x).to_lowercase());
    v
}
fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

impl Workspace {
    fn new(ctx: &Context, dir: PathBuf, mode: Mode, capture: Option<PathBuf>) -> Self {
        let engines = Registry::default();
        let mut w = Self {
            jobs: Jobs::start(ctx, engines.clone()),
            engines,
            mode,
            dir: String::new(),
            current_dir: PathBuf::new(),
            nav_dirs: Vec::new(),
            nav_siblings: Vec::new(),
            reveal_selected: false,
            export_dialog: false,
            favorites: Vec::new(),
            show_navigation: true,
            show_toolbar: true,
            navigator_open: true,
            favorites_open: false,
            folders_open: true,
            show_inspector: true,
            show_strip: true,
            strip_vertical: true,
            list_view: false,
            show_overlay: true,
            inspector: Inspector::Adjust,
            histogram_open: false,
            capture,
            capture_sent: false,
            reference_layout: false,
            panel_width: 0.,
            panel_ratios: [0.167; 2],
            capture_attempts: 0,
            capture_last: std::time::Instant::now(),
            files: vec![],
            visible: vec![],
            thumbs: HashMap::new(),
            selected: None,
            marked: HashSet::new(),
            edits: HashMap::new(),
            snapshots: HashMap::new(),
            dirty: Default::default(),
            history: HashMap::new(),
            small_export: false,
            changed: std::time::Instant::now(),
            save_error: false,
            filter: Filter {
                pair: true,
                ..Default::default()
            },
            meta: None,
            show_focus: !components::modern(ctx),
            shown_edits: Edits::default(),
            preview_pixels: None,
            show_grid: false,
            show_focus_center: true,
            show_focus_box: true,
            hist_channel: 0,
            cursor_rgb: None,
            canvas_tool: CanvasTool::None,
            local_index: 0,
            patch_index: 0,
            patch_source: None,
            crop_start: None,
            curve_channel: 0,
            curve_drag: None,
            free_curve_index: 0,
            curve_popup: false,
            reference: None,
            canvas: None,
            canvas_native: false,
            preview_state: PreviewState::Loading,
            histogram: [[0; 256]; 3],
            info: String::new(),
            status: String::new(),
            id: 0,
            grid: false,
            compare_view: None,
            compare_serial: 0,
            full_frame: false,
            startup_full: false,
            utility: utility::Utility::default(),
            xmp_editors: HashMap::new(),
            preference_path: None,
            preference_dialog: false,
            album_book: Default::default(),
            album_name: String::new(),
            active_album: None,
            slide_run: None,
            thumb_size: 168.,
            embedded: false,
            zoom: 1.,
            native_zoom: false,
            exporting: false,
            batch_active: false,
            clipboard: None,
            version_name: String::new(),
            version_list: vec![],
            tool_search: String::new(),
            tool_search_open: false,
            nav_path_open: false,
            fixed_zoom_percent: None,
            shown_percent: None,
        };
        w.open(dir);
        w
    }

    fn flush(&mut self) -> bool {
        if self.dirty.is_empty() {
            return true;
        }
        let mut errors = Vec::new();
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
                }
                Err(e) => errors.push(format!("{}: {e}", name(&path))),
            }
        }
        self.save_error = !errors.is_empty();
        self.status = if self.save_error {
            format!("独立记录未保存：{}", errors.join("；"))
        } else {
            "已保存到 NefKon Edits；原图和尼康记录未改动。".into()
        };
        !self.save_error
    }
    fn open(&mut self, mut dir: PathBuf) {
        if !self.flush() {
            return;
        }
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
        match catalog::scan(&expanded) {
            Ok(files) => {
                self.files = files;
                self.active_album = None;
                self.marked.clear();
                self.edits.clear();
                self.history.clear();
                self.snapshots.clear();
                self.save_error = false;
                self.thumbs.clear();
                self.reference = None;
                self.compare_view = None;
                self.dir = expanded.display().to_string();
                self.current_dir = expanded.clone();
                self.nav_dirs = folders(&expanded);
                self.nav_siblings = expanded.parent().map(folders).unwrap_or_default();
                self.jobs.folder(&self.files);
                self.status.clear();
                self.canvas = None;
                self.info.clear();
                self.histogram = [[0; 256]; 3];
                let mut count = 0;
                let mut failed = 0;
                for photo in &self.files {
                    if let Some(record) = nefkon_core::nikon::sidecar_for(photo)
                        && record.is_file()
                    {
                        match nefkon_core::nikon::read(&record) {
                            Ok(fields) => {
                                let (rating, red) = fields.selection();
                                self.edits.entry(photo.clone()).or_insert_with(|| Edits {
                                    rating: rating.unwrap_or(0),
                                    red,
                                    ev: fields
                                        .exposure_ev
                                        .filter(|v| (-5.0..=5.0).contains(v))
                                        .unwrap_or(0.),
                                    ..Default::default()
                                });
                                count += 1;
                            }
                            Err(_) => failed += 1,
                        }
                    }
                }
                if count + failed > 0 {
                    self.status = format!(
                        "只读检查 {count} 份尼康记录，失败 {failed} 份。仅载入可识别的曝光、星级与红标。"
                    );
                }
                let mut errors = Vec::new();
                for photo in &self.files {
                    match nefkon_core::recipe::load(photo) {
                        Ok((s, edit)) => {
                            self.snapshots.insert(photo.clone(), s);
                            if let Some(e) = edit {
                                self.edits.insert(photo.clone(), e);
                            }
                        }
                        Err(e) => errors.push(format!("{}: {e}", name(photo))),
                    }
                }
                if !errors.is_empty() {
                    self.status = format!("部分独立记录无法读取，禁止覆盖：{}", errors.join("；"));
                }
                self.filter.red = false;
                self.filter.stars = None;
                self.filter.search.clear();
                self.filter.format = catalog::FileFormat::All;
                self.select(None);
                self.refresh();
                if let Some(n) = file {
                    let path = expanded.join(n);
                    if let Some(item) = self
                        .visible
                        .iter()
                        .find(|v| v.path == path || v.jpeg.as_ref() == Some(&path))
                    {
                        self.select(Some(item.path.clone()));
                    }
                }
            }
            Err(e) => self.status = format!("无法打开目录   {e}"),
        }
    }

    fn refresh(&mut self) {
        self.visible = catalog::visible(&self.files, &self.edits, &self.filter);
        self.marked
            .retain(|p| self.visible.iter().any(|i| &i.path == p));
        if !self
            .visible
            .iter()
            .any(|v| Some(&v.path) == self.selected.as_ref())
        {
            self.select(self.visible.first().map(|v| v.path.clone()));
        }
    }

    fn select(&mut self, path: Option<PathBuf>) {
        self.reveal_selected = true;
        self.fixed_zoom_percent = None;
        self.shown_percent = None;
        if let Some(v) = self.compare_view.as_mut() {
            let view = v.panes[v.active].view;
            if v.kind == ViewMode::BeforeAfter {
                if v.panes.first().is_some_and(|p| p.path != path) {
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
        self.cursor_rgb = None;
        self.canvas_tool = CanvasTool::None;
        self.patch_source = None;
        self.crop_start = None;
        self.selected = path;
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
        }
    }
    fn request(&mut self) {
        self.id += 1;
        // Keep the previous image at its own scale during an edit. Only the
        // new request's Ready event can make it eligible for reuse in a pane.
        self.canvas_native &= self.canvas.is_some() && self.native_zoom;
        self.preview_state = PreviewState::Loading;
        self.jobs.generation.store(self.id, Ordering::Release);
        if let Some(path) = self.selected.clone() {
            let edit = *self.edits.entry(path.clone()).or_default();
            let _ = self.jobs.preview.send(Request {
                id: self.id,
                path,
                edit,
                embedded: self.embedded,
                full_pixels: self.native_zoom,
                mode: self.mode,
            });
        }
    }

    fn receive(&mut self, ctx: &Context) {
        while let Ok(event) = self.jobs.events.try_recv() {
            match event {
                Event::Preview(id, frame, shown, state) if id == self.id => {
                    let jobs::Frame {
                        image: img,
                        label: info,
                        native,
                    } = frame;
                    self.canvas_native = native;
                    self.preview_state = state;
                    self.shown_edits = *shown;
                    self.preview_pixels = Some(img.clone());
                    self.histogram = [[0; 256]; 3];
                    for pixel in &img.pixels {
                        for (c, value) in pixel.to_array().iter().take(3).enumerate() {
                            self.histogram[c][*value as usize] += 1;
                        }
                    }
                    self.canvas = Some(ctx.load_texture(
                        "viewer",
                        img,
                        if native {
                            egui::TextureOptions::NEAREST
                        } else {
                            egui::TextureOptions::LINEAR
                        },
                    ));
                    self.info = info;
                }
                Event::Failed(id, err) if id == self.id => {
                    self.preview_state = PreviewState::Failed;
                    self.info = format!("{}   载入失败  {err}", self.info)
                }
                Event::Thumb(path, img) if self.files.contains(&path) => {
                    self.thumbs.insert(
                        path,
                        ctx.load_texture("thumb", img, egui::TextureOptions::LINEAR),
                    );
                }
                Event::Comparison(id, result) => {
                    if let Some(v) = self.compare_view.as_mut()
                        && let Some(pane) = v.panes.iter_mut().find(|p| p.request == id)
                    {
                        match result {
                            Ok(frame) => {
                                pane.native_ready = frame.native;
                                let options = if frame.native {
                                    egui::TextureOptions::NEAREST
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
                Event::Progress(msg) => self.status = msg,
                Event::Export(msg) => {
                    self.batch_active = false;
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
        if self.current_view() == kind && self.reference.is_none() {
            return;
        }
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
            });
        }
    }
    fn comparison_update(&mut self, ctx: &Context) {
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
            self.compare_serial += 1;
            pane.request = self.compare_serial;
            pane.texture = None;
            pane.failed = false;
            pane.label.clear();
            pane.stamp = Some(stamp);
            pane.ticket = Arc::new(());
            pane.native_ready = false;
            let _ = self.jobs.comparison.send((
                Request {
                    id: pane.request,
                    path,
                    edit: edits,
                    embedded: self.embedded,
                    full_pixels: pane.view.native,
                    mode: self.mode,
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
                .all(|(i, p)| i == v.active || p.path.is_none() || p.texture.is_some() || p.failed)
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
        pane.texture = None;
        pane.failed = false;
        self.select(path);
    }
    fn compare_area(&mut self, ui: &mut Ui) {
        let Some(view) = self.compare_view.as_ref() else {
            return;
        };
        let n = view.panes.len();
        let available = ui.available_size().max(vec2(1., 1.));
        let (area, _) = ui.allocate_exact_size(available, egui::Sense::hover());
        let rows = if n == 4 { 2 } else { 1 };
        let cell = vec2(
            (area.width() - 4.) / 2.,
            (area.height() - 4. * (rows as f32 - 1.)) / rows as f32,
        );
        let mut activated = None;
        let mut drag = None;
        for i in 0..n {
            let pane = &view.panes[i];
            let active = i == view.active;
            let top = area.min
                + vec2(
                    (i % 2) as f32 * (cell.x + 4.),
                    (i / 2) as f32 * (cell.y + 4.),
                );
            let rect = egui::Rect::from_min_size(top, cell);
            let header = egui::Rect::from_min_size(top, vec2(cell.x, 26.));
            let content = egui::Rect::from_min_max(header.left_bottom(), rect.max);
            let painter = ui.painter().with_clip_rect(rect);
            painter.rect_filled(rect, 0., INK);
            painter.rect_filled(header, 0., Color32::from_gray(35));
            let caption = if view.kind == ViewMode::BeforeAfter && i == 0 {
                if view.before_original {
                    "调整前 · 独立无编辑基准".to_string()
                } else {
                    format!(
                        "调整前 · 进入对比时配方 {:+.2} EV",
                        view.before.effective().ev
                    )
                }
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
            if response.clicked() {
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
                    ui.ctx().pixels_per_point(),
                    native_ready,
                );
                if response.dragged()
                    && (!pane.view.native || native_ready)
                    && components::first_action(ui.ctx(), response.id)
                {
                    drag = Some((i, pane.view.dragged(content, dst, response.drag_delta())));
                }
                painter.with_clip_rect(content).image(
                    t.id(),
                    dst,
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                    Color32::WHITE,
                );
                let edits = if active {
                    self.shown_edits
                } else {
                    pane.stamp
                        .as_ref()
                        .map(|v| {
                            if v.embedded {
                                Edits::default()
                            } else {
                                v.edits.effective()
                            }
                        })
                        .unwrap_or_default()
                };
                viewer_marks(
                    &painter.with_clip_rect(content),
                    dst,
                    if active {
                        self.meta.as_ref()
                    } else {
                        pane.meta.as_ref()
                    },
                    &edits,
                    self.show_grid,
                    self.show_focus,
                    self.show_focus_box,
                    self.show_focus_center,
                );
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
                    if active { 2. } else { 1. },
                    if active { GOLD } else { DIVIDER },
                ),
                egui::StrokeKind::Inside,
            );
            let mut status = if pane.path.is_none() {
                "空白".to_string()
            } else if pane.failed || (active && self.preview_state == PreviewState::Failed) {
                "失败".into()
            } else if texture.is_none() || (active && self.preview_state == PreviewState::Loading) {
                "加载中".into()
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
                                GOLD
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
        if let Some((i, offset)) = drag {
            self.compare_view.as_mut().unwrap().pan(i, offset);
            ui.ctx().request_repaint();
        }
        if let Some(i) = activated {
            self.activate_comparison_pane(i);
        }
    }
    fn start_slides(&mut self, ctx: &Context, seconds: u64, repeat: bool) {
        if self.visible.is_empty() {
            return;
        }
        let return_view = self.current_view();
        self.set_view(ViewMode::Single);
        if self.selected.is_none() {
            self.select(Some(self.visible[0].path.clone()));
        }
        self.zoom = 1.;
        self.slide_run = Some(SlideRun {
            seconds,
            repeat,
            paused: false,
            last: std::time::Instant::now(),
            return_view,
        });
        self.full_frame = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
        self.status = "幻灯片播放中".into();
    }
    fn stop_slides(&mut self, ctx: &Context) {
        if let Some(run) = self.slide_run.take() {
            self.full_frame = false;
            self.set_view(run.return_view);
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            self.status = "已退出幻灯片".into();
        }
    }
    fn tick_slides(&mut self, ctx: &Context) {
        let Some(run) = &mut self.slide_run else {
            return;
        };
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        if run.paused {
            return;
        }
        if self.canvas.is_none() {
            run.last = std::time::Instant::now();
            return;
        }
        if run.last.elapsed() < std::time::Duration::from_secs(run.seconds) {
            return;
        }
        run.last = std::time::Instant::now();
        let i = self
            .visible
            .iter()
            .position(|v| Some(&v.path) == self.selected.as_ref())
            .unwrap_or(0);
        if i + 1 < self.visible.len() {
            self.step_photo(1);
        } else if run.repeat && !self.visible.is_empty() {
            self.select(Some(self.visible[0].path.clone()));
        } else {
            self.stop_slides(ctx);
        }
    }
    fn toggle_full_frame(&mut self, ctx: &Context) {
        if self.slide_run.is_some() {
            self.stop_slides(ctx);
            return;
        }

        self.full_frame = !self.full_frame;
        if self.full_frame && self.grid {
            self.set_view(ViewMode::Single);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.full_frame));
    }
    fn change_edit(&mut self, ctx: &Context, edit: Edits) {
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
            .push(before, false);
        self.dirty.insert(path.clone());
        self.edits.insert(path, edit);
        self.changed = std::time::Instant::now();
        self.save_error = false;
        self.request();
        ctx.request_repaint_after(std::time::Duration::from_millis(450));
    }
    fn rotate_selected(&mut self, ctx: &Context, clockwise: bool) {
        if let Some(path) = &self.selected
            && decode::is_raw(path)
        {
            let mut e = self.edits.get(path).copied().unwrap_or_default();
            let steps = if clockwise { 1 } else { 3 };
            for _ in 0..steps {
                e.turns = (e.turns + 1) % 4;
                let [l, t, r, b] = e.crop;
                e.crop = [b, l, t, r];
            }
            e.bypass = false;
            self.change_edit(ctx, e);
        }
    }
    fn curve_editor(&mut self, ui: &mut Ui, e: &mut Edits) {
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("curve_channel")
                .selected_text(["RGB", "红色", "绿色", "蓝色"][self.curve_channel])
                .show_ui(ui, |ui| {
                    for (i, n) in ["RGB", "红色", "绿色", "蓝色"].into_iter().enumerate() {
                        ui.selectable_value(&mut self.curve_channel, i, n);
                    }
                });
            if ui.small_button("重设当前曲线").clicked() {
                e.curves[self.curve_channel] = [0.; 3];
                e.free_curves[self.curve_channel] = catalog::FreeCurve::default();
            }
        });
        let ch = self.curve_channel;
        let active = e.free_curves[ch].active;
        if ui
            .checkbox(&mut e.free_curves[ch].active, "自由节点曲线")
            .changed()
            && e.free_curves[ch].active
            && !active
            && e.free_curves[ch].count == 0
            && e.curves[ch] != [0.; 3]
        {
            for (i, v) in e.curves[ch].into_iter().enumerate() {
                let x = (i + 1) as f32 / 4.;
                e.free_curves[ch].insert([x, x + v]);
            }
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
            let pts: Vec<_> = [[0., 0.]]
                .into_iter()
                .chain(c.nodes[..c.count as usize].iter().copied())
                .chain([[1., 1.]])
                .map(graph)
                .collect();
            p.add(egui::Shape::line(pts, (1.8, color)));
            for (i, node) in c.nodes[..c.count as usize].iter().copied().enumerate() {
                p.circle_filled(
                    graph(node),
                    if i == self.free_curve_index { 5. } else { 3.5 },
                    if i == self.free_curve_index {
                        GOLD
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
    fn canvas_interaction(&mut self, ui: &Ui, r: egui::Rect, response: &egui::Response) {
        if let Some(pos) = ui
            .input(|i| i.pointer.hover_pos())
            .filter(|p| r.contains(*p))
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
        let Some(path) = self.selected.clone().filter(|p| decode::is_raw(p)) else {
            return;
        };
        if self.embedded {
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
                self.canvas_tool = CanvasTool::None;
            } else {
                self.status = "灰点样本太暗或已剪裁，请选择中间亮度灰点".into();
            }
        }
        if self.canvas_tool == CanvasTool::Retouch {
            let aspect = r.width() / r.height();
            let mut e = self.edits.get(&path).copied().unwrap_or_default();
            let painter = ui.painter().with_clip_rect(r);
            let [l, t, rr, b] = self.shown_edits.crop;
            let scale = (r.width() / (1. - l - rr)).min(r.height() / (1. - t - b));
            let to_screen = |point: [f32; 2]| {
                nefkon_core::render::local_position(point, &self.shown_edits, aspect, false)
                    .map(|[x, y]| egui::pos2(r.left() + x * r.width(), r.top() + y * r.height()))
            };
            for (i, p) in e.patches.iter().enumerate().filter(|(_, p)| p.active) {
                if let (Some(s), Some(t)) = (to_screen(p.source), to_screen(p.target)) {
                    let color = if i == self.patch_index {
                        GOLD
                    } else {
                        Color32::LIGHT_GRAY
                    };
                    painter.circle_stroke(s, p.radius * scale, (1_f32, color));
                    painter.circle_stroke(t, p.radius * scale, (1_f32, color));
                    painter.line_segment([s, t], (1_f32, color));
                }
            }
            if let Some(p) = self.patch_source.and_then(to_screen) {
                painter.circle_filled(p, 4., GOLD);
            }
            if response.clicked()
                && let Some(pos) = response.interact_pointer_pos().filter(|p| r.contains(*p))
            {
                let point = [
                    (pos.x - r.left()) / r.width(),
                    (pos.y - r.top()) / r.height(),
                ];
                if let Some(point) =
                    nefkon_core::render::local_position(point, &self.shown_edits, aspect, true)
                {
                    if let Some(source) = self.patch_source.take() {
                        if let Some(i) = e.patches.iter().position(|p| !p.active) {
                            e.patches[i] = catalog::ClonePatch {
                                active: true,
                                source,
                                target: point,
                                radius: 0.06,
                            };
                            self.patch_index = i;
                            e.bypass = false;
                            self.change_edit(ui.ctx(), e);
                        } else {
                            self.status = "最多八个独立克隆补丁".into();
                        }
                    } else {
                        self.patch_source = Some(point);
                    }
                }
            }
        }
        if self.canvas_tool == CanvasTool::Local {
            let aspect = r.width() / r.height();
            let mut e = self.edits.get(&path).copied().unwrap_or_default();
            let [l, t, rr, b] = self.shown_edits.crop;
            let radius_scale = (r.width() / (1. - l - rr)).min(r.height() / (1. - t - b));
            let painter = ui.painter().with_clip_rect(r);
            for (i, p) in e.local.iter().enumerate().filter(|(_, p)| p.active) {
                if let Some([x, y]) = nefkon_core::render::local_position(
                    p.position,
                    &self.shown_edits,
                    aspect,
                    false,
                ) {
                    let pt = egui::pos2(r.left() + x * r.width(), r.top() + y * r.height());
                    let color = if i == self.local_index {
                        GOLD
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
            if response.clicked()
                && let Some(pos) = response.interact_pointer_pos().filter(|p| r.contains(*p))
            {
                let at = [
                    (pos.x - r.left()) / r.width(),
                    (pos.y - r.top()) / r.height(),
                ];
                if let Some(point) =
                    nefkon_core::render::local_position(at, &self.shown_edits, aspect, true)
                {
                    if let Some(i) = e.local.iter().position(|p| {
                        p.active
                            && (p.position[0] - point[0]).abs() < 0.025
                            && (p.position[1] - point[1]).abs() < 0.025
                    }) {
                        self.local_index = i;
                    } else if let Some(i) = e.local.iter().position(|p| !p.active) {
                        e.local[i] = catalog::LocalPoint {
                            active: true,
                            position: point,
                            radius: 0.15,
                            ev: 0.,
                            saturation: 0.,
                        };
                        e.disabled_groups &= !32;
                        e.bypass = false;
                        self.local_index = i;
                        self.change_edit(ui.ctx(), e);
                    } else {
                        self.status = "最多八个独立局部控制点".into();
                    }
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
                    (2., GOLD),
                    egui::StrokeKind::Inside,
                );
                if response.drag_stopped() {
                    self.crop_start = None;
                    self.canvas_tool = CanvasTool::None;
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
    fn set_review(&mut self, ctx: &Context, rating: Option<u8>, red: Option<bool>) {
        let paths = self.marked_paths();
        let mut any = false;
        for path in paths {
            let before = self.edits.get(&path).copied().unwrap_or_default();
            let mut changed = before;
            if let Some(v) = rating {
                changed.rating = v;
            }
            if let Some(v) = red {
                changed.red = v;
            }
            if changed != before {
                self.history
                    .entry(path.clone())
                    .or_default()
                    .push(before, false);
                self.edits.insert(path.clone(), changed);
                self.dirty.insert(path);
                any = true;
            }
        }
        if any {
            self.changed = std::time::Instant::now();
            self.save_error = false;
            self.refresh();
            ctx.request_repaint_after(std::time::Duration::from_millis(450));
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
        match review {
            Some(chrome::Review::Stars(n)) => self.set_review(ctx, Some(n), None),
            Some(chrome::Review::Label) => self.set_review(ctx, None, Some(!edit.red)),
            Some(chrome::Review::Protect) => self.set_protected(ctx, !edit.protected),
            None => {}
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if chrome::arrow(ui, "下一项", false, i < self.visible.len()) {
                self.step_photo(1);
            }
            ui.add_sized(
                [if compact { 46. } else { 80. }, 21.],
                egui::Label::new(format!("{i} / {}", self.visible.len())),
            );
            if chrome::arrow(ui, "上一项", true, i > 1) {
                self.step_photo(-1);
            }
            if ui.available_width() > 35. {
                let caption = if ui.available_width() < 116. {
                    "…"
                } else if self.embedded {
                    "内嵌预览"
                } else {
                    "独立 sRGB"
                };
                let status = ui
                    .menu_button(caption, |ui| {
                        ui.label(&self.info);
                        ui.label(&self.status);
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
        self.files = files;
        self.active_album = Some(name.to_owned());
        self.edits.clear();
        self.history.clear();
        self.snapshots.clear();
        self.save_error = false;
        self.thumbs.clear();
        self.reference = None;
        self.compare_view = None;
        self.canvas = None;
        self.info.clear();
        for photo in &self.files {
            if let Some(p) = nefkon_core::nikon::sidecar_for(photo)
                && p.is_file()
                && let Ok(fields) = nefkon_core::nikon::read(&p)
            {
                let (rating, red) = fields.selection();
                self.edits.insert(
                    photo.clone(),
                    Edits {
                        rating: rating.unwrap_or(0),
                        red,
                        ev: fields
                            .exposure_ev
                            .filter(|v| (-5.0..=5.).contains(v))
                            .unwrap_or(0.),
                        ..Default::default()
                    },
                );
            }
            if let Ok((snap, e)) = nefkon_core::recipe::load(photo) {
                self.snapshots.insert(photo.clone(), snap);
                if let Some(e) = e {
                    self.edits.insert(photo.clone(), e);
                }
            }
        }
        self.jobs.folder(&self.files);
        self.filter.search.clear();
        self.filter.red = false;
        self.filter.stars = None;
        self.filter.format = catalog::FileFormat::All;
        self.select(None);
        self.refresh();
        self.status = format!("相册：{name}，{} 张可访问照片", self.files.len());
    }
    fn set_protected(&mut self, ctx: &Context, value: bool) {
        let paths = self.marked_paths();
        for p in paths {
            let before = self.edits.get(&p).copied().unwrap_or_default();
            let mut e = before;
            e.protected = value;
            if e != before {
                self.history
                    .entry(p.clone())
                    .or_default()
                    .push(before, false);
                self.edits.insert(p.clone(), e);
                self.dirty.insert(p);
            }
        }
        self.changed = std::time::Instant::now();
        self.save_error = false;
        ctx.request_repaint_after(std::time::Duration::from_millis(450));
    }
    fn paste_adjustments(&mut self, ctx: &Context) {
        let Some(clip) = self.clipboard else {
            return;
        };
        for path in self
            .marked_paths()
            .into_iter()
            .filter(|p| decode::is_raw(p))
        {
            let before = self.edits.get(&path).copied().unwrap_or_default();
            let e = Edits {
                rating: before.rating,
                red: before.red,
                protected: before.protected,
                ..clip
            };
            if e != before {
                self.history
                    .entry(path.clone())
                    .or_default()
                    .push(before, false);
                self.edits.insert(path.clone(), e);
                self.dirty.insert(path);
            }
        }
        self.changed = std::time::Instant::now();
        self.save_error = false;
        self.request();
        ctx.request_repaint_after(std::time::Duration::from_millis(450));
    }
    fn load_preferences(&mut self, force_auto: bool) {
        let Some(path) = &self.preference_path else {
            return;
        };
        if !path.exists() {
            return;
        }
        match nefkon_core::preferences::load(path) {
            Ok(p) => self.apply_preferences(p, force_auto),
            Err(e) => self.status = format!("独立设置读取失败，保留原设置文件：{e}"),
        }
    }
    fn apply_preferences(&mut self, p: nefkon_core::preferences::Preferences, force_auto: bool) {
        self.show_navigation = p.show_navigation;
        self.show_toolbar = p.show_toolbar;
        self.show_inspector = p.show_inspector;
        self.show_strip = p.show_strip;
        self.strip_vertical = p.strip_vertical;
        self.show_focus = p.show_focus;
        self.show_overlay = p.show_overlay;
        self.show_grid = p.show_grid;
        self.histogram_open = p.histogram_open;
        self.thumb_size = p.thumb_size;
        self.favorites = p.favorites;
        let mode = if force_auto || p.automatic_engine {
            Mode::Auto
        } else {
            Mode::Independent
        };
        if self.mode != mode {
            self.mode = mode;
            self.canvas = None;
            self.request();
        }
    }
    fn preferences_ui(&mut self, ctx: &Context) {
        if !self.preference_dialog {
            return;
        }
        let mut open = true;
        let mut save = false;
        let mut restore = false;
        egui::Window::new("选项 · 独立设置")
            .open(&mut open)
            .default_width(440.)
            .show(ctx, |ui| {
                ui.strong("界面与浏览");
                ui.checkbox(&mut self.show_navigation, "保存导航面板可见");
                ui.checkbox(&mut self.show_toolbar, "保存工具栏可见");
                ui.checkbox(&mut self.show_inspector, "保存调整面板可见");
                ui.checkbox(&mut self.show_strip, "保存胶片可见");
                ui.checkbox(&mut self.strip_vertical, "保存左侧胶片方向");
                ui.checkbox(&mut self.show_focus, "保存焦点显示");
                ui.checkbox(&mut self.show_overlay, "保存拍摄信息");
                ui.checkbox(&mut self.show_grid, "保存辅助网格");
                ui.checkbox(&mut self.histogram_open, "保存直方图展开");
                ui.add(
                    egui::Slider::new(&mut self.thumb_size, 110.0..=235.).text("默认缩略图大小"),
                );
                ui.label(format!("收藏夹 {} 项", self.favorites.len()));
                let mut mode = self.mode == Mode::Auto;
                if ui
                    .checkbox(&mut mode, "启动时自动选择引擎（当前回退 Rust）")
                    .changed()
                {
                    self.mode = if mode { Mode::Auto } else { Mode::Independent };
                    self.request();
                }
                ui.label("保存模式");
                ui.label("● 独立无损配方（不会写入原片）");
                ui.add_enabled(
                    false,
                    egui::RadioButton::new(false, "原厂双向同步（未具备授权与验证）"),
                );
                ui.horizontal(|ui| {
                    save = ui.button("保存独立设置").clicked();
                    restore = ui.button("恢复独立默认设置").clicked();
                });
                ui.weak("明确保存后才会写入 NefKon 自己的配置文件；不读取或修改尼康工坊偏好。");
            });
        if restore {
            self.apply_preferences(Default::default(), false);
        }
        if save {
            let p = nefkon_core::preferences::Preferences {
                show_navigation: self.show_navigation,
                show_toolbar: self.show_toolbar,
                show_inspector: self.show_inspector,
                show_strip: self.show_strip,
                strip_vertical: self.strip_vertical,
                show_focus: self.show_focus,
                show_overlay: self.show_overlay,
                show_grid: self.show_grid,
                histogram_open: self.histogram_open,
                thumb_size: self.thumb_size,
                automatic_engine: self.mode == Mode::Auto,
                favorites: self.favorites.clone(),
                ..Default::default()
            };
            self.status = if let Some(path) = &self.preference_path {
                match nefkon_core::preferences::save(path, &p) {
                    Ok(()) => "已保存独立设置".into(),
                    Err(e) => format!("独立设置保存失败：{e}"),
                }
            } else {
                "当前环境没有配置文件目录".into()
            };
        }
        self.preference_dialog = open;
    }
    fn open_explorer(&mut self) {
        #[cfg(target_os = "windows")]
        {
            if let Err(e) = std::process::Command::new("explorer.exe")
                .arg(&self.current_dir)
                .spawn()
            {
                self.status = format!("打开资源管理器失败：{e}");
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            self.status = "当前平台未接入系统目录浏览器".into();
        }
    }
    fn request_directory_input(&mut self, ctx: &egui::Context) {
        self.show_navigation = true;
        self.nav_path_open = true;
        ctx.memory_mut(|m| m.request_focus(egui::Id::new("directory_entry")));
    }
    fn export_selected(&mut self, ext: &str) {
        if self.exporting {
            return;
        }
        if let Some(path) = self.selected.clone().filter(|p| decode::is_raw(p)) {
            let edit = self.edits.get(&path).copied().unwrap_or_default();
            match jobs::output_path(&path, edit, ext) {
                Ok(out) => {
                    self.jobs.export(
                        path,
                        edit,
                        out,
                        self.small_export.then_some(2000),
                        self.mode,
                    );
                    self.exporting = true;
                    self.status = "正在从原始采样导出…".into();
                }
                Err(e) => self.status = e.to_string(),
            }
        }
    }
    fn navigation(&mut self, ui: &mut Ui) {
        let reference = components::reference(ui.ctx());
        if reference {
            chrome::heading(ui, "导航", &mut self.navigator_open, 31.);
        } else {
            ui.horizontal(|ui| {
                ui.strong("▼  导航");
                if ui.small_button("◀").clicked() {
                    self.show_navigation = false;
                }
            });
        }
        if !reference || self.navigator_open {
            let (rect, _) = ui.allocate_exact_size(
                vec2(ui.available_width(), if reference { 95. } else { 118. }),
                egui::Sense::hover(),
            );
            ui.painter().rect_filled(rect, 0., INK);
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
                    "未选择照片",
                    egui::FontId::proportional(12.),
                    Color32::GRAY,
                );
            }
        }
        ui.separator();
        if reference {
            chrome::heading(ui, "收藏夹", &mut self.favorites_open, 23.);
        }
        let mut target = None;
        if !reference || self.favorites_open {
            ui.horizontal(|ui| {
                if !reference {
                    ui.strong("▼  收藏夹");
                } else {
                    ui.label("收藏当前目录");
                }
                if ui
                    .small_button("+")
                    .on_hover_text("将当前文件夹加入本次会话收藏夹")
                    .clicked()
                    && !self.favorites.contains(&self.current_dir)
                {
                    self.favorites.push(self.current_dir.clone());
                }
            });
            for f in &self.favorites {
                if ui
                    .add(
                        egui::Button::new(name(f))
                            .selected(f == &self.current_dir)
                            .frame(false)
                            .truncate(),
                    )
                    .on_hover_text(f.display().to_string())
                    .clicked()
                {
                    target = Some(f.clone());
                }
            }
            if self.favorites.is_empty() {
                ui.weak("尚未收藏");
            }
        }
        ui.separator();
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
                                    .selected(self.active_album.as_deref() == Some(name.as_str()))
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
        if reference {
            chrome::heading(ui, "文件夹", &mut self.folders_open, 23.);
        } else {
            ui.separator();
            ui.horizontal(|ui| {
                ui.strong("▼  文件夹");
                if components::modern(ui.ctx()) {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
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
                }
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
                if ui.button("打开文件夹").clicked()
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
        if !reference || self.folders_open {
            egui::Frame::new()
                .fill(FIELD)
                .inner_margin(3.)
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("folder_tree")
                        .show(ui, |ui| {
                            if reference {
                                ui.set_min_height(ui.available_height().max(0.));
                                ui.spacing_mut().item_spacing.y = 0.;
                            }
                            ui.set_min_width(ui.available_width());
                            let ancestors: Vec<_> = self.current_dir.ancestors().skip(1).collect();
                            for (depth, a) in ancestors.into_iter().rev().enumerate() {
                                if folder_row(ui, a, depth as f32 * 9., false) {
                                    target = Some(a.to_path_buf());
                                }
                            }
                            let depth = (self.current_dir.components().count().min(5) as f32) * 9.;
                            if self.nav_siblings.is_empty() {
                                if folder_row(ui, &self.current_dir, depth, true) {
                                    target = Some(self.current_dir.clone());
                                }
                                for child in &self.nav_dirs {
                                    if folder_row(ui, child, depth + 10., false) {
                                        target = Some(child.clone());
                                    }
                                }
                            } else {
                                for sibling in &self.nav_siblings {
                                    let selected = sibling == &self.current_dir;
                                    if folder_row(ui, sibling, depth, selected) {
                                        target = Some(sibling.clone());
                                    }
                                    if selected {
                                        for child in &self.nav_dirs {
                                            if folder_row(ui, child, depth + 10., false) {
                                                target = Some(child.clone());
                                            }
                                        }
                                    }
                                }
                            }
                        });
                });
        }
        if let Some(p) = target {
            self.open(p);
        }
    }
    fn pin_reference(&mut self) {
        self.compare_view = None;
        if self.reference.is_some() {
            self.reference = None;
        } else if let (Some(tex), Some(path)) = (&self.canvas, &self.selected) {
            self.reference = Some((format!("{} · {}", name(path), self.info), tex.clone()));
            self.grid = false;
        }
    }
    fn menu_bar(&mut self, ctx: &egui::Context, ui: &mut Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            if components::reference(ctx) {
                ui.spacing_mut().item_spacing.x = 4.;
            }
            ui.menu_button("文件(F)", |ui| {
                if ui
                    .add_enabled(self.selected.is_some(), egui::Button::new("打开方式…"))
                    .clicked()
                {
                    if let Some(p) = self.selected.as_deref() {
                        self.utility.external(p);
                    }
                    ui.close();
                }
                if ui.button("高级导出设置…").clicked() {
                    self.utility.export(&self.current_dir);
                    ui.close();
                }
                if ui.button("传输照片…").clicked() {
                    self.utility.import(&self.current_dir);
                    ui.close();
                }
                if ui.button("页面设置 / 打印预览    Ctrl+P").clicked() {
                    self.utility.print(&self.current_dir);
                    ui.close();
                }

                if ui.button("打开照片或文件夹").clicked() {
                    self.request_directory_input(ctx);
                    ui.close();
                }
                if ui.button("保存调整    Ctrl+S").clicked() {
                    self.flush();
                    ui.close();
                }
                if ui.button("导出… Ctrl+E").clicked() {
                    self.export_dialog = true;
                    ui.close();
                }
                if ui.button("导出当前 JPEG").clicked() {
                    self.export_selected("jpg");
                    ui.close();
                }
                if ui.button("导出当前 RGB16 TIFF").clicked() {
                    self.export_selected("tif");
                    ui.close();
                }
                ui.separator();
                if ui.button("退出").clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    ui.close();
                }
            });
            ui.menu_button("编辑(E)", |ui| {
                if ui.button("选项 Ctrl+K").clicked() {
                    self.preference_dialog = true;
                    ui.close();
                }
                if ui.button("全选 Ctrl+A").clicked() {
                    self.mark_all();
                    ui.close();
                }
                if ui.button("反转选择 Ctrl+I").clicked() {
                    self.mark_invert();
                    ui.close();
                }
                if ui.button("取消所有选择").clicked() {
                    self.marked.clear();
                    self.select(None);
                    ui.close();
                }

                if ui.button("撤销调整    Ctrl+Z").clicked() {
                    self.history_step(false);
                    ui.close();
                }
                if ui.button("重做调整    Ctrl+Y").clicked() {
                    self.history_step(true);
                    ui.close();
                }
            });
            ui.menu_button("浏览器(B)", |ui| {
                if ui.button("新建文件夹 Ctrl+N").clicked() {
                    self.utility.new_folder(&self.current_dir);
                    ui.close();
                }
                if ui
                    .add_enabled(self.selected.is_some(), egui::Button::new("重命名照片 F2"))
                    .clicked()
                {
                    if self.flush()
                        && let Some(p) = self.selected.clone()
                    {
                        self.utility.rename(&p);
                    }
                    ui.close();
                }
                if ui
                    .add_enabled(
                        self.selected.is_some(),
                        egui::Button::new("复制选中照片到文件夹"),
                    )
                    .clicked()
                {
                    if self.flush() {
                        self.utility.copy(self.marked_paths());
                    }
                    ui.close();
                }

                if ui.button("在资源管理器中查看").clicked() {
                    self.open_explorer();
                    ui.close();
                }

                if ui.button("上一个文件").clicked() {
                    self.step_photo(-1);
                    ui.close();
                }
                if ui.button("下一个文件").clicked() {
                    self.step_photo(1);
                    ui.close();
                }
                if ui.button("清除全部筛选").clicked() {
                    self.filter.red = false;
                    self.filter.stars = None;
                    self.refresh();
                    ui.close();
                }
            });
            ui.menu_button("图像(I)", |ui| {
                if ui.button("保护选中照片").clicked() {
                    self.set_protected(ctx, true);
                    ui.close();
                }
                if ui.button("解除选中保护").clicked() {
                    self.set_protected(ctx, false);
                    ui.close();
                }
                ui.menu_button("添加选中照片到相册", |ui| {
                    let names = self
                        .album_book
                        .albums
                        .iter()
                        .map(|a| a.name.clone())
                        .collect::<Vec<_>>();
                    for n in names {
                        if ui.button(&n).clicked() {
                            let paths = self.marked_paths();
                            if let Ok(count) = self.album_book.add(&n, &paths)
                                && self.save_albums()
                            {
                                self.status = format!("已添加 {count} 张到相册 {n}");
                            }
                            ui.close();
                        }
                    }
                });
                if let Some(a) = self.active_album.clone()
                    && ui.button("从当前相册移除选中（不删照片）").clicked()
                {
                    let paths = self.marked_paths();
                    if self.album_book.remove(&a, &paths).is_ok() && self.save_albums() {
                        self.open_album(&a);
                    }
                    ui.close();
                }

                ui.menu_button("设置选中照片评级", |ui| {
                    for n in 0..=5 {
                        if ui.button(format!("{n} 星")).clicked() {
                            self.set_review(ctx, Some(n), None);
                            ui.close();
                        }
                    }
                });
                if ui.button("选中照片设红标").clicked() {
                    self.set_review(ctx, None, Some(true));
                    ui.close();
                }

                if ui.button("幻灯片…").clicked() {
                    self.utility.slideshow();
                    ui.close();
                }

                if ui.button("固定或退出对比").clicked() {
                    self.pin_reference();
                    ui.close();
                }
                if ui.button("适合窗口").clicked() {
                    self.fit_view();
                    ui.close();
                }
                ui.checkbox(&mut self.show_focus, "对焦区域");
            });
            ui.menu_button("调整(A)", |ui| {
                if ui.button("复制所有调整 Ctrl+Shift+C").clicked() {
                    if let Some(p) = &self.selected {
                        self.clipboard = self.edits.get(p).copied().map(|e| e.appearance());
                    }
                    ui.close();
                }
                if ui
                    .add_enabled(
                        self.clipboard.is_some(),
                        egui::Button::new("粘贴调整到选中照片 Ctrl+Shift+V"),
                    )
                    .clicked()
                {
                    self.paste_adjustments(ctx);
                    ui.close();
                }

                if ui.button("打开调整面板").clicked() {
                    self.show_inspector = true;
                    self.inspector = Inspector::Adjust;
                    ui.close();
                }
                if ui.button("保存独立配方").clicked() {
                    self.flush();
                    ui.close();
                }
            });
            ui.menu_button("显示(V)", |ui| {
                for mode in [
                    ViewMode::Grid,
                    ViewMode::List,
                    ViewMode::Single,
                    ViewMode::Two,
                    ViewMode::Four,
                    ViewMode::BeforeAfter,
                ] {
                    if ui
                        .selectable_label(self.current_view() == mode, mode.name())
                        .clicked()
                    {
                        self.set_view(mode);
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button("全屏 F").clicked() {
                    self.toggle_full_frame(ctx);
                    ui.close();
                }
                ui.checkbox(&mut self.show_overlay, "图像信息叠层");
                ui.checkbox(&mut self.show_strip, "胶片缩略图");
            });
            ui.menu_button("窗口(W)", |ui| {
                ui.label("组件外观");
                for (style, label) in [
                    (Appearance::Reference, "工坊布局"),
                    (Appearance::Studio, "NefKon 现代工作区"),
                    (Appearance::Classic, "工坊参照工作区"),
                ] {
                    if ui
                        .selectable_label(components::mode(ctx) == style, label)
                        .clicked()
                    {
                        if style == Appearance::Classic {
                            self.tool_search.clear();
                            components::set_filter(ctx, "");
                        }
                        components::set_mode(ctx, style);
                        ui.close();
                    }
                }
                ui.separator();
                ui.checkbox(&mut self.show_toolbar, "工具栏显示");
                ui.checkbox(&mut self.show_navigation, "显示导航");
                ui.checkbox(&mut self.show_inspector, "显示调整面板");
                ui.checkbox(&mut self.strip_vertical, "左侧垂直胶片");
            });
            ui.menu_button("帮助(H)", |ui| {
                ui.label("NefKon · 独立 Rust 试用版");
                ui.label("帮助: README.md");
                ui.weak("不具备尼康原厂全部功能或像素一致性");
            });
        });
    }
    fn original_display_size(&self) -> Option<Vec2> {
        // Physical source raster, never infer full RAW dimensions from a downsampled preview.
        if self.native_zoom && self.canvas_native {
            return self.canvas.as_ref().map(TextureHandle::size_vec2);
        }
        if let Some(m) = &self.meta
            && let Some(f) = m.focus
        {
            let [w, h] = f.frame;
            let mut size = vec2(f32::from(w), f32::from(h));
            let e = self.shown_edits.effective();
            if (m.orientation >= 5) ^ (e.turns % 2 == 1) {
                size = vec2(size.y, size.x);
            }
            let [l, t, r, b] = e.crop;
            size.x *= 1. - l - r;
            size.y *= 1. - t - b;
            if size.x > 0. && size.y > 0. {
                return Some(size.round());
            }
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
            self.native_zoom = true;
            self.request();
        }
    }
    fn source_zoom(&mut self, pct: f32) {
        self.fixed_zoom_percent = Some(pct.clamp(5., 100.));
        self.zoom = 1.;
        if self.native_zoom {
            self.native_zoom = false;
            self.request();
        }
    }
    fn adjust_zoom(&mut self, ratio: f32) {
        if self.native_zoom {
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
        let mut changed = false;
        if reference {
            ui.add_space(13.);
        }
        let filter = ui.menu_button(if reference { "   " } else { "筛选与排序" }, |ui| {
            changed |= ui
                .checkbox(&mut self.filter.pair, "合并 RAW + JPEG")
                .changed();
            changed |= ui.checkbox(&mut self.filter.red, "红标").changed();
            changed |= ui
                .selectable_value(&mut self.filter.stars, Some(3), "三星")
                .clicked();
            if ui.button("清除筛选").clicked() {
                self.filter.stars = None;
                self.filter.red = false;
                self.filter.search.clear();
                self.filter.format = catalog::FileFormat::All;
                changed = true;
            }
            let prior = self.filter.format;
            egui::ComboBox::from_id_salt("studio-format-filter")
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
            changed |= prior != self.filter.format;
            let old = self.filter.search.clone();
            utility::text_input(
                ui,
                ui.make_persistent_id("photo_search"),
                "搜索文件名",
                &mut self.filter.search,
            );
            changed |= old != self.filter.search;
            ui.label(format!(
                "{} 项 / {} 文件 · 已选 {} 张",
                self.visible.len(),
                self.files.len(),
                self.marked_paths().len()
            ));
            if ui.button("关闭筛选菜单").clicked() {
                ui.close();
            }
        });
        if reference {
            ui.add_space(9.);
            chrome::filter(
                ui,
                &filter.response,
                self.filter.red
                    || self.filter.stars.is_some()
                    || !self.filter.search.is_empty()
                    || self.filter.format != catalog::FileFormat::All,
            );
            filter.response.on_hover_text("筛选与排序");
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
                for s in [
                    catalog::Sort::NameAsc,
                    catalog::Sort::NameDesc,
                    catalog::Sort::Newest,
                    catalog::Sort::Oldest,
                    catalog::Sort::Rating,
                ] {
                    ui.selectable_value(&mut self.filter.sort, s, s.label());
                }
            });
        changed |= old != self.filter.sort;
        if changed {
            self.refresh();
        }
        if let Some(v) = self.compare_view.as_mut() {
            ui.menu_button("比较选项", |ui| {
                ui.checkbox(&mut v.linked, "联动缩放")
                    .on_hover_text("拖动画面查看细节，联动时同步图像中的相对位置");
                if v.kind == ViewMode::BeforeAfter {
                    ui.checkbox(&mut v.before_original, "显示无调整原始基准");
                    if ui.button("以当前设置重建比较基准").clicked() {
                        v.before = self
                            .selected
                            .as_ref()
                            .and_then(|p| self.edits.get(p))
                            .copied()
                            .unwrap_or_default()
                            .appearance();
                        v.before_original = false;
                    }
                }
            });
        }
    }
    fn zoom_row(&mut self, ui: &mut Ui, reference: bool) {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if reference {
                ui.add_space(12.);
                ui.spacing_mut().item_spacing.x = 7.;
                ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::from_gray(83);
            }
            if self.grid {
                ui.add(egui::Slider::new(&mut self.thumb_size, 110.0..=235.).text("缩略图尺寸"));
            } else {
                if if reference {
                    chrome::zoom(ui, true)
                } else {
                    ui.small_button("+").on_hover_text("放大").clicked()
                } {
                    self.adjust_zoom(1.25);
                }
                if if reference {
                    chrome::zoom(ui, false)
                } else {
                    ui.small_button("−").on_hover_text("缩小").clicked()
                } {
                    self.adjust_zoom(0.8);
                }
                let text = if self.native_zoom && self.canvas_native {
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
                        for p in [10., 13., 25., 50., 75.] {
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
                        true,
                        format!("缩放倍率 {text}"),
                    )
                });
                combo
                    .response
                    .on_hover_text("源图物理像素比例；未确认原图尺寸时显示适窗倍率");
                let native = ui.add_enabled(
                    self.reference.is_none(),
                    egui::Button::new(if reference { "×1" } else { "1:1" }),
                );
                native.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        ui.is_enabled(),
                        "100% 原尺寸",
                    )
                });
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
                let fit = ui.button("适窗");
                fit.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "适合窗口")
                });
                if fit.on_hover_text("适合窗口").clicked() {
                    self.fit_view();
                }
            }
        });
    }
    fn photo_overlay(&self, painter: &egui::Painter, area: egui::Rect) {
        if !self.show_overlay {
            return;
        }
        let Some(m) = &self.meta else { return };
        if components::modern(painter.ctx()) {
            let reference = components::reference(painter.ctx());
            let mut lines = Vec::new();
            if !m.time.is_empty() {
                let mut time = m.time.replacen(':', "/", 2);
                if reference && !m.subsecond.is_empty() {
                    time.push('.');
                    time.push_str(&m.subsecond);
                }
                lines.push(time);
            }
            if !m.model.is_empty() {
                lines.push(m.model.replacen("NIKON ", "Nikon ", 1));
            }
            let dimensions = m.focus.map(|f| format!("{}×{}", f.frame[0], f.frame[1]));
            if !m.lens.is_empty() {
                lines.push(m.lens.clone());
            }
            let mb = self
                .selected
                .as_deref()
                .and_then(|p| std::fs::metadata(p).ok())
                .map(|s| format!("{:.1} MB", s.len() as f64 / 1_048_576.));
            let details = [dimensions, mb]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
            if !details.is_empty() {
                lines.push(details);
            }
            let exposure = [
                m.focal.filter(|v| *v > 0.).map(|v| format!("{v}mm")),
                m.iso.map(|v| format!("ISO {v}")),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            if !exposure.is_empty() {
                lines.push(exposure);
            }
            let shutter = m.shutter.filter(|v| *v > 0.).map(|v| {
                if v < 1. {
                    format!("1/{:.0}s", 1. / v)
                } else {
                    format!("{v:.1}s")
                }
            });
            let aperture = m.aperture.filter(|v| *v > 0.).map(|v| format!("f/{v:.1}"));
            let speed = [shutter, aperture]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
            if !speed.is_empty() {
                lines.push(speed);
            }
            let e = self.shown_edits.effective();
            if self.selected.as_ref().is_some_and(|p| decode::is_raw(p)) {
                lines.push(format!(
                    "{:+.2} EV · {}",
                    e.ev,
                    if e.wb_kelvin > 0 {
                        format!("独立 WB {}K", e.wb_kelvin)
                    } else {
                        "独立原始 WB".into()
                    }
                ));
            }
            if lines.is_empty() {
                return;
            }
            let narrow = reference && area.width() < 390.;
            let font = egui::FontId::proportional(if narrow {
                10.5
            } else if reference {
                14.
            } else {
                13.
            });
            let longest = lines
                .iter()
                .map(|line| {
                    painter
                        .layout_no_wrap(line.clone(), font.clone(), Color32::WHITE)
                        .size()
                        .x
                })
                .fold(0_f32, f32::max);
            let inset = if reference && !narrow { 22. } else { 11. };
            let pitch = if narrow {
                15.
            } else if reference {
                23.5
            } else {
                21.
            };
            let w = (area.width() - 20.).clamp(
                1.,
                if reference {
                    (longest + 2. * inset).max(if narrow { 135. } else { 229.5 })
                } else {
                    270.
                },
            );
            let h = lines.len() as f32 * pitch + if reference { 21. } else { 18. };
            if w < 135. || area.height() < h + 12. {
                return;
            }
            let r = egui::Rect::from_min_size(
                area.min
                    + if reference {
                        vec2(1., 2.)
                    } else {
                        vec2(10., 10.)
                    },
                vec2(w, h),
            );
            painter.rect_filled(r, 5., Color32::from_rgba_unmultiplied(30, 30, 30, 232));
            painter.rect_stroke(
                r,
                5.,
                (1., Color32::from_gray(76)),
                egui::StrokeKind::Inside,
            );
            for (i, s) in lines.iter().enumerate() {
                painter.with_clip_rect(r.shrink(8.)).text(
                    r.min + vec2(inset, 11. + i as f32 * pitch),
                    egui::Align2::LEFT_TOP,
                    s,
                    font.clone(),
                    Color32::from_gray(230),
                );
            }
            return;
        }
        let dates = m.time.replacen(':', "/", 2);
        let lines = [
            dates,
            m.model.clone(),
            m.lens.clone(),
            format!(
                "{} mm  · ISO {}",
                m.focal.map(|v| format!("{v:.1}")).unwrap_or_default(),
                m.iso.unwrap_or(0)
            ),
            format!(
                "{} · {}",
                m.shutter
                    .map(|v| if v > 0. && v < 1. {
                        format!("1/{:.0}s", 1. / v)
                    } else {
                        format!("{v}s")
                    })
                    .unwrap_or_default(),
                m.aperture.map(|v| format!("f/{v:.1}")).unwrap_or_default()
            ),
        ];
        let w = (area.width() - 12.).clamp(1., 270.);
        let r = egui::Rect::from_min_size(area.min + vec2(9., 9.), vec2(w, 114.));
        if r.width() < 125. || area.height() < 130. {
            return;
        }
        painter.rect_filled(r, 2., Color32::from_black_alpha(181));
        painter.rect_stroke(
            r,
            2.,
            (1., Color32::from_gray(72)),
            egui::StrokeKind::Inside,
        );
        for (i, line) in lines.iter().enumerate() {
            painter.with_clip_rect(r.shrink(7.)).text(
                r.min + vec2(10., 9. + i as f32 * 19.),
                egui::Align2::LEFT_TOP,
                line,
                egui::FontId::proportional(12.),
                Color32::WHITE,
            );
        }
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
    fn mark_all(&mut self) {
        self.marked = self.visible.iter().map(|i| i.path.clone()).collect();
    }
    fn mark_invert(&mut self) {
        let prior: HashSet<_> = self.marked_paths().into_iter().collect();
        self.marked = self
            .visible
            .iter()
            .map(|i| i.path.clone())
            .filter(|p| !prior.contains(p))
            .collect();
        if self.marked.is_empty() {
            self.select(None);
        } else if let Some(p) = self.visible.iter().find(|i| self.marked.contains(&i.path)) {
            self.select(Some(p.path.clone()));
        }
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
        let film = layout == GalleryLayout::Vertical && components::reference(ui.ctx());
        let film_side = (ui.available_width() - 62.5).clamp(64., 260.);
        let tile = match layout {
            GalleryLayout::Vertical if film => vec2(ui.available_width() - 4., film_side + 92.),
            GalleryLayout::Grid => vec2(self.thumb_size, self.thumb_size * 0.79 + 12.),
            GalleryLayout::Horizontal => vec2(126., 106.),
            GalleryLayout::Vertical => vec2(
                ui.available_width().max(90.) - 4.,
                (ui.available_width() * 0.88 + 20.).clamp(95., 230.),
            ),
            GalleryLayout::List => vec2(
                ui.available_width().max(90.) - 4.,
                (self.thumb_size * 0.29).clamp(45., 90.),
            ),
        };
        let mut show = |ui: &mut Ui| {
            for item in &self.visible {
                let (rect, r) = ui.allocate_exact_size(tile, egui::Sense::click());
                let active = self.selected.as_ref() == Some(&item.path);
                let selected = active || self.marked.contains(&item.path);
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        true,
                        format!("照片 {}", name(&item.path)),
                    )
                });
                if selected && self.reveal_selected {
                    r.scroll_to_me(Some(egui::Align::Center));
                }
                let p = ui.painter();
                if film {
                    let frame = egui::Rect::from_min_size(
                        rect.min + vec2(30.5, 18.5),
                        Vec2::splat(film_side),
                    );
                    if let Some(t) = self.thumbs.get(&item.path) {
                        let size = t.size_vec2();
                        let side = frame.width() - 10.;
                        p.image(
                            t.id(),
                            egui::Rect::from_center_size(
                                frame.center(),
                                size * (side / size.max_elem()),
                            ),
                            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                            Color32::WHITE,
                        );
                    }
                    if selected || r.hovered() {
                        p.rect_stroke(
                            frame,
                            0.,
                            (
                                2.6,
                                if active {
                                    Color32::WHITE
                                } else if selected {
                                    GOLD
                                } else {
                                    Color32::GRAY
                                },
                            ),
                            egui::StrokeKind::Inside,
                        );
                    }
                    let edit = self.edits.get(&item.path).copied().unwrap_or_default();
                    let start = frame.left_bottom() + vec2(4., 12.);
                    if edit.rating > 0 || r.hovered() {
                        for n in 1..=5 {
                            p.text(
                                start + vec2(n as f32 * 14., 0.),
                                egui::Align2::CENTER_CENTER,
                                "★",
                                egui::FontId::proportional(12.),
                                if edit.rating >= n {
                                    GOLD
                                } else {
                                    Color32::from_gray(78)
                                },
                            );
                        }
                    }
                    if edit.red {
                        p.circle_filled(
                            frame.right_bottom() + vec2(-31., 12.),
                            5.,
                            Color32::LIGHT_RED,
                        );
                    }
                    if edit.protected {
                        p.text(
                            frame.right_bottom() + vec2(-2., 12.),
                            egui::Align2::RIGHT_CENTER,
                            "保护",
                            egui::FontId::proportional(10.),
                            GOLD,
                        );
                    }
                    let title = egui::Rect::from_min_size(
                        start + vec2(0., 10.),
                        vec2((film_side - 20.).max(90.), 20.),
                    );
                    p.with_clip_rect(title).text(
                        title.left_center(),
                        egui::Align2::LEFT_CENTER,
                        name(&item.path),
                        egui::FontId::proportional(12.),
                        Color32::LIGHT_GRAY,
                    );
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
                    if decode::is_raw(&item.path) {
                        let m = frame.center_bottom() + vec2(-16., 53.);
                        p.rect_stroke(
                            egui::Rect::from_center_size(m, Vec2::splat(13.)),
                            0.,
                            (1., Color32::GRAY),
                            egui::StrokeKind::Inside,
                        );
                        p.rect_stroke(
                            egui::Rect::from_center_size(m, Vec2::splat(7.)),
                            0.,
                            (1., Color32::GRAY),
                            egui::StrokeKind::Inside,
                        );
                        if item.jpeg.is_some() {
                            p.text(
                                m + vec2(11., 0.),
                                egui::Align2::LEFT_CENTER,
                                "+ JPEG",
                                egui::FontId::proportional(10.),
                                Color32::GRAY,
                            );
                        }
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
                p.rect_filled(
                    rect,
                    0.,
                    if selected {
                        Color32::from_gray(20)
                    } else {
                        INK
                    },
                );
                let area = if layout == GalleryLayout::List {
                    egui::Rect::from_min_size(
                        rect.min + vec2(5., 5.),
                        vec2(62., rect.height() - 10.),
                    )
                } else {
                    rect.shrink2(vec2(9., 16.)).translate(vec2(0., -8.))
                };
                if let Some(t) = self.thumbs.get(&item.path) {
                    let size = t.size_vec2();
                    let factor = (area.size() / size).min_elem();
                    p.image(
                        t.id(),
                        egui::Rect::from_center_size(area.center(), size * factor),
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                        Color32::WHITE,
                    );
                }
                let mut label = name(&item.path);
                if item.jpeg.is_some() {
                    label.push_str(" +");
                }
                if layout == GalleryLayout::List {
                    let e = self.edits.get(&item.path).copied().unwrap_or_default();
                    label.push_str(&format!(
                        "     {}     {}星     {}",
                        item.path
                            .extension()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .to_ascii_uppercase(),
                        e.rating,
                        if e.red { "红标" } else { "—" }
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
                p.with_clip_rect(rect).text(
                    origin,
                    align,
                    label,
                    egui::FontId::proportional(12.),
                    if selected {
                        Color32::WHITE
                    } else {
                        Color32::LIGHT_GRAY
                    },
                );
                if let Some(edit) = self.edits.get(&item.path) {
                    if edit.protected {
                        p.text(
                            rect.left_bottom() - vec2(0., 6.),
                            egui::Align2::LEFT_BOTTOM,
                            "保护",
                            egui::FontId::proportional(10.),
                            GOLD,
                        );
                    }
                    if edit.red {
                        p.circle_filled(rect.left_top() + vec2(12., 12.), 5., Color32::LIGHT_RED);
                    }
                    if edit.rating > 0 {
                        p.text(
                            rect.right_top() - vec2(8., -6.),
                            egui::Align2::RIGHT_TOP,
                            format!("★ {}", edit.rating),
                            egui::FontId::proportional(13.),
                            GOLD,
                        );
                    }
                }
                if selected || r.hovered() {
                    p.rect_stroke(
                        if layout == GalleryLayout::Vertical {
                            area.expand(4.)
                        } else {
                            rect
                        },
                        0.,
                        (
                            2.,
                            if selected {
                                if active { Color32::WHITE } else { GOLD }
                            } else {
                                Color32::GRAY
                            },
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
        };
        match layout {
            GalleryLayout::Grid => {
                egui::ScrollArea::vertical()
                    .id_salt("grid")
                    .show(ui, |ui| ui.horizontal_wrapped(&mut show));
            }
            GalleryLayout::Horizontal => {
                egui::ScrollArea::horizontal()
                    .id_salt("film_h")
                    .show(ui, |ui| ui.horizontal(&mut show));
            }
            GalleryLayout::Vertical | GalleryLayout::List => {
                egui::ScrollArea::vertical()
                    .id_salt("film_v")
                    .show(ui, |ui| ui.vertical(&mut show));
            }
        }
        self.reveal_selected = false;
        if let Some((path, open, modifiers)) = pick {
            self.gallery_pick(path, modifiers);
            if open {
                self.grid = false;
            }
        }
    }

    fn histogram_ui(&self, ui: &mut Ui) {
        let (rect, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), 115.), egui::Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 2., INK);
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
            let line = values
                .iter()
                .enumerate()
                .map(|(i, &n)| {
                    egui::pos2(
                        rect.left() + i as f32 * rect.width() / 255.,
                        rect.bottom() - rect.height() * (n as f32 / peak).sqrt(),
                    )
                })
                .collect();
            p.add(egui::Shape::line(line, (1., color)));
        }
        ui.weak("当前预览 · RGB");
    }
    fn inspector_ui(&mut self, ui: &mut Ui) {
        if components::reference(ui.ctx()) {
            ui.add_space(5.);
        }
        ui.horizontal(|ui| {
            if ui
                .selectable_label(
                    self.histogram_open,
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
            if components::mode(ui.ctx()) == Appearance::Studio
                && self.inspector == Inspector::Adjust
            {
                let r = ui.add_sized(
                    [24., 21.],
                    egui::Button::new("")
                        .frame(false)
                        .selected(self.tool_search_open),
                );
                let center = r.rect.center() - vec2(1.5, 1.5);
                let color = if self.tool_search_open || r.has_focus() {
                    GOLD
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
                if r.on_hover_text("搜索调整工具 Ctrl+F").clicked() {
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
        if self.histogram_open {
            self.histogram_ui(ui);
        }
        ui.separator();
        ui.columns(3, |cols| {
            for (col, (value, name)) in cols.iter_mut().zip([
                (Inspector::Adjust, "调整"),
                (Inspector::Info, "信息"),
                (Inspector::Metadata, "XMP/IPTC"),
            ]) {
                let active = self.inspector == value;
                let response = if components::mode(col.ctx()) == Appearance::Studio {
                    components::tab(col, name, active)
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
        ui.separator();
        if self.inspector == Inspector::Adjust
            && components::modern(ui.ctx())
            && self.tool_search_open
        {
            ui.horizontal(|ui| {
                let id = egui::Id::new("tool_search");
                let search = ui.add(
                    egui::TextEdit::singleline(&mut self.tool_search)
                        .id(id)
                        .hint_text("搜索调整工具 · Ctrl+F")
                        .desired_width((ui.available_width() - 27.).max(60.)),
                );
                if search.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                    self.tool_search.clear();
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
            components::set_filter(ui.ctx(), &self.tool_search);
            if !self.tool_search.trim().is_empty() {
                let n = Module::ALL
                    .iter()
                    .filter(|m| m.matches(&self.tool_search))
                    .count();
                ui.weak(if n == 0 {
                    "无匹配工具，试试色温、曝光、裁剪。".into()
                } else {
                    format!("找到 {n} 组调整；清除搜索显示全部。")
                });
            }
            ui.separator();
        } else {
            components::set_filter(ui.ctx(), "");
        }
        ui.spacing_mut().scroll.floating = false;
        ui.spacing_mut().scroll.bar_width = if components::modern(ui.ctx()) {
            9.
        } else {
            13.
        };
        ui.spacing_mut().scroll.bar_outer_margin = 0.;
        ui.spacing_mut().scroll.foreground_color = false;
        ui.spacing_mut().indent = 10.;
        egui::ScrollArea::vertical()
            .id_salt("inspector_scroll")
            .show(ui, |ui| match self.inspector {
                Inspector::Adjust => self.adjustment(ui),
                Inspector::Info => {
                    self.photo_information(ui);
                }
                Inspector::Metadata => {
                    ui.strong("独立评级和标签");
                    if let Some(p) = &self.selected {
                        let e = self.edits.get(p).copied().unwrap_or_default();
                        ui.label(format!("评级  {} 星", e.rating));
                        ui.label(format!("红标  {}", if e.red { "是" } else { "否" }));
                    }
                    if let Some(p) = self.selected.clone() {
                        self.xmp_editors
                            .entry(p.clone())
                            .or_insert_with(|| utility::XmpEditor::new(&p))
                            .ui(ui);
                    }
                    ui.weak("尼康嵌入 XMP/IPTC、全部扩展字段及双向互通仍未实现。");
                }
            });
    }
    fn photo_information(&self, ui: &mut Ui) {
        let Some(path) = &self.selected else {
            ui.weak("未选择照片");
            return;
        };
        ui.strong(name(path));
        if let Ok(md) = std::fs::metadata(path) {
            ui.weak(format!("{:.2} MB", md.len() as f64 / 1048576.));
        }
        if let Some(m) = &self.meta {
            egui::Grid::new("info_grid")
                .num_columns(2)
                .striped(true)
                .show(ui, |ui| {
                    for (k, v) in [
                        ("拍摄日期", m.time.clone()),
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
                        (
                            "快门",
                            m.shutter
                                .map(|v| {
                                    if v > 0. && v < 1. {
                                        format!("1/{:.0} s", 1. / v)
                                    } else {
                                        format!("{v}s")
                                    }
                                })
                                .unwrap_or_default(),
                        ),
                    ] {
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
            let id = ui.id().with(path);
            let result = ui.data_mut(|data| {
                if let Some(result) = data.get_temp::<Option<nefkon_core::photo::Gps>>(id) {
                    return result;
                }
                let result = nefkon_core::photo::read_gps(path).ok().flatten();
                data.insert_temp(id, result);
                result
            });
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
        let Some(path) = self.selected.clone() else {
            ui.weak("请选择照片");
            return;
        };
        let raw = decode::is_raw(&path);
        let mut edit = *self.edits.entry(path.clone()).or_default();
        let before = edit;
        ui.horizontal(|ui| {
            ui.visuals_mut().widgets.inactive.bg_fill = Color32::from_gray(66);
            ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::from_gray(66);
            egui::ComboBox::from_id_salt("adjust_manager")
                .width((ui.available_width() - 31.).max(80.))
                .selected_text(if edit.bypass {
                    "已隐藏独立调整"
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
                        edit = Edits {
                            rating: edit.rating,
                            red: edit.red,
                            protected: edit.protected,
                            ..Default::default()
                        };
                        ui.close();
                    }
                });
            let mut apply = !edit.bypass;
            if nx_check(ui, &mut apply, "启用当前调整")
                .on_hover_text("启用 / 隐藏当前独立调整（不删除设置）")
                .changed()
            {
                edit.bypass = !apply;
            }
        });
        ui.horizontal(|ui| {
            if edit_icon(
                ui,
                EditIcon::Gray,
                "灰点",
                raw && !self.embedded,
                self.canvas_tool == CanvasTool::Gray,
            ) {
                self.canvas_tool = CanvasTool::Gray;
                self.set_view(ViewMode::Single);
            }
            if edit_icon(
                ui,
                EditIcon::Retouch,
                "独立克隆润饰",
                raw && !self.embedded,
                self.canvas_tool == CanvasTool::Retouch,
            ) {
                self.set_view(ViewMode::Single);
                self.canvas_tool = CanvasTool::Retouch;
                self.patch_source = None;
            }
            if edit_icon(
                ui,
                EditIcon::Local,
                "独立控制点",
                raw && !self.embedded,
                self.canvas_tool == CanvasTool::Local,
            ) {
                self.set_view(ViewMode::Single);
                self.canvas_tool = CanvasTool::Local;
            }
            if edit_icon(
                ui,
                EditIcon::Crop,
                "裁剪工具",
                raw && !self.embedded,
                self.canvas_tool == CanvasTool::Crop,
            ) {
                self.set_view(ViewMode::Single);
                self.canvas_tool = CanvasTool::Crop;
            }
            if edit_icon(ui, EditIcon::Rotate, "旋转", raw, false) {
                let [l, t, r, b] = edit.crop;
                edit.crop = [b, l, t, r];
                edit.turns = (edit.turns + 1) % 4;
            }
            if !components::reference(ui.ctx())
                && edit_icon(ui, EditIcon::Grid, "矫正网格", true, self.show_grid)
            {
                self.show_grid = !self.show_grid;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.menu_button("⚙", |ui| {
                    if components::reference(ui.ctx()) {
                        ui.checkbox(&mut self.show_grid, "矫正网格");
                        ui.checkbox(&mut self.tool_search_open, "搜索工具");
                    }
                    if self.meta.as_ref().is_some_and(|m| m.focus.is_some()) {
                        ui.checkbox(&mut self.show_focus, "显示相机记录的对焦区域");
                    }
                    if ui.button("折叠调整区域").clicked() {
                        self.show_inspector = false;
                        ui.close();
                    }
                });
            });
        });
        if self.canvas_tool == CanvasTool::Gray {
            ui.colored_label(GOLD, "灰点工具：点击画面中的中间亮度中性点");
        }
        if self.canvas_tool == CanvasTool::Retouch {
            ui.colored_label(
                GOLD,
                if self.patch_source.is_some() {
                    "独立克隆：再点击目标区域"
                } else {
                    "独立克隆：先点击来源区域"
                },
            );
        }
        if self.canvas_tool == CanvasTool::Local {
            ui.colored_label(GOLD, "独立控制点：点击图片添加/选择局部圆形蒙版");
        }
        if self.canvas_tool == CanvasTool::Crop {
            ui.colored_label(GOLD, "裁剪工具：在图像上拖出矩形");
        }
        ui.add_enabled(
            false,
            egui::Checkbox::new(&mut false, "使用HDR进行调整（未实现）"),
        );
        ui.separator();
        ui.label(
            RichText::new("▼  基本编辑板块")
                .size(12.)
                .color(Color32::from_gray(200)),
        );
        ui.add_enabled_ui(raw, |ui| {
            let old = self.mode;
            ui.add_enabled_ui(!self.embedded, |ui| {
                section(ui, Module::Picture, |ui| {
                    let mut clicked = false;
                    let mut state=egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(),ui.make_persistent_id("nx_optimization"),true);
                    if components::filtering(ui.ctx()){state.set_open(true);}
                    let mut header=state.show_header(ui, |ui| {
                            clicked = ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("优化校准（独立） RAW").strong(),
                                    )
                                    .frame(false),
                                )
                                .clicked();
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
                        egui::ComboBox::from_id_salt("independent_engine")
                            .width(ui.available_width())
                            .selected_text(match self.mode {
                                Mode::Independent => "独立 Rust 显影系统",
                                Mode::Auto => "自动选择（当前 Rust）",
                                Mode::AlternateRequired => "外部引擎",
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.mode,
                                    Mode::Independent,
                                    "独立 Rust 显影系统",
                                );
                                ui.selectable_value(
                                    &mut self.mode,
                                    Mode::Auto,
                                    "自动选择（可回退到 Rust）",
                                );
                                ui.add_enabled_ui(self.engines.alternate_id().is_some(), |ui| {
                                    ui.selectable_value(
                                        &mut self.mode,
                                        Mode::AlternateRequired,
                                        "已授权外部引擎",
                                    );
                                });
                            });
                        if old != self.mode {
                            self.canvas = None;
                            self.request();
                        }
                        let labels = [
                            "[自研] 原始独立值",
                            "[自研] 柔和",
                            "[自研] 鲜艳风格",
                            "[自研] 单色",
                        ];
                        egui::ComboBox::from_id_salt("independent_style")
                            .width(ui.available_width())
                            .selected_text(labels[edit.style.min(3) as usize])
                            .show_ui(ui, |ui| {
                                for (i, label) in labels.into_iter().enumerate() {
                                    ui.selectable_value(&mut edit.style, i as u8, label);
                                }
                            });
                        egui::CollapsingHeader::new("高级设定")
                            .default_open(true)
                            .open(components::filtering(ui.ctx()).then_some(true))
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = if components::reference(ui.ctx()){1.}else{0.75};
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
                });
                section(ui, Module::WhiteBalance, |ui| {
                    let mut clicked = false;
                    let mut state=egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(),ui.make_persistent_id("nx_wb"),false);
                    if components::filtering(ui.ctx()){state.set_open(true);}
                    let mut header=state.show_header(ui, |ui| {
                            clicked = ui.add(egui::Button::new("白平衡").frame(false)).clicked();
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| group_switch(ui, &mut edit, 2, "启用白平衡"),
                            );
                        });
                    if clicked {
                        header.toggle();
                    }
                    header.body(|ui| {
                        let presets=[("原始独立值",0),("自动灰样估计（独立）",0),("白炽灯（独立）",3000),("晴天（独立）",5200),("阴天（独立）",6000),("背阴（独立）",7500),("闪光灯（独立）",5600),("手动色温（独立）",5500)];
                        let prior=edit.wb_preset;
                        let combo=egui::ComboBox::from_id_salt("wb_preset").width(ui.available_width()).selected_text(presets[edit.wb_preset.min(7) as usize].0).show_ui(ui,|ui|for (i,(label,_)) in presets.iter().enumerate(){ui.selectable_value(&mut edit.wb_preset,i as u8,*label);});combo.response.widget_info(||egui::WidgetInfo::labeled(egui::WidgetType::Button,ui.is_enabled(),"白平衡预设"));
                        if edit.wb_preset!=prior{
                            edit.wb_kelvin=presets[edit.wb_preset as usize].1;
                            edit.warmth=0.;edit.tint=0.;
                            if edit.wb_preset==1{
                                let mut sum=[0_u64;3];let mut n=0_u64;
                                if let Some(img)=&self.preview_pixels{for px in img.pixels.iter().step_by(16){let [r,g,b,_]=px.to_array();let hi=r.max(g).max(b);let lo=r.min(g).min(b);if lo>35&&hi<220&&hi-lo<35{for (s,v) in sum.iter_mut().zip([r,g,b]){*s+=u64::from(v);}n+=1;}}}
                                if n>=10{let sample=sum.map(|s|(s/n) as u8);if let Some((w,t))=nefkon_core::render::gray_balance(sample,0.,0.){edit.warmth=w;edit.tint=t;}}
                                else{self.status="没有足够中性样本供独立白平衡估计".into();}
                            }
                        }
                        if edit.wb_kelvin>0{ui.horizontal(|ui|{ui.label("色温 K");let r=ui.add(egui::DragValue::new(&mut edit.wb_kelvin).range(2500..=10000).speed(10));r.widget_info(||egui::WidgetInfo::slider(true,f64::from(edit.wb_kelvin),"独立色温 K"));});}
                        ui.weak("5500K 中性参考上的独立 RGB 色温近似；不是原厂按机身标定的 K 值和范围。");
                        if ui.small_button("设定灰点").clicked() {
                            self.set_view(ViewMode::Single);
                            self.canvas_tool = CanvasTool::Gray;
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
                section(ui, Module::Exposure, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong("曝光补偿");
                        group_switch(ui, &mut edit, 4, "启用曝光补偿");
                        ui.colored_label(GOLD, format!("{:+.2} EV", edit.ev));
                        if ui.small_button("重置").clicked() {
                            edit.ev = 0.;
                        }
                    });
                    nx_slider(ui, "曝光补偿 (EV)", "EV", &mut edit.ev, -5., 5., 1., 0.05);
                });
                section(ui, Module::Dynamic, |ui| {
                    components::collapse(ui, "动态 D-Lighting", |ui| {
                        nx_slider(
                            ui,
                            "独立动态范围",
                            "独立动态范围",
                            &mut edit.dynamic_tone,
                            0.,
                            100.,
                            100.,
                            1.,
                        );
                        ui.weak("独立明暗部压缩与提升，不是原厂动态D-Lighting或HDR恢复。");
                    });
                });
                section(ui, Module::Color, |ui| {
                    components::collapse(ui, "亮度与色彩", |ui| {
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
                });
                section(ui, Module::Dehaze, |ui| {
                    components::collapse(ui, "去雾", |ui| {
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
                });
                components::heading(ui,"色阶和色调曲线",&[Module::Curve]);
                section(ui, Module::Curve, |ui| {
                    components::collapse(ui, "RGB / 分通道曲线", |ui| {
                        self.curve_editor(ui, &mut edit);
                    });
                });
                components::heading(ui,"色明度、色度和色相调整",&[Module::Lch]);
                section(ui, Module::Lch, |ui| {
                    components::collapse(ui, "色相与色度（独立）", |ui| {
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
                });
                components::heading(ui,"人像增强",&[Module::PortraitNotice,Module::Portrait]);
                section(ui, Module::PortraitNotice, |ui| {
                    components::collapse(ui, "皮肤柔化 / 人像印象平衡", |ui| {
                        ui.weak("尚未实现可靠人脸分区及原厂算法");
                    });
                });
                components::heading(ui,"调整细节",&[Module::Detail]);
                section(ui, Module::Detail, |ui| {
                    components::collapse(ui, "降噪 / 锐化", |ui| {
                        nx_slider(
                            ui,
                            "独立降噪",
                            "降噪",
                            &mut edit.denoise,
                            0.,
                            100.,
                            100.,
                            1.,
                        );
                        nx_slider(
                            ui,
                            "锐化",
                            "细节锐化",
                            &mut edit.sharpness,
                            -100.,
                            100.,
                            100.,
                            1.,
                        );
                        nx_slider(
                            ui,
                            "清晰度",
                            "细节清晰度",
                            &mut edit.clarity,
                            -100.,
                            100.,
                            100.,
                            1.,
                        );
                        ui.weak("独立高斯混合、非锐化掩模；预览与全图尺度近似。");
                        nx_slider(
                            ui,
                            "独立颗粒",
                            "独立颗粒",
                            &mut edit.grain,
                            0.,
                            100.,
                            100.,
                            1.,
                        );
                        if ui.button("重新生成独立颗粒").clicked() {
                            edit.grain_seed = edit.grain_seed.wrapping_add(1);
                        }
                        ui.weak("独立可复现噪声颗粒，非原厂模式。");
                    });
                });
                ui.separator();
                section(ui, Module::Portrait, |ui| {
                    components::collapse(ui, "人像增强（独立）", |ui| {
                        nx_slider(ui,"肤色色域柔化","肤色色域柔化",&mut edit.skin_softness,0.,100.,100.,1.);
                        nx_slider(ui,"肤色色域色调","肤色色域色调",&mut edit.skin_tone,-100.,100.,100.,1.);
                        ui.weak("独立肤色色域混合，不是人脸识别或原厂人像增强；色域相近背景也可能受到影响。");
                    });
                });
                components::heading(ui,"润饰",&[Module::Local]);
                section(ui, Module::Local, |ui| {
                    components::collapse(ui, "润饰画笔 / 色彩控制点", |ui| {
                        group_switch(ui, &mut edit, 32, "启用独立局部调整");
                        if ui.button("在图片中添加独立控制点").clicked() {
                            self.set_view(ViewMode::Single);
                            self.canvas_tool = CanvasTool::Local;
                        }
                        if ui.button("添加中心控制点").clicked()
                            && let Some(i) = edit.local.iter().position(|p| !p.active)
                        {
                            edit.local[i] = catalog::LocalPoint {
                                active: true,
                                position: [0.5, 0.5],
                                radius: 0.15,
                                ev: 0.,
                                saturation: 0.,
                            };
                            self.local_index = i;
                            edit.disabled_groups &= !32;
                        }
                        if self.canvas_tool == CanvasTool::Local
                            && ui.button("结束控制点编辑").clicked()
                        {
                            self.canvas_tool = CanvasTool::None;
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
                        if ui.button("在图片中添加克隆补丁").clicked(){self.set_view(ViewMode::Single);self.canvas_tool=CanvasTool::Retouch;self.patch_source=None;}
                        if ui.button("添加独立补丁").clicked()&&let Some(i)=edit.patches.iter().position(|p|!p.active){edit.patches[i]=catalog::ClonePatch{active:true,source:[0.4,0.5],target:[0.5,0.5],radius:0.06};self.patch_index=i;}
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
                });
                components::heading(ui,"调整构图",&[Module::Crop,Module::Rotate,Module::Perspective]);
                section(ui, Module::Crop, |ui| {
                    components::collapse(ui, "裁剪", |ui| {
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
                            self.set_view(ViewMode::Single);
                            self.canvas_tool = CanvasTool::Crop;
                        }
                        for (i, label) in ["左", "上", "右", "下"].into_iter().enumerate() {
                            let hi = (0.95_f32.min(0.96 - edit.crop[(i + 2) % 4])) * 100.;
                            nx_slider(ui, label, label, &mut edit.crop[i], 0., hi, 100., 1.);
                        }
                        if ui.small_button("取消裁剪").clicked() {
                            edit.crop = [0.; 4];
                            edit.disabled_groups &= !16;
                            self.canvas_tool = CanvasTool::None;
                        }
                    });
                });
                section(ui, Module::Rotate, |ui| {
                    components::collapse(ui, "矫正", |ui| {
                        ui.horizontal(|ui| {
                            if ui.button("顺时针90°").clicked() {
                                let [l, t, r, b] = edit.crop;
                                edit.crop = [b, l, t, r];
                                edit.turns = (edit.turns + 1) % 4;
                            }
                            if ui.button("逆时针90°").clicked() {
                                let [l, t, r, b] = edit.crop;
                                edit.crop = [t, r, b, l];
                                edit.turns = (edit.turns + 3) % 4;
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
                            edit.turns = 0;
                            edit.straighten = 0.;
                            edit.crop = [0.; 4];
                        }
                    });
                });
                section(ui, Module::Perspective, |ui| {
                    components::collapse(ui, "透视控制", |ui| {
                        nx_slider(ui,"垂直透视","垂直透视",&mut edit.perspective[1],-100.,100.,100.,1.);
                        nx_slider(ui,"水平透视","水平透视",&mut edit.perspective[0],-100.,100.,100.,1.);
                        if ui.button("恢复独立透视").clicked(){edit.perspective=[0.;2];}
                        ui.weak("独立投影变换，保留原尺寸画布；无数据区域黑色。原厂透视校正未校准。");
                    });
                });
                components::heading(ui,"相机和镜头校正",&[Module::Lens,Module::Negative]);
                section(ui, Module::Lens, |ui| {
                    components::collapse(ui, "相机校正 / 镜头校正", |ui| {
                        nx_slider(ui,"独立畸变校正","独立畸变校正",&mut edit.distortion,-100.,100.,100.,1.);
                        nx_slider(ui,"独立暗角校正","独立暗角校正",&mut edit.vignette,-100.,100.,100.,1.);
                        if ui.button("恢复独立镜头校正").clicked(){edit.distortion=0.;edit.vignette=0.;}
                        ui.weak("独立手动径向畸变与暗角；原厂镜头型号标定、摩尔纹、红眼、色差仍未实现。");
                    });
                });
                section(ui, Module::Negative, |ui| {
                    components::collapse(ui, "负片转换", |ui| {
                        ui.checkbox(&mut edit.negative, "启用独立负片转换");
                        ui.weak("独立的显示域反相。原厂胶片基色、相机负片配置未复现。");
                    });
                });
                components::heading(ui,"变更记录与版本",&[Module::Version]);
                if components::visible(ui,Module::Version) { components::collapse(ui,"独立版本历史",|ui|{
                    let counts=self.history.get(&path).map(|h|(h.undo.len(),h.redo.len())).unwrap_or_default();
                    ui.label(format!("当前会话：{} 次可撤销，{} 次可重做",counts.0,counts.1));
                    utility::text_input(ui,ui.make_persistent_id("version-name"),"独立版本名称",&mut self.version_name);
                    if ui.button("保存当前为独立版本").clicked(){
                        match nefkon_core::recipe::save_version(&path,self.version_name.trim(),edit.appearance()){
                            Ok(())=>{self.version_list=nefkon_core::recipe::versions(&path).unwrap_or_default();self.status="独立版本已保存，原图未变".into();self.version_name.clear();}
                            Err(e)=>self.status=format!("版本保存失败：{e}"),
                        }
                    }
                    for name in self.version_list.clone(){ui.horizontal(|ui|{ui.label(&name);if ui.button(format!("应用版本 {name}")).clicked(){match nefkon_core::recipe::load_version(&path,&name){Ok(saved)=>edit=Edits{rating:edit.rating,red:edit.red,protected:edit.protected,..saved},Err(e)=>self.status=format!("版本读取失败：{e}")}}});}
                    ui.weak("独立具名版本可在重启后继续使用；尼康原厂版本记录未写入。");
                });
                }
                components::heading(ui,"从原始采样导出",&[Module::Output]);
                if components::visible(ui,Module::Output) {
                ui.checkbox(&mut self.small_export, "长边最多 2000 像素");
                ui.add_enabled_ui(!self.exporting, |ui| {
                    ui.horizontal(|ui| {
                        for (title, ext) in [("TIFF 16 位", "tif"), ("JPEG", "jpg")] {
                            if ui.button(title).clicked() {
                                let out = match jobs::output_path(&path, edit, ext) {
                                    Ok(p) => p,
                                    Err(e) => {
                                        self.status = e.to_string();
                                        return;
                                    }
                                };
                                self.jobs.export(
                                    path.clone(),
                                    edit,
                                    out,
                                    self.small_export.then_some(2000),
                                    self.mode,
                                );
                                self.exporting = true;
                                self.status = "正在从原始采样导出…".into();
                            }
                        }
                    });
                });
                ui.weak("保存到同目录的 NefKon Exports，保留已有文件。");
                }
                if components::visible(ui,Module::Batch) {components::collapse(ui,"批量导出与复制调整", |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("复制调整").clicked() {
                            self.clipboard = Some(edit.appearance());
                        }
                        if ui
                            .add_enabled(self.clipboard.is_some(), egui::Button::new("粘贴调整"))
                            .clicked()
                            && let Some(c) = self.clipboard
                        {
                            edit = Edits {
                                red: edit.red,
                                rating: edit.rating,
                                protected:edit.protected,
                                ..c
                            };
                        }
                    });
                    let n = self
                        .visible
                        .iter()
                        .filter(|v| decode::is_raw(&v.path))
                        .count();
                    ui.label(format!("按当前筛选导出 {n} 张 RAW，使用点击时各自的调整。"));
                    ui.add_enabled_ui(n > 0 && !self.exporting, |ui| {
                        ui.horizontal(|ui| {
                            for (title, ext) in [("批量 JPEG", "jpg"), ("批量 TIFF", "tif")] {
                                if ui.button(title).clicked() {
                                    let items = self
                                        .visible
                                        .iter()
                                        .filter(|v| decode::is_raw(&v.path))
                                        .map(|v| {
                                            (
                                                v.path.clone(),
                                                if v.path == path {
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
                                    self.jobs.batch(
                                        items,
                                        ext,
                                        self.small_export.then_some(2000),
                                        self.mode,
                                    );
                                    self.batch_active = true;
                                    self.exporting = true;
                                    self.status = format!("已排入 {n} 张 RAW。");
                                }
                            }
                        });
                    });
                });}
            });
        });
        if ui
            .add_enabled(raw, egui::Checkbox::new(&mut self.embedded, "查看内嵌预览"))
            .changed()
        {
            self.canvas = None;
            self.request();
        }
        ui.separator();
        ui.strong("评级与标签");
        ui.horizontal(|ui| {
            if ui.small_button("清除").clicked() {
                edit.rating = 0;
            }
            for i in 1..=5 {
                if ui
                    .selectable_label(edit.rating >= i, RichText::new("★").size(16.))
                    .clicked()
                {
                    edit.rating = i;
                }
            }
        });
        ui.checkbox(
            &mut edit.red,
            RichText::new("红色标签").color(Color32::LIGHT_RED),
        );
        ui.separator();
        ui.weak("试用版 · 自动保存独立记录，不修改原图或尼康记录");
        if !self.snapshots.contains_key(&path) {
            ui.colored_label(GOLD, "此照片的记录不可读，仅可预览，无法保存调整。");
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

fn alt_pressed(input: &egui::InputState, key: Key) -> bool {
    input.events.iter().any(|event|matches!(event, egui::Event::Key{key:k,pressed:true,modifiers,..} if *k==key && modifiers.alt))
}

impl eframe::App for Workspace {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.receive(ctx);
        if self.capture.is_some() && self.capture_sent {
            let shot = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Screenshot { image, .. } => Some(image.clone()),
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
            }
        }
        if !self.dirty.is_empty() {
            let close = ctx.input(|i| i.viewport().close_requested());
            let save = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::S));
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
        if let Some(path) = ctx.input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()))
        {
            self.open(path);
        }
        if !ctx.wants_keyboard_input() {
            if components::modern(ctx)
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::F))
            {
                self.show_inspector = true;
                self.inspector = Inspector::Adjust;
                self.tool_search_open = true;
                ctx.memory_mut(|m| m.request_focus(egui::Id::new("tool_search")));
            }
            let (undo, redo) = ctx.input_mut(|i| {
                (
                    i.consume_key(egui::Modifiers::COMMAND, Key::Z),
                    i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::Z)
                        || i.consume_key(egui::Modifiers::COMMAND, Key::Y),
                )
            });
            if undo || redo {
                self.history_step(redo);
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::K)) {
                self.preference_dialog = true;
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::A)) {
                self.mark_all();
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::I)) {
                self.mark_invert();
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::N)) {
                self.utility.new_folder(&self.current_dir);
            }
            if ctx.input(|i| i.key_pressed(Key::F2))
                && self.flush()
                && let Some(p) = self.selected.clone()
            {
                self.utility.rename(&p);
            }
            if ctx.input_mut(|i| {
                i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::C)
            }) && let Some(p) = &self.selected
            {
                self.clipboard = self.edits.get(p).copied().map(|e| e.appearance());
            }
            if ctx.input_mut(|i| {
                i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::V)
            }) {
                self.paste_adjustments(ctx);
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::R)) {
                self.rotate_selected(ctx, true);
            }
            if ctx.input_mut(|i| {
                i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::R)
            }) {
                self.rotate_selected(ctx, false);
            }
            if ctx.input_mut(|i| {
                i.consume_key(egui::Modifiers::COMMAND, Key::P)
                    || i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::P)
            }) {
                self.utility.print(&self.current_dir);
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::E)) {
                self.export_dialog = true;
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::Q)) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            if ctx.input(|i| i.key_pressed(Key::F5)) {
                if let Some(a) = self.active_album.clone() {
                    self.open_album(&a);
                } else {
                    self.open(self.current_dir.clone());
                }
            }
            if ctx.input(|i| i.key_pressed(Key::F)) {
                self.toggle_full_frame(ctx);
            }
            if self.full_frame && ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.toggle_full_frame(ctx);
            }
            let (left, right, grid, viewer) = ctx.input(|i| {
                (
                    i.key_pressed(Key::ArrowLeft),
                    i.key_pressed(Key::ArrowRight),
                    alt_pressed(i, Key::Num0),
                    alt_pressed(i, Key::Num9),
                )
            });
            if grid {
                self.set_view(ViewMode::Grid);
            } else if viewer {
                self.set_view(ViewMode::Single);
            }
            if (left || right)
                && let Some(i) = self
                    .visible
                    .iter()
                    .position(|v| Some(&v.path) == self.selected.as_ref())
            {
                let next = if left {
                    i.saturating_sub(1)
                } else {
                    (i + 1).min(self.visible.len() - 1)
                };
                self.select(Some(self.visible[next].path.clone()));
            }
        }
        if let Some(s) = self.utility.poll(ctx) {
            self.status = s;
        }
        self.tick_slides(ctx);
        if self.utility.busy() && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.status = "等待本地导入/打印任务结束后再关闭窗口".into();
        }
        if self.exporting && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.status = "等待当前导出结束后再关闭窗口".into();
        }
        if !self.full_frame {
            let reference = components::reference(ctx);
            egui::TopBottomPanel::top("menus")
                .frame(
                    egui::Frame::new()
                        .fill(Color32::from_gray(if reference { 62 } else { 57 }))
                        .inner_margin(egui::Margin::symmetric(4, 1)),
                )
                .show(ctx, |ui| {
                    if reference {
                        ui.spacing_mut().interact_size.y = 18.;
                        ui.spacing_mut().item_spacing.x = 0.;
                        ui.spacing_mut().button_padding = vec2(6., 1.);
                    }
                    self.menu_bar(ctx, ui);
                });
            if self.show_toolbar {
                egui::TopBottomPanel::top("command_bar")
                    .frame(egui::Frame::new().fill(PANEL).inner_margin(if reference {
                        egui::Margin::symmetric(0, 1)
                    } else {
                        egui::Margin::symmetric(7, 5)
                    }))
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            if reference {
                                ui.spacing_mut().item_spacing.x = 4.;
                                let r = chrome::hit(ui, "收起工具栏", vec2(17., 53.), false);
                                let p = ui.painter();
                                p.rect_filled(r.rect, 1., Color32::from_gray(86));
                                chrome::triangle(
                                    p,
                                    r.rect.center_bottom() - vec2(0., 11.),
                                    true,
                                    true,
                                    Color32::from_gray(170),
                                );
                                if r.clicked() {
                                    self.show_toolbar = false;
                                }
                            }
                            if command_icon(ui, CommandIcon::Import, "导入", true) {
                                self.utility.import(&self.current_dir);
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if command_icon(
                                        ui,
                                        CommandIcon::Export,
                                        "导出",
                                        self.selected.is_some(),
                                    ) {
                                        self.utility.export(&self.current_dir);
                                    }
                                    if command_icon(
                                        ui,
                                        CommandIcon::Print,
                                        "打印",
                                        self.selected.is_some(),
                                    ) {
                                        self.utility.print(&self.current_dir);
                                    }
                                    if command_icon(
                                        ui,
                                        CommandIcon::Slides,
                                        "幻灯片",
                                        !self.visible.is_empty(),
                                    ) {
                                        self.utility.slideshow();
                                    }
                                    if command_icon(
                                        ui,
                                        CommandIcon::External,
                                        "其他应用",
                                        self.selected.is_some(),
                                    ) && let Some(p) = self.selected.as_deref()
                                    {
                                        self.utility.external(p);
                                    }
                                    if command_icon(ui, CommandIcon::Video, "普通视频信息", true)
                                    {
                                        self.utility.video_info();
                                    }
                                    command_icon(
                                        ui,
                                        CommandIcon::PixelShift,
                                        "像素变化合并",
                                        false,
                                    );
                                    command_icon(
                                        ui,
                                        CommandIcon::PictureControl,
                                        "自定义优化校准",
                                        false,
                                    );
                                },
                            );
                        });
                    });
            } else {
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
                        }
                    });
            }
            if !components::modern(ctx)
                || self.batch_active
                || self.exporting
                || self.utility.busy()
            {
                egui::TopBottomPanel::bottom("status")
                    .frame(
                        egui::Frame::new()
                            .fill(PANEL)
                            .inner_margin(egui::Margin::symmetric(6, 3)),
                    )
                    .show(ctx, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if self.batch_active && ui.button("当前照片完成后停止").clicked()
                            {
                                self.jobs.cancel_batch();
                            }
                            ui.label(&self.info);
                            if !self.status.is_empty() {
                                ui.separator();
                                ui.colored_label(GOLD, &self.status);
                            }
                        });
                    });
            }
            let width = ctx.content_rect().width();
            let studio = components::modern(ctx);
            let right_ratio = if studio { 0.167 } else { 0.24 };
            let left_ratio = if studio { 0.167 } else { 0.197 };
            let film_ratio = if studio { 0.147 } else { 0.152 };
            let resized = (self.panel_width - width).abs() > 0.5;
            self.panel_width = if reference { width } else { 0. };
            let mut right_edge = ctx.content_rect().right();
            let mut left_edge = ctx.content_rect().left();
            if self.show_inspector {
                let side = egui::SidePanel::right("adjust")
                    .default_width((width * right_ratio).clamp(
                        if reference {
                            246.
                        } else if studio {
                            225.
                        } else {
                            280.
                        },
                        480.,
                    ))
                    .min_width(if reference {
                        246.
                    } else if studio {
                        225.
                    } else {
                        260.
                    })
                    .max_width(620.);
                let side = if reference && resized {
                    side.exact_width(
                        (width * self.panel_ratios[1]).clamp(246., (width * 0.33).max(246.)),
                    )
                } else if self.reference_layout && !reference {
                    side.exact_width(width * right_ratio)
                } else {
                    side
                };
                let panel = side
                    .frame(
                        egui::Frame::new()
                            .fill(components::panel(ctx))
                            .inner_margin(5),
                    )
                    .show(ctx, |ui| self.inspector_ui(ui));
                right_edge = panel.response.rect.left();
                if reference && !resized && ctx.input(|i| i.pointer.primary_down()) {
                    self.panel_ratios[1] = panel.response.rect.width() / width;
                }
            }
            if self.show_navigation {
                let side = egui::SidePanel::left("folder_nav")
                    .default_width(
                        (width * left_ratio).clamp(if reference { 155. } else { 180. }, 355.),
                    )
                    .min_width(155.)
                    .max_width(430.);
                let side = if reference && resized {
                    side.exact_width(
                        (width * self.panel_ratios[0]).clamp(155., (width * 0.28).max(155.)),
                    )
                } else if self.reference_layout && !reference {
                    side.exact_width(width * left_ratio)
                } else {
                    side
                };
                let panel = side
                    .frame(
                        egui::Frame::new()
                            .fill(components::panel(ctx))
                            .inner_margin(5),
                    )
                    .show(ctx, |ui| self.navigation(ui));
                left_edge = panel.response.rect.right();
                if reference && !resized && ctx.input(|i| i.pointer.primary_down()) {
                    self.panel_ratios[0] = panel.response.rect.width() / width;
                }
            }
            if studio {
                let y = ctx.content_rect().center().y - 24.;
                for (id, x, left, active) in [
                    ("left-fold", left_edge, true, self.show_navigation),
                    ("right-fold", right_edge, false, self.show_inspector),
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
                        if left {
                            self.show_navigation = !self.show_navigation;
                        } else {
                            self.show_inspector = !self.show_inspector;
                        }
                    }
                }
            }
            egui::TopBottomPanel::top("viewer_tools")
                .frame(egui::Frame::new().fill(PANEL).inner_margin(if reference {
                    egui::Margin::symmetric(16, 1)
                } else {
                    egui::Margin::symmetric(5, 4)
                }))
                .show(ctx, |ui| {
                    if studio {
                        self.studio_viewer_tools(ctx, ui);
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
                        changed |= ui.checkbox(&mut self.filter.red, "红标").changed();
                        changed |= ui
                            .selectable_value(&mut self.filter.stars, Some(3), "三星")
                            .clicked();
                        if ui.button("清除筛选").clicked() {
                            self.filter.stars = None;
                            self.filter.red = false;
                            self.filter.search.clear();
                            self.filter.format = catalog::FileFormat::All;
                            changed = true;
                        }
                        ui.menu_button("筛选与排序", |ui| {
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
                                    for s in [
                                        catalog::Sort::NameAsc,
                                        catalog::Sort::NameDesc,
                                        catalog::Sort::Newest,
                                        catalog::Sort::Oldest,
                                        catalog::Sort::Rating,
                                    ] {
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
                                egui::Slider::new(&mut self.thumb_size, 110.0..=235.)
                                    .text("缩略图尺寸"),
                            );
                        } else {
                            if let Some(v) = self.compare_view.as_mut() {
                                ui.checkbox(&mut v.linked, "联动缩放");
                                if v.kind == ViewMode::BeforeAfter {
                                    ui.checkbox(&mut v.before_original, "显示无调整原始基准");
                                    if ui.small_button("以当前设置重建比较基准").clicked()
                                    {
                                        v.before = self
                                            .selected
                                            .as_ref()
                                            .and_then(|p| self.edits.get(p))
                                            .copied()
                                            .unwrap_or_default()
                                            .appearance();
                                        v.before_original = false;
                                    }
                                }
                            }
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
                .frame(egui::Frame::new().fill(PANEL).inner_margin(if reference {
                    egui::Margin {
                        left: 25,
                        right: 25,
                        top: 5,
                        bottom: 6,
                    }
                } else {
                    egui::Margin::same(4)
                }))
                .show(ctx, |ui| {
                    let wide = reference && ui.available_width() >= 820.;
                    let compact = reference && !wide;
                    let middle = ui.available_rect_before_wrap().center().x;
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = if wide { 9.5 } else { 3. };
                        if toolbar_icon(
                            ui,
                            ToolbarIcon::Film,
                            if reference {
                                "切换胶片方向"
                            } else {
                                "胶片"
                            },
                            if reference {
                                self.strip_vertical
                            } else {
                                self.show_strip
                            },
                        ) {
                            if reference {
                                self.strip_vertical = !self.strip_vertical;
                            } else {
                                self.show_strip = !self.show_strip;
                            }
                        }
                        if !reference
                            && toolbar_icon(
                                ui,
                                ToolbarIcon::FilmPosition,
                                "切换胶片方向",
                                self.strip_vertical,
                            )
                        {
                            self.strip_vertical = !self.strip_vertical;
                        }
                        if toolbar_icon(ui, ToolbarIcon::Pair, "合并 RAW + JPEG", self.filter.pair)
                        {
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
                        if toolbar_icon(ui, ToolbarIcon::Histogram, "直方图", self.histogram_open)
                        {
                            self.histogram_open = !self.histogram_open;
                            self.show_inspector = true;
                            self.status = if self.histogram_open {
                                "已展开当前预览直方图"
                            } else {
                                "已折叠直方图"
                            }
                            .into();
                        }
                        if wide {
                            ui.spacing_mut().item_spacing.x = 4.;
                        }
                        ui.menu_button("▼", |ui| {
                            ui.strong("焦点类型");
                            ui.checkbox(&mut self.show_focus_box, "对焦区域框");
                            ui.checkbox(&mut self.show_focus_center, "记录中心点");
                        })
                        .response
                        .on_hover_text("焦点类型");
                        ui.separator();
                        let hist = self.selected.as_ref().and_then(|p| self.history.get(p));
                        let can_undo = hist.is_some_and(|h| !h.undo.is_empty());
                        let can_redo = hist.is_some_and(|h| !h.redo.is_empty());
                        if ui
                            .add_enabled_ui(can_undo, |ui| {
                                toolbar_icon(ui, ToolbarIcon::Undo, "撤销 Ctrl+Z", false)
                            })
                            .inner
                        {
                            self.history_step(false);
                        }
                        if ui
                            .add_enabled_ui(can_redo, |ui| {
                                toolbar_icon(ui, ToolbarIcon::Redo, "重做 Ctrl+Y", false)
                            })
                            .inner
                        {
                            self.history_step(true);
                        }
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
                            let space = middle - ui.next_widget_position().x - 126.5;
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
                            if ui.small_button("0").on_hover_text("清除当前评级").clicked() {
                                self.set_review(ctx, Some(0), None);
                            }
                            for n in 1..=5 {
                                let star = ui.add_sized(
                                    [17., 19.],
                                    egui::Button::new(RichText::new("★").color(if e.rating >= n {
                                        GOLD
                                    } else {
                                        Color32::from_gray(126)
                                    }))
                                    .frame(false),
                                );
                                star.widget_info(|| {
                                    egui::WidgetInfo::selected(
                                        egui::WidgetType::Button,
                                        true,
                                        e.rating >= n,
                                        format!("{n}★"),
                                    )
                                });
                                if star.on_hover_text(format!("设为{n}星")).clicked() {
                                    self.set_review(ctx, Some(n), None);
                                }
                            }
                            if ui
                                .selectable_label(e.red, "红点")
                                .on_hover_text("切换红标")
                                .clicked()
                            {
                                self.set_review(ctx, None, Some(!e.red));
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
                        if studio && !self.batch_active && !self.exporting && !self.utility.busy() {
                            let width = (ui.available_width() - 105.).max(20.);
                            ui.scope(|ui| {
                                ui.set_max_width(width);
                                let label = if self.native_zoom && self.canvas_native {
                                    "原尺寸纹理 · 独立"
                                } else if self.selected.as_ref().is_some_and(|p| decode::is_raw(p))
                                {
                                    "RAW · 独立 sRGB"
                                } else {
                                    "本地图像"
                                };
                                let r = ui.add(egui::Label::new(label).truncate());
                                r.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::WidgetType::Label,
                                        true,
                                        &self.info,
                                    )
                                });
                                r.on_hover_text(&self.info);
                                if !self.status.is_empty() {
                                    let r = ui
                                        .menu_button("状态", |ui| {
                                            ui.label(&self.status);
                                            ui.label(&self.info);
                                        })
                                        .response;
                                    r.widget_info(|| {
                                        egui::WidgetInfo::labeled(
                                            egui::WidgetType::Button,
                                            true,
                                            &self.status,
                                        )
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
                });
            if !self.grid && self.show_strip {
                if self.strip_vertical {
                    egui::SidePanel::left("film_side")
                        .exact_width(
                            (width * film_ratio).clamp(115., if studio { 290. } else { 260. })
                                + if reference { 10. } else { 0. },
                        )
                        .frame(egui::Frame::new().fill(INK).inner_margin(3))
                        .show(ctx, |ui| {
                            ui.set_min_width(
                                (width * film_ratio).clamp(115., if studio { 290. } else { 260. })
                                    + if reference { 10. } else { 0. }
                                    - 6.,
                            );
                            self.gallery(ui, GalleryLayout::Vertical);
                        });
                } else {
                    egui::TopBottomPanel::bottom("film_bottom")
                        .exact_height(125.)
                        .frame(egui::Frame::new().fill(INK).inner_margin(4))
                        .show(ctx, |ui| self.gallery(ui, GalleryLayout::Horizontal));
                }
            }
        } else {
            egui::TopBottomPanel::top("return_full_frame")
                .frame(egui::Frame::new().fill(INK).inner_margin(2))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if let Some(run) = self.slide_run.as_mut() {
                            ui.label("幻灯片");
                            if ui
                                .small_button(if run.paused {
                                    "继续幻灯片"
                                } else {
                                    "暂停幻灯片"
                                })
                                .clicked()
                            {
                                run.paused = !run.paused;
                                run.last = std::time::Instant::now();
                            }
                        } else {
                            ui.label(self.current_view().name());
                        }
                        if ui.small_button("退出全屏 Esc").clicked() {
                            self.toggle_full_frame(ctx);
                        }
                        if ui.small_button("上一张").clicked() {
                            self.step_photo(-1);
                            if let Some(run) = self.slide_run.as_mut() {
                                run.last = std::time::Instant::now();
                            }
                        }
                        if ui.small_button("下一张").clicked() {
                            self.step_photo(1);
                            if let Some(run) = self.slide_run.as_mut() {
                                run.last = std::time::Instant::now();
                            }
                        }
                    });
                });
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(INK)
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
                if self.visible.is_empty() {
                    ui.centered_and_justified(|ui| {
                        ui.label("没有匹配的照片。拖入照片文件夹或清除筛选。")
                    });
                } else if self.grid {
                    if self.list_view {
                        ui.label(
                            RichText::new("文件名    /    类型    /    评级    /    标签")
                                .color(Color32::LIGHT_GRAY),
                        );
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
                    self.compare_area(ui);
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
                    let available = ui.available_size();
                    let size: Vec2 = tex.size_vec2();
                    let source = self.original_display_size();
                    let shown = if self.native_zoom && self.canvas_native {
                        size * (self.zoom / ctx.pixels_per_point())
                    } else if let (Some(percent), Some(src)) = (self.fixed_zoom_percent, source) {
                        size * (src.x / size.x) * (percent / 100.) / ctx.pixels_per_point()
                    } else {
                        size * (available / size).min_elem() * self.zoom
                    };
                    let percent = source.map(|src| shown.x * ctx.pixels_per_point() / src.x * 100.);
                    if self
                        .shown_percent
                        .zip(percent)
                        .is_none_or(|(a, b)| (a - b).abs() > 0.02)
                        && self.shown_percent != percent
                    {
                        self.shown_percent = percent;
                        ctx.request_repaint();
                    }
                    egui::ScrollArea::both().show(ui, |ui| {
                        let (rect, response) = ui.allocate_exact_size(
                            shown.max(available),
                            if self.canvas_tool == CanvasTool::None {
                                egui::Sense::hover()
                            } else {
                                egui::Sense::click_and_drag()
                            },
                        );
                        ui.painter().image(
                            tex.id(),
                            egui::Rect::from_center_size(rect.center(), shown),
                            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                            Color32::WHITE,
                        );
                        let image_rect = egui::Rect::from_center_size(rect.center(), shown);
                        viewer_marks(
                            ui.painter(),
                            image_rect,
                            self.meta.as_ref(),
                            &self.shown_edits,
                            self.show_grid,
                            self.show_focus,
                            self.show_focus_box,
                            self.show_focus_center,
                        );
                        self.canvas_interaction(ui, image_rect, &response);
                        self.photo_overlay(
                            ui.painter(),
                            egui::Rect::from_min_size(rect.min, available),
                        );
                    });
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
        if self.curve_popup {
            let mut open = true;
            if let Some(path) = self.selected.clone().filter(|p| decode::is_raw(p)) {
                let mut e = self.edits.get(&path).copied().unwrap_or_default();
                let before = e;
                egui::Window::new("自定义色调曲线（独立）")
                    .open(&mut open)
                    .default_width(340.)
                    .show(ctx, |ui| self.curve_editor(ui, &mut e));
                if before != e {
                    self.change_edit(ctx, e);
                }
            } else {
                open = false;
            }
            self.curve_popup = open;
        }
        if self.export_dialog {
            let mut visible = true;
            let mut chosen = None;
            egui::Window::new("导出当前照片")
                .open(&mut visible)
                .resizable(false)
                .collapsible(false)
                .show(ctx, |ui| {
                    if let Some(path) = self.selected.clone().filter(|p| decode::is_raw(p)) {
                        ui.strong(name(&path));
                        ui.label("目标：同目录下 NefKon Exports");
                        ui.checkbox(&mut self.small_export, "长边最多 2000 像素");
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(!self.exporting, egui::Button::new("JPEG · 8 位"))
                                .clicked()
                            {
                                chosen = Some("jpg");
                            }
                            if ui
                                .add_enabled(!self.exporting, egui::Button::new("TIFF · 16 位"))
                                .clicked()
                            {
                                chosen = Some("tif");
                            }
                        });
                        ui.weak("从原始采样与当前配方显影；保留已存在文件。");
                    } else {
                        ui.weak("需要先选中可显影的 RAW。");
                    }
                });
            if let Some(ext) = chosen {
                self.export_selected(ext);
                visible = false;
            }
            self.export_dialog = visible;
        }
        self.preferences_ui(ctx);
        let visible: Vec<_> = self.visible.iter().map(|v| v.path.clone()).collect();
        if let Some(action) = self.utility.show(
            ctx,
            self.selected.as_deref(),
            &visible,
            &self.edits,
            self.mode,
            &self.engines,
            &self.thumbs,
            self.canvas.as_ref(),
        ) {
            match action {
                utility::Action::StartSlides { seconds, repeat } => {
                    self.start_slides(ctx, seconds, repeat)
                }
                utility::Action::OpenFolder(path) => self.open(path),
                utility::Action::SelectFile(path) => {
                    if let Some(old) = self.selected.clone() {
                        let mut changed = false;
                        for a in &mut self.album_book.albums {
                            for p in &mut a.files {
                                if *p == old {
                                    *p = path.clone();
                                    changed = true;
                                }
                            }
                        }
                        if changed {
                            self.save_albums();
                        }
                    }
                    self.open(path);
                }
            }
        }
        if self.startup_full && self.canvas.is_some() && self.comparison_ready() {
            self.startup_full = false;
            self.toggle_full_frame(ctx);
            self.capture_last = std::time::Instant::now();
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
            return;
        }
        if self.capture.is_some()
            && !self.startup_full
            && (!self.full_frame
                || self.capture_last.elapsed() > std::time::Duration::from_millis(450))
            && (!self.capture_sent
                || self.capture_last.elapsed() > std::time::Duration::from_secs(3))
            && self.capture_attempts < 6
            && self.canvas.is_some()
            && self.comparison_ready()
            && (self.thumbs.len() >= self.files.len().min(8)
                || self.changed.elapsed() > std::time::Duration::from_secs(7))
            && self
                .selected
                .as_ref()
                .is_some_and(|p| self.thumbs.contains_key(p))
            && (self.info.starts_with("RAW 显影")
                || self.embedded
                || self.selected.as_ref().is_some_and(|p| !decode::is_raw(p)))
        {
            self.capture_sent = true;
            self.capture_attempts += 1;
            self.capture_last = std::time::Instant::now();
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        } else if self.capture.is_some() && self.capture_attempts < 6 {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_rect_tracks_physical_pixels_and_clips_pan() {
        let area = egui::Rect::from_min_size(egui::pos2(1., 5.), vec2(501., 403.));
        let src = vec2(3712., 5568.);
        let view = PaneView {
            native: true,
            ..Default::default()
        };
        for dpi in [1., 1.25, 1.5, 2.] {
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
                    egui::CentralPanel::default().show(ctx, |ui| ws.compare_area(ui));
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
                egui::Shape::Circle(c) if (c.radius - 5.4).abs() < 0.001 => Some(c.center),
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

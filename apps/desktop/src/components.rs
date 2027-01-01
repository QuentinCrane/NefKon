//! Independent desktop editing components, not copied proprietary UI resources.
use crate::{ACCENT, FIELD, PANEL};
use eframe::egui::{self, Align, Color32, Context, Id, RichText, Stroke, Ui, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    Reference,
    Studio,
    Classic,
}
const CARD: Color32 = OUTER;
const OUTER: Color32 = Color32::from_rgb(32, 34, 37);
const OUTLINE: Color32 = Color32::from_rgb(50, 52, 55);
const TEXT: Color32 = Color32::from_gray(218);
const MUTED: Color32 = Color32::from_gray(159);

// A layout retry may present the same relative action twice within one frame.
pub fn first_action(ctx: &Context, id: Id) -> bool {
    let frame = ctx.cumulative_frame_nr();
    let key = id.with("last_relative_action");
    ctx.data_mut(|data| {
        if data.get_temp::<u64>(key) == Some(frame) {
            return false;
        }
        data.insert_temp(key, frame);
        true
    })
}

pub fn mode(ctx: &Context) -> Appearance {
    ctx.data(|d| {
        d.get_temp(Id::new("nefkon.appearance"))
            .unwrap_or(Appearance::Classic)
    })
}
pub fn studio(ctx: &Context) -> bool {
    mode(ctx) == Appearance::Studio
}
pub fn modern(ctx: &Context) -> bool {
    mode(ctx) != Appearance::Classic
}
fn workshop_menus(ctx: &Context) -> bool {
    ctx.data(|d| {
        d.get_temp::<bool>(Id::new("workshop-menus"))
            .unwrap_or_default()
    })
}
pub fn modern_menus(ctx: &Context) -> bool {
    modern(ctx) && !workshop_menus(ctx)
}
pub fn reference(ctx: &Context) -> bool {
    mode(ctx) == Appearance::Reference
}
pub fn panel(ctx: &Context) -> Color32 {
    if mode(ctx) == Appearance::Studio {
        OUTER
    } else {
        PANEL
    }
}
pub fn field(ctx: &Context) -> Color32 {
    if mode(ctx) == Appearance::Studio {
        CARD
    } else {
        FIELD
    }
}
pub fn set_mode(ctx: &Context, value: Appearance) {
    let current = (*ctx.style()).clone();
    let base = ctx.data_mut(|d| {
        let id = Id::new("nefkon.base-style");
        if let Some(s) = d.get_temp::<egui::Style>(id) {
            s
        } else {
            d.insert_temp(id, current.clone());
            current
        }
    });
    let mut s = base;
    let accent = if workshop_menus(ctx) {
        Color32::from_rgb(252, 234, 23)
    } else {
        crate::menu_style::ACTIVE
    };
    if value == Appearance::Reference {
        s.spacing.item_spacing = vec2(4., 4.);
        s.spacing.interact_size = vec2(26., 21.);
        s.spacing.button_padding = vec2(5., 2.);
        s.spacing.indent = 11.;
        s.visuals.widgets.hovered.weak_bg_fill = Color32::from_gray(78);
        s.visuals.widgets.hovered.bg_stroke = Stroke::new(1_f32, Color32::from_gray(130));
        s.visuals.widgets.active.bg_stroke = Stroke::new(1_f32, accent);
        s.visuals.widgets.open.bg_stroke = Stroke::new(1_f32, Color32::from_gray(150));
        s.visuals.selection.bg_fill = Color32::from_gray(82);
        s.visuals.selection.stroke = Stroke::new(1_f32, accent);
        s.visuals.override_text_color = Some(Color32::from_gray(205));
        s.visuals.widgets.inactive.weak_bg_fill = Color32::from_gray(64);
        s.visuals.widgets.inactive.bg_stroke = Stroke::new(1_f32, Color32::from_gray(84));
        for style in [egui::TextStyle::Body, egui::TextStyle::Button] {
            s.text_styles.insert(style, egui::FontId::proportional(12.));
        }
    } else if value == Appearance::Studio {
        s.spacing.item_spacing = vec2(5., 4.);
        s.spacing.interact_size = vec2(36., 23.);
        s.spacing.button_padding = vec2(6., 3.);
        for k in [egui::TextStyle::Body, egui::TextStyle::Button] {
            s.text_styles.insert(k, egui::FontId::proportional(12.5));
        }
        s.spacing.indent = 10.;
        let v = &mut s.visuals;
        v.panel_fill = OUTER;
        v.window_fill = OUTER;
        v.extreme_bg_color = Color32::from_rgb(21, 22, 24);
        v.menu_corner_radius = egui::CornerRadius::same(7);
        v.window_corner_radius = egui::CornerRadius::same(9);
        v.faint_bg_color = CARD;
        v.override_text_color = Some(TEXT);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1_f32, MUTED);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, OUTLINE);
        for (w, fill, stroke) in [
            (
                &mut v.widgets.inactive,
                Color32::from_rgb(52, 55, 59),
                Color32::from_rgb(62, 65, 69),
            ),
            (
                &mut v.widgets.hovered,
                Color32::from_gray(62),
                Color32::from_gray(95),
            ),
            (&mut v.widgets.active, Color32::from_gray(58), accent),
            (
                &mut v.widgets.open,
                Color32::from_gray(50),
                Color32::from_gray(89),
            ),
        ] {
            w.corner_radius = egui::CornerRadius::same(5);
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(1_f32, stroke);
            w.fg_stroke = Stroke::new(1.3_f32, TEXT);
        }
        v.selection.bg_fill = crate::studio::SELECTED;
        v.selection.stroke = Stroke::new(1_f32, accent);
        v.widgets.active.fg_stroke.color = Color32::WHITE;
    }
    // Match the native AppKit baseline without affecting Windows scaling.
    // Explicit 100/125/175% zoom still scales the canvas once.
    #[cfg(target_os = "macos")]
    {
        for (text_style, size) in [
            (egui::TextStyle::Body, 12.),
            (egui::TextStyle::Button, 12.),
            (egui::TextStyle::Small, 10.5),
            (egui::TextStyle::Heading, 15.),
        ] {
            s.text_styles
                .insert(text_style, egui::FontId::proportional(size));
        }
    }
    // Appearance changes must not restore a stale animation duration from the base style.
    s.animation_time = ctx.style().animation_time;
    ctx.set_style_of(egui::Theme::Dark, s);
    crate::motion::set_reduced_motion(ctx, crate::motion::user_reduced_motion(ctx));
    ctx.data_mut(|d| d.insert_temp(Id::new("nefkon.appearance"), value));
    ctx.request_repaint();
}
pub fn tab(ui: &mut Ui, pane: &crate::Inspector, label: &str, active: bool) -> egui::Response {
    use crate::{Inspector, studio::Icon};
    let icon = match pane {
        Inspector::Adjust => Icon::Options,
        Inspector::Info => Icon::Info,
        Inspector::Metadata => Icon::Metadata,
    };
    crate::studio::tab(ui, label, label, active, ui.available_width(), Some(icon))
}
/// Visual-only interaction state. Input responses are never delayed by the
/// animation; disabled controls cannot report hover/press. Stable IDs allow
/// interruption, and all tweens settle without scheduling idle frames.
#[derive(Clone, Copy, Debug)]
pub(super) struct ControlMotion {
    pub hover: f32,
    pub press: f32,
    pub focus: f32,
    pub selected: f32,
}
pub(super) fn control_motion(ui: &Ui, r: &egui::Response, active: bool) -> ControlMotion {
    let enabled = ui.is_enabled() && r.enabled();
    let ctx = ui.ctx();
    let token = crate::motion::Token::Hover;
    let ns = control_motion_namespace(ctx);
    let sample = |key, active, token| {
        crate::motion::bounded_progress(ctx, ns, r.id.with(key), active, token)
    };
    ControlMotion {
        hover: sample("control-hover", enabled && r.hovered(), token),
        press: sample(
            "control-press",
            enabled && r.is_pointer_button_down_on(),
            token,
        ),
        focus: sample("control-focus", enabled && r.has_focus(), token)
            .max(if enabled && r.has_focus() { 0.6 } else { 0. }),
        selected: sample("control-selection", active, crate::motion::Token::Selection),
    }
}
fn control_motion_namespace(ctx: &Context) -> Id {
    Id::new(("control-motion", ctx.viewport_id()))
}
pub(super) fn control_selection(ui: &Ui, r: &egui::Response, active: bool) -> f32 {
    crate::motion::bounded_progress(
        ui.ctx(),
        control_motion_namespace(ui.ctx()),
        r.id.with("control-selection"),
        active,
        crate::motion::Token::Selection,
    )
}
impl ControlMotion {
    pub(super) fn emphasis(self) -> f32 {
        self.hover.max(self.press).max(self.focus)
    }
    pub(super) fn background(self, base: Color32, hover: Color32, press: Color32) -> Color32 {
        crate::motion::color(
            crate::motion::color(base, hover, self.emphasis()),
            press,
            self.press,
        )
    }
    pub(super) fn focus_ring(self, ui: &Ui, rect: egui::Rect, radius: f32, color: Color32) {
        if self.focus > 0.001 {
            ui.painter().rect_stroke(
                rect,
                radius,
                (1., color.gamma_multiply(self.focus)),
                egui::StrokeKind::Inside,
            );
        }
    }
}
/// Keep egui tooltip timing, clipping, positioning and interaction unchanged;
/// only fade its visual content when shown. Reduced motion snaps immediately.
pub(super) fn animated_tip(r: egui::Response, text: impl Into<egui::WidgetText>) -> egui::Response {
    r.on_hover_ui(|ui| {
        crate::motion::popup_entry(ui);
        ui.label(text);
    })
}
pub fn icon_surface(ui: &Ui, r: &egui::Response, active: bool) {
    let state = control_motion(ui, r, active);
    let lift = state.emphasis().max(state.selected);
    let shade = if reference(ui.ctx()) { 62 } else { 60 };
    let color = state.background(
        Color32::from_gray(shade),
        Color32::from_gray(shade),
        Color32::from_gray(28),
    );
    if lift > 0.001 {
        ui.painter()
            .rect_filled(r.rect, 4., color.gamma_multiply(lift));
    }
    state.focus_ring(ui, r.rect, 4., ACCENT);
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Module {
    Picture,
    WhiteBalance,
    Exposure,
    Dynamic,
    Color,
    Dehaze,
    Curve,
    Lch,
    PortraitNotice,
    Detail,
    Portrait,
    Local,
    Crop,
    Rotate,
    Perspective,
    Lens,
    Negative,
    Version,
    Output,
    Batch,
}
impl Module {
    pub const ALL: [Self; 20] = [
        Self::Picture,
        Self::WhiteBalance,
        Self::Exposure,
        Self::Dynamic,
        Self::Color,
        Self::Dehaze,
        Self::Curve,
        Self::Lch,
        Self::PortraitNotice,
        Self::Detail,
        Self::Portrait,
        Self::Local,
        Self::Crop,
        Self::Rotate,
        Self::Perspective,
        Self::Lens,
        Self::Negative,
        Self::Version,
        Self::Output,
        Self::Batch,
    ];
    pub fn terms(self) -> &'static str {
        match self {
            Self::Picture => {
                "色彩风格 原厂优化校准 原厂处理系统 原厂 优化校准 处理系统 相机兼容 灵活颜色 灵活色调 颜色混合器 颜色分级 八色混合 三向分级 picture control profile raw flexible color mixer grading 自动调色 自动 黑白 黑白混合 monochrome white black auto 风格 快速锐化 中等锐化 纹理 清晰度 对比度 高光 阴影 白电平 黑电平 白色色阶 黑色色阶 曲线"
            }
            Self::WhiteBalance => {
                "原厂白平衡 原厂色温 原厂色调 原厂 白平衡 wb white balance 色温 冷暖 色调 绿 品红 灰点 kelvin"
            }
            Self::Exposure => "曝光 曝光度 曝光补偿 ev exposure",
            Self::Dynamic => "原厂动态 原厂 动态 d-lighting adl 动态范围 亮暗平衡 sdr 高光 阴影",
            Self::Color => "亮度 色彩 高光 阴影 对比度 饱和度 color",
            Self::Dehaze => "原厂去雾 原厂 去雾 去朦胧 dehaze",
            Self::Curve => "曲线 rgb 分通道 色阶 调色 tone curve",
            Self::Lch => "色相 色度 色明度 颜色增强 鲜艳度 lch",
            Self::PortraitNotice => "皮肤 人像 柔化 印象",
            Self::Detail => "细节 去杂色 AI 降噪 锐化 颗粒 清晰度 detail denoise noise grain",
            Self::Portrait => "人像 肤色 柔化 肤色色域",
            Self::Local => "润饰 克隆 局部 控制点 蒙版 mask clone",
            Self::Crop => "裁剪 构图 比例 crop",
            Self::Rotate => "旋转 矫正 方向 角度 rotate",
            Self::Perspective => "透视 水平 垂直 perspective",
            Self::Lens => "镜头 相机 校正 畸变 暗角 lens vignette",
            Self::Negative => "负片 反相 negative",
            Self::Version => "版本 历史 保存 快照 撤销 version",
            Self::Output => "导出 原始采样 jpeg tiff 输出 export",
            Self::Batch => "批量 复制 粘贴 调整 batch",
        }
    }
    pub fn matches(self, query: &str) -> bool {
        query
            .to_lowercase()
            .split_whitespace()
            .all(|term| self.terms().contains(term))
    }
}
pub fn set_filter(ctx: &Context, query: &str) {
    ctx.data_mut(|d| d.insert_temp(Id::new("nefkon.tool-query"), query.trim().to_string()));
}
pub fn query(ctx: &Context) -> String {
    if modern(ctx) {
        ctx.data(|d| d.get_temp(Id::new("nefkon.tool-query")).unwrap_or_default())
    } else {
        String::new()
    }
}
pub fn filtering(ctx: &Context) -> bool {
    !query(ctx).is_empty()
}
pub fn visible(ui: &Ui, module: Module) -> bool {
    module.matches(&query(ui.ctx()))
}
pub fn heading(ui: &mut Ui, label: &str, mods: &[Module]) {
    if mods.iter().any(|m| visible(ui, *m)) {
        if modern(ui.ctx()) {
            ui.add_space(6.);
            ui.label(RichText::new(label).size(11.5).color(MUTED));
        } else {
            ui.separator();
            ui.strong(label);
        }
    }
}
pub fn section(ui: &mut Ui, module: Module, body: impl FnOnce(&mut Ui)) {
    if !visible(ui, module) {
        return;
    }
    let studio = mode(ui.ctx()) == Appearance::Studio;
    egui::Frame::new()
        .fill(field(ui.ctx()))
        .inner_margin(if studio { 7 } else { 5 })
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            body(ui);
        });
    if studio {
        ui.separator();
    }
}
pub fn collapse(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    egui::CollapsingHeader::new(title)
        .open(filtering(ui.ctx()).then_some(true))
        .show(ui, body);
}
#[allow(
    clippy::too_many_arguments,
    reason = "shared compact numeric control contract"
)]
pub fn studio_slider(
    ui: &mut Ui,
    label: &str,
    key: &str,
    v: &mut f32,
    lo: f32,
    hi: f32,
    factor: f32,
    step: f32,
) {
    studio_slider_with_leading(ui, label, key, v, lo, hi, factor, step, |_| {});
}

#[allow(clippy::too_many_arguments, reason = "optional leading group control uses the same slider contract")]
pub(super) fn studio_slider_with_leading(
    ui: &mut Ui,
    label: &str,
    key: &str,
    v: &mut f32,
    lo: f32,
    hi: f32,
    factor: f32,
    step: f32,
    leading: impl FnOnce(&mut Ui),
) {
    let original = *v;
    let mut display = (*v * factor).clamp(lo, hi);
    let default = 0_f32.clamp(lo, hi);
    let mut changed = false;
    let mut reset_requested = false;
    let mut step_delta = 0.;
    ui.push_id(("adjustment-slider", key), |ui| {
        // A consistent two-row photographic control. Keep the built-in
        // accessible slider and numeric editor, but paint a simpler rail.
        let enabled = ui.is_enabled();
        let surface = field(ui.ctx());
        let modified = (display - default).abs() > 0.00001;
        let accent = crate::ACCENT;
        let label = if label.is_empty() { key } else { label };
        let pretty_label = if key == "EV" && label != "EV" && !label.contains("EV") {
            format!("{label}  EV")
        } else {
            label.into()
        };
        let muted = if enabled {
            TEXT
        } else {
            Color32::from_gray(117)
        };
        ui.spacing_mut().item_spacing = vec2(3., 2.);
        ui.spacing_mut().interact_size.y = 22.;
        ui.spacing_mut().button_padding = vec2(2., 1.);
        ui.visuals_mut().widgets.inactive.weak_bg_fill = surface;
        ui.visuals_mut().widgets.inactive.bg_fill = surface;
        ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
        let compact = ui.available_width() < 205.;
        let numeric_width = if step < 1. { 55. } else { 48. };
        let step_width = if compact { 17. } else { 20. };
        let reset_width = 20.;
        let step_buttons = key == "EV";
        ui.horizontal(|ui| {
            leading(ui);
            let label_width = (ui.available_width()
                - numeric_width
                - if step_buttons { 2. * step_width } else { 0. }
                - reset_width
                - (if step_buttons { 4. } else { 2. }) * ui.spacing().item_spacing.x)
                .max(38.);
            let label_r = ui
                .allocate_ui_with_layout(
                    vec2(label_width, 21.),
                    egui::Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(&pretty_label).size(12.).color(muted))
                                .truncate()
                                .sense(egui::Sense::click()),
                        )
                    },
                )
                .inner;
            if label_r.double_clicked() {
                reset_requested = true;
            }
            animated_tip(label_r, format!("{pretty_label} · 双击复位"));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let reset = ui.add_enabled(
                    modified,
                    egui::Button::new(RichText::new("↺").size(13.).color(if modified {
                        accent
                    } else {
                        MUTED
                    }))
                    .frame(false)
                    .min_size(vec2(reset_width, 22.)),
                );
                reset.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        enabled && modified,
                        format!("复位 {key}"),
                    )
                });
                reset_requested |= animated_tip(reset, "恢复默认值").clicked();
                if step_buttons {
                    let inc = ui.add_sized(
                        [step_width, 22.],
                        egui::Button::new(RichText::new("+").size(12.).color(MUTED)).frame(false),
                    );
                    inc.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            enabled,
                            format!("增加 {key}"),
                        )
                    });
                    if inc.clicked() {
                        step_delta += step;
                    }
                }
                let value = ui
                    .scope(|ui| {
                        ui.style_mut().override_text_style = Some(egui::TextStyle::Monospace);
                        ui.visuals_mut().widgets.inactive.weak_bg_fill = surface;
                        ui.visuals_mut().widgets.inactive.bg_fill = surface;
                        ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
                        ui.add_sized(
                            [numeric_width, 22.],
                            egui::DragValue::new(&mut display)
                                .range(lo..=hi)
                                .speed(f64::from(step))
                                .fixed_decimals(if step < 1. { 2 } else { 0 }),
                        )
                    })
                    .inner;
                value.widget_info(|| {
                    egui::WidgetInfo::slider(enabled, f64::from(display), format!("数值 {key}"))
                });
                changed |= animated_tip(value, "单击输入准确数值；拖动微调，Enter 确认").changed();
                if step_buttons {
                    let dec = ui.add_sized(
                        [step_width, 22.],
                        egui::Button::new(RichText::new("−").size(12.).color(MUTED)).frame(false),
                    );
                    dec.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            enabled,
                            format!("减少 {key}"),
                        )
                    });
                    if dec.clicked() {
                        step_delta -= step;
                    }
                }
            });
        });
        ui.spacing_mut().slider_width = ui.available_width().max(30.);
        ui.spacing_mut().interact_size.y = 19.;
        let r = ui.add(
            egui::Slider::new(&mut display, lo..=hi)
                .step_by(f64::from(step))
                .show_value(false)
                .clamping(egui::SliderClamping::Edits)
                .handle_shape(egui::style::HandleShape::Circle),
        );
        r.widget_info(|| egui::WidgetInfo::slider(enabled, f64::from(display), key));
        if r.is_pointer_button_down_on() || r.drag_started() {
            r.request_focus();
        }
        changed |= r.changed();
        reset_requested |= r.double_clicked()
            || (r.hovered()
                && ui.input(|i| {
                    i.pointer
                        .button_double_clicked(egui::PointerButton::Primary)
                }));
        if enabled && reset_requested {
            display = default;
            changed = true;
        } else if enabled && step_delta != 0. && first_action(ui.ctx(), r.id) {
            display = (display + step_delta).clamp(lo, hi);
            changed = true;
        }
        let rect = r.rect;
        let paint = ui.painter_at(rect.expand(1.));
        // Match egui's actual pointer position range, including at the ends.
        let hit_radius = rect.height() / 2.5;
        let left = rect.left() + hit_radius;
        let right = rect.right() - hit_radius;
        let cy = rect.center().y;
        let pos = |x: f32| {
            egui::lerp(
                left..=right,
                ((x - lo) / (hi - lo).max(0.001)).clamp(0., 1.),
            )
        };
        let zero = pos(default);
        let x = pos(display);
        let touched = (display - default).abs() > 0.00001;
        let state = control_motion(ui, &r, touched);
        paint.rect_filled(rect.expand(1.), 0., surface);
        // Semantic relative color-temperature/tint rails, not false absolute hues.
        let semantic =
            if key.contains("冷 / 暖") || label.contains("冷 / 暖") || (key == "色温" && lo < 0.)
            {
                Some([
                    Color32::from_rgb(81, 139, 206),
                    Color32::from_rgb(224, 167, 91),
                ])
            } else if key.contains("绿 / 品红") || label.contains("绿 / 品红") || key == "色调"
            {
                Some([
                    Color32::from_rgb(76, 157, 114),
                    Color32::from_rgb(194, 101, 163),
                ])
            } else {
                None
            };
        let color = |c: Color32| if enabled { c } else { c.gamma_multiply(0.40) };
        if let Some([a, b]) = semantic {
            let mut rail = egui::Mesh::default();
            for (at, c) in [(left, a), (zero, Color32::from_gray(117)), (right, b)] {
                rail.colored_vertex(egui::pos2(at, cy - 1.6), color(c));
                rail.colored_vertex(egui::pos2(at, cy + 1.6), color(c));
            }
            for i in [0, 2] {
                rail.add_triangle(i, i + 1, i + 2);
                rail.add_triangle(i + 2, i + 1, i + 3);
            }
            paint.add(egui::Shape::mesh(rail));
        } else {
            paint.line_segment(
                [egui::pos2(left, cy), egui::pos2(right, cy)],
                (3., color(Color32::from_gray(83))),
            );
            if touched {
                paint.line_segment(
                    [egui::pos2(zero, cy), egui::pos2(x, cy)],
                    (
                        3.,
                        color(crate::motion::color(
                            Color32::from_gray(147),
                            accent,
                            state.selected,
                        )),
                    ),
                );
            }
        }
        // One clear center marker for bipolar controls; unipolar controls
        // instead read as progress starting at the left endpoint.
        if lo < 0. && hi > 0. {
            paint.line_segment(
                [egui::pos2(zero, cy - 4.5), egui::pos2(zero, cy + 4.5)],
                (1., color(Color32::from_gray(151))),
            );
        }
        let thumb = egui::pos2(x, cy);
        paint.circle_filled(
            thumb,
            5.,
            if enabled {
                crate::motion::color(Color32::from_gray(217), Color32::WHITE, state.hover)
            } else {
                Color32::from_gray(110)
            },
        );
        let ring = state
            .focus
            .max(state.press)
            .max(if r.dragged() { 1. } else { 0. });
        if ring > 0.001 {
            paint.circle_stroke(thumb, 7., (1.25, accent.gamma_multiply(ring)));
        } else if touched && enabled {
            paint.circle_stroke(thumb, 6., (1., accent.gamma_multiply(0.85)));
        }
        animated_tip(
            r,
            format!("范围 {lo} – {hi} · 步长 {step} · 方向键微调，双击复位"),
        );
        ui.add_space(1.);
    });
    if key == "EV" && changed {
        display = (display * 100.).round() / 100.;
    }
    let next = (display / factor).clamp(lo / factor, hi / factor);
    if changed && (next - original).abs() > 0.000001 {
        *v = next;
    }
}

/// Compact Lightroom-style adjustment: a single row with a label, thin
/// tonal rail, keyboard-operable handle, and editable numeric value. The
/// ordinary Slider/DragValue retain exactly the same parameter contract as
/// the Workshop presentation; only the arrangement and painting change.
#[allow(
    clippy::too_many_arguments,
    reason = "shared compact numeric control contract"
)]
pub fn lightroom_slider(
    ui: &mut Ui,
    label: &str,
    key: &str,
    v: &mut f32,
    lo: f32,
    hi: f32,
    factor: f32,
    step: f32,
) {
    if ui.available_width() < 210. {
        studio_slider(ui, label, key, v, lo, hi, factor, step);
        return;
    }
    let original = *v;
    let mut display = (*v * factor).clamp(lo, hi);
    let default = 0_f32.clamp(lo, hi);
    let mut changed = false;
    let mut reset = false;
    let mut delta = 0.;
    ui.push_id(("lightroom-adjustment-slider", key), |ui| {
        let enabled = ui.is_enabled();
        let surface = field(ui.ctx());
        let text = if enabled {
            TEXT
        } else {
            MUTED.gamma_multiply(0.7)
        };
        let label = if label.is_empty() { key } else { label };
        let title = if key == "EV" && label != "EV" && !label.contains("EV") {
            format!("{label} EV")
        } else {
            label.to_owned()
        };
        let width = ui.available_width();
        let numeric_width = if step < 1. {
            if width < 250. { 44. } else { 50. }
        } else {
            40.
        };
        let ev = key == "EV";
        let button_width = if width < 250. { 16. } else { 18. };
        let label_width = if width < 250. {
            (width * 0.23).clamp(45., 56.)
        } else {
            (width * 0.25).clamp(54., 88.)
        };
        ui.spacing_mut().interact_size.y = 22.;
        ui.spacing_mut().item_spacing = vec2(4., 1.);
        ui.spacing_mut().button_padding = vec2(2., 1.);
        ui.visuals_mut().widgets.inactive.weak_bg_fill = surface;
        ui.visuals_mut().widgets.inactive.bg_fill = surface;
        ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
        ui.horizontal(|ui| {
            // Fixed visual column rather than a text-sized allocation: all rails start
            // at the same x-position even for short translated parameter names.
            let (label_rect, label_r) =
                ui.allocate_exact_size(vec2(label_width, 22.), egui::Sense::click());
            ui.painter().with_clip_rect(label_rect).text(
                label_rect.left_center(),
                egui::Align2::LEFT_CENTER,
                &title,
                egui::FontId::proportional(12.),
                text,
            );
            label_r.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Label, enabled, &title)
            });
            reset |= label_r.double_clicked();
            #[cfg(test)]
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::new(("lr.slider.label", key)), label_r.rect));
            animated_tip(label_r, format!("{title} · 双击复位"));
            let reserved = numeric_width
                + if ev {
                    2. * button_width + 3. * ui.spacing().item_spacing.x
                } else {
                    ui.spacing().item_spacing.x
                };
            ui.spacing_mut().slider_width = (ui.available_width() - reserved).max(32.);
            let rail = ui.add(
                egui::Slider::new(&mut display, lo..=hi)
                    .step_by(f64::from(step))
                    .show_value(false)
                    .clamping(egui::SliderClamping::Edits)
                    .handle_shape(egui::style::HandleShape::Circle),
            );
            rail.widget_info(|| egui::WidgetInfo::slider(enabled, f64::from(display), key));
            if rail.is_pointer_button_down_on() || rail.drag_started() {
                rail.request_focus();
            }
            changed |= rail.changed();
            reset |= rail.double_clicked()
                || (rail.hovered()
                    && ui.input(|i| {
                        i.pointer
                            .button_double_clicked(egui::PointerButton::Primary)
                    }));
            #[cfg(test)]
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::new(("lr.slider.rail", key)), rail.rect));
            // Step buttons are only shown for exposure, the existing explicit
            // +/- operation. All other rows remain a three-column control.
            if ev {
                let dec = ui.add_sized(
                    [button_width, 22.],
                    egui::Button::new(RichText::new("−").color(text)).frame(false),
                );
                dec.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        enabled,
                        format!("减少 {key}"),
                    )
                });
                if dec.clicked() {
                    delta -= step;
                }
                #[cfg(test)]
                ui.ctx()
                    .data_mut(|d| d.insert_temp(egui::Id::new(("lr.slider.dec", key)), dec.rect));
            }
            let numeric = ui
                .scope(|ui| {
                    ui.style_mut().override_text_style = Some(egui::TextStyle::Monospace);
                    ui.spacing_mut().interact_size.x = numeric_width;
                    ui.add_sized(
                        [numeric_width, 22.],
                        egui::DragValue::new(&mut display)
                            .range(lo..=hi)
                            .speed(f64::from(step))
                            .fixed_decimals(if step < 1. { 2 } else { 0 }),
                    )
                })
                .inner;
            numeric.widget_info(|| {
                egui::WidgetInfo::slider(enabled, f64::from(display), format!("数值 {key}"))
            });
            #[cfg(test)]
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::new(("lr.slider.value", key)), numeric.rect));
            changed |= animated_tip(numeric, "单击输入准确数值，Enter 确认；拖动微调").changed();
            if ev {
                let inc = ui.add_sized(
                    [button_width, 22.],
                    egui::Button::new(RichText::new("+").color(text)).frame(false),
                );
                inc.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        enabled,
                        format!("增加 {key}"),
                    )
                });
                if inc.clicked() {
                    delta += step;
                }
                #[cfg(test)]
                ui.ctx()
                    .data_mut(|d| d.insert_temp(egui::Id::new(("lr.slider.inc", key)), inc.rect));
            }
            if enabled && reset {
                display = default;
                changed = true;
            } else if enabled && delta != 0. && first_action(ui.ctx(), rail.id) {
                display = (display + delta).clamp(lo, hi);
                changed = true;
            }
            let rect = rail.rect;
            let paint = ui.painter_at(rect.expand(1.));
            // egui Circle position_range shrinks by the actual handle radius.
            // Painting remains synchronized with the hidden interactive Slider.
            let left = rect.left() + rect.height() / 2.5;
            let right = rect.right() - rect.height() / 2.5;
            let y = rect.center().y;
            let at = |x: f32| {
                egui::lerp(
                    left..=right,
                    ((x - lo) / (hi - lo).max(0.001)).clamp(0., 1.),
                )
            };
            let zero = at(default);
            let x = at(display);
            let modified = (display - default).abs() > 0.00001;
            let state = control_motion(ui, &rail, modified);
            paint.rect_filled(rect.expand(1.), 0., surface);
            let tint = |c: Color32| if enabled { c } else { c.gamma_multiply(0.40) };
            let gradient = if key.contains("冷 / 暖")
                || label.contains("冷 / 暖")
                || (key == "色温" && lo < 0.)
            {
                Some([
                    Color32::from_rgb(81, 139, 206),
                    Color32::from_rgb(224, 167, 91),
                ])
            } else if key.contains("绿 / 品红") || label.contains("绿 / 品红") || key == "色调"
            {
                Some([
                    Color32::from_rgb(76, 157, 114),
                    Color32::from_rgb(194, 101, 163),
                ])
            } else {
                None
            };
            if let Some([a, b]) = gradient {
                let mut mesh = egui::Mesh::default();
                for (pos, c) in [(left, a), (zero, Color32::from_gray(127)), (right, b)] {
                    mesh.colored_vertex(egui::pos2(pos, y - 1.), tint(c));
                    mesh.colored_vertex(egui::pos2(pos, y + 1.), tint(c));
                }
                for i in [0, 2] {
                    mesh.add_triangle(i, i + 1, i + 2);
                    mesh.add_triangle(i + 2, i + 1, i + 3);
                }
                paint.add(egui::Shape::mesh(mesh));
            } else {
                paint.line_segment(
                    [egui::pos2(left, y), egui::pos2(right, y)],
                    (2., tint(Color32::from_gray(106))),
                );
                if modified {
                    paint.line_segment(
                        [egui::pos2(zero, y), egui::pos2(x, y)],
                        (2., tint(Color32::from_gray(158))),
                    );
                }
            }
            if lo < 0. && hi > 0. {
                paint.line_segment(
                    [egui::pos2(zero, y - 3.5), egui::pos2(zero, y + 3.5)],
                    (1., tint(Color32::from_gray(162))),
                );
            }
            let thumb = egui::Rect::from_center_size(egui::pos2(x, y), vec2(7., 12.));
            let focus = state
                .focus
                .max(state.press)
                .max(if rail.dragged() { 1. } else { 0. });
            paint.rect(
                thumb,
                2.,
                tint(crate::motion::color(
                    Color32::from_gray(208),
                    Color32::WHITE,
                    state.hover,
                )),
                (1., tint(Color32::from_gray(88))),
                egui::StrokeKind::Inside,
            );
            if focus > 0.001 {
                paint.rect_stroke(
                    thumb.expand(2.),
                    3.,
                    (1.2, crate::ACCENT.gamma_multiply(focus)),
                    egui::StrokeKind::Outside,
                );
            }
            animated_tip(
                rail,
                format!("范围 {lo} – {hi} · 步长 {step} · 方向键微调，双击复位"),
            );
        });
    });
    if key == "EV" && changed {
        display = (display * 100.).round() / 100.;
    }
    let next = (display / factor).clamp(lo / factor, hi / factor);
    if changed && (next - original).abs() > 0.000001 {
        *v = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actual_pointer_control_motion_is_finite_and_reduced_motion_survives_mode_switch() {
        let ctx = Context::default();
        crate::motion::set_reduced_motion(&ctx, false);
        let mut position = egui::Pos2::ZERO;
        let mut sample = ControlMotion {
            hover: 0.,
            press: 0.,
            focus: 0.,
            selected: 0.,
        };
        let mut frame = |time: f64, events: Vec<egui::Event>, selected: bool| {
            let out = ctx.run(
                egui::RawInput {
                    time: Some(time),
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(360., 180.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (r, response) =
                            ui.allocate_exact_size(vec2(64., 32.), egui::Sense::click());
                        position = r.center();
                        sample = control_motion(ui, &response, selected);
                    });
                },
            );
            (
                sample,
                position,
                out.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            )
        };
        let (_, p, _) = frame(0., vec![], false);
        frame(1., vec![egui::Event::PointerMoved(p)], false);
        let (middle, _, _) = frame(1.045, vec![], false);
        let (settled, _, _) = frame(1.25, vec![], false);
        if !crate::motion::system_reduced_motion(&ctx) {
            assert!(middle.hover > 0. && middle.hover < 1., "{middle:?}");
        }
        assert_eq!(settled.hover, 1.);
        let away = egui::pos2(330., 150.);
        frame(2., vec![egui::Event::PointerMoved(away)], true);
        let (end, _, _) = frame(2.3, vec![], true);
        assert_eq!(end.hover, 0.);
        assert_eq!(end.selected, 1.);
        let (_, _, idle) = frame(2.5, vec![], true);
        assert!(idle >= std::time::Duration::from_millis(100));
        crate::motion::set_reduced_motion(&ctx, true);
        set_mode(&ctx, Appearance::Studio);
        assert_eq!(ctx.style().animation_time, 0.);
        let (instant, _, _) = frame(3., vec![egui::Event::PointerMoved(p)], false);
        assert_eq!(instant.hover, 1.);
        assert_eq!(instant.selected, 0.);
    }
    #[test]
    fn relative_actions_are_once_per_control_and_frame() {
        let ctx = Context::default();
        let mut actions = 0;
        for _ in 0..2 {
            let _ = ctx.run(Default::default(), |ctx| {
                if first_action(ctx, Id::new("inc")) {
                    actions += 1;
                }
                assert_eq!(
                    first_action(ctx, Id::new("other")),
                    ctx.current_pass_index() == 0
                );
                if ctx.current_pass_index() == 0 {
                    ctx.request_discard("test layout retry");
                }
            });
        }
        assert_eq!(actions, 2);
    }
    #[test]
    fn studio_slider_pointer_keyboard_and_style_restoration() {
        let ctx = Context::default();
        set_mode(&ctx, Appearance::Studio);
        let mut val = 0_f32;
        let frame = |events: Vec<egui::Event>, v: &mut f32, time: f64| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(420., 170.),
                    )),
                    events,
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        studio_slider(ui, "test", "test", v, -100., 100., 1., 1.)
                    });
                },
            )
        };
        let out = frame(vec![], &mut val, 0.);
        let thumb = out
            .shapes
            .into_iter()
            .find_map(|s| match s.shape {
                egui::Shape::Circle(c) if (c.radius - 5.).abs() < 0.001 => Some(c.center),
                _ => None,
            })
            .expect("studio thumb");
        let pos = thumb + vec2(65., 0.);
        let click = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            vec![egui::Event::PointerMoved(pos), click(true)],
            &mut val,
            1.,
        );
        frame(vec![click(false)], &mut val, 1.05);
        assert!(val > 20. && val < 75., "pointer {val}");
        let old = val;
        frame(
            vec![egui::Event::Key {
                key: egui::Key::ArrowRight,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            &mut val,
            2.,
        );
        assert_eq!(val, old + 1.);
        frame(vec![click(true)], &mut val, 3.);
        frame(vec![click(false)], &mut val, 3.05);
        frame(vec![click(true)], &mut val, 3.12);
        frame(vec![click(false)], &mut val, 3.17);
        assert_eq!(val, 0.);
        set_filter(&ctx, "曝光");
        assert!(filtering(&ctx));
        set_mode(&ctx, Appearance::Classic);
        assert!(!filtering(&ctx));
        assert_eq!(panel(&ctx), PANEL);
    }
    #[test]
    fn grouped_studio_exposure_retains_space_and_independent_toggle() {
        for width in [221., 278., 340.] {
            let ctx = Context::default();
            set_mode(&ctx, Appearance::Studio);
            let mut val = 1.25;
            let mut enabled = true;
            let mut checkpoint = egui::Rect::NOTHING;
            let mut frame = |events, time, val: &mut f32, enabled: &mut bool| {
                let _ = ctx.run(egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO,vec2(width,150.))),
                    events, time: Some(time), ..Default::default()
                }, |ctx| {
                    egui::CentralPanel::default().show(ctx,|ui| {
                        let available=ui.available_rect_before_wrap();
                        studio_slider_with_leading(ui,"曝光","EV",val,-5.,5.,1.,0.01,|ui| {
                            checkpoint=crate::nx_check(ui,enabled,"Enable exposure").rect;
                        });
                        assert!(available.contains_rect(checkpoint));
                        assert!(ui.min_rect().right()<=available.right()+0.1,"width {width}");
                    });
                });
                checkpoint
            };
            let rect=frame(Vec::new(),0.,&mut val,&mut enabled);
            let click=|pressed|egui::Event::PointerButton{pos:rect.center(),button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE};
            frame(vec![egui::Event::PointerMoved(rect.center()),click(true)],1.,&mut val,&mut enabled);
            frame(vec![click(false)],1.05,&mut val,&mut enabled);
            assert!(!enabled);
            assert_eq!(val,1.25);
        }
    }
    #[test]
    fn lightroom_single_row_pointer_numeric_keyboard_and_reset() {
        let ctx = Context::default();
        set_mode(&ctx, Appearance::Studio);
        let mut val = 0_f32;
        let frame = |events: Vec<egui::Event>, v: &mut f32, time: f64| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(320., 170.),
                    )),
                    events,
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        lightroom_slider(ui, "对比度", "contrast", v, -100., 100., 100., 1.)
                    });
                },
            );
        };
        let bounds = |name| {
            ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new((name, "contrast"))))
                .unwrap()
        };
        let pointer = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![], &mut val, 0.);
        let (label, rail, value) = (
            bounds("lr.slider.label"),
            bounds("lr.slider.rail"),
            bounds("lr.slider.value"),
        );
        assert!(!label.intersects(rail) && !rail.intersects(value));
        for r in [label, rail, value] {
            assert!(ctx.content_rect().contains_rect(r));
            assert!((r.center().y - rail.center().y).abs() < 3.);
        }
        assert!(rail.height() >= 20. && rail.width() > 60.);
        let pos = egui::pos2(
            egui::lerp(
                (rail.left() + rail.height() / 2.5)..=(rail.right() - rail.height() / 2.5),
                0.75,
            ),
            rail.center().y,
        );
        frame(
            vec![egui::Event::PointerMoved(pos), pointer(pos, true)],
            &mut val,
            1.,
        );
        frame(vec![pointer(pos, false)], &mut val, 1.05);
        assert!((val - 0.5).abs() < 0.03, "slider pointer {val}");
        let old = val;
        frame(vec![key(egui::Key::ArrowRight)], &mut val, 2.);
        assert!((val - old - 0.01).abs() < 0.00001, "keyboard step {val}");
        // A single click selects the numeric field's text for exact input.
        let numeric = bounds("lr.slider.value").center();
        frame(
            vec![egui::Event::PointerMoved(numeric), pointer(numeric, true)],
            &mut val,
            3.,
        );
        frame(vec![pointer(numeric, false)], &mut val, 3.05);
        frame(vec![egui::Event::Text("37".into())], &mut val, 3.15);
        frame(vec![key(egui::Key::Enter)], &mut val, 3.2);
        assert!((val - 0.37).abs() < 0.00001, "numeric edit {val}");
        frame(
            vec![egui::Event::PointerMoved(pos), pointer(pos, true)],
            &mut val,
            4.,
        );
        frame(vec![pointer(pos, false)], &mut val, 4.05);
        frame(vec![pointer(pos, true)], &mut val, 4.12);
        frame(vec![pointer(pos, false)], &mut val, 4.17);
        assert_eq!(val, 0., "rail double-click reset");
    }

    #[test]
    fn lightroom_fixed_column_alignment_at_realistic_panel_widths_and_chinese_labels() {
        for width in [226., 236., 246., 266., 280., 340., 520.] {
            let ctx = Context::default();
            let mut vals = [0.; 2];
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(width, 100.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        lightroom_slider(ui, "高光", "short", &mut vals[0], -100., 100., 1., 1.);
                        lightroom_slider(
                            ui,
                            "很长的白色色阶中文名称",
                            "long",
                            &mut vals[1],
                            -100.,
                            100.,
                            1.,
                            1.,
                        );
                    });
                },
            );
            let rect = |role, key| {
                ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new((role, key))))
                    .unwrap()
            };
            for (role, first, second) in [
                (
                    "rail",
                    rect("lr.slider.rail", "short"),
                    rect("lr.slider.rail", "long"),
                ),
                (
                    "value",
                    rect("lr.slider.value", "short"),
                    rect("lr.slider.value", "long"),
                ),
            ] {
                assert!(
                    (first.left() - second.left()).abs() < 0.1,
                    "{role} {width}: {first:?} {second:?}"
                );
                assert!(
                    ctx.content_rect().contains_rect(first)
                        && ctx.content_rect().contains_rect(second)
                );
            }
        }
    }

    #[test]
    fn lightroom_exposure_steps_and_narrow_fallback_match_contract() {
        let ctx = Context::default();
        set_mode(&ctx, Appearance::Studio);
        let mut val = 0_f32;
        let frame = |events: Vec<egui::Event>, v: &mut f32, time: f64, width: f32| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(width, 170.),
                    )),
                    events,
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        lightroom_slider(ui, "曝光", "EV", v, -5., 5., 1., 0.05)
                    });
                },
            );
        };
        let bounds = |name| {
            ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new((name, "EV"))))
                .unwrap()
        };
        let pointer = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![], &mut val, 0., 280.);
        let (label, rail, dec, numeric, inc) = (
            bounds("lr.slider.label"),
            bounds("lr.slider.rail"),
            bounds("lr.slider.dec"),
            bounds("lr.slider.value"),
            bounds("lr.slider.inc"),
        );
        let rects = [label, rail, dec, numeric, inc];
        for (i, r) in rects.iter().enumerate() {
            assert!(ctx.content_rect().contains_rect(*r), "EV {r:?}");
            for other in &rects[..i] {
                assert!(!r.intersects(*other));
            }
        }
        for (i, (button, expected)) in [(inc, 0.05), (dec, 0.)].into_iter().enumerate() {
            let time = 1. + i as f64;
            let pos = button.center();
            frame(
                vec![egui::Event::PointerMoved(pos), pointer(pos, true)],
                &mut val,
                time,
                280.,
            );
            frame(vec![pointer(pos, false)], &mut val, time + 0.05, 280.);
            assert!((val - expected).abs() < 0.00001, "EV exact step {val}");
        }
        // The narrow fallback preserves values and places a second row instead
        // of clipping horizontal targets when the panel is constrained.
        val = 1.25;
        frame(vec![], &mut val, 3., 210.);
        assert_eq!(val, 1.25);
    }

    #[test]
    fn filter_groups_support_zh_and_en() {
        assert!(Module::Exposure.matches("EV"));
        assert!(Module::WhiteBalance.matches("色温"));
        assert!(Module::Lens.matches("lens 暗角"));
        assert!(!Module::Lens.matches("ev"));
        assert_eq!(Module::ALL.iter().filter(|m| m.matches("")).count(), 20);
        assert_eq!(
            Module::ALL
                .iter()
                .filter(|m| m.matches("not-a-tool"))
                .count(),
            0
        );
    }
}

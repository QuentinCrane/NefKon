//! Independent desktop editing components, not copied proprietary UI resources.
use crate::{FIELD, GOLD, PANEL};
use eframe::egui::{self, Align, Color32, Context, Id, RichText, Stroke, Ui, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    Reference,
    Studio,
    Classic,
}
const CARD: Color32 = Color32::from_gray(36);
const OUTER: Color32 = Color32::from_gray(43);
const OUTLINE: Color32 = Color32::from_gray(60);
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
pub fn modern(ctx: &Context) -> bool {
    mode(ctx) != Appearance::Classic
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
    if value == Appearance::Reference {
        s.spacing.item_spacing = vec2(4., 4.);
        s.spacing.interact_size = vec2(26., 21.);
        s.spacing.button_padding = vec2(5., 2.);
        s.spacing.indent = 11.;
        s.visuals.override_text_color = Some(Color32::from_gray(205));
        s.visuals.widgets.inactive.weak_bg_fill = Color32::from_gray(64);
        s.visuals.widgets.inactive.bg_stroke = Stroke::new(1_f32, Color32::from_gray(84));
        for style in [egui::TextStyle::Body, egui::TextStyle::Button] {
            s.text_styles.insert(style, egui::FontId::proportional(12.));
        }
    } else if value == Appearance::Studio {
        s.spacing.item_spacing = vec2(5., 4.);
        s.spacing.interact_size = vec2(36., 23.);
        s.spacing.button_padding = vec2(8., 3.);
        s.spacing.indent = 10.;
        let v = &mut s.visuals;
        v.panel_fill = OUTER;
        v.window_fill = OUTER;
        v.extreme_bg_color = Color32::from_gray(26);
        v.faint_bg_color = CARD;
        v.override_text_color = Some(TEXT);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1_f32, MUTED);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, OUTLINE);
        for (w, fill, stroke) in [
            (
                &mut v.widgets.inactive,
                Color32::from_gray(47),
                Color32::from_gray(67),
            ),
            (
                &mut v.widgets.hovered,
                Color32::from_gray(62),
                Color32::from_gray(95),
            ),
            (&mut v.widgets.active, Color32::from_gray(58), GOLD),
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
        v.selection.bg_fill = Color32::from_rgb(75, 68, 36);
        v.selection.stroke = Stroke::new(1_f32, GOLD);
        v.widgets.active.fg_stroke.color = Color32::WHITE;
    }
    ctx.set_style_of(egui::Theme::Dark, s);
    ctx.data_mut(|d| d.insert_temp(Id::new("nefkon.appearance"), value));
    ctx.request_repaint();
}
pub fn tab(ui: &mut Ui, label: &str, active: bool) -> egui::Response {
    let r = ui.add_sized(
        [ui.available_width(), 30.],
        egui::Button::new(
            RichText::new(label)
                .size(12.5)
                .color(if active { TEXT } else { MUTED }),
        )
        .fill(if active { CARD } else { OUTER })
        .stroke(Stroke::NONE)
        .corner_radius(egui::CornerRadius::same(4)),
    );
    r.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), active, label)
    });
    if active {
        ui.painter().line_segment(
            [
                egui::pos2(r.rect.left() + 7., r.rect.bottom() - 2.),
                egui::pos2(r.rect.right() - 7., r.rect.bottom() - 2.),
            ],
            (2., GOLD),
        );
    }
    r
}
pub fn icon_surface(ui: &Ui, r: &egui::Response, active: bool) {
    let p = ui.painter();
    if reference(ui.ctx()) {
        if r.hovered() || r.has_focus() {
            p.rect_filled(r.rect, 1., Color32::from_gray(72));
        }
        return;
    }
    if active || r.hovered() || r.has_focus() {
        let color = if active {
            Color32::from_rgb(83, 75, 40)
        } else {
            Color32::from_gray(65)
        };
        p.rect_filled(r.rect, 5., color);
    }
    if active {
        p.line_segment(
            [
                egui::pos2(r.rect.left() + 7., r.rect.bottom() - 2.),
                egui::pos2(r.rect.right() - 7., r.rect.bottom() - 2.),
            ],
            (1.7, GOLD),
        );
    }
    if r.has_focus() {
        p.rect_stroke(r.rect, 5., (1., GOLD), egui::StrokeKind::Inside);
    }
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
                "优化校准 picture control raw 风格 快速锐化 中等锐化 清晰度 对比度 高光 阴影 白电平 黑电平 曲线"
            }
            Self::WhiteBalance => "白平衡 wb white balance 色温 冷暖 绿 品红 灰点 kelvin",
            Self::Exposure => "曝光 曝光补偿 ev exposure",
            Self::Dynamic => "动态 d-lighting 动态范围 高光 阴影",
            Self::Color => "亮度 色彩 高光 阴影 对比度 饱和度 color",
            Self::Dehaze => "去雾 dehaze",
            Self::Curve => "曲线 rgb 分通道 色阶 调色 tone curve",
            Self::Lch => "色相 色度 色明度 颜色增强 lch",
            Self::PortraitNotice => "皮肤 人像 柔化 印象",
            Self::Detail => "降噪 锐化 颗粒 清晰度 detail noise grain",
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
        .corner_radius(if studio { 6 } else { 0 })
        .stroke(if studio {
            Stroke::new(1_f32, OUTLINE)
        } else {
            Stroke::NONE
        })
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            body(ui);
        });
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
    let original = *v;
    let mut display = (*v * factor).clamp(lo, hi);
    let reset_value = 0_f32.clamp(lo, hi);
    let mut changed = false;
    let mut reset_requested = false;
    let mut step_delta = 0.;
    ui.push_id(("studio-slider", key), |ui| {
        ui.spacing_mut().item_spacing = vec2(3., 1.);
        ui.spacing_mut().interact_size.y = 19.;
        ui.horizontal(|ui| {
            let modified = (display - reset_value).abs() > 0.00001;
            ui.label(RichText::new("•").size(10.).color(if modified {
                GOLD
            } else {
                Color32::TRANSPARENT
            }));
            let label_r = ui.add(
                egui::Label::new(RichText::new(label).size(12.5).color(if modified {
                    TEXT
                } else {
                    MUTED
                }))
                .sense(egui::Sense::click()),
            );
            if label_r.double_clicked() {
                reset_requested = true;
            }
            label_r.on_hover_text("双击名称恢复独立默认值");
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let reset = ui.add_enabled(
                    modified,
                    egui::Button::new(RichText::new("↺").size(13.)).frame(false),
                );
                reset.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        ui.is_enabled() && modified,
                        format!("复位 {key}"),
                    )
                });
                if reset.on_hover_text("恢复默认").clicked() {
                    reset_requested = true;
                }
                let inc = ui.add_sized([19., 20.], egui::Button::new(RichText::new("+").size(12.)));
                inc.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        ui.is_enabled(),
                        format!("增加 {key}"),
                    )
                });
                if inc.clicked() {
                    step_delta += step;
                }
                let value = ui
                    .scope(|ui| {
                        ui.style_mut().override_text_style = Some(egui::TextStyle::Monospace);
                        ui.add_sized(
                            [57., 20.],
                            egui::DragValue::new(&mut display)
                                .range(lo..=hi)
                                .speed(f64::from(step))
                                .fixed_decimals(if step < 1. { 2 } else { 0 }),
                        )
                    })
                    .inner;
                value.widget_info(|| {
                    egui::WidgetInfo::slider(
                        ui.is_enabled(),
                        f64::from(display),
                        format!("数值 {key}"),
                    )
                });
                changed |= value
                    .on_hover_text("单击键入准确数值，拖动细调；Enter 确认")
                    .changed();
                let dec = ui.add_sized([19., 20.], egui::Button::new(RichText::new("−").size(12.)));
                dec.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        ui.is_enabled(),
                        format!("减少 {key}"),
                    )
                });
                if dec.clicked() {
                    step_delta -= step;
                }
            });
        });
        ui.spacing_mut().slider_width = ui.available_width().max(35.);
        ui.spacing_mut().interact_size.y = 17.;
        let r = ui.add(
            egui::Slider::new(&mut display, lo..=hi)
                .step_by(f64::from(step))
                .show_value(false)
                .clamping(egui::SliderClamping::Edits)
                .handle_shape(egui::style::HandleShape::Circle),
        );
        r.widget_info(|| egui::WidgetInfo::slider(ui.is_enabled(), f64::from(display), key));
        if r.is_pointer_button_down_on() || r.drag_started() {
            r.request_focus();
        }
        changed |= r.changed();
        if r.double_clicked()
            || (r.hovered()
                && ui.input(|i| {
                    i.pointer
                        .button_double_clicked(egui::PointerButton::Primary)
                }))
        {
            reset_requested = true;
        }
        if reset_requested {
            display = reset_value;
            changed = true;
        } else if step_delta != 0. && first_action(ui.ctx(), r.id) {
            display = (display + step_delta).clamp(lo, hi);
            changed = true;
        }
        let rect = r.rect;
        let p = ui.painter_at(rect.expand(1.));
        let left = rect.left() + 7.;
        let right = rect.right() - 7.;
        let cy = rect.center().y;
        let pos = |x: f32| {
            egui::lerp(
                left..=right,
                ((x - lo) / (hi - lo).max(0.001)).clamp(0., 1.),
            )
        };
        let zero = pos(reset_value);
        let x = pos(display);
        let touched = (display - reset_value).abs() > 0.00001;
        p.rect_filled(rect.expand(1.), 0., CARD);
        p.line_segment(
            [egui::pos2(left, cy), egui::pos2(right, cy)],
            (3., Color32::from_gray(74)),
        );
        p.line_segment(
            [egui::pos2(zero, cy - 5.), egui::pos2(zero, cy + 5.)],
            (1., Color32::from_gray(132)),
        );
        if touched {
            p.line_segment(
                [egui::pos2(zero, cy), egui::pos2(x, cy)],
                (3., if ui.is_enabled() { GOLD } else { Color32::GRAY }),
            );
        }
        p.circle_filled(
            egui::pos2(x, cy),
            5.,
            if ui.is_enabled() {
                if touched { GOLD } else { TEXT }
            } else {
                MUTED
            },
        );
        if r.has_focus() || r.dragged() {
            p.circle_stroke(egui::pos2(x, cy), 7., (1., GOLD));
        }
        r.on_hover_text(format!(
            "范围 {lo} – {hi}，步长 {step} · 方向键微调，双击复位"
        ));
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

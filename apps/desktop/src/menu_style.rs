//! Workbench chrome. Keep captions separate from UI Automation names and key hints.
use super::*;
use egui::{Align2, FontId, Rect, Stroke};

pub(super) const BAR: Color32 = Color32::from_rgb(29, 30, 32);
pub(super) const RAIL: Color32 = Color32::from_rgb(39, 40, 42);
const PANEL_BG: Color32 = Color32::from_rgb(43, 44, 46);
const TEXT: Color32 = Color32::from_rgb(226, 227, 229);
const MUTED: Color32 = Color32::from_rgb(170, 174, 180);
pub(super) const ACTIVE: Color32 = crate::studio::ORANGE;
const HOVER: Color32 = Color32::from_rgb(66, 69, 74);

pub(super) fn bar(s: &mut egui::Style) {
    egui::containers::menu::menu_style(s);
    s.spacing.item_spacing = vec2(1., 0.);
    s.spacing.button_padding = vec2(9., 1.);
    s.spacing.interact_size.y = 24.;
    s.visuals.override_text_color = None;
    s.visuals.widgets.inactive.fg_stroke.color = TEXT;
    s.visuals.widgets.noninteractive.fg_stroke.color = TEXT;
    for (w, bg) in [
        (&mut s.visuals.widgets.hovered, HOVER),
        (&mut s.visuals.widgets.active, Color32::from_gray(82)),
        (&mut s.visuals.widgets.open, HOVER),
    ] {
        w.weak_bg_fill = bg;
        w.bg_fill = bg;
        w.fg_stroke = Stroke::new(1.4_f32, Color32::WHITE);
        w.expansion = 0.;
        w.corner_radius = egui::CornerRadius::same(3);
    }
    for style in [egui::TextStyle::Button, egui::TextStyle::Body] {
        s.text_styles.insert(style, FontId::proportional(13.));
    }
}

pub(super) fn popup(s: &mut egui::Style) {
    bar(s);
    s.visuals.window_fill = PANEL_BG;
    s.visuals.window_stroke = Stroke::new(1_f32, Color32::from_rgb(74, 76, 80));
    s.visuals.menu_corner_radius = egui::CornerRadius::same(7);
    s.visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 5],
        blur: 16,
        spread: 1,
        color: Color32::from_black_alpha(110),
    };
    s.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, Color32::from_rgb(67, 69, 72));
    s.visuals.selection.bg_fill = crate::studio::SELECTED;
    s.visuals.selection.stroke = Stroke::new(1.5_f32, ACTIVE);
    s.visuals.weak_text_color = Some(MUTED);
    s.spacing.menu_margin = egui::Margin::same(4);
    s.spacing.item_spacing = vec2(8., 0.);
    s.spacing.interact_size = vec2(28., 25.);
    s.spacing.button_padding = vec2(18., 2.);
    s.visuals.widgets.inactive.bg_fill = Color32::TRANSPARENT;
    s.spacing.icon_width = 13.;
    s.spacing.icon_spacing = 5.;
}

pub(super) fn brand(ui: &mut Ui, menu_icon: &mut Option<TextureHandle>) {
    if ui.available_width() < 620. {
        ui.spacing_mut().button_padding.x = 4.;
        return;
    }
    let (r, _) = ui.allocate_exact_size(vec2(89., 24.), egui::Sense::hover());
    let p = ui.painter();
    let c = r.left_center() + vec2(12., 0.);
    let icon = menu_icon.get_or_insert_with(|| {
        let png = eframe::icon_data::from_png_bytes(include_bytes!(
            "../../../assets/icons/nefkon-menu.png"
        ))
        .expect("valid menu icon");
        ui.ctx().load_texture(
            "NefKon",
            egui::ColorImage::from_rgba_unmultiplied(
                [png.width as usize, png.height as usize],
                &png.rgba,
            ),
            egui::TextureOptions::LINEAR,
        )
    });
    p.image(
        icon.id(),
        Rect::from_center_size(c, Vec2::splat(18.)),
        Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
        Color32::WHITE,
    );
    p.text(
        c + vec2(14., 0.),
        Align2::LEFT_CENTER,
        "NefKon",
        FontId::proportional(14.),
        Color32::WHITE,
    );
    p.vline(
        r.right() - 6.,
        r.center().y - 7. ..=r.center().y + 7.,
        (1., Color32::from_gray(75)),
    );
}

fn caption(name: &str) -> &str {
    if let Some((caption, key)) = name.rsplit_once('(')
        && key.len() == 2
        && key.ends_with(')')
        && key.as_bytes()[0].is_ascii_uppercase()
    {
        return caption;
    }
    name
}

fn menu_body(ui: &mut Ui, modern: bool, body: &mut dyn FnMut(&mut Ui)) {
    super::motion::popup_entry(ui);
    if modern {
        let height = ui.ctx().content_rect().height();
        ui.set_min_width(220.);
        if height < 530. {
            ui.spacing_mut().interact_size.y = 21.;
            ui.spacing_mut().button_padding.y = 0.;
        }
        if height < 450. {
            ui.set_width(264.);
            egui::ScrollArea::vertical()
                .max_height((height - 48.).max(96.))
                .auto_shrink([false, true])
                .show(ui, body);
            return;
        }
    }
    body(ui);
}

/// A compact caption exposes the same live menus under a single root. The
/// nested categories must not overwrite the horizontal active-root group.
pub(super) fn compact_category(
    ui: &mut Ui,
    label: &str,
    modern: bool,
    reference: bool,
    body: &mut dyn FnMut(&mut Ui),
) -> egui::Response {
    let mut title = RichText::new(if modern { caption(label) } else { label });
    if reference {
        title = title.size(13.5);
    }
    let result = ui.menu_button(title, |ui| menu_body(ui, modern, body));
    result.response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    result.response
}

pub(super) fn root(
    ui: &mut Ui,
    label: &str,
    modern: bool,
    reference: bool,
    body: &mut dyn FnMut(&mut Ui),
) -> egui::Response {
    let mut title = RichText::new(if modern { caption(label) } else { label });
    if reference {
        title = title.size(13.5);
    }
    let result = ui.menu_button(title, |ui| menu_body(ui, modern, body));
    if modern {
        let response = &result.response;
        // Switch only between open roots, never pull focus from a context menu.
        let ctx = ui.ctx();
        let group = egui::Id::new("workbench-active-menu");
        let popup = egui::Popup::default_response_id(response);
        if result.inner.is_some() {
            ctx.data_mut(|d| d.insert_temp(group, popup));
        } else if response.enabled()
            && response.hovered()
            && !response.clicked()
            && ctx.input(|i| i.pointer.delta() != Vec2::ZERO && !i.pointer.any_down())
            && let Some(prev) = ctx.data(|d| d.get_temp::<egui::Id>(group))
            && prev != popup
            && egui::Popup::is_id_open(ctx, prev)
        {
            egui::Popup::open_id(ctx, popup);
            ctx.request_repaint();
        }
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
        });
        let state = super::components::control_motion(ui, response, result.inner.is_some());
        let amount = state.selected.max(state.focus);
        if amount > 0.001 {
            let r = response.rect;
            let half = (r.width() * 0.5 - 4.).max(0.) * amount;
            ui.painter().hline(
                r.center().x - half..=r.center().x + half,
                r.bottom() - 1.,
                (1.5, ACTIVE.gamma_multiply(amount)),
            );
        }
    }
    result.response
}

fn key_hint(label: &str) -> (&str, &str) {
    if let Some((name, keys)) = label.split_once("    ") {
        return (name, keys);
    }
    if let Some((name, keys)) = label.rsplit_once(' ')
        && (keys.starts_with("Ctrl+") || matches!(keys, "F" | "F2" | "F5"))
    {
        return (name, keys);
    }
    (caption(label), "")
}

pub(super) fn command(ui: &mut Ui, enabled: bool, label: &str) -> egui::Response {
    button(ui, enabled, label, None)
}

pub(super) fn button(
    ui: &mut Ui,
    enabled: bool,
    label: &str,
    selected: Option<bool>,
) -> egui::Response {
    let (name, keys) = key_hint(label);
    let mut button = egui::Button::new(name);
    if !keys.is_empty() {
        button = button.right_text(
            RichText::new(crate::platform::shortcut(keys).as_ref())
                .size(12.)
                .color(MUTED),
        );
    }
    if let Some(active) = selected {
        button = button.selected(active);
    }
    // Paint a backdrop beneath egui's actual Button instead of replacing its
    // interaction/accessibility path. Preserve the original padding/frame setting.
    let p = ui.painter().clone();
    let backdrop = p.add(egui::Shape::Noop);
    let framed = ui.visuals().button_frame;
    let response = ui.add_enabled(
        enabled,
        button
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE)
            .frame(framed),
    );
    let state = super::components::control_motion(ui, &response, selected.unwrap_or(false));
    let selected_fill = crate::motion::color(
        Color32::TRANSPARENT,
        ui.visuals().selection.bg_fill,
        state.selected,
    );
    let bg = state.background(selected_fill, HOVER, Color32::from_gray(46));
    p.set(backdrop, egui::Shape::rect_filled(response.rect, 3., bg));
    state.focus_ring(ui, response.rect, 3., ACTIVE);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            enabled && ui.is_enabled(),
            crate::platform::shortcut(label).as_ref(),
        )
    });
    response
}

pub(super) fn filename(ui: &Ui, path: &Path, dirty: bool) {
    let r = ui.available_rect_before_wrap().shrink2(vec2(14., 0.));
    let x = ui.ctx().content_rect().center().x;
    let p = ui.painter();
    let text = p.layout_no_wrap(name(path), FontId::proportional(12.5), MUTED);
    let half = text.size().x * 0.5 + 11.;
    if half * 2. > r.width() {
        return;
    }
    let c = egui::pos2(
        if x + half > r.right() || x - half < r.left() {
            r.center().x
        } else {
            x
        },
        r.center().y,
    );
    if dirty {
        p.circle_filled(c - vec2(half - 3., 0.), 2.5, ACTIVE);
    }
    p.galley(c - text.size() * 0.5, text, MUTED);
}

pub(super) fn tool(
    ui: &mut Ui,
    kind: CommandIcon,
    label: &str,
    enabled: bool,
    icons: bool,
) -> bool {
    let title = match kind {
        CommandIcon::Video => "视频信息",
        CommandIcon::PictureControl => "优化校准",
        CommandIcon::PixelShift => "像素合并",
        _ => label,
    };
    let w = if icons {
        35.
    } else {
        43. + 12. * title.chars().count() as f32
    };
    let (r, res) = ui.allocate_exact_size(
        vec2(w, 30.),
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    res.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    let p = ui.painter();
    let state = super::components::control_motion(ui, &res, false);
    let color = if !enabled {
        Color32::from_gray(122)
    } else {
        crate::motion::color(TEXT, Color32::WHITE, state.emphasis())
    };
    if state.emphasis() > 0.001 {
        p.rect_filled(
            r,
            3.,
            state.background(Color32::TRANSPARENT, HOVER, Color32::from_gray(32)),
        );
    }
    state.focus_ring(ui, r, 3., ACTIVE);
    let c = if icons {
        r.center()
    } else {
        r.left_center() + vec2(17., 0.)
    };
    let stroke = Stroke::new(1.4_f32, color);
    let line = |points: &[(f32, f32)]| {
        p.add(egui::Shape::line(
            points.iter().map(|&(x, y)| c + vec2(x, y)).collect(),
            stroke,
        ))
    };
    let frame = |x, y, w, h| {
        p.rect_stroke(
            Rect::from_min_size(c + vec2(x, y), vec2(w, h)),
            1.,
            stroke,
            egui::StrokeKind::Middle,
        )
    };
    match kind {
        CommandIcon::Import | CommandIcon::Export => {
            let d = if kind == CommandIcon::Import { 1. } else { -1. };
            line(&[(-7., 3.), (-7., 7.), (7., 7.), (7., 3.)]);
            line(&[(0., -7. * d - 1.), (0., 4. * d - 1.)]);
            line(&[(-4., -1.), (0., 4. * d - 1.), (4., -1.)]);
        }
        CommandIcon::External => {
            line(&[(-1., -5.), (-7., -5.), (-7., 7.), (5., 7.), (5., 1.)]);
            line(&[(-2., 2.), (7., -7.), (1., -7.)]);
            line(&[(7., -7.), (7., -1.)]);
        }
        CommandIcon::Slides | CommandIcon::Video => {
            frame(-7., -6., 14., 10.);
            p.add(egui::Shape::convex_polygon(
                vec![c + vec2(-1.8, -4.), c + vec2(3., -1.), c + vec2(-1.8, 2.)],
                color,
                Stroke::NONE,
            ));
            if kind == CommandIcon::Slides {
                line(&[(-5., 7.), (5., 7.)]);
            } else {
                p.circle_filled(c + vec2(6., 5.), 3., RAIL);
                p.circle_stroke(c + vec2(6., 5.), 3., stroke);
            }
        }
        CommandIcon::Print => {
            line(&[
                (-5., 4.),
                (-7., 4.),
                (-7., -3.),
                (7., -3.),
                (7., 4.),
                (5., 4.),
            ]);
            frame(-4., -7., 8., 4.);
            frame(-4., 1., 8., 6.);
        }
        CommandIcon::PixelShift => {
            frame(-3., -3., 10., 10.);
            line(&[(-3., 3.), (-7., 3.), (-7., -7.), (3., -7.), (3., -3.)]);
        }
        CommandIcon::PictureControl => {
            for (y, x) in [(-5., -3.), (0., 3.), (5., -1.)] {
                line(&[(-7., y), (7., y)]);
                p.circle_filled(c + vec2(x, y), 2., color);
            }
        }
    }
    if !icons {
        p.text(
            c + vec2(15., 0.),
            Align2::LEFT_CENTER,
            title,
            FontId::proportional(12.),
            color,
        );
    }
    let hint = match kind {
        CommandIcon::PixelShift => "像素变化合并尚不可用",
        CommandIcon::PictureControl => "尚不支持导入或导出原厂优化校准",
        CommandIcon::Import => "从文件夹导入照片",
        CommandIcon::Export => "导出    Ctrl+E",
        CommandIcon::Print => "打印    Ctrl+P",
        _ => label,
    };
    super::components::animated_tip(res, crate::platform::shortcut(hint).as_ref()).clicked()
        && enabled
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn moving_between_roots_switches_only_a_previously_open_menu() {
        let ctx = Context::default();
        let mut ids = [egui::Id::NULL; 2];
        let mut positions = [egui::Pos2::ZERO; 2];
        let mut draw = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::TopBottomPanel::top("test").show(ctx, |ui| {
                    egui::MenuBar::new().style(bar).ui(ui, |ui| {
                        for (i, label) in ["File(F)", "Edit(E)"].iter().enumerate() {
                            let resp = root(ui, label, true, false, &mut |ui| {
                                ui.label("Item");
                            });
                            ids[i] = egui::Popup::default_response_id(&resp);
                            positions[i] = resp.rect.center();
                        }
                    });
                });
            });
            (ids, positions)
        };
        let (menus, points) = draw(vec![]);
        draw(vec![egui::Event::PointerMoved(points[0])]);
        assert!(!egui::Popup::is_any_open(&ctx));
        egui::Popup::open_id(&ctx, menus[0]);
        draw(vec![]);
        draw(vec![egui::Event::PointerMoved(points[1])]);
        draw(vec![]);
        assert!(egui::Popup::is_id_open(&ctx, menus[1]));
        draw(vec![egui::Event::PointerMoved(points[0])]);
        draw(vec![]);
        assert!(egui::Popup::is_id_open(&ctx, menus[0]));
        let other = egui::Id::new("unrelated-popup");
        egui::Popup::open_id(&ctx, other);
        draw(vec![egui::Event::PointerMoved(points[1])]);
        assert!(!egui::Popup::is_id_open(&ctx, menus[1]));
    }

    #[test]
    fn split_only_actual_menu_accelerators() {
        assert_eq!(key_hint("上一页    Page Up"), ("上一页", "Page Up"));
        assert_eq!(key_hint("旋转 180°"), ("旋转 180°", ""));
        assert_eq!(key_hint("保存调整    Ctrl+S"), ("保存调整", "Ctrl+S"));
        assert_eq!(key_hint("重命名照片 F2"), ("重命名照片", "F2"));
        assert_eq!(key_hint("RAW 和 JPEG 对"), ("RAW 和 JPEG 对", ""));
        assert_eq!(caption("文件(F)"), "文件");
    }
}

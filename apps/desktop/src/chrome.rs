//! Vector controls for the reference workspace. Dimensions are logical points.
use super::{PANEL, ViewMode};
use eframe::egui::{self, Color32, Pos2, Rect, Response, Stroke, Ui, Vec2, vec2};
use nefkon_core::catalog::Edits;

pub fn hit(ui: &mut Ui, label: &str, size: Vec2, active: bool) -> Response {
    let (r, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), active, label)
    });
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(r, 2., Color32::from_gray(72));
    }
    response.on_hover_text(label)
}

pub fn mode_button(ui: &mut Ui, mode: ViewMode, active: bool) -> bool {
    let r = hit(ui, mode.name(), vec2(32.5, 38.), active);
    let p = ui.painter();
    let c = if active {
        ui.visuals().selection.stroke.color
    } else {
        Color32::from_gray(200)
    };
    let at = |x, y| r.rect.center() + vec2(x, y);
    let block = |x, y, w, h| {
        p.rect_filled(Rect::from_min_size(at(x, y), vec2(w, h)), 0., c);
    };
    match mode {
        ViewMode::Grid => {
            for y in [-7.5, -2., 3.5] {
                for x in [-7.5, -2., 3.5] {
                    block(x, y, 4., 4.);
                }
            }
        }
        ViewMode::List => {
            for y in [-7.5, -2., 3.5] {
                block(-8.5, y, 4., 4.);
                block(-3., y + 1., 11.5, 2.);
            }
        }
        ViewMode::Single => block(-8.5, -6.5, 17., 13.),
        ViewMode::Two | ViewMode::BeforeAfter => {
            block(-8.5, -7.5, 7.5, 15.);
            block(1., -7.5, 7.5, 15.);
            if mode == ViewMode::Two {
                p.text(
                    at(4.75, 0.),
                    egui::Align2::CENTER_CENTER,
                    "2",
                    egui::FontId::proportional(11.),
                    PANEL,
                );
            } else {
                p.line_segment([at(3., 5.), at(8., -6.)], (2., PANEL));
                p.line_segment([at(4., 0.), at(7., 1.)], (1., PANEL));
            }
        }
        ViewMode::Four => {
            for x in [-8.5, 0.75] {
                for y in [-7.5, 0.75] {
                    block(x, y, 7.75, 6.75);
                }
            }
            p.text(
                at(4.5, 4.),
                egui::Align2::CENTER_CENTER,
                "4",
                egui::FontId::proportional(9.),
                PANEL,
            );
        }
    }
    if active {
        block(-13.5, 17.5, 27., 1.7);
    }
    r.clicked()
}

pub fn triangle(p: &egui::Painter, center: Pos2, down: bool, reverse: bool, c: Color32) {
    let d = if reverse { -1. } else { 1. };
    let points = if down {
        [vec2(-4., -3. * d), vec2(4., -3. * d), vec2(0., 4. * d)]
    } else {
        [vec2(-3. * d, -4.), vec2(-3. * d, 4.), vec2(3. * d, 0.)]
    };
    p.add(egui::Shape::convex_polygon(
        points.map(|v| center + v).to_vec(),
        c,
        Stroke::NONE,
    ));
}

pub fn heading(ui: &mut Ui, label: &str, open: &mut bool, height: f32) {
    let response = hit(ui, label, vec2(ui.available_width(), height), *open);
    let r = response.rect;
    if super::components::studio(ui.ctx()) {
        let c = r.left_center() + vec2(7., 0.);
        let pts = if *open {
            [vec2(-3.5, -1.75), vec2(0., 1.75), vec2(3.5, -1.75)]
        } else {
            [vec2(-1.75, -3.5), vec2(1.75, 0.), vec2(-1.75, 3.5)]
        };
        ui.painter().add(egui::Shape::line(
            pts.map(|p| c + p).to_vec(),
            (1.4, Color32::LIGHT_GRAY),
        ));
    } else {
        triangle(
            ui.painter(),
            r.left_center() + vec2(7., 0.),
            *open,
            false,
            Color32::from_gray(160),
        );
    }
    ui.painter().text(
        r.left_center() + vec2(19., 0.),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(12.),
        Color32::from_gray(205),
    );
    if response.clicked() {
        *open = !*open;
    }
}

pub fn zoom(ui: &mut Ui, plus: bool) -> bool {
    let r = hit(
        ui,
        if plus { "放大" } else { "缩小" },
        vec2(27., 23.),
        false,
    );
    let p = ui.painter();
    let color = Color32::from_gray(194);
    p.rect_filled(
        r.rect,
        2.,
        Color32::from_gray(if r.hovered() { 107 } else { 83 }),
    );
    let c = r.rect.center() - vec2(1.5, 1.3);
    p.circle_stroke(c, 5.9, (1., color));
    p.line_segment([c + vec2(4., 4.), c + vec2(9., 9.)], (1.3, color));
    p.line_segment([c - vec2(3., 0.), c + vec2(3., 0.)], (1., color));
    if plus {
        p.line_segment([c - vec2(0., 3.), c + vec2(0., 3.)], (1., color));
    }
    r.clicked()
}
pub fn expand(ui: &mut Ui, label: &str, fit: bool) -> bool {
    let r = hit(ui, label, vec2(if fit { 42. } else { 30. }, 23.), false);
    let p = ui.painter();
    let c = Color32::from_gray(195);
    let center = if fit {
        p.rect_filled(
            r.rect,
            2.,
            Color32::from_gray(if r.hovered() { 107 } else { 83 }),
        );
        let m = r.rect.center() - vec2(6., 0.);
        p.rect_stroke(
            Rect::from_center_size(m, vec2(20., 15.)),
            0.,
            (1., c),
            egui::StrokeKind::Inside,
        );
        p.add(egui::Shape::line(
            vec![m + vec2(13., -1.), m + vec2(16., 2.), m + vec2(19., -1.)],
            (1., c),
        ));
        m
    } else {
        r.rect.center()
    };
    for x in [-1., 1.] {
        for y in [-1., 1.] {
            let d = vec2(x, y);
            let outer = center + d * if fit { 5. } else { 7. };
            let tip = if fit { center + d * 1.6 } else { outer };
            let step = if fit { 2.5 } else { -3. };
            p.line_segment([outer, center + d * 1.6], (1., c));
            p.add(egui::Shape::convex_polygon(
                vec![tip, tip + vec2(x * step, 0.), tip + vec2(0., y * step)],
                c,
                Stroke::NONE,
            ));
        }
    }
    r.clicked()
}

pub fn filter(ui: &Ui, r: &Response, active: bool) {
    let c = if active {
        ui.visuals().selection.stroke.color
    } else {
        Color32::from_gray(194)
    };
    let m = r.rect.center();
    let at = |x, y| m + vec2(x, y);
    ui.painter().add(egui::Shape::convex_polygon(
        vec![at(-8., -8.), at(8., -8.), at(1.5, 0.), at(-1.5, 0.)],
        c,
        Stroke::NONE,
    ));
    ui.painter().add(egui::Shape::convex_polygon(
        vec![at(-5.5, -6.5), at(5.5, -6.5), at(2.5, -3.), at(-2.5, -3.)],
        PANEL,
        Stroke::NONE,
    ));
    ui.painter().add(egui::Shape::convex_polygon(
        vec![at(-1.5, -1.), at(1.5, -1.), at(1.5, 6.), at(-1.5, 9.)],
        c,
        Stroke::NONE,
    ));
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "筛选与排序"));
}

pub fn film(ui: &mut Ui, on: bool) -> bool {
    let r = hit(ui, "胶片", vec2(25., 28.), on);
    let c = if on {
        ui.visuals().selection.stroke.color
    } else {
        Color32::from_gray(194)
    };
    let p = ui.painter();
    let at = |x, y| r.rect.center() + vec2(x, y);
    for y in [-8., -2., 4.] {
        p.rect_filled(Rect::from_min_size(at(-8., y), vec2(4., 4.)), 0., c);
    }
    p.line_segment([at(-2., -8.), at(-2., 8.)], (1., c));
    p.rect_stroke(
        Rect::from_min_size(at(0., -4.), vec2(9., 8.)),
        0.,
        (1., c),
        egui::StrokeKind::Inside,
    );
    r.clicked()
}
use super::review::{self, Change};
pub fn review(ui: &mut Ui, edit: Edits, rgb: Option<[u8; 3]>) -> Option<Change> {
    let mut action = None;
    let desk = super::components::studio(ui.ctx());
    let show_rgb = !desk || ui.ctx().content_rect().width() > 1400. && ui.available_width() > 420.;
    egui::Frame::new()
        .fill(if desk {
            Color32::TRANSPARENT
        } else {
            Color32::from_gray(25)
        })
        .inner_margin(3)
        .corner_radius(3.)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            let c = Color32::from_gray(99);
            action = review::controls(ui, edit, false);
            let lock = hit(ui, "切换照片保护", vec2(19., 21.), edit.protected);
            let p = ui.painter();
            let m = lock.rect.center();
            let color = if edit.protected {
                ui.visuals().selection.stroke.color
            } else {
                c
            };
            p.rect_stroke(
                Rect::from_center_size(m, Vec2::splat(16.)),
                0.,
                (1., color),
                egui::StrokeKind::Inside,
            );
            p.rect_filled(Rect::from_center_size(m, Vec2::splat(13.)), 0., color);
            p.circle_stroke(m - vec2(3., 0.), 2., (1., PANEL));
            p.line_segment([m - vec2(1., 0.), m + vec2(5., 0.)], (1., PANEL));
            p.line_segment([m + vec2(4., 0.), m + vec2(4., 3.)], (1., PANEL));
            if lock.clicked() {
                action = Some(Change::Protect(!edit.protected));
            }
            if !show_rgb {
                return;
            }
            ui.separator();
            let (r, response) = ui.allocate_exact_size(vec2(117., 21.), egui::Sense::hover());
            let text = rgb.map_or("R:    G:    B:".to_string(), |[r, g, b]| {
                format!("R:{r:3} G:{g:3} B:{b:3}")
            });
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &text));
            ui.painter().text(
                r.left_center() + vec2(2., 0.),
                egui::Align2::LEFT_CENTER,
                text,
                egui::FontId::monospace(10.),
                if rgb.is_some() {
                    Color32::LIGHT_GRAY
                } else {
                    c
                },
            );
        });
    action
}

pub fn arrow(ui: &mut Ui, label: &str, previous: bool, enabled: bool) -> bool {
    ui.add_enabled_ui(enabled, |ui| {
        let r = hit(ui, label, vec2(27., 22.), false);
        let p = ui.painter();
        if !super::components::studio(ui.ctx()) {
            p.rect_filled(
                r.rect,
                2.,
                Color32::from_gray(if r.hovered() { 92 } else { 67 }),
            );
        }
        let d = if previous { -1. } else { 1. };
        let m = r.rect.center();
        p.add(egui::Shape::line(
            vec![
                m + vec2(-2. * d, -4.),
                m + vec2(2. * d, 0.),
                m + vec2(-2. * d, 4.),
            ],
            (1.1, Color32::LIGHT_GRAY),
        ));
        r.clicked()
    })
    .inner
}

pub fn format_badge(p: &egui::Painter, start: Pos2, text: &str) {
    let tint = Color32::from_gray(174);
    let width = (text.len() as f32 * 5.8 + 7.).max(27.);
    let rect = Rect::from_min_size(start, vec2(width, 14.));
    p.rect_stroke(
        rect,
        1.,
        (1., Color32::from_gray(114)),
        egui::StrokeKind::Inside,
    );
    p.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(9.5),
        tint,
    );
}

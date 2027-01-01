//! Native Flexible Color controls. All views share the same recipe arrays.
use eframe::egui;
use nefkon_core::{
    catalog::Edits,
    flexible_color::{GRADE_LABELS, MIX_LABELS, TONE_LABELS},
};

fn group<const N: usize>(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut Option<[i16; N]>,
    default: Option<[i16; N]>,
) {
    ui.horizontal(|ui| {
        let mut enabled = value.is_some();
        if ui
            .add_enabled(
                enabled || default.is_some(),
                egui::Checkbox::new(&mut enabled, label),
            )
            .changed()
        {
            *value = if enabled { default } else { None };
        }
        if enabled && ui.small_button("恢复预设").clicked() {
            *value = None;
        }
    });
}
fn slider(ui: &mut egui::Ui, label: &str, value: &mut i16, lo: i16, hi: i16) {
    let r = ui.add(egui::Slider::new(value, lo..=hi).text(label).integer());
    super::focus_ring(ui, &r);
}
fn selection(ui: &mut egui::Ui, id: &str, names: &[&str], default: usize) -> usize {
    let key = ui.make_persistent_id(id);
    let mut selected = ui
        .data_mut(|d| d.get_temp::<usize>(key).unwrap_or(default))
        .min(names.len() - 1);
    ui.horizontal_wrapped(|ui| {
        for (i, label) in names.iter().enumerate() {
            ui.selectable_value(&mut selected, i, *label);
        }
    });
    ui.data_mut(|d| d.insert_temp(key, selected));
    selected
}
// The native SDK owns the actual color transform. These visual controls only
// select or edit its existing integer recipe fields, never substitute RGB math.
fn lightroom_style(ui: &egui::Ui) -> bool {
    ui.ctx()
        .data(|d| d.get_temp::<bool>(egui::Id::new("lr-adjustment-style")))
        .unwrap_or(false)
}

const MIX_SWATCHES: [egui::Color32; 8] = [
    egui::Color32::from_rgb(226, 64, 67),
    egui::Color32::from_rgb(240, 142, 55),
    egui::Color32::from_rgb(232, 207, 64),
    egui::Color32::from_rgb(81, 184, 91),
    egui::Color32::from_rgb(58, 194, 195),
    egui::Color32::from_rgb(75, 133, 235),
    egui::Color32::from_rgb(152, 92, 221),
    egui::Color32::from_rgb(222, 82, 167),
];

fn mix_selection(ui: &mut egui::Ui) -> usize {
    let key = ui.make_persistent_id("mix-band");
    let mut selected = ui.data(|d| d.get_temp::<usize>(key).unwrap_or(0)).min(7);
    // The text below each swatch is retained for accessibility and color vision.
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 3.;
        ui.horizontal_wrapped(|ui| {
            for (i, (&label, &color)) in MIX_LABELS.iter().zip(&MIX_SWATCHES).enumerate() {
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(28., 38.), egui::Sense::click());
                let active = selected == i;
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::Button,
                        ui.is_enabled(),
                        active,
                        format!("颜色混合器 {label}"),
                    )
                });
                if response.clicked() {
                    selected = i;
                }
                let painter = ui.painter();
                let round = egui::pos2(rect.center().x, rect.top() + 11.);
                if active || response.hovered() {
                    painter.rect_filled(rect, 5., ui.visuals().widgets.hovered.weak_bg_fill);
                }
                painter.circle_filled(round, 8., color);
                if active {
                    painter.circle_stroke(
                        round,
                        10.,
                        egui::Stroke::new(1.5_f32, ui.visuals().strong_text_color()),
                    );
                }
                painter.text(
                    egui::pos2(rect.center().x, rect.bottom() - 10.),
                    egui::Align2::CENTER_CENTER,
                    label,
                    egui::TextStyle::Small.resolve(ui.style()),
                    if active {
                        ui.visuals().strong_text_color()
                    } else {
                        ui.visuals().text_color()
                    },
                );
                super::focus_ring(ui, &response);
                response.on_hover_text(format!("调整{label}色的色相、色度、亮度"));
            }
        });
    });
    ui.data_mut(|d| d.insert_temp(key, selected));
    selected
}

// The SDK hue is stored in integer degrees. Red is at the right, and the
// screen y-axis is negated to display the conventional counterclockwise HSV wheel.
fn grade_point(offset: egui::Vec2, radius: f32, previous_hue: i16) -> Option<[i16; 2]> {
    if !radius.is_finite() || radius <= 0. || !offset.x.is_finite() || !offset.y.is_finite() {
        return None;
    }
    let chroma = ((offset.length() / radius).clamp(0., 1.) * 100.).round() as i16;
    let hue = if chroma == 0 {
        previous_hue.clamp(0, 359)
    } else {
        ((-offset.y).atan2(offset.x).to_degrees().round() as i16).rem_euclid(360)
    };
    Some([hue, chroma])
}

fn grade_offset(hue: i16, chroma: i16, radius: f32) -> egui::Vec2 {
    let angle = f32::from(hue.clamp(0, 359)).to_radians();
    egui::vec2(angle.cos(), -angle.sin()) * (f32::from(chroma.clamp(0, 100)) / 100. * radius)
}

fn apply_grade_point(values: &mut [i16], offset: egui::Vec2, radius: f32) {
    if let Some([hue, chroma]) = grade_point(offset, radius, values[0]) {
        values[0] = hue;
        values[1] = chroma;
    }
}

fn grading_wheel(ui: &mut egui::Ui, label: &str, values: &mut [i16], size: f32) {
    let (rect, mut response) =
        ui.allocate_exact_size(egui::Vec2::splat(size), egui::Sense::click_and_drag());
    let radius = (size * 0.5 - 5.).max(1.);
    let center = rect.center();
    let before = [values[0], values[1]];
    if ui.is_enabled() {
        if (response.is_pointer_button_down_on() || response.clicked() || response.dragged())
            && let Some(pointer) = response.interact_pointer_pos()
        {
            apply_grade_point(values, pointer - center, radius);
        }
        if response.has_focus() {
            let (hue, chroma) = ui.input_mut(|i| {
                let hue = (i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight) as i16)
                    - (i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft) as i16);
                let chroma = (i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) as i16)
                    - (i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) as i16);
                (hue, chroma)
            });
            if hue != 0 {
                values[0] = (values[0] + hue).rem_euclid(360);
            }
            if chroma != 0 {
                values[1] = (values[1] + chroma).clamp(0, 100);
            }
        }
    }
    if before != [values[0], values[1]] {
        response.mark_changed();
    }
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Slider,
            ui.is_enabled(),
            format!(
                "{label}色相 {}°，色度 {}%，左右调色相，上下调色度",
                values[0], values[1]
            ),
        )
    });
    let painter = ui.painter();
    let mut wheel = egui::Mesh::default();
    wheel.colored_vertex(center, egui::Color32::from_gray(196));
    const SEGMENTS: u32 = 60;
    for i in 0..=SEGMENTS {
        let hue = i as f32 / SEGMENTS as f32;
        let angle = hue * std::f32::consts::TAU;
        let pos = center + egui::vec2(angle.cos(), -angle.sin()) * radius;
        wheel.colored_vertex(pos, egui::ecolor::Hsva::new(hue, 0.92, 0.85, 1.).into());
        if i > 0 {
            wheel.add_triangle(0, i, i + 1);
        }
    }
    painter.add(egui::Shape::mesh(wheel));
    painter.circle_stroke(
        center,
        radius,
        egui::Stroke::new(1.0_f32, ui.visuals().widgets.inactive.bg_stroke.color),
    );
    let marker = center + grade_offset(values[0], values[1], radius);
    painter.circle_stroke(marker, 5., egui::Stroke::new(2.0_f32, egui::Color32::BLACK));
    painter.circle_stroke(marker, 5., egui::Stroke::new(1.0_f32, egui::Color32::WHITE));
    super::focus_ring(ui, &response);
    response.on_hover_text("拖动选择色相与色度；亮度保持独立，可在下方滑块精调。");
}

fn triplet(ui: &mut egui::Ui, values: &mut [i16], grading: bool) {
    slider(
        ui,
        "色相",
        &mut values[0],
        if grading { 0 } else { -100 },
        if grading { 359 } else { 100 },
    );
    slider(
        ui,
        "色度",
        &mut values[1],
        if grading { 0 } else { -100 },
        100,
    );
    slider(ui, "亮度", &mut values[2], -100, 100);
}
pub(super) fn controls(
    ui: &mut egui::Ui,
    edit: &mut Edits,
    cap: Option<&nefkon_core::native_capabilities::Capabilities>,
    specific: Option<usize>,
) {
    let search = crate::components::filtering(ui.ctx());
    if specific.is_none_or(|v| v == 0) {
        egui::CollapsingHeader::new("灵活颜色 · 色调")
            .id_salt(("native-flex-tone", search))
            .default_open(search)
            .open(search.then_some(true))
            .show(ui, |ui| {
                group(
                    ui,
                    "启用灵活色调",
                    &mut edit.native_flex_tone,
                    cap.and_then(|c| c.flex_tone),
                );
                if let Some(v) = edit
                    .native_flex_tone
                    .as_mut()
                    .filter(|_| cap.is_some_and(|c| c.flex_tone.is_some()))
                {
                    for (label, x) in TONE_LABELS.iter().zip(v.iter_mut()) {
                        slider(ui, label, x, -100, 100);
                    }
                }
            });
    }
    if specific.is_none_or(|v| v == 1) {
        egui::CollapsingHeader::new("灵活颜色 · 颜色混合器")
            .id_salt(("native-flex-mix", search))
            .default_open(search)
            .open(search.then_some(true))
            .show(ui, |ui| {
                group(
                    ui,
                    "启用八色混合器",
                    &mut edit.native_flex_mixer,
                    cap.and_then(|c| c.flex_mixer),
                );
                if let Some(v) = edit
                    .native_flex_mixer
                    .as_mut()
                    .filter(|_| cap.is_some_and(|c| c.flex_mixer.is_some()))
                {
                    let selected = if lightroom_style(ui) {
                        mix_selection(ui)
                    } else {
                        selection(ui, "mix-band", &MIX_LABELS, 0)
                    };
                    ui.push_id(("mix", selected), |ui| {
                        triplet(ui, &mut v[selected * 3..selected * 3 + 3], false)
                    });
                }
            });
    }
    if specific.is_none_or(|v| v == 2) {
        egui::CollapsingHeader::new("灵活颜色 · 颜色分级")
            .id_salt(("native-flex-grade", search))
            .default_open(search)
            .open(search.then_some(true))
            .show(ui, |ui| {
                group(
                    ui,
                    "启用三向分级",
                    &mut edit.native_flex_grading,
                    cap.and_then(|c| c.flex_grading),
                );
                if let Some(v) = edit
                    .native_flex_grading
                    .as_mut()
                    .filter(|_| cap.is_some_and(|c| c.flex_grading.is_some()))
                {
                    let selected =
                        selection(ui, "grade-view", &["阴影", "中间色调", "亮部", "三向"], 1);
                    let lr = lightroom_style(ui);
                    if selected == 3 {
                        if lr {
                            let size = ((ui.available_width() - 18.) / 3.).clamp(48., 82.);
                            ui.horizontal_wrapped(|ui| {
                                for (i, label) in GRADE_LABELS.iter().enumerate() {
                                    ui.push_id(("grade-wheel", i), |ui| {
                                        ui.vertical(|ui| {
                                            ui.label(*label);
                                            grading_wheel(
                                                ui,
                                                label,
                                                &mut v[i * 3..i * 3 + 3],
                                                size,
                                            );
                                        });
                                    });
                                }
                            });
                        }
                        for (i, label) in GRADE_LABELS.iter().enumerate() {
                            ui.push_id(("grade", i), |ui| {
                                ui.label(*label);
                                triplet(ui, &mut v[i * 3..i * 3 + 3], true);
                            });
                        }
                    } else {
                        ui.push_id(("grade", selected), |ui| {
                            let values = &mut v[selected * 3..selected * 3 + 3];
                            if lr {
                                let size = ui.available_width().clamp(64., 138.);
                                grading_wheel(ui, GRADE_LABELS[selected], values, size);
                            }
                            triplet(ui, values, true);
                        });
                    }
                }
                ui.separator();
                group(
                    ui,
                    "启用共享混合与平衡",
                    &mut edit.native_flex_shared,
                    cap.and_then(|c| c.flex_shared),
                );
                if let Some(shared) = edit
                    .native_flex_shared
                    .as_mut()
                    .filter(|_| cap.is_some_and(|c| c.flex_shared.is_some()))
                {
                    slider(ui, "混合", &mut shared[0], 0, 100);
                    slider(ui, "平衡", &mut shared[1], -100, 100);
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grade_coordinates_cover_sdk_range_and_preserve_center_hue() {
        let r = 100.;
        assert_eq!(grade_point(egui::vec2(r, 0.), r, 90), Some([0, 100]));
        assert_eq!(grade_point(egui::vec2(0., -50.), r, 0), Some([90, 50]));
        assert_eq!(grade_point(egui::vec2(-r, 0.), r, 0), Some([180, 100]));
        assert_eq!(grade_point(egui::vec2(0., r * 2.), r, 0), Some([270, 100]));
        assert_eq!(grade_point(egui::Vec2::ZERO, r, 359), Some([359, 0]));
        assert!(grade_point(egui::vec2(f32::NAN, 0.), r, 0).is_none());
        assert!(grade_point(egui::Vec2::ZERO, 0., 0).is_none());
        for hue in 0..=359 {
            for chroma in [1, 25, 50, 100] {
                assert_eq!(
                    grade_point(grade_offset(hue, chroma, r), r, 0),
                    Some([hue, chroma])
                );
            }
        }
    }

    #[test]
    fn grading_wheel_updates_only_the_selected_hue_and_chroma() {
        let mut values = [15, 20, -70, 55, 30, -7, 100, 40, 80];
        apply_grade_point(&mut values[3..6], egui::vec2(0., -40.), 80.);
        assert_eq!(values, [15, 20, -70, 90, 50, -7, 100, 40, 80]);
        apply_grade_point(&mut values[3..6], egui::Vec2::ZERO, 80.);
        assert_eq!(values, [15, 20, -70, 90, 0, -7, 100, 40, 80]);
    }
}

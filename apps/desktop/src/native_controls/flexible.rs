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
                    let selected = selection(ui, "mix-band", &MIX_LABELS, 0);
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
                    if selected == 3 {
                        for (i, label) in GRADE_LABELS.iter().enumerate() {
                            ui.push_id(("grade", i), |ui| {
                                ui.label(*label);
                                triplet(ui, &mut v[i * 3..i * 3 + 3], true);
                            });
                        }
                    } else {
                        ui.push_id(("grade", selected), |ui| {
                            triplet(ui, &mut v[selected * 3..selected * 3 + 3], true)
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

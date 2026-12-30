//! Explicit native controls are separate from independent look/tonal sliders.
use eframe::egui;
use nefkon_core::{
    catalog::Edits,
    native_raw::{ADL, PICTURE, WB},
};

fn combo(ui: &mut egui::Ui, id: &str, label: &str, value: &mut u8, names: &[&str]) -> bool {
    let prior = *value;
    let selected = names.get(*value as usize).copied().unwrap_or(names[0]);
    // A compact expandable row is keyboard/accessibility friendly without
    // opening a focus-sensitive transient popup. Choices stay visible only
    // while expanded, and the current selection is always in the header.
    egui::CollapsingHeader::new(format!("{label} · {selected}"))
        .id_salt(id)
        .default_open(false)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (i, name) in names.iter().enumerate() {
                    ui.selectable_value(value, i as u8, *name);
                }
            });
        });
    *value != prior
}
pub(super) fn controls(ui: &mut egui::Ui, edit: &mut Edits, available: bool) {
    egui::CollapsingHeader::new("原厂 RAW 调整")
        .default_open(available)
        .show(ui, |ui| {
            if !available {
                ui.weak("外部引擎不可用 · Rust 近似");
            }
            let enabled = !edit.bypass;
            ui.add_enabled_ui(enabled, |ui| {
                let names = WB.map(|x| x.0);
                if combo(ui, "native-wb", "原厂白平衡", &mut edit.native_wb, &names) {
                    edit.native_kelvin = 0;
                    edit.wb_preset = 0;
                    edit.wb_kelvin = 0;
                    edit.warmth = 0.;
                    edit.tint = 0.;
                    edit.disabled_groups &= !2;
                }
                if edit.native_wb != 0 {
                    let mut explicit = edit.native_kelvin != 0;
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut explicit, "指定色温").changed() {
                            edit.native_kelvin = if explicit {
                                WB[edit.native_wb as usize]
                                    .2
                                    .max(2500)
                                    .max(if edit.native_wb == 1 { 5500 } else { 0 })
                            } else {
                                0
                            };
                        }
                        if explicit {
                            let r = ui.add(
                                egui::DragValue::new(&mut edit.native_kelvin)
                                    .range(2500..=10000)
                                    .speed(10.)
                                    .suffix(" K"),
                            );
                            r.widget_info(|| {
                                egui::WidgetInfo::slider(
                                    ui.is_enabled(),
                                    f64::from(edit.native_kelvin),
                                    "原厂色温 K",
                                )
                            });
                        }
                    });
                }
                let names = PICTURE.map(|x| x.0);
                if combo(
                    ui,
                    "native-picture",
                    "原厂优化校准",
                    &mut edit.native_picture,
                    &names,
                ) {
                    edit.style = 0;
                    edit.disabled_groups &= !1;
                }
                let names = ADL.map(|x| x.0);
                if combo(
                    ui,
                    "native-adl",
                    "原厂动态 D-Lighting",
                    &mut edit.native_adl,
                    &names,
                ) {
                    edit.dynamic_tone = 0.;
                }
            });
        });
}

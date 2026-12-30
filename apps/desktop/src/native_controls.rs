//! Explicit native controls are separate from independent look/tonal sliders.
use eframe::egui;
mod detail;
mod flexible;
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
fn optional(ui: &mut egui::Ui, label: &str, v: &mut Option<f32>, lo: f32, hi: f32, step: f64) {
    ui.horizontal(|ui| {
        let mut active = v.is_some();
        if ui.checkbox(&mut active, label).changed() {
            *v = if active { Some(0.) } else { None };
        }
        if let Some(x) = v {
            let response = ui.add(
                egui::DragValue::new(x)
                    .range(lo..=hi)
                    .speed(step)
                    .fixed_decimals(2),
            );
            if response.changed() {
                *x = ((*x - lo) / step as f32).round() * step as f32 + lo;
            }
        }
    });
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
                    edit.native_tint = None;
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
                if edit.native_wb != 0 {
                    optional(ui, "原厂色调", &mut edit.native_tint, -12., 12., 0.01);
                    if edit.native_tint.is_some() {
                        edit.tint = 0.;
                    }
                }
                combo(
                    ui,
                    "native-process",
                    "原厂处理系统",
                    &mut edit.native_process,
                    &["拍摄时设定", "最新系统", "相机兼容"],
                );
                let names = PICTURE.map(|x| x.0);
                if combo(
                    ui,
                    "native-picture",
                    "原厂优化校准",
                    &mut edit.native_picture,
                    &names,
                ) {
                    edit.style = 0;
                    edit.native_pc_contrast = None;
                    edit.native_pc_saturation = None;
                    edit.native_pc_brightness = None;
                    edit.native_pc_hue = None;
                    edit.native_pc_sharpness = None;
                    edit.native_pc_clarity = None;
                    edit.native_pc_mid_sharp = None;
                    nefkon_core::flexible_color::clear(edit);
                    if edit.native_picture == 12 {
                        edit.native_process = 1;
                    }
                    edit.disabled_groups &= !1;
                }
                if edit.native_picture != 12 {
                    egui::CollapsingHeader::new("原厂优化校准高级参数")
                        .id_salt("native-pc-advanced")
                        .show(ui, |ui| {
                            ui.weak("未勾选沿用当前原厂值；实际范围受机型和模式影响");
                            optional(ui, "对比度", &mut edit.native_pc_contrast, -3.0, 3.0, 0.25);
                            optional(
                                ui,
                                "饱和度",
                                &mut edit.native_pc_saturation,
                                -3.0,
                                3.0,
                                0.25,
                            );
                            optional(ui, "亮度", &mut edit.native_pc_brightness, -1.5, 1.5, 0.25);
                            optional(ui, "色相", &mut edit.native_pc_hue, -3.0, 3.0, 0.25);
                            optional(ui, "锐化", &mut edit.native_pc_sharpness, -3.0, 9.0, 0.25);
                            optional(ui, "清晰度", &mut edit.native_pc_clarity, -5.0, 5.0, 0.25);
                            optional(
                                ui,
                                "中间锐化",
                                &mut edit.native_pc_mid_sharp,
                                -5.0,
                                5.0,
                                0.25,
                            );
                        });
                }
                if edit.native_picture == 12 {
                    flexible::controls(ui, edit);
                }
                detail::controls(ui, edit);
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

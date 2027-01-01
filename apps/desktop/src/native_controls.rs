//! Native controls grouped by adjustment phase. Independent values are never
//! shown as the camera's readbacks. A missing capability never seeds a value.
use eframe::egui;
use nefkon_core::{
    catalog::Edits,
    native_capabilities::Numeric,
    native_raw::{ADL, PICTURE, WB},
};
mod detail;
mod flexible;
mod reader;
pub(super) use reader::{Reader, View};

fn combo_allowed(
    ui: &mut egui::Ui,
    id: &str,
    label: &str,
    value: &mut u8,
    names: &[&str],
    allowed: impl Fn(u8) -> bool,
) -> bool {
    let prior = *value;
    let selected = names.get(*value as usize).copied().unwrap_or(names[0]);
    let search = crate::components::filtering(ui.ctx());
    egui::CollapsingHeader::new(format!("{label} · {selected}"))
        .id_salt((id, search))
        .default_open(search)
        .open(search.then_some(true))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (i, name) in names.iter().enumerate() {
                    ui.add_enabled_ui(allowed(i as u8) || i == 0, |ui| {
                        ui.selectable_value(value, i as u8, *name);
                    });
                }
            });
        });
    *value != prior
}
fn combo(ui: &mut egui::Ui, id: &str, label: &str, value: &mut u8, names: &[&str]) -> bool {
    combo_allowed(ui, id, label, value, names, |_| true)
}
fn focus_ring(ui: &egui::Ui, response: &egui::Response) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(1.),
            3.,
            egui::Stroke::new(1.5_f32, crate::ACCENT),
            egui::StrokeKind::Outside,
        );
    }
}
pub(super) fn flex_specific(ctx: &egui::Context) -> Option<usize> {
    let q = crate::components::query(ctx).to_lowercase();
    if q.contains("颜色混合") || q.contains("八色混合") || q.contains("mixer") {
        Some(1)
    } else if q.contains("颜色分级") || q.contains("三向分级") || q.contains("grading") {
        Some(2)
    } else if q.contains("灵活色调") || q.contains("flex tone") {
        Some(0)
    } else {
        None
    }
}
fn optional(ui: &mut egui::Ui, label: &str, value: &mut Option<f32>, range: Option<Numeric>) {
    ui.horizontal(|ui| {
        let mut enabled = value.is_some();
        if ui
            .add_enabled(
                enabled || range.is_some(),
                egui::Checkbox::new(&mut enabled, label),
            )
            .changed()
        {
            *value = if enabled { range.map(|r| r[0]) } else { None };
        }
        match (value.as_mut(), range) {
            (Some(v), Some([base, lo, hi, step])) if (lo..=hi).contains(v) => {
                let before = *v;
                let r = ui.add(
                    egui::DragValue::new(v)
                        .range(lo..=hi)
                        .speed(step as f64)
                        .fixed_decimals(2),
                );
                r.widget_info(|| {
                    egui::WidgetInfo::slider(
                        ui.is_enabled(),
                        f64::from(*v),
                        format!("原厂 {label}"),
                    )
                });
                focus_ring(ui, &r);
                if r.changed() {
                    *v = ((*v - lo) / step).round() * step + lo;
                    *v = v.clamp(lo, hi);
                }
                if r.double_clicked() {
                    *v = base;
                }
                if !v.is_finite() {
                    *v = before;
                }
            }
            (Some(v), _) => {
                ui.weak(format!("{v:.2}"));
            }
            (None, Some([base, _, _, _])) => {
                ui.weak(format!("{base:.2}"));
            }
            _ => {
                ui.weak("—");
            }
        }
    });
}
pub(super) fn wb(ui: &mut egui::Ui, edit: &mut Edits, view: &View) {
    let snapshot = view.caps(edit).cloned();
    let cap = snapshot.as_ref();
    let names = WB.map(|x| x.0);
    if combo_allowed(
        ui,
        "native-wb",
        "原厂白平衡",
        &mut edit.native_wb,
        &names,
        |i| cap.is_some_and(|c| c.wb_range(i).is_some()),
    ) {
        edit.native_kelvin = 0;
        edit.native_tint = None;
        edit.wb_preset = 0;
        edit.wb_kelvin = 0;
        edit.warmth = 0.;
        edit.tint = 0.;
        edit.disabled_groups &= !2;
        return;
    }
    if let Some(k) = cap.and_then(|c| c.wb_kelvin) {
        ui.weak(format!(
            "当前色温 {} K",
            if edit.native_kelvin > 0 {
                edit.native_kelvin
            } else {
                k
            }
        ));
    }
    if edit.native_wb != 0 {
        let range = cap.and_then(|c| c.wb_range(edit.native_wb));
        let mut explicit = edit.native_kelvin != 0;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    explicit || range.is_some(),
                    egui::Checkbox::new(&mut explicit, "指定色温"),
                )
                .changed()
            {
                edit.native_kelvin = if explicit {
                    range.map_or(0, |x| x[3])
                } else {
                    0
                };
            }
            if let Some([_, lo, hi, _]) = range
                .filter(|x| explicit && edit.native_kelvin >= x[1] && edit.native_kelvin <= x[2])
            {
                let r = ui.add(
                    egui::DragValue::new(&mut edit.native_kelvin)
                        .range(lo..=hi)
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
            } else if explicit {
                ui.weak(format!("{} K", edit.native_kelvin));
            }
        });
        optional(
            ui,
            "原厂色调",
            &mut edit.native_tint,
            cap.and_then(|c| c.tint),
        );
        if edit.native_tint.is_some() {
            edit.tint = 0.;
        }
    }
}
fn reset_picture(edit: &mut Edits) {
    edit.style = 0;
    edit.native_pc_contrast = None;
    edit.native_pc_saturation = None;
    edit.native_pc_brightness = None;
    edit.native_pc_hue = None;
    edit.native_pc_sharpness = None;
    edit.native_pc_clarity = None;
    edit.native_pc_mid_sharp = None;
    nefkon_core::flexible_color::clear(edit);
    edit.disabled_groups &= !1;
}
pub(super) fn picture(
    ui: &mut egui::Ui,
    edit: &mut Edits,
    view: &View,
    advanced: bool,
    show_choice: bool,
) {
    let snapshot = view.caps(edit).cloned();
    let cap = snapshot.as_ref();
    let targeted = advanced && edit.native_picture == 12 && flex_specific(ui.ctx()).is_some();
    if advanced
        && !targeted
        && combo_allowed(
            ui,
            "native-process",
            "原厂处理系统",
            &mut edit.native_process,
            &["拍摄时设定", "最新系统", "相机兼容"],
            |_| cap.and_then(|c| c.color_process).is_some(),
        )
    {
        edit.native_picture = 0;
        reset_picture(edit);
        return;
    }
    let names = PICTURE.map(|x| x.0);
    if show_choice
        && !targeted
        && combo_allowed(
            ui,
            "native-picture",
            "原厂优化校准",
            &mut edit.native_picture,
            &names,
            |i| cap.is_some_and(|c| c.picture_modes.contains(&i)),
        )
    {
        reset_picture(edit);
        if edit.native_picture == 12 {
            edit.native_process = 1;
        }
        return;
    }
    if !advanced {
        return;
    }
    #[cfg(target_os = "macos")]
    if edit.native_picture == 0
        && [
            edit.native_pc_contrast,
            edit.native_pc_brightness,
            edit.native_pc_saturation,
            edit.native_pc_sharpness,
            edit.native_pc_clarity,
            edit.native_pc_mid_sharp,
            edit.native_pc_hue,
        ]
        .iter()
        .all(Option::is_none)
    {
        ui.weak("选择原厂优化校准后可调整对比度、锐度等参数。");
        return;
    }
    if edit.native_picture != 12 {
        let search = crate::components::filtering(ui.ctx());
        egui::CollapsingHeader::new("原厂高级设定")
            .id_salt(("native-pc-advanced", search))
            .default_open(search)
            .open(search.then_some(true))
            .show(ui, |ui| {
                optional(
                    ui,
                    "对比度",
                    &mut edit.native_pc_contrast,
                    cap.and_then(|c| c.pc_contrast),
                );
                optional(
                    ui,
                    "饱和度",
                    &mut edit.native_pc_saturation,
                    cap.and_then(|c| c.pc_saturation),
                );
                optional(
                    ui,
                    "亮度",
                    &mut edit.native_pc_brightness,
                    cap.and_then(|c| c.pc_brightness),
                );
                optional(
                    ui,
                    "色相",
                    &mut edit.native_pc_hue,
                    cap.and_then(|c| c.pc_hue),
                );
                optional(
                    ui,
                    "锐化",
                    &mut edit.native_pc_sharpness,
                    cap.and_then(|c| c.pc_sharpness),
                );
                optional(
                    ui,
                    "清晰度",
                    &mut edit.native_pc_clarity,
                    cap.and_then(|c| c.pc_clarity),
                );
                optional(
                    ui,
                    "中间锐化",
                    &mut edit.native_pc_mid_sharp,
                    cap.and_then(|c| c.pc_mid_sharp),
                );
            });
    } else {
        flexible::controls(ui, edit, cap, flex_specific(ui.ctx()));
    }
}
pub(super) fn dynamic(ui: &mut egui::Ui, edit: &mut Edits, view: &View) {
    let can = view.caps(edit).is_some_and(|c| c.adl_available);
    if combo_allowed(
        ui,
        "native-adl",
        "原厂动态 D-Lighting",
        &mut edit.native_adl,
        &ADL.map(|x| x.0),
        |_| can,
    ) && edit.dynamic_tone != 0. {
        edit.dynamic_tone_explicit = true;
    }
}
pub(super) fn details(ui: &mut egui::Ui, edit: &mut Edits, view: &View) {
    // Readback is keyed on WB/process/picture only; these detail edits do not
    // modify that key or invalidate other baseline capabilities.
    let cap = view.caps(edit).cloned();
    detail::controls(ui, edit, cap.as_ref());
}

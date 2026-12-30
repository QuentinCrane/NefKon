//! Native camera detail controls, distinct from independent and AI tools.
use eframe::egui;
use nefkon_core::{
    catalog::Edits,
    native_detail::{GRAIN, NR},
};
pub(super) fn controls(ui: &mut egui::Ui, edit: &mut Edits) {
    egui::CollapsingHeader::new("原厂相机与细节")
        .id_salt("native-detail")
        .show(ui, |ui| {
            let names = NR.map(|x| x.0);
            if super::combo(ui, "native-nr", "相机传统降噪", &mut edit.native_nr, &names) {
                edit.denoise = 0.;
            }
            let mut dehaze = edit.native_dehaze.is_some();
            if ui.checkbox(&mut dehaze, "原厂去雾").changed() {
                edit.native_dehaze = dehaze.then_some(0);
                if dehaze {
                    edit.dehaze = 0.;
                }
            }
            if let Some(v) = edit.native_dehaze.as_mut() {
                ui.add(egui::Slider::new(v, 0..=9).integer().text("去雾程度"));
            }
            egui::CollapsingHeader::new("原厂人像印象平衡")
                .id_salt("native-portrait")
                .show(ui, |ui| {
                    let mut active = edit.native_portrait.is_some();
                    if ui.checkbox(&mut active, "启用人像平衡").changed() {
                        edit.native_portrait = active.then_some([0.; 2]);
                    }
                    if let Some(v) = edit.native_portrait.as_mut() {
                        ui.add(
                            egui::Slider::new(&mut v[0], -3.0..=3.0)
                                .step_by(0.25)
                                .text("人像色相"),
                        );
                        ui.add(
                            egui::Slider::new(&mut v[1], -3.0..=3.0)
                                .step_by(0.25)
                                .text("人像亮度"),
                        );
                    }
                });
            egui::CollapsingHeader::new("原厂胶片颗粒")
                .id_salt("native-grain")
                .show(ui, |ui| {
                    let mut active = edit.native_grain.is_some();
                    if ui.checkbox(&mut active, "启用原厂胶片颗粒").changed() {
                        edit.native_grain = active.then_some([0; 2]);
                        if active {
                            edit.grain = 0.;
                        }
                    }
                    if let Some(v) = edit.native_grain.as_mut() {
                        ui.add(
                            egui::Slider::new(&mut v[0], 0..=6)
                                .integer()
                                .text("颗粒强度"),
                        );
                        let names = GRAIN.map(|x| x.0);
                        super::combo(ui, "native-grain-size", "颗粒大小", &mut v[1], &names);
                    }
                });
        });
}

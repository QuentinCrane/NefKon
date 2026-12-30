//! Native camera detail controls, distinct from independent and AI tools.
use eframe::egui;
use nefkon_core::{
    catalog::Edits,
    native_detail::{GRAIN, NR},
};
pub(super) fn controls(
    ui: &mut egui::Ui,
    edit: &mut Edits,
    cap: Option<&nefkon_core::native_capabilities::Capabilities>,
) {
    let search = crate::components::filtering(ui.ctx());
    egui::CollapsingHeader::new("原厂相机与细节")
        .id_salt(("native-detail", search))
        .default_open(search)
        .open(search.then_some(true))
        .show(ui, |ui| {
            let names = NR.map(|x| x.0);
            if super::combo_allowed(
                ui,
                "native-nr",
                "相机传统降噪",
                &mut edit.native_nr,
                &names,
                |_| cap.is_some_and(|c| c.nr_available),
            ) {
                edit.denoise = 0.;
            }
            let mut dehaze = edit.native_dehaze.is_some();
            if ui
                .add_enabled(
                    dehaze || cap.is_some_and(|c| c.dehaze.is_some()),
                    egui::Checkbox::new(&mut dehaze, "原厂去雾"),
                )
                .changed()
            {
                edit.native_dehaze = if dehaze {
                    cap.and_then(|c| c.dehaze)
                } else {
                    None
                };
                if dehaze {
                    edit.dehaze = 0.;
                }
            }
            if let Some(v) = edit
                .native_dehaze
                .as_mut()
                .filter(|_| cap.is_some_and(|c| c.dehaze.is_some()))
            {
                ui.add(egui::Slider::new(v, 0..=9).integer().text("去雾程度"));
            }
            egui::CollapsingHeader::new("原厂人像印象平衡")
                .id_salt(("native-portrait", search))
                .default_open(search)
                .open(search.then_some(true))
                .show(ui, |ui| {
                    let mut active = edit.native_portrait.is_some();
                    if ui
                        .add_enabled(
                            active || cap.is_some_and(|c| c.portrait.is_some()),
                            egui::Checkbox::new(&mut active, "启用人像平衡"),
                        )
                        .changed()
                    {
                        edit.native_portrait = if active {
                            cap.and_then(|c| c.portrait)
                        } else {
                            None
                        };
                    }
                    if let Some(v) = edit
                        .native_portrait
                        .as_mut()
                        .filter(|_| cap.is_some_and(|c| c.portrait.is_some()))
                    {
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
                .id_salt(("native-grain", search))
                .default_open(search)
                .open(search.then_some(true))
                .show(ui, |ui| {
                    let mut active = edit.native_grain.is_some();
                    if ui
                        .add_enabled(
                            active || cap.is_some_and(|c| c.grain.is_some()),
                            egui::Checkbox::new(&mut active, "启用原厂胶片颗粒"),
                        )
                        .changed()
                    {
                        edit.native_grain = if active {
                            cap.and_then(|c| c.grain)
                        } else {
                            None
                        };
                        if active {
                            edit.grain = 0.;
                        }
                    }
                    if let Some(v) = edit
                        .native_grain
                        .as_mut()
                        .filter(|_| cap.is_some_and(|c| c.grain.is_some()))
                    {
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

use super::{ExportForm, text_input};
use crate::export_progress::OutputColor;
use eframe::egui;
use nefkon_core::{
    Result,
    color::{BuiltinRgb, Target},
};
use std::path::Path;

// Keep the path and the digest in the queue, never a copy of a third-party
// profile. Restoring or discarding the queue does not require a mounted drive.
#[derive(Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ProfileFile {
    pub(super) path: String,
    sha256: String,
}

// Freeze the generated profile's identity, just like custom ICC files.
// If a later version changes its color science, queue recovery must not
// silently use a different profile for the remainder of the batch.
#[derive(PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BuiltinFile {
    pub(super) space: BuiltinRgb,
    sha256: String,
}

impl BuiltinFile {
    pub(super) fn new(space: BuiltinRgb) -> Self {
        Self {
            space,
            sha256: String::new(),
        }
    }
}

fn digest_valid(digest: &str) -> bool {
    digest.len() == 64 && digest.bytes().all(|c| c.is_ascii_hexdigit())
}

impl ExportForm {
    pub(super) fn validate_profile(&self) -> Result<()> {
        if let Some(file) = &self.builtin_icc
            && (!self.embed || self.custom_icc.is_some() || !digest_valid(&file.sha256))
        {
            return Err("内置输出配置记录不完整".into());
        }
        if let Some(file) = &self.custom_icc
            && (!self.embed
                || !Path::new(&file.path).is_absolute()
                || file.sha256.len() != 64
                || !file.sha256.bytes().all(|c| c.is_ascii_hexdigit()))
        {
            return Err("输出配置记录不完整".into());
        }
        Ok(())
    }

    pub(super) fn output_color(&mut self, retry: bool) -> Result<OutputColor> {
        if retry {
            self.validate_profile()?;
        }
        if let Some(file) = &mut self.builtin_icc {
            if !self.embed || self.custom_icc.is_some() {
                return Err("内置输出配置必须嵌入 ICC".into());
            }
            let target = file.space.target()?;
            let digest = target.fingerprint();
            if retry && file.sha256 != digest {
                return Err("内置输出 ICC 已更改，不能继续原队列".into());
            }
            file.sha256 = digest;
            return Ok(OutputColor::Custom(target));
        }
        let Some(file) = &mut self.custom_icc else {
            return Ok(OutputColor::Srgb(if self.embed {
                crate::platform::srgb_profile()?
            } else {
                None
            }));
        };
        if !retry {
            file.path = file.path.trim().to_owned();
        }
        if !self.embed || !Path::new(&file.path).is_absolute() {
            return Err("请指定输出 ICC 文件的完整路径".into());
        }
        let target =
            Target::open(Path::new(&file.path)).map_err(|e| format!("{} · {e}", file.path))?;
        let digest = target.fingerprint();
        if retry && file.sha256 != digest {
            return Err("输出 ICC 已更改，请还原入队时的配置文件后再重试".into());
        }
        file.sha256 = digest;
        Ok(OutputColor::Custom(target))
    }

    pub(super) fn color_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("输出色彩空间");
            if ui
                .selectable_label(
                    self.builtin_icc.is_none() && self.custom_icc.is_none(),
                    "sRGB（默认）",
                )
                .clicked()
            {
                if self.builtin_icc.is_some() || self.custom_icc.is_some() {
                    self.embed = true;
                }
                self.builtin_icc = None;
                self.custom_icc = None;
            }
            for (space, label) in [
                (BuiltinRgb::DisplayP3, "Display P3"),
                (BuiltinRgb::AdobeRgb, "Adobe RGB (1998)"),
            ] {
                if ui
                    .selectable_label(
                        self.builtin_icc.as_ref().is_some_and(|f| f.space == space),
                        label,
                    )
                    .clicked()
                {
                    self.builtin_icc = Some(BuiltinFile::new(space));
                    self.custom_icc = None;
                    self.embed = true;
                }
            }
        });
        if self.builtin_icc.is_some() {
            ui.weak("转换成片并嵌入标准矩阵/曲线 ICC；独立 sRGB 路径不会恢复已裁剪的色域。");
        }
        ui.weak("预览仍以 sRGB 为基准，未自动校准每台显示器。");
        let mut custom = self.custom_icc.is_some();
        ui.horizontal_wrapped(|ui| {
            if ui.checkbox(&mut custom, "转换到自选 RGB 配置").changed() {
                self.builtin_icc = None;
                self.custom_icc = custom.then(ProfileFile::default);
                self.embed = true;
            }
            if !custom && self.builtin_icc.is_none() {
                ui.checkbox(&mut self.embed, "嵌入系统 sRGB 配置");
            }
        });
        if let Some(file) = &mut self.custom_icc {
            ui.horizontal(|ui| {
                #[cfg(any(windows, target_os = "macos"))]
                if ui.button("选择 ICC…").clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .set_title("选择 RGB 输出配置")
                        .add_filter("ICC / ICM", &["icc", "icm"])
                        .pick_file()
                {
                    file.path = path.display().to_string();
                }
                text_input(
                    ui,
                    egui::Id::new("export-icc"),
                    "输出 ICC 文件路径",
                    &mut file.path,
                );
            });
            ui.weak("从 sRGB 转换并嵌入所选配置。支持 ICC v2 / v4 矩阵与曲线型 RGB 文件。");
        }
    }
}

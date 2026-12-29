use super::{Action, ExportForm, FolderView, Naming, delivery::Location, text_input};
use eframe::egui;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

impl ExportForm {
    pub(super) fn scope(
        &mut self,
        ui: &mut egui::Ui,
        folder: Option<&FolderView<'_>>,
        selected: Option<&Path>,
        visible: &[PathBuf],
        marked: &HashSet<PathBuf>,
        action: &mut Option<Action>,
    ) -> Vec<PathBuf> {
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(!self.all && !self.selected_only, "当前导出照片")
                .clicked()
            {
                self.all = false;
                self.selected_only = false;
            }
            if ui
                .selectable_label(self.selected_only, "仅导出多选照片")
                .clicked()
            {
                self.selected_only = true;
                self.all = false;
            }
            if ui.selectable_label(self.all, "导出当前筛选全部").clicked() {
                self.all = true;
                self.selected_only = false;
            }
        });
        if !self.all {
            return if self.selected_only {
                visible
                    .iter()
                    .filter(|p| marked.contains(*p))
                    .cloned()
                    .collect()
            } else {
                selected.map(Path::to_owned).into_iter().collect()
            };
        }
        if let Some(folder) = folder {
            let mut recursive = folder.recursive;
            if ui
                .checkbox(&mut recursive, "包含子文件夹（同步图库）")
                .changed()
            {
                *action = Some(Action::ShowSubfolders(recursive));
            }
            if folder.scanning || recursive != folder.recursive {
                ui.label("正在更新图库，完成后请核对照片数量。");
                return Vec::new();
            }
        }
        visible.to_vec()
    }

    pub(super) fn destination_ui(&mut self, ui: &mut egui::Ui, folder: Option<&FolderView<'_>>) {
        if let Location::Mirror(root) = &mut self.location {
            if let Some(view) = folder {
                if root != view.root {
                    *root = view.root.to_owned();
                }
            } else {
                self.location = Location::Target;
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("保存到");
            ui.selectable_value(&mut self.location, Location::Target, "指定文件夹");
            if let Some(view) = folder {
                ui.selectable_value(
                    &mut self.location,
                    Location::Mirror(view.root.to_owned()),
                    "保留原目录结构",
                );
            }
            if ui
                .selectable_value(&mut self.location, Location::Original, "原片所在文件夹")
                .clicked()
            {
                self.batch = None;
            }
        });
        if self.location == Location::Original {
            ui.weak("成片与各自的原片放在一起。已有文件一律保留。");
        } else {
            text_input(
                ui,
                egui::Id::new("export_directory"),
                "高级导出目标",
                &mut self.destination,
            );
            let mut new_folder = self.batch.is_some();
            if ui.checkbox(&mut new_folder, "每批新建子文件夹").changed() {
                self.batch = new_folder.then(|| "成片".into());
            }
            if let Some(name) = &mut self.batch {
                text_input(ui, egui::Id::new("export_batch"), "批次文件夹名称", name);
            }
        }
    }

    pub(super) fn naming_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("命名");
            for (value, label) in [
                (Naming::Export, "原名加 _export"),
                (Naming::Original, "原名"),
                (Naming::Sequence, "流水号"),
                (Naming::StemSequence, "原名加流水号"),
            ] {
                ui.selectable_value(&mut self.naming, value, label);
            }
        });
        ui.columns(2, |columns| {
            text_input(
                &mut columns[0],
                egui::Id::new("export_prefix"),
                "高级导出前缀",
                &mut self.prefix,
            );
            text_input(
                &mut columns[1],
                egui::Id::new("export_suffix"),
                "高级导出后缀",
                &mut self.suffix,
            );
        });
        if matches!(self.naming, Naming::Sequence | Naming::StemSequence) {
            ui.horizontal_wrapped(|ui| {
                ui.label("起始序号");
                ui.add(egui::DragValue::new(&mut self.start).range(1..=9999999));
                ui.label("最少位数");
                ui.add(egui::DragValue::new(&mut self.digits).range(1..=9));
            });
        }
    }

    pub(super) fn preview_ui(
        &self,
        ui: &mut egui::Ui,
        paths: &mut Vec<PathBuf>,
        folder: Option<&FolderView<'_>>,
    ) -> bool {
        if let Some(profile) = &self.custom_icc
            && !Path::new(profile.path.trim()).is_absolute()
        {
            ui.label("请选择输出配置文件，或填写 ICC / ICM 文件的完整路径。");
            return false;
        }
        if let Some(dir) = folder.and_then(|f| self.exclude_target(f.root)) {
            let count = paths.len();
            paths.retain(|p| !Self::in_target(p, &dir));
            if count != paths.len() {
                ui.weak(format!(
                    "已排除目标文件夹中的 {} 张照片",
                    count - paths.len()
                ));
            }
        }
        let Some(first) = paths.first() else {
            if !folder.is_some_and(|v| v.scanning) {
                ui.label("没有可导出的照片，请检查选择范围、筛选和目标目录。");
            }
            return false;
        };
        if self.location != Location::Original && self.destination.trim().is_empty() {
            ui.label("请填写导出目标。");
            return false;
        }
        if let Some(batch) = &self.batch
            && nefkon_core::file_ops::validate_leaf(batch).is_err()
        {
            ui.label("批次文件夹名称无效，请使用单个文件夹名。");
            return false;
        }
        let Ok(path) = self.preview(first, self.start as usize) else {
            ui.label("文件名或目录无效，请检查前缀、后缀及原片位置。");
            return false;
        };
        ui.label(format!(
            "共 {} 张 · 首张 {} · 同名追加编号",
            paths.len(),
            path.file_name().unwrap().to_string_lossy()
        ));
        ui.weak(path.display().to_string());
        true
    }
}

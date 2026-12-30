//! Checked empty properties clear values. Unchecked fields are never serialized.
use super::text_input;
use eframe::egui::{self, Ui};
use nefkon_core::xmp::{
    FIELDS,
    preset::{Library, Preset},
};
use std::path::PathBuf;

const GROUPS: &[(&str, &[usize])] = &[
    ("内容", &[0, 1, 3, 5, 16]),
    ("署名", &[2, 4, 6, 7]),
    ("地点", &[8, 9, 10, 11, 12]),
    ("任务", &[13, 14, 15]),
];

#[derive(Default)]
struct Draft {
    index: Option<usize>,
    name: String,
    group: usize,
    rows: Vec<(bool, String)>,
    confirm_delete: bool,
}
impl Draft {
    fn empty() -> Self {
        Self {
            rows: vec![(false, String::new()); FIELDS.len()],
            ..Default::default()
        }
    }
    fn edit(index: usize, p: &Preset) -> Self {
        Self {
            index: Some(index),
            name: p.name.clone(),
            rows: FIELDS
                .iter()
                .map(|f| {
                    let value = p.value(*f);
                    (value.is_some(), value.unwrap_or("").to_owned())
                })
                .collect(),
            ..Default::default()
        }
    }
    fn preset(&self) -> nefkon_core::Result<Preset> {
        let rows = self
            .rows
            .iter()
            .map(|(on, v)| on.then(|| v.clone()))
            .collect::<Vec<_>>();
        Preset::new(&self.name, &rows)
    }
    fn field_ui(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (i, (name, _)) in GROUPS.iter().enumerate() {
                ui.selectable_value(&mut self.group, i, *name);
            }
            let (_, indices) = GROUPS[self.group];
            let mut group = indices.iter().all(|&i| self.rows[i].0);
            if ui.checkbox(&mut group, "选择本组").changed() {
                for &i in indices {
                    self.rows[i].0 = group;
                }
            }
            let mut all = self.rows.iter().all(|r| r.0);
            if ui.checkbox(&mut all, "选择全部字段").changed() {
                for r in &mut self.rows {
                    r.0 = all;
                }
            }
        });
        ui.weak("未勾选时保留原值。勾选并留空会清空该项。多语言字段只改默认语言。");
        for &i in GROUPS[self.group].1 {
            let f = FIELDS[i];
            let (enabled, value) = &mut self.rows[i];
            let id = ui.make_persistent_id(("xmp-preset-value", i));
            ui.checkbox(enabled, format!("套用{}", f.label));
            if input(ui, id, &format!("预设{}", f.label), value, f.multiline()) {
                *enabled = true;
            }
        }
        let checked = self.rows.iter().filter(|r| r.0).count();
        let clear = self.rows.iter().filter(|r| r.0 && r.1.is_empty()).count();
        ui.label(format!("已选择 {checked} 项，其中清空 {clear} 项"));
    }
}

// Keep native accessibility edits working for single and multiline metadata.
pub(super) fn input(
    ui: &mut Ui,
    id: egui::Id,
    label: &str,
    text: &mut String,
    multiline: bool,
) -> bool {
    let old = text.clone();
    if !multiline {
        text_input(ui, id, label, text);
    } else {
        let r = ui.add(
            egui::TextEdit::multiline(text)
                .desired_width(f32::INFINITY)
                .desired_rows(2)
                .id(id)
                .hint_text(label),
        );
        if ui.is_enabled() {
            ui.input(|i| {
                for req in i.accesskit_action_requests(r.id, egui::accesskit::Action::SetValue) {
                    if let Some(egui::accesskit::ActionData::Value(value)) = &req.data {
                        *text = value.to_string();
                    }
                }
            });
        }
        r.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, ui.is_enabled(), label)
        });
    }
    *text != old
}

#[derive(Default)]
pub(crate) struct Manager {
    path: Option<PathBuf>,
    library: Option<Library>,
    error: Option<String>,
    draft: Option<Draft>,
    status: String,
}
impl Manager {
    pub(super) fn configure(&mut self, path: Option<PathBuf>) {
        self.path = path;
        self.reload();
    }
    fn reload(&mut self) {
        self.library = None;
        self.error = None;
        let Some(path) = self.path.clone() else {
            self.error = Some("无独立设置目录，暂不能保存预设".into());
            return;
        };
        match Library::load(path) {
            Ok(book) => self.library = Some(book),
            Err(e) => self.error = Some(format!("无法读取预设，保留原文件：{e}")),
        }
    }
    pub(crate) fn open(&mut self) {
        if self.draft.is_some() {
            return;
        }
        self.reload();
        self.status.clear();
        self.draft = Some(Draft::empty());
    }
    pub(super) fn active(&self) -> bool {
        self.draft.is_some()
    }
    fn entries(&self) -> &[Preset] {
        self.library.as_ref().map_or(&[], |l| l.entries())
    }
    pub(super) fn picker(&mut self, ui: &mut Ui, selection: &mut Option<Preset>) {
        if selection
            .as_ref()
            .is_some_and(|p| !self.entries().contains(p))
        {
            *selection = None;
        }
        if ui.button("管理 XMP/IPTC 预设").clicked() {
            self.open();
        }
        if self.entries().is_empty() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(selection.is_none(), "不套用预设")
                .clicked()
            {
                *selection = None;
            }
            for preset in self.entries() {
                if ui
                    .selectable_label(selection.as_ref() == Some(preset), &preset.name)
                    .clicked()
                {
                    *selection = Some(preset.clone());
                }
            }
        });
        if let Some(p) = selection {
            ui.weak(p.summary());
        }
    }

    pub(super) fn show(&mut self, ctx: &egui::Context) {
        let Some(mut draft) = self.draft.take() else {
            return;
        };
        let mut open = true;
        let mut done = false;
        egui::Window::new("XMP/IPTC 预设")
            .default_width(535.)
            .open(&mut open)
            .vscroll(true)
            .show(ctx, |ui| {
                crate::motion::popup_entry(ui);
                if ui.button("重新载入预设库").clicked() {
                    self.reload();
                    draft = Draft::empty();
                    self.status.clear();
                }
                if let Some(error) = &self.error {
                    ui.label(error);
                    return;
                }
                let Some(library) = &mut self.library else {
                    return;
                };
                ui.horizontal_wrapped(|ui| {
                    for (i, p) in library.entries().iter().enumerate() {
                        if ui
                            .selectable_label(draft.index == Some(i), &p.name)
                            .clicked()
                        {
                            draft = Draft::edit(i, p);
                            self.status.clear();
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.button("新建预设").clicked() {
                        draft = Draft::empty();
                        self.status.clear();
                    }
                    if ui
                        .add_enabled(draft.index.is_some(), egui::Button::new("复制预设"))
                        .clicked()
                    {
                        draft.index = None;
                        draft.name.push_str(" 副本");
                        draft.confirm_delete = false;
                        self.status.clear();
                    }
                    if ui
                        .add_enabled(draft.index.is_some(), egui::Button::new("删除预设"))
                        .clicked()
                    {
                        draft.confirm_delete = true;
                    }
                    if ui.button("保存预设").clicked() {
                        self.status =
                            match draft.preset().and_then(|p| library.save(draft.index, p)) {
                                Ok(i) => {
                                    let group = draft.group;
                                    draft = Draft::edit(i, &library.entries()[i]);
                                    draft.group = group;
                                    format!("已保存预设「{}」", draft.name)
                                }
                                Err(e) => format!("未保存：{e}"),
                            }
                    }
                    done = ui.button("关闭预设窗口").clicked();
                });
                if draft.confirm_delete
                    && let Some(index) = draft.index
                {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!(
                            "删除「{}」？已保存的照片记录不受影响。",
                            library.entries()[index].name
                        ));
                        if ui.button("确认删除预设").clicked() {
                            self.status = match library.delete(index) {
                                Ok(()) => {
                                    draft = Draft::empty();
                                    "预设已删除".into()
                                }
                                Err(e) => format!("未删除：{e}"),
                            };
                        }
                        if ui.button("取消删除").clicked() {
                            draft.confirm_delete = false;
                        }
                    });
                }
                if !self.status.is_empty() {
                    ui.label(&self.status);
                }
                ui.separator();
                text_input(
                    ui,
                    ui.make_persistent_id("preset-name"),
                    "预设名称",
                    &mut draft.name,
                );
                draft.field_ui(ui);
            });
        if open && !done {
            self.draft = Some(draft)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn categories_cover_each_field_once_and_only_selected_values_are_saved() {
        let mut fields = GROUPS
            .iter()
            .flat_map(|g| g.1.iter().copied())
            .collect::<Vec<_>>();
        fields.sort();
        assert_eq!(fields, (0..FIELDS.len()).collect::<Vec<_>>());
        let mut draft = Draft::empty();
        draft.name = "旅行".into();
        draft.rows[0] = (true, "".into());
        draft.rows[1] = (false, "private".into());
        let p = draft.preset().unwrap();
        assert_eq!(p.value(FIELDS[0]), Some(""));
        assert_eq!(p.value(FIELDS[1]), None);
        assert_eq!(Draft::edit(0, &p).preset().unwrap(), p);
    }
}

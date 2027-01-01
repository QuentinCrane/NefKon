//! Copy a frozen set of adjustments to a reviewed selection. Keep the
//! destination's framing, review data and camera calibration by default.
use super::*;
use catalog::PasteFields;

#[derive(Clone)]
struct Sample {
    path: PathBuf,
    edits: Edits,
}

struct Dialog {
    current: Sample,
    pinned: bool,
    all_visible: bool,
    fields: PasteFields,
}

struct Undo {
    fields: PasteFields,
    source_raw: bool,
    originals: Vec<(PathBuf, Edits, Edits)>,
}

#[derive(Default)]
pub(super) struct BatchGrade {
    sample: Option<Sample>,
    dialog: Option<Dialog>,
    undo: Option<Undo>,
}

fn tone() -> PasteFields {
    PasteFields {
        geometry: false,
        local: false,
        ..PasteFields::all()
    }
}

impl BatchGrade {
    pub(super) fn active(&self) -> bool {
        self.dialog.is_some()
    }
    pub(super) fn can_undo(&self) -> bool {
        self.undo.is_some()
    }
    pub(super) fn reset_folder(&mut self) {
        self.dialog = None;
        self.undo = None;
    }
}

fn reverse(fields: PasteFields, applied: Edits, original: Edits, now: Edits, source_raw: bool, target_raw: bool) -> Option<Edits> {
    let mut expected = fields.apply(now, applied);
    catalog::preserve_raw_authoring(&now, &mut expected, Some(source_raw), target_raw);
    if now.protected || expected != now {
        return None;
    }
    let mut restored = fields.apply(now, original);
    catalog::preserve_raw_authoring(&now, &mut restored, Some(source_raw), target_raw);
    restored.validate().ok()?;
    Some(restored)
}

impl Workspace {
    fn grade_sample(&self) -> Option<Sample> {
        let path = self.selected.clone()?;
        self.snapshots.get(&path)?;
        Some(Sample {
            edits: self.edits.get(&path).copied().unwrap_or_default(),
            path,
        })
    }

    pub(super) fn pin_grade(&mut self) {
        if let Some(sample) = self.grade_sample() {
            self.status = format!(
                "已记录调色样片 {}，选中目标照片后打开「批量调色」。",
                name(&sample.path)
            );
            self.grade.sample = Some(sample);
        } else {
            self.status = "照片记录尚未就绪，无法设为调色样片。".into();
        }
    }

    pub(super) fn open_grade(&mut self) {
        let Some(current) = self.grade_sample() else {
            self.status = "当前照片的配方尚不可用。".into();
            return;
        };
        let pinned = self.grade.sample.is_some();
        let source = self.grade.sample.as_ref().unwrap_or(&current);
        let all_visible = !self.marked_paths().iter().any(|p| p != &source.path);
        self.grade.dialog = Some(Dialog {
            current,
            pinned,
            all_visible,
            fields: tone(),
        });
    }

    fn grade_targets(&self, source: &Path, all: bool) -> Vec<PathBuf> {
        let paths = if all {
            self.visible.iter().map(|v| v.path.clone()).collect()
        } else {
            self.marked_paths()
        };
        paths.into_iter().filter(|p| p != source).collect()
    }

    fn grade_ready(&self, path: &Path) -> bool {
        path.is_file()
            && self
                .snapshots
                .get(path)
                .is_some_and(|s| s.verify(path).is_ok())
    }

    fn finish_grade(&mut self, changes: Vec<(PathBuf, Edits, Edits)>, verb: &str, skipped: usize) {
        let n = changes.len();
        for (path, before, after) in changes {
            self.history
                .entry(path.clone())
                .or_default()
                .push(before, false);
            self.edits.insert(path.clone(), after);
            self.dirty.insert(path);
        }
        self.changed = std::time::Instant::now();
        if n > 0 {
            self.request();
            self.refresh();
            if !self.flush() || self.sync.notice.is_some() {
                return;
            }
        }
        self.status = format!("{verb} {n} 张，跳过 {skipped} 张");
    }

    fn apply_grade(&mut self, sample: &Sample, fields: PasteFields, targets: Vec<PathBuf>) {
        if fields.local && sample.edits.masks.contains_raster() {
            self.status =
                "智能蒙版与源照片绑定；跨图套用请取消局部修饰，并在目标照片重新识别。".into();
            return;
        }
        if !fields.any() {
            return;
        }
        let mut changes = vec![];
        let mut skipped = 0;
        let mut seen = HashSet::new();
        let source_raw = decode::is_raw(&sample.path);
        for path in targets {
            let before = self.edits.get(&path).copied().unwrap_or_default();
            let mut after = fields.apply(before, sample.edits);
            catalog::preserve_raw_authoring(&before, &mut after, Some(source_raw), decode::is_raw(&path));
            if path == sample.path
                || !seen.insert(path.clone())
                || before.protected
                || before == after
                || after.validate().is_err()
                || !self.grade_ready(&path)
            {
                skipped += 1;
                continue;
            }
            changes.push((path, before, after));
        }
        if !changes.is_empty() {
            self.grade.undo = Some(Undo {
                fields,
                source_raw,
                originals: changes
                    .iter()
                    .map(|(p, before, after)| (p.clone(), *before, *after))
                    .collect(),
            });
        }
        self.finish_grade(changes, "已套用调色", skipped);
    }

    pub(super) fn undo_grade(&mut self) {
        let Some(mut undo) = self.grade.undo.take() else {
            return;
        };
        let mut changes = vec![];
        undo.originals.retain(|(path, original, applied)| {
            let Some(&now) = self.edits.get(path) else {
                return true;
            };
            let Some(restored) = reverse(undo.fields, *applied, *original, now, undo.source_raw, decode::is_raw(path)) else {
                return true;
            };
            if !self.grade_ready(path) {
                return true;
            }
            changes.push((path.clone(), now, restored));
            false
        });
        let skipped = undo.originals.len();
        if skipped > 0 {
            self.grade.undo = Some(undo);
        }
        self.finish_grade(changes, "已撤销批量调色", skipped);
    }

    pub(super) fn grade_window(&mut self, ctx: &Context) {
        let Some(mut d) = self.grade.dialog.take() else {
            return;
        };
        let mut apply = None;
        let mut cancel = false;
        let mut undo = false;
        let modal = egui::Modal::new(egui::Id::new("batch-grade")).show(ctx, |ui| {
            crate::motion::popup_entry(ui);
            ui.set_width(470_f32.min(ctx.content_rect().width() * 0.85));
            ui.heading("批量调色");
            if self.grade.sample.is_some() {
                ui.horizontal(|ui| {
                    ui.radio_value(&mut d.pinned, true, "已记录的样片");
                    ui.radio_value(&mut d.pinned, false, "当前照片");
                });
            }
            let sample = if d.pinned {
                self.grade.sample.as_ref().unwrap_or(&d.current)
            } else {
                &d.current
            };
            ui.label(format!(
                "样片  {}   {}",
                name(&sample.path),
                super::input_edit::exposure_caption(&sample.path,sample.edits.ev)
            ))
            .on_hover_text(sample.path.display().to_string());
            ui.horizontal(|ui| {
                ui.radio_value(&mut d.all_visible, false, "仅选中照片");
                ui.radio_value(&mut d.all_visible, true, "当前筛选结果");
            });
            let paths = self.grade_targets(&sample.path, d.all_visible);
            let unavailable = |p: &Path| {
                !self.snapshots.contains_key(p) || self.edits.get(p).is_some_and(|e| e.protected)
            };
            let blocked = paths.iter().filter(|p| unavailable(p)).count();
            let n = paths.len() - blocked;
            ui.label(format!(
                "目标 {n} 张 · 跳过受保护或记录不可用的 {blocked} 张"
            ));
            egui::ScrollArea::vertical().max_height(80.).show(ui, |ui| {
                for p in paths.iter().take(30) {
                    let state = if unavailable(p) { "跳过 · " } else { "" };
                    ui.weak(format!("{state}{}", p.display()));
                }
                if paths.len() > 30 {
                    ui.weak(format!("另有 {} 张", paths.len() - 30));
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("常用调色").clicked() {
                    d.fields = tone();
                }
                if ui.button("全选参数").clicked() {
                    d.fields = PasteFields::all();
                }
                if ui.button("清空参数").clicked() {
                    d.fields = PasteFields::default();
                }
            });
            egui::Grid::new("grade-fields")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.checkbox(&mut d.fields.exposure, "曝光补偿");
                    ui.checkbox(&mut d.fields.white_balance, "白平衡与色温");
                    ui.end_row();
                    ui.checkbox(&mut d.fields.curves, "色阶与曲线");
                    ui.checkbox(&mut d.fields.color, "色彩、人像与负片");
                    ui.end_row();
                    ui.checkbox(&mut d.fields.style, "风格、明暗、降噪与锐化");
                    ui.checkbox(&mut d.fields.geometry, "旋转、裁剪与镜头校正");
                    ui.end_row();
                    ui.checkbox(&mut d.fields.local, "控制点与修复");
                });
            ui.weak("保留评级、标签、保护、相机校准和总开关。样片本身不参与套用。");
            if self.sync.automatic() {
                ui.label("已关联的照片会按原同步范围更新尼康旁文件。");
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        n > 0 && d.fields.any(),
                        egui::Button::new(format!("套用到 {n} 张")),
                    )
                    .clicked()
                {
                    apply = Some((sample.clone(), paths));
                }
                if self.grade.can_undo() {
                    undo = ui.button("撤销上次批量调色").clicked();
                }
                cancel = ui.button("取消").clicked();
            });
        });
        if let Some((sample, paths)) = apply {
            self.apply_grade(&sample, d.fields, paths);
        } else if undo {
            self.undo_grade();
        } else if !cancel && !modal.should_close() {
            self.grade.dialog = Some(d);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_grade_keeps_destination_framing_and_later_review() {
        let original = Edits {
            turns: 1,
            crop: [0.1, 0.1, 0.2, 0.2],
            label: 5,
            rating: 4,
            ..Default::default()
        };
        let sample = Edits {
            ev: 0.75,
            saturation: 0.3,
            denoise: 0.5,
            turns: 2,
            ..Default::default()
        };
        let after = tone().apply(original, sample);
        assert_eq!(
            after,
            Edits {
                ev: 0.75,
                saturation: 0.3,
                denoise: 0.5,
                ..original
            }
        );
        let now = Edits {
            rating: 3,
            label: 7,
            turns: 3,
            ..after
        };
        assert_eq!(
            reverse(tone(), sample, original, now, true, true),
            Some(Edits {
                rating: 3,
                label: 7,
                turns: 3,
                ..original
            })
        );
        assert!(reverse(tone(), sample, original, Edits { ev: 1., ..now }, true, true).is_none());
        assert!(
            reverse(
                tone(),
                sample,
                original,
                Edits {
                    protected: true,
                    ..now
                }, true, true
            )
            .is_none()
        );
    }

    #[test]
    fn raster_batch_undo_uses_actually_applied_denoise_state() {
        let sample = Edits {
            ev: 1.,
            ai_denoise: 50,
            ai_detail: 15,
            ai_last_amount: 50,
            ..Default::default()
        };
        let before = Edits {
            ev: -0.5,
            ..Default::default()
        };
        let mut applied = tone().apply(before, sample);
        applied.ai_denoise = 0;
        applied.ai_detail = 0;
        applied.ai_last_amount = 0;
        assert_eq!(reverse(tone(), applied, before, applied, true, false), Some(before));
    }
    #[test]
    fn cross_domain_grade_undo_keeps_later_raw_authoring() {
        let original = Edits { ev: -0.5, native_wb: 4, native_kelvin: 3700, ..Default::default() };
        let sample = Edits { ev: 1., native_wb: 4, native_kelvin: 6500, ..Default::default() };
        let mut applied = tone().apply(original, sample);
        catalog::preserve_raw_authoring(&original, &mut applied, Some(false), true);
        assert_eq!(applied.native_kelvin, 3700);
        let now = Edits { native_kelvin: 4800, ..applied };
        assert_eq!(reverse(tone(), applied, original, now, false, true),
                   Some(Edits { native_kelvin: 4800, ..original }));
    }

    #[test]
    fn exposure_only_undo_keeps_subsequent_color_edits() {
        let fields = PasteFields {
            exposure: true,
            ..Default::default()
        };
        let sample = Edits {
            ev: 1.5,
            ..Default::default()
        };
        let original = Edits {
            ev: -0.5,
            disabled_groups: 4,
            ..Default::default()
        };
        let now = Edits {
            contrast: 0.4,
            ..fields.apply(original, sample)
        };
        assert_eq!(
            reverse(fields, sample, original, now, true, true),
            Some(Edits {
                contrast: 0.4,
                ..original
            })
        );
    }
}

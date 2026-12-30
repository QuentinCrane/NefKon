use super::*;
use nefkon_core::nikon::sync::MovePlan;

type Moves = Vec<(PathBuf, PathBuf)>;
struct Row {
    source: PathBuf,
    plan: Result<Box<MovePlan>, String>,
    selected: bool,
    confirmed: bool,
    keep: bool,
}
impl Row {
    fn show(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        let name = self.source.display().to_string();
        match &self.plan {
            Err(e) => {
                ui.label(name);
                ui.colored_label(Color32::LIGHT_RED, format!("跳过 · {e}"));
            }
            Ok(plan) => {
                ui.checkbox(&mut self.selected, name);
                if self.selected
                    && let Some(path) = plan.sidecar()
                {
                    ui.checkbox(&mut self.confirmed, format!("同时移动 {}", path.display()));
                    if let Some(scope) = plan.linked_scope() {
                        ui.checkbox(&mut self.keep, format!("保留同步关联 · {}", scope.title()));
                    }
                }
            }
        }
    }
    fn ready(&self) -> bool {
        !self.selected
            || self.plan.as_ref().is_ok_and(|p| {
                (p.sidecar().is_none() || self.confirmed)
                    && (p.linked_scope().is_none() || self.keep)
            })
    }
}
enum Event {
    Progress(usize),
    Reviewed(Vec<Row>),
    Moved(PathBuf, PathBuf),
    Failed(String),
    Finished,
}
#[derive(Default)]
pub(super) struct Batch {
    paths: Vec<PathBuf>,
    root: Option<PathBuf>,
    folder: String,
    rows: Vec<Row>,
    worker: Option<Receiver<Event>>,
    stop: Arc<AtomicBool>,
    moving: bool,
    count: usize,
    total: usize,
    moved: Moves,
    errors: Vec<String>,
}
impl Utility {
    pub fn batch_move(&mut self, paths: Vec<PathBuf>, root: Option<PathBuf>) {
        self.batch = Some(Batch {
            paths,
            root,
            ..Default::default()
        });
    }
}

fn review(
    paths: Vec<PathBuf>,
    root: Option<&Path>,
    folder: &Path,
    stop: &AtomicBool,
    tx: &Sender<Event>,
) {
    let mut names = HashMap::new();
    let key = |p: &Path| {
        p.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_uppercase()
    };
    for p in &paths {
        *names.entry(key(p)).or_insert(0usize) += 1;
    }
    let mut rows = Vec::new();
    for source in paths {
        if stop.load(Ordering::Acquire) || tx.send(Event::Progress(rows.len() + 1)).is_err() {
            return;
        }
        let plan = if names[&key(&source)] > 1 {
            Err("选中照片中存在同名文件，请分开移动。".to_owned())
        } else {
            MovePlan::inspect(root, &source, folder)
                .map(Box::new)
                .map_err(|e| e.to_string())
        };
        rows.push(Row {
            source,
            selected: plan.is_ok(),
            plan,
            confirmed: false,
            keep: false,
        });
    }
    let _ = tx.send(Event::Reviewed(rows));
}

fn commit(rows: Vec<Row>, stop: &AtomicBool, tx: &Sender<Event>) {
    for (i, row) in rows.into_iter().filter(|r| r.selected).enumerate() {
        if stop.load(Ordering::Acquire) || tx.send(Event::Progress(i + 1)).is_err() {
            break;
        }
        let outcome = row
            .plan
            .and_then(|p| p.commit(row.confirmed, row.keep).map_err(|e| e.to_string()));
        let event = match outcome {
            Ok(to) => Event::Moved(row.source, to),
            Err(e) => Event::Failed(format!("{} · {e}", row.source.display())),
        };
        if tx.send(event).is_err() {
            break;
        }
    }
    let _ = tx.send(Event::Finished);
}
impl Batch {
    pub(super) fn single(
        source: PathBuf,
        task: impl FnOnce() -> Result<PathBuf, String> + Send + 'static,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let paths = vec![source.clone()];
        thread::spawn(move || {
            let event = match task() {
                Ok(target) => Event::Moved(source, target),
                Err(error) => Event::Failed(error),
            };
            let _ = tx.send(event);
            let _ = tx.send(Event::Finished);
        });
        Self {
            paths,
            worker: Some(rx),
            moving: true,
            total: 1,
            ..Default::default()
        }
    }

    pub(super) fn running(&self) -> bool {
        self.worker.is_some()
    }
    fn start(&mut self, moving: bool) {
        self.stop.store(false, Ordering::Release);
        let (tx, rx) = mpsc::channel();
        self.worker = Some(rx);
        self.moving = moving;
        self.count = 0;
        let stop = self.stop.clone();
        if moving {
            let rows = std::mem::take(&mut self.rows);
            self.total = rows.iter().filter(|r| r.selected).count();
            thread::spawn(move || commit(rows, &stop, &tx));
        } else {
            self.total = self.paths.len();
            let paths = self.paths.clone();
            let root = self.root.clone();
            let folder = PathBuf::from(&self.folder);
            thread::spawn(move || review(paths, root.as_deref(), &folder, &stop, &tx));
        }
    }
    pub(super) fn show(&mut self, ctx: &Context) -> Option<(String, Moves)> {
        while let Some(rx) = &self.worker {
            match rx.try_recv() {
                Ok(Event::Progress(n)) => self.count = n,
                Ok(Event::Reviewed(rows)) => {
                    if self.stop.load(Ordering::Acquire) {
                        return Some(("已停止检查，未移动照片。".into(), vec![]));
                    }
                    self.rows = rows;
                    self.worker = None;
                }
                Ok(Event::Moved(a, b)) => self.moved.push((a, b)),
                Ok(Event::Failed(s)) => self.errors.push(s),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) if !self.moving => {
                    let message = if self.stop.load(Ordering::Acquire) {
                        "已停止检查，未移动照片。"
                    } else {
                        "检查中断，未移动照片。"
                    };
                    return Some((message.into(), vec![]));
                }
                result => {
                    if result.is_err() && !self.stop.load(Ordering::Acquire) {
                        self.errors.push("任务意外中断，请核对新旧路径。".into());
                    }
                    if self.paths.len() == 1 {
                        let summary = match self.moved.first() {
                            Some((_, path)) => format!("已移动：{}", path.display()),
                            None => format!("移动失败：{}", self.errors.join("\n")),
                        };
                        return Some((summary, std::mem::take(&mut self.moved)));
                    }
                    let summary = format!(
                        "已移动 {} 张，共选中 {} 张，失败 {} 张，跳过或未执行 {} 张",
                        self.moved.len(),
                        self.paths.len(),
                        self.errors.len(),
                        self.paths
                            .len()
                            .saturating_sub(self.moved.len() + self.errors.len())
                    );
                    self.errors.insert(0, summary);
                    return Some((self.errors.join("\n"), std::mem::take(&mut self.moved)));
                }
            }
        }
        let cancel = egui::Modal::new(egui::Id::new("batch-move"))
            .show(ctx, |ui| {
                crate::motion::popup_entry(ui);
                self.controls(ctx, ui)
            })
            .inner;
        cancel.then(|| (String::new(), vec![]))
    }

    fn controls(&mut self, ctx: &Context, ui: &mut egui::Ui) -> bool {
        ui.set_width(530_f32.min(ctx.content_rect().width() * 0.85));
        ui.heading(format!("移动 {} 张照片", self.paths.len()));
        if self.running() {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
            if let [path] = self.paths.as_slice() {
                ui.spinner();
                ui.label(format!("正在移动并核对文件 {}", path.display()));
                return false;
            }
            let verb = if self.moving {
                "正在移动"
            } else {
                "正在检查"
            };
            ui.label(format!("{verb} {} / {}", self.count, self.total));
            ui.add(egui::ProgressBar::new(
                self.count as f32 / self.total.max(1) as f32,
            ));
            if self.stop.load(Ordering::Acquire) {
                ui.label("正在停止，已移动的照片保留在目标文件夹。");
            } else if ui.button("完成当前照片后停止").clicked() {
                self.stop.store(true, Ordering::Release);
            }
            return false;
        }
        if self.rows.is_empty() {
            ui.label("输入已有文件夹的完整路径。检查阶段不会移动照片。");
            #[cfg(windows)]
            ui.weak("跨分区移动会先复制并校验文件，请预留足够空间。");
            text_input(
                ui,
                egui::Id::new("move-destination"),
                "移动目标文件夹",
                &mut self.folder,
            );
            let dir = Path::new(&self.folder);
            if ui
                .add_enabled(dir.is_absolute(), egui::Button::new("检查移动目标"))
                .clicked()
            {
                self.start(false);
            }
        } else {
            ui.label(format!("移至 {}", self.folder));
            ui.weak("请先在工坊保存并切换到其他照片。重名或受保护的照片会跳过，已完成的移动不会自动撤销。");
            egui::ScrollArea::vertical()
                .max_height(ctx.content_rect().height() * 0.45)
                .show(ui, |ui| {
                    for (i, row) in self.rows.iter_mut().enumerate() {
                        ui.push_id(i, |ui| row.show(ui));
                    }
                });
            let n = self.rows.iter().filter(|r| r.selected).count();
            let ready = n > 0 && self.rows.iter().all(Row::ready);
            ui.horizontal(|ui| {
                let confirm = egui::Button::new(format!("确认移动 {n} 张"));
                if ui.add_enabled(ready, confirm).clicked() {
                    self.start(true);
                }
                if ui.button("重新选择目标").clicked() {
                    self.rows.clear();
                }
            });
        }
        !self.running() && ui.button("取消移动").clicked()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn inspect(paths: Vec<PathBuf>, folder: &Path) -> Vec<Row> {
        let (tx, rx) = mpsc::channel();
        review(paths, None, folder, &AtomicBool::new(false), &tx);
        rx.try_iter()
            .find_map(|e| {
                if let Event::Reviewed(rows) = e {
                    Some(rows)
                } else {
                    None
                }
            })
            .unwrap()
    }

    #[test]
    fn batch_rechecks_sources_and_destinations_and_continues_after_conflict() {
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("已选");
        fs::create_dir(&folder).unwrap();
        let paths: Vec<_> = [
            "changed.jpg",
            "taken.jpg",
            "ok.jpg",
            "skip.jpg",
            "recipe.jpg",
        ]
        .map(|n| d.path().join(n))
        .into();
        for path in &paths {
            fs::write(path, b"original").unwrap();
        }
        let mut rows = inspect(paths.clone(), &folder);
        assert!(rows.iter().all(|r| r.selected && r.ready()));
        rows[3].selected = false;
        fs::write(&paths[0], b"replaced").unwrap();
        fs::write(folder.join("taken.jpg"), b"foreign").unwrap();
        nefkon_core::recipe::save(&paths[4], &Default::default(), Edits::default()).unwrap();
        let (tx, rx) = mpsc::channel();
        commit(rows, &AtomicBool::new(false), &tx);
        let mut failed = 0;
        let mut moved = vec![];
        for event in rx.try_iter() {
            match event {
                Event::Failed(_) => failed += 1,
                Event::Moved(a, b) => moved.push((a, b)),
                _ => {}
            }
        }
        assert_eq!(failed, 3);
        assert_eq!(moved, [(paths[2].clone(), folder.join("ok.jpg"))]);
        assert_eq!(fs::read(folder.join("taken.jpg")).unwrap(), b"foreign");
        assert_eq!(fs::read(&paths[0]).unwrap(), b"replaced");
        for i in [1, 3, 4] {
            assert_eq!(fs::read(&paths[i]).unwrap(), b"original");
        }
    }

    #[test]
    fn batch_skips_both_duplicate_names_and_respects_stop() {
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("dest");
        fs::create_dir(&folder).unwrap();
        let paths = vec![
            d.path().join("a/file.NEF"),
            d.path().join("b/FILE.nef"),
            d.path().join("c/img.jpg"),
        ];
        for path in &paths {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"original").unwrap();
        }
        let rows = inspect(paths.clone(), &folder);
        assert!(!rows[0].selected && !rows[1].selected && rows[2].selected);
        let (tx, _rx) = mpsc::channel();
        commit(rows, &AtomicBool::new(true), &tx);
        assert!(paths.iter().all(|p| p.exists()));
        assert_eq!(fs::read_dir(folder).unwrap().count(), 0);
    }
}

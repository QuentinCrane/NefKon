//! Folder navigation and background inventory of the active directory's descendants.
use super::*;
use nefkon_core::{nikon, recipe};
use std::sync::mpsc;

#[derive(Default)]
pub(super) struct Browser {
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    scan: Option<Scan>,
    recursive: bool,
}

struct Scan {
    _ticket: Arc<()>,
    receiver: mpsc::Receiver<Result<Photos, String>>,
    reload_at: Option<std::time::Instant>,
}

#[derive(Default)]
pub(super) struct Photos {
    paths: Vec<PathBuf>,
    edits: HashMap<PathBuf, Edits>,
    snapshots: HashMap<PathBuf, recipe::Snapshot>,
    read: usize,
    failed: usize,
    errors: Vec<String>,
}

impl Photos {
    pub(super) fn read(paths: Vec<PathBuf>) -> Self {
        Self::load(paths, || false).expect("synchronous load cannot be cancelled")
    }

    fn load(paths: Vec<PathBuf>, cancelled: impl Fn() -> bool) -> Option<Self> {
        let mut result = Self::default();
        for path in &paths {
            if cancelled() {
                return None;
            }
            if let Some(record) = nikon::sidecar_for(path)
                && record.is_file()
            {
                match nikon::read(&record) {
                    Ok(fields) => {
                        let (rating, label) = fields.selection();
                        result.edits.insert(
                            path.clone(),
                            Edits {
                                rating: rating.unwrap_or(0),
                                label,
                                ev: fields
                                    .exposure_ev
                                    .filter(|v| (-5.0..=5.0).contains(v))
                                    .unwrap_or_default(),
                                ..Default::default()
                            },
                        );
                        result.read += 1;
                    }
                    Err(_) => result.failed += 1,
                }
            }
            match recipe::load(path) {
                Ok((snapshot, edit)) => {
                    result.snapshots.insert(path.clone(), snapshot);
                    if let Some(edit) = edit {
                        result.edits.insert(path.clone(), edit);
                    }
                }
                Err(e) => result.errors.push(format!("{}: {e}", path.display())),
            }
        }
        result.paths = paths;
        Some(result)
    }

    pub(super) fn apply(self, workspace: &mut Workspace) {
        if self.read + self.failed > 0 {
            workspace.status = format!(
                "只读检查 {} 份尼康记录，失败 {} 份。仅载入可识别的曝光、评级与颜色标签。",
                self.read, self.failed
            );
        }
        if !self.errors.is_empty() {
            workspace.status =
                format!("部分独立记录无法读取，禁止覆盖：{}", self.errors.join("；"));
        }
        workspace.edits.extend(self.edits);
        workspace.snapshots.extend(self.snapshots);
        workspace.files.extend(self.paths);
        let missing = workspace
            .files
            .iter()
            .filter(|p| !workspace.thumbs.contains_key(*p))
            .cloned()
            .collect::<Vec<_>>();
        workspace.jobs.folder(&missing);
    }
}

impl Browser {
    pub(super) fn cancel(&mut self) {
        self.scan = None;
        self.recursive = false;
    }
    pub(super) fn visit(&mut self, from: &Path, to: &Path) {
        self.cancel();
        if !from.as_os_str().is_empty() && from != to {
            self.back.push(from.to_owned());
            self.forward.clear();
        }
    }
    pub(super) fn scanning(&self) -> bool {
        self.scan.is_some()
    }

    pub(super) fn recursive(&self) -> bool {
        self.recursive || self.scan.is_some()
    }
}

impl Workspace {
    fn browse_history(&mut self, forward: bool) {
        let destination = if forward {
            &self.browser.forward
        } else {
            &self.browser.back
        };
        let Some(path) = destination.last().cloned() else {
            return;
        };
        let previous = self.current_dir.clone();
        let mut back = std::mem::take(&mut self.browser.back);
        let mut next = std::mem::take(&mut self.browser.forward);
        self.open(path.clone());
        if self.current_dir == path {
            if forward {
                next.pop();
                back.push(previous);
            } else {
                back.pop();
                next.push(previous);
            }
        }
        self.browser.back = back;
        self.browser.forward = next;
    }

    pub(super) fn start_subfolders(&mut self, ctx: &Context, reload: bool) {
        if self.active_album.is_some() || (!reload && self.browser.recursive()) {
            return;
        }
        let root = self.current_dir.clone();
        let ticket = Arc::new(());
        let weak = Arc::downgrade(&ticket);
        let (sender, receiver) = mpsc::channel();
        self.browser.scan = Some(Scan {
            _ticket: ticket,
            receiver,
            reload_at: reload.then_some(self.changed),
        });
        self.status = "正在读取子文件夹…".into();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let cancelled = || weak.strong_count() == 0;
            let result = nefkon_core::ingest::inventory_until(&root, true, cancelled)
                .map_err(|error| error.to_string())
                .and_then(|paths| {
                    let files = paths
                        .into_iter()
                        .filter(|p| reload || p.components().count() > 1)
                        .map(|p| root.join(p))
                        .collect();
                    Photos::load(files, cancelled).ok_or_else(|| "已取消".into())
                });
            if sender.send(result).is_ok() {
                ctx.request_repaint();
            }
        });
    }

    pub(super) fn poll_subfolders(&mut self) {
        let Some(scan) = self.browser.scan.as_ref() else {
            return;
        };
        let result = match scan.receiver.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("读取任务意外结束".into()),
            Ok(result) => result,
        };
        let reload_at = self.browser.scan.take().and_then(|s| s.reload_at);
        match result {
            Ok(photos) => {
                if let Some(stamp) = reload_at {
                    // Keep the current gallery live until all records have been read. Never
                    // replace edits made during an asynchronous refresh with an old snapshot.
                    if stamp != self.changed || !self.dirty.is_empty() {
                        self.status = "刷新期间照片发生编辑，已保留更改。请重新刷新。".into();
                        return;
                    }
                    self.culling = None;
                    self.files.clear();
                    self.edits.clear();
                    self.snapshots.clear();
                    self.history.clear();
                    self.thumbs.clear();
                    self.reference = None;
                    self.compare_view = None;
                    self.tree.select(&self.current_dir);
                    self.status = format!(
                        "已刷新当前文件夹及子文件夹，共 {} 张照片",
                        photos.paths.len()
                    );
                } else {
                    self.status = format!("子文件夹中找到 {} 张照片", photos.paths.len());
                }
                photos.apply(self);
                self.browser.recursive = true;
                self.refresh();
                if reload_at.is_some()
                    && let Some(path) = self.selected.clone()
                {
                    self.select(Some(path));
                }
            }
            Err(e) => self.status = format!("无法读取子文件夹，保留当前图库：{e}"),
        }
    }

    pub(super) fn stop_subfolders(&mut self) {
        if self.browser.scan.is_some() && !self.browser.recursive {
            self.browser.cancel();
            self.status = "已取消读取子文件夹".into();
            return;
        }
        if !self.flush() {
            return;
        }
        self.browser.cancel();
        let root = self.current_dir.as_path();
        self.culling = None;
        self.files.retain(|p| p.parent() == Some(root));
        self.edits.retain(|p, _| p.parent() == Some(root));
        self.snapshots.retain(|p, _| p.parent() == Some(root));
        self.thumbs.retain(|p, _| p.parent() == Some(root));
        self.history.retain(|p, _| p.parent() == Some(root));
        self.reference = None;
        self.compare_view = None;
        self.jobs.folder(&self.files);
        self.refresh();
        self.status = "仅显示当前目录".into();
    }

    pub(super) fn toggle_favorite(&mut self, folder: PathBuf) {
        if folder.as_os_str().is_empty() {
            return;
        }
        let Some(path) = self.preference_path.as_ref() else {
            self.status = "无独立收藏夹配置目录".into();
            return;
        };
        let adding = !self.favorites.contains(&folder);
        match nefkon_core::preferences::update_favorite(path, &folder, adding) {
            Ok(favorites) => {
                self.favorites = favorites;
                if adding {
                    self.favorites_open = true;
                }
                self.status = format!(
                    "{}收藏夹：{}",
                    if adding { "已添加到" } else { "已移出" },
                    folder.display()
                );
            }
            Err(e) => self.status = format!("收藏夹保存失败：{e}"),
        }
    }

    pub(super) fn browser_menu(&mut self, ui: &mut Ui) {
        let dir = self.active_album.is_none() && !self.current_dir.as_os_str().is_empty();
        ui.menu_button("浏览文件夹", |ui| {
            if ui
                .add_enabled(!self.browser.back.is_empty(), egui::Button::new("后退"))
                .clicked()
            {
                self.browse_history(false);
                ui.close();
            }
            if ui
                .add_enabled(!self.browser.forward.is_empty(), egui::Button::new("前进"))
                .clicked()
            {
                self.browse_history(true);
                ui.close();
            }
            if ui
                .add_enabled(
                    self.current_dir.parent().is_some(),
                    egui::Button::new("上一级文件夹"),
                )
                .clicked()
                && let Some(parent) = self.current_dir.parent()
            {
                self.open(parent.to_owned());
                ui.close();
            }
        });
        let favorite = self.favorites.contains(&self.current_dir);
        if ui
            .add_enabled(
                dir,
                egui::Button::new(if favorite {
                    "从收藏夹移除"
                } else {
                    "添加到收藏夹"
                }),
            )
            .clicked()
        {
            self.toggle_favorite(self.current_dir.clone());
            ui.close();
        }
        let mut pick = None;
        ui.menu_button("收藏夹", |ui| {
            if self.favorites.is_empty() {
                ui.weak("尚未收藏");
            }
            for path in &self.favorites {
                if ui
                    .selectable_label(path == &self.current_dir, path.display().to_string())
                    .clicked()
                {
                    pick = Some(path.clone());
                    ui.close();
                }
            }
        });
        if let Some(path) = pick {
            self.open(path);
        }
        ui.separator();
        if ui
            .add_enabled(dir, egui::Button::new("新建文件夹 Ctrl+N"))
            .clicked()
        {
            self.utility.new_folder(&self.current_dir);
            ui.close();
        }
        if ui
            .add_enabled(dir, egui::Button::new("在资源管理器中查看"))
            .clicked()
        {
            self.open_explorer();
            ui.close();
        }
        let mut recursive = self.browser.recursive();
        if ui
            .add_enabled(
                dir,
                egui::Checkbox::new(&mut recursive, "显示子文件夹中的文件"),
            )
            .changed()
        {
            if recursive {
                self.start_subfolders(ui.ctx(), false);
            } else {
                self.stop_subfolders();
            }
            ui.close();
        }
        ui.separator();
        if ui
            .add_enabled(
                self.selected.is_some() && self.marked.len() <= 1,
                egui::Button::new("重命名照片 F2"),
            )
            .clicked()
        {
            self.rename_current();
            ui.close();
        }
        if ui
            .add_enabled(
                self.selected.is_some(),
                egui::Button::new("复制选中照片到文件夹"),
            )
            .clicked()
        {
            if self.flush() {
                self.utility.copy(self.marked_paths());
            }
            ui.close();
        }
        if ui.button("清除全部筛选").clicked() {
            self.clear_filters();
            ui.close();
        }
    }
}

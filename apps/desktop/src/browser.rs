//! Folder navigation and background inventory of the active directory's descendants.
use super::*;
use nefkon_core::{nikon, recipe};
use std::sync::{atomic::AtomicUsize, mpsc};

#[derive(Default)]
pub(super) struct Browser {
    repaint: Context,
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    scan: Option<Scan>,
    opening: Option<Opening>,
    recursive: bool,
    listing: Option<Listing>,
}

pub(super) type FolderContents = (PathBuf, Vec<PathBuf>, Option<PathBuf>);

// Filtering automatic discovery must never discard an explicitly open photo.
// Check it on the background listing thread and do not traverse hidden folders
// or follow links just because they happen to be listed in the previous view.
pub(super) fn include_explicit_dot_photos(
    root: &Path,
    files: &mut Vec<PathBuf>,
    explicit: impl IntoIterator<Item = PathBuf>,
) {
    let mut added = false;
    for path in explicit {
        if path.parent() == Some(root)
            && path.file_name().is_some_and(catalog::is_dot_hidden_name)
            && catalog::is_photo(&path)
            && std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file())
            && !files.contains(&path)
        {
            files.push(path);
            added = true;
        }
    }
    if added {
        files.sort();
    }
}

struct Listing {
    dir: PathBuf,
    receiver: mpsc::Receiver<std::result::Result<FolderContents, (String, bool)>>,
    started: std::time::Instant,
    history: Option<bool>,
    restore: Option<(Option<PathBuf>, HashSet<PathBuf>)>,
}

struct Opening {
    _ticket: Arc<()>,
    receiver: mpsc::Receiver<Photos>,
    total: usize,
    progress: Arc<AtomicUsize>,
    focus: Option<PathBuf>,
    marked: HashSet<PathBuf>,
}

struct Scan {
    _ticket: Arc<()>,
    receiver: mpsc::Receiver<Result<Photos, (String, bool)>>,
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
        Self::load(paths, || false, None).expect("synchronous load cannot be cancelled")
    }

    fn load(
        paths: Vec<PathBuf>,
        cancelled: impl Fn() -> bool + Sync,
        progress: Option<&AtomicUsize>,
    ) -> Option<Self> {
        #[cfg(windows)]
        if paths.len() >= 128
            && !cancelled()
            && Self::has_sidecars(&paths, &cancelled)
            && let Some(pool) = Self::inventory_pool()
        {
            return Self::load_parallel(paths, &cancelled, progress, pool);
        }
        let mut result = Self::load_serial(&paths, &cancelled, progress)?;
        result.paths = paths;
        Some(result)
    }

    #[cfg(windows)]
    fn has_sidecars(paths: &[PathBuf], cancelled: &impl Fn() -> bool) -> bool {
        let mut folders = HashSet::new();
        let mut previous = None;
        for (index, path) in paths.iter().enumerate() {
            if index.is_multiple_of(32) && cancelled() {
                return false;
            }
            let parent = path.parent().unwrap_or(Path::new(""));
            if previous == Some(parent) {
                continue;
            }
            previous = Some(parent);
            if folders.insert(parent)
                && ["NefKon Edits", "NKSC_PARAM"]
                    .iter()
                    .any(|name| parent.join(name).try_exists().unwrap_or(true))
            {
                return true;
            }
        }
        false
    }

    #[cfg(windows)]
    fn inventory_pool() -> Option<&'static rayon::ThreadPool> {
        static POOL: std::sync::OnceLock<Option<rayon::ThreadPool>> = std::sync::OnceLock::new();
        POOL.get_or_init(|| {
            let threads = std::thread::available_parallelism()
                .map_or(1, |n| n.get())
                .min(3);
            (threads > 1)
                .then(|| {
                    rayon::ThreadPoolBuilder::new()
                        .num_threads(threads)
                        .thread_name(|i| format!("nefkon-catalog-{i}"))
                        .build()
                        .ok()
                })
                .flatten()
        })
        .as_ref()
    }

    #[cfg(windows)]
    fn load_parallel(
        paths: Vec<PathBuf>,
        cancelled: &(impl Fn() -> bool + Sync),
        progress: Option<&AtomicUsize>,
        pool: &rayon::ThreadPool,
    ) -> Option<Self> {
        use rayon::prelude::*;
        let parts = pool.install(|| {
            paths
                .par_chunks(64)
                .map(|chunk| {
                    let result = Self::load_serial(chunk, cancelled, None)?;
                    if let Some(done) = progress {
                        done.fetch_add(chunk.len(), Ordering::Relaxed);
                    }
                    Some(result)
                })
                .collect::<Vec<_>>()
        });
        if cancelled() {
            return None;
        }
        let mut result = Self::default();
        for part in parts {
            let part = part?;
            result.edits.extend(part.edits);
            result.snapshots.extend(part.snapshots);
            result.read += part.read;
            result.failed += part.failed;
            result.errors.extend(part.errors);
        }
        result.paths = paths;
        Some(result)
    }

    fn load_serial(
        paths: &[PathBuf],
        cancelled: &impl Fn() -> bool,
        progress: Option<&AtomicUsize>,
    ) -> Option<Self> {
        let mut result = Self::default();
        // Only skip known absent directories. Saving always rechecks the snapshot.
        let mut folders = HashMap::new();
        let mut recipe_readers = HashMap::new();
        for (i, path) in paths.iter().enumerate() {
            if let Some(done) = progress
                && i.is_multiple_of(32)
            {
                done.store(i, Ordering::Relaxed);
            }
            if cancelled() {
                return None;
            }
            let parent = path.parent().unwrap_or(Path::new(""));
            let (nikon_records, recipes) = *folders.entry(parent).or_insert_with(|| {
                let possible = |name: &str| parent.join(name).try_exists().unwrap_or(true);
                (possible("NKSC_PARAM"), possible("NefKon Edits"))
            });
            if nikon_records
                && let Some(record) = nikon::sidecar_for(path)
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
            if !recipes {
                result
                    .snapshots
                    .insert(path.clone(), recipe::Snapshot::default());
                continue;
            }
            let reader = recipe_readers
                .entry(parent.to_owned())
                .or_insert_with(|| recipe::FolderReader::new(parent).map_err(|e| e.to_string()));
            match reader
                .as_ref()
                .map_err(|e| e.clone())
                .and_then(|reader| reader.load(path).map_err(|e| e.to_string()))
            {
                Ok((snapshot, edit)) => {
                    result.snapshots.insert(path.clone(), snapshot);
                    if let Some(edit) = edit {
                        result.edits.insert(path.clone(), edit);
                    }
                }
                Err(e) => result.errors.push(format!("{}: {e}", path.display())),
            }
        }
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
            let preview = self
                .errors
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join("；");
            workspace.status = if self.errors.len() > 3 {
                format!(
                    "部分独立记录无法读取，禁止覆盖：{preview} 等 {} 项",
                    self.errors.len()
                )
            } else {
                format!("部分独立记录无法读取，禁止覆盖：{preview}")
            };
        }
        if workspace.files.is_empty() {
            workspace.edits = self.edits;
            workspace.snapshots = self.snapshots;
            workspace.files.replace(self.paths);
        } else {
            workspace.edits.extend(self.edits);
            workspace.snapshots.extend(self.snapshots);
            workspace.files.extend(self.paths);
        }
    }
}

impl Browser {
    pub(super) fn new(ctx: &Context) -> Self {
        Self {
            repaint: ctx.clone(),
            ..Default::default()
        }
    }
    pub(super) fn cancel(&mut self) {
        self.listing = None;
        self.opening = None;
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
    pub(super) fn opening(&self) -> bool {
        if self.listing.is_some() {
            return true;
        }
        self.opening.is_some()
    }

    pub(super) fn progress(&self) -> Option<(usize, usize)> {
        self.opening
            .as_ref()
            .map(|task| (task.progress.load(Ordering::Relaxed), task.total))
    }

    pub(super) fn restore_after_open(
        &mut self,
        focus: &Option<PathBuf>,
        marked: &HashSet<PathBuf>,
    ) {
        if let Some(listing) = &mut self.listing {
            listing.restore = Some((focus.clone(), marked.clone()));
        }
        if let Some(task) = &mut self.opening {
            task.focus.clone_from(focus);
            task.marked.clone_from(marked);
        }
    }

    pub(super) fn scanning(&self) -> bool {
        self.opening() || self.scan.is_some()
    }

    pub(super) fn recursive(&self) -> bool {
        self.recursive || self.scan.is_some()
    }
}

impl Workspace {
    // Never expose a half-read set of edits to the inspector or the save path.
    pub(super) fn open_records(&mut self, files: Vec<PathBuf>, focus: Option<PathBuf>) {
        self.filter.clear();
        self.visible.clear();
        self.select(None);
        if files.is_empty() {
            self.finish_open(Photos::read(files), focus);
            return;
        }
        let ticket = Arc::new(());
        let weak = Arc::downgrade(&ticket);
        let (sender, receiver) = mpsc::channel();
        self.status = format!("正在读取 {} 张照片的调整记录…", files.len());
        let progress = Arc::new(AtomicUsize::new(0));
        self.browser.opening = Some(Opening {
            progress: progress.clone(),
            total: files.len(),
            _ticket: ticket,
            receiver,
            focus,
            marked: HashSet::new(),
        });
        let repaint = self.browser.repaint.clone();
        std::thread::spawn(move || {
            if let Some(photos) = Photos::load(files, || weak.strong_count() == 0, Some(&progress))
                && sender.send(photos).is_ok()
            {
                repaint.request_repaint();
            }
        });
    }

    pub(super) fn poll_open(&mut self, ctx: &Context) {
        self.poll_listing(ctx);
        let Some(task) = self.browser.opening.as_ref() else {
            return;
        };
        match task.receiver.try_recv() {
            Err(mpsc::TryRecvError::Empty) => {
                // Completion wakes the GUI immediately. This timer is only
                // for interim progress and unexpected worker disconnection.
                ctx.request_repaint_after(std::time::Duration::from_millis(100))
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.browser.opening = None;
                self.status = "照片读取中断，请重新打开目录".into();
            }
            Ok(photos) => {
                let task = self.browser.opening.take().unwrap();
                self.marked = task.marked;
                self.status = format!("已读取 {} 张照片", photos.paths.len());
                self.finish_open(photos, task.focus);
            }
        }
    }

    fn finish_open(&mut self, photos: Photos, focus: Option<PathBuf>) {
        let view = self.current_view();
        let zoom = self.fixed_zoom_percent;
        photos.apply(self);
        self.refresh_focused(focus.as_deref());
        if view.count() > 0 {
            self.compare_view = None;
            self.set_view(view);
        }
        self.fixed_zoom_percent = zoom;
    }

    pub(super) fn opened_dot_photos(&self) -> Vec<PathBuf> {
        self.files
            .iter()
            .filter(|path| {
                path.parent() == Some(self.current_dir.as_path())
                    && path.file_name().is_some_and(catalog::is_dot_hidden_name)
            })
            .cloned()
            .collect()
    }

    pub(super) fn start_subfolders(&mut self, ctx: &Context, reload: bool) {
        if self.browser.opening()
            || self.active_album.is_some()
            || (!reload && self.browser.recursive())
        {
            return;
        }
        let root = self.current_dir.clone();
        let preserved = if reload {
            self.opened_dot_photos()
        } else {
            Vec::new()
        };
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
                .map_err(|error| {
                    // Only treat the folder as offline when the root itself disappeared,
                    // not when a single transient child directory vanished mid-scan.
                    let missing = !root.exists();
                    (error.to_string(), missing)
                })
                .and_then(|paths| {
                    let mut files = paths
                        .into_iter()
                        .filter(|p| reload || p.components().count() > 1)
                        .map(|p| root.join(p))
                        .collect();
                    include_explicit_dot_photos(&root, &mut files, preserved);
                    Photos::load(files, cancelled, None).ok_or_else(|| ("已取消".into(), false))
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
            Err(mpsc::TryRecvError::Disconnected) => Err(("读取任务意外结束".into(), false)),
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
                    self.grade.reset_folder();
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
            Err((e, missing)) => {
                if missing && !self.current_dir.as_os_str().is_empty() {
                    self.clear_offline_folder(&e);
                } else {
                    self.status = format!("无法读取子文件夹，保留当前图库：{e}");
                }
            }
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
        self.history.retain(|p, _| p.parent() == Some(root));
        self.thumbs.retain(|p| p.parent() == Some(root));
        self.reference = None;
        self.compare_view = None;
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
            super::motion::popup_entry(ui);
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
            super::motion::popup_entry(ui);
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
        if menus::action(ui, dir, "新建文件夹 Ctrl+N") {
            self.utility.new_folder(&self.current_dir);
        }
        if ui
            .add_enabled(
                dir,
                egui::Button::new(if cfg!(target_os = "macos") {
                    "在访达中查看"
                } else {
                    "在资源管理器中查看"
                }),
            )
            .clicked()
        {
            self.open_explorer();
            ui.close();
        }
        let mut recursive = self.browser.recursive();
        if ui
            .add_enabled(
                dir && !self.browser.opening(),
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
        if menus::action(
            ui,
            self.selected.is_some() && self.marked.len() <= 1,
            "重命名照片 F2",
        ) {
            self.rename_current();
        }
        if menus::action(
            ui,
            self.selected.is_some() && !self.utility.busy(),
            "移动照片到文件夹",
        ) {
            self.relocate_current(true);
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

#[test]
fn fresh_folder_fast_path_preserves_existing_and_concurrently_created_recipes() {
    let tmp = tempfile::tempdir().unwrap();
    let first = tmp.path().join("fresh.NEF");
    let other = tmp.path().join("sub").join("existing.NEF");
    let saved = Edits {
        rating: 4,
        ..Default::default()
    };
    recipe::save(&other, &recipe::Snapshot::default(), saved).unwrap();
    let photos = Photos::read(vec![first.clone(), other.clone()]);
    assert_eq!(photos.edits[&other], saved);
    assert!(photos.snapshots[&first].verify(&first).is_ok());
    recipe::save(&first, &recipe::Snapshot::default(), saved).unwrap();
    assert!(photos.snapshots[&first].verify(&first).is_err());
}

#[test]
fn large_folder_open_is_cancellable_and_preserves_focus_filter_and_selection() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let first = dir.path().join("first");
    let last = dir.path().join("last");
    for folder in [&first, &last] {
        std::fs::create_dir(folder).unwrap();
        for i in 0..260 {
            std::fs::write(folder.join(format!("{i:03}.jpg")), []).unwrap();
        }
    }
    let focus = last.join("259.jpg");
    let edit = Edits {
        rating: 5,
        ..Default::default()
    };
    recipe::save(&focus, &Default::default(), edit).unwrap();
    let mut ws = Workspace::new(&ctx, first, Mode::Independent, None);
    assert!(ws.browser.opening() && ws.files.is_empty());
    ws.open(focus.clone());
    ws.set_view(ViewMode::Two);
    let wait = |ws: &mut Workspace| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while ws.browser.opening() {
            ws.poll_open(&ctx);
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(ws.files.len(), 260);
        assert!(ws.files.iter().all(|p| p.starts_with(&last)));
        assert_eq!(ws.selected.as_ref(), Some(&focus));
        assert_eq!(ws.edits[&focus], edit);
    };
    wait(&mut ws);
    assert!(
        ws.compare_view
            .as_ref()
            .unwrap()
            .panes
            .iter()
            .all(|p| p.path.is_some())
    );
    ws.set_view(ViewMode::Grid);
    ws.filter.search = "25".into();
    ws.refresh();
    ws.marked.insert(focus.clone());
    ws.reload_gallery(&ctx);
    wait(&mut ws);
    assert_eq!(ws.filter.search, "25");
    assert_eq!(ws.marked, HashSet::from([focus.clone()]));
}

// A protected, disconnected or slow folder can stall a directory read.
// Keep even the first stat and directory listing off the GUI thread.
impl Workspace {
    pub(super) fn list_directory(&mut self, dir: PathBuf, history: Option<bool>) {
        self.list_directory_preserving(dir, history, Vec::new());
    }

    pub(super) fn list_directory_preserving(
        &mut self,
        dir: PathBuf,
        history: Option<bool>,
        preserved: Vec<PathBuf>,
    ) {
        let (tx, receiver) = mpsc::channel();
        self.browser.opening = None;
        self.browser.scan = None;
        self.browser.listing = Some(Listing {
            dir: dir.clone(),
            receiver,
            history,
            started: std::time::Instant::now(),
            restore: None,
        });
        let repaint = self.browser.repaint.clone();
        std::thread::spawn(move || {
            let result = Self::scan_folder_checked(dir).map(|(root, mut files, focus)| {
                include_explicit_dot_photos(&root, &mut files, preserved);
                (root, files, focus)
            });
            if tx.send(result).is_ok() {
                repaint.request_repaint();
            }
        });
    }

    pub(super) fn browse_history(&mut self, forward: bool) {
        let stack = if forward {
            &self.browser.forward
        } else {
            &self.browser.back
        };
        if let Some(path) = stack.last().cloned()
            && self.flush()
        {
            self.list_directory(path, Some(forward));
        }
    }

    fn poll_listing(&mut self, ctx: &Context) {
        let Some(task) = &self.browser.listing else {
            return;
        };
        let result = match task.receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => {
                // A successful listing wakes the GUI directly. Poll slowly
                // only while the optional cancel/status overlay is pending.
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => Err(("读取目录中断".into(), false)),
        };
        let task = self.browser.listing.take().unwrap();
        let (expanded, files, focus) = match result {
            Ok(contents) => contents,
            Err((err, missing)) => {
                if missing
                    && task.dir == self.current_dir
                    && !self.current_dir.as_os_str().is_empty()
                {
                    self.clear_offline_folder(&err);
                } else {
                    self.status = format!("无法打开目录，请检查路径和访问权限。{err}");
                }
                return;
            }
        };
        // The previous folder stays usable while we wait. Never discard edits
        // made during that time or advance history on a failed open.
        if !self.flush() {
            return;
        }
        if let Some(forward) = task.history {
            self.browser.cancel();
            if forward {
                if self.browser.forward.pop().is_some() && !self.current_dir.as_os_str().is_empty()
                {
                    self.browser.back.push(self.current_dir.clone());
                }
            } else if self.browser.back.pop().is_some() && !self.current_dir.as_os_str().is_empty()
            {
                self.browser.forward.push(self.current_dir.clone());
            }
        } else {
            self.browser.visit(&self.current_dir, &expanded);
        }
        let view = self.current_view();
        let zoom = self.fixed_zoom_percent;
        let filter = self.filter.clone();
        self.reset_folder(expanded);
        self.open_records(files, focus);
        if let Some((selected, marked)) = task.restore {
            self.filter = filter;
            self.browser.restore_after_open(&selected, &marked);
        }
        self.set_view(view);
        self.fixed_zoom_percent = zoom;
    }

    pub(super) fn folder_wait_ui(&mut self, ctx: &Context) {
        let Some(task) = &self.browser.listing else {
            return;
        };
        if task.started.elapsed() < std::time::Duration::from_millis(500) {
            return;
        }
        egui::TopBottomPanel::top("waiting_for_folder").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(if cfg!(target_os = "macos") {
                    "正在读取文件夹。若系统提示访问权限，请选择允许或取消。"
                } else {
                    "正在读取文件夹…"
                });
                if ui.button("取消打开").clicked() {
                    self.browser.listing = None;
                    self.status = "已取消打开文件夹".into();
                }
            });
        });
    }
}

#[test]
fn stalled_directory_does_not_block_or_replace_a_later_selection() {
    let ctx = Context::default();
    let dir = tempfile::tempdir().unwrap();
    let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
    let (tx, receiver) = mpsc::channel();
    ws.browser.listing = Some(Listing {
        dir: dir.path().to_owned(),
        receiver,
        started: std::time::Instant::now() - std::time::Duration::from_secs(2),
        history: None,
        restore: None,
    });
    let _ = ctx.run(Default::default(), |ctx| {
        ws.poll_open(ctx);
        ws.folder_wait_ui(ctx);
    });
    assert!(ws.browser.opening());
    ws.open(dir.path().to_owned());
    assert!(
        tx.send(Ok((PathBuf::from("obsolete"), vec![], None)))
            .is_err()
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while ws.browser.opening() {
        ws.poll_open(&ctx);
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(ws.current_dir, dir.path());
}

#[test]
fn small_folder_startup_is_async_and_history_commits_only_on_success() {
    let root = tempfile::tempdir().unwrap();
    let first = root.path().join("first");
    let second = root.path().join("second");
    std::fs::create_dir(&first).unwrap();
    std::fs::create_dir(&second).unwrap();
    let first_photo = first.join("first.jpg");
    let second_photo = second.join("second.jpg");
    std::fs::write(&first_photo, []).unwrap();
    std::fs::write(&second_photo, []).unwrap();
    let rating = Edits {
        rating: 4,
        ..Default::default()
    };
    recipe::save(&second_photo, &Default::default(), rating).unwrap();
    let ctx = Context::default();
    let mut ws = Workspace::new(&ctx, first.clone(), Mode::Independent, None);
    assert!(
        ws.browser.listing.is_some(),
        "directory is queued before first frame"
    );
    assert!(ws.files.is_empty());
    let wait = |ws: &mut Workspace| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while ws.browser.opening() {
            ws.poll_open(&ctx);
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };
    wait(&mut ws);
    assert_eq!(ws.current_dir, first);
    assert_eq!(ws.selected.as_ref(), Some(&first_photo));

    ws.open(second_photo.clone());
    assert_eq!(
        ws.current_dir, first,
        "keep the existing gallery during listing"
    );
    wait(&mut ws);
    assert_eq!(ws.current_dir, second);
    assert_eq!(ws.selected.as_ref(), Some(&second_photo));
    assert_eq!(ws.edits[&second_photo], rating);
    assert_eq!(ws.browser.back, vec![first.clone()]);

    ws.open(root.path().join("missing"));
    wait(&mut ws);
    assert_eq!(ws.current_dir, second);
    assert_eq!(ws.selected.as_ref(), Some(&second_photo));
    assert_eq!(ws.browser.back, vec![first.clone()]);
    ws.browse_history(false);
    wait(&mut ws);
    assert_eq!(ws.current_dir, first);
    assert_eq!(ws.browser.forward, vec![second.clone()]);
    ws.browse_history(true);
    wait(&mut ws);
    assert_eq!(ws.current_dir, second);
    assert_eq!(ws.selected.as_ref(), Some(&second_photo));
}

#[test]
fn ejected_media_clears_stale_thumbnails_reports_offline_and_recovers_on_same_name_remount() {
    let tmp = tempfile::tempdir().unwrap();
    let card = tmp.path().join("NIKON_Z30");
    std::fs::create_dir(&card).unwrap();
    let a1 = card.join("DSC_0001.jpg");
    let a2 = card.join("DSC_0002.jpg");
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        64,
        48,
        image::Rgb([220, 40, 40]),
    ))
    .save(&a1)
    .unwrap();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        64,
        48,
        image::Rgb([40, 220, 40]),
    ))
    .save(&a2)
    .unwrap();

    let ctx = Context::default();
    let mut ws = Workspace::new(&ctx, card.clone(), Mode::Independent, None);
    let wait_open = |ws: &mut Workspace| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while ws.browser.opening() {
            ws.poll_open(&ctx);
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };
    wait_open(&mut ws);
    assert_eq!(ws.files.len(), 2);

    // Populate thumbnails and viewer preview for card A.
    ws.thumbs
        .plan(&ws.visible, 0..ws.visible.len(), ws.selected.as_deref());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while ws.thumbs.get(&a1).is_none() || ws.canvas.is_none() {
        assert!(std::time::Instant::now() < deadline);
        ws.receive(&ctx);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(ws.thumbs.get(&a1).is_some());
    assert!(ws.canvas.is_some());

    // Simulate ejecting card A, then clicking Refresh.
    std::fs::remove_dir_all(&card).unwrap();
    ws.reload_gallery(&ctx);
    wait_open(&mut ws);
    assert!(ws.files.is_empty(), "ejected card left stale files");
    assert!(
        ws.visible.is_empty(),
        "ejected card left stale visible items"
    );
    assert!(
        ws.thumbs.get(&a1).is_none(),
        "ejected card left stale thumbnail"
    );
    assert!(ws.canvas.is_none(), "ejected card left stale canvas");
    assert!(ws.status.starts_with("无法打开目录"));
    assert!(ws.status.contains("拔出"));

    // Simulate inserting a same-name card B with one different image at the same filename.
    std::fs::create_dir(&card).unwrap();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        80,
        48,
        image::Rgb([40, 60, 230]),
    ))
    .save(&a1)
    .unwrap();
    ws.reload_gallery(&ctx);
    wait_open(&mut ws);
    assert_eq!(&*ws.files, std::slice::from_ref(&a1));
    assert_eq!(ws.selected.as_ref(), Some(&a1));

    // Simulate ejecting card B and trying to view a photo BEFORE clicking Refresh.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while ws.canvas.is_none() {
        assert!(std::time::Instant::now() < deadline);
        ws.receive(&ctx);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    std::fs::remove_dir_all(&card).unwrap();
    ws.request();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while ws.preview_state != PreviewState::Failed {
        assert!(std::time::Instant::now() < deadline);
        ws.receive(&ctx);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(ws.canvas.is_none(), "offline photo must clear stale canvas");
    assert!(
        ws.files.is_empty(),
        "missing card directory must clear stale gallery"
    );
    assert!(
        ws.info.contains("不存在") && ws.info.contains("拔出") && !ws.info.contains("损坏"),
        "unexpected offline info: {}",
        ws.info
    );
}

#[test]
fn stopping_subfolders_evicts_child_thumbnails_while_keeping_root_thumbnails() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("gallery");
    let child = root.join("sub");
    std::fs::create_dir_all(&child).unwrap();
    let root_img = root.join("root.jpg");
    let child_img = child.join("child.jpg");
    let sample = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        32,
        24,
        image::Rgb([100, 150, 200]),
    ));
    sample.save(&root_img).unwrap();
    sample.save(&child_img).unwrap();

    let ctx = Context::default();
    let mut ws = Workspace::new(&ctx, root.clone(), Mode::Independent, None);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while ws.browser.opening() {
        ws.poll_open(&ctx);
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    ws.start_subfolders(&ctx, false);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while ws.browser.scanning() {
        ws.poll_subfolders();
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(ws.visible.len(), 2);
    ws.thumbs
        .plan(&ws.visible, 0..ws.visible.len(), ws.selected.as_deref());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while ws.thumbs.get(&root_img).is_none() || ws.thumbs.get(&child_img).is_none() {
        assert!(std::time::Instant::now() < deadline);
        ws.thumbs.receive(&ctx);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    ws.stop_subfolders();
    assert!(ws.thumbs.get(&root_img).is_some());
    assert!(
        ws.thumbs.get(&child_img).is_none(),
        "subfolder thumbnail must be released when leaving recursive view"
    );
}

#[cfg(all(test, windows))]
fn catalog_fixture(root: &Path, count: usize, stride: usize) -> Vec<PathBuf> {
    std::fs::create_dir_all(root).unwrap();
    let recipe_dir = root.join("NefKon Edits");
    if stride > 0 {
        std::fs::create_dir(&recipe_dir).unwrap();
    }
    let encoded: Vec<_> = (0..5)
        .map(|rating| {
            recipe::encode_toml(Edits {
                rating,
                ev: rating as f32 * 0.25,
                ..Default::default()
            })
            .unwrap()
        })
        .collect();
    let png = image::RgbImage::from_pixel(8, 8, image::Rgb([90, 120, 180]));
    let source = root.join("base.png");
    png.save(&source).unwrap();
    (0..count)
        .map(|i| {
            let photo = root.join(format!("photo-{i:05}.png"));
            std::fs::hard_link(&source, &photo).unwrap();
            if stride > 0 && i.is_multiple_of(stride) {
                std::fs::write(
                    recipe::path_for(&photo).unwrap(),
                    &encoded[i % encoded.len()],
                )
                .unwrap();
            }
            photo
        })
        .collect()
}

#[cfg(all(test, windows))]
fn assert_catalog_equivalent(paths: &[PathBuf], a: &Photos, b: &Photos) {
    assert_eq!(a.edits, b.edits);
    assert_eq!(a.read, b.read);
    assert_eq!(a.failed, b.failed);
    assert_eq!(a.errors, b.errors);
    assert_eq!(b.paths, paths);
    assert_eq!(a.snapshots.len(), b.snapshots.len());
    for path in paths {
        assert_eq!(
            a.snapshots.contains_key(path),
            b.snapshots.contains_key(path)
        );
        if let Some(snapshot) = a.snapshots.get(path) {
            assert!(snapshot.verify(path).is_ok());
            assert!(b.snapshots[path].verify(path).is_ok());
        }
    }
}

#[test]
#[cfg(windows)]
fn ordered_parallel_inventory_preserves_recipes_errors_and_cancellation() {
    let tmp = tempfile::tempdir().unwrap();
    let mut paths = catalog_fixture(&tmp.path().join("dense"), 144, 1);
    paths.extend(catalog_fixture(&tmp.path().join("sparse"), 144, 73));
    paths.extend(catalog_fixture(&tmp.path().join("fresh"), 144, 0));
    for i in [5, 70, 140] {
        std::fs::write(recipe::path_for(&paths[i]).unwrap(), b"invalid TOML !").unwrap();
    }
    let nikon_dir = tmp.path().join("dense").join("NKSC_PARAM");
    std::fs::create_dir(&nikon_dir).unwrap();
    let nikon = r#"<x xmlns:a="http://ns.nikon.com/asteroid/1.0/" xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><a:XMLPackets><rdf:value>PHggeG1sbnM6eG1wPSJodHRwOi8vbnMuYWRvYmUuY29tL3hhcC8xLjAvIiB4bXA6UmF0aW5nPSI1IiB4bXA6TGFiZWw9IkJsdWUiLz4=</rdf:value></a:XMLPackets></x>"#;
    for i in [5, 6] {
        std::fs::write(nikon::sidecar_for(&paths[i]).unwrap(), nikon).unwrap();
    }
    std::fs::write(nikon::sidecar_for(&paths[7]).unwrap(), b"invalid XML").unwrap();
    let corrupt = paths[5].clone();
    let overridden = paths[6].clone();
    paths.reverse();
    paths.push(paths[10].clone());
    let serial = Photos::load_serial(&paths, &|| false, None).unwrap();
    assert_eq!(serial.read, 2);
    assert_eq!(serial.failed, 1);
    assert_eq!(serial.edits[&corrupt].rating, 5);
    assert_eq!(serial.edits[&corrupt].label, 6);
    assert_eq!(serial.edits[&overridden].rating, 1);
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(3)
        .build()
        .unwrap();
    let progress = AtomicUsize::new(0);
    let parallel = Photos::load_parallel(paths.clone(), &|| false, Some(&progress), &pool).unwrap();
    assert_eq!(progress.load(Ordering::Relaxed), paths.len());
    assert_catalog_equivalent(&paths, &serial, &parallel);
    let checks = AtomicUsize::new(0);
    assert!(
        Photos::load_parallel(
            paths.clone(),
            &|| checks.fetch_add(1, Ordering::Relaxed) > 10,
            None,
            &pool
        )
        .is_none()
    );
    assert!(Photos::load(paths, || true, None).is_none());
}

#[test]
#[ignore = "local filesystem benchmark"]
#[cfg(windows)]
fn benchmark_catalog_inventory_file_io() {
    let tmp = tempfile::tempdir().unwrap();
    for (name, stride) in [("dense", 1), ("sparse", 100), ("fresh", 0)] {
        let paths = catalog_fixture(&tmp.path().join(name), 1000, stride);
        let a = Photos::load_serial(&paths, &|| false, None).unwrap();
        let b = Photos::load(paths.clone(), || false, None).unwrap();
        assert_catalog_equivalent(&paths, &a, &b);
        let mut serial = Vec::new();
        let mut optimized = Vec::new();
        for i in 0..6 {
            for parallel in [i % 2 == 0, i % 2 != 0] {
                let input = paths.clone();
                let start = std::time::Instant::now();
                let out = if parallel {
                    Photos::load(input, || false, None).unwrap()
                } else {
                    let mut photos = Photos::load_serial(&input, &|| false, None).unwrap();
                    photos.paths = input;
                    photos
                };
                let elapsed = start.elapsed().as_secs_f64() * 1000.0;
                assert_eq!(out.edits, a.edits);
                if parallel {
                    optimized.push(elapsed);
                } else {
                    serial.push(elapsed);
                }
            }
        }
        println!("catalog {name} serial_ms={serial:?} optimized_ms={optimized:?}");
    }
}

#[test]
fn dot_hidden_explicit_photo_survives_gallery_and_recursive_reload() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join(".explicit-root");
    std::fs::create_dir_all(root.join("child")).unwrap();
    std::fs::create_dir_all(root.join(".hidden-directory")).unwrap();
    let normal = root.join("可见.png");
    let explicit = root.join(".chosen.png");
    let hidden = root.join(".other.png");
    let child = root.join("child/visible.png");
    let hidden_child = root.join(".hidden-directory/ghost.png");
    let image = image::RgbImage::from_pixel(16, 12, image::Rgb([90, 120, 180]));
    for p in [&normal, &explicit, &hidden, &child, &hidden_child] {
        image.save(p).unwrap();
    }
    let (_, files, focus) = Workspace::scan_folder(root.clone()).unwrap();
    assert_eq!(files.as_slice(), std::slice::from_ref(&normal));
    assert!(focus.is_none());
    let (_, files, focus) = Workspace::scan_folder(explicit.clone()).unwrap();
    assert_eq!(files.len(), 2);
    assert!(files.contains(&explicit));
    assert_eq!(focus, Some(explicit.clone()));
    let saved = Edits {
        rating: 4,
        ..Default::default()
    };
    recipe::save(&explicit, &Default::default(), saved).unwrap();
    let ctx = Context::default();
    let mut ws = Workspace::new(&ctx, explicit.clone(), Mode::Independent, None);
    let wait_open = |ws: &mut Workspace| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
        while ws.browser.opening() {
            ws.poll_open(&ctx);
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
    };
    let wait_scan = |ws: &mut Workspace| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
        while ws.browser.scanning() {
            ws.poll_subfolders();
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
    };
    wait_open(&mut ws);
    assert_eq!(ws.selected.as_ref(), Some(&explicit));
    assert_eq!(ws.edits[&explicit], saved);
    ws.select(Some(normal.clone()));
    ws.reload_gallery(&ctx);
    wait_open(&mut ws);
    assert_eq!(ws.selected.as_ref(), Some(&normal));
    assert!(ws.files.contains(&explicit));
    assert_eq!(ws.edits[&explicit], saved);
    ws.start_subfolders(&ctx, false);
    wait_scan(&mut ws);
    assert!(ws.files.contains(&child));
    assert!(!ws.files.contains(&hidden_child));
    ws.reload_gallery(&ctx);
    wait_scan(&mut ws);
    assert!(ws.files.contains(&explicit));
    assert_eq!(ws.edits[&explicit], saved);
    assert!(!ws.files.contains(&hidden));
    assert!(!ws.files.contains(&hidden_child));
    assert!(recipe::load(&explicit).unwrap().0.verify(&explicit).is_ok());
    for p in [&normal, &explicit, &hidden, &child, &hidden_child] {
        assert_eq!(image::open(p).unwrap().into_rgb8(), image);
    }
}

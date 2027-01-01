//! Desktop masks UI. Persisted geometry uses source coordinates; pointer drafts
//! never reach the recipe or renderer until release.
mod brush_guide;
use crate::{
    jobs::{MaskOverlayRequest, MaskPreview},
    local_tools, nx_slider,
};
use eframe::egui::{self, Color32, Pos2, Rect, Ui};
use nefkon_core::{
    catalog::Edits,
    engine::{Mode, Registry},
    masks::{MaskAdjustments, MaskOp, MaskShape, MaskStack, MAX_POOL_POINTS, MAX_RAW_STROKE_POINTS, quantize_stroke_point, simplify_stroke_points},
};

use crate::smart_mask::{self, Backend, Candidate, Inference};
use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::SystemTime,
};
#[derive(Clone, Copy, PartialEq, Eq)]
struct SmartStamp {
    len: u64,
    modified: Option<SystemTime>,
    identity: Option<(u64, u64)>,
    changed: Option<(i64, i64)>,
}
impl SmartStamp {
    fn strong(self) -> bool {
        self.identity.is_some() && self.changed.is_some()
    }
}
#[derive(Clone, PartialEq, Eq)]
struct SmartKey {
    mode: Mode,
    photo: PathBuf,
    source_stamp: SmartStamp,
    model: Option<PathBuf>,
    model_stamp: Option<SmartStamp>,
    backend: Backend,
}
fn stamp(path: &Path) -> Option<SmartStamp> {
    #[cfg(windows)]
    if let Some((m, identity, change)) = nefkon_desktop::file_snapshot_with_change(path) {
        return Some(SmartStamp {
            len: m.len(),
            modified: m.modified().ok(),
            identity,
            changed: change.map(|v| (v, 0)),
        });
    }
    let m = std::fs::metadata(path).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(SmartStamp {
            len: m.len(),
            modified: m.modified().ok(),
            identity: Some((m.dev(), m.ino())),
            changed: Some((m.ctime(), m.ctime_nsec())),
        })
    }
    #[cfg(not(unix))]
    Some(SmartStamp {
        len: m.len(),
        modified: m.modified().ok(),
        identity: None,
        changed: None,
    })
}
impl SmartKey {
    fn new(photo: &Path, mode: Mode, model: Option<PathBuf>, backend: Backend) -> Option<Self> {
        Some(Self {
            photo: photo.to_owned(),
            mode: match mode {
                #[cfg(target_os = "macos")]
                Mode::CoreImage if nefkon_core::decode::is_raw(photo) => Mode::CoreImage,
                _ => Mode::CameraMatched,
            },
            source_stamp: stamp(photo)?,
            model_stamp: model.as_ref().and_then(|p| stamp(p)),
            model,
            backend,
        })
    }
}
type AssetLabels = HashMap<[u8; 32], String>;
#[derive(Clone, PartialEq, Eq)]
struct LabelKey {
    photo: PathBuf,
    stamp: SmartStamp,
    ids: Vec<[u8; 32]>,
}
struct LabelTask {
    key: LabelKey,
    receiver: mpsc::Receiver<Result<AssetLabels, String>>,
}
#[derive(Default)]
struct LabelState {
    key: Option<LabelKey>,
    completed: bool,
    failed: bool,
    labels: AssetLabels,
    task: Option<LabelTask>,
}
impl LabelState {
    fn sync(&mut self, photo: Option<&Path>, edit: &Edits, ctx: &egui::Context) {
        let mut ids = nefkon_core::mask_assets::referenced_ids(edit);
        ids.sort_unstable();
        ids.dedup();
        let key = photo.filter(|_| !ids.is_empty()).and_then(|p| {
            Some(LabelKey {
                photo: p.to_owned(),
                stamp: stamp(p)?,
                ids,
            })
        });
        if self.key != key {
            self.key = key;
            self.labels.clear();
            self.completed = false;
            self.failed = false;
        }
        // At most one reader exists. Superseded reads finish without publishing,
        // and a newly selected recipe queues only the latest key.
        if let Some(task) = &self.task {
            match task.receiver.try_recv() {
                Ok(result) => {
                    if self.key.as_ref() == Some(&task.key) {
                        self.completed = true;
                        match result {
                            Ok(labels) => self.labels = labels,
                            Err(_) => self.failed = true,
                        }
                    }
                    self.task = None;
                }
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {
                    if self.key.as_ref() == Some(&task.key) {
                        self.completed = true;
                        self.failed = true;
                    }
                    self.task = None;
                }
            }
        }
        if !self.completed
            && let Some(key) = self.key.clone()
        {
            let worker_key = key.clone();
            let ctx = ctx.clone();
            let (tx, receiver) = mpsc::channel();
            std::thread::spawn(move || {
                let result = (|| -> Result<AssetLabels, String> {
                    let assets = nefkon_core::mask_assets::MaskAssets::load_ids(
                        &worker_key.photo,
                        worker_key.ids.iter().copied(),
                    )
                    .map_err(|e| e.to_string())?;
                    worker_key
                        .ids
                        .iter()
                        .map(|id| {
                            let asset = assets.require(id).map_err(|e| e.to_string())?;
                            Ok((*id, asset.metadata.label.clone()))
                        })
                        .collect()
                })();
                let _ = tx.send(result);
                ctx.request_repaint();
            });
            self.task = Some(LabelTask { key, receiver });
        }
    }
    fn label(&self, id: &[u8; 32]) -> String {
        if let Some(label) = self.labels.get(id) {
            return format!("智能选区 · {label}");
        }
        if self.failed {
            "智能选区 · 记录不可读".into()
        } else {
            "智能选区 · 读取名称中".into()
        }
    }
}
struct SmartSelection {
    indices: Vec<usize>,
    label: String,
    invert: bool,
}
struct MaskCommit {
    before: MaskStack,
    selected: usize,
    operation: MaskOp,
}
enum SmartReply {
    Analysis(Result<Inference, String>),
    Asset(Result<[u8; 32], String>),
}
struct SmartTask {
    key: SmartKey,
    stop: Arc<AtomicBool>,
    receiver: mpsc::Receiver<SmartReply>,
    commit: Option<MaskCommit>,
}
// A small content-identity-aware cache makes A/B/A review instantaneous without
// retaining an unbounded set of full candidate rasters. On a filesystem lacking
// reliable change identity we keep only the current photo's result, and the
// persistence path always verifies the actual source SHA-256 independently.
const SMART_CACHE_BYTES: usize = 36 * 1024 * 1024;
const SMART_CACHE_PHOTOS: usize = 4;
#[derive(Default)]
struct SmartCache {
    entries: VecDeque<(SmartKey, Arc<Inference>, usize)>,
}
impl SmartCache {
    fn get(&self, key: &SmartKey) -> Option<Arc<Inference>> {
        self.entries
            .iter()
            .find(|(k, _, _)| k == key)
            .map(|(_, v, _)| Arc::clone(v))
    }
    fn touch(&mut self, key: &SmartKey) -> bool {
        let Some(i) = self.entries.iter().position(|(k, _, _)| k == key) else {
            return false;
        };
        if let Some(entry) = self.entries.remove(i) {
            self.entries.push_front(entry);
        }
        true
    }
    fn insert(&mut self, key: SmartKey, result: Arc<Inference>) {
        let bytes = result
            .candidates
            .iter()
            .map(|c| c.alpha.len().saturating_add(512))
            .sum::<usize>();
        self.entries.retain(|(k, _, _)| k != &key);
        if bytes > SMART_CACHE_BYTES {
            self.entries.clear();
            self.entries.push_front((key, result, bytes));
            return;
        }
        while self.entries.len() >= SMART_CACHE_PHOTOS
            || self
                .entries
                .iter()
                .map(|(_, _, b)| *b)
                .sum::<usize>()
                .saturating_add(bytes)
                > SMART_CACHE_BYTES
        {
            self.entries.pop_back();
        }
        self.entries.push_front((key, result, bytes));
    }
    fn photo_changed(&mut self) {
        self.entries.retain(|(k, _, _)| {
            k.source_stamp.strong() && k.model_stamp.is_some_and(SmartStamp::strong)
        });
    }
}
#[derive(Default)]
struct SmartState {
    backend: Backend,
    model: Option<PathBuf>,
    cache: SmartCache,
    task: Option<SmartTask>,
    message: String,
}
impl SmartState {
    fn cancel(&mut self) {
        if let Some(task) = self.task.take() {
            task.stop.store(true, Ordering::Release);
        }
    }
    fn selected_photo_changed(&mut self) {
        self.cancel();
        self.cache.photo_changed();
        self.message.clear();
    }
    fn key(&self, photo: &Path, mode: Mode) -> Option<SmartKey> {
        SmartKey::new(
            photo,
            mode,
            self.model.clone().or_else(smart_mask::default_model_path),
            self.backend,
        )
    }
    fn launch(&mut self, key: SmartKey, ctx: &egui::Context, engines: &Registry) {
        if self.cache.touch(&key) {
            self.message = "已使用当前照片的识别结果".into();
            return;
        }
        self.cancel();
        let worker_key = key.clone();
        let analysis = engines.for_analysis();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&stop);
        let ctx = ctx.clone();
        let (tx, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let result = smart_mask::infer(
                &worker_key.photo,
                worker_key.mode,
                worker_key.model.as_deref(),
                worker_key.backend,
                Some(&analysis),
                &|| cancel.load(Ordering::Acquire),
            )
            .map_err(|e| e.to_string());
            let _ = tx.send(SmartReply::Analysis(result));
            ctx.request_repaint();
        });
        self.task = Some(SmartTask {
            key,
            stop,
            receiver,
            commit: None,
        });
        self.message = "正在识别照片中的对象…".into();
    }
    fn persist(
        &mut self,
        key: SmartKey,
        result: Arc<Inference>,
        selection: SmartSelection,
        commit: MaskCommit,
        ctx: &egui::Context,
    ) {
        self.cancel();
        let worker_key = key.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&stop);
        let ctx = ctx.clone();
        let (tx, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let result = (|| -> Result<[u8; 32], String> {
                if cancel.load(Ordering::Acquire) {
                    return Err("已取消".into());
                }
                let candidate = merge_candidates(
                    &result.candidates,
                    &selection.indices,
                    &selection.label,
                    selection.invert,
                )
                .ok_or("没有可用的非空选区")?;
                if cancel.load(Ordering::Acquire) {
                    return Err("已取消".into());
                }
                smart_mask::persist(&worker_key.photo, &candidate).map_err(|e| e.to_string())
            })();
            let _ = tx.send(SmartReply::Asset(result));
            ctx.request_repaint();
        });
        self.task = Some(SmartTask {
            key,
            stop,
            receiver,
            commit: Some(commit),
        });
        self.message = "正在保存所选智能蒙版…".into();
    }
    fn poll(&mut self, key: &SmartKey, edit: &mut Edits) -> Option<(usize, usize)> {
        if self.task.as_ref().is_some_and(|t| &t.key != key) {
            self.cancel();
        }
        let reply = match self.task.as_ref()?.receiver.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.task = None;
                self.message = "智能蒙版任务未完成".into();
                return None;
            }
        };
        let task = self.task.take()?;
        if &task.key != key || task.stop.load(Ordering::Acquire) {
            return None;
        }
        match reply {
            SmartReply::Analysis(Ok(result)) => {
                self.message = if result.candidates.is_empty() {
                    "没有识别到可用对象".into()
                } else {
                    format!(
                        "已识别 {} 个区域 · {:.1} 秒",
                        result.candidates.len(),
                        result.host_elapsed_ms / 1000.
                    )
                };
                self.cache.insert(task.key, Arc::new(result));
            }
            SmartReply::Asset(Ok(id)) => {
                let commit = task.commit?;
                if commit.before != edit.masks {
                    self.message = "蒙版已变更，请重新选择识别结果".into();
                    return None;
                }
                let selected = if edit.masks.layers[commit.selected].active {
                    commit.selected
                } else if let Some(i) = edit.masks.add_layer() {
                    i
                } else {
                    self.message = "蒙版层已满".into();
                    return None;
                };
                if let Some(i) = edit.masks.push_component(
                    selected,
                    commit.operation,
                    MaskShape::Raster { content_sha256: id },
                ) {
                    self.message = "已添加智能蒙版".into();
                    return Some((selected, i));
                } else {
                    self.message = "蒙版组件已满，最多 32 个".into();
                }
            }
            SmartReply::Analysis(Err(e)) | SmartReply::Asset(Err(e)) => {
                self.message = format!("智能蒙版：{e}");
            }
        }
        None
    }
}
impl Drop for SmartState {
    fn drop(&mut self) {
        self.cancel();
        smart_mask::shutdown();
    }
}
fn merge_candidates(
    candidates: &[Candidate],
    indices: &[usize],
    label: &str,
    invert: bool,
) -> Option<Candidate> {
    let mut result = candidates.get(*indices.first()?)?.clone();
    if result.alpha.len() != result.metadata.width as usize * result.metadata.height as usize
        || !result.alpha.iter().any(|&a| a > 0)
    {
        return None;
    }
    for &i in &indices[1..] {
        let c = candidates.get(i)?;
        if c.metadata.source_sha256 != result.metadata.source_sha256
            || c.metadata.model_sha256 != result.metadata.model_sha256
            || c.metadata.width != result.metadata.width
            || c.metadata.height != result.metadata.height
            || c.metadata.source_width != result.metadata.source_width
            || c.metadata.source_height != result.metadata.source_height
            || c.alpha.len() != result.alpha.len()
        {
            return None;
        }
        for (a, b) in result.alpha.iter_mut().zip(&c.alpha) {
            *a = (*a).max(*b);
        }
    }
    if invert {
        for a in &mut result.alpha {
            *a = 255 - *a;
        }
    }
    if !result.alpha.iter().any(|&a| a > 0) {
        return None;
    }
    result.label = label.to_owned();
    result.metadata.label = label.to_owned();
    result.coverage =
        result.alpha.iter().filter(|&&a| a > 127).count() as f64 / result.alpha.len() as f64;
    if invert || indices.len() > 1 {
        result.instance_index = None;
    }
    Some(result)
}
fn class_name(id: u32) -> Option<&'static str> {
    Some(match id {
        1 => "人物",
        187 => "天空",
        184 => "树木",
        193 => "草地",
        148 => "河流",
        155 => "海面",
        178 => "水域",
        192 => "山体",
        154 => "沙地",
        159 => "积雪",
        198 => "岩石",
        119 => "花朵",
        194 => "泥土",
        _ => return None,
    })
}
fn candidate_name(c: &Candidate) -> String {
    let mut result = class_name(c.category_id)
        .map(|s| format!("{s} ({})", c.label))
        .unwrap_or_else(|| c.label.clone());
    if let Some(i) = c.instance_index {
        result.push_str(&format!(" · 实例 {i}"));
    }
    result
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Tool {
    #[default]
    Linear,
    Radial,
    Brush,
}
struct Draft {
    before: Edits,
    shown: Edits,
    rect: Rect,
    layer: usize,
    tool: Tool,
    op: MaskOp,
    points: Vec<[f32; 2]>,
    screen_points: Vec<Pos2>,
}
pub(super) struct State {
    selected: usize,
    component: Option<usize>,
    tool: Tool,
    operation: MaskOp,
    radius: f32,
    feather: f32,
    flow: f32,
    overlay: bool,
    picking: bool,
    preview: Option<(
        usize,
        egui::TextureHandle,
        Option<std::sync::Arc<egui::ColorImage>>,
    )>,
    draft: Option<Draft>,
    smart: SmartState,
    asset_labels: LabelState,
}
impl Default for State {
    fn default() -> Self {
        Self {
            selected: 0,
            component: None,
            tool: Tool::Linear,
            operation: MaskOp::Add,
            radius: 0.035,
            feather: 0.5,
            flow: 1.,
            overlay: true,
            picking: false,
            preview: None,
            draft: None,
            smart: SmartState::default(),
            asset_labels: LabelState::default(),
        }
    }
}
impl State {
    pub(super) fn clear(&mut self) {
        self.smart.cancel();
        self.draft = None;
        self.component = None;
        self.picking = false;
        self.preview = None;
    }
    pub(super) fn photo_changed(&mut self) {
        self.smart.selected_photo_changed();
    }
    pub(super) fn invalidate_preview(&mut self) {
        self.preview = None;
    }
    pub(super) fn request(&mut self, edit: &Edits) -> Option<MaskOverlayRequest> {
        self.select_valid(&edit.masks);
        if !edit.masks.layers[self.selected].active {
            return None;
        }
        if self.overlay || self.picking {
            Some(MaskOverlayRequest {
                layer: self.selected,
                sample_base: self.picking,
            })
        } else {
            None
        }
    }
    pub(super) fn accept_preview(&mut self, ctx: &egui::Context, preview: Option<MaskPreview>) {
        self.preview = preview.filter(|p| p.layer == self.selected).map(|p| {
            let texture = ctx.load_texture("mask-overlay", p.overlay, egui::TextureOptions::LINEAR);
            (p.layer, texture, p.sample_base)
        });
    }
    fn select_valid(&mut self, stack: &MaskStack) {
        if !stack.layers.get(self.selected).is_some_and(|l| l.active) {
            self.selected = stack.layers.iter().position(|l| l.active).unwrap_or(0);
            self.component = None;
            self.picking = false;
        }
        if self.component.is_some_and(|i| {
            i >= stack.count as usize || stack.components[i].layer as usize != self.selected
        }) {
            self.component = None;
            self.picking = false;
        }
        if self.picking
            && !self
                .component
                .is_some_and(|i| matches!(stack.components[i].shape, MaskShape::Color { .. }))
        {
            self.picking = false;
        }
    }
    pub(super) fn activate(edit: &mut Edits) {
        edit.disabled_groups &= !32;
        edit.bypass = false;
    }
    fn add_component(&mut self, edit: &mut Edits, shape: MaskShape, status: &mut String) {
        if let Some(i) = edit
            .masks
            .push_component(self.selected, self.operation, shape)
        {
            Self::activate(edit);
            self.component = Some(i);
            self.draft = None;
        } else {
            *status = "蒙版组件已满，最多 32 个".into();
        }
    }
    fn smart_panel(
        &mut self,
        ui: &mut Ui,
        edit: &mut Edits,
        photo: Option<&Path>,
        mode: Mode,
        engines: &Registry,
    ) {
        ui.separator();
        ui.label(egui::RichText::new("AI 对象识别").strong());
        let Some(photo) = photo else {
            ui.weak("请先选择照片");
            return;
        };
        ui.horizontal_wrapped(|ui| {
            let previous = self.smart.backend;
            ui.selectable_value(&mut self.smart.backend, Backend::Cpu, "CPU");
            if cfg!(windows) {
                ui.selectable_value(&mut self.smart.backend, Backend::Cuda, "CUDA");
            }
            if cfg!(target_os = "macos") {
                ui.selectable_value(&mut self.smart.backend, Backend::CoreMl, "Core ML");
            }
            if previous != self.smart.backend {
                self.smart.cancel();
                smart_mask::retire();
            }
            if ui.button("选择本地 ONNX 模型").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("ONNX", &["onnx"])
                    .pick_file()
            {
                self.smart.cancel();
                smart_mask::retire();
                self.smart.model = Some(path);
                self.smart.message.clear();
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.hyperlink_to(
                "获取识别模型（172 MB）",
                "https://huggingface.co/Xenova/detr-resnet-50-panoptic/resolve/ea24b2d4e0bfae31f0a1299ba3fb892a2df064de/onnx/model.onnx",
            );
            ui.weak("使用本地 AI 运行环境");
        });
        let model = self
            .smart
            .model
            .clone()
            .or_else(smart_mask::default_model_path);
        if let Some(path) = model.as_ref().filter(|p| p.is_file()) {
            ui.weak(format!(
                "模型：{}",
                path.file_name().unwrap_or_default().to_string_lossy()
            ))
            .on_hover_text(path.display().to_string());
        } else {
            ui.weak("尚未选择识别模型");
            #[cfg(target_os = "macos")]
            ui.weak("请先运行 scripts/macos/setup-r38-ai.py 安装本地模型和运行环境。");
        }
        if self.smart.backend == Backend::CoreMl {
            ui.weak("Core ML 与 CPU 协同推理，边缘可能与纯 CPU 略有不同。");
        }
        let Some(key) = self.smart.key(photo, mode) else {
            ui.weak("照片不可读取");
            self.smart.cancel();
            return;
        };
        if let Some((layer, index)) = self.smart.poll(&key, edit) {
            self.selected = layer;
            self.component = Some(index);
            self.draft = None;
            self.picking = false;
            Self::activate(edit);
        }
        let busy = self.smart.task.is_some();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!busy, egui::Button::new("识别照片对象"))
                .clicked()
            {
                self.smart.launch(key.clone(), ui.ctx(), engines);
            }
            if busy && ui.button("取消识别 / 保存").clicked() {
                self.smart.cancel();
                self.smart.message = "已取消智能蒙版任务".into();
            }
        });
        if busy {
            ui.spinner();
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(150));
        }
        if !self.smart.message.is_empty() {
            ui.weak(&self.smart.message);
        }
        let Some(result) = self.smart.cache.get(&key) else {
            return;
        };
        ui.small(format!(
            "{} · {}{} · {:.0} ms 推理",
            result.backend.name().to_uppercase(),
            if result.cold_session { "冷会话" } else { "复用会话" },
            if result.selected_query_model { " · 精简查询" } else { "" },
            result.inference_ms
        ))
        .on_hover_text(format!(
            "请求总 {:.0} ms（原片准备 {:.0} ms、进程启动 {:.0} ms）；worker {:.0} ms：加载 {:.0} ms，推理 {:.0} ms，后处理 {:.0} ms；编译缓存 {}（校验/记录 {:.0} ms）；会话首次实际节点 {:?}；观测进程内存 {} MiB",
            result.host_elapsed_ms, result.source_prepare_ms, result.worker_start_ms,
            result.elapsed_ms, result.load_ms, result.inference_ms, result.post_ms,
            match result.compiled_cache.as_deref() { Some("hit")=>"复用",Some("miss")=>"首次建立",Some("warm")=>"会话内",Some("bypass")=>"未使用",_=>"关闭" },
            result.compiled_cache_ms.unwrap_or_default(), result.provider_nodes,
            result.peak_rss_bytes_observed.unwrap_or(0) / 1_048_576
        ));
        if result.candidates.is_empty() {
            return;
        }
        let can_add = !busy
            && edit.masks.count < nefkon_core::masks::MAX_COMPONENTS as u8
            && (edit.masks.layers[self.selected].active
                || edit.masks.layers.iter().any(|l| !l.active));
        let mut requested: Option<(Vec<usize>, String, bool)> = None;
        let mut group = |ui: &mut Ui, label: &str, indices: Vec<usize>, invert: bool| {
            if !indices.is_empty() && ui.add_enabled(can_add, egui::Button::new(label)).clicked() {
                requested = Some((indices, label.to_owned(), invert));
            }
        };
        let all_subjects: Vec<_> = result
            .candidates
            .iter()
            .enumerate()
            .filter(|(_, c)| c.isthing)
            .map(|(i, _)| i)
            .collect();
        let people: Vec<_> = result
            .candidates
            .iter()
            .enumerate()
            .filter(|(_, c)| c.category_id == 1)
            .map(|(i, _)| i)
            .collect();
        ui.label("主体");
        ui.horizontal_wrapped(|ui| {
            group(ui, "所有人物", people, false);
            group(ui, "全部已识别主体", all_subjects.clone(), false);
            group(ui, "主体反选（背景区域）", all_subjects.clone(), true);
        });
        if all_subjects.is_empty() {
            ui.weak("未识别到主体；不生成背景反选。");
        } else {
            ui.weak("主体反选包含未识别区域，并非语义背景识别。");
        }
        let landscape_groups: [(&str, &[u32]); 7] = [
            ("天空", &[187]),
            ("树木", &[184]),
            ("草地", &[193]),
            ("水域", &[148, 155, 178]),
            ("山体", &[192]),
            ("地面与岩石", &[154, 159, 194, 198]),
            (
                "已识别风景",
                &[187, 184, 193, 148, 155, 178, 192, 154, 159, 194, 198, 119],
            ),
        ];
        ui.label("风景");
        let has_landscape = result
            .candidates
            .iter()
            .any(|c| landscape_groups[6].1.contains(&c.category_id));
        ui.horizontal_wrapped(|ui| {
            for (label, ids) in landscape_groups {
                let indices = result
                    .candidates
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| ids.contains(&c.category_id))
                    .map(|(i, _)| i)
                    .collect();
                group(ui, label, indices, false);
            }
        });
        if !has_landscape {
            ui.weak("未识别到支持的风景区域");
        }
        ui.collapsing(
            format!("单个识别区域（{}）", result.candidates.len()),
            |ui| {
                for (i, c) in result.candidates.iter().enumerate() {
                    let label = candidate_name(c);
                    if ui
                        .add_enabled(
                            can_add,
                            egui::Button::new(format!(
                                "{label} · {:.0}% / {:.1}%",
                                c.confidence * 100.,
                                c.coverage * 100.
                            )),
                        )
                        .clicked()
                    {
                        requested = Some((vec![i], label, false));
                    }
                }
            },
        );
        ui.weak(format!(
            "{} · 推理 {:.0} ms",
            result.backend.name(),
            result.inference_ms
        ));
        if let Some((indices, label, invert)) = requested {
            let operation = if edit.masks.layers[self.selected].active {
                self.operation
            } else {
                MaskOp::Add
            };
            self.smart.persist(
                key,
                result,
                SmartSelection {
                    indices,
                    label,
                    invert,
                },
                MaskCommit {
                    before: edit.masks,
                    selected: self.selected,
                    operation,
                },
                ui.ctx(),
            );
        }
    }
    pub(super) fn panel(
        &mut self,
        ui: &mut Ui,
        edit: &mut Edits,
        status: &mut String,
        photo: Option<&Path>,
        mode: Mode,
        engines: &Registry,
    ) {
        self.select_valid(&edit.masks);
        ui.label(egui::RichText::new("蒙版").strong());
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    edit.masks.layers.iter().any(|l| !l.active),
                    egui::Button::new("新建蒙版"),
                )
                .clicked()
                && let Some(i) = edit.masks.add_layer()
            {
                self.selected = i;
                self.component = None;
                self.operation = MaskOp::Add;
                Self::activate(edit);
            }
            ui.checkbox(&mut self.overlay, "显示选区");
        });
        ui.weak(format!(
            "{} / 4 层 · {} / 32 组件",
            edit.masks.layers.iter().filter(|l| l.active).count(),
            edit.masks.count
        ));
        for (i, layer) in edit.masks.layers.iter().enumerate() {
            if layer.active
                && ui
                    .selectable_label(self.selected == i, format!("蒙版 {}", i + 1))
                    .clicked()
            {
                self.selected = i;
                self.component = None;
                self.draft = None;
                self.picking = false;
            }
        }
        self.smart_panel(ui, edit, photo, mode, engines);
        self.asset_labels.sync(photo, edit, ui.ctx());
        if !edit.masks.layers[self.selected].active {
            ui.weak("新建蒙版后在照片上拖动，或添加色彩 / 亮度范围。");
            return;
        }
        ui.horizontal_wrapped(|ui| {
            let mut enabled = !edit.masks.layers[self.selected].disabled;
            if ui.checkbox(&mut enabled, "启用此蒙版").changed() {
                edit.masks.layers[self.selected].disabled = !enabled;
                if enabled {
                    Self::activate(edit);
                }
            }
            ui.checkbox(&mut edit.masks.layers[self.selected].invert, "反选整层");
            if ui.button("删除当前蒙版").clicked() {
                edit.masks.remove_layer(self.selected);
                self.clear();
            }
        });
        if !edit.masks.layers[self.selected].active {
            return;
        }
        ui.separator();
        ui.label("组合方式");
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.operation, MaskOp::Add, "添加");
            ui.selectable_value(&mut self.operation, MaskOp::Subtract, "减去 / 擦除");
            ui.selectable_value(&mut self.operation, MaskOp::Intersect, "相交");
        });
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.tool, Tool::Linear, "线性渐变");
            ui.selectable_value(&mut self.tool, Tool::Radial, "径向渐变");
            ui.selectable_value(&mut self.tool, Tool::Brush, "画笔");
        });
        if self.tool != Tool::Linear {
            nx_slider(
                ui,
                "羽化",
                "mask-new-feather",
                &mut self.feather,
                0.,
                100.,
                100.,
                1.,
            );
        }
        if self.tool == Tool::Brush {
            nx_slider(
                ui,
                "笔刷大小",
                "mask-new-radius",
                &mut self.radius,
                1.,
                25.,
                100.,
                1.,
            );
            nx_slider(
                ui,
                "笔刷透明度",
                "mask-new-flow",
                &mut self.flow,
                1.,
                100.,
                100.,
                1.,
            );
            ui.weak("自由绘制，松手后一次应用。");
        } else {
            ui.weak(if self.tool == Tool::Linear {
                "从无选区端拖向全选区端"
            } else {
                "从中心拖向椭圆边缘"
            });
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("添加默认形状")
                .on_hover_text("将当前工具的形状放在照片中心，在组件中可直接调整坐标。")
                .clicked()
            {
                let shape = match self.tool {
                    Tool::Linear => MaskShape::Linear {
                        start: [0.25, 0.5],
                        end: [0.75, 0.5],
                    },
                    Tool::Radial => MaskShape::Radial {
                        center: [0.5, 0.5],
                        radii: [0.2, 0.24],
                        feather: self.feather,
                    },
                    Tool::Brush => MaskShape::Brush {
                        start: [0.45, 0.5],
                        end: [0.55, 0.5],
                        radius: self.radius,
                        feather: self.feather,
                        flow: self.flow,
                    },
                };
                self.add_component(edit, shape, status);
            }
            if ui.button("添加亮度范围").clicked() {
                self.add_component(
                    edit,
                    MaskShape::Luminance {
                        low: 0.25,
                        high: 0.75,
                        feather: 0.1,
                    },
                    status,
                );
            }
            if ui.button("添加色彩范围").clicked() {
                self.add_component(
                    edit,
                    MaskShape::Color {
                        target: [0.5, 0.5, 0.5],
                        tolerance: 0.2,
                        feather: 0.1,
                    },
                    status,
                );
            }
        });
        ui.separator();
        ui.label("当前组件");
        for (i, c) in edit
            .masks
            .components
            .iter()
            .copied()
            .take(edit.masks.count as usize)
            .enumerate()
        {
            if c.layer as usize != self.selected {
                continue;
            }
            let op = match c.operation {
                MaskOp::Add => "＋",
                MaskOp::Subtract => "－",
                MaskOp::Intersect => "∩",
            };
            let shape = match c.shape {
                MaskShape::Linear { .. } => "线性".into(),
                MaskShape::Radial { .. } => "径向".into(),
                MaskShape::Brush { .. } | MaskShape::Stroke { .. } => "画笔".into(),
                MaskShape::Luminance { .. } => "亮度范围".into(),
                MaskShape::Color { .. } => "色彩范围".into(),
                MaskShape::Raster { content_sha256 } => self.asset_labels.label(&content_sha256),
            };
            if ui
                .selectable_label(self.component == Some(i), format!("{op} {shape} {}", i + 1))
                .clicked()
            {
                self.component = Some(i);
                self.draft = None;
                self.picking = false;
            }
        }
        if let Some(i) = self.component {
            let c = &mut edit.masks.components[i];
            ui.push_id(("mask-component", i), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut c.operation, MaskOp::Add, "添加组件");
                    ui.selectable_value(&mut c.operation, MaskOp::Subtract, "减去组件");
                    ui.selectable_value(&mut c.operation, MaskOp::Intersect, "相交组件");
                });
                match &mut c.shape {
                    MaskShape::Linear { start, end } => {
                        point_sliders(ui, "起点", start);
                        point_sliders(ui, "终点", end);
                    }
                    MaskShape::Radial {
                        center,
                        radii,
                        feather,
                    } => {
                        point_sliders(ui, "中心", center);
                        nx_slider(
                            ui,
                            "水平半径",
                            "mask-rad-x",
                            &mut radii[0],
                            1.,
                            100.,
                            100.,
                            1.,
                        );
                        nx_slider(
                            ui,
                            "垂直半径",
                            "mask-rad-y",
                            &mut radii[1],
                            1.,
                            100.,
                            100.,
                            1.,
                        );
                        nx_slider(ui, "羽化", "mask-rad-feather", feather, 0., 100., 100., 1.);
                    }
                    MaskShape::Brush {
                        start,
                        end,
                        radius,
                        feather,
                        flow,
                    } => {
                        point_sliders(ui, "起点", start);
                        point_sliders(ui, "终点", end);
                        nx_slider(ui, "大小", "mask-brush-size", radius, 1., 25., 100., 1.);
                        nx_slider(
                            ui,
                            "羽化",
                            "mask-brush-feather",
                            feather,
                            0.,
                            100.,
                            100.,
                            1.,
                        );
                        nx_slider(
                            ui,
                            "笔刷透明度",
                            "mask-brush-flow",
                            flow,
                            1.,
                            100.,
                            100.,
                            1.,
                        );
                    }
                    MaskShape::Stroke { radius, feather, flow, .. } => {
                        nx_slider(ui, "大小", "mask-stroke-size", radius, 1., 25., 100., 1.);
                        nx_slider(ui, "羽化", "mask-stroke-feather", feather, 0., 100., 100., 1.);
                        nx_slider(ui, "画笔透明度", "mask-stroke-flow", flow, 1., 100., 100., 1.);
                    }
                    MaskShape::Luminance { low, high, feather } => {
                        nx_slider(ui, "亮度下限", "mask-light-low", low, 0., 100., 100., 1.);
                        nx_slider(ui, "亮度上限", "mask-light-high", high, 0., 100., 100., 1.);
                        if *low > *high {
                            std::mem::swap(low, high);
                        }
                        nx_slider(
                            ui,
                            "过渡",
                            "mask-light-feather",
                            feather,
                            0.,
                            100.,
                            100.,
                            1.,
                        );
                    }
                    MaskShape::Raster { .. } => {
                        ui.weak("已保存的模型概率蒙版，可通过添加、减去和相交精修。");
                    }
                    MaskShape::Color {
                        target,
                        tolerance,
                        feather,
                    } => {
                        ui.horizontal(|ui| {
                            ui.label("目标颜色");
                            let [r, g, b] =
                                target.map(|x| (x * 255.).round().clamp(0., 255.) as u8);
                            let mut color = Color32::from_rgb(r, g, b);
                            if ui.color_edit_button_srgba(&mut color).changed() {
                                *target =
                                    [color.r(), color.g(), color.b()].map(|v| v as f32 / 255.);
                            }
                        });
                        nx_slider(
                            ui,
                            "颜色容差",
                            "mask-color-tol",
                            tolerance,
                            1.,
                            100.,
                            100.,
                            1.,
                        );
                        nx_slider(
                            ui,
                            "过渡",
                            "mask-color-feather",
                            feather,
                            0.,
                            100.,
                            100.,
                            1.,
                        );
                        if ui.selectable_label(self.picking, "吸管取样").clicked() {
                            self.picking = !self.picking;
                            self.draft = None;
                        }
                        if self.picking {
                            ui.weak(if self.preview.as_ref().is_some_and(|p| p.2.is_some()) {
                                "点击照片取样（蒙版前基础颜色）"
                            } else {
                                "正在准备蒙版前颜色…"
                            });
                        }
                    }
                }
            });
            if ui.button("删除当前组件").clicked() {
                edit.masks.remove_component(i);
                self.component = None;
                self.draft = None;
                self.picking = false;
            }
        }
        ui.separator();
        ui.label("蒙版调整");
        let a = &mut edit.masks.layers[self.selected].adjustments;
        nx_slider(ui, "曝光", "mask-adjust-ev", &mut a.ev, -3., 3., 1., 0.05);
        nx_slider(
            ui,
            "对比度",
            "mask-adjust-contrast",
            &mut a.contrast,
            -100.,
            100.,
            100.,
            1.,
        );
        nx_slider(
            ui,
            "高光",
            "mask-adjust-highlights",
            &mut a.highlights,
            -100.,
            100.,
            100.,
            1.,
        );
        nx_slider(
            ui,
            "阴影",
            "mask-adjust-shadows",
            &mut a.shadows,
            -100.,
            100.,
            100.,
            1.,
        );
        nx_slider(
            ui,
            "色温",
            "mask-adjust-warmth",
            &mut a.warmth,
            -100.,
            100.,
            100.,
            1.,
        );
        nx_slider(
            ui,
            "饱和度",
            "mask-adjust-sat",
            &mut a.saturation,
            -100.,
            100.,
            100.,
            1.,
        );
        if ui.button("复位蒙版调整").clicked() {
            *a = MaskAdjustments::default();
        }
        if has_range(&edit.masks, self.selected) && self.overlay && self.preview.is_none() {
            ui.weak("正在准备选区预览…");
        }
    }
    pub(super) fn canvas(
        &mut self,
        ui: &Ui,
        rect: Rect,
        response: &egui::Response,
        edits: (Edits, Edits),
        ready: bool,
        status: &mut String,
    ) -> Option<Edits> {
        let (edit, shown) = edits;
        self.select_valid(&edit.masks);
        if !ready || !edit.masks.layers[self.selected].active {
            self.draft = None;
            return None;
        }
        let clip = ui.clip_rect();
        let Some(geometry) = local_tools::CanvasGeometry::new(&shown, rect) else {
            self.draft = None;
            return None;
        };
        let primary = egui::PointerButton::Primary;
        if self.picking {
            self.draw_preview(ui, rect);
            if response.clicked()
                && let Some(i) = self.component
                && let Some(pos) = response
                    .interact_pointer_pos()
                    .filter(|p| rect.contains(*p) && clip.contains(*p))
                && let Some(base) = self.preview.as_ref().and_then(|p| p.2.as_ref())
            {
                let mut after = edit;
                if let MaskShape::Color { target, .. } = &mut after.masks.components[i].shape {
                    let x = (((pos.x - rect.left()) / rect.width() * base.size[0] as f32) as usize)
                        .min(base.size[0] - 1);
                    let y = (((pos.y - rect.top()) / rect.height() * base.size[1] as f32) as usize)
                        .min(base.size[1] - 1);
                    let c = base.pixels[y * base.size[0] + x];
                    *target = [c.r(), c.g(), c.b()].map(|v| v as f32 / 255.);
                    self.picking = false;
                    Self::activate(&mut after);
                    return Some(after);
                }
            }
            return None;
        }
        let mut started = false;
        if response.drag_started_by(primary)
            && let Some((start, screen_start)) = ui
                .input(|i| i.pointer.press_origin())
                .and_then(|p| geometry.to_source(p, clip).map(|source|(source,p)))
        {
            started = true;
            self.draft = Some(Draft {
                before: edit,
                shown,
                rect,
                layer: self.selected,
                tool: self.tool,
                op: self.operation,
                points: vec![start],
                screen_points: vec![screen_start],
            });
        }
        if response.clicked()
            && self.tool == Tool::Brush
            && let Some(position) = response
                .interact_pointer_pos()
                .and_then(|p| geometry.to_source(p, clip))
        {
            let mut after = edit;
            if let Some(p) = quantize_stroke_point(position)
                && let Some(i) = after.masks.push_stroke(self.selected, self.operation,
                    &[p], self.radius, self.feather, self.flow)
            {
                self.component = Some(i);
                Self::activate(&mut after);
                return Some(after);
            } else {
                *status = "画笔容量已满，移除一条笔画后继续。".into();
            }
        }
        let mut result = None;
        let mut paint = None;
        if let Some(mut draft) = self.draft.take()
            && draft.before == edit
            && draft.shown == shown
            && draft.rect == rect
            && draft.layer == self.selected
            && draft.tool == self.tool
            && draft.op == self.operation
            && ui.input(|i| i.focused)
        {
            let release_pos = ui.input(|i| i.events.iter().rev().find_map(|e| {
                if let egui::Event::PointerButton { pos, button, pressed: false, .. } = e
                    && *button == primary { Some(*pos) } else { None }
            }));
            let point_and_screen = release_pos.or_else(|| response.interact_pointer_pos())
                .or_else(|| ui.input(|i| i.pointer.latest_pos()))
                .and_then(|p| geometry.to_source(p, clip).map(|source|(source,p)));
            let point = point_and_screen.map(|(source,_)|source);
            if let Some((point,screen)) = point_and_screen {
                if draft.tool == Tool::Brush {
                    // Keep all delivered motion, not only the latest frame endpoint.
                    let motion = ui.input(|i| {
                        let first = if started {
                            i.events.iter().rposition(|e| matches!(e, egui::Event::PointerButton { button, pressed: true, .. } if *button == primary)).map_or(0, |n| n + 1)
                        } else { 0 };
                        i.events[first..].iter()
                            .take_while(|e| !matches!(e, egui::Event::PointerButton { button, pressed: false, .. } if *button == primary))
                            .filter_map(|e| {
                                if let egui::Event::PointerMoved(p) = e { Some(*p) } else { None }
                            }).collect::<Vec<_>>()
                    });
                    for (p,screen) in motion.into_iter().filter_map(|p| geometry.to_source(p, clip).map(|source|(source,p))).chain(std::iter::once((point,screen))) {
                        // One extra entry is an explicit overflow sentinel, not a
                        // silently truncated stroke.
                        if draft.points.len() > MAX_RAW_STROKE_POINTS { break; }
                        if quantize_stroke_point(*draft.points.last().unwrap()) != quantize_stroke_point(p) {
                            draft.points.push(p);
                            draft.screen_points.push(screen);
                        }
                    }
                } else if draft.points.len() == 1 {
                    draft.points.push(point);
                } else {
                    draft.points[1] = point;
                }
            }
            let complete =
                response.drag_stopped_by(primary) && ui.input(|i| i.pointer.primary_released());
            // A hidden or source-range overlay cannot display a new analytical
            // geometry draft anyway. The gesture guide gives direct feedback;
            // postpone the full RDP/stack work until release in those cases.
            let previewable = self.overlay && !has_range(&draft.before.masks, self.selected);
            if (complete || previewable)
                && let Some((stack, index)) = draft_stack(&draft, self.radius, self.feather, self.flow, geometry.source_aspect())
            {
                if previewable { paint = Some(stack); }
                if complete && point.is_some() {
                    let mut after = edit;
                    after.masks = stack;
                    Self::activate(&mut after);
                    self.component = Some(index);
                    result = Some(after);
                }
            } else if complete && point.is_some() {
                *status = if draft.tool == Tool::Brush {
                    "这条笔画超出可用路径容量，请分段绘制。".into()
                } else {
                    "形状太小，或蒙版组件已满。".into()
                };
            }
            if !complete && ui.input(|i| i.pointer.primary_down()) {
                self.draft = Some(draft);
            }
        }
        if self.overlay {
            if let Some(paint) = paint.filter(|p| !has_range(p, self.selected)) {
                paint_overlay(ui, rect, &geometry, &paint, self.selected);
            } else {
                self.draw_preview(ui, rect);
            }
        }
        if self.tool == Tool::Brush {
            let path = self.draft.as_ref().map_or(&[][..], |draft| draft.screen_points.as_slice());
            let cursor = (response.hovered() || response.dragged_by(primary))
                .then(||ui.input(|i|i.pointer.hover_pos())).flatten();
            brush_guide::draw(ui,rect,&geometry,brush_guide::Guide {
                radius:self.radius,feather:self.feather,op:self.operation,path,cursor
            });
        }
        result
    }
    fn draw_preview(&self, ui: &Ui, rect: Rect) {
        if self.overlay
            && let Some((layer, texture, _)) = &self.preview
            && *layer == self.selected
        {
            ui.painter()
                .with_clip_rect(rect.intersect(ui.clip_rect()))
                .image(
                    texture.id(),
                    rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                    Color32::WHITE,
                );
        }
    }
}
fn point_sliders(ui: &mut Ui, label: &str, p: &mut [f32; 2]) {
    nx_slider(
        ui,
        &format!("{label} X"),
        &format!("mask-{label}-x"),
        &mut p[0],
        0.,
        100.,
        100.,
        1.,
    );
    nx_slider(
        ui,
        &format!("{label} Y"),
        &format!("mask-{label}-y"),
        &mut p[1],
        0.,
        100.,
        100.,
        1.,
    );
}
fn has_range(stack: &MaskStack, layer: usize) -> bool {
    stack.components[..stack.count as usize].iter().any(|c| {
        c.layer as usize == layer
            && matches!(
                c.shape,
                MaskShape::Color { .. } | MaskShape::Luminance { .. } | MaskShape::Raster { .. }
            )
    })
}
fn draft_stack(d: &Draft, radius: f32, feather: f32, flow: f32, aspect: f32) -> Option<(MaskStack, usize)> {
    let mut stack = d.before.masks;
    let start = d.points[0];
    let end = *d.points.last()?;
    let index = match d.tool {
        Tool::Linear => {
            if (end[0] - start[0]).hypot(end[1] - start[1]) < 0.01 {
                return None;
            }
            stack.push_component(d.layer, d.op, MaskShape::Linear { start, end })?
        }
        Tool::Radial => {
            let radii = [
                (end[0] - start[0]).abs().max(0.01),
                (end[1] - start[1]).abs().max(0.01),
            ];
            stack.push_component(
                d.layer,
                d.op,
                MaskShape::Radial {
                    center: start,
                    radii,
                    feather,
                },
            )?
        }
        Tool::Brush => {
            if d.points.len() > MAX_RAW_STROKE_POINTS { return None; }
            let points = d.points.iter().copied().map(quantize_stroke_point).collect::<Option<Vec<_>>>()?;
            let points = simplify_stroke_points(&points, aspect, radius, MAX_POOL_POINTS - stack.stroke_pool.len())?;
            stack.push_stroke(d.layer, d.op, &points, radius, feather, flow)?
        }
    };
    Some((stack, index))
}
fn paint_overlay(ui: &Ui, rect: Rect, geometry: &local_tools::CanvasGeometry, stack: &MaskStack, layer: usize) {
    let clip = rect.intersect(ui.clip_rect());
    if !clip.is_positive() { return; }
    let Some(sampler) = stack.sampler(layer, geometry.source_aspect()) else { return; };
    let mesh = overlay_mesh(clip, &sampler, |pos| geometry.to_source(pos, clip));
    ui.painter().with_clip_rect(clip).add(egui::Shape::mesh(mesh));
}

// Same analytical alpha mesh, with an explicit prepared-coordinate service.
fn overlay_mesh(clip: Rect, sampler: &nefkon_core::masks::MaskSampler<'_>, map: impl Fn(Pos2)->Option<[f32;2]>) -> egui::Mesh {
    const N: usize = 40;
    let mut mesh = egui::Mesh::default();
    for y in 0..=N {
        for x in 0..=N {
            let pos = Pos2::new(
                clip.left() + clip.width() * x as f32 / N as f32,
                clip.top() + clip.height() * y as f32 / N as f32,
            );
            let weight = map(pos)
                .map_or(0., |p| sampler.weight(p, [0.; 3]));
            mesh.colored_vertex(
                pos,
                Color32::from_rgba_unmultiplied(
                    244,
                    71,
                    94,
                    (weight.clamp(0., 1.) * 112.).round() as u8,
                ),
            );
        }
    }
    for y in 0..N {
        for x in 0..N {
            let a = (y * (N + 1) + x) as u32;
            let b = a + 1;
            let c = a + (N + 1) as u32;
            mesh.add_triangle(a, b, c);
            mesh.add_triangle(b, c + 1, c);
        }
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    fn initial_draft(tool: Tool, op: MaskOp, points: Vec<[f32; 2]>) -> Draft {
        let mut before = Edits::default();
        let layer = before.masks.add_layer().unwrap();
        Draft {
            before,
            shown: before,
            rect: Rect::from_min_max(Pos2::ZERO, Pos2::new(100., 100.)),
            layer,
            tool,
            op,
            points,
            screen_points: vec![],
        }
    }
    #[test]
    fn draft_commit_candidate_is_bounded_and_preserves_prior_state() {
        let draft = initial_draft(
            Tool::Brush,
            MaskOp::Add,
            vec![[0.1, 0.1], [0.2, 0.2], [0.3, 0.3]],
        );
        let (after, last) = draft_stack(&draft, 0.05, 0.5, 0.9, 1.).unwrap();
        assert_eq!(last, 0);
        assert_eq!(after.count, 1);
        assert_eq!(after.stroke_pool.len(), 2);
        assert_eq!(draft.before.masks.count, 0);
        assert!(after.valid());
        let over = initial_draft(
            Tool::Brush,
            MaskOp::Subtract,
            (0..34).map(|i| [i as f32 / 35., 0.1]).collect(),
        );
        assert_eq!(draft_stack(&over, 0.05, 0.5, 1., 1.).unwrap().0.count, 1);
        let too_complex = initial_draft(Tool::Brush, MaskOp::Intersect,
            (0..500).map(|i| [i as f32 / 500., if i%2==0 {0.1} else {0.9}]).collect());
        assert!(draft_stack(&too_complex, 0.01, 0.5, 1., 1.).is_none());
        assert_eq!(over.before.masks.count, 0);
    }

    #[test]
    fn actual_pointer_frames_commit_one_curved_stroke_and_cancel_outside() {
        let ctx = egui::Context::default();
        let mut state = State { tool: Tool::Brush, overlay: false, ..Default::default() };
        let mut before = Edits::default();
        before.masks.add_layer().unwrap();
        let mut frame = |time, events: Vec<egui::Event>, edit: Edits| {
            let mut rect = Rect::NOTHING;
            let mut result = None;
            let _ = ctx.run(egui::RawInput {
                time: Some(time),
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO,egui::vec2(640.,480.))),
                ..Default::default()
            }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (r,response)=ui.allocate_exact_size(egui::vec2(400.,300.),egui::Sense::click_and_drag());
                    rect=r;
                    result=state.canvas(ui,r,&response,(edit,edit),true,&mut String::new());
                });
            });
            (rect,result)
        };
        let (rect,_) = frame(0.,vec![],before);
        let map=|x,y|Pos2::new(rect.left()+rect.width()*x,rect.top()+rect.height()*y);
        let pointer=|pos,pressed|egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE};
        let start=map(0.15,0.25);
        let p1=map(0.3,0.7);
        let p2=map(0.55,0.2);
        let p3=map(0.85,0.6);
        assert!(frame(0.1,vec![egui::Event::PointerMoved(start),pointer(start,true)],before).1.is_none());
        assert!(frame(0.2,vec![egui::Event::PointerMoved(p1),egui::Event::PointerMoved(p2)],before).1.is_none());
        let after=frame(0.3,vec![egui::Event::PointerMoved(p3),pointer(p3,false)],before).1.expect("released stroke");
        assert_eq!(after.masks.count,1);
        assert!(after.masks.valid());
        let MaskShape::Stroke{first,count,..}=after.masks.components[0].shape else {panic!()};
        let points=after.masks.stroke_points(first,count).unwrap();
        assert_eq!(points.len(),4,"both intermediate pointer events must persist");
        assert_eq!(points[0],quantize_stroke_point([0.15,0.25]).unwrap());
        assert_eq!(points[3],quantize_stroke_point([0.85,0.6]).unwrap());
        let outside=Pos2::new(rect.right()+30.,rect.bottom()+30.);
        assert!(frame(0.4,vec![egui::Event::PointerMoved(start),pointer(start,true)],after).1.is_none());
        assert!(frame(0.5,vec![egui::Event::PointerMoved(p1)],after).1.is_none());
        assert!(frame(0.6,vec![egui::Event::PointerMoved(outside),pointer(outside,false)],after).1.is_none());
        assert_eq!(after.masks.count,1);
    }

    #[test]
    fn prepared_overlay_mesh_matches_single_point_mapping() {
        let mut edit=Edits {crop:[0.10,0.04,0.02,0.08],turns:1,straighten:3.1,perspective:[0.12,-0.09],distortion:0.07,..Default::default()};
        let layer=edit.masks.add_layer().unwrap();
        edit.masks.layers[layer].adjustments.ev=0.5;
        let points:Vec<_>=(0..28u16).map(|i|[6000+i*1900,22000+(i%9)*2500]).collect();
        edit.masks.push_stroke(layer,MaskOp::Add,&points,0.06,0.5,0.85).unwrap();
        let rect=Rect::from_min_size(Pos2::new(-17.,8.),egui::vec2(650.,440.));
        let clip=rect.intersect(Rect::from_min_size(Pos2::new(0.,0.),egui::vec2(500.,380.)));
        let g=local_tools::CanvasGeometry::new(&edit,rect).unwrap();
        let sampler=edit.masks.sampler(layer,g.source_aspect()).unwrap();
        let old=overlay_mesh(clip,&sampler,|p|local_tools::to_source(p,&edit,rect,clip));
        let new=overlay_mesh(clip,&sampler,|p|g.to_source(p,clip));
        assert_eq!(old,new);
        assert_eq!(new.vertices.len(),1681);
    }

    #[test]
    #[ignore = "release diagnostic: actual overlay mesh construction, CPU only"]
    fn benchmark_prepared_overlay_mesh() {
        use std::{hint::black_box,time::Instant};
        let mut edit=Edits::default();
        let l=edit.masks.add_layer().unwrap();
        edit.masks.layers[l].adjustments.ev=0.75;
        let points:Vec<_>=(0..96u16).map(|i|[3000+i*600,18000+(i%24)*1300]).collect();
        edit.masks.push_stroke(l,MaskOp::Add,&points,0.025,0.5,0.8).unwrap();
        let rect=Rect::from_min_size(Pos2::ZERO,egui::vec2(700.,470.));
        for (name,edit) in [("straight",edit),("warped",Edits{turns:1,crop:[0.04,0.06,0.08,0.02],straighten:3.2,perspective:[0.12,-0.09],distortion:0.12,..edit})] {
            let create=|prepared:bool| {
                let g=local_tools::CanvasGeometry::new(&edit,rect).unwrap();
                let sampler=edit.masks.sampler(l,g.source_aspect()).unwrap();
                if prepared {overlay_mesh(rect,&sampler,|p|g.to_source(p,rect))}
                else {overlay_mesh(rect,&sampler,|p|local_tools::to_source(p,&edit,rect,rect))}
            };
            assert_eq!(create(false),create(true));
            let mut times=[Vec::new(),Vec::new()];
            for n in 0..14 {
                for i in [n%2,1-n%2]{
                    let now=Instant::now();
                    for _ in 0..20 {black_box(create(i==1));}
                    if n>=2{times[i].push(now.elapsed().as_secs_f64()*1000./20.);}
                }
            }
            for t in &mut times {t.sort_by(f64::total_cmp);}
            println!("{name} complete overlay CPU old={:.6} ms prepared={:.6} ms exact 1681 vertices",times[0][6],times[1][6]);
        }
    }

    #[test]
    fn source_geometry_and_range_request_are_explicit() {
        let d = initial_draft(Tool::Radial, MaskOp::Add, vec![[0.4, 0.4], [0.7, 0.6]]);
        let (m, _) = draft_stack(&d, 0.05, 0.5, 1., 1.).unwrap();
        match m.components[0].shape {
            MaskShape::Radial { center, radii, .. } => {
                assert_eq!(center, [0.4, 0.4]);
                assert!((radii[0] - 0.3).abs() < 1e-6);
                assert!((radii[1] - 0.2).abs() < 1e-6);
            }
            _ => panic!(),
        }
        let mut state = State::default();
        let mut edit = d.before;
        edit.masks
            .push_component(
                0,
                MaskOp::Add,
                MaskShape::Color {
                    target: [0.5; 3],
                    tolerance: 0.2,
                    feather: 0.1,
                },
            )
            .unwrap();
        assert!(has_range(&edit.masks, 0));
        state.component = Some(0);
        state.picking = true;
        state.overlay = false;
        assert_eq!(
            state.request(&edit),
            Some(MaskOverlayRequest {
                layer: 0,
                sample_base: true
            })
        );
        state.clear();
        assert_eq!(state.request(&edit), None);
    }
}

#[cfg(test)]
mod smart_selection_tests {
    use super::*;
    fn candidate(id: u32, alpha: Vec<u8>, source: [u8; 32]) -> Candidate {
        Candidate {
            label: "fixture".into(),
            category_id: id,
            isthing: id == 1,
            instance_index: Some(1),
            confidence: 0.9,
            coverage: 0.5,
            metadata: nefkon_core::mask_assets::MaskMetadata {
                source_sha256: source,
                model_sha256: [8; 32],
                model_id: "fixture".into(),
                model_version: "1".into(),
                label: "fixture".into(),
                preprocess: "full".into(),
                source_width: 2,
                source_height: 2,
                width: 2,
                height: 2,
            },
            alpha,
        }
    }
    fn cache_key(n: u64, strong: bool) -> SmartKey {
        let stamp = SmartStamp {
            len: 4,
            modified: None,
            identity: strong.then_some((1, n)),
            changed: strong.then_some((2, n as i64)),
        };
        SmartKey {
            photo: PathBuf::from(format!("photo-{n}.NEF")),
            mode: Mode::CameraMatched,
            source_stamp: stamp,
            model: Some(PathBuf::from("detr.onnx")),
            model_stamp: Some(stamp),
            backend: Backend::Cpu,
        }
    }
    fn cache_value(n: usize) -> Arc<Inference> {
        Arc::new(Inference {
            candidates: vec![candidate(1, vec![1; n], [7; 32])],
            backend: Backend::Cpu,
            provider_nodes: Default::default(),
            load_ms: 0.,
            inference_ms: 1.,
            post_ms: 0.,
            elapsed_ms: 1.,
            peak_rss_bytes_observed: None,
            cold_session: false,
            selected_query_model: false,
            host_elapsed_ms: 2.,
            source_prepare_ms: 1.,
            worker_start_ms: 0.,
            compiled_cache: None,
            compiled_cache_ms: None,
        })
    }
    #[test]
    fn smart_recent_cache_is_lru_byte_bounded_and_rejects_weak_cross_photo_reuse() {
        let mut cache = SmartCache::default();
        for n in 1..=4 {
            cache.insert(cache_key(n, true), cache_value(4));
        }
        assert!(cache.touch(&cache_key(1, true)));
        cache.insert(cache_key(5, true), cache_value(4));
        assert!(cache.get(&cache_key(1, true)).is_some());
        assert!(cache.get(&cache_key(2, true)).is_none());
        cache.insert(cache_key(6, false), cache_value(4));
        cache.photo_changed();
        assert!(cache.get(&cache_key(6, false)).is_none());
        cache.insert(cache_key(7, true), cache_value(20 * 1024 * 1024));
        cache.insert(cache_key(8, true), cache_value(20 * 1024 * 1024));
        assert!(cache.get(&cache_key(7, true)).is_none());
        assert!(cache.get(&cache_key(8, true)).is_some());
        let mut replaced = cache_key(8, true);
        replaced.source_stamp.changed = Some((3, 8));
        assert!(cache.get(&replaced).is_none());
    }
    #[test]
    fn smart_group_merges_actual_candidates_and_inverts_only_nonempty_subject() {
        let a = candidate(1, vec![255, 0, 128, 0], [7; 32]);
        let b = candidate(1, vec![0, 255, 64, 0], [7; 32]);
        let both = vec![a, b];
        let merged = merge_candidates(&both, &[0, 1], "所有人物", false).unwrap();
        assert_eq!(merged.alpha, [255, 255, 128, 0]);
        assert_eq!(merged.metadata.label, "所有人物");
        assert_eq!(merged.instance_index, None);
        let inverted = merge_candidates(&both, &[0, 1], "主体反选", true).unwrap();
        assert_eq!(inverted.alpha, [0, 0, 127, 255]);
        assert!(merge_candidates(&both, &[], "空选区", true).is_none());
        let empty = vec![candidate(1, vec![0; 4], [7; 32])];
        assert!(merge_candidates(&empty, &[0], "主体反选", true).is_none());
        let wrong = vec![both[0].clone(), candidate(1, vec![255; 4], [6; 32])];
        assert!(merge_candidates(&wrong, &[0, 1], "不同原片", false).is_none());
        assert_eq!(class_name(187), Some("天空"));
        assert_eq!(class_name(99999), None);
    }
}

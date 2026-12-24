use crate::utility::journal::{Journal, Queue};
use eframe::egui::{ColorImage, Context};
use nefkon_core::{
    Result,
    catalog::Edits,
    decode,
    engine::{self, Mode, Quality, Registry},
    output, render,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
};

pub struct Request {
    pub id: u64,
    pub path: PathBuf,
    pub edit: Edits,
    pub embedded: bool,
    pub full_pixels: bool,
    pub mode: Mode,
}

#[derive(Clone)]
pub struct Frame {
    pub image: ColorImage,
    pub label: String,
    pub native: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PreviewState {
    Loading,
    Ready,
    Failed,
}

pub enum Event {
    Preview(u64, Frame, Box<Edits>, PreviewState),
    Failed(u64, String),
    Thumb(PathBuf, ColorImage),
    Progress(String),
    Export(String),
    BatchDone(String, Option<Batch>),
    Comparison(u64, std::result::Result<Frame, String>),
}

enum Delivery {
    Single(PathBuf, Box<Edits>, PathBuf, Option<u32>, Mode),
    Batch(Batch, Option<PathBuf>, bool),
}

#[derive(PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Batch {
    pub items: Vec<(usize, PathBuf, Edits)>,
    pub ext: String,
    pub edge: Option<u32>,
    pub mode: Mode,
}

impl Queue for Batch {
    fn items_mut(&mut self) -> &mut Vec<(usize, PathBuf, Edits)> {
        &mut self.items
    }
    fn count(&self) -> usize {
        self.items.len()
    }
    fn validate(&self) -> Result<()> {
        if self.items.is_empty()
            || !matches!(self.ext.as_str(), "jpg" | "tif")
            || !matches!(self.edge, None | Some(2000))
        {
            return Err("批量导出设置无效".into());
        }
        let mut last = 0;
        for (number, path, edit) in &self.items {
            if *number <= last || !path.is_absolute() || !decode::is_raw(path) {
                return Err("批量导出文件顺序或路径无效".into());
            }
            last = *number;
            edit.validate()?;
        }
        Ok(())
    }
}

impl Batch {
    // Only remove work after a successful write. Preserve the original order
    // and settings even when the active folder changes during a batch.
    fn run(mut self, mut next: impl FnMut(usize, &Path, Edits) -> Option<bool>) -> Option<Self> {
        let mut stopped = false;
        self.items.retain(|(index, path, edit)| {
            if stopped {
                return true;
            }
            match next(*index, path, *edit) {
                Some(ok) => !ok,
                None => {
                    stopped = true;
                    true
                }
            }
        });
        (!self.items.is_empty()).then_some(self)
    }
}

#[test]
fn retry_omits_successes_and_reuses_failure_and_cancelled_snapshots() {
    let batch = Batch {
        items: (1..=5)
            .map(|n| {
                (
                    n,
                    PathBuf::from(n.to_string()),
                    Edits {
                        ev: n as f32,
                        ..Default::default()
                    },
                )
            })
            .collect(),
        mode: Mode::Auto,
        edge: Some(2000),
        ext: "tif".into(),
    };
    let retry = batch
        .run(|n, _, _| match n {
            2 => Some(false),
            4 => None,
            _ => Some(true),
        })
        .unwrap();
    assert_eq!((retry.ext.as_str(), retry.edge), ("tif", Some(2000)));
    assert!(retry.mode == Mode::Auto);
    let mut seen = Vec::new();
    assert!(
        retry
            .run(|_, p, e| {
                seen.push((p.to_path_buf(), e.ev));
                Some(true)
            })
            .is_none()
    );
    assert_eq!(seen, [("2".into(), 2.), ("4".into(), 4.), ("5".into(), 5.)]);
}
#[test]
fn batch_restart_preserves_sequence_without_overwriting_another_window() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("pending-raw.toml");
    let batch = Batch {
        items: (1..=4)
            .map(|i| {
                (
                    i,
                    tmp.path().join(format!("{i}.NEF")),
                    Edits {
                        ev: i as f32,
                        ..Default::default()
                    },
                )
            })
            .collect(),
        ext: "jpg".into(),
        edge: None,
        mode: Mode::Auto,
    };
    let mut journal = Journal::begin(&path, &batch, false).unwrap();
    journal.complete(1).unwrap();
    journal.complete(3).unwrap();
    assert!(Journal::restore::<Batch>(&path).is_err());
    drop(journal);
    let rest = Journal::restore::<Batch>(&path).unwrap().unwrap();
    assert_eq!(
        rest.items
            .iter()
            .map(|(i, _, e)| (*i, e.ev))
            .collect::<Vec<_>>(),
        [(2, 2.), (4, 4.)]
    );
    assert!(Journal::discard(&path, &batch).is_err());
    let mut retry = Journal::begin(&path, &rest, true).unwrap();
    retry.complete(4).unwrap();
    drop(retry);
    let final_one = Journal::restore::<Batch>(&path).unwrap().unwrap();
    assert_eq!(final_one.items.len(), 1);
    assert_eq!(final_one.items[0].0, 2);
    Journal::discard(&path, &final_one).unwrap();
    assert!(!path.exists());
}

#[test]
fn reject_untrusted_batch_paths_and_output_settings() {
    let mut q = Batch {
        items: vec![(1, PathBuf::from("relative.NEF"), Edits::default())],
        ext: "tif".into(),
        edge: None,
        mode: Mode::Independent,
    };
    assert!(q.validate().is_err());
    q.items[0].1 = std::path::absolute("input.NEF").unwrap();
    assert!(q.validate().is_ok());
    q.ext = "../unsafe".into();
    assert!(q.validate().is_err());
    q.ext = "jpg".into();
    q.edge = Some(0);
    assert!(q.validate().is_err());
}

pub struct Jobs {
    pub events: Receiver<Event>,
    pub generation: Arc<AtomicU64>,
    pub preview: Sender<Request>,
    pub comparison: Sender<(Request, std::sync::Weak<()>)>,
    thumbs: Sender<(u64, PathBuf)>,
    folder: Arc<AtomicU64>,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    export: Sender<Delivery>,
}

fn publish(ctx: &Context, tx: &Sender<Event>, event: Event) {
    if tx.send(event).is_ok() {
        ctx.request_repaint();
    }
}

fn to_color(image: &image::DynamicImage) -> ColorImage {
    let rgb = image.to_rgb8();
    ColorImage::from_rgb([rgb.width() as usize, rgb.height() as usize], &rgb)
}

fn texture_limit(ctx: &Context) -> u32 {
    ctx.input(|i| i.raw.max_texture_side.unwrap_or(8192)) as u32
}

fn frame(img: &image::DynamicImage, mut label: String, full: bool, limit: u32) -> Frame {
    let side = img.width().max(img.height());
    let native = full && side <= limit;
    if native {
        label.push_str(&format!(" [原尺寸纹理] {}×{}", img.width(), img.height()));
    } else if full {
        label.push_str(" [原尺寸纹理受限制]");
    }
    let edge = if full { limit } else { limit.min(2048) };
    let image = if side > edge {
        to_color(&img.thumbnail(edge, edge))
    } else {
        to_color(img)
    };
    Frame {
        image,
        label,
        native,
    }
}

#[test]
fn native_texture_requires_requested_quality_and_device_capacity() {
    let img = image::DynamicImage::new_rgb8(2400, 1200);
    let full = frame(&img, "RAW".into(), true, 2400);
    assert!(full.native);
    assert_eq!(full.image.size, [2400, 1200]);
    let limited = frame(&img, "RAW".into(), true, 1024);
    assert!(!limited.native);
    assert!(limited.label.contains("受限制"));
    assert_eq!(limited.image.size, [1024, 512]);
    let preview = frame(&img, "RAW".into(), false, 4096);
    assert!(!preview.native);
    assert_eq!(preview.image.size, [2048, 1024]);
}

// Keep a small memory-only cache of completed adjusted preview frames. The
// fingerprint includes the original file state, processing provider, complete
// appearance and device texture limit. Never retain full-size textures here.
#[derive(PartialEq, Clone)]
struct FrameKey {
    file: PathBuf,
    modified: std::time::SystemTime,
    len: u64,
    edit: Edits,
    provider: Option<&'static str>,
    mode: Mode,
    embedded: bool,
    limit: u32,
}
impl FrameKey {
    fn for_request(r: &Request, ctx: &Context, provider: Option<&'static str>) -> Option<Self> {
        if r.full_pixels {
            return None;
        }
        let m = std::fs::metadata(&r.path).ok()?;
        Some(Self {
            file: r.path.clone(),
            modified: m.modified().ok()?,
            len: m.len(),
            edit: r.edit.appearance(),
            provider,
            mode: r.mode,
            embedded: r.embedded,
            limit: texture_limit(ctx),
        })
    }
}
#[derive(Default)]
struct Cache {
    file: PathBuf,
    data: Option<Box<dyn engine::Prepared>>,
    provider: Option<&'static str>,
    info: String,
    full_pixels: bool,
    ready: std::collections::VecDeque<(FrameKey, Frame)>,
    source_info: Option<(std::time::SystemTime, u64)>,
}

impl Cache {
    fn display(
        &mut self,
        r: &Request,
        tx: &Sender<Event>,
        ctx: &Context,
        active: &AtomicU64,
        engines: &Registry,
    ) -> Result<()> {
        let raw = decode::is_raw(&r.path);
        let choice = if raw && !r.embedded {
            Some(engines.select(r.mode, &r.path, &r.edit)?)
        } else {
            None
        };
        let fingerprint = std::fs::metadata(&r.path)
            .ok()
            .and_then(|m| Some((m.modified().ok()?, m.len())));
        let provider = choice.as_ref().map(|c| c.source.provider);
        let key = FrameKey::for_request(r, ctx, provider);
        if let Some(key) = key.as_ref()
            && let Some(i) = self.ready.iter().position(|(k, _)| k == key)
        {
            let (key, frame) = self.ready.remove(i).unwrap();
            if active.load(Ordering::Acquire) == r.id {
                publish(
                    ctx,
                    tx,
                    Event::Preview(
                        r.id,
                        frame.clone(),
                        Box::new(r.edit.effective()),
                        PreviewState::Ready,
                    ),
                );
            }
            self.ready.push_front((key, frame));
            return Ok(());
        }
        if !raw {
            let img = render::adjust_rgb(decode::preview(&r.path)?, &r.edit)?;
            if active.load(Ordering::Acquire) == r.id {
                let info = format!(
                    "图像    {} × {}    独立 sRGB  {:+.2} EV",
                    img.width(),
                    img.height(),
                    r.edit.effective().ev
                );
                let rendered = frame(&img, info, r.full_pixels, texture_limit(ctx));
                if let Some(key) = key {
                    self.ready.push_front((key, rendered.clone()));
                    self.ready.truncate(4);
                }
                publish(
                    ctx,
                    tx,
                    Event::Preview(
                        r.id,
                        rendered,
                        Box::new(r.edit.effective()),
                        PreviewState::Ready,
                    ),
                );
            }
            return Ok(());
        }
        if r.path != self.file
            || self.source_info != fingerprint
            || r.embedded
            || r.full_pixels != self.full_pixels
            || choice.as_ref().map(|c| c.source.provider) != self.provider
        {
            self.data = None;
            self.file = PathBuf::new();
            self.source_info = None;
            let embedded = decode::preview(&r.path);
            match embedded {
                Ok(img) => {
                    let desc = if raw { "NEF 内嵌预览" } else { "图像" };
                    let info = format!("{desc}    {} × {}", img.width(), img.height());
                    if active.load(Ordering::Acquire) != r.id {
                        return Ok(());
                    }
                    publish(
                        ctx,
                        tx,
                        Event::Preview(
                            r.id,
                            // The interim embedded JPEG must never report RAW 1:1 readiness.
                            frame(
                                &img,
                                info,
                                r.full_pixels && (!raw || r.embedded),
                                texture_limit(ctx),
                            ),
                            Box::default(),
                            if raw && !r.embedded {
                                PreviewState::Loading
                            } else {
                                PreviewState::Ready
                            },
                        ),
                    );
                }
                Err(e) if !raw || r.embedded => return Err(e),
                Err(_) => {}
            }
            if !raw || r.embedded || active.load(Ordering::Acquire) != r.id {
                return Ok(());
            }
            let Some(c) = &choice else { return Ok(()) };
            let prepared = c.prepare(
                &r.path,
                if r.full_pixels {
                    Quality::Full
                } else {
                    Quality::Preview(2048)
                },
            )?;
            if active.load(Ordering::Acquire) != r.id {
                return Ok(());
            }
            self.info = prepared.description().to_owned();
            self.provider = Some(c.source.provider);
            self.data = Some(prepared);
            self.file = r.path.clone();
            self.source_info = fingerprint;
            self.full_pixels = r.full_pixels;
        }
        if let Some(data) = &self.data
            && active.load(Ordering::Acquire) == r.id
        {
            let rgb = data.render(&r.edit)?;
            let source = choice
                .as_ref()
                .map(|c| c.source.label())
                .unwrap_or_default();
            let info = format!(
                "RAW 显影 · 实验    {}    {:+.2} EV   [{source}]",
                self.info,
                r.edit.effective().ev,
            );
            let rendered = frame(
                &image::DynamicImage::ImageRgb16(rgb),
                info,
                r.full_pixels,
                texture_limit(ctx),
            );
            if active.load(Ordering::Acquire) == r.id {
                if let Some(key) = key {
                    self.ready.push_front((key, rendered.clone()));
                    self.ready.truncate(4);
                }
                publish(
                    ctx,
                    tx,
                    Event::Preview(
                        r.id,
                        rendered,
                        Box::new(r.edit.effective()),
                        PreviewState::Ready,
                    ),
                );
            }
        }
        Ok(())
    }
}

pub fn output_path(path: &Path, e: Edits, ext: &str) -> Result<PathBuf> {
    let dir = path
        .parent()
        .unwrap_or(Path::new("."))
        .join("NefKon Exports");
    std::fs::create_dir_all(&dir)?;
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let base = format!("{stem}_{:+.2}EV", e.effective().ev);
    let mut out = dir.join(format!("{base}.{ext}"));
    for i in 2.. {
        if !out.try_exists()? {
            break;
        }
        out = dir.join(format!("{base}_{i}.{ext}"));
    }
    Ok(out)
}
fn save(
    source: &Path,
    edit: Edits,
    dest: &Path,
    edge: Option<u32>,
    mode: Mode,
    engines: &Registry,
) -> Result<String> {
    let (pixels, label) = if decode::is_raw(source) {
        let selected = engines.select(mode, source, &edit)?;
        (
            selected.prepare(source, Quality::Full)?.render(&edit)?,
            selected.source.label(),
        )
    } else {
        (
            render::adjust_rgb(decode::preview(source)?, &edit)?.into_rgb16(),
            "RGB · sRGB".to_owned(),
        )
    };
    let profile = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .map(|dir| dir.join("System32/spool/drivers/color/sRGB Color Space Profile.icm"))
        .map(std::fs::read)
        .transpose()?;
    output::export(dest, render::limit_edge(pixels, edge)?, profile)?;
    Ok(label)
}

impl Jobs {
    pub fn start(context: &Context, engines: Registry) -> Self {
        let (send, events) = mpsc::channel();
        let (preview, requests) = mpsc::channel::<Request>();
        let generation = Arc::new(AtomicU64::new(0));
        let active = generation.clone();
        let ctx = context.clone();
        let tx = send.clone();
        let preview_engines = engines.clone();
        thread::spawn(move || {
            let mut cache = Cache::default();
            for r in requests {
                if r.id != active.load(Ordering::Acquire) {
                    continue;
                }
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    cache.display(&r, &tx, &ctx, &active, &preview_engines)
                })) {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => publish(&ctx, &tx, Event::Failed(r.id, e.to_string())),
                    Err(_) => {
                        cache = Cache::default();
                        publish(&ctx, &tx, Event::Failed(r.id, "解码失败".into()));
                    }
                }
            }
        });
        let (comparison, compare_requests) = mpsc::channel::<(Request, std::sync::Weak<()>)>();
        let compare_engines = engines.clone();
        let tx = send.clone();
        let ctx = context.clone();
        thread::spawn(move || {
            for (r, ticket) in compare_requests {
                // Each pane owns just its latest ticket, also dropped on leaving compare mode.
                if ticket.strong_count() == 0 {
                    continue;
                }
                let limit = texture_limit(&ctx);
                let result = std::panic::catch_unwind(|| -> Result<Frame> {
                    if !decode::is_raw(&r.path) || r.embedded {
                        let img = decode::preview(&r.path)?;
                        if decode::is_raw(&r.path) {
                            return Ok(frame(&img, "内嵌预览".into(), r.full_pixels, limit));
                        }
                        let rendered = render::adjust_rgb(img, &r.edit)?;
                        return Ok(frame(&rendered, "图像".into(), r.full_pixels, limit));
                    }
                    let choice = compare_engines.select(r.mode, &r.path, &r.edit)?;
                    let quality = if r.full_pixels {
                        Quality::Full
                    } else {
                        Quality::Preview(2048)
                    };
                    let prepared = choice.prepare(&r.path, quality)?;
                    if ticket.strong_count() == 0 {
                        return Err("已取消".into());
                    }
                    let rendered = prepared.render(&r.edit)?;
                    Ok(frame(
                        &image::DynamicImage::ImageRgb16(rendered),
                        choice.source.label(),
                        r.full_pixels,
                        limit,
                    ))
                });
                let value = match result {
                    Ok(Ok(v)) => Ok(v),
                    Ok(Err(e)) => Err(e.to_string()),
                    Err(_) => Err("对比显影异常".into()),
                };
                if ticket.strong_count() > 0 {
                    publish(&ctx, &tx, Event::Comparison(r.id, value));
                }
            }
        });
        let (thumbs, queue) = mpsc::channel::<(u64, PathBuf)>();
        let folder = Arc::new(AtomicU64::new(0));
        let current = folder.clone();
        let ctx = context.clone();
        let tx = send.clone();
        thread::spawn(move || {
            for (id, path) in queue {
                if id != current.load(Ordering::Acquire) {
                    continue;
                }
                if let Ok(Ok(img)) = std::panic::catch_unwind(|| decode::preview(&path))
                    && id == current.load(Ordering::Acquire)
                {
                    publish(
                        &ctx,
                        &tx,
                        Event::Thumb(path, to_color(&img.thumbnail(200, 140))),
                    );
                }
            }
        });
        let (export, queue) = mpsc::channel::<Delivery>();
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop = cancel.clone();
        let ctx = context.clone();
        thread::spawn(move || {
            for job in queue {
                let (path, edit, dest, edge, mode) = match job {
                    Delivery::Single(path, edit, dest, edge, mode) => {
                        (path, *edit, dest, edge, mode)
                    }
                    Delivery::Batch(batch, path, retry) => {
                        let mut journal = match path
                            .as_deref()
                            .map(|p| Journal::begin(p, &batch, retry))
                            .transpose()
                        {
                            Ok(journal) => journal,
                            Err(e) => {
                                publish(
                                    &ctx,
                                    &send,
                                    Event::BatchDone(
                                        format!("未开始导出，请重新读取批量队列。{e}"),
                                        None,
                                    ),
                                );
                                continue;
                            }
                        };
                        let mut journal_error = None;
                        let (ext, edge, mode) = (batch.ext.clone(), batch.edge, batch.mode);
                        let total = batch.items.len();
                        let mut ok = 0;
                        let mut fail = 0;
                        let mut errors = Vec::new();
                        let mut sources = std::collections::BTreeSet::new();
                        let pending = batch.run(|id, p, e| {
                            let n = ok + fail + 1;
                            if journal_error.is_some() || stop.load(Ordering::Acquire) {
                                return None;
                            }
                            publish(
                                &ctx,
                                &send,
                                Event::Progress(format!(
                                    "批量导出 {}/{} · {}",
                                    n,
                                    total,
                                    p.file_name().unwrap_or_default().to_string_lossy()
                                )),
                            );
                            let r = std::panic::catch_unwind(|| -> Result<String> {
                                let out = output_path(p, e, &ext)?;
                                save(p, e, &out, edge, mode, &engines)
                            });
                            match r {
                                Ok(Ok(source)) => {
                                    ok += 1;
                                    sources.insert(source);
                                    if let Some(j) = journal.as_mut()
                                        && let Err(err) = j.complete(id)
                                    {
                                        journal_error = Some(format!(
                                            "进度未能确认，请先检查最后一张输出。{err}"
                                        ));
                                        return Some(false);
                                    }
                                    Some(true)
                                }
                                result => {
                                    fail += 1;
                                    if errors.len() < 3 {
                                        let why = match result {
                                            Ok(Err(e)) => e.to_string(),
                                            _ => "解码异常".into(),
                                        };
                                        errors.push(format!(
                                            "{}: {why}",
                                            p.file_name().unwrap_or_default().to_string_lossy()
                                        ));
                                    }
                                    Some(false)
                                }
                            }
                        });
                        if pending.is_none()
                            && let Some(j) = journal.take()
                            && let Err(err) = j.clear()
                        {
                            journal_error = Some(format!("已完成，队列清理失败。{err}"));
                        }
                        drop(journal);
                        if let Some(err) = journal_error {
                            errors.insert(0, err);
                        }
                        publish(
                            &ctx,
                            &send,
                            Event::BatchDone(
                                format!(
                                    "批量结束：成功 {ok}，失败 {fail}，未执行 {}。{} [{}]",
                                    total - ok - fail,
                                    errors.join("；"),
                                    sources.into_iter().collect::<Vec<_>>().join("; ")
                                ),
                                pending,
                            ),
                        );
                        continue;
                    }
                };
                let message = match std::panic::catch_unwind(|| {
                    save(&path, edit, &dest, edge, mode, &engines)
                }) {
                    Ok(Ok(source)) => format!(
                        "已导出 {:+.2} EV   {}   [{source}]",
                        edit.effective().ev,
                        dest.display()
                    ),
                    Ok(Err(e)) => format!("导出失败   {e}"),
                    Err(_) => "导出失败，解码异常".into(),
                };
                publish(&ctx, &send, Event::Export(message));
            }
        });
        Self {
            events,
            generation,
            preview,
            comparison,
            thumbs,
            folder,
            cancel,
            export,
        }
    }
    pub fn batch(&self, batch: Batch, path: Option<PathBuf>, retry: bool) {
        self.cancel.store(false, Ordering::Release);
        let _ = self.export.send(Delivery::Batch(batch, path, retry));
    }
    pub fn cancel_batch(&self) {
        self.cancel.store(true, Ordering::Release);
    }
    pub fn folder(&self, files: &[PathBuf]) {
        let id = self.folder.fetch_add(1, Ordering::AcqRel) + 1;
        for path in files {
            let _ = self.thumbs.send((id, path.clone()));
        }
    }
    pub fn export(&self, path: PathBuf, edit: Edits, dest: PathBuf, edge: Option<u32>, mode: Mode) {
        let _ = self
            .export
            .send(Delivery::Single(path, Box::new(edit), dest, edge, mode));
    }
}

use crate::{
    export_progress::Progress,
    utility::journal::{Journal, Queue},
};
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

mod mac_ahead;
mod mac_raster;
mod mask_preview;
pub use mask_preview::{MaskOverlayRequest, MaskPreview};

pub struct Request {
    pub id: u64,
    pub path: PathBuf,
    pub edit: Edits,
    pub embedded: bool,
    pub full_pixels: bool,
    pub preview_edge: u32,
    pub mode: Mode,
    pub mask_overlay: Option<MaskOverlayRequest>,
}

/// A tone-analysis request rides the existing preview worker, never a second
/// concurrent source decoder. Its ticket and preview generation cancel stale work.
pub(super) struct AutoRequest {
    pub generation: u64,
    pub path: PathBuf,
    pub edit: Edits,
    pub mode: Mode,
    pub preview_edge: u32,
    pub ticket: std::sync::Weak<()>,
    pub result: Sender<std::result::Result<AutoResult, String>>,
}
pub(super) struct AutoResult {
    pub tone: nefkon_core::auto_tone::AutoTone,
    pub stamp: Option<FileStamp>,
    #[cfg(test)]
    pub reused: bool,
}
impl AutoRequest {
    fn cancelled(&self, active: &AtomicU64) -> bool {
        self.ticket.strong_count() == 0 || active.load(Ordering::Acquire) != self.generation
    }
}

enum PreviewMessage {
    Render(Request),
    Auto(AutoRequest),
}
pub struct PreviewSender(Sender<PreviewMessage>);
impl PreviewSender {
    pub fn send(&self, request: Request) -> std::result::Result<(), &'static str> {
        self.0.send(PreviewMessage::Render(request)).map_err(|_| "preview worker closed")
    }
    pub(super) fn auto(&self, request: AutoRequest) -> bool {
        self.0.send(PreviewMessage::Auto(request)).is_ok()
    }
}

#[derive(Clone)]
pub struct Frame {
    pub image: Arc<ColorImage>,
    pub histogram: Box<[[u32; 256]; 3]>,
    pub label: String,
    pub native: bool,
    pub source_dimensions: Option<[u32; 2]>,
    pub resolved_edits: Option<Box<Edits>>,
    pub source: Option<nefkon_core::engine::Source>,
    pub stamp: Option<FileStamp>,
    pub mask_preview: Option<MaskPreview>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewState {
    Loading,
    Ready,
    Failed,
}

pub enum Event {
    Preview(u64, PathBuf, Frame, Box<Edits>, PreviewState),
    AiProgress(u64, engine::AiProgress),
    Failed(u64, String),
    Offline(u64, PathBuf, bool),
    Export(String),
    BatchDone(String, Option<Batch>),
    Comparison(u64, std::result::Result<Frame, String>),
}

enum Delivery {
    Single(PathBuf, Box<Edits>, String, Option<u32>, Mode),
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
    ahead: Sender<Option<mac_ahead::Plan>>,
    pub events: Receiver<Event>,
    pub generation: Arc<AtomicU64>,
    pub preview: PreviewSender,
    pub interim: Sender<(u64, PathBuf)>,
    pub comparison: Sender<(Request, std::sync::Weak<()>)>,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    export: Sender<(Delivery, Progress)>,
    pub progress: Option<Progress>,
}

impl Drop for Jobs {
    fn drop(&mut self) {
        // Invalidate outstanding preview/inference operations and ask the batch
        // worker to stop; the process Job Object is the backstop on forced exit.
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.cancel.store(true, Ordering::Release);
        let _ = self.ahead.send(None);
    }
}
// Diagnostic only; no file or per-frame work in normal usage. Include
// process and request generations so isolated system tests can prove identity.
pub(super) fn preview_trace(action: &str, id: u64, path: &Path, detail: &str) {
    use std::io::Write;
    use std::sync::{Mutex, OnceLock};
    static TRACE: OnceLock<Option<Mutex<std::fs::File>>> = OnceLock::new();
    static TRACE_START: OnceLock<std::time::Instant> = OnceLock::new();
    if let Some(file) = TRACE.get_or_init(|| {
        std::env::var_os("NEFKON_PREVIEW_TRACE")
            .and_then(|p| {
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(p)
                    .ok()
            })
            .map(Mutex::new)
    }) && let Ok(mut file) = file.lock()
    {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .replace(['\t', '\r', '\n'], "_");
        let _ = writeln!(
            file,
            "{}\t{id}\t{action}\t{name}\t{detail}\t{}",
            std::process::id(),
            TRACE_START.get_or_init(std::time::Instant::now).elapsed().as_micros()
        );
    }
}
fn publish(ctx: &Context, tx: &Sender<Event>, event: Event) {
    if let Event::Preview(id, path, frame, shown, state) = &event
        && std::env::var_os("NEFKON_PREVIEW_TRACE").is_some()
    {
        preview_trace(
            "deliver",
            *id,
            path,
            &format!(
                "{state:?} ev={:+.2} {}x{}",
                shown.ev, frame.image.size[0], frame.image.size[1]
            ),
        );
    }
    if tx.send(event).is_ok() {
        ctx.request_repaint();
    }
}

pub(super) fn to_color(image: &image::DynamicImage) -> ColorImage {
    use eframe::egui::Color32;
    use rayon::prelude::*;
    let size = [image.width() as usize, image.height() as usize];
    match image {
        image::DynamicImage::ImageRgb8(rgb) => return ColorImage::from_rgb(size, rgb),
        image::DynamicImage::ImageRgb16(rgb)
            if rgb.color_space() == image::metadata::Cicp::SRGB
                && rgb.as_raw().len() == size[0] * size[1] * 3 =>
        {
            // Match image's full-range u16 rounding directly in the RGBA buffer.
            let display = |p: &[u16; 3]| {
                let [r, g, b] = p.map(|v| ((u32::from(v) + 128) / 257) as u8);
                Color32::from_rgb(r, g, b)
            };
            let src = rgb.as_raw().as_chunks::<3>().0;
            let pixels = if src.len() < 65536 {
                src.iter().map(display).collect()
            } else {
                src.par_iter().with_min_len(16384).map(display).collect()
            };
            return ColorImage::new(size, pixels);
        }
        _ => {}
    }
    let rgb = image.to_rgb8();
    ColorImage::from_rgb(size, &rgb)
}

// Candidate: keep the conversion parallel and indexed, accumulating local
// histograms alongside pixel production. Only merge per Rayon task.
#[cfg(all(windows, target_arch = "x86_64"))]
fn rgb16_color_histogram(rgb: &nefkon_core::Rgb16) -> (ColorImage, [[u32; 256]; 3]) {
    use eframe::egui::Color32;
    use rayon::prelude::*;
    type Histogram = [[u32; 256]; 3];
    struct Local<'a> {
        bins: Histogram,
        merged: &'a std::sync::Mutex<Histogram>,
    }
    impl Drop for Local<'_> {
        fn drop(&mut self) {
            let mut total = self.merged.lock().expect("histogram accumulator");
            for (a,b) in total.as_flattened_mut().iter_mut().zip(self.bins.as_flattened()) {
                *a += *b;
            }
        }
    }
    let merged = std::sync::Mutex::new([[0; 256]; 3]);
    let pixels = rgb.as_raw().as_chunks::<3>().0.par_iter().with_min_len(65536)
        .map_init(|| Local { bins: [[0; 256]; 3], merged: &merged }, |acc, p| {
            let [r,g,b]=p.map(|v| ((u32::from(v)+128)/257) as u8);
            acc.bins[0][r as usize]+=1;
            acc.bins[1][g as usize]+=1;
            acc.bins[2][b as usize]+=1;
            Color32::from_rgb(r,g,b)
        }).collect();
    let size=[rgb.width() as usize,rgb.height() as usize];
    (ColorImage::new(size,pixels), merged.into_inner().expect("histogram accumulator"))
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
#[ignore = "local real RGB16 export; compare exact pixel/hist conversion stage"]
fn rgb16_histogram_real_ab() {
    let input=PathBuf::from(std::env::var_os("NEFKON_BENCH_RGB16").expect("local RGB16 TIFF"));
    let original=image::open(input).unwrap().into_rgb16();
    let full=image::DynamicImage::ImageRgb16(original);
    let preview=full.thumbnail(2048,2048);
    if let Ok(mode) = std::env::var("NEFKON_HIST_PROBE_MODE") {
        let rgb = full.as_rgb16().unwrap();
        let t = std::time::Instant::now();
        for _ in 0..100 {
            if mode == "new" {
                std::hint::black_box(rgb16_color_histogram(rgb));
            } else {
                let color = to_color(&full);
                std::hint::black_box(crate::image_histogram(&color));
                std::hint::black_box(color);
            }
        }
        println!("RGB16_HIST_RESOURCE mode={mode} n=100 elapsed_ms={:.3}",t.elapsed().as_secs_f64()*1000.);
        return;
    }
    for img in [&preview,&full] {
        let rgb=img.as_rgb16().expect("RGB16 source");
        assert_eq!(rgb.color_space(), image::metadata::Cicp::SRGB);
        let mut old=Vec::new();
        let mut new=Vec::new();
        for i in 0..32 {
            let mut reference=None;
            let mut candidate=None;
            for reuse in if i%2==0 {[false,true]} else {[true,false]} {
                let t=std::time::Instant::now();
                if reuse {
                    candidate=Some(rgb16_color_histogram(rgb));
                    let ms=t.elapsed().as_secs_f64()*1000.;
                    if i>=2 {new.push(ms);}
                } else {
                    let color=to_color(img);
                    let hist=crate::image_histogram(&color);
                    reference=Some((color,hist));
                    let ms=t.elapsed().as_secs_f64()*1000.;
                    if i>=2 {old.push(ms);}
                }
            }
            let (a,h)=reference.unwrap();
            let (b,k)=candidate.unwrap();
            assert_eq!(h,k);
            assert!(a==b,"exact RGBA image mismatch");
        }
        old.sort_by(f64::total_cmp);new.sort_by(f64::total_cmp);
        println!("RGB16_HIST {}x{} p50_old={:.3} p50_new={:.3} p95_old={:.3} p95_new={:.3}",rgb.width(),rgb.height(),old[15],new[15],old[28],new[28]);
    }
}

#[test]
fn display_matches_rgb8_and_histogram_at_every_u16_value() {
    let src = nefkon_core::Rgb16::from_fn(256, 256, |x, y| {
        let n = (x + y * 256) as u16;
        image::Rgb([n, !n, n.rotate_left(5)])
    });
    let img = image::DynamicImage::ImageRgb16(src);
    let reference = ColorImage::from_rgb([256, 256], &img.to_rgb8());
    assert_eq!(to_color(&img), reference);
    let mut bins = [257; 256];
    bins[0] = 129;
    bins[255] = 129;
    assert_eq!(crate::image_histogram(&reference), [bins; 3]);
}

fn color_and_histogram(image: &image::DynamicImage) -> (ColorImage, [[u32; 256]; 3]) {
    #[cfg(all(windows, target_arch = "x86_64"))]
    if let image::DynamicImage::ImageRgb16(rgb) = image
        && rgb.color_space() == image::metadata::Cicp::SRGB
        && rgb.as_raw().len() == rgb.width() as usize * rgb.height() as usize * 3
        && rgb.as_raw().len() >= 3 * 256 * 1024
    {
        return rgb16_color_histogram(rgb);
    }
    let image = to_color(image);
    let histogram = crate::image_histogram(&image);
    (image, histogram)
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn fused_display_matches_original_for_all_u16_values_and_fallback_inputs() {
    let rgb=nefkon_core::Rgb16::from_fn(521,509, |x,y| {
        let n=(x+521*y) as u16;
        image::Rgb([n,!n,n.rotate_left(5)])
    });
    for img in [
        image::DynamicImage::ImageRgb16(rgb),
        image::DynamicImage::new_rgb8(33,17),
        image::DynamicImage::new_rgba8(1025,517),
    ] {
        let a=to_color(&img);
        let (b,h)=color_and_histogram(&img);
        assert!(a==b);
        assert_eq!(crate::image_histogram(&a),h);
    }
}
fn texture_limit(ctx: &Context) -> u32 {
    // RawInput carries the limit only once; InputState persists it across frames.
    ctx.input(|i| i.max_texture_side) as u32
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
    let (image, histogram) = if side > edge {
        if let Some(image) = mac_raster::preview(img, &Edits::default(), edge) {
            let histogram = crate::image_histogram(&image);
            (image, histogram)
        } else {
            color_and_histogram(&img.thumbnail(edge, edge))
        }
    } else {
        color_and_histogram(img)
    };
    Frame {
        histogram: Box::new(histogram),
        image: Arc::new(image),
        label,
        native,
        source_dimensions: None,
        resolved_edits: None,
        source: None,
        stamp: None,
        mask_preview: None,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FileStamp {
    modified: std::time::SystemTime,
    len: u64,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
    #[cfg(windows)]
    identity: (u64, u64),
    #[cfg(windows)]
    change: Option<i64>,
}

impl FileStamp {
    pub(super) fn read(path: &Path) -> Option<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        #[cfg(windows)]
        let (m, identity, change) = nefkon_desktop::file_snapshot_with_change(path)?;
        #[cfg(not(windows))]
        let m = std::fs::metadata(path).ok()?;
        Some(Self {
            modified: m.modified().ok()?,
            len: m.len(),
            #[cfg(unix)]
            identity: (m.dev(), m.ino(), m.ctime(), m.ctime_nsec()),
            #[cfg(windows)]
            identity: identity?,
            #[cfg(windows)]
            change,
        })
    }
}

// Keep a small memory-only cache of completed adjusted preview frames. The
// fingerprint includes the original file state, processing provider, complete
// appearance and device texture limit. Never retain full-size textures here.
#[derive(PartialEq, Clone)]
struct FrameKey {
    file: PathBuf,
    stamp: FileStamp,
    edit: Edits,
    provider: Option<&'static str>,
    mode: Mode,
    embedded: bool,
    limit: u32,
}
impl FrameKey {
    fn for_request(
        r: &Request,
        ctx: &Context,
        provider: Option<&'static str>,
        fingerprint: Option<FileStamp>,
    ) -> Option<Self> {
        // AI frames are keyed by cryptographic source/model/runtime identity in
        // the engine. A timestamp-only ready-frame key must never bypass that
        // verification (including same-ID model replacement).
        if r.full_pixels
            || r.mask_overlay.is_some()
            || r.edit.masks.contains_raster()
            || r.edit.effective().ai_denoise > 0
        {
            return None;
        }
        Some(Self {
            file: r.path.clone(),
            stamp: fingerprint?,
            edit: r.edit.appearance(),
            provider,
            mode: r.mode,
            embedded: r.embedded,
            limit: texture_limit(ctx),
        })
    }
}
#[cfg(test)]
type BeforePublish = Box<dyn FnOnce(&Path)>;
#[derive(Default)]
struct Cache {
    raw_denoise: u8,
    ai_denoise: u8,
    ai_model: u8,
    ai_detail: u8,
    ahead: mac_ahead::Slot,
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    metal: Option<nefkon_apple::MetalPreview>,
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    metal_ready: bool,
    raster: Option<(image::DynamicImage, decode::RasterColor)>,
    file: PathBuf,
    data: Option<Box<dyn engine::Prepared>>,
    provider: Option<&'static str>,
    mode: Mode,
    info: String,
    full_pixels: bool,
    preview_edge: u32,
    ready: std::collections::VecDeque<(FrameKey, Frame)>,
    source_info: Option<FileStamp>,
    #[cfg(test)]
    before_publish: Option<BeforePublish>,
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn metal_preview(
    cache: &mut Option<nefkon_apple::MetalPreview>,
    metal_ready: &mut bool,
    input: render::DisplayInput<'_>,
    limit: u32,
    ready: &mut std::collections::VecDeque<(FrameKey, Frame)>,
) -> Option<(ColorImage, [[u32; 256]; 3])> {
    let [w, h] = input.size;
    if w.max(h) > limit.min(2048) || w * h < 256 * 1024 {
        return None;
    }
    if !*metal_ready {
        match (cache.as_mut(), input.aligned) {
            (Some(existing), Some(aligned)) => {
                if !existing.update_aligned(aligned, input.size) {
                    *cache = None;
                    return None;
                }
            }
            (None, Some(aligned)) => {
                *cache = nefkon_apple::MetalPreview::new_aligned(aligned, input.size);
            }
            (Some(existing), None) => {
                if !existing.update(input.linear, input.size) {
                    *cache = None;
                    return None;
                }
            }
            (None, None) => {
                *cache = nefkon_apple::MetalPreview::new(input.linear, input.size);
            }
        }
        *metal_ready = cache.is_some();
    }
    let mut counts = [[0; 256]; 3];
    let rgba =
        cache
            .as_mut()?
            .render_counted(input.cuts, input.gains, input.orientation, &mut counts)?;
    let size = if input.orientation >= 5 {
        [h, w]
    } else {
        [w, h]
    };
    let size = size.map(|n| n as usize);
    // Recycle an evicted frame that no texture, reference or UI still owns,
    // or copy directly into a fresh ColorImage without a redundant zero-fill pass.
    let image = if ready.len() == 4
        && ready
            .back()
            .is_some_and(|(_, f)| f.image.size == size && Arc::strong_count(&f.image) == 1)
    {
        let mut recycled = Arc::try_unwrap(ready.pop_back()?.1.image).ok()?;
        bytemuck::cast_slice_mut(&mut recycled.pixels).copy_from_slice(rgba);
        recycled
    } else {
        ColorImage::from_rgba_premultiplied(size, rgba)
    };
    Some((image, counts))
}

#[derive(Debug)]
struct SourceChanged;
impl std::fmt::Display for SourceChanged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("原片在预览期间发生变化，请重新选择照片")
    }
}
impl std::error::Error for SourceChanged {}
fn mask_stamps(
    path: &Path,
    edit: &Edits,
) -> Result<Vec<(nefkon_core::mask_assets::MaskAssetId, FileStamp)>> {
    nefkon_core::mask_assets::referenced_ids(edit)
        .into_iter()
        .map(|id| {
            let p = nefkon_core::mask_assets::asset_path(path, id)?;
            Ok((id, FileStamp::read(&p).ok_or("智能蒙版资产不可用")?))
        })
        .collect()
}
fn verify_mask_stamps(
    path: &Path,
    edit: &Edits,
    expected: &[(nefkon_core::mask_assets::MaskAssetId, FileStamp)],
) -> Result<()> {
    if mask_stamps(path, edit)? != expected {
        return Err("智能蒙版资产在显影期间发生变化".into());
    }
    Ok(())
}
fn verify_source_stamp(path: &Path, expected: Option<FileStamp>) -> Result<()> {
    if expected.is_some() && FileStamp::read(path) != expected {
        return Err(Box::new(SourceChanged));
    }
    Ok(())
}
/// Box sampling is exact for normalized sRGB RGB8/16. Fallback is the existing
/// image-crate path, which owns unusual metadata/alpha behavior.
fn auto_analysis_thumbnail(
    source: &image::DynamicImage,
    edge: u32,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<image::DynamicImage> {
    if let Some(native) = crate::raster_reduce::downsample_native(source, edge, cancelled) {
        return Some(native);
    }
    if cancelled() {
        return None;
    }
    let reduced = source.thumbnail(edge, edge);
    (!cancelled()).then_some(reduced)
}

impl Cache {
    fn recommend_auto(
        &self,
        request: &AutoRequest,
        active: &AtomicU64,
        engines: &Registry,
    ) -> Result<AutoResult> {
        use nefkon_core::auto_tone;
        let cancelled = || request.cancelled(active);
        if cancelled() || !auto_tone::can_apply(&request.edit) {
            return Err("自动分析已取消".into());
        }
        request.edit.validate()?;
        let started = std::time::Instant::now();
        let stamp = FileStamp::read(&request.path);
        let same_source = stamp.is_some() && self.source_info == stamp && self.file == request.path;
        let neutral = auto_tone::analysis_recipe(request.edit);
        let edge = request.preview_edge.clamp(512, 1280);
        let assets = nefkon_core::mask_assets::MaskAssets::default();
        let (rgb, reused) = if decode::is_raw(&request.path) {
            if request.mode == Mode::AlternateRequired {
                return Err("严格原厂模式不支持独立自动调整".into());
            }
            let choice = engines.select(request.mode, &request.path, &neutral)?;
            let settings = neutral.effective();
            let cached = self.data.as_ref().filter(|_| {
                same_source && !self.full_pixels && self.preview_edge <= 2048
                    && self.mode == request.mode && self.provider == Some(choice.source.provider)
                    && self.raw_denoise == settings.raw_denoise && self.ai_denoise == settings.ai_denoise
                    && self.ai_model == settings.ai_model && self.ai_detail == settings.ai_detail
            });
            if let Some(prepared) = cached {
                (prepared.render_controlled_with_assets(&neutral, &assets, &cancelled)?, true)
            } else {
                let prepared = choice.prepare_for_view_controlled(
                    &request.path, Quality::Preview(edge),
                    &engine::AiControl { cancelled: &cancelled, progress: &|_| {} },
                )?;
                if cancelled() { return Err("自动分析已取消".into()); }
                (prepared.render_controlled_with_assets(&neutral, &assets, &cancelled)?, false)
            }
        } else {
            // Reuse the decoded working-space source, but never copy a full
            // 24MP RGB buffer merely to analyze a set of ordinary sliders.
            let (image, reused) = if let Some((decoded, _)) = self.raster.as_ref().filter(|_| same_source) {
                (if decoded.width().max(decoded.height())<=edge { decoded.clone() } else { auto_analysis_thumbnail(decoded, edge, &cancelled).ok_or("自动调整已取消")? }, true)
            } else {
                let (decoded, _) = decode::raster(&request.path, None)?;
                (if decoded.width().max(decoded.height())<=edge { decoded } else { auto_analysis_thumbnail(&decoded, edge, &cancelled).ok_or("自动调整已取消")? }, false)
            };
            if cancelled() { return Err("自动分析已取消".into()); }
            (render::adjust_rgb_with_assets(image, &neutral, &assets)?.into_rgb16(), reused)
        };
        if cancelled() { return Err("自动分析已取消".into()); }
        let tone = auto_tone::recommend(rgb.as_raw().as_chunks::<3>().0).ok_or("无法分析照片")?;
        let size = rgb.dimensions();
        drop(rgb);
        verify_source_stamp(&request.path, stamp)?;
        if cancelled() { return Err("自动分析已取消".into()); }
        preview_trace("auto-ready", request.generation, &request.path, &format!("reuse={reused} {}x{} elapsed_ms={:.1}",size.0,size.1,started.elapsed().as_secs_f64()*1000.));
        Ok(AutoResult { tone, stamp, #[cfg(test)] reused })
    }

    fn verify_publish(&mut self, path: &Path, stamp: Option<FileStamp>) -> Result<()> {
        #[cfg(test)]
        if let Some(action) = self.before_publish.take() {
            action(path);
        }
        verify_source_stamp(path, stamp)
    }
    fn invalidate_source(&mut self, path: &Path) {
        self.data = None;
        self.raster = None;
        self.source_info = None;
        self.ready.retain(|(key, _)| key.file != path);
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            self.metal_ready = false;
            self.metal = None;
        }
    }
    fn display(
        &mut self,
        r: &Request,
        tx: &Sender<Event>,
        ctx: &Context,
        active: &AtomicU64,
        engines: &Registry,
    ) -> Result<()> {
        let first = self.display_once(r, tx, ctx, active, engines);
        // Retry at most once when a source changes concurrently. Never cache or
        // publish mixed-era pixels; a repeatedly changing file gets a clear error.
        if first
            .as_ref()
            .is_err_and(|e| e.downcast_ref::<SourceChanged>().is_some())
        {
            self.invalidate_source(&r.path);
            if active.load(Ordering::Acquire) == r.id {
                return self.display_once(r, tx, ctx, active, engines);
            }
        }
        first
    }
    fn display_once(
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
        let fingerprint = FileStamp::read(&r.path);
        if fingerprint.is_none()
            && matches!(
                std::fs::metadata(&r.path),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound
            )
        {
            self.data = None;
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            {
                self.metal_ready = false;
                self.metal = None;
            }
            {
                self.raster = None;
            }
            if active.load(Ordering::Acquire) == r.id {
                let dir_missing = r.path.parent().is_some_and(|p| !p.exists());
                publish(ctx, tx, Event::Offline(r.id, r.path.clone(), dir_missing));
            }
            return Ok(());
        }
        let mask_stamps_before = if r.embedded {
            Vec::new()
        } else {
            mask_stamps(&r.path, &r.edit)?
        };
        let assets = if r.embedded {
            nefkon_core::mask_assets::MaskAssets::default()
        } else {
            nefkon_core::mask_assets::MaskAssets::load(&r.path, &r.edit)?
        };
        let provider = choice.as_ref().map(|c| c.source.provider);
        let preview_edge=if !r.full_pixels && r.mask_overlay.is_none()
            && choice.as_ref().is_some_and(|c|c.requires_verified_render())
            && engines.select(Mode::AlternateRequired,&r.path,&r.edit).is_ok_and(|c|c.requires_verified_render()) {
            r.preview_edge.clamp(512,2048)
        } else {2048};
        // Release the previous linear buffer even on fitted frame hits or
        // switching to a raster file, before allocating any new pixels.
        if self.data.is_some()
            && (r.edit.effective().ai_denoise > 0
                || r.path != self.file
                || fingerprint.is_none()
                || self.source_info != fingerprint
                || r.full_pixels != self.full_pixels
                || preview_edge != self.preview_edge
                || self.raw_denoise != r.edit.effective().raw_denoise
                || self.ai_denoise != r.edit.effective().ai_denoise
                || self.ai_model != r.edit.effective().ai_model
                || self.ai_detail != r.edit.effective().ai_detail
                || self.provider != provider
                || self.mode != r.mode)
        {
            self.data = None;
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            {
                self.metal_ready = false;
                if !raw || r.full_pixels || provider != Some("rust") {
                    self.metal = None;
                }
            }
        }
        if raw || r.path != self.file || fingerprint.is_none() || fingerprint != self.source_info {
            self.raster = None;
        }
        // Native provider cache hits still need current runtime/dependency verification.
        let key = if choice
            .as_ref()
            .is_some_and(|c| c.requires_verified_render())
        {
            None
        } else {
            FrameKey::for_request(r, ctx, provider, fingerprint)
        };
        if let Some(key) = key.as_ref()
            && let Some(i) = self.ready.iter().position(|(k, _)| k == key)
        {
            let (key, frame) = self.ready.remove(i).unwrap();
            self.verify_publish(&r.path, fingerprint)?;
            if active.load(Ordering::Acquire) == r.id {
                publish(
                    ctx,
                    tx,
                    Event::Preview(
                        r.id,
                        r.path.clone(),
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
            let cached = self.raster.take();
            let (decoded, color) = match cached {
                Some(cached) => cached,
                None => decode::raster(&r.path, None)?,
            };
            let limit = texture_limit(ctx);
            let mut retain_source = |img: image::DynamicImage| {
                if fingerprint.is_some() && img.as_bytes().len() <= mac_raster::CACHE_BYTES {
                    self.file.clone_from(&r.path);
                    self.source_info = fingerprint;
                    self.raster = Some((img, color));
                }
            };
            if active.load(Ordering::Acquire) != r.id {
                retain_source(decoded);
                return Ok(());
            }
            let info = |w, h| {
                let space = match color {
                    decode::RasterColor::Converted => "ICC → sRGB",
                    decode::RasterColor::Unsupported => "ICC 未识别，按 sRGB 处理",
                    _ => "独立 sRGB",
                };
                format!(
                    "图像    {w} × {h}    {space}  {}",
                    super::input_edit::exposure_caption(&r.path, r.edit.effective().ev)
                )
            };
            let fast = if !r.full_pixels {
                mac_raster::preview(&decoded, &r.edit, limit.min(2048))
                    .map(|image| {
                        preview_trace("fitted-raster-simple", r.id, &r.path, "exact independent channel lookup");
                        let histogram = crate::image_histogram(&image);
                        (image, histogram)
                    })
                    .or_else(|| {
                        if r.embedded || r.mask_overlay.is_some() {
                            return None;
                        }
                        let cancelled = || active.load(Ordering::Acquire) != r.id;
                        let (w, h, pixels, histogram) = render::fitted_raster_display(
                            &decoded, &r.edit, limit.min(2048), &cancelled,
                        )?;
                        preview_trace("fitted-raster", r.id, &r.path, "exact global transfer box resample");
                        Some((
                            ColorImage::from_rgb([w as usize, h as usize], &pixels.into_flattened()),
                            histogram,
                        ))
                    })
            } else {
                None
            };
            // The independent raster path otherwise renders up to three full
            // frames merely to inspect one mask. Reuse the normal pre-mask
            // stage for overlay and eyedropper, just as the RAW path does.
            let combined = r.mask_overlay.filter(|request| {
                fast.is_none()
                    && !r.embedded
                    && request.layer < nefkon_core::masks::MAX_LAYERS
                    && r.edit.independent_effective().appearance() != Edits::default()
                    && decoded.color_space() == image::metadata::Cicp::SRGB
                    && matches!(
                        &decoded,
                        image::DynamicImage::ImageRgb8(_) | image::DynamicImage::ImageRgb16(_)
                    )
            });
            let mut mask_preview = if combined.is_some() {
                None
            } else {
                r.mask_overlay.and_then(|request| {
                    if r.embedded || active.load(Ordering::Acquire) != r.id {
                        return None;
                    }
                    mask_preview::build(request, |layer| {
                        if active.load(Ordering::Acquire) != r.id {
                            return Ok(None);
                        }
                        let raster = decoded.clone();
                        match layer {
                            Some(index) => render::adjust_rgb_mask_preview_with_assets(
                                raster, &r.edit, index, &assets,
                            ),
                            None => render::adjust_rgb_mask_base_preview_with_assets(
                                raster, &r.edit, &assets,
                            ),
                        }
                        .map(Some)
                    })
                    .ok()
                    .flatten()
                })
            };
            let mut rendered = if let Some((image, histogram)) = fast {
                let effective = r.edit.independent_effective().appearance();
                let [_, _, w, h] = render::turned_crop_pixel_rect(decoded.width(), decoded.height(), effective.turns, effective.crop)
                    .ok_or("invalid fitted raster crop")?;
                let label = info(w, h);
                retain_source(decoded);
                Frame {
                    histogram: Box::new(histogram),
                    image: Arc::new(image),
                    label,
                    native: false,
                    source_dimensions: None,
                    resolved_edits: None,
                    source: None,
                    stamp: fingerprint,
                    mask_preview: None,
                }
            } else {
                if active.load(Ordering::Acquire) != r.id {
                    return Ok(());
                }
                // Keep the source for unsupported LUT operations as well, but cap
                // duplicate source storage and do not retain on native/full view.
                let decoded = if !r.full_pixels
                    && fingerprint.is_some()
                    && decoded.as_bytes().len() <= mac_raster::CACHE_BYTES
                {
                    let input = mac_raster::editing_input(&decoded, &r.edit);
                    retain_source(decoded);
                    input
                } else {
                    decoded
                };
                let img = if let Some(request) = combined {
                    let cancelled = || active.load(Ordering::Acquire) != r.id;
                    match mask_preview::combined_raster(
                        request, decoded, &r.edit, &assets, &cancelled,
                    ) {
                        Ok((image, preview)) => {
                            mask_preview = preview;
                            image::DynamicImage::ImageRgb16(image)
                        }
                        Err(_) if cancelled() => return Ok(()),
                        Err(_) => {
                            // An optional plane must not prevent the ordinary
                            // edited preview. Recover from the retained source
                            // or re-open only on the exceptional path.
                            let decoded = match self.raster.as_ref() {
                                Some((source, _)) => source.clone(),
                                None => decode::raster(&r.path, None)?.0,
                            };
                            render::adjust_rgb_with_assets(decoded, &r.edit, &assets)?
                        }
                    }
                } else {
                    render::adjust_rgb_with_assets(decoded, &r.edit, &assets)?
                };
                if active.load(Ordering::Acquire) != r.id {
                    return Ok(());
                }
                frame(&img, info(img.width(), img.height()), r.full_pixels, limit)
            };
            rendered.mask_preview = mask_preview;
            if !r.embedded {
                verify_mask_stamps(&r.path, &r.edit, &mask_stamps_before)?;
            }
            rendered.stamp = fingerprint;
            self.verify_publish(&r.path, fingerprint)?;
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
                        r.path.clone(),
                        rendered,
                        Box::new(r.edit.effective()),
                        PreviewState::Ready,
                    ),
                );
            }
            return Ok(());
        }
        let mut predicted: Option<Frame> = None;
        if self.data.is_none() {
            if r.embedded {
                let img = decode::preview(&r.path)?;
                if active.load(Ordering::Acquire) == r.id {
                    let info = format!("NEF 内嵌预览    {} × {}", img.width(), img.height());
                    let mut rendered = frame(&img, info, r.full_pixels, texture_limit(ctx));
                    rendered.stamp = fingerprint;
                    self.verify_publish(&r.path, fingerprint)?;
                    publish(
                        ctx,
                        tx,
                        Event::Preview(
                            r.id,
                            r.path.clone(),
                            rendered,
                            Box::default(),
                            PreviewState::Ready,
                        ),
                    );
                }
                return Ok(());
            }
            let Some(c) = &choice else { return Ok(()) };
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            if !r.full_pixels
                && c.source.provider == "rust"
                && std::env::var_os("NEFKON_DISABLE_METAL_PREVIEW").is_none()
            {
                nefkon_apple::MetalPreview::warm_up();
            }
            let load = || {
                let quality = if r.full_pixels {
                    Quality::Full
                } else {
                    Quality::Preview(preview_edge)
                };
                if r.edit.effective().ai_denoise > 0 {
                    let cancelled = || active.load(Ordering::Acquire) != r.id;
                    let report = |p| {
                        if !cancelled() {
                            publish(ctx, tx, Event::AiProgress(r.id, p));
                        }
                    };
                    let control = engine::AiControl {
                        cancelled: &cancelled,
                        progress: &report,
                    };
                    c.prepare_for_view_controlled(&r.path, quality, &control)
                } else {
                    c.prepare_for_view(&r.path, quality)
                }
            };
            let prepared = if r.mode != Mode::CameraMatched
                && c.source.provider == "rust"
                && !r.full_pixels
                && r.edit.effective().ai_denoise == 0
                && !r.edit.masks.contains_raster()
                && let Some(loaded) = self.ahead.take(r, fingerprint, texture_limit(ctx), active)
            {
                predicted = loaded.rendered;
                loaded.data
            } else {
                if active.load(Ordering::Acquire) != r.id {
                    return Ok(());
                }
                load()?
            };
            // A later edit may still need the exact same decoded source. Keep
            // its fingerprint, but never publish pixels for an obsolete id.
            self.info = prepared.description().to_owned();
            self.raw_denoise = r.edit.effective().raw_denoise;
            self.ai_denoise = r.edit.effective().ai_denoise;
            self.ai_model = r.edit.effective().ai_model;
            self.ai_detail = r.edit.effective().ai_detail;
            self.provider = Some(c.source.provider);
            self.mode = r.mode;
            self.data = Some(prepared);
            self.file = r.path.clone();
            self.source_info = fingerprint;
            self.full_pixels = r.full_pixels;
            self.preview_edge=preview_edge;
        }
        if let Some(data) = &self.data
            && active.load(Ordering::Acquire) == r.id
        {
            let limit = texture_limit(ctx);
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            let gpu = if predicted.is_none()
                && !r.full_pixels
                && std::env::var_os("NEFKON_DISABLE_METAL_PREVIEW").is_none()
            {
                data.display_input(&r.edit).and_then(|input| {
                    metal_preview(
                        &mut self.metal,
                        &mut self.metal_ready,
                        input,
                        limit,
                        &mut self.ready,
                    )
                })
            } else {
                None
            };
            #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
            let gpu: Option<(ColorImage, [[u32; 256]; 3])> = None;
            let source = choice
                .as_ref()
                .map(|c| c.source.label())
                .unwrap_or_default();
            let info = format!(
                "RAW 显影 · 实验    {}    {:+.2} EV   [{source}]",
                self.info,
                r.edit.effective().ev,
            );
            let mut combined_mask = None;
            let mut rendered = if let Some(mut frame) = predicted {
                frame.label = info;
                frame
            } else if let Some((image, histogram)) = gpu {
                Frame {
                    histogram: Box::new(histogram),
                    image: Arc::new(image),
                    label: format!("{info} [Metal]"),
                    native: false,
                    source_dimensions: None,
                    resolved_edits: None,
                    source: None,
                    stamp: fingerprint,
                    mask_preview: None,
                }
            } else if let Some((w, h, pixels, histogram)) = data.render_display_rgb8(
                &r.edit,
                if r.full_pixels {
                    limit
                } else {
                    limit.min(2048)
                },
            ) {
                if active.load(Ordering::Acquire) != r.id {
                    return Ok(());
                }
                let label = if r.full_pixels {
                    format!("{info} [原尺寸就绪] {w}×{h}")
                } else {
                    info
                };
                Frame {
                    image: Arc::new(ColorImage::from_rgb(
                        [w as usize, h as usize],
                        &pixels.into_flattened(),
                    )),
                    histogram: Box::new(histogram),
                    label,
                    native: r.full_pixels,
                    source_dimensions: None,
                    resolved_edits: None,
                    source: None,
                    stamp: fingerprint,
                    mask_preview: None,
                }
            } else {
                let cancelled = || active.load(Ordering::Acquire) != r.id;
                let rgb = if let Some(result) = r.mask_overlay.and_then(|request| {
                    mask_preview::combined(request, data.as_ref(), &r.edit, &assets, &cancelled)
                }) {
                    let (rgb, mask) = result?;
                    combined_mask = Some(mask);
                    rgb
                } else {
                    data.render_controlled_with_assets(&r.edit, &assets, &cancelled)?
                };
                if active.load(Ordering::Acquire) != r.id {
                    return Ok(());
                }
                frame(
                    &image::DynamicImage::ImageRgb16(rgb),
                    info,
                    r.full_pixels,
                    limit,
                )
            };
            let actual_fallback = data.actual_source();
            rendered.source = actual_fallback
                .clone()
                .or_else(|| choice.as_ref().map(|c| c.source.clone()));
            if let Some(actual) = &actual_fallback {
                rendered.label = format!(
                    "RAW 显影 · {:+.2} EV [{}]",
                    r.edit.effective().ev,
                    actual.label()
                );
            }
            rendered.source_dimensions = data.source_dimensions();
            if r.mode == Mode::CameraMatched {
                rendered.resolved_edits = Some(Box::new(data.resolved_edits(&r.edit)));
            }
            rendered.mask_preview = combined_mask.unwrap_or_else(|| {
                r.mask_overlay.and_then(|request| {
                    if r.embedded || active.load(Ordering::Acquire) != r.id {
                        return None;
                    }
                    mask_preview::build(request, |layer| {
                        let cancelled = || active.load(Ordering::Acquire) != r.id;
                        if cancelled() {
                            return Ok(None);
                        }
                        data.render_mask_preview_with_assets(&r.edit, layer, &assets, &cancelled)
                    })
                    .ok()
                    .flatten()
                })
            });
            if !r.embedded {
                verify_mask_stamps(&r.path, &r.edit, &mask_stamps_before)?;
            }
            rendered.stamp = fingerprint;
            self.verify_publish(&r.path, fingerprint)?;
            if active.load(Ordering::Acquire) == r.id {
                if actual_fallback.is_none()
                    && let Some(key) = key
                {
                    self.ready.push_front((key, rendered.clone()));
                    self.ready.truncate(4);
                }
                publish(
                    ctx,
                    tx,
                    Event::Preview(
                        r.id,
                        r.path.clone(),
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

fn output_path(path: &Path, e: Edits, ext: &str) -> Result<PathBuf> {
    let dir = path
        .parent()
        .unwrap_or(Path::new("."))
        .join("NefKon Exports");
    std::fs::create_dir_all(&dir)?;
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let base = format!("{stem}_{}", super::input_edit::exposure_file_suffix(path,e.effective().ev));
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
    ext: &str,
    edge: Option<u32>,
    mode: Mode,
    engines: &Registry,
    progress: &Progress,
) -> Result<(String, PathBuf)> {
    progress.file(source);
    let dest = output_path(source, edit, ext)?;
    let color = crate::export_progress::OutputColor::Srgb(crate::platform::srgb_profile()?);
    let (pixels, label) = progress.render(
        source,
        &edit,
        mode,
        engines,
        edge.map(|n| (n, false)),
        &color,
    )?;
    output::export_with_progress(
        &dest,
        pixels,
        color.icc().map(<[u8]>::to_owned),
        output::Options::default(),
        None,
        None,
        &progress.encoding(),
    )?;
    Ok((label, dest))
}

impl Jobs {
    pub fn plan_next(&self, ctx: &Context, next: Option<(PathBuf, Edits)>) {
        let plan = next.map(|(path, edit)| mac_ahead::Plan {
            path,
            edit,
            limit: texture_limit(ctx),
        });
        let _ = self.ahead.send(plan);
    }

    pub fn start(context: &Context, engines: Registry) -> Self {
        let (send, events) = mpsc::channel();
        let (preview, requests) = mpsc::channel::<PreviewMessage>();
        let generation = Arc::new(AtomicU64::new(0));
        let finished = Arc::new(AtomicU64::new(0));
        let (interim, intake) = mpsc::channel::<(u64, PathBuf)>();
        let active = generation.clone();
        let done = finished.clone();
        let ctx = context.clone();
        let tx = send.clone();
        // Camera previews must not wait behind a previous photo's demosaic.
        // One decoder only, even while the user holds down the arrow key.
        thread::spawn(move || {
            for (id, path) in intake {
                let needed =
                    || active.load(Ordering::Acquire) == id && done.load(Ordering::Acquire) != id;
                if !needed() {
                    continue;
                }
                // Wait past fast RAW preview prepares (~40-70 ms) so embedded JPEG decode
                // only fires for slower/larger RAWs (e.g. Z8 HE / 45 MP) and never competes
                // with fast interactive RAW switching.
                thread::sleep(std::time::Duration::from_millis(85));
                if !needed() {
                    continue;
                }
                let stamp = FileStamp::read(&path);
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    #[cfg(target_os = "macos")]
                    if let Some(frame) = mac_raster::interim(&path, texture_limit(&ctx)) {
                        return Some(frame);
                    }
                    let img = decode::preview(&path).ok()?;
                    if !needed() {
                        return None;
                    }
                    let info = format!("NEF 内嵌预览    {} × {}", img.width(), img.height());
                    Some(frame(&img, info, false, texture_limit(&ctx)))
                }));
                if let Ok(Some(mut img)) = result
                    && needed()
                    && verify_source_stamp(&path, stamp).is_ok()
                {
                    img.stamp = stamp;
                    publish(
                        &ctx,
                        &tx,
                        Event::Preview(
                            id,
                            path.clone(),
                            img,
                            Box::default(),
                            PreviewState::Loading,
                        ),
                    );
                }
            }
        });
        let active = generation.clone();
        let ctx = context.clone();
        let tx = send.clone();
        let preview_engines = engines.clone();
        let (ahead, slot) = mac_ahead::start(engines.clone());
        thread::spawn(move || {
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            nefkon_apple::user_initiated_worker();
            let new_cache = || Cache {
                ahead: slot.clone(),
                ..Default::default()
            };
            let mut cache = new_cache();
            let mut coalesce_sdk = false;
            let mut buffered = None;
            while let Some(message) = buffered.take().or_else(|| requests.recv().ok()) {
                let mut r = match message {
                    PreviewMessage::Render(request) => request,
                    PreviewMessage::Auto(request) => {
                        coalesce_sdk = false;
                        if !request.cancelled(&active) {
                            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(||
                                cache.recommend_auto(&request, &active, &preview_engines)
                            ));
                            let result = match result {
                                Ok(value) => value.map_err(|e| e.to_string()),
                                Err(_) => {cache = new_cache();Err("自动分析失败".into())}
                            };
                            if !request.cancelled(&active) && request.result.send(result).is_ok() {
                                ctx.request_repaint();
                            }
                        }
                        continue;
                    }
                };
                // A cancelled external render is much slower than a slider tick.
                // Drain only that burst. Never swallow a distinct Auto command
                // or delay fitted brush/eyedropper work.
                if coalesce_sdk {
                    while !r.embedded
                        && (r.full_pixels || r.mask_overlay.is_none())
                        && matches!(r.mode, Mode::Auto | Mode::AlternateRequired)
                        && decode::is_raw(&r.path)
                    {
                        match requests.recv_timeout(std::time::Duration::from_millis(35)) {
                            Ok(PreviewMessage::Render(newer)) => r = newer,
                            Ok(other) => {buffered = Some(other);break;}
                            Err(_) => break,
                        }
                    }
                }
                if r.id != active.load(Ordering::Acquire) {
                    continue;
                }
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    cache.display(&r, &tx, &ctx, &active, &preview_engines)
                })) {
                    Ok(Ok(())) => finished.store(r.id, Ordering::Release),
                    Ok(Err(e)) => {
                        if active.load(Ordering::Acquire) == r.id {
                            publish(&ctx, &tx, Event::Failed(r.id, e.to_string()));
                        }
                    }
                    Err(_) => {
                        cache = new_cache();
                        publish(&ctx, &tx, Event::Failed(r.id, "解码失败".into()));
                    }
                }
                // All verified external workers have an expensive process boundary.
                // Apply the same short burst coalescing on Windows, not to Rust/Core Image.
                coalesce_sdk = active.load(Ordering::Acquire) != r.id
                    && matches!(r.mode, Mode::Auto | Mode::AlternateRequired)
                    && !r.embedded
                    && decode::is_raw(&r.path)
                    && preview_engines
                        .select(r.mode, &r.path, &r.edit)
                        .is_ok_and(|c| c.requires_verified_render());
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
                let stamp = FileStamp::read(&r.path);
                let result = std::panic::catch_unwind(|| -> Result<Frame> {
                    let stamps = if r.embedded {
                        Vec::new()
                    } else {
                        mask_stamps(&r.path, &r.edit)?
                    };
                    let assets = if r.embedded {
                        nefkon_core::mask_assets::MaskAssets::default()
                    } else {
                        nefkon_core::mask_assets::MaskAssets::load(&r.path, &r.edit)?
                    };
                    if !decode::is_raw(&r.path) || r.embedded {
                        let img = decode::preview(&r.path)?;
                        if ticket.strong_count() == 0 {
                            return Err("已取消".into());
                        }
                        if decode::is_raw(&r.path) {
                            return Ok(frame(&img, "内嵌预览".into(), r.full_pixels, limit));
                        }
                        let rendered = render::adjust_rgb_with_assets(img, &r.edit, &assets)?;
                        verify_mask_stamps(&r.path, &r.edit, &stamps)?;
                        if ticket.strong_count() == 0 {
                            return Err("已取消".into());
                        }
                        return Ok(frame(&rendered, "图像".into(), r.full_pixels, limit));
                    }
                    let choice = compare_engines.select(r.mode, &r.path, &r.edit)?;
                    let quality = if r.full_pixels {
                        Quality::Full
                    } else {
                        Quality::Preview(2048)
                    };
                    let cancelled = || ticket.strong_count() == 0;
                    let prepared = if r.edit.effective().ai_denoise > 0 {
                        choice.prepare_for_view_controlled(
                            &r.path,
                            quality,
                            &engine::AiControl {
                                cancelled: &cancelled,
                                progress: &|_| {},
                            },
                        )?
                    } else {
                        choice.prepare(&r.path, quality)?
                    };
                    if cancelled() {
                        return Err("已取消".into());
                    }
                    let rendered =
                        prepared.render_controlled_with_assets(&r.edit, &assets, &cancelled)?;
                    verify_mask_stamps(&r.path, &r.edit, &stamps)?;
                    let actual = prepared
                        .actual_source()
                        .unwrap_or_else(|| choice.source.clone());
                    let dimensions = prepared.source_dimensions();
                    let resolved = (r.mode == Mode::CameraMatched)
                        .then(|| Box::new(prepared.resolved_edits(&r.edit)));
                    drop(prepared);
                    if ticket.strong_count() == 0 {
                        return Err("已取消".into());
                    }
                    let mut result = frame(
                        &image::DynamicImage::ImageRgb16(rendered),
                        actual.label(),
                        r.full_pixels,
                        limit,
                    );
                    result.source_dimensions = dimensions;
                    result.source = Some(actual);
                    result.resolved_edits = resolved;
                    Ok(result)
                });
                let value = match result {
                    Ok(Ok(v)) => verify_source_stamp(&r.path, stamp)
                        .map(|_| v)
                        .map_err(|e| e.to_string()),
                    Ok(Err(e)) => Err(e.to_string()),
                    Err(_) => Err("对比显影异常".into()),
                };
                if ticket.strong_count() > 0 {
                    publish(&ctx, &tx, Event::Comparison(r.id, value));
                }
            }
        });
        let (export, queue) = mpsc::channel::<(Delivery, Progress)>();
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop = cancel.clone();
        let ctx = context.clone();
        thread::spawn(move || {
            for (job, progress) in queue {
                let (path, edit, ext, edge, mode) = match job {
                    Delivery::Single(path, edit, ext, edge, mode) => (path, *edit, ext, edge, mode),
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
                            if journal_error.is_some() || stop.load(Ordering::Acquire) {
                                return None;
                            }
                            let r = std::panic::catch_unwind(|| {
                                save(p, e, &ext, edge, mode, &engines, &progress)
                            });
                            progress.processed(matches!(r, Ok(Ok(_))));
                            match r {
                                Ok(Ok((source, _))) => {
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
                let result = std::panic::catch_unwind(|| {
                    save(&path, edit, &ext, edge, mode, &engines, &progress)
                });
                progress.processed(matches!(result, Ok(Ok(_))));
                let message = match result {
                    Ok(Ok((source, dest))) => format!(
                        "已导出 {}   {}   [{source}]",
                        super::input_edit::exposure_caption(&path,edit.effective().ev),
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
            ahead,
            generation,
            preview: PreviewSender(preview),
            interim,
            comparison,
            cancel,
            export,
            progress: None,
        }
    }
    pub fn batch(&mut self, batch: Batch, path: Option<PathBuf>, retry: bool) {
        self.cancel.store(false, Ordering::Release);
        let progress = Progress::new(
            batch.items.len(),
            batch.ext == "jpg",
            Some(self.cancel.clone()),
        );
        self.progress = Some(progress.clone());
        let _ = self
            .export
            .send((Delivery::Batch(batch, path, retry), progress));
    }
    pub fn export(&mut self, path: PathBuf, edit: Edits, ext: &str, edge: Option<u32>, mode: Mode) {
        let progress = Progress::new(1, ext == "jpg", None);
        self.progress = Some(progress.clone());
        let job = Delivery::Single(path, Box::new(edit), ext.to_owned(), edge, mode);
        let _ = self.export.send((job, progress));
    }
}

#[cfg(test)]
#[test]
#[ignore = "release timing, synthetic 24 MP JPEG"]
fn macos_raster_edit_latency() {
    use std::time::Instant;
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("曝光.jpg");
    image::RgbImage::from_fn(6000, 4000, |x, y| {
        image::Rgb([(x / 8) as u8, (y / 8) as u8, (x ^ y) as u8])
    })
    .save(&path)
    .unwrap();
    let ctx = Context::default();
    let engines = Registry::default();
    let mut cache = Cache::default();
    let (tx, rx) = mpsc::channel();
    let mut timings = Vec::new();
    let mut baseline = Vec::new();
    for id in 0..=11 {
        let r = Request {
                preview_edge: 2048,
            mask_overlay: None,
            id,
            path: path.clone(),
            edit: Edits {
                ev: id as f32 * 0.12,
                ..Default::default()
            },
            embedded: false,
            full_pixels: false,
            mode: Mode::Independent,
        };
        let start = Instant::now();
        cache
            .display(&r, &tx, &ctx, &AtomicU64::new(id), &engines)
            .unwrap();
        let Event::Preview(got, _, frame, _, PreviewState::Ready) = rx.try_recv().unwrap() else {
            panic!()
        };
        let elapsed = start.elapsed();
        assert_eq!(got, id);
        if id == 0 {
            println!("first JPEG {elapsed:?}");
        } else {
            timings.push(elapsed);
        }
        if matches!(id, 0 | 1 | 11) {
            let legacy_started = Instant::now();
            let reference = render::adjust_rgb(decode::preview(&path).unwrap(), &r.edit).unwrap();
            let want = to_color(&reference.thumbnail(2048, 2048));
            baseline.push(legacy_started.elapsed());
            assert!(frame.image.as_ref() == &want, "preview mismatch for {id}");
        }
    }
    timings.sort();
    println!(
        "24 MP JPEG edit n=11 p50={:?} max={:?}",
        timings[5], timings[10]
    );
    println!("24 MP exact old decode+render+thumbnail times={baseline:?}");
}

// Real configured-provider regression: use a disposable public RAW copy and the
// same full-size TIFF save path as the desktop export worker (no resize).
#[cfg(test)]
#[test]
#[ignore = "requires NEFKON_BENCH_NEF and the installed AI runtime"]
fn ai_export_real_raw_full_size() {
    let source = PathBuf::from(std::env::var_os("NEFKON_BENCH_NEF").expect("public sample"));
    let original = std::fs::read(&source).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let copy = temp.path().join("verification.NEF");
    std::fs::copy(&source, &copy).unwrap();
    let edit = Edits {
        ai_denoise: 50,
        ai_detail: 15,
        ..Default::default()
    };
    let engines = Registry::default();
    let choice = engines.select(Mode::Independent, &copy, &edit).unwrap();
    assert_eq!(choice.source.provider, "RawNIND AI");
    let progress = Progress::new(1, false, None);
    let started = std::time::Instant::now();
    let (label, dest) = save(
        &copy,
        edit,
        "tif",
        None,
        Mode::Independent,
        &engines,
        &progress,
    )
    .unwrap();
    let dimensions = image::image_dimensions(&dest).unwrap();
    assert!(dimensions.0 > 5000 && dimensions.1 > 3000, "{dimensions:?}");
    let rgb = image::open(&dest).unwrap();
    assert_eq!(rgb.color(), image::ColorType::Rgb16);
    assert_eq!(std::fs::read(&source).unwrap(), original);
    assert_eq!(std::fs::read(&copy).unwrap(), original);
    println!(
        "AI_EXPORT_REAL provider={label} dims={dimensions:?} bytes={} seconds={:.3}",
        std::fs::metadata(dest).unwrap().len(),
        started.elapsed().as_secs_f64()
    );
}

#[test]
fn ai_frames_cannot_bypass_verified_engine_cache() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("public.NEF");
    std::fs::write(&path, b"synthetic").unwrap();
    let ctx = Context::default();
    let stamp = FileStamp::read(&path);
    let mut request = Request {
                preview_edge: 2048,
        mask_overlay: None,
        id: 1,
        path,
        edit: Edits::default(),
        embedded: false,
        full_pixels: false,
        mode: Mode::Independent,
    };
    assert!(FrameKey::for_request(&request, &ctx, Some("rust"), stamp).is_some());
    request.edit.ai_denoise = 50;
    assert!(FrameKey::for_request(&request, &ctx, Some("RawNIND AI"), stamp).is_none());
}

#[test]
fn replaced_raster_during_render_is_retried_before_publication() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("photo.png");
    let replacement = folder.path().join("replacement.png");
    image::RgbImage::from_pixel(32, 24, image::Rgb([10, 20, 30]))
        .save(&path)
        .unwrap();
    image::RgbImage::from_pixel(32, 24, image::Rgb([200, 40, 70]))
        .save(&replacement)
        .unwrap();
    let old = folder.path().join("old.png");
    let mut cache = Cache {
        before_publish: Some(Box::new(move |p| {
            std::fs::rename(p, &old).unwrap();
            std::fs::rename(replacement, p).unwrap();
        })),
        ..Default::default()
    };
    let ctx = Context::default();
    let active = AtomicU64::new(1);
    let (tx, rx) = mpsc::channel();
    let req = Request {
                preview_edge: 2048,
        mask_overlay: None,
        id: 1,
        path: path.clone(),
        edit: Edits::default(),
        embedded: false,
        full_pixels: false,
        mode: Mode::Independent,
    };
    cache
        .display(&req, &tx, &ctx, &active, &Registry::default())
        .unwrap();
    let Event::Preview(_, _, frame, _, PreviewState::Ready) = rx.try_recv().unwrap() else {
        panic!("expected one current preview")
    };
    assert_eq!(frame.image.pixels[0].r(), 200);
    assert_eq!(frame.stamp, FileStamp::read(&path));
    assert!(rx.try_recv().is_err());
}

#[cfg(windows)]
#[test]
fn in_place_rewrite_same_length_and_restored_mtime_changes_file_stamp() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("record.dat");
    std::fs::write(&path, b"first").unwrap();
    let before = FileStamp::read(&path).unwrap();
    if before.change.is_none() {
        eprintln!("filesystem does not expose change time; skip strong in-place identity check");
        return;
    }
    // Allow filesystem metadata timestamp granularity to distinguish the writes.
    std::thread::sleep(std::time::Duration::from_millis(100));
    let revised = std::fs::File::options().write(true).open(&path).unwrap();
    use std::io::Write;
    (&revised).write_all(b"other").unwrap();
    revised
        .set_times(std::fs::FileTimes::new().set_modified(before.modified))
        .unwrap();
    revised.sync_all().unwrap();
    drop(revised);
    let after = FileStamp::read(&path).unwrap();
    assert_eq!(before.identity, after.identity);
    assert_eq!(before.modified, after.modified);
    assert_eq!(before.len, after.len);
    assert_ne!(before, after);
}

#[test]
fn mask_overlay_is_separate_from_raster_image_histogram_and_normal_cache() {
    use nefkon_core::masks::{MaskOp, MaskShape};
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("mask-preview.png");
    image::RgbImage::from_fn(48, 32, |x, y| {
        image::Rgb([(x * 5) as u8, (y * 7) as u8, 90])
    })
    .save(&path)
    .unwrap();
    let mut edit = Edits::default();
    let layer = edit.masks.add_layer().unwrap();
    edit.masks
        .push_component(
            layer,
            MaskOp::Add,
            MaskShape::Linear {
                start: [0.25, 0.5],
                end: [0.75, 0.5],
            },
        )
        .unwrap();
    edit.masks.layers[layer].adjustments.ev = 1.;
    let ctx = Context::default();
    let active = AtomicU64::new(1);
    let (tx, rx) = mpsc::channel();
    let engine = Registry::default();
    let mut cache = Cache::default();
    let mut req = Request {
                preview_edge: 2048,
        id: 1,
        path,
        edit,
        embedded: false,
        full_pixels: false,
        mode: Mode::Independent,
        mask_overlay: None,
    };
    cache.display(&req, &tx, &ctx, &active, &engine).unwrap();
    let Event::Preview(_, _, before, _, PreviewState::Ready) = rx.try_recv().unwrap() else {
        panic!("normal image missing")
    };
    req.id = 2;
    active.store(2, Ordering::Release);
    req.mask_overlay = Some(MaskOverlayRequest {
        layer,
        sample_base: true,
    });
    assert!(FrameKey::for_request(&req, &ctx, None, FileStamp::read(&req.path)).is_none());
    cache.display(&req, &tx, &ctx, &active, &engine).unwrap();
    let Event::Preview(_, _, after, _, PreviewState::Ready) = rx.try_recv().unwrap() else {
        panic!("mask image missing")
    };
    assert_eq!(before.image, after.image);
    assert_eq!(before.histogram, after.histogram);
    let preview = after.mask_preview.expect("actual mask coverage");
    assert_eq!(preview.layer, layer);
    assert_eq!(preview.overlay.pixels.first().unwrap().a(), 0);
    assert_eq!(preview.overlay.pixels.last().unwrap().a(), 128);
    assert!(preview.sample_base.is_some());
    req.id = 3;
    active.store(3, Ordering::Release);
    req.mask_overlay = None;
    cache.display(&req, &tx, &ctx, &active, &engine).unwrap();
    let Event::Preview(_, _, normal, _, PreviewState::Ready) = rx.try_recv().unwrap() else {
        panic!("normal cache missing")
    };
    assert!(normal.mask_preview.is_none());
    assert_eq!(normal.image, before.image);
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires a local SDK, NEFKON_BENCH_PROVIDER and NEFKON_BENCH_NEF"]
fn macos_sdk_edit_cost() -> Result<()> {
    use nefkon_core::{
        local_provider,
        masks::{MaskOp, MaskShape},
    };
    use std::time::{Duration, Instant};
    let config = PathBuf::from(std::env::var_os("NEFKON_BENCH_PROVIDER").unwrap());
    let local_provider::State::Ready(provider) = local_provider::load(None, Some(&config)) else {
        return Err("invalid test provider".into());
    };
    let registry = Registry::with_local_provider(provider)?;
    let path = PathBuf::from(std::env::var_os("NEFKON_BENCH_NEF").unwrap());
    let ctx = Context::default();
    ctx.input_mut(|i| i.max_texture_side = 16384);
    let jobs = Jobs::start(&ctx, registry);
    let send = |id, edit, full_pixels, mask_overlay| {
        jobs.generation.store(id, Ordering::Release);
        jobs.preview
            .send(Request {
                preview_edge: 2048,
                id,
                path: path.clone(),
                edit,
                embedded: false,
                full_pixels,
                mode: Mode::Auto,
                mask_overlay,
            })
            .unwrap();
    };
    let wait = |id| {
        loop {
            match jobs.events.recv_timeout(Duration::from_secs(90)).unwrap() {
                Event::Preview(n, _, frame, shown, PreviewState::Ready) if n == id => {
                    let source = frame.source.as_ref().unwrap();
                    assert!(
                        source.fallback.is_none() && source.provider.starts_with("local RGB16")
                    );
                    return (frame, shown);
                }
                Event::Failed(_, e) => panic!("{e}"),
                _ => {}
            }
        }
    };
    let mut edit = Edits::default();
    send(1, edit, false, None);
    drop(wait(1));
    let start = Instant::now();
    for id in 2..=31 {
        edit.ev = (id - 1) as f32 * 0.05;
        send(id, edit, false, None);
        if id != 31 {
            thread::sleep(Duration::from_millis(16));
        }
    }
    let last = Instant::now();
    let (frame, shown) = wait(31);
    assert_eq!(shown.ev, edit.ev);
    println!(
        "SDK drag 30 elapsed={:?} final={:?}",
        start.elapsed(),
        last.elapsed()
    );
    drop(frame);
    edit.ev = 0.;
    let layer = edit.masks.add_layer().unwrap();
    edit.masks.layers[layer].adjustments.ev = 0.75;
    edit.masks
        .push_component(
            layer,
            MaskOp::Add,
            MaskShape::Linear {
                start: [0.2, 0.5],
                end: [0.8, 0.5],
            },
        )
        .unwrap();
    let mut times = Vec::new();
    for id in 32..=41 {
        edit.masks.layers[layer].adjustments.ev = (id - 31) as f32 * 0.1;
        let start = Instant::now();
        let full = id == 41;
        send(
            id,
            edit,
            full,
            Some(MaskOverlayRequest {
                layer,
                sample_base: true,
            }),
        );
        let (frame, _) = wait(id);
        let elapsed = start.elapsed();
        let mask = frame.mask_preview.unwrap();
        assert_eq!(frame.native, full);
        assert!(mask.sample_base.is_some());
        assert!(mask.overlay.pixels.iter().any(|p| p.a() > 0 && p.a() < 128));
        assert_eq!(*frame.histogram, crate::image_histogram(&frame.image));
        if full {
            times.sort();
            println!("SDK mask fit median={:?} full={elapsed:?}", times[4]);
            for image in [
                &frame.image,
                &mask.overlay,
                mask.sample_base.as_ref().unwrap(),
            ] {
                use std::hash::{Hash, Hasher};
                let mut hash = std::collections::hash_map::DefaultHasher::new();
                image.pixels.hash(&mut hash);
                println!("pixels {:?} {:016x}", image.size, hash.finish());
            }
        } else {
            times.push(elapsed);
        }
    }
    Ok(())
}

#[test]
fn auto_worker_reuses_actual_raster_source_and_cancels_obsolete_generation() {
    for [width,height] in [[128,96],[1400,900]] {
    let root=tempfile::tempdir().unwrap();
    let path=root.path().join("sample.png");
    image::RgbImage::from_fn(width,height,|x,y|image::Rgb([(x as u8).saturating_add(20),(y as u8).saturating_add(10),55])).save(&path).unwrap();
    let ctx=Context::default();let jobs=Jobs::start(&ctx,Registry::default());
    let edit=Edits{ev:-0.5,..Default::default()};
    jobs.generation.store(15,Ordering::Release);
    jobs.preview.send(Request{id:15,path:path.clone(),edit,embedded:false,full_pixels:false,preview_edge:1024,mode:Mode::Independent,mask_overlay:None}).unwrap();
    let deadline=std::time::Instant::now()+std::time::Duration::from_secs(6);
    loop{let event=jobs.events.recv_timeout(std::time::Duration::from_millis(500));if matches!(event,Ok(Event::Preview(15,_,_,_,PreviewState::Ready))){break;}assert!(std::time::Instant::now()<deadline);}
    let ticket=Arc::new(());let (send,recv)=mpsc::channel();
    let request=AutoRequest{generation:15,path:path.clone(),edit,mode:Mode::Independent,preview_edge:1024,ticket:Arc::downgrade(&ticket),result:send};
    assert!(jobs.preview.auto(request));
    let result=recv.recv_timeout(std::time::Duration::from_secs(6)).unwrap().unwrap();
    assert!(result.reused);
    assert_eq!(result.stamp,FileStamp::read(&path));
    let original=decode::raster(&path,None).unwrap().0;
    let expected=if original.width().max(original.height())>1024 {original.thumbnail(1024,1024)} else {original}.into_rgb16();
    assert_eq!(result.tone,nefkon_core::auto_tone::recommend(expected.as_raw().as_chunks::<3>().0).unwrap());
    jobs.generation.store(16,Ordering::Release);
    let (send,recv)=mpsc::channel();
    assert!(jobs.preview.auto(AutoRequest{generation:15,path,edit,mode:Mode::Independent,preview_edge:1024,ticket:Arc::downgrade(&ticket),result:send}));
    assert!(recv.recv_timeout(std::time::Duration::from_secs(6)).is_err());
    }
}
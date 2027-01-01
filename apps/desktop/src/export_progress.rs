//! One small snapshot per export. Workers never enqueue per-block UI events.
use crate::{ACCENT, Workspace, studio};
use eframe::egui::{self, Color32, RichText, Ui, vec2};
use nefkon_core::{
    Result, Rgb16,
    catalog::Edits,
    decode,
    engine::{Mode, Quality, Registry},
    output, render,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

pub(crate) enum OutputColor {
    Srgb(Option<Vec<u8>>),
    Custom(nefkon_core::color::Target),
}

impl OutputColor {
    pub(crate) fn icc(&self) -> Option<&[u8]> {
        match self {
            Self::Srgb(bytes) => bytes.as_deref(),
            Self::Custom(target) => Some(target.icc()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Read,
    Edit,
    Encode,
    Save,
}

#[derive(Clone)]
struct Snapshot {
    file: String,
    step: Step,
    action: &'static str,
    pixels: usize,
    total_pixels: usize,
    bytes: u64,
    saved: usize,
    failed: usize,
    current: usize,
    last_done: Instant,
    updated: Instant,
}

#[derive(Clone)]
pub(crate) struct Progress {
    state: Arc<Mutex<Snapshot>>,
    start: Instant,
    total: usize,
    format: &'static str,
    stop: Option<Arc<AtomicBool>>,
    // Only the UI's handle retains the short completion notice.
    result: Option<(Instant, String, Option<PathBuf>)>,
}

impl Progress {
    pub fn new(total: usize, jpeg: bool, stop: Option<Arc<AtomicBool>>) -> Self {
        let start = Instant::now();
        Self {
            state: Arc::new(Mutex::new(Snapshot {
                file: String::new(),
                step: Step::Read,
                action: "准备导出",
                pixels: 0,
                total_pixels: 0,
                bytes: 0,
                saved: 0,
                failed: 0,
                current: 0,
                last_done: start,
                updated: start,
            })),
            start,
            total,
            format: if jpeg { "JPEG" } else { "TIFF" },
            stop,
            result: None,
        }
    }

    fn update(&self, change: impl FnOnce(&mut Snapshot)) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        change(&mut s);
        s.updated = Instant::now();
    }

    pub fn file(&self, source: &Path) {
        let file = source
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        self.update(|s| {
            s.file = file;
            s.current = s.saved + s.failed + 1;
            s.step = Step::Read;
            s.action = "准备文件";
            s.pixels = 0;
            s.total_pixels = 0;
            s.bytes = 0;
        });
    }

    pub fn metadata(&self, index: usize, source: &Path) {
        let file = source
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        self.update(|s| {
            s.current = index;
            s.file = file;
            s.action = "读取 XMP";
        });
    }

    fn stage(&self, step: Step, action: &'static str) {
        self.update(|s| {
            s.step = step;
            s.action = action;
            s.total_pixels = 0;
        });
    }

    fn rendering(&self, progress: render::Progress) {
        use render::Progress::*;
        let action = match progress {
            ColorBlock { pixels, total } => {
                self.update(|s| {
                    s.pixels += pixels;
                    s.total_pixels = total;
                });
                return;
            }
            Local => "正在处理局部调整",
            Denoise => "正在降噪",
            Sharpen => "正在锐化",
            Clarity => "正在调整清晰度",
            Grain => "正在添加颗粒",
            Geometry => "正在校正与裁切",
        };
        self.stage(Step::Edit, action);
    }

    pub fn render(
        &self,
        source: &Path,
        edit: &Edits,
        mode: Mode,
        engines: &Registry,
        resize: Option<(u32, bool)>,
        output: &OutputColor,
    ) -> Result<(Rgb16, String)> {
        let report = |step| self.rendering(step);
        let assets = nefkon_core::mask_assets::MaskAssets::load(source, edit)?;
        let verify_assets = || -> Result<()> {
            if edit.masks.contains_raster() {
                nefkon_core::mask_assets::verify_references(source, edit)?;
            }
            Ok(())
        };
        let (pixels, label) = if decode::is_raw(source) {
            self.stage(Step::Read, "正在解析 RAW");
            let selected = engines.select(mode, source, edit)?;
            let prepared = selected.prepare(source, Quality::Full)?;
            self.stage(Step::Edit, "正在调整色彩");
            // For full output without resampling, ask the explicit provider
            // to render directly into the validated target ICC. Do not
            // convert again or change independent editing/resize semantics.
            if resize.is_none()
                && let OutputColor::Custom(target) = output
                && let Some(pixels) = prepared.render_target_with_assets(edit, target, &assets)?
            {
                let label = prepared
                    .actual_source()
                    .unwrap_or_else(|| selected.source.clone())
                    .label();
                self.stage(Step::Edit, "正在准备输出文件");
                verify_assets()?;
                return Ok((pixels, label));
            }
            (
                prepared.render_with_progress_and_assets(edit, &report, &assets)?,
                prepared
                    .actual_source()
                    .unwrap_or_else(|| selected.source.clone())
                    .label(),
            )
        } else {
            self.stage(Step::Read, "正在读取照片");
            let unchanged = resize.is_none() && edit.effective().appearance() == Edits::default();
            let (input, color) =
                decode::raster(source, if unchanged { output.icc() } else { None })?;
            verify_raster_export_color(color)?;
            if color == decode::RasterColor::Original {
                // Avoid a lossy wide-gamut -> sRGB -> wide-gamut round trip.
                verify_assets()?;
                return Ok((input.into_rgb16(), "RGB · 保留原配置".to_owned()));
            }
            self.stage(Step::Edit, "正在调整色彩");
            let image = render::adjust_rgb_with_progress_and_assets(input, edit, &report, &assets)?;
            (image.into_rgb16(), "RGB · sRGB".to_owned())
        };
        let mut pixels = if let Some((edge, short)) = resize {
            self.stage(Step::Edit, "正在调整尺寸");
            render::limit_delivery(pixels, Some(edge), short)?
        } else {
            pixels
        };
        if let OutputColor::Custom(target) = output {
            self.stage(Step::Edit, "正在转换输出色彩空间");
            target.convert(&mut pixels)?;
        }
        self.stage(Step::Edit, "正在准备输出文件");
        verify_assets()?;
        Ok((pixels, label))
    }

    pub fn encoding(&self) -> impl Fn(output::Progress) + '_ {
        self.stage(
            Step::Encode,
            if self.format == "JPEG" {
                "正在编码 JPEG"
            } else {
                "正在编码 TIFF"
            },
        );
        |progress| match progress {
            output::Progress::Encoded(bytes) => self.update(|s| s.bytes = bytes),
            output::Progress::Saving => self.stage(Step::Save, "正在保存文件"),
        }
    }

    pub fn processed(&self, success: bool) {
        self.update(|s| {
            if success {
                s.saved += 1;
            } else {
                s.failed += 1;
            }
            s.step = Step::Save;
            s.action = "正在更新队列";
            s.last_done = Instant::now();
        });
    }

    pub fn finish(&mut self, message: &str, folder: Option<PathBuf>) {
        self.result = Some((Instant::now(), message.to_owned(), folder));
    }

    pub fn running(&self) -> bool {
        self.result.is_none()
    }
}

const QUIET: Duration = Duration::from_secs(10);

fn clock(duration: Duration) -> String {
    let secs = duration.as_secs();
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{:02}:{:02}", secs / 60, secs % 60)
    }
}

impl Snapshot {
    fn remaining(&self, total: usize, start: Instant, now: Instant) -> Option<Duration> {
        if self.failed > 0 || self.saved < 2 || self.saved >= total {
            return None;
        }
        let estimate = self
            .last_done
            .saturating_duration_since(start)
            .mul_f64(total as f64 / self.saved as f64);
        estimate
            .checked_sub(now.saturating_duration_since(start))
            .filter(|d| d.as_secs() > 0)
    }

    fn metric(&self, now: Instant) -> String {
        let quiet = now.saturating_duration_since(self.updated);
        if quiet >= QUIET {
            format!("已有 {} 秒未更新", quiet.as_secs())
        } else if self.step == Step::Edit && self.total_pixels > 0 {
            let pct = ((self.pixels.min(self.total_pixels) as u128) * 100
                / (self.total_pixels as u128)) as usize;
            format!("色彩处理 {pct}%")
        } else if self.step == Step::Encode && self.bytes > 0 {
            format!("已编码 {:.1} MB", self.bytes as f64 / 1_000_000.)
        } else {
            String::new()
        }
    }
}

impl Progress {
    fn line(&self, ui: &mut Ui, advanced: bool, width: f32) -> Option<PathBuf> {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let slot = egui::Id::new(("export-line", advanced));
        let identity = egui::Id::new((self.start, self.result.is_some()));
        let entry = crate::motion::reveal(ui.ctx(), slot, identity, crate::motion::Token::Popup);
        // State and stop/open actions remain immediate; only presentation fades.
        ui.multiply_opacity(0.78 + 0.22 * entry);
        if let Some((end, message, folder)) = &self.result {
            if let Some(dir) = folder
                && ui.small_button("浏览导出目标").clicked()
            {
                return Some(dir.clone());
            }
            let label = if self.stop.is_none() && s.saved == 1 {
                format!(
                    "已导出 {} 张  ·  {:.1} 秒",
                    s.saved,
                    end.saturating_duration_since(self.start).as_secs_f32()
                )
            } else if self
                .stop
                .as_ref()
                .is_some_and(|stop| stop.load(Ordering::Acquire))
                && s.saved + s.failed < self.total
                && s.failed == 0
                && s.saved > 0
            {
                format!("已停止  ·  已保存 {} 张", s.saved)
            } else {
                message.clone()
            };
            let r = ui.add(egui::Label::new(RichText::new(label).size(12.5)).truncate());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, message));
            crate::components::animated_tip(
                r,
                format!(
                    "{}\n用时 {:.1} 秒",
                    message,
                    end.saturating_duration_since(self.start).as_secs_f32()
                ),
            );
            return None;
        }

        let now = Instant::now();
        let elapsed = now.saturating_duration_since(self.start);
        let quiet = now.saturating_duration_since(s.updated) >= QUIET;
        let stopping = self
            .stop
            .as_ref()
            .is_some_and(|v| v.load(Ordering::Acquire));
        if let Some(stop) = &self.stop
            && !stopping
            && s.current < self.total
            && self.total > 1
        {
            let title = if advanced {
                "完成当前文件后停止"
            } else {
                "当前照片完成后停止"
            };
            let r = ui.small_button("停止");
            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
            if crate::components::animated_tip(r, title).clicked() {
                stop.store(true, Ordering::Release);
            }
        }
        let count = if self.total > 1 && s.current > 0 {
            format!(" {}/{}", s.current, self.total)
        } else {
            String::new()
        };
        let status = if stopping {
            "本张完成后停止"
        } else {
            "导出"
        };
        let step = s.action.trim_start_matches("正在");
        let time = if quiet { s.metric(now) } else { clock(elapsed) };
        let text = if s.current == 0 {
            format!("{step}  ·  {time}")
        } else {
            format!("{status}{count}  ·  {step}  ·  {time}")
        };
        let color = if quiet || stopping {
            ACCENT
        } else {
            Color32::from_gray(224)
        };
        let response =
            ui.add(egui::Label::new(RichText::new(text).size(12.5).color(color)).truncate());
        let details = |ui: &mut Ui| {
            crate::motion::popup_entry(ui);
            ui.set_max_width(340.);
            if !s.file.is_empty() {
                ui.strong(&s.file);
            }
            ui.label(format!(
                "{}  ·  {}  ·  已用 {}",
                self.format,
                s.action,
                clock(elapsed)
            ));
            let metric = s.metric(now);
            if !metric.is_empty() {
                ui.colored_label(ACCENT, metric);
            }
            if self.total > 1 {
                let mut counts = format!("已保存 {} / {} 张", s.saved, self.total);
                if s.failed > 0 {
                    counts.push_str(&format!("  ·  失败 {} 张", s.failed));
                } else if !stopping
                    && !quiet
                    && let Some(t) = s.remaining(self.total, self.start, now)
                {
                    counts.push_str(&format!("  ·  约剩 {}", clock(t)));
                }
                ui.label(counts);
            }
        };
        response.on_hover_ui(details);
        if width >= 300. && ui.available_width() >= 58. {
            let (rect, r) = ui.allocate_exact_size(vec2(56., 14.), egui::Sense::hover());
            let bar = egui::Rect::from_center_size(rect.center(), vec2(rect.width(), 3.));
            let painter = ui.painter();
            painter.rect_filled(bar, 2., Color32::from_gray(77));
            // Completed images in a batch, or completed phases for one photo.
            let fraction = if self.total > 1 {
                ((s.saved + s.failed) as f32 / self.total as f32).clamp(0., 1.)
            } else {
                (s.step as usize as f32 / 4.).clamp(0., 1.)
            };
            let w = fraction * bar.width();
            if w > 0. {
                painter.rect_filled(egui::Rect::from_min_size(bar.min, vec2(w, 3.)), 2., ACCENT);
            }
            // Preserve truthful width/progress: animate only the indicator's
            // emphasis when completed work changes, not a perpetual pulse.
            let mark = egui::Id::new((self.start, s.saved, s.failed, s.step as usize));
            let flash = crate::motion::reveal(
                ui.ctx(),
                slot.with("progress-mark"),
                mark,
                crate::motion::Token::Selection,
            );
            let resting = if quiet { 0.5 } else { 0.85 };
            let bright = egui::lerp(1.0..=resting, flash);
            painter.circle_filled(
                bar.left_center() + vec2(w, 0.),
                2.8,
                ACCENT.gamma_multiply(bright),
            );
            r.on_hover_ui(details);
        }
        None
    }
}

impl Workspace {
    pub(super) fn export_width(&self) -> f32 {
        match (
            self.jobs.progress.is_some(),
            self.utility.progress.is_some(),
        ) {
            (true, true) => 480.,
            (false, false) => 0.,
            _ => 240.,
        }
    }

    pub(super) fn export_line(&mut self, ui: &mut Ui) {
        let mut open = None;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 7.;
            let width = ui.available_width();
            let both = self.jobs.progress.is_some() && self.utility.progress.is_some();
            let width = if both { (width - 16.) * 0.5 } else { width };
            for (advanced, job) in [(true, &self.utility.progress), (false, &self.jobs.progress)] {
                if let Some(job) = job {
                    ui.allocate_ui_with_layout(
                        vec2(width.min(340.), 18.),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if let Some(dir) = job.line(ui, advanced, width) {
                                open = Some(dir);
                            }
                        },
                    );
                }
            }
        });
        if let Some(dir) = open {
            self.utility.progress = None;
            self.open(dir);
        }
    }

    pub(super) fn export_bottom(&mut self, ctx: &egui::Context) {
        if self.export_width() > 0. {
            egui::TopBottomPanel::bottom("status")
                .frame(
                    egui::Frame::new()
                        .fill(studio::BAR)
                        .inner_margin(egui::Margin::symmetric(8, 2)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| self.export_line(ui));
                });
        }
    }

    pub(super) fn tick_exports(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        for slot in [&mut self.jobs.progress, &mut self.utility.progress] {
            let Some(job) = slot else { continue };
            if let Some((end, _, folder)) = &job.result {
                let until = *end + Duration::from_secs(if folder.is_some() { 10 } else { 4 });
                if now >= until {
                    *slot = None;
                } else {
                    ctx.request_repaint_after(until - now);
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(120));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_is_per_file_and_distinguishes_time_from_work() {
        let p = Progress::new(3, true, None);
        let worker = p.clone();
        worker.file(Path::new("A.NEF"));
        worker.stage(Step::Edit, "调整色彩");
        for pixels in [17, 13] {
            worker.rendering(render::Progress::ColorBlock { pixels, total: 100 });
        }
        let s = p.state.lock().unwrap().clone();
        assert_eq!(s.metric(s.updated), "色彩处理 30%");
        assert_eq!(s.metric(s.updated + QUIET), "已有 10 秒未更新");
        let report = worker.encoding();
        report(output::Progress::Encoded(1_500_000));
        let s = p.state.lock().unwrap().clone();
        assert_eq!(s.metric(s.updated), "已编码 1.5 MB");
        report(output::Progress::Saving);
        assert_eq!(p.state.lock().unwrap().saved, 0);
        worker.processed(true);
        worker.file(Path::new("B.NEF"));
        worker.processed(false);
        worker.file(Path::new("C.NEF"));
        let s = p.state.lock().unwrap();
        assert_eq!((s.current, s.saved, s.failed), (3, 1, 1));
        assert_eq!((s.pixels, s.total_pixels, s.bytes), (0, 0, 0));
        assert_eq!(s.file, "C.NEF");
    }

    #[test]
    fn time_estimate_counts_down_between_completed_images() {
        let job = Progress::new(4, false, None);
        let mut s = job.state.lock().unwrap();
        let start = job.start;
        let time = |n| start + Duration::from_secs(n);
        s.saved = 1;
        assert_eq!(s.remaining(4, start, time(3)), None);
        s.saved = 2;
        s.last_done = time(6);
        assert_eq!(s.remaining(4, start, time(7)), Some(Duration::from_secs(5)));
        assert_eq!(s.remaining(4, start, time(8)), Some(Duration::from_secs(4)));
        assert_eq!(s.remaining(4, start, time(15)), None);
        assert_eq!(clock(Duration::from_secs(3661)), "1:01:01");
    }

    #[test]
    fn cancellation_status_and_percent_clamping_handle_edge_cases() {
        let stop = Arc::new(AtomicBool::new(false));
        let mut job = Progress::new(5, false, Some(stop.clone()));
        job.file(Path::new("01.NEF"));
        job.stage(Step::Edit, "正在调整色彩");
        // Even if color progress exceeds total_pixels, display clamps safely to 100%.
        job.rendering(render::Progress::ColorBlock {
            pixels: 150,
            total: 100,
        });
        let s = job.state.lock().unwrap().clone();
        assert_eq!(s.metric(s.updated), "色彩处理 100%");
        job.processed(true);
        stop.store(true, Ordering::Release);
        job.finish("高级导出已停止：成功 1 张，失败 0 张，未执行 4 张", None);
        assert!(!job.running());
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            egui::TopBottomPanel::bottom("cancel-test").show(ctx, |ui| {
                assert!(job.line(ui, true, 400.).is_none());
            });
        });
    }

    #[test]
    fn long_names_and_parallel_exports_fit_one_status_row() {
        let ctx = egui::Context::default();
        let mut ws = Workspace::new(&ctx, "missing-test-folder".into(), Mode::Independent, None);
        for width in [430., 620., 1280.] {
            let quick = Progress::new(1, true, None);
            quick.file(Path::new(&format!("{}.nef", "long".repeat(64))));
            let advanced = Progress::new(2000, false, Some(Arc::new(AtomicBool::new(false))));
            advanced.file(Path::new("photo.nef"));
            ws.jobs.progress = Some(quick);
            ws.utility.progress = Some(advanced);
            for finished in [false, true] {
                if finished {
                    ws.utility
                        .progress
                        .as_mut()
                        .unwrap()
                        .finish(&"error ".repeat(80), Some("out".into()));
                }
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(width, 400.),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        ws.export_bottom(ctx);
                        assert!(ctx.available_rect().height() >= 370.);
                    },
                );
            }
        }
    }
}

// The preview may display an approximate sRGB view for an unrecognized ICC.
// Export must not silently embed target ICC after assuming unknown source colors.
fn verify_raster_export_color(color: decode::RasterColor) -> Result<()> {
    if color == decode::RasterColor::Unsupported {
        return Err(
            "无法识别源照片 ICC 色彩配置，已停止导出，原片不变。请先转换为受支持的配置文件。"
                .into(),
        );
    }
    Ok(())
}
#[cfg(test)]
#[test]
fn unsupported_icc_cannot_be_silently_exported_as_srgb() {
    assert!(verify_raster_export_color(decode::RasterColor::Unsupported).is_err());
    for color in [
        decode::RasterColor::Original,
        decode::RasterColor::Untagged,
        decode::RasterColor::Converted,
    ] {
        assert!(verify_raster_export_color(color).is_ok());
    }
}

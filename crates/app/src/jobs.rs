use eframe::egui::{ColorImage, Context};
use nefkon_core::{Result, decode, output, render};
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
    pub ev: f32,
    pub embedded: bool,
}

pub enum Event {
    Preview(u64, ColorImage, String),
    Failed(u64, String),
    Thumb(PathBuf, ColorImage),
    Export(String),
}

pub struct Jobs {
    pub events: Receiver<Event>,
    pub generation: Arc<AtomicU64>,
    pub preview: Sender<Request>,
    thumbs: Sender<(u64, PathBuf)>,
    folder: Arc<AtomicU64>,
    export: Sender<(PathBuf, f32, PathBuf)>,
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

#[derive(Default)]
struct Cache {
    file: PathBuf,
    data: Option<render::LinearRgb>,
    info: String,
}

impl Cache {
    fn display(
        &mut self,
        r: &Request,
        tx: &Sender<Event>,
        ctx: &Context,
        active: &AtomicU64,
    ) -> Result<()> {
        let raw = decode::is_raw(&r.path);
        if r.path != self.file || !raw || r.embedded {
            self.data = None;
            self.file = PathBuf::new();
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
                        Event::Preview(r.id, to_color(&img.thumbnail(2048, 2048)), info),
                    );
                }
                Err(e) if !raw || r.embedded => return Err(e),
                Err(_) => {}
            }
            if !raw || r.embedded || active.load(Ordering::Acquire) != r.id {
                return Ok(());
            }
            let sensor = decode::sensor(&r.path)?;
            if active.load(Ordering::Acquire) != r.id {
                return Ok(());
            }
            let bits = decode::sensor_tags(&r.path)
                .map(|(v, _)| format!("{v} bit"))
                .unwrap_or_default();
            self.info = format!(
                "{}   {} × {}   {bits}",
                sensor.clean_model, sensor.width, sensor.height
            );
            self.data = Some(render::develop(&sensor)?.preview(2048));
            self.file = r.path.clone();
        }
        if let Some(data) = &self.data
            && active.load(Ordering::Acquire) == r.id
        {
            let rgb = data.render(r.ev)?;
            let info = format!("RAW 显影 · 实验    {}    {:+.2} EV", self.info, r.ev);
            publish(
                ctx,
                tx,
                Event::Preview(r.id, to_color(&image::DynamicImage::ImageRgb16(rgb)), info),
            );
        }
        Ok(())
    }
}

fn save(source: &Path, ev: f32, dest: &Path) -> Result<()> {
    let raw = decode::sensor(source)?;
    let pixels = render::develop(&raw)?.render(ev)?;
    let profile = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .map(|dir| dir.join("System32/spool/drivers/color/sRGB Color Space Profile.icm"))
        .map(std::fs::read)
        .transpose()?;
    output::export(dest, pixels, profile)
}

impl Jobs {
    pub fn start(context: &Context) -> Self {
        let (send, events) = mpsc::channel();
        let (preview, requests) = mpsc::channel::<Request>();
        let generation = Arc::new(AtomicU64::new(0));
        let active = generation.clone();
        let ctx = context.clone();
        let tx = send.clone();
        thread::spawn(move || {
            let mut cache = Cache::default();
            for r in requests {
                if r.id != active.load(Ordering::Acquire) {
                    continue;
                }
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    cache.display(&r, &tx, &ctx, &active)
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
        let (export, queue) = mpsc::channel::<(PathBuf, f32, PathBuf)>();
        let ctx = context.clone();
        thread::spawn(move || {
            for (path, ev, dest) in queue {
                let message = match std::panic::catch_unwind(|| save(&path, ev, &dest)) {
                    Ok(Ok(())) => format!("已导出 {:+.2} EV   {}", ev, dest.display()),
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
            thumbs,
            folder,
            export,
        }
    }
    pub fn folder(&self, files: &[PathBuf]) {
        let id = self.folder.fetch_add(1, Ordering::AcqRel) + 1;
        for path in files {
            let _ = self.thumbs.send((id, path.clone()));
        }
    }
    pub fn export(&self, path: PathBuf, ev: f32, dest: PathBuf) {
        let _ = self.export.send((path, ev, dest));
    }
}

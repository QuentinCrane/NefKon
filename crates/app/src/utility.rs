//! Independent import / printing / slideshow dialogs and nonblocking local jobs.
use eframe::egui::{self, Color32, Context, TextureHandle, vec2};
use nefkon_core::{
    catalog::Edits,
    engine::{Mode, Registry},
    ingest, printing,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

pub(crate) mod journal;

pub enum Action {
    SelectFile(PathBuf),
    StartSlides { seconds: u64, repeat: bool },
    OpenFolder(PathBuf),
}
struct ImportForm {
    source: String,
    destination: String,
    recursive: bool,
    edits: Option<Edits>,
}
#[derive(Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
enum Naming {
    #[default]
    Export,
    Original,
    Sequence,
    StemSequence,
}
impl Naming {
    fn basename(self, prefix: &str, photo: &Path, number: usize) -> nefkon_core::Result<String> {
        let stem = photo
            .file_stem()
            .ok_or("missing filename")?
            .to_string_lossy();
        let base = match self {
            Self::Export => format!("{prefix}{stem}_export"),
            Self::Original => format!("{prefix}{stem}"),
            Self::Sequence => format!("{prefix}{number:04}"),
            Self::StemSequence => format!("{prefix}{stem}_{number:04}"),
        };
        nefkon_core::file_ops::validate_leaf(&base)?;
        Ok(base)
    }
}
#[test]
fn generated_names_are_single_windows_components_and_numbered() {
    let photo = Path::new("nested/风光.NEF");
    for (template, expected) in [
        (Naming::Export, "样片_风光_export"),
        (Naming::Original, "样片_风光"),
        (Naming::Sequence, "样片_0017"),
        (Naming::StemSequence, "样片_风光_0017"),
    ] {
        assert_eq!(template.basename("样片_", photo, 17).unwrap(), expected);
        assert!(template.basename("../", photo, 17).is_err());
    }
    assert!(
        Naming::Original
            .basename("", Path::new("CON.jpg"), 1)
            .is_err()
    );
}

#[derive(PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportQueue {
    form: ExportForm,
    items: Vec<(usize, PathBuf, Edits)>,
    mode: Mode,
}
#[derive(PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportForm {
    naming: Naming,
    start: u32,
    selected_only: bool,
    destination: String,
    prefix: String,
    all: bool,
    format: u8,
    quality: u8,
    lzw: bool,
    embed: bool,
    metadata: bool,
    resize: u8,
    edge: u32,
}
struct PrintForm {
    page: usize,
    selected_only: bool,
    destination: String,
    all: bool,
    layout: printing::Layout,
}
struct SlideForm {
    seconds: u64,
    repeat: bool,
}
enum Message {
    Progress(String),
    Pending(ExportQueue),
    Done(String, Option<PathBuf>),
}
enum FileJob {
    Create(PathBuf),
    Rename(
        PathBuf,
        Result<Box<nefkon_core::nikon::sync::RenamePlan>, String>,
        bool,
    ),
    SaveAs(PathBuf, Box<Edits>),
    Copy(Vec<PathBuf>),
}
struct FileForm {
    job: FileJob,
    value: String,
}
struct Active {
    receive: Receiver<Message>,
    latest: String,
    stop: Option<Arc<AtomicBool>>,
}
#[derive(Default)]
pub struct Utility {
    importer: Option<ImportForm>,
    printer: Option<PrintForm>,
    exporter: Option<ExportForm>,
    journal: Option<PathBuf>,
    journal_error: Option<String>,
    pending: Option<ExportQueue>,
    external: Option<(PathBuf, String)>,
    video: Option<(String, Option<String>, bool)>,
    slides: Option<SlideForm>,
    files: Option<FileForm>,
    active: Option<Active>,
    report: String,
    imported: Option<PathBuf>,
}
fn send(ctx: &Context, tx: &Sender<Message>, m: Message) {
    if tx.send(m).is_ok() {
        ctx.request_repaint();
    }
}
pub(crate) fn text_input(ui: &mut egui::Ui, id: egui::Id, label: &str, text: &mut String) {
    let r = ui.add(
        egui::TextEdit::singleline(text)
            .desired_width(f32::INFINITY)
            .id(id)
            .hint_text(label),
    );
    if ui.is_enabled() {
        ui.input(|i| {
            for request in i.accesskit_action_requests(r.id, egui::accesskit::Action::SetValue) {
                if let Some(egui::accesskit::ActionData::Value(value)) = &request.data {
                    *text = value.to_string();
                }
            }
        });
    }
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, ui.is_enabled(), label));
}
impl Utility {
    pub fn video_info(&mut self) {
        self.video = Some((String::new(), None, false));
    }
    pub fn import(&mut self, folder: &Path) {
        self.importer = Some(ImportForm {
            source: String::new(),
            destination: folder.display().to_string(),
            recursive: true,
            edits: None,
        });
    }
    pub fn import_adjusted(&mut self, folder: &Path, edits: Edits) {
        self.import(folder);
        if let Some(form) = self.importer.as_mut() {
            form.edits = Some(edits.appearance());
        }
    }
    pub fn external(&mut self, photo: &Path) {
        self.external = Some((photo.to_owned(), String::new()));
    }
    pub fn configure_queue(&mut self, preferences: Option<&Path>) {
        self.journal = preferences.map(|p| p.with_file_name("pending-export.toml"));
    }
    pub fn export(&mut self, folder: &Path) {
        self.journal_error = None;
        if let Some(path) = &self.journal
            && !self.busy()
        {
            match journal::Journal::restore::<ExportQueue>(path) {
                Ok(queue) => self.pending = queue,
                Err(e) => {
                    self.journal_error = Some(format!(
                        "无法读取导出队列，请检查其他窗口或备份并核对 {}：{e}",
                        path.display()
                    ))
                }
            }
        }
        self.exporter = Some(ExportForm {
            naming: Naming::default(),
            start: 1,
            selected_only: false,
            destination: folder.join("NefKon Exports").display().to_string(),
            prefix: String::new(),
            all: false,
            format: 0,
            quality: 95,
            lzw: true,
            embed: true,
            metadata: false,
            resize: 0,
            edge: 2000,
        });
    }
    pub fn print(&mut self, folder: &Path) {
        self.printer = Some(PrintForm {
            page: 0,
            selected_only: false,
            destination: folder.join("NefKon Print.pdf").display().to_string(),
            all: false,
            layout: Default::default(),
        });
    }
    pub fn slideshow(&mut self) {
        self.slides = Some(SlideForm {
            seconds: 3,
            repeat: false,
        });
    }
    pub fn new_folder(&mut self, path: &Path) {
        self.files = Some(FileForm {
            job: FileJob::Create(path.to_owned()),
            value: "新建文件夹".into(),
        });
    }
    pub fn save_as(&mut self, path: &Path, edits: Edits) {
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let ext = path.extension().unwrap_or_default().to_string_lossy();
        self.files = Some(FileForm {
            job: FileJob::SaveAs(path.to_owned(), Box::new(edits)),
            value: path
                .with_file_name(format!("{stem}_副本.{ext}"))
                .display()
                .to_string(),
        });
    }
    pub fn rename(&mut self, path: &Path, root: Option<&Path>) {
        let plan = nefkon_core::nikon::sync::RenamePlan::inspect(root, path)
            .map(Box::new)
            .map_err(|e| e.to_string());
        self.files = Some(FileForm {
            job: FileJob::Rename(path.to_owned(), plan, false),
            value: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string(),
        });
    }
    pub fn copy(&mut self, paths: Vec<PathBuf>) {
        self.files = Some(FileForm {
            job: FileJob::Copy(paths),
            value: String::new(),
        });
    }
    pub fn dialog_open(&self) -> bool {
        self.importer.is_some()
            || self.printer.is_some()
            || self.exporter.is_some()
            || self.external.is_some()
            || self.video.is_some()
            || self.slides.is_some()
            || self.files.is_some()
    }

    pub fn busy(&self) -> bool {
        self.active.is_some()
    }
    pub fn poll(&mut self, ctx: &Context) -> Option<String> {
        let mut end = None;
        if let Some(a) = &mut self.active {
            loop {
                match a.receive.try_recv() {
                    Ok(Message::Progress(s)) => a.latest = s,
                    Ok(Message::Pending(queue)) => self.pending = Some(queue),
                    Ok(Message::Done(s, d)) => {
                        end = Some((s, d));
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        end = Some(("本地任务异常中断，请核对已完成的文件。".into(), None));
                        break;
                    }
                }
            }
            if end.is_none() {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        if let Some((s, d)) = end {
            self.report = s.clone();
            self.imported = d;
            self.active = None;
            Some(s)
        } else {
            None
        }
    }
    fn launch_import(&mut self, ctx: &Context, f: ImportForm) {
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        self.active = Some(Active {
            receive: rx,
            stop: Some(stop.clone()),
            latest: "正在检查目录…".into(),
        });
        let ctx = ctx.clone();
        let src = PathBuf::from(f.source);
        let dest = PathBuf::from(f.destination);
        thread::spawn(move || {
            let result = ingest::copy_with_options(
                &src,
                &dest,
                f.recursive,
                f.edits,
                || stop.load(Ordering::Acquire),
                |i, n, p| {
                    send(
                        &ctx,
                        &tx,
                        Message::Progress(format!("导入 {i}/{n} · {}", p.display())),
                    );
                },
            );
            let msg = match result {
                Ok(r) => {
                    let detail = r
                        .errors
                        .first()
                        .map(|s| format!("；首个错误：{s}"))
                        .unwrap_or_default();
                    Message::Done(
                        format!(
                            "{}：复制 {}，跳过重名 {}，错误 {}{detail}，套用调整 {} 张",
                            if r.cancelled {
                                "导入已停止"
                            } else {
                                "导入完成"
                            },
                            r.copied,
                            r.skipped,
                            r.errors.len(),
                            r.applied
                        ),
                        Some(dest),
                    )
                }
                Err(e) => Message::Done(format!("导入失败：{e}"), None),
            };
            send(&ctx, &tx, msg);
        });
    }
    fn pending_controls(&mut self, ui: &mut egui::Ui, retry: &mut bool) {
        let Some(pending) = self.pending.as_ref() else {
            return;
        };
        ui.label(format!(
            "高级导出剩余 {} 张 · {}",
            pending.items.len(),
            pending.form.destination
        ));
        ui.weak(if self.journal.is_some() {
            "已在本机保存编号、调整与设置。请恢复原文件，意外退出后先核对最后一张输出。"
        } else {
            "本次会话内可重试。退出程序会清空队列。"
        });
        ui.label(format!(
            "{} · {} · {}",
            ["JPEG", "TIFF 16 位", "TIFF 8 位"][pending.form.format as usize],
            if pending.form.metadata {
                "保留标准拍摄 EXIF"
            } else {
                "不附加拍摄 EXIF"
            },
            if pending.form.resize == 0 {
                "原尺寸".into()
            } else {
                format!(
                    "{} {} px",
                    if pending.form.resize == 1 {
                        "长边"
                    } else {
                        "短边"
                    },
                    pending.form.edge
                )
            }
        ));
        ui.collapsing("高级导出待处理文件", |ui| {
            egui::ScrollArea::vertical()
                .max_height(144.)
                .show(ui, |ui| {
                    for (n, path, _) in &pending.items {
                        ui.label(format!("{n:04}  {}", path.display()));
                    }
                });
        });
        ui.horizontal_wrapped(|ui| {
            *retry = ui
                .add_enabled(!self.busy(), egui::Button::new("重试高级导出剩余项"))
                .clicked();
            if ui
                .add_enabled(!self.busy(), egui::Button::new("放弃高级导出剩余项"))
                .clicked()
            {
                if let (Some(path), Some(queue)) = (&self.journal, &self.pending)
                    && let Err(e) = journal::Journal::discard(path, queue)
                {
                    self.journal_error = Some(format!("未清除队列，请重新打开导出窗口：{e}"));
                    return;
                }
                self.pending = None;
            }
        });
    }
    fn launch_export(
        &mut self,
        ctx: &Context,
        mut queue: ExportQueue,
        engines: &Registry,
        retry: bool,
    ) {
        let journal_path = self.journal.clone();
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        self.active = Some(Active {
            receive: rx,
            stop: Some(stop.clone()),
            latest: "正在准备导出…".into(),
        });
        let ctx = ctx.clone();
        let engines = engines.clone();
        thread::spawn(move || {
            let mut journal = match journal_path
                .as_deref()
                .map(|path| {
                    if !retry {
                        queue.form.destination = std::path::absolute(&queue.form.destination)?
                            .into_os_string()
                            .into_string()
                            .map_err(|_| "输出路径不是有效 Unicode")?;
                        for (_, source, _) in &mut queue.items {
                            *source = std::path::absolute(&*source)?;
                        }
                    }
                    journal::Journal::begin(path, &queue, retry)
                })
                .transpose()
            {
                Ok(j) => j,
                Err(e) => {
                    send(
                        &ctx,
                        &tx,
                        Message::Done(
                            format!(
                                "无法保存导出队列，未开始导出，请检查存储并重新打开导出窗口：{e}"
                            ),
                            None,
                        ),
                    );
                    return;
                }
            };
            let ExportQueue {
                form,
                items: snapshot,
                mode,
            } = queue;
            let dir = PathBuf::from(&form.destination);
            let mut completed = std::collections::HashSet::new();
            let result = (|| -> nefkon_core::Result<(usize, Vec<String>)> {
                std::fs::create_dir_all(&dir)?;
                let profile = if form.embed {
                    std::env::var_os("WINDIR")
                        .map(PathBuf::from)
                        .map(|p| {
                            p.join("System32/spool/drivers/color/sRGB Color Space Profile.icm")
                        })
                        .map(std::fs::read)
                        .transpose()?
                } else {
                    None
                };
                let mut errors = Vec::new();
                let mut ok = 0;
                for (i, (number, p, e)) in snapshot.iter().enumerate() {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    send(
                        &ctx,
                        &tx,
                        Message::Progress(format!("导出 {}/{}", i + 1, snapshot.len())),
                    );
                    let item = (|| -> nefkon_core::Result<()> {
                        let img = if nefkon_core::decode::is_raw(p) {
                            engines
                                .select(mode, p, e)?
                                .prepare(p, nefkon_core::engine::Quality::Full)?
                                .render(e)?
                        } else {
                            nefkon_core::render::adjust_rgb(nefkon_core::decode::preview(p)?, e)?
                                .into_rgb16()
                        };
                        let img = nefkon_core::render::limit_delivery(
                            img,
                            (form.resize != 0).then_some(form.edge),
                            form.resize == 2,
                        )?;
                        let ext = if form.format == 0 { "jpg" } else { "tif" };
                        let basename = form.naming.basename(&form.prefix, p, *number)?;
                        let mut dest = dir.join(format!("{basename}.{ext}"));
                        for n in 2.. {
                            if !dest.try_exists()? {
                                break;
                            }
                            dest = dir.join(format!("{basename}_{n}.{ext}"));
                        }
                        let metadata = form
                            .metadata
                            .then(|| nefkon_core::photo::read(p).ok())
                            .flatten();
                        nefkon_core::output::export_with_metadata(
                            &dest,
                            img,
                            profile.clone(),
                            nefkon_core::output::Options {
                                jpeg_quality: form.quality,
                                tiff8: form.format == 2,
                                lzw: form.lzw,
                            },
                            metadata.as_ref(),
                        )
                    })();
                    match item {
                        Ok(()) => {
                            ok += 1;
                            completed.insert(*number);
                            if let Some(j) = &mut journal {
                                j.complete(*number).map_err(|e| {
                                    format!("第 {number} 张已写出，进度未确认，请核对目标目录：{e}")
                                })?;
                            }
                        }
                        Err(e) => errors.push(format!("{}: {e}", p.display())),
                    }
                }
                if completed.len() == snapshot.len()
                    && let Some(j) = journal.take()
                {
                    j.clear()?;
                }
                Ok((ok, errors))
            })();
            let message = match result {
                Ok((n, errors)) if n + errors.len() < snapshot.len() => format!(
                    "高级导出已停止：成功 {n} 张，失败 {} 张，未执行 {} 张",
                    errors.len(),
                    snapshot.len() - n - errors.len()
                ),
                Ok((n, errors)) => format!(
                    "高级导出完成：{} 张，失败 {} 张；{}",
                    n,
                    errors.len(),
                    errors.first().map(String::as_str).unwrap_or("")
                ),
                Err(e) => format!("高级导出失败：{e}"),
            };
            if completed.len() < snapshot.len() {
                let items = snapshot
                    .into_iter()
                    .filter(|(n, _, _)| !completed.contains(n))
                    .collect();
                send(
                    &ctx,
                    &tx,
                    Message::Pending(ExportQueue { form, items, mode }),
                );
            }
            drop(journal);
            send(&ctx, &tx, Message::Done(message, Some(dir)));
        });
    }
    fn launch_print(
        &mut self,
        ctx: &Context,
        form: PrintForm,
        paths: Vec<PathBuf>,
        edits: &HashMap<PathBuf, Edits>,
        mode: Mode,
        engines: &Registry,
    ) {
        let items: Vec<_> = paths
            .into_iter()
            .map(|path| printing::Item {
                edits: edits.get(&path).copied().unwrap_or_default(),
                path,
            })
            .collect();
        let target = PathBuf::from(form.destination);
        let layout = form.layout;
        let (tx, rx) = mpsc::channel();
        self.active = Some(Active {
            receive: rx,
            stop: None,
            latest: "正在准备PDF…".into(),
        });
        let ctx = ctx.clone();
        let engines = engines.clone();
        thread::spawn(move || {
            let result = printing::write_pdf(&target, &items, layout, mode, &engines, |i, n| {
                send(&ctx, &tx, Message::Progress(format!("输出 PDF {i}/{n}")))
            });
            let msg = match result {
                Ok(n) => format!("打印 PDF 完成：{n} 页 · {}", target.display()),
                Err(e) => format!("输出 PDF 失败：{e}"),
            };
            send(&ctx, &tx, Message::Done(msg, None));
        });
    }
    #[allow(
        clippy::too_many_arguments,
        reason = "editor snapshot and preview data are separate"
    )]
    pub fn show(
        &mut self,
        ctx: &Context,
        selected: Option<&Path>,
        visible: &[PathBuf],
        marked: &std::collections::HashSet<PathBuf>,
        edits: &HashMap<PathBuf, Edits>,
        mode: Mode,
        engines: &Registry,
        thumbs: &HashMap<PathBuf, TextureHandle>,
        canvas: Option<&TextureHandle>,
    ) -> Option<Action> {
        let mut action = None;
        if let Some((mut path, mut report, mut valid)) = self.video.take() {
            let mut open = true;
            egui::Window::new("普通视频信息").open(&mut open).default_width(420.).show(ctx,|ui|{
                ui.label("本地 MP4 / MOV / M4V 路径");
                let old=path.clone();
                text_input(ui,egui::Id::new("video_local_path"),"本地视频路径",&mut path);
                if old!=path{report=None;valid=false;}
                if ui.button("读取视频信息").clicked(){
                    match nefkon_core::video::read(Path::new(&path)){
                        Ok(m)=>{valid=true;report=Some(format!("文件大小：{:.2} MB\n时长：{}\n画面尺寸：{}",m.size_bytes as f64/1048576.,m.duration_seconds.map(|v|format!("{v:.3} 秒")).unwrap_or_else(||"未知".into()),m.width.zip(m.height).map(|(w,h)|format!("{w} × {h}")).unwrap_or_else(||"未知".into())));},
                        Err(e)=>{valid=false;report=Some(format!("无法读取：{e}"));}
                    }
                }
                if let Some(s)=&report{ui.label(s);}
                if ui.add_enabled(valid,egui::Button::new("使用系统播放器打开")).clicked()
                    && let Err(e)=std::fs::canonicalize(&path).and_then(|p|std::process::Command::new("explorer.exe").arg(p).spawn()){
                    report=Some(format!("无法打开：{e}"));
                }
                ui.weak("本地读取容器信息；使用系统播放器播放。无内部视频剪辑或 Nikon AF 视频功能。");
            });
            if open {
                self.video = Some((path, report, valid))
            }
        }
        if let Some(mut form) = self.importer.take() {
            let mut open = true;
            let mut start = false;
            egui::Window::new("传输照片 · 独立复制")
                .open(&mut open)
                .default_width(470.)
                .show(ctx, |ui| {
                    ui.label("来源目录（可填写相机存储卡 DCIM 或照片目录）");
                    text_input(
                        ui,
                        egui::Id::new("import-source"),
                        "导入来源目录",
                        &mut form.source,
                    );
                    ui.label("目标目录");
                    text_input(
                        ui,
                        egui::Id::new("import-destination"),
                        "导入目标目录",
                        &mut form.destination,
                    );
                    ui.checkbox(&mut form.recursive, "包含子文件夹");
                    if let Some(e) = form.edits {
                        ui.label(format!(
                            "新导入 RAW 沿用所选照片的独立调整（{:+.2} EV），包含裁切及局部调整。",
                            e.effective().ev
                        ));
                        ui.weak("不复制评级、保护或颜色标签。保留已有配方。");
                        if ui.button("取消套用调整").clicked() {
                            form.edits = None;
                        }
                    }
                    ui.weak("只复制支持的照片，保留目录结构；不删除或覆盖源文件及目标重名文件。");
                    start = ui
                        .add_enabled(
                            !self.busy()
                                && !form.source.trim().is_empty()
                                && !form.destination.trim().is_empty(),
                            egui::Button::new("开始复制导入"),
                        )
                        .clicked();
                });
            if start {
                self.launch_import(ctx, form);
            } else if open {
                self.importer = Some(form);
            }
        }
        if let Some(mut form) = self.exporter.take() {
            let mut open = true;
            let mut go = false;
            let mut paths = vec![];
            let mut retry = false;
            egui::Window::new("高级导出设置").open(&mut open).default_width(480.).show(ctx,|ui|{
                if let Some(error)=&self.journal_error {ui.label(error);return;}
                if self.pending.is_some(){
                    self.pending_controls(ui,&mut retry);
                    return;
                }
                ui.horizontal_wrapped(|ui|{
                    if ui.selectable_label(!form.all&&!form.selected_only,"当前导出照片").clicked(){form.all=false;form.selected_only=false;}
                    if ui.selectable_label(form.selected_only,"仅导出多选照片").clicked(){form.selected_only=true;form.all=false;}
                    if ui.selectable_label(form.all,"导出当前筛选全部").clicked(){form.all=true;form.selected_only=false;}
                });
                paths=if form.all{visible.to_vec()}else if form.selected_only{visible.iter().filter(|p|marked.contains(*p)).cloned().collect()}else{selected.map(Path::to_owned).into_iter().collect()};
                ui.horizontal(|ui|{ui.selectable_value(&mut form.format,0,"JPEG");ui.selectable_value(&mut form.format,1,"TIFF 16 位");ui.selectable_value(&mut form.format,2,"TIFF 8 位");});
                if form.format==0{ui.add(egui::Slider::new(&mut form.quality,1..=100).text("JPEG 质量"));}else{ui.checkbox(&mut form.lzw,"LZW 压缩");}
                ui.checkbox(&mut form.embed,"嵌入 Windows sRGB 配置");
                ui.checkbox(&mut form.metadata,"保留标准拍摄 EXIF（不含 GPS、序列号和 MakerNote）");
                ui.horizontal(|ui|{ui.selectable_value(&mut form.resize,0,"原尺寸");ui.selectable_value(&mut form.resize,1,"限制长边");ui.selectable_value(&mut form.resize,2,"限制短边");});
                if form.resize!=0{ui.add(egui::DragValue::new(&mut form.edge).range(32..=16000).suffix(" px"));}
                ui.label("目标文件夹");text_input(ui,egui::Id::new("export_directory"),"高级导出目标",&mut form.destination);
                ui.label("可选前缀");text_input(ui,egui::Id::new("export_prefix"),"高级导出前缀",&mut form.prefix);
                ui.horizontal_wrapped(|ui|{
                  for (value,label) in [(Naming::Export,"原名加 _export"),(Naming::Original,"原名"),(Naming::Sequence,"流水号"),(Naming::StemSequence,"原名加流水号")]{
                    ui.selectable_value(&mut form.naming,value,label);
                  }
                });
                if matches!(form.naming,Naming::Sequence|Naming::StemSequence){
                    ui.horizontal(|ui|{ui.label("起始序号");ui.add(egui::DragValue::new(&mut form.start).range(1..=9999999));});
                }
                if let Some(first)=paths.first(){
                    match form.naming.basename(&form.prefix,first,form.start as usize){
                        Ok(base)=>{ui.label(format!("共 {} 张 · 首张 {}.{} · 同名追加编号",paths.len(),base,if form.format==0{"jpg"}else{"tif"}));}
                        Err(_)=>{ui.label("文件名无效，请检查前缀。");return;}
                    }
                }else{ui.label("请先在图库中选中照片。");}
                ui.weak("独立导出不放大或覆盖；可选标准拍摄EXIF，不复制相机私有记录/GPS及XMP。RAW由真实独立配方渲染，普通图片按 sRGB 解释并应用独立配方，导出 RGB 不保留透明通道。");
                go=ui.add_enabled(!self.busy()&&!paths.is_empty()&&!form.destination.trim().is_empty(),egui::Button::new("开始高级导出")).clicked();
            });
            if retry && let Some(work) = self.pending.take() {
                self.launch_export(ctx, work, engines, true);
            } else if go {
                let items = paths
                    .into_iter()
                    .enumerate()
                    .map(|(i, p)| {
                        let e = edits.get(&p).copied().unwrap_or_default();
                        (form.start as usize + i, p, e)
                    })
                    .collect();
                self.launch_export(ctx, ExportQueue { form, items, mode }, engines, false);
            } else if open {
                self.exporter = Some(form);
            }
        }
        if let Some(mut form) = self.printer.take() {
            let mut open = true;
            let mut start = false;
            let mut paths: Vec<PathBuf> = vec![];
            egui::Window::new("页面设置与打印预览")
                .open(&mut open)
                .default_width(530.)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if ui.selectable_label(!form.all && !form.selected_only,"当前照片").clicked(){form.all=false;form.selected_only=false;}
                        if ui.selectable_label(form.selected_only,"打印多选照片").clicked(){form.all=false;form.selected_only=true;}
                        if ui.selectable_label(form.all,"当前筛选的全部照片").clicked(){form.all=true;form.selected_only=false;}
                    });
                    paths = if form.all {
                        visible.to_vec()
                    } else if form.selected_only {
                        visible.iter().filter(|p|marked.contains(*p)).cloned().collect()
                    } else {
                        selected.map(Path::to_owned).into_iter().collect()
                    };
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut form.layout.landscape, false, "A4 纵向");
                        ui.selectable_value(&mut form.layout.landscape, true, "A4 横向");
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label("每页");
                        for n in [1, 2, 4,6,9,12,20] {
                            ui.selectable_value(&mut form.layout.per_page, n, format!("{n} 张"));
                        }
                        ui.separator();
                        for n in [150, 300] {
                            ui.selectable_value(&mut form.layout.dpi, n, format!("{n} dpi"));
                        }
                    });
                    ui.add(
                        egui::Slider::new(&mut form.layout.margin_mm, 3.0..=25.)
                            .suffix(" mm")
                            .text("打印边距"),
                    );
                    let pages=paths.len().div_ceil(usize::from(form.layout.per_page));
                    form.page=form.page.min(pages.saturating_sub(1));
                    ui.horizontal_wrapped(|ui|{
                        if ui.add_enabled(form.page>0,egui::Button::new("上一页预览")).clicked(){form.page-=1;}
                        ui.label(format!("{} 张照片 · 第 {} / {} 页",paths.len(),(form.page+1).min(pages),pages));
                        if ui.add_enabled(form.page+1<pages,egui::Button::new("下一页预览")).clicked(){form.page+=1;}
                    });
                    let [pw, ph] = form.layout.page();
                    let size = vec2(pw, ph) * (270. / ph.max(pw));
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    let p = ui.painter();
                    p.rect_filled(rect, 0., Color32::WHITE);
                    if let Ok(cells) = form.layout.cells() {
                        for (i, c) in cells.into_iter().enumerate() {
                            let dst = egui::Rect::from_min_size(
                                egui::pos2(
                                    rect.left() + c.x / pw * rect.width(),
                                    rect.top() + c.y / ph * rect.height(),
                                ),
                                vec2(c.w / pw * rect.width(), c.h / ph * rect.height()),
                            );
                            p.rect_stroke(
                                dst,
                                0.,
                                (1_f32, Color32::GRAY),
                                egui::StrokeKind::Inside,
                            );
                            if let Some(path) = paths.get(form.page*usize::from(form.layout.per_page)+i) {
                                let t = if Some(path.as_path()) == selected {
                                    canvas.or_else(|| thumbs.get(path))
                                } else {
                                    thumbs.get(path)
                                };
                                if let Some(t) = t {
                                    let sz = t.size_vec2();
                                    let fit = (dst.size() / sz).min_elem();
                                    p.image(
                                        t.id(),
                                        egui::Rect::from_center_size(dst.center(), sz * fit),
                                        egui::Rect::from_min_max(
                                            egui::Pos2::ZERO,
                                            egui::pos2(1., 1.),
                                        ),
                                        Color32::WHITE,
                                    );
                                }
                            }
                        }
                    }
                    if paths.len()>100 {ui.label("单份 PDF 最多 100 张，请减少选择。");}
                    ui.label("PDF 目标文件");
                    text_input(
                        ui,
                        egui::Id::new("print-target"),
                        "打印 PDF 目标",
                        &mut form.destination,
                    );
                    start=ui.add_enabled(!self.busy()&&!paths.is_empty()&&paths.len()<=100&&!form.destination.trim().is_empty(),egui::Button::new("输出打印 PDF")).clicked();
                    ui.weak("本地 PDF 生成，不访问实体打印机；目标文件已存在则拒绝覆盖。当前预览使用已加载缩略图，输出从独立配方重新渲染。");
                });
            if start {
                self.launch_print(ctx, form, paths, edits, mode, engines);
            } else if open {
                self.printer = Some(form);
            }
        }
        if let Some(mut form) = self.slides.take() {
            let mut open = true;
            let mut start = false;
            egui::Window::new("幻灯片设置")
                .open(&mut open)
                .default_width(320.)
                .show(ctx, |ui| {
                    ui.add(
                        egui::Slider::new(&mut form.seconds, 1..=30)
                            .suffix(" 秒")
                            .text("播放间隔"),
                    );
                    ui.checkbox(&mut form.repeat, "循环播放");
                    ui.label(format!("当前筛选共 {} 张", visible.len()));
                    start = ui
                        .add_enabled(!visible.is_empty(), egui::Button::new("开始幻灯片"))
                        .clicked();
                });
            if start {
                action = Some(Action::StartSlides {
                    seconds: form.seconds,
                    repeat: form.repeat,
                });
            } else if open {
                self.slides = Some(form);
            }
        }
        if let Some(mut form) = self.files.take() {
            let mut open = true;
            let mut go = false;
            egui::Window::new(match form.job {
                FileJob::Create(_) => "新建文件夹",
                FileJob::Rename(..) => "重命名照片",
                FileJob::SaveAs(_, _) => "另存为",
                FileJob::Copy(_) => "复制选中照片",
            })
            .open(&mut open)
            .default_width(460.)
            .show(ctx, |ui| {
                let mut allowed = true;
                match &mut form.job {
                    FileJob::Create(p) => {
                        ui.label(format!("在 {} 下新建", p.display()));
                    }
                    FileJob::SaveAs(p, _) => {
                        ui.label(format!("当前照片 {}", p.display()));
                        ui.weak("输入新文件的完整路径，保留原扩展名。另存原图、当前独立调整和版本记录。保留已有文件及尼康记录。");
                    }
                    FileJob::Rename(p, plan, confirmed) => {
                        ui.label(format!("当前照片 {}", p.display()));
                        ui.weak("仅更改当前照片与其独立记录的文件名。保留原扩展名。同名的其他格式照片保持不变。");
                        match plan {
                            Ok(plan) => if let Some(path) = plan.sidecar() {
                                ui.label(format!("尼康旁文件 {}", path.display()));
                                ui.weak("请先在尼康工坊保存并切到另一张照片。改名后如需同步，请重新确认关联。");
                                ui.checkbox(confirmed, "同时重命名这张 NEF 的尼康旁文件");
                                allowed = *confirmed;
                            },
                            Err(e) => {
                                ui.colored_label(Color32::LIGHT_RED, e.as_str());
                                allowed = false;
                            }
                        }
                    }
                    FileJob::Copy(paths) => {
                        ui.label(format!("复制 {} 张与其独立记录。", paths.len()));
                        ui.weak("不修改原照片；重名拒绝覆盖。");
                    }
                }
                text_input(
                    ui,
                    egui::Id::new("file-operation-value"),
                    "文件操作输入",
                    &mut form.value,
                );
                go = ui
                    .add_enabled(
                        allowed && !self.busy() && !form.value.trim().is_empty(),
                        egui::Button::new("确认文件操作"),
                    )
                    .clicked();
            });
            if go {
                match form.job {
                    FileJob::Create(parent) => {
                        self.report = match nefkon_core::file_ops::new_folder(&parent, &form.value)
                        {
                            Ok(p) => {
                                action = Some(Action::OpenFolder(parent));
                                format!("已创建目录：{}", p.display())
                            }
                            Err(e) => format!("创建失败：{e}"),
                        };
                    }
                    FileJob::SaveAs(source, snapshot) => {
                        let target = PathBuf::from(&form.value);
                        self.report =
                            match nefkon_core::file_ops::save_as(&source, &target, *snapshot) {
                                Ok(path) => {
                                    action = Some(Action::OpenFolder(path));
                                    format!("已另存为 {}", target.display())
                                }
                                Err(e) => format!("另存为失败，{e}"),
                            };
                    }
                    FileJob::Rename(_, plan, confirmed) => {
                        self.report = match plan.and_then(|p| {
                            p.commit(&form.value, confirmed).map_err(|e| e.to_string())
                        }) {
                            Ok(p) => {
                                action = Some(Action::SelectFile(p.clone()));
                                format!("已重命名：{}", p.display())
                            }
                            Err(e) => format!("重命名失败：{e}"),
                        };
                    }
                    FileJob::Copy(paths) => {
                        let target = PathBuf::from(form.value);
                        let (tx, rx) = mpsc::channel();
                        self.active = Some(Active {
                            receive: rx,
                            stop: None,
                            latest: "正在复制照片…".into(),
                        });
                        let ctx = ctx.clone();
                        thread::spawn(move || {
                            let mut copied = 0;
                            let mut errors = Vec::new();
                            for (i, path) in paths.iter().enumerate() {
                                send(
                                    &ctx,
                                    &tx,
                                    Message::Progress(format!("复制 {}/{}", i + 1, paths.len())),
                                );
                                match nefkon_core::file_ops::copy_photo(path, &target) {
                                    Ok(_) => copied += 1,
                                    Err(e) => errors.push(e.to_string()),
                                }
                            }
                            send(
                                &ctx,
                                &tx,
                                Message::Done(
                                    format!(
                                        "复制完成：{} 张，失败 {} 张；{}",
                                        copied,
                                        errors.len(),
                                        errors.first().map(String::as_str).unwrap_or("")
                                    ),
                                    Some(target),
                                ),
                            );
                        });
                    }
                }
            } else if open {
                self.files = Some(form);
            }
        }
        if let Some((photo, mut application)) = self.external.take() {
            let mut open = true;
            let mut go = false;
            egui::Window::new("其他应用 · 本地打开方式").open(&mut open).default_width(470.).show(ctx,|ui|{
                ui.label(format!("照片：{}",photo.display()));
                ui.label("选择本机应用的绝对 .exe 路径");
                text_input(ui,egui::Id::new("external-program"),"本机应用路径",&mut application);
                ui.weak("只有点击打开才会启动所选程序，并把当前照片路径交给它；外部程序的修改由用户控制。");
                go=ui.add_enabled(!application.trim().is_empty(),egui::Button::new("用指定外部应用打开")).clicked();
            });
            if go {
                let app = PathBuf::from(application);
                self.report = if !app.is_absolute()
                    || !app.is_file()
                    || !app
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
                {
                    "拒绝启动：请选择本机存在的绝对 .exe 路径".into()
                } else {
                    match std::process::Command::new(app).arg(&photo).spawn() {
                        Ok(_) => "已启动用户指定的本地应用".into(),
                        Err(e) => format!("打开外部应用失败：{e}"),
                    }
                };
            } else if open {
                self.external = Some((photo, application));
            }
        }
        if self.busy() || !self.report.is_empty() {
            let mut open = true;
            let active = &self.active;
            egui::Window::new("本地任务进度")
                .open(&mut open)
                .default_width(400.)
                .show(ctx, |ui| {
                    if let Some(a) = active {
                        ui.spinner();
                        ui.label(&a.latest);
                        if let Some(stop) = &a.stop {
                            if stop.load(Ordering::Acquire) {
                                ui.label("正在停止，已完成的文件将保留。");
                            } else if ui.button("完成当前文件后停止").clicked() {
                                stop.store(true, Ordering::Release);
                            }
                        }
                        ui.weak("正在进行本地任务；不会改动原片。");
                    } else {
                        ui.label(&self.report);
                        if let Some(path) = &self.imported
                            && ui.button("浏览导入目标").clicked()
                        {
                            action = Some(Action::OpenFolder(path.clone()));
                        }
                    }
                });
            if !open && !self.busy() {
                self.report.clear();
                self.imported = None;
            }
        }
        action
    }
}

pub struct XmpEditor {
    source: String,
    destination: String,
    packet: nefkon_core::xmp::Packet,
    values: Vec<String>,
    status: String,
}
impl XmpEditor {
    pub fn new(photo: &Path) -> Self {
        let packet = nefkon_core::xmp::Packet::empty();
        let parent = photo.parent().unwrap_or(Path::new("."));
        let name = photo
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("photo");
        let dest = parent.join("NefKon Metadata").join(format!("{name}.xmp"));
        Self {
            source: photo.with_extension("xmp").display().to_string(),
            destination: dest.display().to_string(),
            values: packet.values.clone(),
            packet,
            status: String::new(),
        }
    }
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.strong("XMP / IPTC 独立侧车记录");
        ui.weak("显式打开已有 XMP，保留未知 XML 字段；仅另存独立副本，不向原片、原 XMP 或尼康记录写入。");
        ui.label("读取来源 XMP");
        text_input(
            ui,
            ui.make_persistent_id("xmp-source"),
            "XMP 来源文件",
            &mut self.source,
        );
        ui.horizontal(|ui| {
            if ui.button("读取现有 XMP").clicked() {
                match nefkon_core::xmp::Packet::read(Path::new(&self.source)) {
                    Ok(p) => {
                        self.values = p.values.clone();
                        self.packet = p;
                        self.status = "已读取独立工作副本".into();
                    }
                    Err(e) => self.status = format!("读取失败：{e}"),
                }
            }
            if ui.button("新建独立 XMP").clicked() {
                self.packet = nefkon_core::xmp::Packet::empty();
                self.values = self.packet.values.clone();
                self.status = "已准备空白 XMP；原文件未改动".into();
            }
        });
        ui.separator();
        for (i, field) in nefkon_core::xmp::FIELDS.iter().enumerate() {
            ui.label(field.label);
            let id = ui.make_persistent_id(("xmp-field", i));
            if i == 1 || i == 2 || i == 3 || i == 4 || i == 14 {
                let text = &mut self.values[i];
                let r = ui.add(
                    egui::TextEdit::multiline(text)
                        .desired_width(f32::INFINITY)
                        .desired_rows(2)
                        .id(id)
                        .hint_text(field.label),
                );
                if ui.is_enabled() {
                    ui.input(|input| {
                        for req in
                            input.accesskit_action_requests(r.id, egui::accesskit::Action::SetValue)
                        {
                            if let Some(egui::accesskit::ActionData::Value(v)) = &req.data {
                                *text = v.to_string();
                            }
                        }
                    });
                }
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, field.label)
                });
            } else {
                text_input(ui, id, field.label, &mut self.values[i]);
            }
        }
        ui.separator();
        ui.label("另存目标 XMP（新文件）");
        text_input(
            ui,
            ui.make_persistent_id("xmp-destination"),
            "XMP 新副本目标",
            &mut self.destination,
        );
        if ui.button("保存独立 XMP 副本").clicked() {
            self.status = match self
                .packet
                .save_copy(&self.values, Path::new(&self.destination))
            {
                Ok(()) => format!("XMP 副本已保存：{}", self.destination),
                Err(e) => format!("XMP 保存失败：{e}"),
            };
        }
        if !self.status.is_empty() {
            ui.label(&self.status);
        }
    }
}

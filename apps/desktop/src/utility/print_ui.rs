//! Background proofing and output share page geometry and the same ordered selection.
use super::*;
use eframe::egui::{TextureHandle, Ui, vec2};
use printing::{Align, Grid, Job, Options, Paper};
use std::sync::atomic::AtomicU64;

#[derive(PartialEq, Clone, Copy)]
enum Scope {
    Current,
    Selected,
    All,
}
type Preview = Result<printing::Sheet, String>;
struct Proof {
    stamp: Option<(usize, Job)>,
    generation: Arc<AtomicU64>,
    requests: Sender<(u64, usize, Job)>,
    results: Receiver<(u64, Preview)>,
    texture: Option<TextureHandle>,
    status: String,
}
impl Drop for Proof {
    fn drop(&mut self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }
}
impl Proof {
    fn new(ctx: Context, engines: Registry) -> Self {
        let (requests, rx) = mpsc::channel::<(u64, usize, Job)>();
        let (tx, results) = mpsc::channel();
        let generation = Arc::new(AtomicU64::new(0));
        let current = generation.clone();
        thread::spawn(move || {
            for (id, page, job) in rx {
                let stale = || current.load(Ordering::Acquire) != id;
                if stale() {
                    continue;
                }
                thread::sleep(std::time::Duration::from_millis(110));
                if stale() {
                    continue;
                }
                let result = std::panic::catch_unwind(|| job.render(page, true, &engines, stale))
                    .map_err(|_| "无法生成此页预览".to_owned())
                    .and_then(|r| r.map_err(|e| e.to_string()));
                if !stale() && tx.send((id, result)).is_ok() {
                    ctx.request_repaint();
                }
            }
        });
        Self {
            stamp: None,
            generation,
            requests,
            results,
            texture: None,
            status: String::new(),
        }
    }
    fn update(&mut self, ctx: &Context, page: usize, job: &Job) {
        if self
            .stamp
            .as_ref()
            .is_none_or(|(p, j)| *p != page || j != job)
        {
            self.texture = None;
            self.status = "正在生成页面预览…".into();
            self.stamp = Some((page, job.clone()));
            let id = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
            if self.requests.send((id, page, job.clone())).is_err() {
                self.status = "预览线程已结束".into();
            }
        }
        while let Ok((id, result)) = self.results.try_recv() {
            if id != self.generation.load(Ordering::Acquire) {
                continue;
            }
            match result {
                Ok(printing::Sheet { image, shortened }) => {
                    let size = [image.width() as usize, image.height() as usize];
                    self.texture = Some(ctx.load_texture(
                        "print_proof",
                        egui::ColorImage::from_rgb(size, image.as_raw()),
                        egui::TextureOptions::LINEAR,
                    ));
                    self.status = if shortened == 0 {
                        "页面预览已就绪".into()
                    } else {
                        format!("本页有 {shortened} 行文字已省略部分内容")
                    };
                }
                Err(e) => self.status = format!("无法预览 · {e}"),
            }
        }
    }
}
pub(super) struct Form {
    page: usize,
    scope: Scope,
    destination: String,
    options: Options,
    tab: u8,
    proof: Option<Proof>,
    note: String,
}
fn align(ui: &mut Ui, value: &mut Align) {
    ui.horizontal(|ui| {
        for (a, label) in [
            (Align::Left, "居左"),
            (Align::Center, "居中"),
            (Align::Right, "居右"),
        ] {
            ui.selectable_value(value, a, label);
        }
    });
}
fn settings(ui: &mut Ui, o: &mut Options, tab: &mut u8) {
    ui.horizontal(|ui| {
        ui.selectable_value(tab, 0, "页面布局");
        ui.selectable_value(tab, 1, "打印照片信息");
        ui.selectable_value(tab, 2, "页眉和页脚");
    });
    ui.separator();
    let l = &mut o.layout;
    let info = &mut o.info;
    match tab {
        1 => {
            ui.strong("照片下方");
            ui.checkbox(&mut info.filename, "文件名");
            ui.horizontal(|ui| {
                ui.checkbox(&mut info.date, "拍摄日期");
                ui.checkbox(&mut info.time, "拍摄时间");
            });
            ui.checkbox(&mut info.camera, "相机及镜头");
            ui.checkbox(&mut info.exposure, "快门、光圈、ISO 和焦距");
            ui.label("图像注释");
            text_input(
                ui,
                ui.id().with("comment"),
                "打印图像注释",
                &mut info.comment,
            );
            ui.weak("只列出原片可读取的字段。图像注释用于本批所有照片。");
        }
        2 => {
            ui.label("页眉");
            text_input(ui, ui.id().with("header"), "打印页眉", &mut info.header);
            align(ui, &mut info.header_align);
            ui.label("页脚");
            text_input(ui, ui.id().with("footer"), "打印页脚", &mut info.footer);
            align(ui, &mut info.footer_align);
            ui.checkbox(&mut info.numbers, "打印页码");
            if info.numbers {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut info.top, true, "顶部");
                    ui.selectable_value(&mut info.top, false, "底部");
                    ui.checkbox(&mut info.total, "包含总页数");
                });
            }
        }
        _ => {
            ui.horizontal(|ui| {
                for (v, title) in [
                    (Paper::A4, "A4"),
                    (Paper::A5, "A5"),
                    (Paper::Letter, "Letter"),
                    (Paper::Photo, "4 × 6 英寸"),
                ] {
                    ui.selectable_value(&mut l.paper, v, title);
                }
            });
            ui.horizontal(|ui| {
                ui.selectable_value(&mut l.landscape, false, "纵向");
                ui.selectable_value(&mut l.landscape, true, "横向");
                ui.separator();
                for n in [150, 300] {
                    ui.selectable_value(&mut l.dpi, n, format!("{n} dpi"));
                }
            });
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                if ui
                    .selectable_label(l.grid == Grid::Preset, "预设")
                    .clicked()
                {
                    l.grid = Grid::Preset;
                }
                if ui
                    .selectable_label(matches!(l.grid, Grid::Rows(..)), "列和行")
                    .clicked()
                {
                    l.grid = Grid::Rows(3, 4);
                }
                if ui
                    .selectable_label(matches!(l.grid, Grid::Count(_)), "指定张数")
                    .clicked()
                {
                    l.grid = Grid::Count(8);
                }
                if ui
                    .selectable_label(matches!(l.grid, Grid::Size(..)), "照片尺寸")
                    .clicked()
                {
                    l.grid = Grid::Size(89, 127);
                }
            });
            match &mut l.grid {
                Grid::Preset => {
                    ui.horizontal_wrapped(|ui| {
                        for n in [1, 2, 4, 6, 9, 12, 20] {
                            ui.selectable_value(&mut l.per_page, n, format!("{n} 张"));
                        }
                    });
                    if l.per_page == 1 {
                        ui.add(
                            egui::Slider::new(&mut l.scale, 10..=100)
                                .suffix("%")
                                .text("照片比例"),
                        );
                    }
                }
                Grid::Rows(c, r) => {
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(c).range(1..=10).suffix(" 列"));
                        ui.add(egui::DragValue::new(r).range(1..=10).suffix(" 行"));
                    });
                }
                Grid::Count(n) => {
                    ui.add(egui::Slider::new(n, 1..=100).text("每页张数"));
                }
                Grid::Size(w, h) => {
                    ui.horizontal(|ui| {
                        for (a, b) in [(89, 127), (102, 152), (127, 178)] {
                            if ui
                                .selectable_label((*w, *h) == (a, b), format!("{a} × {b}"))
                                .clicked()
                            {
                                *w = a;
                                *h = b;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(w)
                                .range(10..=297)
                                .prefix("宽 ")
                                .suffix(" mm"),
                        );
                        ui.add(
                            egui::DragValue::new(h)
                                .range(10..=297)
                                .prefix("高 ")
                                .suffix(" mm"),
                        );
                    });
                }
            }
            ui.add(
                egui::Slider::new(&mut l.margin_mm, 3.0..=25.)
                    .suffix(" mm")
                    .text("打印边距"),
            );
            ui.add(
                egui::Slider::new(&mut l.border_mm, 0.0..=5.)
                    .suffix(" mm")
                    .text("边框宽度"),
            );
            ui.horizontal(|ui| {
                ui.add(
                    egui::DragValue::new(&mut l.copies)
                        .range(1..=20)
                        .prefix("每张 ")
                        .suffix(" 份"),
                );
                ui.checkbox(&mut l.dark, "深色背景");
            });
            ui.checkbox(&mut l.rotate, "旋转以适合页面尺寸");
            ui.checkbox(&mut l.fill, "居中裁切以填满照片区域");
            ui.checkbox(&mut l.quick, "快速打印 RAW（使用内嵌预览）");
            if l.quick {
                ui.weak("快速打印不应用 RAW 显影配方。");
            }
        }
    }
    if *tab != 0 {
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("全页文字");
            ui.checkbox(&mut info.large, "大号");
            ui.checkbox(&mut info.bold, "粗体");
        });
    }
}
fn saved(path: &Path) -> nefkon_core::Result<Options> {
    if std::fs::metadata(path)?.len() > 65536 {
        return Err("打印配置过大".into());
    }
    let result: Options = toml::from_str(&std::fs::read_to_string(path)?)?;
    result.cells()?;
    Ok(result)
}
fn remember(path: &Path, options: &Options) -> nefkon_core::Result<()> {
    use std::io::Write;
    options.cells()?;
    let parent = path.parent().ok_or("设置目录无效")?;
    std::fs::create_dir_all(parent)?;
    let data = toml::to_string(options)?;
    if data.len() > 65536 {
        return Err("打印配置过大".into());
    }
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(data.as_bytes())?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}
impl Utility {
    pub fn print(&mut self, folder: &Path) {
        let mut note = String::new();
        let options = if let Some(options) = &self.last_print {
            options.clone()
        } else if let Some(path) = self.print_path().filter(|p| p.exists()) {
            saved(&path).unwrap_or_else(|e| {
                note = format!("打印设置读取失败 · {e}");
                Options::default()
            })
        } else {
            Options::default()
        };
        self.printer = Some(Form {
            page: 0,
            scope: Scope::Current,
            destination: folder.join("NefKon Print.pdf").display().to_string(),
            options,
            tab: 0,
            proof: None,
            note,
        });
    }
    fn print_path(&self) -> Option<PathBuf> {
        self.journal
            .as_ref()
            .map(|p| p.with_file_name("print-settings.toml"))
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn print_ui(
        &mut self,
        ctx: &Context,
        selected: Option<&Path>,
        visible: &[PathBuf],
        marked: &std::collections::HashSet<PathBuf>,
        edits: &HashMap<PathBuf, Edits>,
        mode: Mode,
        engines: &Registry,
    ) {
        let Some(mut f) = self.printer.take() else {
            return;
        };
        let mut open = true;
        let mut start = None;
        let rect = ctx.content_rect();
        let width = (rect.width() - 48.).clamp(320., 772.);
        let height = (rect.height() - 220.).clamp(180., 420.);
        egui::Window::new("页面设置与打印预览").open(&mut open).collapsible(false).resizable(false).default_width(width).show(ctx,|ui|{
                crate::motion::popup_entry(ui);
            ui.set_width(width);
            ui.horizontal_wrapped(|ui|{
                ui.selectable_value(&mut f.scope,Scope::Current,"当前照片");
                ui.selectable_value(&mut f.scope,Scope::Selected,"打印多选照片");
                ui.selectable_value(&mut f.scope,Scope::All,"当前筛选的全部照片");
            });
            let paths:Vec<_>=match f.scope{
                Scope::Current=>selected.map(Path::to_owned).into_iter().collect(),
                Scope::Selected=>visible.iter().filter(|p|marked.contains(*p)).cloned().collect(),
                Scope::All=>visible.to_vec(),
            };
            ui.separator();
            egui::ScrollArea::both().max_height(height+15.).show(ui,|ui|{
                ui.horizontal_top(|ui|{
                    ui.vertical(|ui|{
                        ui.set_width(340.);
                        settings(ui,&mut f.options,&mut f.tab);
                    });
                    ui.separator();
                    ui.vertical(|ui|{
                        let available=(width-380.).max(310.);
                        ui.set_width(available);
                        let job=Job{mode,options:f.options.clone(),items:paths.iter().take(101).map(|p|printing::Item{path:p.clone(),edits:edits.get(p).copied().unwrap_or_default()}).collect()};
                        let pages=match job.pages(){Ok(n)=>n,Err(e)=>{
                            f.proof=None;
                            ui.colored_label(Color32::LIGHT_RED,e.to_string());return;
                        }};
                        f.page=f.page.min(pages-1);
                        ui.horizontal_wrapped(|ui|{
                            if ui.add_enabled(f.page>0,egui::Button::new("上一页预览")).clicked(){f.page-=1;}
                            ui.label(format!("{} 张照片 · 第 {} / {} 页",job.count(),f.page+1,pages));
                            if ui.add_enabled(f.page+1<pages,egui::Button::new("下一页预览")).clicked(){f.page+=1;}
                        });
                        let proof=f.proof.get_or_insert_with(||Proof::new(ctx.clone(),engines.clone()));
                        proof.update(ctx,f.page,&job);
                        let [w,h]=job.options.layout.page();
                        let size=vec2(w,h)*(available/w).min((height-64.)/h);
                        ui.vertical_centered(|ui|{
                            if let Some(t)=&proof.texture{ui.image((t.id(),size));}
                            else{ui.allocate_space(size);}
                            ui.label(&proof.status);
                        });
                        start=Some((job,None));
                    });
                });
            });
            ui.separator();
            text_input(ui,egui::Id::new("print-target"),"打印 PDF 目标",&mut f.destination);
            ui.horizontal_wrapped(|ui|{
                let ready=!self.busy()&&start.is_some();
                if ui.add_enabled(ready&&!f.destination.trim().is_empty(),egui::Button::new("输出打印 PDF")).clicked(){start.as_mut().unwrap().1=Some(false);}
                if cfg!(windows) && ui.add_enabled(ready,egui::Button::new("系统打印…")).clicked(){start.as_mut().unwrap().1=Some(true);}
                if let Some(path)=self.print_path()&&ui.button("保存打印设置").clicked(){
                    f.note=match remember(&path,&f.options){Ok(())=>"已保存排版和文字，下次启动时恢复".into(),Err(e)=>e.to_string()};
                }
                if ui.button("恢复默认").clicked(){f.options=Options::default();f.note.clear();}
            });
            if !f.note.is_empty(){ui.label(&f.note);}
            ui.weak(if cfg!(target_os = "macos") { "PDF 不覆盖已有文件。用“预览”打开生成的 PDF，按 Cmd+P 打印。" } else { "PDF 不覆盖已有文件。系统打印将打开 Windows 对话框，按可打印区域适配。保存设置会保留填写的文字。" });
        });
        if f.options.cells().is_ok() {
            self.last_print = Some(f.options.clone());
        }
        if let Some((job, Some(system))) = start {
            self.launch_print(
                ctx,
                job,
                (!system).then(|| PathBuf::from(f.destination)),
                engines,
            );
        } else if open {
            self.printer = Some(f);
        }
    }

    fn launch_print(
        &mut self,
        ctx: &Context,
        job: Job,
        target: Option<PathBuf>,
        engines: &Registry,
    ) {
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        self.active = Some(Active {
            receive: rx,
            stop: Some(stop.clone()),
            latest: if target.is_some() {
                "正在准备 PDF…"
            } else {
                "请在 Windows 中选择打印机和页码…"
            }
            .into(),
        });
        let ctx = ctx.clone();
        let engines = engines.clone();
        thread::spawn(move || {
            let cancel = || stop.load(Ordering::Acquire);
            let report = |i, n| {
                send(
                    &ctx,
                    &tx,
                    Message::Progress(format!("正在生成打印页面 {i}/{n}")),
                )
            };
            let msg = if let Some(target) = target {
                match job.write_pdf(&target, &engines, cancel, report) {
                    Ok(n) => format!("打印 PDF 完成：{n} 页 · {}", target.display()),
                    Err(e) => format!("输出 PDF 失败：{e}"),
                }
            } else {
                let result = job.pages().map_err(|e| e.to_string()).and_then(|pages| {
                    nefkon_desktop::printer::print(pages, |i| {
                        if cancel() {
                            return Err("已请求停止打印".into());
                        }
                        report(i + 1, pages);
                        let page = job
                            .render(i, false, &engines, cancel)
                            .map_err(|e| e.to_string())?
                            .image;
                        if cancel() {
                            return Err("已请求停止打印".into());
                        }
                        Ok(nefkon_desktop::printer::Page {
                            width: page.width(),
                            height: page.height(),
                            dpi: job.options.layout.dpi,
                            rgb: page.into_raw(),
                        })
                    })
                });
                match result {
                    Ok(0) => "已取消系统打印".into(),
                    Ok(n) => format!("已向系统提交 {n} 页，请在打印队列核对"),
                    Err(e) => format!("系统打印未完成 · {e}"),
                }
            };
            send(&ctx, &tx, Message::Done(msg, None));
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_preserve_grid_and_text_without_storing_photo_paths() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("print-settings.toml");
        let mut o = Options::default();
        o.info.header = "湿地 · 秋".into();
        for grid in [
            Grid::Preset,
            Grid::Size(89, 127),
            Grid::Rows(4, 3),
            Grid::Count(7),
        ] {
            o.layout.grid = grid;
            remember(&path, &o).unwrap();
            assert_eq!(saved(&path).unwrap(), o);
        }
        o.layout.margin_mm = f32::NAN;
        assert!(remember(&path, &o).is_err());
        assert_eq!(saved(&path).unwrap().layout.grid, Grid::Count(7));
    }
}

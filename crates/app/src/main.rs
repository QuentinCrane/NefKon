#![forbid(unsafe_code)]
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod jobs;
use eframe::egui::{self, Color32, Context, Key, RichText, TextureHandle, Ui, Vec2, vec2};
use jobs::{Event, Jobs, Request};
use nefkon_core::{
    catalog::{self, Edits, Filter, Item},
    decode,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};

const GOLD: Color32 = Color32::from_rgb(255, 207, 53);
const INK: Color32 = Color32::from_rgb(22, 23, 25);

fn main() -> eframe::Result {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1380., 870.])
            .with_min_inner_size([920., 620.]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "NefKon   /   影像工作区",
        opts,
        Box::new(|cc| {
            let ctx = &cc.egui_ctx;
            ctx.set_theme(egui::ThemePreference::Dark);
            let mut fonts = egui::FontDefinitions::default();
            if let Ok(bytes) = std::fs::read("C:/Windows/Fonts/msyh.ttc") {
                fonts
                    .font_data
                    .insert("yahei".into(), egui::FontData::from_owned(bytes).into());
                for family in fonts.families.values_mut() {
                    family.push("yahei".into());
                }
            }
            ctx.set_fonts(fonts);
            let mut style = (*ctx.style()).clone();
            style.spacing.item_spacing = vec2(7., 7.);
            style.spacing.button_padding = vec2(8., 5.);
            style.visuals = egui::Visuals::dark();
            style.visuals.panel_fill = Color32::from_gray(44);
            style.visuals.selection.bg_fill = Color32::from_rgb(100, 80, 32);
            style.visuals.selection.stroke.color = GOLD;
            style.visuals.widgets.active.fg_stroke.color = GOLD;
            ctx.set_style_of(egui::Theme::Dark, style);
            let dir = std::env::args_os()
                .nth(1)
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    if Path::new("samples").is_dir() {
                        "samples".into()
                    } else {
                        ".".into()
                    }
                });
            Ok(Box::new(Workspace::new(ctx, dir)))
        }),
    )
}

struct Workspace {
    jobs: Jobs,
    dir: String,
    files: Vec<PathBuf>,
    visible: Vec<Item>,
    thumbs: HashMap<PathBuf, TextureHandle>,
    selected: Option<PathBuf>,
    edits: HashMap<PathBuf, Edits>,
    filter: Filter,
    canvas: Option<TextureHandle>,
    histogram: [[u32; 256]; 3],
    info: String,
    status: String,
    id: u64,
    grid: bool,
    embedded: bool,
    zoom: f32,
    exporting: bool,
}

fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

impl Workspace {
    fn new(ctx: &Context, dir: PathBuf) -> Self {
        let mut w = Self {
            jobs: Jobs::start(ctx),
            dir: String::new(),
            files: vec![],
            visible: vec![],
            thumbs: HashMap::new(),
            selected: None,
            edits: HashMap::new(),
            filter: Filter {
                pair: true,
                ..Default::default()
            },
            canvas: None,
            histogram: [[0; 256]; 3],
            info: String::new(),
            status: String::new(),
            id: 0,
            grid: false,
            embedded: false,
            zoom: 1.,
            exporting: false,
        };
        w.open(dir);
        w
    }

    fn open(&mut self, mut dir: PathBuf) {
        let mut file = None;
        if dir.is_file() {
            file = dir.file_name().map(|n| n.to_owned());
            dir.pop();
        }
        let expanded = if dir.is_absolute() {
            dir
        } else {
            std::env::current_dir().unwrap_or_default().join(dir)
        };
        match catalog::scan(&expanded) {
            Ok(files) => {
                self.files = files;
                self.thumbs.clear();
                self.dir = expanded.display().to_string();
                self.jobs.folder(&self.files);
                self.status.clear();
                self.canvas = None;
                self.info.clear();
                self.histogram = [[0; 256]; 3];
                let mut count = 0;
                let mut failed = 0;
                for photo in &self.files {
                    if let Some(record) = nefkon_core::nikon::sidecar_for(photo)
                        && record.is_file()
                    {
                        match nefkon_core::nikon::read(&record) {
                            Ok(fields) => {
                                let (rating, red) = fields.selection();
                                self.edits.entry(photo.clone()).or_insert_with(|| Edits {
                                    rating: rating.unwrap_or(0),
                                    red,
                                    ev: fields
                                        .exposure_ev
                                        .filter(|v| (-5.0..=5.0).contains(v))
                                        .unwrap_or(0.),
                                });
                                count += 1;
                            }
                            Err(_) => failed += 1,
                        }
                    }
                }
                if count + failed > 0 {
                    self.status = format!(
                        "只读检查 {count} 份尼康记录，失败 {failed} 份。仅载入可识别的曝光、星级与红标。"
                    );
                }
                self.filter.red = false;
                self.filter.stars = None;
                self.select(None);
                self.refresh();
                if let Some(n) = file {
                    let path = expanded.join(n);
                    if let Some(item) = self
                        .visible
                        .iter()
                        .find(|v| v.path == path || v.jpeg.as_ref() == Some(&path))
                    {
                        self.select(Some(item.path.clone()));
                    }
                }
            }
            Err(e) => self.status = format!("无法打开目录   {e}"),
        }
    }

    fn refresh(&mut self) {
        self.visible = catalog::visible(&self.files, &self.edits, &self.filter);
        if !self
            .visible
            .iter()
            .any(|v| Some(&v.path) == self.selected.as_ref())
        {
            self.select(self.visible.first().map(|v| v.path.clone()));
        }
    }

    fn select(&mut self, path: Option<PathBuf>) {
        self.selected = path;
        self.canvas = None;
        self.histogram = [[0; 256]; 3];
        self.info.clear();
        self.zoom = 1.;
        self.request();
    }

    fn request(&mut self) {
        self.id += 1;
        self.jobs.generation.store(self.id, Ordering::Release);
        if let Some(path) = self.selected.clone() {
            let ev = self.edits.entry(path.clone()).or_default().ev;
            let _ = self.jobs.preview.send(Request {
                id: self.id,
                path,
                ev,
                embedded: self.embedded,
            });
        }
    }

    fn receive(&mut self, ctx: &Context) {
        while let Ok(event) = self.jobs.events.try_recv() {
            match event {
                Event::Preview(id, img, info) if id == self.id => {
                    self.histogram = [[0; 256]; 3];
                    for pixel in &img.pixels {
                        for (c, value) in pixel.to_array().iter().take(3).enumerate() {
                            self.histogram[c][*value as usize] += 1;
                        }
                    }
                    self.canvas =
                        Some(ctx.load_texture("viewer", img, egui::TextureOptions::LINEAR));
                    self.info = info;
                }
                Event::Failed(id, err) if id == self.id => {
                    self.info = format!("{}   载入失败  {err}", self.info)
                }
                Event::Thumb(path, img) if self.files.contains(&path) => {
                    self.thumbs.insert(
                        path,
                        ctx.load_texture("thumb", img, egui::TextureOptions::LINEAR),
                    );
                }
                Event::Export(msg) => {
                    self.exporting = false;
                    self.status = msg;
                }
                _ => {}
            }
        }
    }

    fn gallery(&mut self, ui: &mut Ui, grid: bool) {
        let mut pick = None;
        let tile = if grid {
            vec2(191., 156.)
        } else {
            vec2(126., 106.)
        };
        let mut show = |ui: &mut Ui| {
            for item in &self.visible {
                let (rect, r) = ui.allocate_exact_size(tile, egui::Sense::click());
                let selected = self.selected.as_ref() == Some(&item.path);
                let p = ui.painter();
                p.rect_filled(
                    rect,
                    3.,
                    if selected {
                        Color32::from_gray(70)
                    } else {
                        Color32::from_gray(35)
                    },
                );
                let area = rect.shrink2(vec2(6., 15.)).translate(vec2(0., -8.));
                if let Some(t) = self.thumbs.get(&item.path) {
                    let size = t.size_vec2();
                    let factor = (area.size() / size).min_elem();
                    p.image(
                        t.id(),
                        egui::Rect::from_center_size(area.center(), size * factor),
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                        Color32::WHITE,
                    );
                }
                let mut label = name(&item.path);
                if item.jpeg.is_some() {
                    label.push_str(" +");
                }
                p.with_clip_rect(rect).text(
                    rect.center_bottom() - vec2(0., 5.),
                    egui::Align2::CENTER_BOTTOM,
                    label,
                    egui::FontId::proportional(12.),
                    if selected { GOLD } else { Color32::LIGHT_GRAY },
                );
                if let Some(edit) = self.edits.get(&item.path) {
                    if edit.red {
                        p.circle_filled(rect.left_top() + vec2(12., 12.), 5., Color32::LIGHT_RED);
                    }
                    if edit.rating > 0 {
                        p.text(
                            rect.right_top() - vec2(8., -6.),
                            egui::Align2::RIGHT_TOP,
                            format!("★ {}", edit.rating),
                            egui::FontId::proportional(13.),
                            GOLD,
                        );
                    }
                }
                if selected || r.hovered() {
                    p.rect_stroke(
                        rect,
                        3.,
                        (1.5, if selected { GOLD } else { Color32::GRAY }),
                        egui::StrokeKind::Inside,
                    );
                }
                if r.clicked() || r.double_clicked() {
                    pick = Some((item.path.clone(), r.double_clicked()));
                }
            }
        };
        if grid {
            egui::ScrollArea::vertical().show(ui, |ui| ui.horizontal_wrapped(&mut show));
        } else {
            egui::ScrollArea::horizontal().show(ui, |ui| ui.horizontal(&mut show));
        }
        if let Some((path, open)) = pick {
            self.select(Some(path));
            if open {
                self.grid = false;
            }
        }
    }

    fn adjustment(&mut self, ui: &mut Ui) {
        ui.add_space(6.);
        ui.strong("直方图");
        let (rect, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), 115.), egui::Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 2., INK);
        for i in 1..4 {
            let x = rect.left() + rect.width() * i as f32 / 4.;
            p.vline(x, rect.y_range(), (1., Color32::from_gray(55)));
        }
        let peak = (*self.histogram.iter().flatten().max().unwrap_or(&1)).max(1) as f32;
        for (values, color) in self.histogram.iter().zip([
            Color32::LIGHT_RED,
            Color32::LIGHT_GREEN,
            Color32::LIGHT_BLUE,
        ]) {
            let line = values
                .iter()
                .enumerate()
                .map(|(i, &n)| {
                    egui::pos2(
                        rect.left() + i as f32 * rect.width() / 255.,
                        rect.bottom() - rect.height() * (n as f32 / peak).sqrt(),
                    )
                })
                .collect();
            p.add(egui::Shape::line(line, (1., color)));
        }
        ui.weak("当前预览 · RGB");
        ui.separator();
        ui.label(RichText::new("调整").color(GOLD).strong());
        let Some(path) = self.selected.clone() else {
            return;
        };
        ui.label(name(&path));
        let raw = decode::is_raw(&path);
        let mut edit = *self.edits.entry(path.clone()).or_default();
        let before = edit;
        ui.add_enabled_ui(raw, |ui| {
            if ui.checkbox(&mut self.embedded, "查看内嵌预览").changed() {
                self.request();
            }
            ui.add_enabled_ui(!self.embedded, |ui| {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.strong("曝光补偿");
                    ui.colored_label(GOLD, format!("{:+.2} EV", edit.ev));
                    if ui.small_button("重置").clicked() {
                        edit.ev = 0.;
                    }
                });
                ui.spacing_mut().slider_width = ui.available_width() - 6.;
                ui.add(
                    egui::Slider::new(&mut edit.ev, -5.0..=5.0)
                        .step_by(0.05)
                        .show_value(false),
                );
                ui.separator();
                ui.strong("全尺寸导出");
                ui.add_enabled_ui(!self.exporting, |ui| {
                    ui.horizontal(|ui| {
                        for (title, ext) in [("TIFF 16 位", "tif"), ("JPEG", "jpg")] {
                            if ui.button(title).clicked() {
                                let dest = path
                                    .parent()
                                    .unwrap_or(Path::new("."))
                                    .join("NefKon Exports");
                                if let Err(err) = std::fs::create_dir_all(&dest) {
                                    self.status = err.to_string();
                                    return;
                                }
                                let stem = path.file_stem().unwrap_or_default().to_string_lossy();
                                let out = dest.join(format!("{stem}_{:+.2}EV.{ext}", edit.ev));
                                self.jobs.export(path.clone(), edit.ev, out);
                                self.exporting = true;
                                self.status = "正在从原始采样导出…".into();
                            }
                        }
                    });
                });
                ui.weak("保存到同目录的 NefKon Exports，保留已有文件。");
            });
        });
        ui.separator();
        ui.strong("评级与标签");
        ui.horizontal(|ui| {
            if ui.small_button("清除").clicked() {
                edit.rating = 0;
            }
            for i in 1..=5 {
                if ui
                    .selectable_label(edit.rating >= i, RichText::new("★").size(16.))
                    .clicked()
                {
                    edit.rating = i;
                }
            }
        });
        ui.checkbox(
            &mut edit.red,
            RichText::new("红色标签").color(Color32::LIGHT_RED),
        );
        ui.separator();
        ui.weak("开发预览版  ·  当前调整仅在本次运行保留");
        if before != edit {
            self.edits.insert(path, edit);
            if before.ev != edit.ev {
                self.request();
            } else {
                self.refresh();
            }
        }
    }
}

fn alt_pressed(input: &egui::InputState, key: Key) -> bool {
    input.events.iter().any(|event|matches!(event, egui::Event::Key{key:k,pressed:true,modifiers,..} if *k==key && modifiers.alt))
}

impl eframe::App for Workspace {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.receive(ctx);
        if let Some(path) = ctx.input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()))
        {
            self.open(path);
        }
        if !ctx.wants_keyboard_input() {
            let (left, right, grid, viewer) = ctx.input(|i| {
                (
                    i.key_pressed(Key::ArrowLeft),
                    i.key_pressed(Key::ArrowRight),
                    alt_pressed(i, Key::Num0),
                    alt_pressed(i, Key::Num9),
                )
            });
            if grid || viewer {
                self.grid = grid;
            }
            if (left || right)
                && let Some(i) = self
                    .visible
                    .iter()
                    .position(|v| Some(&v.path) == self.selected.as_ref())
            {
                let next = if left {
                    i.saturating_sub(1)
                } else {
                    (i + 1).min(self.visible.len() - 1)
                };
                self.select(Some(self.visible[next].path.clone()));
            }
        }
        if self.exporting && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.status = "等待当前导出结束后再关闭窗口".into();
        }
        egui::TopBottomPanel::top("bar").show(ctx, |ui| {
            ui.add_space(4.);
            ui.horizontal(|ui| {
                ui.label(RichText::new("NefKon").size(21.).color(GOLD).strong());
                ui.separator();
                ui.selectable_value(&mut self.grid, true, "缩略图网格");
                ui.selectable_value(&mut self.grid, false, "图像查看器");
                ui.separator();
                let input = ui.add(
                    egui::TextEdit::singleline(&mut self.dir)
                        .desired_width((ui.available_width() - 105.).max(160.)),
                );
                if ui.button("打开文件夹").clicked()
                    || input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
                {
                    self.open(self.dir.clone().into());
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                let mut changed = ui
                    .checkbox(&mut self.filter.pair, "合并 RAW + JPEG")
                    .changed();
                ui.separator();
                ui.label("筛选");
                changed |= ui.checkbox(&mut self.filter.red, "红标").changed();
                changed |= ui
                    .selectable_value(&mut self.filter.stars, Some(3), "三星")
                    .clicked();
                if ui.button("清除筛选").clicked() {
                    self.filter.stars = None;
                    self.filter.red = false;
                    changed = true;
                }
                if changed {
                    self.refresh();
                }
                ui.separator();
                ui.label(format!(
                    "{} 项   /   {} 个文件",
                    self.visible.len(),
                    self.files.len()
                ));
                if !self.grid {
                    ui.separator();
                    if ui.button("适合窗口").clicked() {
                        self.zoom = 1.;
                    }
                    ui.add(egui::Slider::new(&mut self.zoom, 1.0..=5.0).suffix("×"));
                }
            });
            ui.add_space(3.);
        });
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(&self.info);
                if !self.status.is_empty() {
                    ui.separator();
                    ui.colored_label(GOLD, &self.status);
                }
            });
        });
        egui::SidePanel::right("adjust")
            .default_width(284.)
            .min_width(252.)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.adjustment(ui));
            });
        if !self.grid {
            egui::TopBottomPanel::bottom("film")
                .exact_height(128.)
                .show(ctx, |ui| {
                    ui.add_space(6.);
                    self.gallery(ui, false);
                });
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(INK).inner_margin(12.))
            .show(ctx, |ui| {
                if self.visible.is_empty() {
                    ui.centered_and_justified(|ui| {
                        ui.label("没有匹配的照片。拖入照片文件夹或清除筛选。")
                    });
                } else if self.grid {
                    self.gallery(ui, true);
                } else if let Some(tex) = &self.canvas {
                    let available = ui.available_size();
                    let size: Vec2 = tex.size_vec2();
                    let shown = size * (available / size).min_elem() * self.zoom;
                    egui::ScrollArea::both().show(ui, |ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(shown.max(available), egui::Sense::hover());
                        ui.painter().image(
                            tex.id(),
                            egui::Rect::from_center_size(rect.center(), shown),
                            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                            Color32::WHITE,
                        );
                    });
                } else {
                    ui.centered_and_justified(|ui| {
                        if self.info.is_empty() {
                            ui.spinner();
                        } else {
                            ui.label(&self.info);
                        }
                    });
                }
            });
    }
}

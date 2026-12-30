//! Shared controls for the filmstrip, gallery and detached browser.
use super::*;

pub(super) struct GalleryUi {
    pub(super) names: bool,
    pub(super) reviews: bool,
    pub(super) formats: bool,
    pub(super) columns: usize,
    pub(super) page: usize,
    pub(super) align_page: bool,
}

impl Default for GalleryUi {
    fn default() -> Self {
        Self {
            names: true,
            reviews: true,
            formats: true,
            columns: 1,
            page: 1,
            align_page: false,
        }
    }
}

impl GalleryUi {
    pub(super) fn menu(&mut self, ui: &mut Ui) {
        ui.menu_button("显示缩略图信息", |ui| {
            super::motion::popup_entry(ui);
            ui.checkbox(&mut self.names, "文件名称");
            ui.checkbox(&mut self.reviews, "评级和颜色标签");
            ui.checkbox(&mut self.formats, "文件格式");
            ui.separator();
            if ui.button("恢复默认缩略图信息").clicked() {
                self.names = true;
                self.reviews = true;
                self.formats = true;
                ui.close();
            }
        });
    }

    fn offset(&self, key: Key, grid: bool, has_gallery: bool) -> isize {
        let page = if has_gallery { self.page } else { 1 } as isize;
        match key {
            Key::Home => isize::MIN,
            Key::End => isize::MAX,
            Key::PageUp => -page,
            Key::PageDown => page,
            Key::ArrowUp if grid => -(self.columns as isize),
            Key::ArrowDown if grid => self.columns as isize,
            Key::ArrowLeft => -1,
            Key::ArrowRight => 1,
            _ => 0,
        }
    }
}

fn thumbnail_opacity(ctx: &Context, path: &Path, ready: bool) -> f32 {
    let arriving = super::motion::bounded_progress(
        ctx,
        egui::Id::new("gallery-thumb-arrival"),
        egui::Id::new((ctx.viewport_id(), path)),
        ready,
        super::motion::Token::Image,
    );
    0.64 + 0.36 * arriving
}

impl Workspace {
    pub(super) fn browser_panel(&mut self, ui: &mut Ui) {
        if self.visible.is_empty() {
            self.empty_gallery(ui);
        } else {
            self.gallery(ui, GalleryLayout::Grid);
        }
    }

    pub(super) fn empty_gallery(&mut self, ui: &mut Ui) {
        let kind = if self.browser.progress().is_some() {
            0
        } else if self.status.starts_with("无法打开目录") {
            1
        } else if self.filter.active() && !self.files.is_empty() {
            2
        } else if self.active_album.is_some() {
            3
        } else {
            4
        };
        let animation = super::motion::reveal(
            ui.ctx(),
            egui::Id::new(("gallery-empty", ui.ctx().viewport_id())),
            egui::Id::new(kind),
            super::motion::Token::Page,
        );
        ui.scope(|ui| {
            ui.multiply_opacity(0.72 + 0.28 * animation);
            if let Some((processed, total)) = self.browser.progress() {
                ui.add_space((ui.available_height() * 0.5 - 28.).max(0.));
                ui.vertical_centered(|ui| {
                    ui.label(format!("正在读取照片记录  {processed} / {total}"));
                    let (bar, _) = ui.allocate_exact_size(
                        vec2(ui.available_width().clamp(1., 235.), 3.),
                        egui::Sense::hover(),
                    );
                    ui.painter().rect_filled(bar, 1., Color32::from_gray(64));
                    let mut fill = bar;
                    fill.max.x = bar.left() + bar.width() * processed as f32 / total.max(1) as f32;
                    ui.painter().rect_filled(fill, 1., ACCENT);
                });
                return;
            }
            let filtered = self.filter.active() && !self.files.is_empty();
            ui.add_space((ui.available_height() * 0.5 - 24.).max(0.));
            ui.vertical_centered(|ui| {
                if self.status.starts_with("无法打开目录") {
                    ui.colored_label(ACCENT, &self.status);
                    if ui.button("选择其他文件夹…").clicked() {
                        self.request_folder_picker(ui.ctx());
                    }
                } else if filtered {
                    ui.label("没有符合当前筛选条件的照片。");
                    if ui.button("清除筛选并显示全部").clicked() {
                        self.clear_filters();
                    }
                } else if self.active_album.is_some() {
                    ui.label("相册中没有照片。");
                } else {
                    ui.label("未选择要查看的文件。");
                    ui.label("选择子文件夹，或拖入照片文件夹。");
                }
            });
        });
    }

    pub(super) fn gallery_keys(&mut self, ctx: &Context, detached: bool) {
        if ctx.wants_keyboard_input() || egui::Popup::is_any_open(ctx) || self.visible.is_empty() {
            return;
        }
        let grid = self.grid || detached;
        let has_gallery = grid || self.has_gallery();
        let step = ctx.input_mut(|i| {
            if !i.modifiers.is_none() {
                return None;
            }
            [
                Key::Home,
                Key::End,
                Key::PageUp,
                Key::PageDown,
                Key::ArrowUp,
                Key::ArrowDown,
                Key::ArrowLeft,
                Key::ArrowRight,
            ]
            .into_iter()
            .find(|&key| {
                let n = self.gallery_ui.offset(key, grid, has_gallery);
                n != 0 && i.consume_key(egui::Modifiers::NONE, key)
            })
        });
        if let Some(key) = step {
            self.gallery_jump(key, detached);
        }
    }

    fn has_gallery(&self) -> bool {
        self.grid
            || self.monitors.open(monitors::Role::Browser)
            || (self.show_strip && !self.full_frame)
    }

    pub(super) fn gallery_jump(&mut self, key: Key, detached: bool) {
        let step = self
            .gallery_ui
            .offset(key, self.grid || detached, self.has_gallery());
        self.step_photo(step);
        self.gallery_ui.align_page = self.reveal_selected
            && self.has_gallery()
            && matches!(key, Key::PageDown | Key::PageUp);
    }

    pub(super) fn list_heading(&self) -> String {
        let mut columns = vec!["文件名"];
        if self.gallery_ui.formats {
            columns.push("类型");
        }
        if self.gallery_ui.reviews {
            columns.extend(["评级", "标签"]);
        }
        columns.join("    /    ")
    }

    pub(super) fn thumbnail_image(&self, ui: &Ui, path: &Path, area: egui::Rect) {
        let p = ui.painter_at(area);
        let texture = self.thumbs.get(path);
        let opacity = thumbnail_opacity(ui.ctx(), path, texture.is_some());
        if let Some(texture) = texture {
            let size = texture.size_vec2();
            let bounds =
                egui::Rect::from_center_size(area.center(), size * (area.size() / size).min_elem());
            p.image(
                texture.id(),
                bounds,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                Color32::from_white_alpha((255. * opacity).round() as u8),
            );
            let image = ui.interact(
                bounds,
                ui.id().with(("thumbnail", path)),
                egui::Sense::hover(),
            );
            image.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Image,
                    true,
                    format!("缩略图 {}", name(path)),
                )
            });
        } else {
            let failed = self.thumbs.failed(path);
            p.rect_filled(area, 1., Color32::from_gray(26));
            let label = if failed { "读取失败" } else { "•••" };
            p.text(
                area.center(),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(11.),
                if failed {
                    Color32::LIGHT_GRAY
                } else {
                    Color32::from_gray(102)
                },
            );
            if failed {
                let warning =
                    ui.interact(area, ui.id().with(("failed", path)), egui::Sense::hover());
                warning.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Image,
                        false,
                        format!("缩略图读取失败 {}", name(path)),
                    )
                });
                warning.on_hover_text("无法读取缩略图，检查文件后按 F5 刷新");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn thumbnail_arrival_fades_only_after_observed_loading() {
        let ctx = Context::default();
        if super::super::motion::reduced_motion(&ctx) {
            return;
        }
        let frame = |time, ready| {
            let mut loading = 0.;
            let mut cached = 0.;
            let _ = ctx.run(
                egui::RawInput {
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    loading = thumbnail_opacity(ctx, Path::new("synthetic-loading.png"), ready);
                    cached = thumbnail_opacity(ctx, Path::new("synthetic-cached.png"), true);
                },
            );
            (loading, cached)
        };
        let (old, cached) = frame(1., false);
        assert!((old - 0.64).abs() < 0.001);
        assert_eq!(cached, 1.);
        let (start, cached) = frame(1.03, true);
        assert!((start - old).abs() < 0.001);
        assert_eq!(cached, 1.);
        let (mid, cached) = frame(1.10, true);
        assert!(mid > start && mid < 1.);
        assert_eq!(cached, 1.);
        assert_eq!(frame(1.35, true), (1., 1.));
        assert_eq!(frame(1.8, true), (1., 1.));
    }
    #[test]
    fn keyboard_moves_by_visible_rows_and_respects_modifiers() {
        let ctx = Context::default();
        let mut ws = Workspace::new(&ctx, "missing-test-folder".into(), Mode::Independent, None);
        ws.visible = (0..1000)
            .map(|n| Item {
                path: PathBuf::from(format!("missing-test-folder/{n}.jpg")),
                jpeg: None,
            })
            .collect();
        ws.grid = true;
        ws.selected = Some(ws.visible[0].path.clone());
        ws.gallery_ui.columns = 4;
        ws.gallery_ui.page = 16;
        for (key, modifiers, index) in [
            (Key::ArrowDown, egui::Modifiers::NONE, 4),
            (Key::PageDown, egui::Modifiers::NONE, 20),
            (Key::PageUp, egui::Modifiers::NONE, 4),
            (Key::End, egui::Modifiers::SHIFT, 4),
            (Key::End, egui::Modifiers::NONE, 999),
            (Key::Home, egui::Modifiers::NONE, 0),
        ] {
            let input = egui::RawInput {
                modifiers,
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| ws.gallery_keys(ctx, false));
            assert_eq!(ws.selected.as_ref(), Some(&ws.visible[index].path));
        }
    }

    #[test]
    fn gallery_keys_obey_grid_width_and_viewer_without_strip() {
        let gallery = GalleryUi {
            columns: 6,
            page: 24,
            ..Default::default()
        };
        assert_eq!(gallery.offset(Key::ArrowDown, true, true), 6);
        assert_eq!(gallery.offset(Key::ArrowDown, false, true), 0);
        assert_eq!(gallery.offset(Key::PageUp, true, true), -24);
        assert_eq!(gallery.offset(Key::PageDown, false, false), 1);
        assert_eq!(
            42usize.saturating_add_signed(gallery.offset(Key::Home, true, true)),
            0
        );
        assert_eq!(
            42usize
                .saturating_add_signed(gallery.offset(Key::End, true, true))
                .min(9999),
            9999
        );
    }
}

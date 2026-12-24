//! Desktop menu actions use the same gallery, view and edit state as the toolbars.
use super::*;

const COMMANDS: [(CommandIcon, &str); 8] = [
    (CommandIcon::Import, "导入"),
    (CommandIcon::PictureControl, "自定义优化校准"),
    (CommandIcon::PixelShift, "像素变化合并"),
    (CommandIcon::Video, "普通视频信息"),
    (CommandIcon::External, "其他应用"),
    (CommandIcon::Slides, "幻灯片"),
    (CommandIcon::Print, "打印"),
    (CommandIcon::Export, "导出"),
];

fn action(ui: &mut Ui, enabled: bool, label: &str) -> bool {
    let response = ui.add_enabled(enabled, egui::Button::new(label));
    if response.clicked() && components::first_action(ui.ctx(), response.id) {
        ui.close();
        return true;
    }
    false
}

impl Workspace {
    pub(super) fn command_bar(&mut self, ui: &mut Ui) {
        let mut draw = |ui: &mut Ui, (command, label)| {
            if self.hidden_commands.contains(&command) {
                return;
            }
            let enabled = match command {
                CommandIcon::PixelShift | CommandIcon::PictureControl => false,
                CommandIcon::Import | CommandIcon::Video => true,
                CommandIcon::Slides => !self.visible.is_empty(),
                _ => self.selected.is_some(),
            };
            if command_icon(ui, command, label, enabled) {
                match command {
                    CommandIcon::Import => self.utility.import(&self.current_dir),
                    CommandIcon::Export => self.utility.export(&self.current_dir),
                    CommandIcon::Print => self.utility.print(&self.current_dir),
                    CommandIcon::Slides => self.utility.slideshow(),
                    CommandIcon::Video => self.utility.video_info(),
                    CommandIcon::External => {
                        if let Some(p) = self.selected.as_deref() {
                            self.utility.external(p);
                        }
                    }
                    CommandIcon::PixelShift | CommandIcon::PictureControl => {}
                }
            }
        };
        draw(ui, COMMANDS[0]);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            for &item in COMMANDS[1..].iter().rev() {
                draw(ui, item);
            }
        });
    }

    fn window_menu(&mut self, ctx: &Context, ui: &mut Ui) {
        ui.checkbox(&mut self.show_navigation, "显示浏览器板块");
        ui.checkbox(&mut self.show_inspector, "显示调整/信息板块");
        ui.separator();
        ui.add_enabled_ui(self.show_navigation, |ui| {
            ui.checkbox(&mut self.show_navigator, "显示导航窗口");
            ui.checkbox(&mut self.show_favorites, "显示收藏夹");
            ui.checkbox(&mut self.show_albums, "显示相册");
        });
        ui.add_enabled_ui(self.show_inspector, |ui| {
            ui.checkbox(&mut self.histogram_open, "显示直方图");
        });
        ui.separator();
        ui.checkbox(&mut self.show_toolbar, "工具栏显示");
        ui.menu_button("自定义工具栏", |ui| {
            for (kind, label) in COMMANDS {
                let mut shown = !self.hidden_commands.contains(&kind);
                let cb = ui.checkbox(&mut shown, label);
                cb.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::Checkbox,
                        true,
                        shown,
                        format!("工具栏 {label}"),
                    )
                });
                if cb.changed() {
                    if shown {
                        self.hidden_commands.retain(|v| *v != kind);
                    } else {
                        self.hidden_commands.push(kind);
                    }
                }
            }
            ui.separator();
            if action(ui, !self.hidden_commands.is_empty(), "恢复默认工具栏") {
                self.hidden_commands.clear();
            }
        });
        ui.separator();
        ui.label("组件外观");
        for (style, label) in [
            (Appearance::Reference, "工坊布局"),
            (Appearance::Studio, "NefKon 现代工作区"),
            (Appearance::Classic, "工坊参照工作区"),
        ] {
            if ui
                .selectable_label(components::mode(ctx) == style, label)
                .clicked()
            {
                if style == Appearance::Classic {
                    self.tool_search.clear();
                    components::set_filter(ctx, "");
                }
                components::set_mode(ctx, style);
                ui.close();
            }
        }
    }

    fn edit_menu(&mut self, ui: &mut Ui) {
        let history = self.selected.as_ref().and_then(|p| self.history.get(p));
        let undo = history.is_some_and(|h| !h.undo.is_empty());
        let redo = history.is_some_and(|h| !h.redo.is_empty());
        if action(ui, undo, "撤销调整    Ctrl+Z") {
            self.history_step(false);
        }
        if action(ui, redo, "重做调整    Ctrl+Y") {
            self.history_step(true);
        }
        ui.separator();
        let any = !self.visible.is_empty();
        if action(ui, any, "全选 Ctrl+A") {
            self.mark_all();
        }
        if action(ui, self.selected.is_some(), "取消所有选择") {
            self.marked.clear();
            self.select(None);
        }
        if action(ui, any, "反转选择 Ctrl+I") {
            self.mark_invert();
        }
        ui.add_enabled_ui(any, |ui| {
            ui.menu_button("按文件类型选择", |ui| {
                for format in [
                    catalog::FileFormat::Raw,
                    catalog::FileFormat::Jpeg,
                    catalog::FileFormat::Tiff,
                    catalog::FileFormat::Png,
                ] {
                    if action(ui, true, format.label()) {
                        self.mark_matching(|item, _| format.matches(&item.path));
                    }
                }
                if action(ui, true, "RAW 和 JPEG 对") {
                    self.mark_matching(|item, _| item.jpeg.is_some());
                }
            });
            ui.menu_button("按评级选择", |ui| {
                for rating in 0..=5 {
                    let label = if rating == 0 {
                        "未评级".into()
                    } else {
                        format!("{rating} 星")
                    };
                    if action(ui, true, &label) {
                        self.mark_matching(|_, edits| edits.rating == rating);
                    }
                }
            });
            ui.menu_button("按标签选择", |ui| {
                for (label, red) in [("无标签", false), ("红色", true)] {
                    if action(ui, true, label) {
                        self.mark_matching(|_, edits| edits.red == red);
                    }
                }
            });
        });
        ui.separator();
        if action(ui, true, "选项 Ctrl+K") {
            self.preference_dialog = true;
        }
    }

    pub(super) fn reload_gallery(&mut self, ctx: &Context) {
        let recursive = self.browser.recursive();
        if !self.flush() {
            return;
        }
        if recursive {
            self.start_subfolders(ctx, true);
            return;
        }
        let selected = self.selected.clone();
        let filter = self.filter.clone();
        let marked = self.marked.clone();
        if let Some(album) = self.active_album.clone() {
            self.open_album(&album);
        } else {
            self.open(self.current_dir.clone());
        }
        self.filter = filter;
        self.marked = marked;
        self.refresh();
        if let Some(path) = selected
            && self.visible.iter().any(|i| i.path == path)
            && self.selected.as_ref() != Some(&path)
        {
            self.select(Some(path));
        }
    }

    fn view_menu(&mut self, ctx: &Context, ui: &mut Ui) {
        let index = self
            .visible
            .iter()
            .position(|v| self.selected.as_ref() == Some(&v.path));
        if action(ui, index.is_some_and(|i| i > 0), "上一项    ←") {
            self.step_photo(-1);
        }
        if action(
            ui,
            index.is_some_and(|i| i + 1 < self.visible.len()),
            "下一项    →",
        ) {
            self.step_photo(1);
        }
        ui.separator();
        ui.menu_button("查看器", |ui| {
            for mode in [
                ViewMode::Grid,
                ViewMode::List,
                ViewMode::Single,
                ViewMode::Two,
                ViewMode::Four,
                ViewMode::BeforeAfter,
            ] {
                let label = match mode {
                    ViewMode::Grid => "缩略图网格    Alt+0",
                    ViewMode::Single => "图像查看器    Alt+9",
                    _ => mode.name(),
                };
                if ui
                    .selectable_label(self.current_view() == mode, label)
                    .clicked()
                {
                    self.set_view(mode);
                    ui.close();
                }
            }
        });
        ui.menu_button("胶片显示窗格", |ui| {
            ui.checkbox(&mut self.show_strip, "显示胶片");
            ui.selectable_value(&mut self.strip_vertical, true, "左侧胶片");
            ui.selectable_value(&mut self.strip_vertical, false, "底部胶片");
        });
        if action(ui, true, "全屏 F") {
            self.toggle_full_frame(ctx);
        }
        ui.separator();
        ui.menu_button("缩略图尺寸", |ui| {
            for (label, size) in [("小", 100.), ("中", 170.), ("大", 240.)] {
                ui.selectable_value(&mut self.thumb_size, size, label);
            }
        });
        ui.menu_button("排序", |ui| {
            for order in [
                catalog::Sort::NameAsc,
                catalog::Sort::NameDesc,
                catalog::Sort::Newest,
                catalog::Sort::Oldest,
                catalog::Sort::Rating,
            ] {
                if ui
                    .selectable_value(&mut self.filter.sort, order, order.label())
                    .changed()
                {
                    self.refresh();
                }
            }
        });
        if ui
            .checkbox(&mut self.filter.pair, "将 RAW 和 JPEG 对显示为单个图像")
            .changed()
        {
            self.refresh();
        }
        ui.separator();
        ui.add_enabled_ui(index.is_some() && !self.grid, |ui| {
            ui.menu_button("缩放比率", |ui| {
                if action(ui, true, "适合窗口") {
                    self.fit_view();
                }
                if action(ui, true, "100% 原尺寸") {
                    self.native_view();
                }
                if action(ui, true, "放大") {
                    self.adjust_zoom(1.25);
                }
                if action(ui, true, "缩小") {
                    self.adjust_zoom(0.8);
                }
            });
            ui.checkbox(&mut self.show_overlay, "显示信息");
            if ui.checkbox(&mut self.histogram_open, "直方图").changed() && self.histogram_open {
                self.show_inspector = true;
            }
        });
        ui.menu_button("筛选", |ui| {
            if ui.checkbox(&mut self.filter.red, "仅红标").changed() {
                self.refresh();
            }
            for n in 0..=5 {
                if ui
                    .selectable_value(&mut self.filter.stars, Some(n), format!("仅 {n} 星"))
                    .changed()
                {
                    self.refresh();
                }
            }
            if action(ui, true, "清除筛选") {
                self.clear_filters();
            }
        });
        ui.menu_button("图像查看器选项", |ui| {
            ui.checkbox(&mut self.show_focus, "对焦区域");
            ui.checkbox(&mut self.show_grid, "参考网格");
        });
        ui.separator();
        if action(ui, true, "刷新    F5") {
            self.reload_gallery(ctx);
        }
    }

    pub(super) fn clear_filters(&mut self) {
        self.filter.red = false;
        self.filter.stars = None;
        self.filter.search.clear();
        self.filter.format = catalog::FileFormat::All;
        self.refresh();
    }

    pub(super) fn save_as_current(&mut self) {
        if self.marked.len() <= 1
            && let Some(path) = self.selected.as_ref()
            && self.snapshots.contains_key(path)
        {
            self.utility
                .save_as(path, self.edits.get(path).copied().unwrap_or_default());
        }
    }
    fn file_menu(&mut self, ctx: &Context, ui: &mut Ui) {
        let selected = self.selected.is_some();
        let raw = self.selected.as_deref().is_some_and(decode::is_raw);
        if action(ui, true, "传输照片…") {
            self.utility.import(&self.current_dir);
        }
        if action(ui, true, "普通视频信息…") {
            self.utility.video_info();
        }
        if action(ui, selected, "打开方式…")
            && let Some(path) = self.selected.as_deref()
        {
            self.utility.external(path);
        }
        if action(ui, selected && self.marked.len() <= 1, "重命名照片 F2") {
            self.rename_current();
        }
        ui.separator();
        if action(ui, selected && !self.dirty.is_empty(), "保存调整    Ctrl+S") {
            self.flush();
        }
        if action(
            ui,
            self.marked.len() <= 1
                && self
                    .selected
                    .as_ref()
                    .is_some_and(|p| self.snapshots.contains_key(p)),
            "另存为…    Ctrl+Shift+S",
        ) {
            self.save_as_current();
        }
        if action(ui, true, "导出… Ctrl+E") {
            self.export_dialog = true;
        }
        if action(ui, true, "高级导出设置…") {
            self.utility.export(&self.current_dir);
        }
        if action(ui, raw, "导出当前 JPEG") {
            self.export_selected("jpg");
        }
        if action(ui, raw, "导出当前 RGB16 TIFF") {
            self.export_selected("tif");
        }
        ui.separator();
        let setup = action(ui, true, "页面设置    Ctrl+Shift+P");
        let print = action(ui, selected, "打印    Ctrl+P");
        if setup || print {
            self.utility.print(&self.current_dir);
        }
        ui.separator();
        if action(ui, true, "打开照片或文件夹") {
            self.request_directory_input(ctx);
        }
        if action(ui, true, "退出    Ctrl+Q") {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    pub(super) fn rename_current(&mut self) {
        if self.marked.len() <= 1
            && self.flush()
            && let Some(p) = self.selected.as_deref()
        {
            self.utility.rename(p);
        }
    }

    pub(super) fn menu_bar(&mut self, ctx: &egui::Context, ui: &mut Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            if components::reference(ctx) {
                ui.spacing_mut().item_spacing.x = 4.;
            }
            ui.menu_button("文件(F)", |ui| self.file_menu(ctx, ui));
            ui.menu_button("编辑(E)", |ui| self.edit_menu(ui));
            ui.menu_button("浏览器(B)", |ui| self.browser_menu(ui));
            ui.menu_button("图像(I)", |ui| {
                let can_rotate = self.can_rotate();
                for (label, steps) in [
                    ("顺时针旋转 90°    Ctrl+R", 1),
                    ("逆时针旋转 90°    Ctrl+Shift+R", 3),
                    ("旋转 180°", 2),
                ] {
                    if action(ui, can_rotate, label) {
                        self.rotate_selected(ctx, steps);
                    }
                }
                ui.separator();
                ui.add_enabled_ui(self.selected.is_some(), |ui| {
                    ui.menu_button("设置选中照片评级", |ui| {
                        for n in 0..=5 {
                            if action(ui, true, &format!("{n} 星")) {
                                self.set_review(ctx, Some(n), None);
                            }
                        }
                    });
                    ui.menu_button("选择标签", |ui| {
                        if action(ui, true, "无标签") {
                            self.set_review(ctx, None, Some(false));
                        }
                        if action(ui, true, "红色") {
                            self.set_review(ctx, None, Some(true));
                        }
                    });
                    if action(ui, true, "保护选中照片") {
                        self.set_protected(ctx, true);
                    }
                    if action(ui, true, "解除选中保护") {
                        self.set_protected(ctx, false);
                    }
                    ui.separator();
                    self.album_menu(ui);
                });
                if action(ui, !self.visible.is_empty(), "幻灯片…") {
                    self.utility.slideshow();
                }
                if action(
                    ui,
                    self.reference.is_some() || self.canvas.is_some(),
                    "固定或退出对比",
                ) {
                    self.pin_reference();
                }
            });
            ui.add_enabled_ui(self.selected.as_deref().is_some_and(decode::is_raw), |ui| {
                ui.menu_button("调整(A)", |ui| {
                    if action(ui, true, "复制所有调整 Ctrl+Shift+C")
                        && let Some(p) = &self.selected
                    {
                        self.clipboard = self.edits.get(p).copied().map(|e| e.appearance());
                    }
                    if action(
                        ui,
                        self.clipboard.is_some(),
                        "粘贴调整到选中照片 Ctrl+Shift+V",
                    ) {
                        self.paste_adjustments(ctx);
                    }
                    if action(ui, true, "打开调整面板") {
                        self.show_inspector = true;
                        self.inspector = Inspector::Adjust;
                    }
                    if action(ui, !self.dirty.is_empty(), "保存独立配方") {
                        self.flush();
                    }
                });
            });
            ui.menu_button("显示(V)", |ui| self.view_menu(ctx, ui));
            ui.menu_button("窗口(W)", |ui| self.window_menu(ctx, ui));
            ui.menu_button("帮助(H)", |ui| {
                ui.label("NefKon · 独立 Rust 试用版");
                ui.label("帮助: README.md");
                ui.weak("不具备尼康原厂全部功能或像素一致性");
            });
        });
    }

    fn album_menu(&mut self, ui: &mut Ui) {
        ui.menu_button("添加选中照片到相册", |ui| {
            let names = self
                .album_book
                .albums
                .iter()
                .map(|a| a.name.clone())
                .collect::<Vec<_>>();
            for n in names {
                if ui.button(&n).clicked() {
                    let paths = self.marked_paths();
                    if let Ok(count) = self.album_book.add(&n, &paths)
                        && self.save_albums()
                    {
                        self.status = format!("已添加 {count} 张到相册 {n}");
                    }
                    ui.close();
                }
            }
        });
        if let Some(a) = self.active_album.clone()
            && ui.button("从当前相册移除选中（不删照片）").clicked()
        {
            let paths = self.marked_paths();
            if self.album_book.remove(&a, &paths).is_ok() && self.save_albums() {
                self.open_album(&a);
            }
            ui.close();
        }
    }
}

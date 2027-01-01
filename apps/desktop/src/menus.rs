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

pub(super) fn action(ui: &mut Ui, enabled: bool, label: &str) -> bool {
    let response = menu_style::command(ui, enabled, label);
    if response.clicked() && components::first_action(ui.ctx(), response.id) {
        ui.close();
        return true;
    }
    false
}

// Each row has separate caption and shortcut columns. Keep the same accessible
// names in all three workspaces, including when a command is disabled.
struct FileRows {
    modern: bool,
    reference: bool,
    width: f32,
    scale: f32,
}

impl FileRows {
    fn begin(ui: &mut Ui, modern: bool) -> Self {
        let reference = !modern && components::reference(ui.ctx());
        let scale = 0.8 * (ui.ctx().content_rect().height() / 450.).clamp(0.75, 1.);
        let width = 248.;
        if reference {
            ui.set_min_width(width);
            ui.spacing_mut().item_spacing.y = 0.;
            ui.spacing_mut().interact_size.y = 27.4 * scale;
            ui.add_space(-1.2);
            let origin = ui.cursor().min;
            let rect = egui::Rect::from_min_max(
                origin - vec2(6., 1.2),
                origin + vec2(width + 5., 488. * scale),
            );
            ui.painter().rect_filled(rect, 0., Color32::from_gray(62));
            ui.painter().rect_stroke(
                rect,
                0.,
                (1., Color32::LIGHT_GRAY),
                egui::StrokeKind::Inside,
            );
        }
        Self {
            modern,
            reference,
            width,
            scale,
        }
    }

    fn separator(&self, ui: &mut Ui) {
        if !self.reference {
            ui.separator();
            return;
        }
        let (r, _) =
            ui.allocate_exact_size(vec2(self.width, 7.45 * self.scale), egui::Sense::hover());
        ui.painter().line_segment(
            [
                r.left_center() + vec2(7.6, 0.),
                r.right_center() - vec2(2., 0.),
            ],
            (1.5, Color32::from_gray(242)),
        );
    }

    fn item(
        &self,
        ui: &mut Ui,
        enabled: bool,
        caption: &str,
        shortcut: &str,
        accessible: &str,
    ) -> bool {
        if !self.reference {
            return action(ui, enabled, accessible);
        }
        let (rect, response) = ui.allocate_exact_size(
            vec2(self.width, 27.4 * self.scale),
            if enabled {
                egui::Sense::click()
            } else {
                egui::Sense::hover()
            },
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                enabled,
                platform::shortcut(accessible).as_ref(),
            )
        });
        let p = ui.painter();
        let state = components::control_motion(ui, &response, false);
        if enabled && state.emphasis() > 0.001 {
            p.rect_filled(
                rect,
                2.,
                state.background(
                    Color32::TRANSPARENT,
                    Color32::from_gray(89),
                    Color32::from_gray(74),
                ),
            );
        }
        state.focus_ring(ui, rect, 2., ui.visuals().selection.stroke.color);
        let color = Color32::from_gray(if enabled { 248 } else { 116 });
        let font = egui::FontId::proportional(17.8 * self.scale);
        p.text(
            rect.left_center() + vec2(24., 0.),
            egui::Align2::LEFT_CENTER,
            caption,
            font.clone(),
            color,
        );
        if !shortcut.is_empty() {
            p.text(
                rect.right_center() - vec2(3., 0.),
                egui::Align2::RIGHT_CENTER,
                platform::shortcut(shortcut).as_ref(),
                font,
                color,
            );
        }
        if enabled && response.clicked() && components::first_action(ui.ctx(), response.id) {
            ui.close();
            return true;
        }
        false
    }

    fn pending(&self, ui: &mut Ui, caption: &str, reason: &str) {
        if !self.reference {
            return;
        }
        self.item(ui, false, caption, "", caption);
        let rect = ui.min_rect();
        let region = egui::Rect::from_min_max(
            egui::pos2(rect.left(), rect.bottom() - 27.4 * self.scale),
            rect.right_bottom(),
        );
        ui.interact(region, ui.id().with(caption), egui::Sense::hover())
            .on_hover_text(reason);
    }
}

impl Workspace {
    pub(super) fn command_bar(&mut self, ui: &mut Ui) {
        let modern = components::modern_menus(ui.ctx());
        let icons = self.icons_only || (modern && ui.available_width() < 780.);
        if modern {
            ui.spacing_mut().item_spacing.x = 3.;
        }
        if components::studio(ui.ctx()) {
            self.studio_bar(ui, &COMMANDS);
            return;
        }
        self.draw_command(ui, COMMANDS[0], icons, modern);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            for &item in COMMANDS[1..].iter().rev() {
                self.draw_command(ui, item, icons, modern);
            }
            if modern
                && ui.available_width() > 160.
                && let Some(path) = &self.selected
            {
                menu_style::filename(ui, path, self.dirty.contains(path));
            }
        });
    }

    pub(super) fn draw_command(
        &mut self,
        ui: &mut Ui,
        (command, label): (CommandIcon, &str),
        icons: bool,
        modern: bool,
    ) {
        if self.hidden_commands.contains(&command)
            || matches!(
                command,
                CommandIcon::PictureControl | CommandIcon::PixelShift
            )
        {
            return;
        }
        let enabled = match command {
            CommandIcon::PixelShift | CommandIcon::PictureControl => false,
            CommandIcon::Import | CommandIcon::Video => true,
            CommandIcon::Slides => !self.visible.is_empty(),
            _ => self.selected.is_some(),
        };
        let clicked = if modern {
            menu_style::tool(ui, command, label, enabled, icons)
        } else {
            command_icon(ui, command, label, enabled, self.icons_only)
        };
        if clicked {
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
    }

    fn window_menu(&mut self, ctx: &Context, ui: &mut Ui) {
        self.desktop_menu(ui);
        ui.separator();
        if ui_scale::floating_panels(ctx) {
            for (panel, label) in [
                (FloatingPanel::Navigation, "显示浏览器板块"),
                (FloatingPanel::Inspector, "显示调整/信息板块"),
            ] {
                if action(ui, true, label) {
                    self.floating_panel = Some(panel);
                }
            }
        } else {
            let nav = ui.checkbox(&mut self.show_navigation, "显示浏览器板块");
            if nav.changed() && self.show_navigation && ui_scale::single_panel(ctx) {
                self.show_inspector = false;
            }
            ui.checkbox(&mut self.show_inspector, "显示调整/信息板块");
        }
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
        if ui.checkbox(&mut self.show_toolbar, "工具栏显示").changed() {
            self.save_toolbar_state();
        }
        #[cfg(target_os = "macos")]
        let mac_studio = components::studio(ctx);
        #[cfg(not(target_os = "macos"))]
        let mac_studio = false;
        #[cfg(target_os = "macos")]
        if mac_studio && action(ui, self.show_toolbar, "自定义工具栏…") {
            self.mac_chrome.native.customize();
        }
        if !mac_studio {
            ui.menu_button("自定义工具栏", |ui| {
                motion::popup_entry(ui);
                if ui.checkbox(&mut self.icons_only, "仅图标").changed() {
                    self.save_toolbar_state();
                }
                ui.separator();
                for (kind, label) in COMMANDS {
                    if matches!(kind, CommandIcon::PictureControl | CommandIcon::PixelShift) {
                        continue;
                    }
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
        }
        ui.separator();
        if ui.button("调整工具组织设置…").clicked() {
            self.open_settings(ctx);
            ui.close();
        }
        ui.weak("界面外观");
        for (style, label) in [
            (Appearance::Reference, "工坊外观"),
            (Appearance::Studio, "NefKon"),
            (Appearance::Classic, "经典外观"),
        ] {
            if ui
                .selectable_label(components::mode(ctx) == style, label)
                .clicked()
            {
                self.set_workspace_appearance(ctx, style);
                ui.close();
            }
        }
    }

    fn edit_menu(&mut self, ui: &mut Ui) {
        self.retry_batch_ui(ui);
        if action(
            ui,
            self.selected.is_some() && self.marked.len() <= 1,
            "核对尼康旁文件…",
        ) {
            self.open_sidecar_review();
        }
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
                motion::popup_entry(ui);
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
            if action(ui, !self.visible.is_empty(), "连拍审片工作台…") {
                self.open_culling(ui.ctx());
            }
            if action(ui, true, "组合选择照片…") {
                self.review_selection = Some(Filter::default());
            }
            ui.menu_button("按评级选择", |ui| {
                motion::popup_entry(ui);
                if action(ui, true, "待删除") {
                    self.mark_matching(|_, e| e.rating == -1);
                }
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
                motion::popup_entry(ui);
                for (id, label) in review::LABELS.into_iter().enumerate() {
                    if action(ui, true, label) {
                        self.mark_matching(|_, edits| edits.label == id as u8);
                    }
                }
            });
        });
        ui.separator();
        if action(ui, true, "设置 Ctrl+K") {
            self.open_settings(ui.ctx());
        }
    }

    pub(super) fn reload_gallery(&mut self, ctx: &Context) {
        let recursive = self.browser.recursive();
        if self.browser.opening() || !self.flush() {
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
            let preserved = self.opened_dot_photos();
            self.list_directory_preserving(self.current_dir.clone(), None, preserved);
        }
        self.filter = filter;
        if self.browser.opening() {
            self.browser.restore_after_open(&selected, &marked);
            return;
        }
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
        ui.menu_button("界面缩放", |ui| {
            motion::popup_entry(ui);
            self.scale_choices(ui);
        });
        ui.separator();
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
        ui.menu_button("快速定位", |ui| {
            motion::popup_entry(ui);
            for (label, key) in [
                ("第一项    Home", Key::Home),
                ("上一页    Page Up", Key::PageUp),
                ("下一页    Page Down", Key::PageDown),
                ("最后一项    End", Key::End),
            ] {
                let enabled = index.is_some_and(|i| {
                    if matches!(key, Key::Home | Key::PageUp) {
                        i > 0
                    } else {
                        i + 1 < self.visible.len()
                    }
                });
                if action(ui, enabled, label) {
                    self.gallery_jump(key, false);
                }
            }
        });
        ui.menu_button("查看器", |ui| {
            motion::popup_entry(ui);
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
                if menu_style::button(ui, true, label, Some(self.current_view() == mode)).clicked()
                {
                    self.set_view(mode);
                    ui.close();
                }
            }
        });
        ui.menu_button("胶片显示窗格", |ui| {
            motion::popup_entry(ui);
            ui.checkbox(&mut self.show_strip, "显示胶片");
            ui.selectable_value(&mut self.strip_vertical, true, "左侧胶片");
            ui.selectable_value(&mut self.strip_vertical, false, "底部胶片");
        });
        if action(ui, true, "全屏 F") {
            self.toggle_full_frame(ctx);
        }
        ui.separator();
        ui.menu_button("缩略图尺寸", |ui| {
            motion::popup_entry(ui);
            for (label, size) in [("小", 100.), ("中", 170.), ("大", 240.)] {
                ui.selectable_value(&mut self.thumb_size, size, label);
            }
        });
        ui.menu_button("排序", |ui| {
            motion::popup_entry(ui);
            for order in catalog::Sort::ALL {
                if ui
                    .selectable_value(&mut self.filter.sort, order, order.label())
                    .changed()
                {
                    self.refresh();
                }
            }
        });
        self.gallery_ui.menu(ui);
        if ui
            .checkbox(&mut self.filter.pair, "将 RAW 和 JPEG 对显示为单个图像")
            .changed()
        {
            self.refresh();
        }
        ui.separator();
        ui.add_enabled_ui(index.is_some() && !self.grid, |ui| {
            ui.menu_button("缩放比率", |ui| {
                motion::popup_entry(ui);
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
            ui.checkbox(&mut self.viewer_histogram, "直方图");
        });
        ui.menu_button("筛选", |ui| {
            motion::popup_entry(ui);
            if review::menu_filters(ui, &mut self.filter) {
                self.filter_open = true;
                self.refresh();
            }
            if action(ui, true, "清除筛选") {
                self.clear_filters();
            }
        });
        ui.menu_button("图像查看器选项", |ui| {
            motion::popup_entry(ui);
            ui.checkbox(&mut self.show_focus, "对焦区域");
            ui.checkbox(&mut self.show_grid, "参考网格");
        });
        ui.separator();
        if action(ui, true, "刷新    F5") {
            self.reload_gallery(ctx);
        }
    }

    pub(super) fn clear_filters(&mut self) {
        self.filter.clear();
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
        let single = selected && self.marked.len() <= 1;
        let rows = FileRows::begin(ui, components::modern_menus(ctx));
        if rows.modern {
            ui.set_min_width(244.);
            if action(ui, true, "打开文件夹…    Ctrl+O") {
                self.request_folder_picker(ctx);
            }
            if action(ui, true, "输入照片或文件夹路径…    Ctrl+L") {
                self.request_directory_input(ctx);
            }
        }
        if rows.item(ui, true, "传输照片(T)", "", "传输照片…") {
            self.utility.import(&self.current_dir);
        }
        if !rows.modern {
            rows.separator(ui);
        }
        let template = self
            .selected
            .as_ref()
            .filter(|p| single && decode::is_raw(p) && self.snapshots.contains_key(*p))
            .map(|p| self.edits.get(p).copied().unwrap_or_default());
        if rows.item(
            ui,
            template.is_some(),
            "对传输的照片应用编辑内容(A)",
            "",
            "对传输的照片应用编辑内容(A)",
        ) && let Some(edit) = template
        {
            self.utility.import_adjusted(&self.current_dir, edit);
        }
        if !rows.modern {
            rows.separator(ui);
            rows.pending(ui, "正在执行像素变化合并(8)...", "尚未支持像素变化合并");
            rows.separator(ui);
            rows.pending(ui, "导入自定义优化校准(I)...", "尚未支持原厂优化校准文件");
            rows.pending(ui, "导出自定义优化校准(E)...", "尚未支持原厂优化校准文件");
            rows.separator(ui);
            rows.pending(
                ui,
                "编辑视频(V)",
                "尚未配置视频编辑器。普通视频信息可从工具栏查看",
            );
        }
        let original = ui.spacing().button_padding;
        if rows.reference {
            ui.spacing_mut().button_padding = vec2(24., 0.);
        }
        let label = if rows.reference {
            RichText::new("打开方式(W)")
                .size(17.8 * rows.scale)
                .color(Color32::WHITE)
        } else {
            RichText::new("打开方式")
        };
        let open_menu = ui.menu_button(label, |ui| {
            motion::popup_entry(ui);
            ui.spacing_mut().button_padding = original;
            if action(ui, selected, "其他应用…")
                && let Some(path) = self.selected.as_deref()
            {
                self.utility.external(path);
            }
            if !rows.modern && action(ui, true, "打开文件夹…    Ctrl+O") {
                self.request_folder_picker(ctx);
            }
            if !rows.modern && action(ui, true, "输入照片或文件夹路径…    Ctrl+L") {
                self.request_directory_input(ctx);
            }
            if action(ui, true, "普通视频信息…") {
                self.utility.video_info();
            }
        });
        ui.spacing_mut().button_padding = original;
        if rows.reference {
            let r = open_menu.response.rect;
            let state =
                components::control_motion(ui, &open_menu.response, open_menu.inner.is_some());
            let hot = state.emphasis().max(state.selected);
            let bg = motion::color(Color32::from_gray(62), Color32::from_gray(89), hot);
            let p = ui.painter();
            p.rect_filled(
                egui::Rect::from_min_max(r.right_top() - vec2(42., 0.), r.right_bottom()),
                0.,
                bg,
            );
            let c = r.right_center() - vec2(2., 0.);
            p.add(egui::Shape::convex_polygon(
                vec![c + vec2(-2., -4.), c + vec2(2., 0.), c + vec2(-2., 4.)],
                Color32::WHITE,
                egui::Stroke::NONE,
            ));
        }
        rows.separator(ui);
        if rows.item(ui, single, "重新命名(R)...", "F2", "重命名照片 F2") {
            self.rename_current();
        }
        if rows.item(
            ui,
            selected && !self.utility.busy(),
            "移动到文件夹…",
            "",
            "移动照片到文件夹",
        ) {
            self.relocate_current(true);
        }
        rows.separator(ui);
        if rows.item(
            ui,
            selected && (!self.dirty.is_empty() || self.sync.automatic()),
            "保存(S)",
            "Ctrl+S",
            "保存调整    Ctrl+S",
        ) {
            self.save_with_sync();
        }
        if rows.item(
            ui,
            single
                && self
                    .selected
                    .as_ref()
                    .is_some_and(|p| self.snapshots.contains_key(p)),
            "另存为(Q)...",
            "Ctrl+Shift+S",
            "另存为…    Ctrl+Shift+S",
        ) {
            self.save_as_current();
        }
        if !rows.modern {
            rows.separator(ui);
        }
        if rows.item(ui, true, "导出(E)...", "Ctrl+E", "导出… Ctrl+E") {
            self.open_export(ctx);
        }
        if !rows.modern {
            rows.separator(ui);
        }
        rows.pending(ui, "弹出(1)", "尚未支持从程序内弹出可移动设备");
        rows.separator(ui);
        let setup = rows.item(
            ui,
            true,
            "页面设置(U)...",
            "Ctrl+Shift+P",
            "页面设置    Ctrl+Shift+P",
        );
        let print = rows.item(ui, selected, "打印(P)...", "Ctrl+P", "打印    Ctrl+P");
        if setup || print {
            self.utility.print(&self.current_dir);
        }
        if rows.modern {
            ui.menu_button("更多工具", |ui| {
                motion::popup_entry(ui);
                for (caption, reason) in [
                    ("像素变化合并", "尚未支持像素变化合并"),
                    ("导入自定义优化校准", "尚未支持原厂优化校准文件"),
                    ("导出自定义优化校准", "尚未支持原厂优化校准文件"),
                    ("编辑视频", "普通视频信息可从工具栏查看"),
                    ("弹出设备", "尚未支持从程序内弹出可移动设备"),
                ] {
                    ui.add_enabled(false, egui::Button::new(caption))
                        .on_disabled_hover_text(reason);
                }
            });
        }
        rows.separator(ui);
        if rows.item(ui, true, "退出(X)", "Ctrl+Q", "退出    Ctrl+Q") {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    pub(super) fn capture_open_menu(&mut self, ctx: &Context) {
        if self.capture.is_some() && self.capture_attempts < 6 {
            if self.capture_attempts == 0 {
                self.capture_attempts = 1;
                self.capture_last = std::time::Instant::now();
            } else if self.capture_last.elapsed() >= std::time::Duration::from_millis(3200) {
                self.capture_attempts += 1;
                self.capture_last = std::time::Instant::now();
                self.capture_sent = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
        }
    }

    pub(super) fn rename_current(&mut self) {
        self.relocate_current(false);
    }

    pub(super) fn relocate_current(&mut self, moving: bool) {
        if self.utility.busy() || self.exporting || !self.flush() {
            return;
        }
        let paths = self.marked_paths();
        if let [path] = paths.as_slice() {
            self.utility
                .relocate(path, self.sync.root.as_deref(), moving);
        } else if moving && !paths.is_empty() {
            self.utility.batch_move(paths, self.sync.root.clone());
        }
    }

    pub(super) fn menu_bar(&mut self, ctx: &egui::Context, ui: &mut Ui) -> bool {
        let mut in_menu = false;
        #[cfg(target_os = "windows")]
        let mut caption_gap = None;
        let modern = components::modern_menus(ctx);
        let reference = components::reference(ctx) && !modern;
        let mut bar = egui::MenuBar::new();
        if modern {
            bar = bar
                .style(menu_style::bar)
                .config(egui::containers::menu::MenuConfig::new().style(menu_style::popup));
        } else if reference {
            let config =
                egui::containers::menu::MenuConfig::new().style(|style: &mut egui::Style| {
                    egui::containers::menu::menu_style(style);
                    style.visuals.window_fill = Color32::from_gray(62);
                    style.visuals.window_stroke = egui::Stroke::new(1_f32, Color32::LIGHT_GRAY);
                    style.visuals.menu_corner_radius = egui::CornerRadius::ZERO;
                    style.visuals.widgets.noninteractive.bg_stroke =
                        egui::Stroke::new(1_f32, Color32::from_gray(224));
                    style.spacing.menu_margin = egui::Margin {
                        left: 6,
                        right: 5,
                        top: 0,
                        bottom: 1,
                    };
                    style.spacing.interact_size.y = 21.;
                    style.spacing.item_spacing.y = 1.;
                    style.spacing.button_padding.x = 8.;
                    style
                        .text_styles
                        .insert(egui::TextStyle::Button, egui::FontId::proportional(13.5));
                });
            bar = bar.config(config);
        }
        bar.ui(ui, |ui| {
            if reference {
                ui.spacing_mut().item_spacing.x = if ui.available_width() < 600. { 1. } else { 7. };
                ui.spacing_mut().button_padding =
                    vec2(if ui.available_width() < 600. { 1. } else { 4. }, 0.);
            }
            if modern {
                menu_style::brand(ui, &mut self.menu_icon);
            }
            // The native caption reserves room for window controls and dragging.
            // Keep every menu category accessible on narrow Snap layouts rather
            // than clipping the trailing roots underneath the caption.
            let compact = cfg!(windows) && ui.available_width() < 340.;
            let mut draw_roots = |ui: &mut Ui, nested: bool| {
                let menu = |ui: &mut Ui, label: &str, body: &mut dyn FnMut(&mut Ui)| {
                    if nested {
                        menu_style::compact_category(ui, label, modern, reference, body)
                    } else {
                        menu_style::root(ui, label, modern, reference, body)
                    }
                };
                let file_root = menu(ui, "文件(F)", &mut |ui| self.file_menu(ctx, ui));
                if !nested {
                    quick_export::register_focus_return(ctx, &file_root);
                }
                menu(ui, "编辑(E)", &mut |ui| self.edit_menu(ui));
                menu(ui, "浏览器(B)", &mut |ui| self.browser_menu(ui));
                ui.add_enabled_ui(!self.visible.is_empty(), |ui| {
                    menu(ui, "图像(I)", &mut |ui| {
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
                                motion::popup_entry(ui);
                                if action(ui, true, "待删除") {
                                    self.apply_review(ctx, review::Change::Rating(-1));
                                }
                                for n in 0..=5 {
                                    if action(ui, true, &format!("{n} 星")) {
                                        self.apply_review(ctx, review::Change::Rating(n));
                                    }
                                }
                            });
                            ui.menu_button("选择标签", |ui| {
                                motion::popup_entry(ui);
                                for (id, label) in review::LABELS.into_iter().enumerate() {
                                    if action(ui, true, label) {
                                        self.apply_review(ctx, review::Change::Label(id as u8));
                                    }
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
                });
                ui.add_enabled_ui(self.selected.is_some(), |ui| {
                    menu(ui, "调整(A)", &mut |ui| {
                        if action(ui, true, "设为调色样片") {
                            self.pin_grade();
                        }
                        if action(ui, true, "批量调色…") {
                            self.open_grade();
                        }
                        if action(ui, self.grade.can_undo(), "撤销上次批量调色") {
                            self.undo_grade();
                        }
                        ui.separator();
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
                        ui.add_enabled_ui(self.clipboard.is_some(), |ui| {
                            ui.menu_button("选择性粘贴", |ui| {
                                motion::popup_entry(ui);
                                let f = &mut self.paste_fields;
                                ui.checkbox(&mut f.exposure, "只选曝光值");
                                ui.checkbox(&mut f.white_balance, "白平衡与色温");
                                ui.checkbox(&mut f.curves, "色阶与曲线");
                                ui.checkbox(&mut f.style, "风格、明暗与细节");
                                ui.checkbox(&mut f.color, "色彩、人像与负片");
                                ui.checkbox(&mut f.geometry, "旋转、裁切与镜头校正");
                                ui.checkbox(&mut f.local, "控制点与修复");
                                ui.weak("保留目标照片的评级、标签、保护和总开关。");
                                let fields = *f;
                                if action(ui, fields.any(), "粘贴勾选的调整") {
                                    self.paste_fields_to_selection(ctx, Some(fields));
                                }
                            });
                        });
                        ui.separator();
                        if let Some(p) = self.selected.as_deref().filter(|p| decode::is_raw(p)) {
                            let e = self.edits.get(p).copied().unwrap_or_default();
                            let available = self.camera_tool.available() && !self.embedded && !e.bypass;
                            if action(
                                ui,
                                available && !self.mode.requires_specific_engine(),
                                "从内嵌预览估算机内观感",
                            ) {
                                self.camera_tool.start(ctx, p, e);
                                self.status = "正在分析内嵌预览与 RAW…".into();
                            }
                            if e.camera_fit.is_some()
                                && action(ui, available, "清除当前照片手动估算，恢复默认显影")
                            {
                                self.change_edit(
                                    ctx,
                                    Edits {
                                        camera_fit: None,
                                        ..e
                                    },
                                );
                            }
                        }
                        if components::modern(ctx) {
                            ui.menu_button("定位调整工具", |ui| {
                                motion::popup_entry(ui);
                                if action(ui, true, "搜索工具    Ctrl+F") {
                                    self.locate_tool(ctx, "");
                                }
                                ui.separator();
                                for query in [
                                    "优化校准",
                                    "白平衡",
                                    "曝光补偿",
                                    "曲线",
                                    "裁剪",
                                    "旋转",
                                    "透视",
                                    "镜头",
                                    "版本",
                                ] {
                                    if action(ui, true, query) {
                                        self.locate_tool(ctx, query);
                                    }
                                }
                            });
                        }
                        if action(ui, true, "打开调整面板") {
                            self.reveal_inspector(ctx);
                            self.inspector = Inspector::Adjust;
                        }
                        ui.separator();
                        if action(ui, !self.dirty.is_empty(), "保存独立配方") {
                            self.flush();
                        }
                    });
                });
                menu(ui, "显示(V)", &mut |ui| self.view_menu(ctx, ui));
                menu(ui, "窗口(W)", &mut |ui| self.window_menu(ctx, ui));
                menu(ui, "帮助(H)", &mut |ui| {
                    #[cfg(windows)]
                    crate::updates::menu(ui);
                    #[cfg(not(windows))]
                    ui.strong(concat!("NefKon  ", env!("CARGO_PKG_VERSION")));
                    ui.hyperlink_to(
                        "快速上手",
                        "https://github.com/QuentinCrane/NefKon/blob/main/docs/GUIDE.md",
                    );
                    ui.hyperlink_to("反馈问题", "https://github.com/QuentinCrane/NefKon/issues");
                    ui.label(self.sync.label());
                    ui.weak("不具备尼康原厂全部功能或像素一致性");
                });
            };
            if compact {
                let root = menu_style::root(ui, "菜单", modern, reference, &mut |ui| {
                    draw_roots(ui, true);
                });
                quick_export::register_focus_return(ctx, &root);
            } else {
                draw_roots(ui, false);
            }
            if components::studio(ctx)
                && ui.available_width() > 365.
                && self.export_width() == 0.
                && let Some(path) = &self.selected
            {
                let remaining = ui.available_width();
                let x = ctx.content_rect().center().x;
                if x - ui.next_widget_position().x > 128. && remaining > 480. {
                    menu_style::filename(ui, path, self.dirty.contains(path));
                    ui.add_space((x + 130. - ui.next_widget_position().x).max(0.));
                }
            }
            #[cfg(target_os = "windows")]
            let menu_end = ui.next_widget_position().x;
            #[cfg(target_os = "windows")]
            let mut status_start = ui.max_rect().right();
            if ui.available_width() >= 106. {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    self.scale_selector(ui);
                    if self.status_shown != self.status {
                        self.status_shown.clone_from(&self.status);
                        self.status_since = std::time::Instant::now();
                        ctx.request_repaint_after(std::time::Duration::from_secs(4));
                    }
                    let required = self.export_width();
                    if required > 0. && !self.save_error {
                        if components::modern(ctx) && ui.available_width() >= required {
                            self.export_line(ui);
                            in_menu = true;
                        }
                        #[cfg(target_os = "windows")]
                        {
                            status_start = ui.next_widget_position().x;
                        }
                        return;
                    }
                    let persistent = self.save_error || self.browser.scanning() || self.exporting;
                    if !self.status.is_empty()
                        && ui.available_width() > 90.
                        && (persistent || self.status_since.elapsed().as_secs() < 4)
                    {
                        let color = if self.save_error {
                            ACCENT
                        } else {
                            Color32::LIGHT_GRAY
                        };
                        ui.add(
                            egui::Label::new(RichText::new(&self.status).size(12.).color(color))
                                .truncate(),
                        )
                        .on_hover_text(&self.status);
                    }
                    #[cfg(target_os = "windows")]
                    {
                        status_start = ui.next_widget_position().x;
                    }
                });
            }
            #[cfg(target_os = "windows")]
            {
                caption_gap = Some((menu_end, status_start));
            }
        });
        #[cfg(target_os = "windows")]
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("windows-caption-blank"), caption_gap));
        in_menu
    }

    fn album_menu(&mut self, ui: &mut Ui) {
        ui.menu_button("添加选中照片到相册", |ui| {
            motion::popup_entry(ui);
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

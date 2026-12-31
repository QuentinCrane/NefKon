//! Categorized preferences with live preview and an explicit persistent footer.
//! Palette, typography and motion follow the existing photo workspace.
use super::*;
use nefkon_core::preferences::{self, Preferences, WorkspaceAppearance};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Page {
    #[default]
    Appearance,
    Workspace,
    Viewer,
    Workflow,
}
impl Page {
    const ALL: [Self; 4] = [
        Self::Appearance,
        Self::Workspace,
        Self::Viewer,
        Self::Workflow,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Appearance => "界面与辅助功能",
            Self::Workspace => "工作区",
            Self::Viewer => "照片查看",
            Self::Workflow => "处理与元数据",
        }
    }
    fn subtitle(self) -> &'static str {
        match self {
            Self::Appearance => "调整显示比例、面板样式与动态效果。",
            Self::Workspace => "决定工作区中保留哪些面板和快捷操作。",
            Self::Viewer => "设置浏览时显示的信息和默认缩略图大小。",
            Self::Workflow => "管理显影引擎、工具推荐与记录保存方式。",
        }
    }
}

fn group(ui: &mut Ui, title: &str) {
    ui.add_space(9.);
    ui.strong(title);
    ui.separator();
}
// One focusable checkbox covers the complete row. Do not create a separate
// accessible text label and an unlabeled checkbox with duplicate widget info.
fn toggle(ui: &mut Ui, title: &str, value: &mut bool) -> bool {
    let height = ui.spacing().interact_size.y.max(24.);
    let (rect, mut response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *value, title)
    });
    let visuals = *ui.style().interact(&response);
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(rect, visuals.corner_radius, visuals.weak_bg_fill);
    }
    let icon = ui.spacing().icon_width.max(14.);
    let box_rect = egui::Rect::from_center_size(
        egui::pos2(rect.right() - icon * 0.5 - 3., rect.center().y),
        vec2(icon, icon),
    );
    let text_rect =
        egui::Rect::from_min_max(rect.min, egui::pos2(box_rect.left() - 5., rect.bottom()));
    ui.painter().with_clip_rect(text_rect).text(
        rect.left_center() + vec2(2., 0.),
        egui::Align2::LEFT_CENTER,
        title,
        egui::TextStyle::Body.resolve(ui.style()),
        visuals.text_color(),
    );
    ui.painter().rect(
        box_rect,
        visuals.corner_radius,
        visuals.bg_fill,
        visuals.bg_stroke,
        egui::StrokeKind::Inside,
    );
    if *value {
        let mark = box_rect.shrink(3.);
        ui.painter().add(egui::Shape::line(
            vec![
                egui::pos2(mark.left(), mark.center().y),
                egui::pos2(mark.center().x, mark.bottom()),
                mark.right_top(),
            ],
            visuals.fg_stroke,
        ));
    }
    response.changed()
}

fn vertical_divider(ui: &mut Ui, height: f32) {
    // A generic separator in a horizontal auto-sized window consumes the
    // entire available viewport height, pushing the footer below the screen.
    let (rect, _) = ui.allocate_exact_size(vec2(1., height), egui::Sense::hover());
    ui.painter().vline(
        rect.center().x,
        rect.y_range(),
        ui.visuals().widgets.noninteractive.bg_stroke,
    );
}

pub(super) fn appearance_from_preference(appearance: WorkspaceAppearance) -> Appearance {
    match appearance {
        WorkspaceAppearance::Studio => Appearance::Studio,
        WorkspaceAppearance::Reference => Appearance::Reference,
        WorkspaceAppearance::Classic => Appearance::Classic,
    }
}
fn appearance_preference(appearance: Appearance) -> WorkspaceAppearance {
    match appearance {
        Appearance::Studio => WorkspaceAppearance::Studio,
        Appearance::Reference => WorkspaceAppearance::Reference,
        Appearance::Classic => WorkspaceAppearance::Classic,
    }
}

impl Workspace {
    pub(super) fn set_workspace_appearance(&mut self, ctx: &Context, appearance: Appearance) {
        if appearance == Appearance::Classic {
            self.tool_search.clear();
            components::set_filter(ctx, "");
        }
        components::set_mode(ctx, appearance);
        if !self.reference_layout
            && let Some(path) = self.preference_path.as_ref()
            && let Err(e) =
                preferences::update_workspace_appearance(path, appearance_preference(appearance))
        {
            self.status = format!("工作区外观设置未保存：{e}");
        }
    }

    fn settings_options(&self, ctx: &Context) -> Preferences {
        Preferences {
            show_navigation: self.show_navigation,
            show_toolbar: self.show_toolbar,
            toolbar_icons_only: self.icons_only,
            hidden_commands: self.hidden_commands.clone(),
            show_navigator: self.show_navigator,
            show_favorites: self.show_favorites,
            show_albums: self.show_albums,
            show_inspector: self.show_inspector,
            show_strip: self.show_strip,
            strip_vertical: self.strip_vertical,
            show_focus: self.show_focus,
            show_overlay: self.show_overlay,
            show_grid: self.show_grid,
            histogram_open: self.histogram_open,
            thumb_size: self.thumb_size,
            automatic_engine: self.mode == Mode::Auto || {
                #[cfg(windows)]
                {
                    self.local_provider_ui.pending_auto()
                }
                #[cfg(not(windows))]
                {
                    false
                }
            },
            camera_matched_engine: self.mode == Mode::CameraMatched,
            reduced_motion: motion::user_reduced_motion(ctx),
            workspace_appearance: appearance_preference(components::mode(ctx)),
            ui_scale_percent: self.ui_scale,
            adjustment_layout: self.adjustment_layout,
            favorites: self.favorites.clone(),
            ..Default::default()
        }
    }

    fn save_settings_options(&mut self, ctx: &Context) -> Result<(), String> {
        let path = self
            .preference_path
            .as_ref()
            .ok_or("当前环境没有设置文件目录")?;
        self.favorites = preferences::save_options(path, self.settings_options(ctx))
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    fn reset_settings_options(&mut self, ctx: &Context) -> Result<(), String> {
        let path = self
            .preference_path
            .as_ref()
            .ok_or("当前环境没有设置文件目录")?;
        let p = preferences::reset_options(path).map_err(|e| e.to_string())?;
        self.apply_preferences(ctx, p, false);
        ctx.set_zoom_factor(f32::from(self.ui_scale) / 100.);
        self.ui_scale_error = None;
        Ok(())
    }

    pub(super) fn open_engine_settings(&mut self, ctx: &Context) {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("nefkon.settings.page"), Page::Workflow));
        self.preference_dialog = true;
        ctx.request_repaint();
    }

    pub(super) fn preferences_ui(&mut self, ctx: &Context) {
        let dialog_id = egui::Id::new("nefkon.settings.dialog");
        let interactive = self.preference_dialog;
        if !motion::window_retained(ctx, dialog_id, interactive) {
            return;
        }
        let page_id = egui::Id::new("nefkon.settings.page");
        let feedback_id = egui::Id::new("nefkon.settings.feedback");
        let mut page = ctx
            .data(|d| d.get_temp::<Page>(page_id))
            .unwrap_or_default();
        let mut open = interactive;
        let mut save = false;
        let mut reset = false;
        let content = ctx.content_rect();
        let available = content.size();
        // Settings is a bounded, centered dialog. Keep title/frame margins,
        // navigation and footer outside the scrolling body at every DPI.
        let width = 570_f32.min((available.x - 36.).max(260.));
        let height = 510_f32.min((available.y - 64.).max(240.));
        let compact = width < 510.;
        let body_height = (height - if compact { 150. } else { 96. }).max(85.);

        egui::Window::new("设置")
            .id(dialog_id)
            .open(&mut open)
            .enabled(interactive)
            .interactable(interactive)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .constrain_to(content)
            .fixed_size(vec2(width, height))
            .show(ctx, |ui| {
                motion::popup_entry(ui);
                if !compact {
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(
                            vec2(136., body_height),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_width(136.);
                                ui.spacing_mut().item_spacing.y = 4.;
                                for p in Page::ALL {
                                    if ui
                                        .add_sized(
                                            [136., 32.],
                                            egui::Button::selectable(page == p, p.label()),
                                        )
                                        .clicked()
                                    {
                                        page = p;
                                    }
                                }
                            },
                        );
                        vertical_divider(ui, body_height);
                        let right = ui.available_width().max(100.);
                        ui.allocate_ui_with_layout(
                            vec2(right, body_height),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                self.settings_body(ui, page, body_height);
                            },
                        );
                    });
                } else {
                    ui.horizontal_wrapped(|ui| {
                        for p in Page::ALL {
                            if ui.selectable_label(page == p, p.label()).clicked() {
                                page = p;
                            }
                        }
                    });
                    ui.separator();
                    self.settings_body(ui, page, body_height);
                }
                ui.add_space(5.);
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.weak("更改立即预览，保存后作为下次启动的默认设置。");
                });
                if let Some((message, error)) =
                    ctx.data(|d| d.get_temp::<(String, bool)>(feedback_id))
                {
                    let text = if error {
                        RichText::new(&message).color(ui.visuals().error_fg_color)
                    } else {
                        RichText::new(&message).weak()
                    };
                    ui.add(egui::Label::new(text).truncate())
                        .on_hover_text(message);
                }
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), 28.),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        let save_button = ui.button("保存设置");
                        save = save_button.clicked();
                        let reset_button = ui
                            .button("恢复默认")
                            .on_hover_text("保留收藏夹、多屏布局与使用习惯记录");
                        reset = reset_button.clicked();
                        #[cfg(test)]
                        ctx.data_mut(|d| {
                            d.insert_temp(
                                egui::Id::new("settings.footer.bounds"),
                                save_button.rect.union(reset_button.rect),
                            )
                        });
                    },
                );
            });
        ctx.data_mut(|d| d.insert_temp(page_id, page));
        let result = if interactive && reset {
            Some(
                self.reset_settings_options(ctx)
                    .map(|()| "已恢复并保存默认设置"),
            )
        } else if interactive && save {
            Some(self.save_settings_options(ctx).map(|()| "已保存设置"))
        } else {
            None
        };
        if let Some(result) = result {
            let feedback = match result {
                Ok(message) => (message.to_owned(), false),
                Err(error) => (format!("设置保存失败：{error}"), true),
            };
            self.status = feedback.0.clone();
            ctx.data_mut(|d| d.insert_temp(feedback_id, feedback));
        }
        self.preference_dialog = open;
    }

    fn settings_body(&mut self, ui: &mut Ui, page: Page, height: f32) {
        ui.scope(|ui| {
            let transition = motion::reveal(
                ui.ctx(),
                egui::Id::new("nefkon.settings.page.transition"),
                egui::Id::new(page),
                motion::Token::Page,
            );
            motion::probe(ui.ctx(), "settings-page", transition);
            ui.multiply_opacity(0.64 + 0.36 * transition);
            ui.label(RichText::new(page.label()).size(17.).strong());
            ui.weak(page.subtitle());
            ui.add_space(5.);
            egui::ScrollArea::vertical()
                .id_salt(("settings-scroll", page))
                .auto_shrink([false, false])
                .max_height((height - 55.).max(130.))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 7.;
                    match page {
                        Page::Appearance => self.settings_appearance(ui),
                        Page::Workspace => self.settings_workspace(ui),
                        Page::Viewer => self.settings_viewer(ui),
                        Page::Workflow => self.settings_workflow(ui),
                    }
                });
        });
    }

    fn settings_appearance(&mut self, ui: &mut Ui) {
        group(ui, "工作区外观");
        ui.weak("改变整体工作区的展示方式，不改变调整参数。");
        ui.horizontal_wrapped(|ui| {
            for (appearance, label) in [
                (Appearance::Studio, "现代 NefKon"),
                (Appearance::Reference, "尼康工坊布局"),
                (Appearance::Classic, "经典工坊布局"),
            ] {
                if ui
                    .selectable_label(components::mode(ui.ctx()) == appearance, label)
                    .clicked()
                {
                    self.set_workspace_appearance(ui.ctx(), appearance);
                }
            }
        });
        group(ui, "界面显示");
        ui.horizontal_wrapped(|ui| {
            ui.label("界面比例");
            self.scale_selector(ui);
            if ui.small_button("推荐 125%").clicked() {
                self.set_ui_scale(ui.ctx(), preferences::DEFAULT_UI_SCALE);
            }
        });
        ui.weak(platform::shortcut("Ctrl + / − 缩放界面，Ctrl + Shift + 0 恢复 100%").as_ref());
        ui.horizontal_wrapped(|ui| {
            ui.label("调整面板");
            for (layout, label) in [
                (AdjustmentLayout::Workshop, "尼康工坊"),
                (AdjustmentLayout::Lightroom, "Lightroom"),
            ] {
                if ui
                    .selectable_label(self.adjustment_layout == layout, label)
                    .clicked()
                {
                    self.set_adjustment_layout(layout);
                }
            }
        });
        group(ui, "辅助功能");
        let mut reduced = motion::user_reduced_motion(ui.ctx());
        if toggle(ui, "减少界面动态效果", &mut reduced) {
            motion::set_reduced_motion(ui.ctx(), reduced);
            if let Some(path) = self.preference_path.as_ref()
                && let Err(e) = preferences::update_reduced_motion(path, reduced)
            {
                self.status = format!("动态效果设置未保存：{e}");
            }
        }
        if motion::system_reduced_motion(ui.ctx()) {
            ui.weak("已遵循系统减少动态效果的设置。");
        }
        group(ui, "快捷键参考");
        egui::CollapsingHeader::new("查看常用快捷键")
            .id_salt("settings-shortcuts")
            .show(ui, |ui| {
                for (key, action) in [
                    ("Ctrl+O", "打开文件夹"),
                    ("Ctrl+L", "输入目录路径"),
                    ("Ctrl+K", "打开设置"),
                    ("Ctrl+Shift+C / Ctrl+Shift+V", "复制 / 粘贴调整"),
                    ("Ctrl+Z", "撤销调整"),
                    ("Ctrl+R / Ctrl+Shift+R", "顺时针 / 逆时针旋转"),
                    ("Ctrl+0–5", "设置星级"),
                    ("0–9", "设置颜色标签"),
                    ("F2", "重命名照片"),
                    ("Ctrl++ / Ctrl+−", "缩放界面"),
                    ("Ctrl+Shift+0", "界面恢复 100%"),
                ] {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(action);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.weak(platform::shortcut(key).as_ref());
                        });
                    });
                }
            });
    }

    fn settings_workspace(&mut self, ui: &mut Ui) {
        group(ui, "面板");
        toggle(ui, "文件导航", &mut self.show_navigation);
        toggle(ui, "调整面板", &mut self.show_inspector);
        toggle(ui, "胶片栏", &mut self.show_strip);
        toggle(ui, "直方图", &mut self.histogram_open);
        ui.horizontal(|ui| {
            ui.label("胶片栏方向");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.selectable_value(&mut self.strip_vertical, true, "垂直");
                ui.selectable_value(&mut self.strip_vertical, false, "水平");
            });
        });
        group(ui, "导航内容");
        toggle(ui, "导航窗口", &mut self.show_navigator);
        toggle(ui, "收藏夹", &mut self.show_favorites);
        toggle(ui, "相册", &mut self.show_albums);
        ui.weak(format!("已收藏 {} 个文件夹", self.favorites.len()));
        group(ui, "工具栏");
        toggle(ui, "显示工具栏", &mut self.show_toolbar);
        toggle(ui, "仅显示图标", &mut self.icons_only);
        egui::CollapsingHeader::new("显示的快捷操作")
            .id_salt("settings-command-icons")
            .show(ui, |ui| {
                for (kind, label) in [
                    (CommandIcon::Import, "导入"),
                    (CommandIcon::Export, "导出"),
                    (CommandIcon::Print, "打印"),
                    (CommandIcon::Slides, "幻灯片"),
                    (CommandIcon::External, "外部编辑"),
                    (CommandIcon::Video, "视频"),
                ] {
                    let mut shown = !self.hidden_commands.contains(&kind);
                    if toggle(ui, label, &mut shown) {
                        if shown {
                            self.hidden_commands.retain(|v| *v != kind);
                        } else {
                            self.hidden_commands.push(kind);
                        }
                    }
                }
                if ui.small_button("恢复默认快捷操作").clicked() {
                    self.hidden_commands.clear();
                }
            });
    }

    fn settings_viewer(&mut self, ui: &mut Ui) {
        group(ui, "照片辅助信息");
        toggle(ui, "焦点显示", &mut self.show_focus);
        toggle(ui, "信息叠加", &mut self.show_overlay);
        toggle(ui, "辅助网格", &mut self.show_grid);
        group(ui, "浏览器");
        ui.label("默认缩略图大小");
        ui.add(egui::Slider::new(&mut self.thumb_size, 90.0..=250.).suffix(" px"));
    }

    fn settings_workflow(&mut self, ui: &mut Ui) {
        group(ui, "显影引擎");
        if self.mode == Mode::AlternateRequired {
            ui.label("当前启动参数指定专用显影引擎。");
        } else {
            let before = self.mode;
            ui.radio_value(&mut self.mode, Mode::CameraMatched, "机内色调基准 · Rust");
            ui.radio_value(&mut self.mode, Mode::Independent, "独立色调 · Rust");
            ui.radio_value(&mut self.mode, Mode::Auto, "自动选择可用引擎");
            if self.mode != before {
                #[cfg(windows)]
                self.local_provider_ui.mode_changed();
                self.request();
            }
        }
        #[cfg(windows)]
        {
            group(ui, "可选 SDK 与适配器");
            if self
                .local_provider_ui
                .controls(ui, self.preference_path.as_deref())
            {
                self.mode = Mode::CameraMatched;
                self.canvas = None;
                self.request();
            }
        }
        ui.weak("机内色调基准从本张 RAW 的预览估算，不改变曝光值或原片。");
        group(ui, "工具管理");
        if let Err(e) =
            self.tool_habits
                .controls(ui, &self.tool_order, self.preference_path.as_deref())
        {
            self.status = format!("工具推荐设置失败：{e}");
        }
        group(ui, "元数据与保存");
        ui.label(self.sync.label());
        if ui.button("更改记录保存方式").clicked() {
            self.choose_sync_mode();
        }
        if ui.button("管理 XMP / IPTC 预设").clicked() {
            self.utility.presets.open();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_roundtrip_and_reset_preserve_collection() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
        let p = dir.path().join("preferences.toml");
        ws.preference_path = Some(p.clone());
        preferences::update_favorite(&p, dir.path(), true).unwrap();
        ws.show_navigation = false;
        ws.show_toolbar = false;
        ws.icons_only = true;
        ws.show_navigator = false;
        ws.show_favorites = false;
        ws.show_albums = false;
        ws.show_inspector = false;
        ws.show_strip = false;
        ws.strip_vertical = true;
        ws.show_focus = true;
        ws.show_overlay = true;
        ws.show_grid = true;
        ws.histogram_open = false;
        ws.thumb_size = 202.;
        ws.hidden_commands = vec![CommandIcon::Import];
        motion::set_reduced_motion(&ctx, true);
        ws.save_settings_options(&ctx).unwrap();
        let persisted = preferences::load(&p).unwrap();
        assert!(persisted.reduced_motion && persisted.strip_vertical && persisted.show_grid);
        assert!(!persisted.show_navigation && !persisted.show_navigator && !persisted.show_albums);
        assert_eq!(persisted.thumb_size, 202.);
        assert_eq!(persisted.hidden_commands, [CommandIcon::Import]);
        assert_eq!(persisted.favorites, [dir.path().to_owned()]);
        let mut reopened = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
        reopened.preference_path = Some(p.clone());
        motion::set_reduced_motion(&ctx, false);
        reopened.load_preferences(&ctx, false);
        assert!(motion::user_reduced_motion(&ctx));
        assert!(reopened.show_grid && !reopened.show_strip);
        reopened.reset_settings_options(&ctx).unwrap();
        assert!(!motion::user_reduced_motion(&ctx));
        assert!(reopened.show_strip && reopened.show_navigation && !reopened.show_grid);
        assert_eq!(
            preferences::load(&p).unwrap().favorites,
            [dir.path().to_owned()]
        );
        assert!(reopened.hidden_commands.is_empty());
    }

    #[test]
    fn workspace_appearance_roundtrip_and_reset_are_independent_of_adjustment_layout() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
        let path = dir.path().join("preferences.toml");
        ws.preference_path = Some(path.clone());
        ws.set_adjustment_layout(AdjustmentLayout::Lightroom);
        ws.set_workspace_appearance(&ctx, Appearance::Classic);
        assert_eq!(components::mode(&ctx), Appearance::Classic);
        assert_eq!(
            preferences::load(&path).unwrap().workspace_appearance,
            WorkspaceAppearance::Classic
        );
        ws.set_workspace_appearance(&ctx, Appearance::Reference);
        ws.save_settings_options(&ctx).unwrap();
        components::set_mode(&ctx, Appearance::Studio);
        ws.load_preferences(&ctx, false);
        assert_eq!(components::mode(&ctx), Appearance::Reference);
        assert_eq!(ws.adjustment_layout, AdjustmentLayout::Lightroom);
        // Explicit session override must not overwrite the persisted appearance.
        components::set_mode(&ctx, Appearance::Classic);
        ws.save_settings_options(&ctx).unwrap();
        assert_eq!(
            preferences::load(&path).unwrap().workspace_appearance,
            WorkspaceAppearance::Reference
        );
        ws.reset_settings_options(&ctx).unwrap();
        assert_eq!(components::mode(&ctx), Appearance::Studio);
        assert_eq!(ws.adjustment_layout, AdjustmentLayout::Workshop);
    }

    #[test]
    fn full_toggle_row_clicks_once_from_label_or_checkbox() {
        let ctx = Context::default();
        let mut active = false;
        let mut bounds = egui::Rect::NOTHING;
        let frame = |active: &mut bool, bounds: &mut egui::Rect, events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(420., 200.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let before = ui.cursor().min;
                        let width = ui.available_width();
                        toggle(ui, "焦点显示", active);
                        *bounds = egui::Rect::from_min_size(
                            before,
                            vec2(width, ui.spacing().interact_size.y.max(24.)),
                        );
                    });
                },
            );
        };
        frame(&mut active, &mut bounds, vec![]);
        for (x, expected) in [(bounds.left() + 24., true), (bounds.right() - 8., false)] {
            let pos = egui::pos2(x, bounds.center().y);
            frame(
                &mut active,
                &mut bounds,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            frame(
                &mut active,
                &mut bounds,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            assert_eq!(active, expected);
        }
    }

    #[test]
    fn settings_close_retains_visual_fade_without_reopening_or_saving() {
        let ctx = Context::default();
        let d = tempfile::tempdir().unwrap();
        let mut ws = Workspace::new(&ctx, d.path().to_owned(), Mode::Independent, None);
        let prefs = d.path().join("preferences.toml");
        ws.preference_path = Some(prefs.clone());
        motion::set_reduced_motion(&ctx, false);
        if motion::reduced_motion(&ctx) {
            return;
        }
        let frame = |ws: &mut Workspace, t| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(980., 700.),
                    )),
                    time: Some(t),
                    ..Default::default()
                },
                |ctx| ws.preferences_ui(ctx),
            )
            .shapes
            .len()
        };
        ws.preference_dialog = true;
        let _ = frame(&mut ws, 0.);
        let _ = frame(&mut ws, 0.3);
        ws.preference_dialog = false;
        let closing = frame(&mut ws, 0.31);
        assert!(!ws.preference_dialog);
        let settled = frame(&mut ws, 0.7);
        assert!(
            closing > settled,
            "closing frame should retain the window: {closing} vs {settled}"
        );
        assert!(!prefs.exists(), "disabled closing window must not save");
    }

    #[test]
    fn every_settings_page_renders_in_compact_and_wide_dialogs() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
        ws.preference_dialog = true;
        for size in [vec2(460., 520.), vec2(980., 700.), vec2(1228.8, 736.)] {
            for p in Page::ALL {
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("nefkon.settings.page"), p));
                let frame = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |ctx| ws.preferences_ui(ctx),
                );
                assert!(!frame.shapes.is_empty(), "page {p:?} @ {size:?}");
                assert!(ws.preference_dialog);
                let footer = ctx
                    .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("settings.footer.bounds")))
                    .expect("settings footer rendered");
                assert!(
                    ctx.content_rect().contains_rect(footer),
                    "footer off-screen: page={p:?}, size={size:?}, footer={footer:?}, viewport={:?}",
                    ctx.content_rect()
                );
            }
        }
    }
}

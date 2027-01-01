//! Categorized preferences with live preview and an explicit persistent footer.
//! Palette, typography and motion follow the existing photo workspace.
use super::*;
use nefkon_core::preferences::{self, Preferences, WorkspaceAppearance};
use studio::Icon;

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
    fn icon(self) -> Icon {
        match self {
            Self::Appearance => Icon::Display,
            Self::Workspace => Icon::Panel,
            Self::Viewer => Icon::Mode(ViewMode::Single),
            Self::Workflow => Icon::Options,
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

// Shared visual grouping; native Mac toolbar and Windows navigation use
// the same icon vocabulary and setting labels.
fn group(ui: &mut Ui, icon: Icon, title: &str, body: impl FnOnce(&mut Ui)) {
    ui.add_space(5.);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(20., 20.), egui::Sense::hover());
        icon.paint(ui.painter(), rect.center(), ui.visuals().weak_text_color());
        ui.strong(title);
    });
    let margin = if ui.available_width() < 330. { 8 } else { 12 };
    egui::Frame::new()
        .fill(studio::BAR)
        .stroke((1., Color32::from_gray(53)))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(margin, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 5.;
            body(ui);
        });
}
fn page_button(ui: &mut Ui, page: Page, active: bool, width: f32) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 32.), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            ui.is_enabled(),
            active,
            page.label(),
        )
    });
    let selected = motion::progress(
        ui.ctx(),
        response.id.with("page-selected"),
        active,
        motion::Token::Selection,
    );
    let hover = motion::progress(
        ui.ctx(),
        response.id.with("page-hover"),
        response.hovered() || response.has_focus(),
        motion::Token::Hover,
    );
    let p = ui.painter();
    if hover > 0.001 {
        p.rect_filled(rect, 7., Color32::from_gray(58).gamma_multiply(hover));
    }
    if selected > 0.001 {
        p.rect_filled(rect, 7., studio::SELECTED.gamma_multiply(selected));
    }
    if response.has_focus() {
        p.rect_stroke(rect, 7., (1., ACCENT), egui::StrokeKind::Inside);
    }
    let color = motion::color(ui.visuals().text_color(), ACCENT, selected);
    let text = p.layout_no_wrap(
        page.label().into(),
        egui::TextStyle::Body.resolve(ui.style()),
        color,
    );
    if text.size().x + 34. <= rect.width() {
        page.icon()
            .paint(p, rect.left_center() + vec2(16., 0.), color);
        p.galley(
            rect.left_center() + vec2(31., -0.5 * text.size().y),
            text,
            color,
        );
    } else {
        page.icon().paint(p, rect.center(), color);
    }
    #[cfg(test)]
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(("settings.nav.bounds", page)), rect));
    response.on_hover_text(page.label()).clicked()
}
fn compact_pages(ui: &mut Ui, page: &mut Page) {
    let count = if ui.ctx().content_rect().height() < 310. {
        4
    } else {
        2
    };
    let width = ((ui.available_width() - ui.spacing().item_spacing.x * (count - 1) as f32)
        / count as f32)
        .max(24.);
    for row in Page::ALL.chunks(count) {
        ui.horizontal(|ui| {
            for &p in row {
                if page_button(ui, p, *page == p, width) {
                    *page = p;
                }
            }
        });
    }
}
// One focusable checkbox covers the complete row. Do not create a separate
// accessible text label and an unlabeled checkbox with duplicate widget info.
fn toggle(ui: &mut Ui, title: &str, value: &mut bool) -> bool {
    let icon = ui.spacing().icon_width.max(14.);
    let switch = cfg!(any(windows, target_os = "macos"));
    let width = if switch { 32. } else { icon };
    let label = ui.painter().layout(
        title.into(),
        egui::TextStyle::Body.resolve(ui.style()),
        Color32::PLACEHOLDER,
        (ui.available_width() - width - 15.).max(16.),
    );
    let height = ui
        .spacing()
        .interact_size
        .y
        .max(24.)
        .max(label.size().y + 8.);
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
    let box_rect = egui::Rect::from_center_size(
        egui::pos2(rect.right() - width * 0.5 - 3., rect.center().y),
        vec2(width, if switch { 18. } else { icon }),
    );
    let text_rect =
        egui::Rect::from_min_max(rect.min, egui::pos2(box_rect.left() - 5., rect.bottom()));
    ui.painter().with_clip_rect(text_rect).galley(
        rect.left_center() + vec2(2., -label.size().y * 0.5),
        label,
        visuals.text_color(),
    );
    if switch {
        let progress = motion::progress(
            ui.ctx(),
            response.id.with("settings-toggle"),
            *value,
            motion::Token::Selection,
        );
        let track = motion::color(Color32::from_gray(92), ACCENT, progress);
        ui.painter().rect_filled(box_rect, 9., track);
        let x = egui::lerp(box_rect.left() + 9. ..=box_rect.right() - 9., progress);
        ui.painter()
            .circle_filled(egui::pos2(x, box_rect.center().y), 7., Color32::WHITE);
        if response.has_focus() {
            ui.painter().rect_stroke(
                box_rect.expand(2.),
                11.,
                (1., ACCENT),
                egui::StrokeKind::Outside,
            );
        }
        return response.changed();
    }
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
                #[cfg(any(windows, target_os = "macos"))]
                {
                    self.local_provider_ui.pending_auto()
                }
                #[cfg(not(any(windows, target_os = "macos")))]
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

    pub(super) fn settings_allow_shortcuts(&self, _ctx: &Context) -> bool {
        #[cfg(target_os = "macos")]
        if self.preference_dialog && self.mac_chrome.separate_settings {
            return _ctx.input(|i| i.focused);
        }
        !self.preference_dialog
    }

    pub(super) fn open_settings(&mut self, ctx: &Context) {
        if !self.preference_dialog {
            ctx.data_mut(|d| d.remove::<(String, bool)>(egui::Id::new("nefkon.settings.feedback")));
        }
        #[cfg(target_os = "macos")]
        if !self.preference_dialog {
            self.mac_chrome.separate_settings =
                !ctx.embed_viewports() && self.mac_chrome.native.separate_settings();
            ctx.data_mut(|d| d.remove::<(String, bool)>(egui::Id::new("nefkon.settings.feedback")));
        } else if self.mac_chrome.separate_settings {
            ctx.send_viewport_cmd_to(
                egui::ViewportId::from_hash_of("nefkon.settings.window"),
                egui::ViewportCommand::Focus,
            );
        }
        self.preference_dialog = true;
        ctx.request_repaint();
    }

    pub(super) fn open_engine_settings(&mut self, ctx: &Context) {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("nefkon.settings.page"), Page::Workflow));
        self.open_settings(ctx);
    }

    #[cfg(target_os = "macos")]
    fn mac_settings_window(&mut self, ctx: &Context) -> bool {
        if !self.preference_dialog {
            return true;
        }
        let id = egui::ViewportId::from_hash_of("nefkon.settings.window");
        let builder = egui::ViewportBuilder::default()
            .with_title("NefKon 设置")
            .with_active(true)
            .with_inner_size([580., 462.])
            .with_min_inner_size([400., 260.])
            .with_maximize_button(false);
        ctx.show_viewport_immediate(id, builder, |child, class| {
            if class == egui::ViewportClass::Embedded {
                return false;
            }
            if child.input(|i| i.viewport().close_requested())
                || (!egui::Popup::is_any_open(child)
                    && child.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)))
            {
                self.preference_dialog = false;
                child.request_repaint_of(egui::ViewportId::ROOT);
                return true;
            }
            let mut page = child
                .data(|d| d.get_temp::<Page>(egui::Id::new("nefkon.settings.page")))
                .unwrap_or_default();
            let mut save = child.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::S));
            let native = self
                .mac_chrome
                .native
                .settings_page(page as u8, &mut save)
                .and_then(|index| Page::ALL.get(index as usize).copied());
            if native.is_some_and(|tab| tab != page)
                || child.input(|i| {
                    i.pointer.any_pressed()
                        || i.events
                            .iter()
                            .any(|event| matches!(event, egui::Event::Key { pressed: true, .. }))
                })
            {
                child.data_mut(|d| {
                    d.remove::<(String, bool)>(egui::Id::new("nefkon.settings.feedback"))
                });
            }
            if let Some(tab) = native {
                page = tab;
            }
            self.scale_shortcuts(child);
            self.mac_settings_content(child, page, native.is_some(), save);
            true
        })
    }

    #[cfg(target_os = "macos")]
    fn mac_settings_content(
        &mut self,
        ctx: &Context,
        mut page: Page,
        toolbar: bool,
        mut save: bool,
    ) {
        let mut reset = false;
        egui::TopBottomPanel::bottom("settings-actions")
            .frame(
                egui::Frame::new()
                    .fill(studio::BAR)
                    .inner_margin(egui::Margin::symmetric(20, 12)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let restore = ui
                        .add_sized([82., 26.], egui::Button::new("恢复默认").corner_radius(7))
                        .on_hover_text("保留收藏夹、多屏布局与使用习惯记录");
                    reset = restore.clicked();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let submit = ui
                            .add_sized(
                                [88., 26.],
                                egui::Button::new(
                                    RichText::new("保存设置")
                                        .color(Color32::from_gray(24))
                                        .strong(),
                                )
                                .fill(ACCENT)
                                .corner_radius(7),
                            )
                            .on_hover_text("保存设置  ⌘S");
                        save |= submit.clicked();
                        #[cfg(test)]
                        ctx.data_mut(|d| {
                            d.insert_temp(
                                egui::Id::new("settings.footer.bounds"),
                                restore.rect.union(submit.rect),
                            )
                        });
                        let feedback = ctx.data(|d| {
                            d.get_temp::<(String, bool)>(egui::Id::new("nefkon.settings.feedback"))
                        });
                        let (message, error) = feedback
                            .unwrap_or_else(|| ("更改立即预览，保存后下次沿用".into(), false));
                        let label = if error {
                            RichText::new(&message).color(ui.visuals().error_fg_color)
                        } else {
                            RichText::new(&message).weak()
                        };
                        ui.add(egui::Label::new(label).truncate())
                            .on_hover_text(message);
                    });
                });
            });
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(studio::STRIP)
                    .inner_margin(egui::Margin::symmetric(22, 16)),
            )
            .show(ctx, |ui| {
                if !toolbar {
                    compact_pages(ui, &mut page);
                    ui.separator();
                }
                self.settings_body(ui, page, ui.available_height());
            });
        self.finish_settings(ctx, page, save, reset);
    }

    pub(super) fn preferences_ui(&mut self, ctx: &Context) {
        #[cfg(target_os = "macos")]
        if self.mac_chrome.separate_settings && self.mac_settings_window(ctx) {
            return;
        }
        let dialog_id = egui::Id::new("nefkon.settings.dialog");
        if self.preference_dialog
            && !egui::Popup::is_any_open(ctx)
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
        {
            self.preference_dialog = false;
        }
        let interactive = self.preference_dialog;
        if interactive {
            self.scale_shortcuts(ctx);
        }
        if !motion::window_retained(ctx, dialog_id, interactive) {
            return;
        }
        let page_id = egui::Id::new("nefkon.settings.page");
        let feedback_id = egui::Id::new("nefkon.settings.feedback");
        let mut page = ctx
            .data(|d| d.get_temp::<Page>(page_id))
            .unwrap_or_default();
        let mut open = interactive;
        let mut save =
            interactive && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::S));
        let mut reset = false;
        let content = ctx.content_rect();
        let available = content.size();
        // Settings is a bounded, centered dialog. Keep title/frame margins,
        // navigation and footer outside the scrolling body at every DPI.
        let width = 700_f32.min((available.x - 36.).max(240.));
        let height = 510_f32.min((available.y - 74.).max(115.));
        let compact = width < 530. || height < 190.;
        // Calculate from the *current* safe content rect. An Area anchor
        // uses the previous frame's measured size, which can briefly place
        // the footer below the edge after a sharp DPI/viewport change.
        let positioned = content.min
            + vec2(
                ((available.x - width - 16.) * 0.5).max(0.),
                ((available.y - height - 42.) * 0.5).max(0.),
            );
        egui::Window::new("设置")
            .id(dialog_id)
            .open(&mut open)
            .enabled(interactive)
            .interactable(interactive)
            .collapsible(false)
            .resizable(false)
            .fixed_pos(positioned)
            .constrain_to(content)
            .fixed_size(vec2(width, height))
            .show(ctx, |ui| {
                motion::popup_entry(ui);
                ui.set_width(width);
                ui.set_height(height);
                egui::TopBottomPanel::bottom("settings-embedded-actions")
                    .exact_height(36.)
                    .resizable(false)
                    .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(2, 4)))
                    .show_inside(ui, |ui| {
                        ui.horizontal(|ui| {
                            let reset_button = Icon::Reset
                                .button(ui, "恢复默认", false, ui.available_width() >= 280.)
                                .on_hover_text("恢复默认（保留收藏夹、多屏布局与使用习惯记录）");
                            reset = reset_button.clicked();
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let save_button = Icon::Save
                                        .button(ui, "保存设置", true, true)
                                        .on_hover_text("保存设置");
                                    save |= save_button.clicked();
                                    #[cfg(test)]
                                    ctx.data_mut(|d| {
                                        d.insert_temp(
                                            egui::Id::new("settings.footer.bounds"),
                                            save_button.rect.union(reset_button.rect),
                                        )
                                    });
                                    let (message, error) = ctx
                                        .data(|d| d.get_temp::<(String, bool)>(feedback_id))
                                        .unwrap_or_else(|| {
                                            ("更改即预览，保存后沿用".to_owned(), false)
                                        });
                                    let label = if error {
                                        RichText::new(&message).color(ui.visuals().error_fg_color)
                                    } else {
                                        RichText::new(&message).weak()
                                    };
                                    ui.add(egui::Label::new(label).truncate())
                                        .on_hover_text(message);
                                },
                            );
                        });
                    });
                let body_height = ui.available_height().max(20.);
                if !compact {
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(
                            vec2(160., body_height),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_width(160.);
                                ui.spacing_mut().item_spacing.y = 4.;
                                for p in Page::ALL {
                                    if page_button(ui, p, page == p, 160.) {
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
                    compact_pages(ui, &mut page);
                    ui.separator();
                    self.settings_body(ui, page, ui.available_height().max(18.));
                }
            });
        self.preference_dialog = open;
        self.finish_settings(ctx, page, interactive && save, interactive && reset);
    }

    fn finish_settings(&mut self, ctx: &Context, page: Page, save: bool, reset: bool) {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("nefkon.settings.page"), page));
        let result = if reset {
            Some(
                self.reset_settings_options(ctx)
                    .map(|()| "已恢复并保存默认设置"),
            )
        } else if save {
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
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("nefkon.settings.feedback"), feedback));
            ctx.request_repaint();
        }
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
            let start = ui.cursor().min.y;
            let title_size = if cfg!(target_os = "macos") { 15. } else { 17. };
            ui.label(RichText::new(page.label()).size(title_size).strong());
            if height >= 90. {
                ui.weak(page.subtitle());
            }
            ui.add_space(5.);
            let remaining = (height - (ui.cursor().min.y - start) - 5.).max(8.);
            let _output = egui::ScrollArea::vertical()
                .id_salt(("settings-scroll", page))
                .auto_shrink([false, false])
                .max_height(remaining)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 7.;
                    match page {
                        Page::Appearance => self.settings_appearance(ui),
                        Page::Workspace => self.settings_workspace(ui),
                        Page::Viewer => self.settings_viewer(ui),
                        Page::Workflow => self.settings_workflow(ui),
                    }
                });
            #[cfg(test)]
            ui.ctx().data_mut(|d| {
                d.insert_temp(
                    egui::Id::new("settings.body.bounds"),
                    (
                        _output.inner_rect,
                        _output.content_size,
                        _output.state.offset,
                    ),
                )
            });
        });
    }

    fn settings_appearance(&mut self, ui: &mut Ui) {
        group(ui, Icon::Display, "工作区外观", |ui| {
            ui.weak("选择常用工作区样式。");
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
        });
        group(ui, Icon::Display, "界面显示", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("界面比例");
                self.scale_selector(ui);
                if ui
                    .small_button(format!("推荐 {}%", preferences::DEFAULT_UI_SCALE))
                    .clicked()
                {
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
        });
        group(ui, Icon::Accessibility, "辅助功能", |ui| {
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
        });
        group(ui, Icon::Keyboard, "快捷键参考", |ui| {
            egui::CollapsingHeader::new("查看常用快捷键")
                .id_salt("settings-shortcuts")
                .show(ui, |ui| {
                    for (key, action) in [
                        ("Ctrl+O", "打开文件夹"),
                        ("Ctrl+L", "输入目录路径"),
                        #[cfg(target_os = "macos")]
                        ("⌘, / ⌘K", "打开设置"),
                        #[cfg(target_os = "macos")]
                        ("⌥⌘1 / 2 / 3", "图库 / 单图 / 对比"),
                        #[cfg(target_os = "macos")]
                        ("⌘S / ⌘W", "保存设置 / 关闭设置窗口"),
                        #[cfg(not(target_os = "macos"))]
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
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.weak(platform::shortcut(key).as_ref());
                                },
                            );
                        });
                    }
                });
        });
    }

    fn settings_workspace(&mut self, ui: &mut Ui) {
        group(ui, Icon::Panel, "面板", |ui| {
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
        });
        group(ui, Icon::Folder, "导航内容", |ui| {
            toggle(ui, "导航窗口", &mut self.show_navigator);
            toggle(ui, "收藏夹", &mut self.show_favorites);
            toggle(ui, "相册", &mut self.show_albums);
            ui.weak(format!("已收藏 {} 个文件夹", self.favorites.len()));
        });
        group(ui, Icon::Options, "工具栏", |ui| {
            toggle(ui, "显示工具栏", &mut self.show_toolbar);
            #[cfg(target_os = "macos")]
            if components::studio(ui.ctx()) && ui.ctx().viewport_id() != egui::ViewportId::ROOT {
                if ui
                    .add_enabled(self.show_toolbar, egui::Button::new("自定义工具栏…"))
                    .clicked()
                {
                    self.mac_chrome.native.customize();
                }
                ui.weak("拖动图标即可增删或重排快捷操作。");
                return;
            }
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
        });
    }

    fn settings_viewer(&mut self, ui: &mut Ui) {
        group(ui, Icon::Info, "照片辅助信息", |ui| {
            toggle(ui, "焦点显示", &mut self.show_focus);
            toggle(ui, "信息叠加", &mut self.show_overlay);
            toggle(ui, "辅助网格", &mut self.show_grid);
        });
        group(ui, Icon::Mode(ViewMode::Grid), "浏览器", |ui| {
            #[cfg(target_os = "macos")]
            if ui.ctx().viewport_id() != egui::ViewportId::ROOT {
                ui.horizontal(|ui| {
                    ui.label("默认缩略图大小");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().slider_width =
                            (ui.available_width() - 80.).clamp(80., 230.);
                        ui.add(egui::Slider::new(&mut self.thumb_size, 90.0..=250.).suffix(" px"));
                    });
                });
                return;
            }
            ui.label("默认缩略图大小");
            ui.add(egui::Slider::new(&mut self.thumb_size, 90.0..=250.).suffix(" px"));
        });
    }

    fn settings_workflow(&mut self, ui: &mut Ui) {
        group(ui, Icon::Engine, "显影引擎", |ui| {
            if self.mode.requires_specific_engine() {
                ui.label("当前启动参数指定专用显影引擎。");
            } else {
                let before = self.mode;
                ui.radio_value(&mut self.mode, Mode::CameraMatched, "机内色调基准 · Rust");
                ui.radio_value(&mut self.mode, Mode::Independent, "独立色调 · Rust");
                ui.radio_value(&mut self.mode, Mode::Auto, "自动选择可用引擎");
                if self.mode != before {
                    #[cfg(any(windows, target_os = "macos"))]
                    self.local_provider_ui.mode_changed();
                    self.request();
                }
            }
            ui.weak("机内色调来自 RAW 预览估算，不改变原片。");
        });
        #[cfg(any(windows, target_os = "macos"))]
        group(ui, Icon::Link, "可选 SDK 与适配器", |ui| {
            if self
                .local_provider_ui
                .controls(ui, self.preference_path.as_deref())
            {
                self.mode = Mode::CameraMatched;
                self.canvas = None;
                self.request();
            }
        });
        group(ui, Icon::Options, "工具管理", |ui| {
            if let Err(e) =
                self.tool_habits
                    .controls(ui, &self.tool_order, self.preference_path.as_deref())
            {
                self.status = format!("工具推荐设置失败：{e}");
            }
        });
        group(ui, Icon::Metadata, "元数据与保存", |ui| {
            ui.label(self.sync.label());
            if ui.button("更改记录保存方式").clicked() {
                self.choose_sync_mode();
                #[cfg(target_os = "macos")]
                ui.ctx()
                    .send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
            }
            if ui.button("管理 XMP / IPTC 预设").clicked() {
                self.utility.presets.open();
                #[cfg(target_os = "macos")]
                ui.ctx()
                    .send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
            }
        });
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
    fn long_setting_label_wraps_without_covering_toggle() {
        let ctx = Context::default();
        let mut value = false;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(220., 170.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let y = ui.cursor().min.y;
                    toggle(
                        ui,
                        "允许在当前工作区使用用户自定义的辅助信息显示模式",
                        &mut value,
                    );
                    assert!(ui.cursor().min.y - y > 35., "expected a wrapped text label");
                    assert!(!value);
                });
            },
        );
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

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_pages_keep_actions_visible_and_save_only_on_request() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
        let prefs = dir.path().join("preferences.toml");
        ws.preference_path = Some(prefs.clone());
        ws.show_grid = true;
        let id = egui::ViewportId::from_hash_of("nefkon.settings.window");
        let mut render = |size, page, toolbar, save| {
            let mut input = egui::RawInput {
                viewport_id: id,
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            };
            input.viewports.insert(id, Default::default());
            let _ = ctx.run(input, |ctx| {
                ws.mac_settings_content(ctx, page, toolbar, save);
                let footer = ctx
                    .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("settings.footer.bounds")))
                    .unwrap();
                assert!(
                    ctx.content_rect().contains_rect(footer),
                    "{page:?} {size:?}: {footer:?}"
                );
            });
        };
        for page in Page::ALL {
            render(vec2(400., 260.), page, false, false);
            render(vec2(580., 462.), page, true, false);
        }
        assert!(!prefs.exists());
        render(vec2(580., 462.), Page::Viewer, true, true);
        assert!(preferences::load(&prefs).unwrap().show_grid);
    }

    #[test]
    fn embedded_settings_shortcuts_save_and_close_only_preferences() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
        let prefs = dir.path().join("preferences.toml");
        ws.preference_path = Some(prefs.clone());
        ws.preference_dialog = true;
        ws.show_grid = true;
        let frame = |ws: &mut Workspace, key: Option<Key>| {
            let modifiers = if key == Some(Key::S) {
                egui::Modifiers::COMMAND
            } else {
                egui::Modifiers::NONE
            };
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(512., 288.),
                )),
                modifiers,
                events: key
                    .into_iter()
                    .map(|key| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers,
                    })
                    .collect(),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| ws.preferences_ui(ctx));
        };
        frame(&mut ws, None);
        assert!(!prefs.exists());
        frame(&mut ws, Some(Key::S));
        assert!(preferences::load(&prefs).unwrap().show_grid);
        ws.show_grid = false;
        frame(&mut ws, Some(Key::Escape));
        assert!(!ws.preference_dialog);
        assert!(preferences::load(&prefs).unwrap().show_grid);
        assert!(!dir.path().join("NefKon Edits").exists());
    }

    #[test]
    fn shared_setting_navigation_and_footer_at_scaled_window_sizes() {
        // Physical pixels divided by the OS scale and application zoom. Retina
        // and Windows high-DPI are simulated independently; no system setting is changed.
        let sizes = [
            (vec2(1280., 720.), 1., 1.),
            (vec2(1280., 720.), 1., 1.25),
            (vec2(1280., 720.), 1.25, 1.25),
            (vec2(1280., 720.), 1.5, 1.25),
            (vec2(1280., 720.), 2., 1.25),
            (vec2(1920., 1080.), 1.5, 1.5),
            (vec2(2560., 1600.), 2., 1.25),
            (vec2(1920., 1200.), 2., 1.75),
            (vec2(2560., 1600.), 2., 0.8),
        ];
        for (physical, native, app_scale) in sizes {
            let size = physical / (native * app_scale);
            let ctx = Context::default();
            let dir = tempfile::tempdir().unwrap();
            let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
            ws.preference_path = Some(dir.path().join("preferences.toml"));
            ws.preference_dialog = true;
            for page in Page::ALL {
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("nefkon.settings.page"), page));
                let mut input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                };
                input
                    .viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(native);
                let _ = ctx.run(input, |ctx| ws.preferences_ui(ctx));
                let content_rect = ctx.content_rect();
                ctx.data(|d| {
                    let footer = d.get_temp::<egui::Rect>(egui::Id::new("settings.footer.bounds")).unwrap();
                    assert!(content_rect.contains_rect(footer), "{physical:?} native={native} app={app_scale} {page:?}: {footer:?} not in {:?}", content_rect);
                    let (body, _, _) = d.get_temp::<(egui::Rect, Vec2, Vec2)>(egui::Id::new("settings.body.bounds")).unwrap();
                    assert!(body.bottom() <= footer.top() + 1., "body/controls overlap: {physical:?} {page:?}: {body:?} vs {footer:?}");
                    let nav = Page::ALL.map(|p| d.get_temp::<egui::Rect>(egui::Id::new(("settings.nav.bounds", p))).unwrap());
                    for (i, rect) in nav.iter().enumerate() {
                        assert!(content_rect.contains_rect(*rect), "{physical:?} {page:?}: navigation outside {rect:?}");
                        for other in &nav[..i] {
                            assert!(!rect.intersects(*other), "navigation overlaps {rect:?} {other:?}");
                        }
                    }
                });
            }
            assert!(!dir.path().join("preferences.toml").exists());
        }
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

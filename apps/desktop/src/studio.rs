//! Workspace chrome and context-sensitive controls for the photo desk.
use super::*;
mod icons;
use egui::{Align, Align2, FontId, Rect, Sense, StrokeKind};
pub(crate) use icons::Icon;

pub(super) const ORANGE: Color32 = Color32::from_rgb(255, 139, 60);
pub(super) const SELECTED: Color32 = Color32::from_rgb(76, 51, 37);
pub(super) const BAR: Color32 = Color32::from_rgb(37, 39, 42);
pub(super) const STRIP: Color32 = Color32::from_rgb(24, 26, 28);
pub(super) const CANVAS: Color32 = Color32::from_gray(17);
pub(super) const INSPECTOR_MIN: f32 = 282.;
const MUTED: Color32 = Color32::from_rgb(183, 187, 194);

pub(super) fn film_height(thumb: f32, height: f32) -> f32 {
    (104. * thumb / 168.).clamp(68., (height * 0.18).clamp(70., 158.))
}

pub(super) fn page(view: ViewMode, pinned: bool) -> ViewMode {
    match view {
        ViewMode::Grid | ViewMode::List => ViewMode::Grid,
        ViewMode::Single if !pinned => ViewMode::Single,
        _ => ViewMode::Two,
    }
}

fn panel_button(ui: &mut Ui, left: bool, active: bool) -> bool {
    let label = if left {
        "折叠或展开导航栏"
    } else {
        "折叠或展开调整栏"
    };
    let (r, response) = ui.allocate_exact_size(vec2(31., 28.), Sense::click());
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, active, label));
    let p = ui.painter();
    let selected = super::motion::progress(
        ui.ctx(),
        response.id.with("panel-active"),
        active,
        super::motion::Token::Selection,
    );
    let hover = super::motion::progress(
        ui.ctx(),
        response.id.with("panel-hover"),
        response.hovered() || response.has_focus(),
        super::motion::Token::Hover,
    );
    let c = super::motion::color(Color32::GRAY, Color32::from_gray(224), selected);
    if hover > 0.001 {
        p.rect_filled(r, 5., Color32::from_gray(67).gamma_multiply(hover));
    }
    let icon = Rect::from_center_size(r.center(), vec2(17., 14.));
    p.rect_stroke(icon, 2., (1.3, c), StrokeKind::Inside);
    let x = if left {
        icon.left() + 4.5
    } else {
        icon.right() - 4.5
    };
    p.rect_filled(
        Rect::from_center_size(egui::pos2(x, icon.center().y), vec2(3., 8.)),
        1.,
        c,
    );
    response.on_hover_text(label).clicked()
}

pub(super) fn text_tab(
    ui: &mut Ui,
    label: &str,
    accessible: &str,
    active: bool,
    width: f32,
) -> egui::Response {
    tab(ui, label, accessible, active, width, None)
}

pub(super) fn tab(
    ui: &mut Ui,
    label: &str,
    accessible: &str,
    active: bool,
    width: f32,
    icon: Option<Icon>,
) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(width, 28.), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            ui.is_enabled(),
            active,
            accessible,
        )
    });
    let p = ui.painter();
    let selected = super::motion::progress(
        ui.ctx(),
        resp.id.with("selected"),
        active,
        super::motion::Token::Selection,
    );
    let hovered = super::motion::progress(
        ui.ctx(),
        resp.id.with("hovered"),
        resp.hovered() || resp.has_focus(),
        super::motion::Token::Hover,
    );
    let color = super::motion::color(
        super::motion::color(MUTED, Color32::WHITE, hovered),
        ORANGE,
        selected,
    );
    let font = FontId::proportional(12.5);
    if let Some(icon) = icon {
        let text = p.layout_no_wrap(label.into(), font, color);
        if text.size().x + 26. <= r.width() {
            let left = r.center() - vec2((text.size().x + 23.) / 2., 0.);
            icon.paint(p, left + vec2(9., 0.), color);
            p.galley(left + vec2(23., -text.size().y / 2.), text, color);
        } else {
            icon.paint(p, r.center(), color);
        }
    } else {
        p.text(r.center(), Align2::CENTER_CENTER, label, font, color);
    }
    if selected > 0.001 || hovered > 0.001 {
        let dx = (r.width() * 0.34).min(29.) * (0.65 + 0.35 * selected);
        p.hline(
            r.center().x - dx..=r.center().x + dx,
            r.bottom() - 0.5,
            (1. + selected, color.gamma_multiply(selected.max(hovered))),
        );
    }
    if icon.is_some() {
        resp.on_hover_text(accessible)
    } else {
        resp
    }
}

pub(super) fn flat_controls(ui: &mut Ui) {
    let w = &mut ui.visuals_mut().widgets.inactive;
    w.bg_stroke = egui::Stroke::NONE;
    w.weak_bg_fill = Color32::TRANSPARENT;
}

impl Workspace {
    fn switch_panel(&mut self, ui: &mut Ui, left: bool) {
        let ctx = ui.ctx();
        let floating = ui_scale::floating_panels(ctx);
        let single = ui_scale::single_panel(ctx);
        let (role, panel) = if left {
            (monitors::Role::Browser, FloatingPanel::Navigation)
        } else {
            (monitors::Role::Inspector, FloatingPanel::Inspector)
        };
        let inspector = self.show_inspector && !self.monitors.open(monitors::Role::Inspector);
        let active = if floating {
            self.floating_panel == Some(panel)
        } else if left {
            self.show_navigation && (!single || !inspector)
        } else {
            inspector
        };
        if ui
            .add_enabled_ui(!self.monitors.open(role), |ui| {
                panel_button(ui, left, active)
            })
            .inner
        {
            self.toggle_studio_panel(ui.ctx(), left, active);
        }
    }

    pub(super) fn toggle_studio_panel(&mut self, ctx: &Context, left: bool, active: bool) {
        if ui_scale::floating_panels(ctx) {
            let panel = if left {
                FloatingPanel::Navigation
            } else {
                FloatingPanel::Inspector
            };
            self.floating_panel = (!active).then_some(panel);
        } else if left {
            self.show_navigation = !active;
            if ui_scale::single_panel(ctx) && !active {
                self.show_inspector = false;
            }
        } else {
            self.show_inspector = !active;
        }
    }

    pub(super) fn studio_bar(&mut self, ui: &mut Ui, commands: &[(CommandIcon, &str); 8]) {
        flat_controls(ui);
        let width = ui.available_width();
        let small = width < 770.;
        let icons = width < 970. || self.icons_only;
        self.switch_panel(ui, true);
        self.draw_command(ui, commands[0], icons, true);
        // Keep the workspace selector still when commands are hidden.
        if !small {
            for &item in &commands[1..=3] {
                self.draw_command(ui, item, true, true);
            }
        }
        if width >= 535. {
            let tab = if small { 28. } else { 61. };
            let center = ui.ctx().content_rect().center().x;
            ui.add_space((center - tab * 1.5 - 6. - ui.next_widget_position().x).max(0.));
            let selected = page(self.current_view(), self.reference.is_some());
            for (target, label) in [
                (ViewMode::Grid, "图库"),
                (ViewMode::Single, "单图"),
                (ViewMode::Two, "对比"),
            ] {
                let active = selected == target;
                let response = Icon::Mode(target).named_button(
                    ui,
                    label,
                    &format!("{label}工作区"),
                    active,
                    !small,
                );
                if response.on_hover_text(label).clicked() && !active {
                    self.set_view(target);
                }
            }
        }
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            self.switch_panel(ui, false);
            self.draw_command(ui, commands[7], icons, true);
            if small {
                ui.menu_button("•••", |ui| {
                    super::motion::popup_entry(ui);
                    ui.set_min_width(158.);
                    for &item in &commands[1..7] {
                        self.draw_command(ui, item, false, true);
                    }
                })
                .response
                .on_hover_text("更多工具");
            } else {
                for &item in commands[4..7].iter().rev() {
                    self.draw_command(ui, item, true, true);
                }
            }
        });
    }

    pub(super) fn compact_film(&self, ctx: &Context) -> bool {
        ui_scale::compact_editor(ctx)
            && ctx
                .data(|d| d.get_temp::<bool>(egui::Id::new("nefkon.compact-film")))
                .unwrap_or(true)
    }
    pub(super) fn film_height(&self, ctx: &Context) -> f32 {
        let h = film_height(self.thumb_size, ctx.content_rect().height());
        if self.compact_film(ctx) {
            h.min(72.)
        } else {
            h
        }
    }

    fn short_context_bar(&mut self, ctx: &Context, ui: &mut Ui) {
        let width = ui.available_width();
        let inline_zoom = width >= 330.;
        let popup_height = (ctx.content_rect().height() - 30.).max(24.);
        let mode = self.current_view();
        let caption = if self.reference.is_some() { "参考" } else { match mode {
            ViewMode::Grid => "网格", ViewMode::List => "列表", ViewMode::Single => "单图",
            ViewMode::Two => "双图", ViewMode::Four => "四图", ViewMode::BeforeAfter => "前后",
        }};
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            let picker = Icon::Mode(mode).named_button(ui, caption, "切换查看模式", true, true)
                .on_hover_text("切换查看模式");
            egui::Popup::menu(&picker).show(|ui| {
                motion::popup_entry(ui);
                egui::ScrollArea::vertical()
                    .id_salt("short-view-mode-menu")
                    .max_height(popup_height)
                    .show(ui, |ui| {
                for (mode, name) in [
                    (ViewMode::Grid, "缩略图网格"), (ViewMode::List, "缩略图列表"),
                    (ViewMode::Single, "单图"), (ViewMode::Two, "双图选片"),
                    (ViewMode::Four, "四图选片"), (ViewMode::BeforeAfter, "同图前后"),
                ] {
                    if ui.selectable_label(self.current_view() == mode && self.reference.is_none(), name).clicked() {
                        self.set_view(mode);
                        ui.close();
                    }
                }
                    });
            });
            let more = Icon::More.named_button(
                ui, "更多", "查看选项与筛选", self.filter_open || self.filter.active(), width >= 380.
            ).on_hover_text("查看选项与筛选");
            egui::Popup::menu(&more).show(|ui| {
                motion::popup_entry(ui);
                ui.set_min_width(220_f32.min(width));
                egui::ScrollArea::vertical()
                    .id_salt("short-view-options-menu")
                    .max_height(popup_height)
                    .show(ui, |ui| {
                if !self.grid {
                    let enabled = (self.canvas.is_some() && self.preview_state == PreviewState::Ready)
                        || self.reference.is_some();
                    if ui.add_enabled(enabled, egui::Button::new(if self.reference.is_some() {
                        "退出锁定参考"
                    } else { "锁定参考图" })).clicked() {
                        self.pin_reference();
                        ui.close();
                    }
                }
                if ui.button(if self.full_frame { "退出全屏" } else { "全屏" }).clicked() {
                    self.toggle_full_frame(ctx);
                    ui.close();
                }
                if let Some(compare) = self.compare_view.as_mut() {
                    if compare.kind == ViewMode::BeforeAfter {
                        let current = self.selected.as_ref().and_then(|path| self.edits.get(path))
                            .copied().unwrap_or_default().appearance();
                        compare.baseline_controls(ui, current);
                    }
                    ui.checkbox(&mut compare.linked, "联动缩放");
                }
                ui.separator();
                self.filter_row(ui, false);
                if !inline_zoom {
                    ui.separator();
                    ui.horizontal(|ui| self.zoom_row(ui, false));
                }
                    });
            });
            if inline_zoom {
                self.zoom_row(ui, false);
            } else if !self.grid && ui.available_width() >= 30.
                && Icon::Fit.button(ui, "适合窗口", false, false).clicked()
            {
                self.fit_view();
            }
        });
    }

    pub(super) fn context_bar(&mut self, ctx: &Context, ui: &mut Ui) {
        flat_controls(ui);
        let width = ui.available_width();
        let comparison = self.compare_view.is_some();
        // AppKit's true fullscreen hides the native toolbar behind the screen edge.
        // Keep all primary workspace navigation accessible in the content.
        let mac_os_fullscreen = cfg!(target_os = "macos")
            && ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        let all_modes = !self.show_toolbar || mac_os_fullscreen
            || ctx.content_rect().width() < if cfg!(target_os = "macos") { 700. } else { 580. };
        // Condense only when the existing mode/compare controls need the space.
        // Preserve the direct one-row viewer tools at ordinary single-photo sizes.
        if width < 580. && ctx.content_rect().height() < 360.
            && (all_modes || comparison || self.reference.is_some() || self.grid)
        {
            self.short_context_bar(ctx, ui);
            return;
        }
        let modes: &[ViewMode] = if all_modes {
            &[
                ViewMode::Grid,
                ViewMode::List,
                ViewMode::Single,
                ViewMode::Two,
                ViewMode::Four,
                ViewMode::BeforeAfter,
            ]
        } else if self.grid {
            &[ViewMode::Grid, ViewMode::List]
        } else if comparison || self.reference.is_some() {
            &[ViewMode::Two, ViewMode::Four, ViewMode::BeforeAfter]
        } else {
            &[]
        };
        let mut stack = false;
        // Reserve the whole zoom cluster before spending space on captions.
        let compare = comparison || self.reference.is_some();
        let compact = width < 610.;
        let captions = width >= if modes.len() > 3 { 735. } else { 618. };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            for &mode in modes {
                let active = self.current_view() == mode && self.reference.is_none();
                if icons::mode_button(ui, mode, active, captions) {
                    self.set_view(mode);
                }
            }
            if !self.grid {
                let caption = if self.reference.is_some() {
                    "退出锁定参考"
                } else {
                    "锁定参考图"
                };
                let enabled = (self.canvas.is_some() && self.preview_state == PreviewState::Ready)
                    || self.reference.is_some();
                if ui
                    .add_enabled_ui(enabled, |ui| {
                        Icon::Pin
                            .button(
                                ui,
                                caption,
                                self.reference.is_some(),
                                !compare && !compact || width >= 925.,
                            )
                            .on_hover_text(caption)
                    })
                    .inner
                    .clicked()
                {
                    self.pin_reference();
                }
            }
            if chrome::expand(ui, "全屏", false) {
                self.toggle_full_frame(ctx);
            }
            ui.separator();
            self.compare_menu(ui);
            if !self.grid && ui.available_size_before_wrap().x < 385. {
                let more = Icon::More
                    .button(ui, "更多", self.filter_open || self.filter.active(), false)
                    .on_hover_text("筛选与排序");
                egui::Popup::menu(&more).show(|ui| {
                    super::motion::popup_entry(ui);
                    ui.set_min_width(159.);
                    self.filter_row(ui, false);
                });
            } else {
                self.filter_row(ui, false);
            }
            if ui.available_size_before_wrap().x > 196. {
                self.zoom_row(ui, false);
            } else {
                stack = true;
            }
        });
        if stack {
            ui.horizontal(|ui| self.zoom_row(ui, false));
        }
    }

    pub(super) fn studio_footer(&mut self, ctx: &Context, ui: &mut Ui) {
        flat_controls(ui);
        let width = ui.available_width();
        let index = self
            .visible
            .iter()
            .position(|item| Some(&item.path) == self.selected.as_ref())
            .map_or(0, |i| i + 1);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            if self.grid && width >= 475. {
                let count = if self.marked.len() > 1 {
                    format!("已选 {} 张", self.marked.len())
                } else {
                    format!("{} 张照片", self.visible.len())
                };
                ui.label(RichText::new(count).color(MUTED));
            } else if width >= 475. {
                if toolbar_icon(ui, ToolbarIcon::Film, "胶片", self.show_strip) {
                    self.show_strip = !self.show_strip;
                }
                if self.show_strip && ui_scale::compact_editor(ctx) {
                    let compact = self.compact_film(ctx);
                    let caption = if compact {
                        "展开胶片"
                    } else {
                        "紧凑胶片"
                    };
                    if Icon::FilmSize
                        .button(ui, caption, !compact, width >= 805.)
                        .on_hover_text(caption)
                        .clicked()
                    {
                        ctx.data_mut(|d| {
                            d.insert_temp(egui::Id::new("nefkon.compact-film"), !compact)
                        });
                    }
                }
                if toolbar_icon(ui, ToolbarIcon::Info, "拍摄信息", self.show_overlay) {
                    self.show_overlay = !self.show_overlay;
                }
                if toolbar_icon(ui, ToolbarIcon::Focus, "焦点显示", self.show_focus) {
                    self.show_focus = !self.show_focus;
                    self.status = if self.show_focus {
                        "已显示相机记录的焦点（有记录时）"
                    } else {
                        "已隐藏焦点显示"
                    }
                    .into();
                }
                if toolbar_icon(ui, ToolbarIcon::Grid, "参考网格", self.show_grid) {
                    self.show_grid = !self.show_grid;
                }
                if toolbar_icon(ui, ToolbarIcon::Histogram, "直方图", self.viewer_histogram) {
                    self.viewer_histogram = !self.viewer_histogram;
                }
            }
            if !self.grid {
                self.loupe_button(ui);
                ui.menu_button("•••", |ui| {
                    super::motion::popup_entry(ui);
                    ui.set_min_width(174.);
                    ui.checkbox(&mut self.show_strip, "显示胶片");
                    ui.checkbox(&mut self.strip_vertical, "左侧胶片");
                    if width < 475. {
                        ui.checkbox(&mut self.show_overlay, "拍摄信息");
                        ui.checkbox(&mut self.show_grid, "参考网格");
                        ui.checkbox(&mut self.show_focus, "焦点显示");
                    }
                    ui.checkbox(&mut self.show_focus_box, "对焦区域框");
                    ui.checkbox(&mut self.show_focus_center, "记录中心点");
                    ui.separator();
                    ui.checkbox(&mut self.viewer_histogram, "图上直方图");
                    ui.menu_button("直方图通道", |ui| {
                        super::motion::popup_entry(ui);
                        for (i, label) in ["RGB", "红色通道", "绿色通道", "蓝色通道"]
                            .into_iter()
                            .enumerate()
                        {
                            if ui
                                .selectable_value(&mut self.viewer_channel, i, label)
                                .clicked()
                            {
                                self.viewer_histogram = true;
                                ui.close();
                            }
                        }
                    });
                    if ui
                        .checkbox(&mut self.filter.pair, "合并 RAW + JPEG")
                        .changed()
                    {
                        self.refresh();
                    }
                })
                .response
                .on_hover_text("查看器选项");
            }
            if width >= 740. {
                let hist = self.selected.as_ref().and_then(|p| self.history.get(p));
                let undo = hist.is_some_and(|h| !h.undo.is_empty());
                let redo = hist.is_some_and(|h| !h.redo.is_empty());
                for (enabled, icon, title, forward) in [
                    (undo, ToolbarIcon::Undo, "撤销 Ctrl+Z", false),
                    (redo, ToolbarIcon::Redo, "重做 Ctrl+Y", true),
                ] {
                    if ui
                        .add_enabled_ui(enabled, |ui| toolbar_icon(ui, icon, title, false))
                        .inner
                    {
                        self.history_step(forward);
                    }
                }
            }
            let space =
                (ui.available_width() - width * 0.5 - if width >= 740. { 127. } else { 70. })
                    .max(0.);
            ui.add_space(space);
            self.review_bar(ui, ctx, index, width < 650.);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_context_toolbar_uses_one_row() {
        let ctx = Context::default();
        let folder = tempfile::tempdir().unwrap();
        let mut ws = Workspace::new(&ctx, folder.path().into(), Mode::Independent, None);
        components::set_mode(&ctx, Appearance::Studio);
        for view in [ViewMode::Single, ViewMode::Grid] {
            ws.set_view(view);
            for width in [320., 440., 512.] {
                let _ = ctx.run(egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 250.))),
                    ..Default::default()
                }, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let response = ui.scope(|ui| ws.context_bar(ctx, ui)).response;
                        assert!(response.rect.height() <= 45., "toolbar wraps at {width}: {:?}", response.rect);
                    });
                });
            }
        }
    }

    #[test]
    fn page_preserves_subviews_and_pins() {
        assert!(page(ViewMode::List, false) == ViewMode::Grid);
        for view in [ViewMode::Two, ViewMode::Four, ViewMode::BeforeAfter] {
            assert!(page(view, false) == ViewMode::Two);
        }
        assert!(page(ViewMode::Single, true) == ViewMode::Two);
        assert!(page(ViewMode::Single, false) == ViewMode::Single);
    }
    #[test]
    fn strip_scales_with_thumbnails_but_leaves_room_for_photo() {
        assert!(film_height(250., 420.) < 80.);
        assert!(film_height(250., 960.) > film_height(100., 960.));
    }
}

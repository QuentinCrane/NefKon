//! Interface scale is relative to the OS display scale. Photo zoom stays in source pixels.
use super::*;
use nefkon_core::preferences::{DEFAULT_UI_SCALE, MAX_UI_SCALE, MIN_UI_SCALE, update_ui_scale};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FloatingPanel {
    Navigation,
    Inspector,
}

pub(super) fn floating_panels(ctx: &Context) -> bool {
    components::modern(ctx) && ctx.content_rect().width() < 700.
}

pub(super) fn single_panel(ctx: &Context) -> bool {
    components::modern(ctx) && ctx.content_rect().width() < 870.
}

pub(super) fn compact_editor(ctx: &Context) -> bool {
    let size = ctx.content_rect().size();
    size.x < 1120. || size.y < 650.
}

fn floating_panel_size(available: Vec2, preferred_width: f32) -> Vec2 {
    // Reserve frame, window title and a small margin in current logical space;
    // unlike the former minimum 155pt, this shrinks with a short high-DPI window.
    vec2(
        preferred_width.min((available.x - 20.).max(48.)),
        (available.y - 52.).max(24.),
    )
}

const STEPS: [u16; 12] = [80, 90, 100, 110, 115, 120, 125, 130, 140, 150, 160, 175];

pub(super) fn step(current: u16, larger: bool) -> u16 {
    if larger {
        STEPS
            .into_iter()
            .find(|&n| n > current)
            .unwrap_or(MAX_UI_SCALE)
    } else {
        STEPS
            .into_iter()
            .rev()
            .find(|&n| n < current)
            .unwrap_or(MIN_UI_SCALE)
    }
}

impl Workspace {
    pub(super) fn floating_panel_window(&mut self, ctx: &Context, panel: FloatingPanel, studio: bool) {
        let left = panel == FloatingPanel::Navigation;
        let full = ctx.content_rect();
        // Keep the title/primary toolbar reachable. On a very short window,
        // still reserve a minimal useful overlay rather than hiding the tool.
        let top = ctx.available_rect().top().clamp(
            full.top(), (full.bottom() - 100.).max(full.top()),
        );
        let area = egui::Rect::from_min_max(egui::pos2(full.left(), top), full.max);
        let size = floating_panel_size(area.size(), if studio && !left { 300. } else { 265. });
        let footer = !left && self.inspector == Inspector::Adjust && self.selected.is_some();
        let pinned_footer = footer && size.y >= 105.;
        let mut open = true;
        let title = if left { "浏览器板块" } else { "调整 / 信息" };
        let id = egui::Id::new(("floating-side-panel", left));
        let pos = egui::pos2(
            if left { area.left() + 6. } else { area.right() - size.x - 16. },
            area.top() + 5.,
        );
        if let Some(response) = egui::Window::new(title)
            .id(id)
            .open(&mut open)
            .default_pos(pos)
            .fixed_size(size)
            .constrain_to(area)
            .show(ctx, |ui| {
                ui.spacing_mut().scroll.floating = false;
                ui.spacing_mut().scroll.bar_width = 6.;
                let mut scroll = egui::ScrollArea::vertical()
                    .id_salt(("floating-whole-panel", left, &self.inspector))
                    .max_height((size.y - if pinned_footer { 34. } else { 0. }).max(24.))
                    .auto_shrink([false, false]);
                if !left && self.last_tool_query != self.tool_search {
                    scroll = scroll.vertical_scroll_offset(0.);
                    self.last_tool_query.clone_from(&self.tool_search);
                }
                scroll.show(ui, |ui| {
                    motion::popup_entry(ui);
                    if left {
                        self.navigation(ui);
                    } else {
                        self.inspector_ui_layout(ui, true);
                        if footer && !pinned_footer {
                            self.develop_footer(ui);
                        }
                    }
                });
                if pinned_footer {
                    self.develop_footer(ui);
                }
            })
        {
            let _bounds = response.response.rect;
            #[cfg(test)]
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("floating-side-bounds"), _bounds));
        }
        if !open {
            self.floating_panel = None;
        }
    }

    pub(super) fn reveal_inspector(&mut self, ctx: &Context) {
        self.show_inspector = true;
        if floating_panels(ctx) && !self.monitors.open(monitors::Role::Inspector) {
            self.floating_panel = Some(FloatingPanel::Inspector);
        }
    }

    pub(super) fn set_ui_scale(&mut self, ctx: &Context, percent: u16) {
        let percent = percent.clamp(MIN_UI_SCALE, MAX_UI_SCALE);
        if self.ui_scale == percent && self.ui_scale_error.is_none() {
            return;
        }
        self.ui_scale = percent;
        ctx.set_zoom_factor(f32::from(percent) / 100.);
        if self.reference_layout {
            return;
        }
        self.ui_scale_error = match &self.preference_path {
            Some(path) => update_ui_scale(path, percent).err().map(|e| e.to_string()),
            None => Some("未找到设置目录".into()),
        };
    }

    pub(super) fn scale_shortcuts(&mut self, ctx: &Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        let next = ctx.input_mut(|i| {
            let ctrl = egui::Modifiers::COMMAND;
            if i.consume_key(ctrl | egui::Modifiers::SHIFT, Key::Num0)
                || (self.selected.is_none() && i.consume_key(ctrl, Key::Num0))
            {
                Some(100)
            } else if i.consume_key(ctrl, Key::Plus) || i.consume_key(ctrl, Key::Equals) {
                Some(step(self.ui_scale, true))
            } else if i.consume_key(ctrl, Key::Minus) {
                Some(step(self.ui_scale, false))
            } else {
                None
            }
        });
        if let Some(scale) = next {
            self.set_ui_scale(ctx, scale);
        }
    }

    pub(super) fn scale_selector(&mut self, ui: &mut Ui) {
        let title = format!("界面 {}%", self.ui_scale);
        ui.menu_button(title, |ui| self.scale_choices(ui))
            .response
            .on_hover_text(
                platform::shortcut(
                    "缩放菜单、文字和控件    Ctrl + / −    Ctrl + Shift + 0 恢复 100%",
                )
                .as_ref(),
            );
        if let Some(error) = &self.ui_scale_error {
            ui.colored_label(ACCENT, "未保存").on_hover_text(error);
        }
    }

    pub(super) fn scale_choices(&mut self, ui: &mut Ui) {
        ui.set_min_width(146.);
        let height = (ui.ctx().content_rect().height() - 90.).max(100.);
        egui::ScrollArea::vertical()
            .max_height(height)
            .show(ui, |ui| {
                for percent in STEPS {
                    let label = match percent {
                        100 if DEFAULT_UI_SCALE == 100 => "100%    推荐".to_owned(),
                        100 => platform::shortcut("100%    Ctrl+Shift+0").into_owned(),
                        percent if percent == DEFAULT_UI_SCALE => format!("{percent}%    推荐"),
                        _ => format!("{percent}%"),
                    };
                    let r = ui.selectable_label(percent == self.ui_scale, label);
                    if r.clicked() && components::first_action(ui.ctx(), r.id) {
                        self.set_ui_scale(ui.ctx(), percent);
                        ui.close();
                    }
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actual_floating_panel_fits_short_and_resized_logical_windows() {
        let ctx = Context::default();
        let folder = tempfile::tempdir().unwrap();
        let photo = folder.path().join("test.jpg");
        image::RgbImage::from_pixel(32, 24, image::Rgb([90, 80, 70])).save(&photo).unwrap();
        components::set_mode(&ctx, Appearance::Studio);
        let mut ws = Workspace::new(&ctx, folder.path().into(), Mode::Independent, None);
        ws.selected = Some(photo);
        ws.adjustment_layout = AdjustmentLayout::Lightroom;
        for panel in [FloatingPanel::Inspector, FloatingPanel::Navigation] {
            for size in [vec2(650., 360.), vec2(440., 250.), vec2(512., 288.)] {
                ws.floating_panel = Some(panel);
                for _ in 0..3 {
                    let _ = ctx.run(egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..Default::default()
                    }, |ctx| {
                        egui::TopBottomPanel::top("floating-test-toolbar")
                            .exact_height(56.).show(ctx, |ui| { ui.label("toolbar"); });
                        ws.floating_panel_window(ctx, panel, true);
                    });
                }
                let bounds = ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("floating-side-bounds"))).unwrap();
                assert!(bounds.min.x >= -1. && bounds.min.y >= 54.
                    && bounds.max.x <= size.x + 1. && bounds.max.y <= size.y + 1.,
                    "floating panel {bounds:?} exceeds {size:?}");
            }
        }
    }

    #[test]
    fn shortcuts_change_the_ui_only() {
        let ctx = Context::default();
        let mut ws = Workspace::new(
            &ctx,
            PathBuf::from("missing-test-folder"),
            Mode::Independent,
            None,
        );
        ws.reference_layout = true;
        ws.fixed_zoom_percent = Some(13.);
        ws.ui_scale = 125;
        for (key, shifted, expected) in [
            (Key::Plus, true, 130),
            (Key::Minus, false, 125),
            (Key::Num0, false, 100),
            (Key::Equals, false, 110),
        ] {
            let modifiers = egui::Modifiers {
                ctrl: true,
                command: true,
                shift: shifted,
                ..Default::default()
            };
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
            let _ = ctx.run(input, |ctx| ws.scale_shortcuts(ctx));
            assert_eq!(ws.ui_scale, expected);
            assert_eq!(ws.fixed_zoom_percent, Some(13.));
        }
    }
    #[test]
    fn interface_scale_steps_stop_at_both_limits() {
        assert_eq!(step(80, false), 80);
        assert_eq!(step(175, true), 175);
        for pair in STEPS.windows(2) {
            assert_eq!(step(pair[0], true), pair[1]);
            assert_eq!(step(pair[1], false), pair[0]);
        }
        assert_eq!(step(123, true), 125);
        assert_eq!(step(123, false), 120);
    }
}

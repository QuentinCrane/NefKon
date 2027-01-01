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

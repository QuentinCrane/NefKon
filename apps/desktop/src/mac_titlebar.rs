//! AppKit owns the title, traffic lights and the Studio toolbar. Native
//! commands enter the same workspace actions as keyboard and pointer input.
use super::*;
use nefkon_desktop::{Titlebar, WindowState};

#[derive(Default)]
pub(super) struct Chrome {
    pub(super) native: Titlebar,
    pub(super) menus: bool,
    pub(super) separate_settings: bool,
}

// The full message remains available in the Status menu. A unified AppKit
// title bar has limited space next to its native controls; avoid turning a
// routine non-destructive save into an unreadable scrolling paragraph.
fn native_status_caption(status: &str, save_error: bool) -> &str {
    if save_error {
        "保存失败 · 查看状态"
    } else if status.starts_with("已保存到 NefKon Edits") {
        "调整已保存"
    } else {
        status
    }
}

impl Workspace {
    fn native_panel(&self, ctx: &Context, left: bool) -> bool {
        if ui_scale::floating_panels(ctx) {
            return self.floating_panel
                == Some(if left {
                    FloatingPanel::Navigation
                } else {
                    FloatingPanel::Inspector
                });
        }
        let inspector = self.show_inspector && !self.monitors.open(monitors::Role::Inspector);
        if left {
            self.show_navigation && (!ui_scale::single_panel(ctx) || !inspector)
        } else {
            inspector
        }
    }
    pub(super) fn mac_titlebar(&mut self, ctx: &Context, shortcuts: bool) -> (bool, bool, bool) {
        let studio = components::studio(ctx);
        let path = if self.grid {
            None
        } else {
            self.selected.as_deref()
        };
        let history = self.selected.as_ref().and_then(|p| self.history.get(p));
        let page = match studio::page(self.current_view(), self.reference.is_some()) {
            ViewMode::Grid => 0,
            ViewMode::Single => 1,
            _ => 2,
        };
        let mut hidden = 0;
        for (i, command) in [
            CommandIcon::Import,
            CommandIcon::Video,
            CommandIcon::External,
            CommandIcon::Slides,
            CommandIcon::Print,
            CommandIcon::Export,
        ]
        .iter()
        .enumerate()
        {
            if self.hidden_commands.contains(command) {
                hidden |= 1 << i;
            }
        }
        if studio && self.status_shown != self.status {
            self.status_shown.clone_from(&self.status);
            self.status_since = std::time::Instant::now();
            ctx.request_repaint_after(std::time::Duration::from_secs(4));
        }
        let status = if studio
            && (self.save_error
                || self.browser.scanning()
                || self.status_since.elapsed().as_secs() < 4)
        {
            native_status_caption(&self.status, self.save_error)
        } else {
            ""
        };
        let state = WindowState {
            studio,
            toolbar: self.show_toolbar,
            menus: self.mac_chrome.menus,
            focus: self.full_frame,
            enabled: shortcuts,
            selected: self.selected.is_some(),
            paste: self.clipboard.is_some() && self.selected.is_some(),
            edited: path.map_or(!self.dirty.is_empty(), |p| self.dirty.contains(p)),
            page,
            left: self.native_panel(ctx, true),
            right: self.native_panel(ctx, false),
            browser_docked: !self.monitors.open(monitors::Role::Browser),
            inspector_docked: !self.monitors.open(monitors::Role::Inspector),
            undo: history.is_some_and(|h| !h.undo.is_empty()),
            redo: history.is_some_and(|h| !h.redo.is_empty()),
            rotate: self.can_rotate(),
            hidden,
            file: path.is_some(),
            count: self.visible.len(),
        };
        let (native, action) =
            self.mac_chrome
                .native
                .update(state, path.unwrap_or(&self.current_dir), status);
        if !action.is_empty() {
            ctx.request_repaint();
        }
        if action == "exitFocus" {
            self.full_frame = false;
        } else if action == "toolbar" && !self.full_frame {
            self.show_toolbar = !self.show_toolbar;
            self.save_toolbar_state();
        } else if action == "settings" {
            // Preferences belongs to the app, even if a detached editor has
            // focus or the main canvas currently disallows photo shortcuts.
            self.open_settings(ctx);
        } else if shortcuts {
            match action.as_str() {
                "open" => self.request_folder_picker(ctx),
                "path" => self.request_directory_input(ctx),
                "save" => self.save_with_sync(),
                "undo" | "redo" => self.history_step(action == "redo"),
                "rotate" if self.can_rotate() => self.rotate_selected(ctx, 1),
                "adjust" => {
                    self.reveal_inspector(ctx);
                    self.inspector = Inspector::Adjust;
                }
                "grid" if page != 0 => self.set_view(ViewMode::Grid),
                "single" if page != 1 => self.set_view(ViewMode::Single),
                "compare" if page != 2 => self.set_view(ViewMode::Two),
                "left" if state.browser_docked => self.toggle_studio_panel(ctx, true, state.left),
                "right" if state.inspector_docked => {
                    self.toggle_studio_panel(ctx, false, state.right)
                }
                "menus" => self.mac_chrome.menus = !self.mac_chrome.menus,
                "batchExport" => self.utility.export(&self.current_dir),
                "list" => self.set_view(ViewMode::List),
                "four" => self.set_view(ViewMode::Four),
                "beforeAfter" => self.set_view(ViewMode::BeforeAfter),
                "fit" => self.fit_view(),
                "actual" => self.native_view(),
                "all" => self.mark_all(),
                "scaleUp" => self.set_ui_scale(ctx, ui_scale::step(self.ui_scale, true)),
                "scaleDown" => self.set_ui_scale(ctx, ui_scale::step(self.ui_scale, false)),
                "scaleReset" => self.set_ui_scale(ctx, 100),
                "import" => self.utility.import(&self.current_dir),
                "export" => self.open_export(ctx),
                "print" => self.utility.print(&self.current_dir),
                "slides" => self.utility.slideshow(),
                "video" => self.utility.video_info(),
                "external" => {
                    if let Some(p) = self.selected.as_deref() {
                        self.utility.external(p);
                    }
                }
                _ => {}
            }
        }
        (native, action == "copy", action == "paste")
    }
}

#[test]
fn mac_native_save_status_is_concise_without_changing_other_messages() {
    let saved = "已保存到 NefKon Edits；原图和尼康记录未改动。";
    assert_eq!(native_status_caption(saved, false), "调整已保存");
    assert_eq!(native_status_caption(saved, true), "保存失败 · 查看状态");
    for message in [
        "",
        "正在去杂色",
        "去杂色已完成",
        "正在导出…",
        "载入失败：文件已移动",
    ] {
        assert_eq!(native_status_caption(message, false), message);
    }
}

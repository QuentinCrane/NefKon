//! Modal quick export: one immutable photo/recipe/mode, one dispatch.
use super::*;

pub(super) struct QuickExport {
    path: PathBuf,
    edit: Edits,
    mode: Mode,
    return_focus: Option<egui::Id>,
    first_frame: bool,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Keep,
    Cancel,
    Jpeg,
    Tiff,
    Advanced,
}

// Only focus a node actually rendered in the current egui pass. Menu items
// disappear as soon as their popup closes; requesting their old IDs creates
// an invalid AccessKit tree and can panic the Windows accessibility adapter.
pub(super) fn register_focus_return(ctx: &Context, response: &egui::Response) {
    if !response.enabled() {
        return;
    }
    let pass = ctx.cumulative_pass_nr();
    let key = egui::Id::new("quick-export-live-return-targets");
    ctx.data_mut(|d| {
        let (previous, mut ids) = d.get_temp::<(u64, Vec<egui::Id>)>(key).unwrap_or_default();
        if previous != pass {
            ids.clear();
        }
        ids.push(response.id);
        d.insert_temp(key, (pass, ids));
    });
}

fn restore_focus(ctx: &Context, previous: Option<egui::Id>) {
    let pass = ctx.cumulative_pass_nr();
    let key = egui::Id::new("quick-export-live-return-targets");
    let live = ctx
        .data(|d| d.get_temp::<(u64, Vec<egui::Id>)>(key))
        .filter(|(current, _)| *current == pass);
    let target = live.and_then(|(_, ids)| {
        previous
            .filter(|id| ids.contains(id))
            .or_else(|| ids.first().copied())
    });
    ctx.memory_mut(|m| {
        if let Some(id) = m.focused() {
            m.surrender_focus(id);
        }
        if let Some(id) = target {
            m.request_focus(id);
        }
    });
    ctx.request_repaint();
}

impl Workspace {
    pub(super) fn open_export(&mut self, ctx: &Context) {
        if self.export_dialog.is_some() || self.utility.dialog_open() {
            return;
        }
        if let Some(path) = self.selected.clone().filter(|p| decode::is_raw(p)) {
            let edit = self.edits.get(&path).copied().unwrap_or_default();
            self.export_dialog = Some(QuickExport {
                path,
                edit,
                mode: self.mode,
                return_focus: ctx.memory(|m| m.focused()),
                first_frame: true,
            });
        } else {
            self.utility.export(&self.current_dir);
        }
    }

    pub(super) fn show_quick_export(&mut self, ctx: &Context) {
        let Some(mut target) = self.export_dialog.take() else {
            return;
        };
        let original = self.selected.as_ref() == Some(&target.path)
            && self.edits.get(&target.path).copied().unwrap_or_default() == target.edit
            && self.mode == target.mode;
        let response = egui::Modal::new(egui::Id::new("export-current-window")).show(ctx, |ui| {
            motion::popup_entry(ui);
            ui.set_width((ctx.content_rect().width() - 48.).clamp(180., 355.));
            ui.heading("导出当前照片");
            ui.strong(name(&target.path));
            ui.weak(format!(
                "已固定打开时配方 · {:+.2} EV",
                target.edit.effective().ev
            ));
            ui.label("目标：照片同目录 NefKon Exports");
            if !original {
                ui.label("当前选择已变化，本次仍导出上述照片及打开时配方。");
            }
            ui.checkbox(&mut self.small_export, "长边最多 2000 像素");
            ui.separator();
            let mut action = Action::Keep;
            let enabled = !self.exporting && !self.utility.busy();
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(enabled, egui::Button::new("JPEG · 8 位"))
                    .clicked()
                {
                    action = Action::Jpeg;
                }
                if ui
                    .add_enabled(enabled, egui::Button::new("TIFF · 16 位"))
                    .clicked()
                {
                    action = Action::Tiff;
                }
            });
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(enabled && original, egui::Button::new("高级导出设置…"))
                    .on_disabled_hover_text("当前选择或配方已改变。关闭后可重新打开高级导出。")
                    .clicked()
                {
                    action = Action::Advanced;
                }
                let cancel = ui.button("取消");
                if target.first_frame {
                    cancel.request_focus();
                }
                if cancel.clicked() {
                    action = Action::Cancel;
                }
            });
            action
        });
        target.first_frame = false;
        // Escape/backdrop takes precedence if another input arrived in that frame.
        let choice = if response.should_close() {
            Action::Cancel
        } else {
            response.inner
        };
        self.finish_quick_export(ctx, target, choice);
    }
    fn finish_quick_export(&mut self, ctx: &Context, target: QuickExport, choice: Action) {
        match choice {
            Action::Keep => self.export_dialog = Some(target),
            Action::Cancel => {
                restore_focus(ctx, target.return_focus);
            }
            Action::Advanced => {
                restore_focus(ctx, target.return_focus);
                self.utility.export(&self.current_dir)
            }
            Action::Jpeg | Action::Tiff => {
                restore_focus(ctx, target.return_focus);
                self.start_quick_export(
                    target.path,
                    target.edit,
                    target.mode,
                    if choice == Action::Jpeg { "jpg" } else { "tif" },
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snapshot_does_not_follow_new_selection_or_recipe_and_escape_does_not_export() {
        let ctx = Context::default();
        let mut ws = Workspace::new(
            &ctx,
            PathBuf::from("missing-test-folder"),
            Mode::Independent,
            None,
        );
        let a = PathBuf::from("a.NEF");
        let b = PathBuf::from("b.NEF");
        ws.selected = Some(a.clone());
        let before = Edits {
            ev: 1.25,
            ..Default::default()
        };
        ws.edits.insert(a.clone(), before);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            ws.open_export(ctx);
            ws.show_quick_export(ctx);
        });
        ws.selected = Some(b);
        ws.edits.insert(a.clone(), Edits::default());
        let target = ws.export_dialog.as_ref().unwrap();
        assert_eq!(target.path, a);
        assert_eq!(target.edit, before);
        let raw = egui::RawInput {
            events: vec![egui::Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| ws.show_quick_export(ctx));
        assert!(ws.export_dialog.is_none());
        assert!(!ws.exporting);
    }
    #[test]
    fn escape_restores_previous_focus_and_modal_tab_stays_inside() {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut ws = Workspace::new(
            &ctx,
            PathBuf::from("missing-test-folder"),
            Mode::Independent,
            None,
        );
        ws.selected = Some(PathBuf::from("A.NEF"));
        let mut outside = None;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let r = ui.button("original control");
                outside = Some(r.id);
                register_focus_return(ctx, &r);
                r.request_focus();
            });
        });
        let outside = outside.unwrap();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let r = ui.button("original control");
                register_focus_return(ctx, &r);
            });
            ws.open_export(ctx);
            ws.show_quick_export(ctx);
        });
        assert_eq!(
            ws.export_dialog.as_ref().unwrap().return_focus,
            Some(outside)
        );
        let cancel_focus = ctx.memory(|m| m.focused()).unwrap();
        assert_ne!(cancel_focus, outside);
        let event = |key, modifiers| egui::RawInput {
            focused: true,
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            modifiers,
            ..Default::default()
        };
        for modifiers in [egui::Modifiers::NONE, egui::Modifiers::SHIFT] {
            let _ = ctx.run(event(Key::Tab, modifiers), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let r = ui.button("original control");
                    register_focus_return(ctx, &r);
                });
                ws.show_quick_export(ctx);
            });
            assert_ne!(ctx.memory(|m| m.focused()), Some(outside));
            assert!(!ws.exporting);
        }
        let _ = ctx.run(event(Key::Escape, egui::Modifiers::NONE), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let r = ui.button("original control");
                register_focus_return(ctx, &r);
            });
            ws.show_quick_export(ctx);
        });
        assert!(ws.export_dialog.is_none() && !ws.exporting);
        assert_eq!(ctx.memory(|m| m.focused()), Some(outside));
    }

    #[test]
    fn disappearing_menu_item_cannot_be_focused_in_accesskit_tree() {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut ws = Workspace::new(
            &ctx,
            PathBuf::from("missing-test-folder"),
            Mode::Independent,
            None,
        );
        ws.selected = Some(PathBuf::from("A.NEF"));
        let mut root_id = None;
        let mut popup_id = None;
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let root = ui.button("file menu");
                register_focus_return(ctx, &root);
                root_id = Some(root.id);
                let popup = ui.button("temporary export menu item");
                popup_id = Some(popup.id);
                popup.request_focus();
                ws.open_export(ctx);
            });
            ws.show_quick_export(ctx);
        });
        assert_eq!(ws.export_dialog.as_ref().unwrap().return_focus, popup_id);
        let event = egui::RawInput {
            focused: true,
            events: vec![egui::Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let result = ctx.run(event, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let root = ui.button("file menu");
                assert_eq!(Some(root.id), root_id);
                register_focus_return(ctx, &root);
            });
            ws.show_quick_export(ctx);
        });
        assert!(ws.export_dialog.is_none());
        assert_eq!(ctx.memory(|m| m.focused()), root_id);
        let tree = result.platform_output.accesskit_update.unwrap();
        assert!(
            tree.nodes.iter().any(|(id, _)| *id == tree.focus),
            "focus must exist in emitted tree"
        );
    }

    #[test]
    #[ignore = "real RAW quick export with isolated copies and 16-bit pixel comparison"]
    fn delayed_selection_exports_only_frozen_source_and_recipe() {
        use nefkon_core::verify::Reference;
        use std::time::{Duration, Instant};
        let ctx = Context::default();
        let temp = tempfile::tempdir().unwrap();
        let samples = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples");
        let src_a = samples.join("DSC_4405.NEF");
        let src_b = samples.join("DSC_4301.NEF");
        let first = temp.path().join("actual");
        let expected = temp.path().join("expected");
        std::fs::create_dir(&first).unwrap();
        std::fs::create_dir(&expected).unwrap();
        let a = first.join("A.NEF");
        let b = first.join("B.NEF");
        let expected_a = expected.join("A.NEF");
        std::fs::copy(&src_a, &a).unwrap();
        std::fs::copy(&src_b, &b).unwrap();
        std::fs::copy(&src_a, &expected_a).unwrap();
        let mut ws = Workspace::new(&ctx, first.clone(), Mode::Independent, None);
        let frozen = Edits {
            ev: 1.25,
            ..Default::default()
        };
        ws.selected = Some(a.clone());
        ws.edits.insert(a.clone(), frozen);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            ws.open_export(ctx);
            ws.show_quick_export(ctx);
        });
        assert!(!first.join("NefKon Exports").exists());
        // Simulate a delayed app selection and edit notification during the modal.
        // No user click bypasses the modal.
        ws.select(Some(b.clone()));
        ws.edits.insert(
            a.clone(),
            Edits {
                ev: -2.5,
                ..Default::default()
            },
        );
        ws.mode = Mode::CameraMatched;
        ws.small_export = true;
        let snapshot = ws.export_dialog.take().unwrap();
        assert_eq!(snapshot.path, a);
        assert_eq!(snapshot.edit, frozen);
        assert_eq!(snapshot.mode, Mode::Independent);
        ws.finish_quick_export(&ctx, snapshot, Action::Tiff);
        let wait = |ws: &mut Workspace| {
            let deadline = Instant::now() + Duration::from_secs(60);
            while ws.exporting {
                ws.receive(&ctx);
                assert!(Instant::now() < deadline, "{}", ws.status);
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(ws.status.starts_with("已导出 +1.25 EV"), "{}", ws.status);
        };
        wait(&mut ws);
        assert!(ws.export_dialog.is_none());
        let outputs = catalog::scan(&first.join("NefKon Exports")).unwrap();
        assert_eq!(outputs.len(), 1);
        assert!(
            outputs[0]
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("A")
        );
        assert_eq!(ws.selected.as_ref(), Some(&b));
        assert_eq!(ws.edits[&a].ev, -2.5);
        // Direct explicit request, independent of current selection and modal state.
        ws.start_quick_export(expected_a, frozen, Mode::Independent, "tif");
        wait(&mut ws);
        let targets = catalog::scan(&expected.join("NefKon Exports")).unwrap();
        assert_eq!(targets.len(), 1);
        let actual = Reference::open(&outputs[0]).unwrap();
        let reference = Reference::open(&targets[0]).unwrap();
        assert_eq!(actual.pixels, reference.pixels);
        assert_eq!(actual.icc, reference.icc);
        assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&src_a).unwrap());
        assert_eq!(std::fs::read(&b).unwrap(), std::fs::read(&src_b).unwrap());
        println!(
            "frozen A (+1.25 EV, Independent), delayed B, matching {}x{} 16-bit TIFF and ICC",
            actual.pixels.width(),
            actual.pixels.height()
        );
    }
}

//! Exercise the desktop update loop with the events produced by egui-winit on macOS.
use super::*;
use eframe::App;
use std::time::{Duration, Instant};

struct Session {
    ws: Workspace,
    ctx: Context,
    _folder: tempfile::TempDir,
}

impl Session {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..4 {
            image::RgbImage::from_pixel(1280, 840, image::Rgb([64 * i, 72, 96]))
                .save(dir.path().join(format!("测试 {i}.png")))
                .unwrap();
        }
        let ctx = Context::default();
        components::set_mode(&ctx, Appearance::Studio);
        let ws = Workspace::new(&ctx, dir.path().into(), Mode::Independent, None);
        let mut test = Self {
            ws,
            ctx,
            _folder: dir,
        };
        test.ready();
        test
    }
    fn update(&mut self, modifiers: egui::Modifiers, events: Vec<egui::Event>) -> egui::FullOutput {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(1430., 859.),
            )),
            modifiers,
            events,
            ..Default::default()
        };
        self.ctx.run(input, |ctx| {
            self.ws.update(ctx, &mut eframe::Frame::_new_kittest())
        })
    }
    fn command(&mut self, key: Key, shift: bool) {
        let modifiers = egui::Modifiers {
            command: true,
            mac_cmd: true,
            shift,
            ..Default::default()
        };
        self.update(
            modifiers,
            vec![egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                repeat: false,
                modifiers,
            }],
        );
        self.update(
            Default::default(),
            vec![egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed: false,
                repeat: false,
                modifiers,
            }],
        );
    }
    fn ready(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            self.update(Default::default(), vec![]);
            if !self.ws.browser.opening()
                && self.ws.preview_state == PreviewState::Ready
                && self.ws.comparison_ready()
            {
                break;
            }
            assert!(Instant::now() < deadline, "{}", self.ws.info);
            std::thread::sleep(Duration::from_millis(3));
        }
    }
}

#[test]
fn pinned_reference_is_immutable_during_an_edit() {
    let mut s = Session::new();
    s.ws.pin_reference();
    let original = s.ws.reference.as_ref().unwrap().1.id();
    s.ws.change_edit(
        &s.ctx,
        Edits {
            ev: 1.,
            ..Default::default()
        },
    );
    s.ready();
    assert_ne!(s.ws.canvas.as_ref().unwrap().id(), original);
    assert_eq!(s.ws.reference.as_ref().unwrap().1.id(), original);
}

#[test]
fn command_rating_history_save_and_native_quit_before_autosave() {
    let mut s = Session::new();
    let path = s.ws.selected.clone().unwrap();
    s.command(Key::Num4, false);
    assert_eq!(s.ws.edits[&path].rating, 4);
    s.command(Key::Z, false);
    assert_eq!(s.ws.edits[&path].rating, 0);
    s.command(Key::Z, true);
    assert_eq!(s.ws.edits[&path].rating, 4);
    s.command(Key::S, false);
    assert_eq!(
        nefkon_core::recipe::load(&path).unwrap().1.unwrap().rating,
        4
    );
    s.command(Key::Num2, false);
    s.ws.on_exit();
    assert_eq!(
        nefkon_core::recipe::load(&path).unwrap().1.unwrap().rating,
        2
    );
}

#[test]
fn pinch_only_zooms_over_the_image() {
    let mut s = Session::new();
    let pinch = |x| {
        vec![
            egui::Event::PointerMoved(egui::pos2(x, 400.)),
            egui::Event::Zoom(1.12),
        ]
    };
    s.update(Default::default(), pinch(1350.));
    assert!(s.ws.fixed_zoom_percent.is_none());
    let before = s.ws.shown_percent.unwrap();
    s.update(Default::default(), pinch(650.));
    s.ready();
    assert!((s.ws.shown_percent.unwrap() - before * 1.12).abs() < 0.1);
}

#[test]
fn copy_paste_adjustments_preserves_destination_stars() {
    let mut s = Session::new();
    let mods = egui::Modifiers {
        command: true,
        mac_cmd: true,
        shift: true,
        ..Default::default()
    };
    s.ws.change_edit(
        &s.ctx,
        Edits {
            ev: 0.75,
            rating: 5,
            ..Default::default()
        },
    );
    s.update(mods, vec![egui::Event::Copy]);
    s.ws.step_photo(1);
    let path = s.ws.selected.clone().unwrap();
    s.command(Key::Num2, false);
    s.update(mods, vec![egui::Event::Paste("unrelated text".into())]);
    assert_eq!(s.ws.edits[&path].rating, 2);
    assert_eq!(s.ws.edits[&path].ev, 0.75);
}

#[test]
fn broken_file_and_rapid_navigation_never_publish_stale_pixels() {
    let mut s = Session::new();
    let broken = s._folder.path().join("broken.NEF");
    std::fs::write(&broken, b"not a camera file").unwrap();
    s.ws.open(broken.clone());
    let deadline = Instant::now() + Duration::from_secs(5);
    while s.ws.preview_state != PreviewState::Failed {
        s.update(Default::default(), vec![]);
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(s.ws.info.contains("载入失败"));
    for _ in 0..10 {
        s.ws.step_photo(1);
        s.ws.step_photo(-1);
    }
    s.ws.step_photo(1);
    s.ready();
    assert_ne!(s.ws.selected.as_ref(), Some(&broken));
    assert_eq!(
        s.ws.preview_pixels.as_ref().unwrap().pixels[0],
        Color32::from_rgb(0, 72, 96)
    );
}

#[test]
fn ratings_reorder_and_filter_only_when_needed() {
    use nefkon_core::catalog::Sort;
    let mut s = Session::new();
    let path = s.ws.selected.clone().unwrap();
    s.ws.filter.sort = Sort::RatingAsc;
    s.command(Key::Num5, false);
    assert_eq!(s.ws.visible.last().unwrap().path, path);
    s.ws.filter.ratings[6] = true;
    s.ws.refresh();
    assert_eq!(s.ws.visible.len(), 1);
    s.command(Key::Num0, false);
    assert!(s.ws.visible.is_empty());
}

#[test]
fn close_flushes_last_review_and_waits_for_export() {
    let mut s = Session::new();
    let path = s.ws.selected.clone().unwrap();
    s.command(Key::Num3, false);
    s.ws.exporting = true;
    let mut input = egui::RawInput::default();
    input
        .viewports
        .get_mut(&egui::ViewportId::ROOT)
        .unwrap()
        .events
        .push(egui::ViewportEvent::Close);
    let out = s.ctx.run(input, |ctx| {
        s.ws.update(ctx, &mut eframe::Frame::_new_kittest())
    });
    assert!(
        out.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .contains(&egui::ViewportCommand::CancelClose)
    );
    assert_eq!(
        nefkon_core::recipe::load(&path).unwrap().1.unwrap().rating,
        3
    );
}

#[test]
fn quick_command_chord_uses_keydown_modifiers_after_release() {
    let mut s = Session::new();
    let path = s.ws.selected.clone().unwrap();
    let mut shortcut = |key, shift| {
        let events = [true, false].map(|pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers {
                command: true,
                mac_cmd: true,
                shift,
                ..Default::default()
            },
        });
        s.update(Default::default(), events.to_vec());
    };
    shortcut(Key::Num5, false);
    shortcut(Key::Num0, true);
    assert_eq!(s.ws.edits[&path].rating, 5);
    assert_eq!(s.ws.ui_scale, 100);
}

#[test]
fn folder_switch_refresh_back_forward_and_failure_preserve_selection() {
    let mut s = Session::new();
    let original = s.ws.current_dir.clone();
    let second = s._folder.path().join("图库二");
    std::fs::create_dir(&second).unwrap();
    let image = second.join("照片.png");
    std::fs::copy(s.ws.selected.as_ref().unwrap(), &image).unwrap();
    s.ws.open(second.clone());
    s.ready();
    assert_eq!(s.ws.selected.as_ref(), Some(&image));
    s.ws.open(second.join("不存在"));
    s.ready();
    assert_eq!(s.ws.selected.as_ref(), Some(&image));
    assert!(s.ws.status.contains("无法打开目录"));
    s.ws.browse_history(false);
    s.ready();
    assert_eq!(s.ws.current_dir, original);
    s.ws.browse_history(true);
    s.ready();
    assert_eq!(s.ws.selected.as_ref(), Some(&image));
}

#[test]
fn rapid_selection_batches_and_reopen_preserve_identity() {
    let mut s = Session::new();
    let first = s._folder.path().join("测试 0.png");
    let original = std::fs::read(&first).unwrap();
    // Exercise many superseded requests and eight stable landing frames.
    for round in 0..8 {
        for offset in 0..24 {
            let index = (round + offset) % 4;
            let path = s._folder.path().join(format!("测试 {index}.png"));
            s.ws.select(Some(path));
            s.update(Default::default(), vec![]);
        }
        let index = round % 4;
        let path = s._folder.path().join(format!("测试 {index}.png"));
        s.ws.select(Some(path.clone()));
        s.ready();
        assert_eq!(s.ws.selected.as_ref(), Some(&path));
        assert_eq!(
            s.ws.preview_pixels.as_ref().unwrap().pixels[0],
            Color32::from_rgb(64 * index as u8, 72, 96)
        );
    }
    s.ws.select(Some(first.clone()));
    s.ready();
    s.command(Key::Num4, false);
    assert!(s.ws.flush());
    s.ws.open(first.clone());
    s.ready();
    assert_eq!(s.ws.selected.as_ref(), Some(&first));
    assert_eq!(s.ws.edits[&first].rating, 4);
    assert_eq!(std::fs::read(first).unwrap(), original);
}

#[test]
fn locked_recipe_blocks_close_and_retries_without_losing_edit() {
    let mut s = Session::new();
    let path = s.ws.selected.clone().unwrap();
    let recipe = nefkon_core::recipe::path_for(&path).unwrap();
    std::fs::create_dir_all(recipe.parent().unwrap()).unwrap();
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(recipe.with_extension("lock"))
        .unwrap();
    lock.try_lock().unwrap();
    let source = std::fs::read(&path).unwrap();
    s.command(Key::Num3, false);
    let mut input = egui::RawInput::default();
    input
        .viewports
        .get_mut(&egui::ViewportId::ROOT)
        .unwrap()
        .events
        .push(egui::ViewportEvent::Close);
    let out = s.ctx.run(input, |ctx| {
        s.ws.update(ctx, &mut eframe::Frame::_new_kittest())
    });
    assert!(
        out.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .contains(&egui::ViewportCommand::CancelClose)
    );
    assert!(s.ws.save_error && s.ws.dirty.contains(&path));
    assert_eq!(s.ws.edits[&path].rating, 3);
    assert!(!recipe.exists());
    lock.unlock().unwrap();
    s.command(Key::S, false);
    assert!(!s.ws.save_error && s.ws.dirty.is_empty());
    assert_eq!(
        nefkon_core::recipe::load(&path).unwrap().1.unwrap().rating,
        3
    );
    s.ws.open(path.clone());
    s.ready();
    assert_eq!(s.ws.edits[&path].rating, 3);
    assert_eq!(std::fs::read(path).unwrap(), source);
}

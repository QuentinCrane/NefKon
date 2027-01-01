//! Exercise the real exposure slider and asynchronous RAW pipeline without a display.
//! Includes preview compute, stops at egui texture submission before upload and scanout.
use super::*;
use nefkon_core::engine::Quality;
use std::time::{Duration, Instant};

fn slider_frame(ctx: &Context, ws: &mut Workspace, events: Vec<egui::Event>) -> egui::FullOutput {
    if ws.browser.opening() {
        return ctx.run(Default::default(), |ctx| ws.poll_open(ctx));
    }
    let mut next = ws.edits[ws.selected.as_ref().unwrap()];
    let before = next;
    let out = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(480., 140.),
            )),
            events,
            ..Default::default()
        },
        |ctx| {
            ws.receive(ctx);
            egui::CentralPanel::default().show(ctx, |ui| {
                let exposure=input_edit::ExposurePresentation::for_raw(ws.selected.as_deref().is_some_and(decode::is_raw));
                nx_slider(ui, "", exposure.key, &mut next.ev,
                    -exposure.range, exposure.range, exposure.factor, exposure.step);
            });
        },
    );
    if next != before {
        ws.change_edit(ctx, next);
    }
    out
}

fn await_frame(ctx: &Context, ws: &mut Workspace, expected: Edits) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        slider_frame(ctx, ws, vec![]);
        match ws.preview_state {
            PreviewState::Ready => {
                assert_eq!(ws.shown_edits, expected.effective());
                assert!(ws.info.contains(&format!("{:+.2} EV", expected.ev)));
                assert!(ws.canvas.is_some() && ws.preview_pixels.is_some());
                return;
            }
            PreviewState::Failed => panic!("preview failed: {}", ws.info),
            PreviewState::Loading => {
                assert!(Instant::now() < deadline, "preview timed out");
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
}

fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

#[test]
#[ignore = "requires a local NEF and release-mode timing"]
fn exposure_drag_latency() {
    let input = std::env::var_os("NEFKON_BENCH_NEF")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples/DSC_4301.NEF")
        });
    assert!(
        input.is_file() && decode::is_raw(&input),
        "provide NEFKON_BENCH_NEF"
    );
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("exposure.NEF");
    std::fs::copy(input, &path).unwrap();
    let ctx = Context::default();
    components::set_mode(&ctx, Appearance::Reference);
    let mut ws = Workspace::new(&ctx, path.clone(), Mode::Independent, None);
    await_frame(&ctx, &mut ws, Edits::default());
    println!("viewer path: {}", ws.info);
    // Independent synchronous reference: never shares the worker's rendered-frame cache.
    let prepared = ws
        .engines
        .select(Mode::Independent, &path, &Edits::default())
        .unwrap()
        .prepare(&path, Quality::Preview(2048))
        .unwrap();
    let center = slider_frame(&ctx, &mut ws, vec![])
        .shapes
        .into_iter()
        .find_map(|s| match s.shape {
            egui::Shape::Circle(c) if (c.radius - 5.0).abs() < 0.001 => Some(c.center),
            _ => None,
        })
        .expect("reference EV slider");
    let mut start = center;
    let mut seen = HashSet::new();
    let mut timings = Vec::new();
    for trial in 0..30 {
        let sign = if trial % 2 == 0 { 1.0 } else { -1.0 };
        let end = center + vec2(sign * (45. + trial as f32 * 3.), 0.);
        slider_frame(
            &ctx,
            &mut ws,
            vec![egui::Event::PointerMoved(start), button(start, true)],
        );
        let initial = ws.id;
        for step in 1..10 {
            let pos = start + (end - start) * (step as f32 / 10.);
            slider_frame(&ctx, &mut ws, vec![egui::Event::PointerMoved(pos)]);
            std::thread::sleep(Duration::from_millis(16));
        }
        let previous = ws.id;
        let timer = Instant::now();
        slider_frame(&ctx, &mut ws, vec![egui::Event::PointerMoved(end)]);
        assert!(
            ws.id > previous && ws.id - initial >= 8,
            "drag did not issue preview requests"
        );
        let edit = ws.edits[&path];
        assert!(
            edit.ev * sign > 0. && seen.insert(edit.ev.to_bits()),
            "duplicate or wrong target EV"
        );
        slider_frame(&ctx, &mut ws, vec![button(end, false)]);
        await_frame(&ctx, &mut ws, edit);
        let elapsed = timer.elapsed().as_secs_f64() * 1000.;
        timings.push(elapsed);
        let expected = image::DynamicImage::ImageRgb16(prepared.render(&edit).unwrap()).into_rgb8();
        let got = ws.preview_pixels.as_ref().unwrap();
        assert_eq!(ws.histogram, image_histogram(got));
        assert_eq!(
            got.size,
            [expected.width() as usize, expected.height() as usize]
        );
        assert!(
            got.pixels
                .iter()
                .zip(expected.pixels())
                .all(|(a, b)| a.to_array()[..3] == b.0),
            "stale preview pixels for EV {}",
            edit.ev
        );
        println!(
            "drag={} requests={} EV={:+.2} ready_ms={elapsed:.3}",
            trial + 1,
            ws.id - initial,
            edit.ev
        );
        start = end;
    }
    timings.sort_by(f64::total_cmp);
    println!(
        "drag n=30 p50_ms={:.3} p95_ms={:.3}",
        timings[14], timings[28]
    );
}

#[test]
#[ignore = "requires a registered local SDK, real RAW compare A/B; GPU upload excluded"]
fn identical_sdk_comparison_reuses_exact_full_frame() {
    let input = PathBuf::from(std::env::var_os("NEFKON_BENCH_INPUT").unwrap());
    let prefs = PathBuf::from(std::env::var_os("NEFKON_BENCH_SDK_PREF").unwrap());
    let registry = match nefkon_core::local_provider::load(Some(&prefs), None) {
        nefkon_core::local_provider::State::Ready(p) => Registry::with_local_provider(p).unwrap(),
        _ => panic!("SDK not enrolled"),
    };
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("comparison.NEF");
    std::fs::copy(&input, &path).unwrap();
    let before = std::fs::read(&path).unwrap();
    let mut expected = None;
    for i in 0..4 {
        for reuse in if i % 2 == 0 { [false, true] } else { [true, false] } {
            let ctx = Context::default();
            ctx.input_mut(|i| i.max_texture_side = 16384);
            let mut ws = Workspace::new_with_registry(&ctx, path.clone(), Mode::AlternateRequired, None, registry.clone());
            await_frame(&ctx, &mut ws, Edits::default());
            ws.set_view(ViewMode::BeforeAfter);
            let started = Instant::now();
            ws.native_view();
            loop {
                ws.comparison_update_with_reuse(&ctx, reuse);
                ws.receive(&ctx);
                let left = &ws.compare_view.as_ref().unwrap().panes[0];
                if ws.preview_state == PreviewState::Ready && ws.canvas_native && left.native_ready
                    && let Some(left_texture) = &left.texture
                {
                    assert_eq!(left.histogram.as_deref(), Some(&ws.histogram));
                    let same_texture = left_texture.id() == ws.canvas.as_ref().unwrap().id();
                    assert_eq!(same_texture, reuse);
                    if let Some(hist) = expected {
                        assert_eq!(hist, ws.histogram);
                    } else {
                        expected = Some(ws.histogram);
                    }
                    println!("COMPARE_REUSE round={i} reuse={reuse} both_ready_ms={:.3} same_texture={same_texture}", started.elapsed().as_secs_f64()*1000.);
                    break;
                }
                assert!(started.elapsed()<Duration::from_secs(60), "compare failed {} {}",ws.info,left.label);
                std::thread::sleep(Duration::from_millis(5));
            }
            if i==3 && reuse {
                let left = ws.compare_view.as_ref().unwrap().panes[0].texture.as_ref().unwrap().id();
                let left_hist = ws.histogram;
                ws.change_edit(&ctx, Edits { ev: 0.3, ..Edits::default() });
                await_frame(&ctx, &mut ws, Edits { ev: 0.3, ..Edits::default() });
                ws.comparison_update(&ctx);
                let pane = &ws.compare_view.as_ref().unwrap().panes[0];
                assert_eq!(pane.texture.as_ref().unwrap().id(), left);
                assert_eq!(pane.histogram.as_deref(), Some(&left_hist));
                assert_ne!(ws.canvas.as_ref().unwrap().id(), left);
                assert_ne!(ws.histogram, left_hist);
            }
            drop(ws);
        }
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
#[ignore = "real RAW non-destructive before/after and histogram ownership"]
fn compare_baseline_changes_only_left_frame_and_preserves_saved_recipe() {
    let input = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../samples/DSC_4405.NEF");
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("comparison.NEF");
    std::fs::copy(&input, &path).unwrap();
    let ctx = Context::default();
    ctx.input_mut(|i| i.max_texture_side = 16384);
    let mut ws = Workspace::new(&ctx, path.clone(), Mode::Independent, None);
    await_frame(&ctx, &mut ws, Edits::default());
    let edited = Edits {
        ev: -2.45,
        ..Default::default()
    };
    ws.change_edit(&ctx, edited);
    await_frame(&ctx, &mut ws, edited);
    assert!(ws.flush(), "{}", ws.status);
    let recipe = nefkon_core::recipe::path_for(&path).unwrap();
    let stored = std::fs::read(&recipe).unwrap();
    let right = ws.histogram;
    assert_eq!(right, image_histogram(ws.preview_pixels.as_ref().unwrap()));
    ws.set_view(ViewMode::BeforeAfter);
    assert_eq!(
        ws.compare_view.as_ref().unwrap().baseline_short(),
        "进入时快照"
    );
    let wait_left = |ws: &mut Workspace| {
        let end = Instant::now() + Duration::from_secs(45);
        ws.comparison_update(&ctx);
        loop {
            ws.receive(&ctx);
            if let Some(bins) = ws.compare_view.as_ref().unwrap().panes[0]
                .histogram
                .as_ref()
                && ws.compare_view.as_ref().unwrap().panes[0].texture.is_some()
            {
                return **bins;
            }
            assert!(Instant::now() < end, "left comparison not ready");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let entered = wait_left(&mut ws);
    assert_eq!(entered, right);
    ws.compare_view.as_mut().unwrap().before_original = true;
    let original = wait_left(&mut ws);
    assert_ne!(original, right, "left no-edit baseline must visibly differ");
    assert_eq!(
        ws.histogram, right,
        "right histogram must not become left histogram"
    );
    assert_eq!(ws.edits[&path], edited);
    assert_eq!(std::fs::read(&recipe).unwrap(), stored);
    ws.compare_view.as_mut().unwrap().before_original = false;
    assert_eq!(wait_left(&mut ws), entered);
    assert_eq!(ws.histogram, right);
    assert_eq!(std::fs::read(&recipe).unwrap(), stored);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        std::fs::read(&input).unwrap()
    );
    println!(
        "actual -2.45EV vs zero baseline, left distinct, right histogram and saved recipe unchanged"
    );
}

#[test]
#[ignore = "requires NEFKON_BENCH_NEF pointing to a supported NEF or NRW"]
fn raw_review_save_reopen_and_export() {
    review_round_trip(Mode::Independent);
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "requires NEFKON_BENCH_NEF pointing to a macOS supported RAW"]
fn core_image_review_save_reopen_and_export() {
    review_round_trip(Mode::CoreImage);
}

fn review_round_trip(mode: Mode) {
    use nefkon_core::verify::Reference;
    let input = PathBuf::from(std::env::var_os("NEFKON_BENCH_NEF").unwrap());
    assert!(decode::is_raw(&input));
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(input.file_name().unwrap());
    std::fs::copy(&input, &path).unwrap();
    let ctx = Context::default();
    // Headless egui uses a 2048px default; model a GPU supporting native-size
    // Z30 preview on every desktop platform, as the real renderer reports.
    ctx.input_mut(|i| i.max_texture_side = 16384);
    let open = || Workspace::new(&ctx, path.clone(), mode, None);
    let mut ws = open();
    let edit = Edits {
        ev: 0.75,
        warmth: 0.1,
        rating: 4,
        label: 2,
        ..Edits::default()
    };
    await_frame(&ctx, &mut ws, Edits::default());
    ws.change_edit(&ctx, edit);
    await_frame(&ctx, &mut ws, edit);
    ws.history_step(false);
    await_frame(&ctx, &mut ws, Edits::default());
    ws.history_step(true);
    await_frame(&ctx, &mut ws, edit);
    assert!(ws.flush(), "{}", ws.status);
    let adjusted = ws.preview_pixels.take().unwrap();
    drop(ws);
    let mut ws = open();
    await_frame(&ctx, &mut ws, edit);
    assert_eq!(ws.edits[&path], edit);
    assert!(adjusted == *ws.preview_pixels.as_ref().unwrap());
    ws.native_view();
    await_frame(&ctx, &mut ws, edit);
    assert!(ws.canvas_native);
    let full = ws.preview_pixels.take().unwrap();
    ws.small_export = false;
    ws.export_selected("tif");
    let deadline = Instant::now() + Duration::from_secs(45);
    while ws.exporting {
        ws.receive(&ctx);
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(ws.status.starts_with("已导出"), "{}", ws.status);
    let outputs = catalog::scan(&temp.path().join("NefKon Exports")).unwrap();
    assert_eq!(outputs.len(), 1);
    let out = Reference::open(&outputs[0]).unwrap();
    let rendered = image::DynamicImage::ImageRgb16(out.pixels);
    println!(
        "exported {} × {} {}",
        rendered.width(),
        rendered.height(),
        ws.info
    );
    assert!(jobs::to_color(&rendered) == *full);
    #[cfg(target_os = "macos")]
    assert_eq!(out.icc, platform::srgb_profile().unwrap());
    ws.fit_view();
    await_frame(&ctx, &mut ws, edit);
    assert!(!ws.canvas_native);
    assert!(adjusted == *ws.preview_pixels.as_ref().unwrap());
    assert!(std::fs::read(&input).unwrap() == std::fs::read(&path).unwrap());
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
#[ignore = "requires local independently decodable RAW files"]
fn sequential_raw_navigation() {
    let root = tempfile::tempdir().unwrap();
    let source = PathBuf::from(std::env::var_os("NEFKON_BENCH_NEF").unwrap());
    let mut inputs = vec![source];
    if let Some(path) = std::env::var_os("NEFKON_READ_AHEAD_DIR") {
        inputs = std::fs::read_dir(path)
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .filter(|p| decode::is_raw(p))
            .collect();
        inputs.sort();
    }
    assert!(!inputs.is_empty());
    let mut paths = Vec::new();
    for i in 0..9 {
        let src = &inputs[i % inputs.len()];
        let dest = root
            .path()
            .join(format!("{i:02}"))
            .with_extension(src.extension().unwrap());
        std::fs::copy(src, &dest).unwrap();
        paths.push(dest);
    }
    let ctx = Context::default();
    let mut ws = Workspace::new(&ctx, paths[0].clone(), Mode::Independent, None);
    await_frame(&ctx, &mut ws, Edits::default());
    let mut times = Vec::new();
    let mut frames = Vec::new();
    for (i, path) in paths.iter().enumerate().skip(1) {
        std::thread::sleep(Duration::from_millis(400));
        let start = Instant::now();
        ws.step_photo(1);
        await_frame(&ctx, &mut ws, Edits::default());
        let ms = start.elapsed().as_secs_f64() * 1000.;
        assert_eq!(ws.selected.as_ref(), Some(path));
        println!("next {i} ready_ms={ms:.3} {}", ws.info);
        times.push(ms);
        frames.push((path, ws.preview_pixels.clone().unwrap(), ws.histogram));
    }
    for (path, pixels, histogram) in frames {
        let want = ws
            .engines
            .select(Mode::Independent, path, &Edits::default())
            .unwrap()
            .prepare(path, Quality::Preview(2048))
            .unwrap()
            .render(&Edits::default())
            .unwrap();
        let want = jobs::to_color(&image::DynamicImage::ImageRgb16(want));
        assert!(pixels.as_ref() == &want);
        assert_eq!(histogram, image_histogram(&want));
    }
    // Race through older requests and verify that an obsolete frame
    // cannot overwrite the final selection.
    for _ in 0..7 {
        ws.step_photo(-1);
        std::thread::sleep(Duration::from_millis(12));
    }
    await_frame(&ctx, &mut ws, Edits::default());
    assert_eq!(ws.selected.as_ref(), Some(&paths[1]));
    let edit = Edits {
        ev: 0.65,
        contrast: 0.35,
        sharpness: 0.25,
        ..Edits::default()
    };
    ws.change_edit(&ctx, edit);
    await_frame(&ctx, &mut ws, edit);
    let want = ws
        .engines
        .select(Mode::Independent, &paths[1], &edit)
        .unwrap()
        .prepare(&paths[1], Quality::Preview(2048))
        .unwrap()
        .render(&edit)
        .unwrap();
    assert!(
        ws.preview_pixels.as_deref()
            == Some(&jobs::to_color(&image::DynamicImage::ImageRgb16(want)))
    );
    times.sort_by(f64::total_cmp);
    println!(
        "next photo n=8 median_ms={:.3} max_ms={:.3}",
        (times[3] + times[4]) / 2.,
        times[7]
    );
}

#[test]
fn tool_drag_in_both_layouts() {
    use tool_order::Block;
    for compact in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        let mut ws = Workspace::new(&ctx, temp.path().to_owned(), Mode::Independent, None);
        let settings = temp.path().join("preferences.toml");
        ws.preference_path = Some(settings.clone());
        ws.sorting_tools = true;
        let frame = |ws: &mut Workspace, events: Vec<egui::Event>| {
            let mut rows = Vec::new();
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(340., 800.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            rows = ws.tool_sorter(ui, compact);
                        });
                    });
                },
            );
            rows
        };
        frame(&mut ws, vec![]);
        for (source, target, outside) in [
            (Block::Detail, Block::Basic, true),
            (Block::Detail, Block::Basic, false),
            (Block::Detail, Block::Batch, false),
        ] {
            let rows = frame(&mut ws, vec![]);
            assert_eq!(rows.len(), if compact { 13 } else { 14 });
            let center = |b| rows.iter().find(|r| r.0 == b).unwrap().1.center();
            let start = center(source);
            let mut end = center(target);
            if outside {
                end.x = 500.;
            }
            let old = ws.tool_order.clone();
            frame(
                &mut ws,
                vec![egui::Event::PointerMoved(start), button(start, true)],
            );
            frame(&mut ws, vec![egui::Event::PointerMoved(end)]);
            assert_eq!(ws.tool_order, old);
            frame(&mut ws, vec![button(end, false)]);
            if outside {
                assert_eq!(ws.tool_order, old);
                continue;
            }
            let idx = old.iter().position(|&b| b == target).unwrap();
            assert_eq!(ws.tool_order[idx], source);
            let saved = nefkon_core::preferences::load(&settings).unwrap();
            assert_eq!(tool_order::restore(&saved.tool_order), ws.tool_order);
        }
    }
}

/// Exercises the actual worker, asset storage, mask coverage and editor export.
/// Choose a local RAW with a recognizable subject or landscape.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires NEFKON_BENCH_NEF, the pinned model and a native ORT runtime"]
fn macos_smart_mask_round_trip() -> nefkon_core::Result<()> {
    use nefkon_core::{
        mask_assets::{MaskAssets, sha256_file},
        masks::{MaskOp, MaskShape},
    };
    use smart_mask::{Backend, infer, persist};
    let input = PathBuf::from(std::env::var_os("NEFKON_BENCH_NEF").unwrap());
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join(input.file_name().unwrap());
    std::fs::copy(&input, &path)?;
    let hash = sha256_file(&path)?;
    let (registry, mode, source_mode) = match std::env::var_os("NEFKON_BENCH_PROVIDER") {
        Some(p) => {
            let nefkon_core::local_provider::State::Ready(provider) =
                nefkon_core::local_provider::load(None, Some(std::path::Path::new(&p)))
            else {
                return Err("invalid test provider".into());
            };
            let registry = apple_raw::registry(Registry::with_local_provider(provider)?);
            assert!(registry.has_core_image());
            (registry, Mode::Auto, Mode::CameraMatched)
        }
        None => (
            apple_raw::registry(Registry::default()),
            Mode::CoreImage,
            Mode::CoreImage,
        ),
    };
    let mut edit = Edits::default();
    let layer = edit.masks.add_layer().unwrap();
    edit.masks.layers[layer].adjustments.ev = 1.;
    for backend in [Backend::Cpu, Backend::CoreMl] {
        smart_mask::retire();
        let mut prior = None;
        for cold in [true, false] {
            let result = infer(&path, source_mode, None, backend, None, &|| false)?;
            assert_eq!(result.cold_session, cold);
            let found = result
                .candidates
                .first()
                .ok_or("fixture has no recognized region")?;
            println!(
                "{backend:?} cold={cold} host={:.1}ms inference={:.1}ms rss={:?} nodes={:?} labels={:?}",
                result.host_elapsed_ms,
                result.inference_ms,
                result.peak_rss_bytes_observed,
                result.provider_nodes,
                result
                    .candidates
                    .iter()
                    .map(|v| &v.label)
                    .collect::<Vec<_>>()
            );
            if let Some(previous) = prior {
                assert!(found.alpha == previous);
            }
            prior = Some(found.alpha.clone());
            if backend == Backend::CoreMl && !cold {
                let id = persist(&path, found)?;
                edit.masks
                    .push_component(layer, MaskOp::Add, MaskShape::Raster { content_sha256: id })
                    .unwrap();
            }
        }
    }
    assert!(infer(&path, source_mode, None, Backend::CoreMl, None, &|| true).is_err());
    smart_mask::retire();
    edit.masks
        .push_component(
            layer,
            MaskOp::Add,
            MaskShape::Linear {
                start: [0.2, 0.5],
                end: [0.8, 0.5],
            },
        )
        .unwrap();
    let ctx = Context::default();
    ctx.input_mut(|i| i.max_texture_side = 16384);
    let open = || Workspace::new_with_registry(&ctx, path.clone(), mode, None, registry.clone());
    let mut ws = open();
    await_frame(&ctx, &mut ws, Edits::default());
    let base = ws.preview_pixels.clone();
    ws.change_edit(&ctx, edit);
    await_frame(&ctx, &mut ws, edit);
    if mode == Mode::Auto {
        assert!(ws.info.contains("local RGB16"), "{}", ws.info);
    }
    let changed = ws.preview_pixels.take();
    assert!(base != changed);
    assert!(ws.flush(), "{}", ws.status);
    drop(ws);
    let mut ws = open();
    await_frame(&ctx, &mut ws, edit);
    assert!(ws.preview_pixels == changed);
    let assets = MaskAssets::load(&path, &ws.edits[&path])?;
    let prepared = ws
        .engines
        .select(mode, &path, &edit)?
        .prepare(&path, Quality::Preview(768))?;
    let alpha = prepared
        .render_mask_preview_with_assets(&edit, Some(layer), &assets, &|| false)?
        .unwrap();
    assert!(alpha.as_raw().iter().any(|&v| v > 0 && v < 65535));
    // Check the optimized view against separate calls with real persisted AI
    // assets. A neutral placeholder or a silent Rust fallback must not pass.
    let sample = prepared
        .render_mask_preview_with_assets(&edit, None, &assets, &|| false)?
        .unwrap();
    let reference = prepared.render_with_assets(&edit, &assets)?;
    let mut seen = Vec::new();
    let view = nefkon_core::render::MaskView {
        layer,
        sample_base: true,
        overlay_edge: 384,
        cancelled: &|| false,
        emit: &mut |which, img| {
            seen.push(which);
            if which.is_some() {
                let reduced = image::DynamicImage::ImageRgb16(alpha.clone())
                    .thumbnail(384, 384)
                    .into_rgb16();
                assert!(*img == reduced);
            } else {
                assert!(*img == sample);
            }
        },
    };
    let actual = prepared
        .render_with_mask_view(&edit, &assets, view)
        .unwrap()?;
    assert_eq!(seen, [Some(layer), None]);
    assert!(actual == reference);
    if mode == Mode::Auto {
        assert_eq!(
            prepared.actual_source().unwrap().provider,
            "local RGB16 + Rust raster"
        );
    }
    ws.small_export = false;
    ws.export_selected("tif");
    let deadline = Instant::now() + Duration::from_secs(60);
    while ws.exporting {
        ws.receive(&ctx);
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(ws.status.starts_with("已导出"), "{}", ws.status);
    let files = catalog::scan(&tmp.path().join("NefKon Exports"))?;
    assert_eq!(files.len(), 1);
    let out = nefkon_core::verify::Reference::open(&files[0])?;
    let full = ws
        .engines
        .select(mode, &path, &edit)?
        .prepare(&path, Quality::Full)?;
    let expected = full.render_with_assets(&edit, &assets)?;
    if mode == Mode::Auto {
        assert_eq!(
            full.actual_source().unwrap().provider,
            "local RGB16 + Rust raster"
        );
    }
    assert!(expected == out.pixels);
    assert_eq!(sha256_file(&path)?, hash);
    Ok(())
}

/// Same bytes and provider for every request. Direct inference deliberately
/// bypasses the UI's bounded result cache to measure the actual worker path.
#[test]
#[ignore = "requires a local RAW, configured smart-mask model and runtime"]
fn smart_mask_stage_cost() -> nefkon_core::Result<()> {
    use sha2::{Digest, Sha256};
    use smart_mask::{Backend, infer, retire};
    let photo = PathBuf::from(std::env::var_os("NEFKON_BENCH_NEF").ok_or("missing sample")?);
    let backend = match std::env::var("NEFKON_BENCH_BACKEND").as_deref() {
        Ok("coreml") => Backend::CoreMl,
        Ok("cuda") => Backend::Cuda,
        _ => Backend::Cpu,
    };
    let source = nefkon_core::mask_assets::sha256_file(&photo)?;
    let mut fingerprint = None;
    let idle = std::env::var_os("NEFKON_BENCH_IDLE").is_some();
    let analysis = if std::env::var_os("NEFKON_BENCH_ANALYSIS_CACHE").is_some() {
        let viewer = Registry::default();
        let edit = Edits::default();
        let _ = viewer
            .select(Mode::CameraMatched, &photo, &edit)?
            .prepare_for_view(&photo, Quality::Preview(768))?;
        Some(viewer.for_analysis())
    } else {
        None
    };
    for round in 0..3 {
        retire();
        for n in 0..3 {
            if idle && round == 2 && n == 2 {
                std::thread::sleep(Duration::from_secs(16));
            }
            let v = infer(
                &photo,
                Mode::CameraMatched,
                None,
                backend,
                analysis.as_ref(),
                &|| false,
            )?;
            let mut h = Sha256::new();
            for c in &v.candidates {
                h.update(c.category_id.to_le_bytes());
                h.update(c.instance_index.unwrap_or(u32::MAX).to_le_bytes());
                h.update(c.confidence.to_bits().to_le_bytes());
                h.update(c.coverage.to_bits().to_le_bytes());
                h.update(&c.alpha);
            }
            let current: [u8; 32] = h.finalize().into();
            assert!(!v.candidates.is_empty());
            if let Some(previous) = fingerprint {
                assert_eq!(current, previous, "same-file result drifted");
            } else {
                fingerprint = Some(current);
            }
            assert_eq!(v.cold_session, n == 0 || (idle && round == 2 && n == 2));
            if let Ok(expected) = std::env::var("NEFKON_BENCH_SELECTED") {
                assert_eq!(v.selected_query_model, expected == "1");
            }
            println!(
                "MASK_STAGE backend={:?} round={} request={} cold={} selected={} host_ms={:.3} source_ms={:.3} worker_start_ms={:.3} load_ms={:.3} inference_ms={:.3} post_ms={:.3} worker_ms={:.3} rss={} count={} cache={:?} cache_ms={:.3} fingerprint={:02x?}",
                backend,
                round,
                n,
                v.cold_session,
                v.selected_query_model,
                v.host_elapsed_ms,
                v.source_prepare_ms,
                v.worker_start_ms,
                v.load_ms,
                v.inference_ms,
                v.post_ms,
                v.elapsed_ms,
                v.peak_rss_bytes_observed.unwrap_or_default(),
                v.candidates.len(),
                v.compiled_cache,
                v.compiled_cache_ms.unwrap_or_default(),
                current
            );
        }
    }
    retire();
    assert_eq!(nefkon_core::mask_assets::sha256_file(&photo)?, source);
    Ok(())
}

/// Uses the same Workspace, actual slider widget and preview worker as the
/// desktop. Timing stops at texture submission, not physical display scanout.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "real local RAW/raster/SDK in isolated test directory"]
fn mac_exposure_provider_latency() {
    let input = PathBuf::from(std::env::var_os("NEFKON_BENCH_INPUT").unwrap());
    let setting = std::env::var("NEFKON_BENCH_PROVIDER").unwrap();
    let mode = match setting.as_str() {
        "camera" => Mode::CameraMatched,
        "coreimage" => Mode::CoreImage,
        "sdk" => Mode::Auto,
        _ => Mode::Independent,
    };
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(input.file_name().unwrap());
    std::fs::copy(&input, &path).unwrap();
    let ctx = Context::default();
    components::set_mode(&ctx, Appearance::Reference);
    let base = if mode == Mode::Auto {
        let pref = PathBuf::from(std::env::var_os("NEFKON_BENCH_SDK_PREF").unwrap());
        match nefkon_core::local_provider::load(Some(&pref), None) {
            nefkon_core::local_provider::State::Ready(p) => Registry::with_local_provider(p).unwrap(),
            _ => panic!("local SDK not enrolled"),
        }
    } else { Registry::default() };
    let mut ws = Workspace::new_with_registry(&ctx, path.clone(), mode, None, apple_raw::registry(base));
    let wait = |ws: &mut Workspace, expected: Edits| {
        let until = Instant::now() + Duration::from_secs(25);
        loop {
            slider_frame(&ctx, ws, vec![]);
            match ws.preview_state {
                PreviewState::Ready => {
                    assert_eq!(ws.shown_edits.ev, expected.ev);
                    assert!(ws.canvas.is_some() && ws.preview_pixels.is_some());
                    break;
                }
                PreviewState::Failed => panic!("{}", ws.info),
                _ => { assert!(Instant::now() < until, "preview timeout"); std::thread::sleep(Duration::from_millis(1)); }
            }
        }
    };
    wait(&mut ws, Edits::default());
    println!("backend={setting} actual={}",ws.info);
    let center = slider_frame(&ctx, &mut ws, vec![]).shapes.into_iter().find_map(|s| match s.shape {
        egui::Shape::Circle(c) if (c.radius - 5.0).abs() < 0.001 => Some(c.center), _ => None
    }).expect("reference EV slider");
    let mut start = center;
    let mut timings = vec![];
    for trial in 0..6 {
        let sign = if trial % 2 == 0 {1.} else {-1.};
        let end=center+vec2(sign*(45.+trial as f32*7.),0.);
        slider_frame(&ctx,&mut ws,vec![egui::Event::PointerMoved(start),button(start,true)]);
        let initial=ws.id;
        for step in 1..10 {
            let pos=start+(end-start)*(step as f32/10.);
            slider_frame(&ctx,&mut ws,vec![egui::Event::PointerMoved(pos)]);
            std::thread::sleep(Duration::from_millis(16));
        }
        let timer=Instant::now();
        slider_frame(&ctx,&mut ws,vec![egui::Event::PointerMoved(end)]);
        let input_ms=timer.elapsed().as_secs_f64()*1000.;
        let edit=ws.edits[&path];
        assert!(edit.ev*sign>0. && ws.id>initial);
        slider_frame(&ctx,&mut ws,vec![button(end,false)]);
        wait(&mut ws,edit);
        let elapsed=timer.elapsed().as_secs_f64()*1000.;
        assert_eq!(ws.histogram,image_histogram(ws.preview_pixels.as_ref().unwrap()));
        timings.push(elapsed);
        println!("backend={setting} trial={} req={} ev={:+.2} input_ms={input_ms:.3} ready_ms={elapsed:.3}",trial+1,ws.id-initial,edit.ev);
        start=end;
    }
    timings.sort_by(f64::total_cmp);
    println!("backend={setting} n={} p50_ms={:.3} max_ms={:.3}",timings.len(),(timings[2]+timings[3])/2.,timings[5]);
    if setting == "sdk" {
        for edge in [512,2048] {
            let mut times=Vec::new();
            for ev in [-0.37,0.73,-0.83] {
                let edits=Edits{ev,..Default::default()};
                let timer=Instant::now();
                let prepared=ws.engines.select(mode,&path,&edits).unwrap().prepare(&path,Quality::Preview(edge)).unwrap();
                let image=prepared.render(&edits).unwrap();
                assert!(image.width().max(image.height())<=edge);
                times.push(timer.elapsed().as_secs_f64()*1000.);
            }
            times.sort_by(f64::total_cmp);
            println!("exact SDK edge={edge} median_ms={:.3}",times[1]);
        }
        let neutral=Edits::default();
        ws.change_edit(&ctx,neutral);
        wait(&mut ws,neutral);
        let base=ws.preview_pixels.clone().unwrap();
        for ev in [-0.5,0.5,-1.,1.] {
            let at=Instant::now();
            let speculative=crate::exposure_feedback::image(&base,ev);
            let immediate_ms=at.elapsed().as_secs_f64()*1000.;
            let changed=Edits{ev,..neutral};
            ws.change_edit(&ctx,changed);
            wait(&mut ws,changed);
            let actual=crate::exposure_feedback::image(ws.preview_pixels.as_ref().unwrap(),0.);
            assert_eq!(actual.size,speculative.size);
            let mut errors=Vec::with_capacity(actual.pixels.len()*3);
            for (a,b) in actual.pixels.iter().zip(speculative.pixels.iter()) {
                for (a,b) in a.to_array()[..3].iter().zip(&b.to_array()[..3]) {
                    errors.push(a.abs_diff(*b));
                }
            }
            let mae=errors.iter().map(|x|f64::from(*x)).sum::<f64>()/errors.len() as f64;
            errors.sort_unstable();
            println!("feedback ev={ev:+.2} cpu_ms={immediate_ms:.3} mae_8bit={mae:.3} p95={}",errors[errors.len()*95/100]);
        }
    }
    assert!(std::fs::read(&path).unwrap()==std::fs::read(&input).unwrap());
}

/// Cross-check the real enrolled legacy and v3 adapters on the same local
/// copied RAW. No downloaded SDK or synthetic output is used.
#[cfg(any(target_os="macos",windows))]
#[test]
#[ignore="requires separate explicitly enrolled legacy and v3 SDK configs"]
fn sdk_preview_session_real_exact_and_cancel() {
    use std::sync::atomic::{AtomicBool,Ordering};
    let path=PathBuf::from(std::env::var_os("NEFKON_BENCH_INPUT").unwrap());
    let before=std::fs::read(&path).unwrap();
    let registry=|key| {
        let pref=PathBuf::from(std::env::var_os(key).unwrap());
        match nefkon_core::local_provider::load(Some(&pref),None) {
            nefkon_core::local_provider::State::Ready(p)=>Registry::with_local_provider(p).unwrap(),
            _=>panic!("SDK not enrolled")
        }
    };
    let old=registry("NEFKON_BENCH_SDK_OLD_PREF");
    let new=registry("NEFKON_BENCH_SDK_PREF");
    let mode=Mode::AlternateRequired;
    let zero=Edits::default();
    let selected=new.select(mode,&path,&zero).unwrap();
    let warm=selected.prepare_for_view(&path,Quality::Preview(2048)).unwrap();
    let reference=old.select(mode,&path,&zero).unwrap().prepare_for_view(&path,Quality::Preview(2048)).unwrap();
    let mut seq=vec![zero,Edits{ev:0.5,..zero},Edits{ev:-0.5,..zero},zero];
    // Explicit WB/tint group, several different values and a return to as-shot.
    for (ev,k,t) in [(0.1,4100,-2.),(-0.4,5200,1.),(0.6,6100,2.),(0.,4500,0.)] {
        seq.push(Edits{ev,native_wb:3,native_kelvin:k,native_tint:Some(t),..zero});
    }
    seq.push(zero);
    // Complex options deliberately use the clean legacy path.
    seq.push(Edits{native_picture:1,ev:0.3,..zero});
    seq.push(Edits{ev:-0.25,..zero});
    for (i,e) in seq.iter().enumerate() {
        let t=Instant::now();
        let expected=reference.render(e).unwrap();
        let legacy=t.elapsed().as_secs_f64()*1000.;
        let t=Instant::now();
        let actual=warm.render(e).unwrap();
        let live=t.elapsed().as_secs_f64()*1000.;
        assert!(expected==actual,"exact SDK stage {i}");
        println!("SDK_EXACT stage={i} legacy_ms={legacy:.3} v3_ms={live:.3}");
    }
    let flag=AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(||{std::thread::sleep(Duration::from_millis(40));flag.store(true,Ordering::Release);});
        let cancelled=warm.render_controlled(&Edits{ev:1.17,..zero},&||flag.load(Ordering::Acquire));
        assert!(cancelled.is_err(),"superseded SDK frame published");
    });
    let target=Edits{ev:-0.72,..zero};
    assert!(reference.render(&target).unwrap()==warm.render(&target).unwrap(),"post-cancel or idle SDK output");
    // Retire from idle, then request another uncached value. Current source unchanged.
    std::thread::sleep(Duration::from_secs(9));
    let target=Edits{ev:0.83,..zero};
    assert!(reference.render(&target).unwrap()==warm.render(&target).unwrap(),"post-cancel or idle SDK output");
    assert!(std::fs::read(&path).unwrap()==before,"source changed");
    println!("SDK_EXACT PASS stage_count={} + stale cancel + idle re-open; source intact",seq.len());
}

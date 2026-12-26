//! Exercise the real exposure slider and asynchronous RAW pipeline without a display.
//! The clock stops at egui texture submission. GPU execution and scanout are outside this test.
use super::*;
use nefkon_core::engine::Quality;
use std::time::{Duration, Instant};

fn slider_frame(ctx: &Context, ws: &mut Workspace, events: Vec<egui::Event>) -> egui::FullOutput {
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
                nx_slider(ui, "", "EV", &mut next.ev, -5., 5., 1., 0.01);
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
            egui::Shape::Circle(c) if (c.radius - 5.4).abs() < 0.001 => Some(c.center),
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

use super::*;
use egui::{Pos2, Rect};

// Slider focus is useful for arrows but is not text entry. Preserve literal
// backslashes inside real path/search/value editors while allowing preview
// comparison keys after a slider interaction.
fn typing(ctx: &Context) -> bool {
    ctx.memory(|m| m.focused())
        .is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some())
}
pub(super) fn held_before_key(ctx: &Context) -> bool {
    !typing(ctx)
        && !egui::Popup::is_any_open(ctx)
        && ctx.input(|i| {
            i.focused && i.modifiers == egui::Modifiers::NONE && i.key_down(Key::Backslash)
        })
}
#[derive(Clone, Copy, PartialEq)]
enum Basis {
    Original,
    Ai,
}

impl Basis {
    fn edits(self, current: Edits) -> Edits {
        let e = current.effective().appearance();
        match self {
            Self::Ai => Edits {
                ai_denoise: 0,
                ai_last_amount: 0,
                ai_detail: 0,
                ai_model: 0,
                ..e
            },
            Self::Original => Edits {
                turns: e.turns,
                straighten: e.straighten,
                crop: e.crop,
                distortion: e.distortion,
                perspective: e.perspective,
                camera_fit: e.camera_fit.filter(|c| c.geometry).map(|mut c| {
                    c.tone = false;
                    c.chroma = None;
                    c
                }),
                ..Default::default()
            },
        }
    }
}

#[derive(Default)]
pub(super) struct Loupe {
    basis: Option<Basis>,
    fixed: Option<Vec2>,
    pane: Option<Box<ComparePane>>,
}

impl Loupe {
    pub(super) fn pending(&mut self, id: u64) -> Option<&mut ComparePane> {
        self.pane.as_deref_mut().filter(|p| p.request == id)
    }
    pub(super) fn active(&self) -> bool {
        self.basis.is_some()
    }
    pub(super) fn pin(&mut self, pt: Pos2, image: Rect) {
        if self.fixed.take().is_none() {
            self.fixed = Some((pt - image.min) / image.size());
        }
    }
    fn toggle(&mut self, basis: Basis) {
        if self.basis == Some(basis) {
            *self = Self::default()
        } else {
            self.basis = Some(basis);
        }
    }
}

fn sample(center: Vec2, image: Vec2, side: f32) -> Rect {
    let span = (Vec2::splat(side) / image).min(Vec2::splat(1.));
    let origin = (center - span * 0.5).clamp(Vec2::ZERO, Vec2::splat(1.) - span);
    Rect::from_min_size(origin.to_pos2(), span)
}

impl Workspace {
    fn can_compare_detail(&self) -> bool {
        self.current_view() == ViewMode::Single
            && self.reference.is_none()
            && self.canvas.is_some()
            && self.canvas_tool == CanvasTool::None
            && !(self.embedded && self.selected.as_deref().is_some_and(decode::is_raw))
    }
    pub(super) fn loupe_button(&mut self, ui: &mut Ui) {
        if !self.can_compare_detail() {
            return;
        }
        let active = self.loupe.active();
        let title = match self.loupe.basis {
            Some(Basis::Ai) => "退出 AI 对比",
            Some(_) => "退出对比",
            None => "局部对比",
        };
        if studio::Icon::Detail.button(ui,title,active,ui.available_width() >= 530.)
            .on_hover_text(
                "局部对比，移动鼠标查看同一区域，单击固定或释放。按住反斜杠键（\\）暂看调整前，保留构图。",
            )
            .clicked()
        {
            if active {
                self.loupe = Default::default()
            } else {
                self.loupe.toggle(Basis::Original)
            }
        }
    }
    pub(super) fn ai_loupe_button(&mut self, ui: &mut Ui) {
        if self.can_compare_detail()
            && ui
                .selectable_label(self.loupe.basis == Some(Basis::Ai), "对比 AI 去杂色前后")
                .on_hover_text("仅关闭左侧的 AI 去杂色，保留其他调整。单击画面固定选区。")
                .clicked()
        {
            self.loupe.toggle(Basis::Ai);
        }
    }
    fn request_before(&mut self, basis: Basis) {
        let Some(path) = self.selected.clone() else {
            return;
        };
        let mut edits = basis.edits(self.shown_edits);
        let automatic_original = basis == Basis::Original
            && self.mode == Mode::CameraMatched
            && self
                .edits
                .get(&path)
                .is_none_or(|edit| edit.camera_fit.is_none());
        if automatic_original {
            // Compare edits against the same automatic camera starting point,
            // not an unnecessarily dark unrelated uncalibrated conversion.
            edits.camera_fit = None;
        }
        let stamp = CompareStamp {
            path,
            edits,
            mode: if automatic_original {
                Mode::CameraMatched
            } else if basis == Basis::Ai || self.mode == Mode::CameraMatched {
                // A manual fit or AI comparison has already captured its
                // exact displayed geometry/color. Do not apply an extra fit.
                Mode::Independent
            } else {
                self.mode
            },
            embedded: false,
            full_pixels: self.canvas_native,
        };
        if self.loupe.pane.as_ref().and_then(|p| p.stamp.as_ref()) == Some(&stamp) {
            return;
        }
        self.compare_serial += 1;
        let mut pane = Box::new(ComparePane {
            request: self.compare_serial,
            ..Default::default()
        });
        let req = Request {
            mask_overlay: None,
            id: pane.request,
            path: stamp.path.clone(),
            edit: stamp.edits,
            mode: stamp.mode,
            embedded: false,
            full_pixels: stamp.full_pixels,
        };
        pane.stamp = Some(stamp);
        pane.failed = self
            .jobs
            .comparison
            .send((req, Arc::downgrade(&pane.ticket)))
            .is_err();
        self.loupe.pane = Some(pane);
    }
    pub(super) fn draw_loupe(
        &mut self,
        ui: &Ui,
        tex: &TextureHandle,
        viewport: Rect,
        image: Rect,
        hovered: bool,
    ) {
        let ctx = ui.ctx();
        if !self.can_compare_detail()
            || (self.loupe.basis == Some(Basis::Ai) && self.shown_edits.effective().ai_denoise == 0)
        {
            self.loupe = Default::default();
            return;
        }
        let held = !self.utility.dialog_open() && held_before_key(ctx);
        if !held && !self.loupe.active() {
            // Keep the fitted baseline for repeated key presses. Release full-resolution
            // textures immediately when leaving the temporary comparison.
            if self
                .loupe
                .pane
                .as_ref()
                .is_some_and(|p| p.failed || p.stamp.as_ref().is_some_and(|s| s.full_pixels))
            {
                self.loupe.pane = None;
            }
            return;
        }
        let basis = self.loupe.basis.unwrap_or(Basis::Original);
        let title = if basis == Basis::Ai {
            "去杂色前"
        } else {
            "调整前"
        };
        let painter = ui.painter().with_clip_rect(viewport);
        let label = |pt: Pos2, text: &str| {
            painter.rect_filled(
                Rect::from_min_size(pt, vec2(14. + text.chars().count() as f32 * 13., 24.)),
                4.,
                Color32::from_black_alpha(210),
            );
            painter.text(
                pt + vec2(7., 12.),
                egui::Align2::LEFT_CENTER,
                text,
                egui::FontId::proportional(13.),
                Color32::WHITE,
            );
        };
        let corner = viewport.min + vec2(8., 8.);
        if self.preview_state != PreviewState::Ready {
            label(corner, "等待当前预览");
            return;
        }
        self.request_before(basis);
        let Some(pane) = self.loupe.pane.as_ref() else {
            return;
        };
        let Some(before) = pane.texture.as_ref() else {
            label(
                corner,
                if pane.failed {
                    "对比载入失败"
                } else {
                    "正在载入对比…"
                },
            );
            return;
        };
        if held {
            painter.image(
                before.id(),
                image,
                Rect::from_min_size(Pos2::ZERO, Vec2::splat(1.)),
                Color32::WHITE,
            );
            label(corner, title);
            return;
        }
        let visible = image.intersect(viewport);
        if !visible.is_positive() {
            return;
        }
        let point = self.loupe.fixed.unwrap_or_else(|| {
            let pt = ui
                .input(|i| i.pointer.hover_pos())
                .filter(|p| hovered && visible.contains(*p))
                .unwrap_or(visible.center());
            (pt - image.min) / image.size()
        });
        let side = ((viewport.width() - 28.) / 2.)
            .min(viewport.height() * 0.4)
            .min(240.)
            .floor();
        if side < 32. {
            return;
        }
        let scale = (tex.size_vec2().x / image.width() / ctx.pixels_per_point()).max(2.);
        let sample_side = (side / scale).min(image.size().min_elem());
        let uv = sample(point, image.size(), sample_side);
        let region = Rect::from_min_size(
            image.min + uv.min.to_vec2() * image.size(),
            uv.size() * image.size(),
        );
        painter.rect_stroke(
            region,
            0.,
            egui::Stroke::new(3_f32, Color32::BLACK),
            egui::StrokeKind::Outside,
        );
        painter.rect_stroke(
            region,
            0.,
            egui::Stroke::new(1.5_f32, ACCENT),
            egui::StrokeKind::Outside,
        );
        let y = if region.center().y < viewport.center().y {
            viewport.bottom() - side - 8.
        } else {
            viewport.top() + 8.
        };
        let start = egui::pos2(viewport.center().x - side - 2., y);
        painter.rect_filled(
            Rect::from_min_size(start, vec2(side * 2. + 4., side)).expand(4.),
            5.,
            Color32::from_gray(20),
        );
        for (x, t, name) in [
            (0., before, if side < 82. { "前" } else { title }),
            (
                side + 4.,
                tex,
                if side < 122. {
                    "后"
                } else if self.loupe.fixed.is_some() {
                    "当前 · 已固定"
                } else {
                    "当前 · 单击固定"
                },
            ),
        ] {
            let rect = Rect::from_min_size(start + vec2(x, 0.), Vec2::splat(side));
            painter.image(t.id(), rect, uv, Color32::WHITE);
            label(rect.min, name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn comparison_keeps_geometry_and_isolates_ai() {
        let e = Edits {
            turns: 1,
            crop: [0.1, 0.2, 0., 0.],
            perspective: [0.3, 0.2],
            ev: 1.5,
            ai_denoise: 70,
            contrast: 0.2,
            ..Default::default()
        };
        let before = Basis::Original.edits(e);
        assert_eq!(before.crop, e.crop);
        assert_eq!(before.turns, 1);
        assert_eq!(before.perspective, e.perspective);
        assert_eq!(before.ev, 0.);
        assert_eq!(before.ai_denoise, 0);
        assert_eq!(Basis::Ai.edits(e), Edits { ai_denoise: 0, ..e });
    }
    #[test]
    fn pin_tracks_photo_coordinates_and_samples_stay_inside() {
        let image = Rect::from_min_size(egui::pos2(-20., 30.), vec2(800., 400.));
        let mut state = Loupe::default();
        state.pin(image.center(), image);
        assert_eq!(state.fixed, Some(Vec2::splat(0.5)));
        state.pin(image.max, image);
        assert!(state.fixed.is_none());
        for center in [Vec2::ZERO, Vec2::splat(0.5), Vec2::splat(1.)] {
            let uv = sample(center, image.size(), 100.);
            assert!(uv.min.x >= 0. && uv.min.y >= 0. && uv.max.x <= 1. && uv.max.y <= 1.);
            assert_eq!(uv.size() * image.size(), Vec2::splat(100.));
        }
    }
    #[test]
    fn comparison_worker_reuses_baseline_and_discards_stale_results() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.png");
        image::RgbImage::new(64, 48).save(&path).unwrap();
        let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
        ws.selected = Some(path);
        ws.loupe.toggle(Basis::Original);
        ws.request_before(Basis::Original);
        let first = ws.compare_serial;
        ws.shown_edits.ev = 1.;
        ws.request_before(Basis::Original);
        assert_eq!(ws.compare_serial, first);
        ws.shown_edits.turns = 1;
        ws.request_before(Basis::Original);
        assert!(ws.loupe.pending(first).is_none());
        let start = std::time::Instant::now();
        loop {
            ws.receive(&ctx);
            let pane = ws.loupe.pane.as_ref().unwrap();
            assert!(!pane.failed, "{}", pane.label);
            if let Some(tex) = pane.texture.as_ref() {
                assert_eq!(tex.size(), [48, 64]);
                break;
            }
            assert!(start.elapsed().as_secs() < 5);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        ws.grid = false;
        ws.embedded = false;
        ws.preview_state = PreviewState::Ready;
        let tex = ws.loupe.pane.as_ref().unwrap().texture.clone().unwrap();
        ws.canvas = Some(tex.clone());
        let mut paint = |pressed: bool| {
            let out = ctx.run(
                egui::RawInput {
                    focused: true,
                    events: vec![egui::Event::Key {
                        key: Key::Backslash,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let r = Rect::from_min_size(Pos2::ZERO, vec2(640., 480.));
                        ws.draw_loupe(ui, &tex, r, r, true);
                    });
                },
            );
            out.shapes
                .iter()
                .filter(|s| matches!(&s.shape,egui::Shape::Mesh(m) if m.texture_id==tex.id()))
                .count()
        };
        assert_eq!(paint(true), 1);
        assert_eq!(paint(false), 2);
        ws.select(None);
        assert!(!ws.loupe.active() && ws.loupe.pane.is_none());
    }
}

#[test]
fn comparison_shortcut_distinguishes_slider_focus_from_text_entry() {
    let ctx = Context::default();
    let mut value = 0.;
    let mut text = String::new();
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let r = ui.add(egui::Slider::new(&mut value, 0.0..=1.0));
            r.request_focus();
        });
    });
    assert!(!typing(&ctx));
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let r = ui.text_edit_singleline(&mut text);
            r.request_focus();
        });
    });
    assert!(typing(&ctx));
}

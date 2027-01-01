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

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum DetailMode {
    #[default]
    Current,
    Before,
    Split,
}
struct DetailPreview {
    center: Vec2,
    mode: DetailMode,
    pick: bool,
    drag_center: Option<Vec2>,
    full_pixels: bool,
    pane: Option<Box<ComparePane>>,
}
impl Default for DetailPreview {
    fn default() -> Self {
        Self {
            center: Vec2::splat(0.5),
            mode: DetailMode::Current,
            pick: false,
            drag_center: None,
            full_pixels: false,
            pane: None,
        }
    }
}

/// Use integer texture pixels at the actual OS/app pixel scale. For a small
/// raster, letterbox rather than stretching it and mislabeling it as 1:1.
fn detail_size(width: f32, split: bool, lr: bool) -> Vec2 {
    let width = width.max(1.);
    if split {
        let side = ((width - 4.) * 0.5).clamp(1., if lr { 160. } else { 140. });
        vec2((side * 2. + 4.).min(width), side)
    } else if lr {
        let side = (width * 0.66).clamp(1., 200.).min(width);
        Vec2::splat(side)
    } else {
        vec2(width, width.clamp(1., 150.))
    }
}

fn detail_pan(center: Vec2, delta: Vec2, image: Vec2, uv: Rect, dpi: f32) -> Vec2 {
    let half = uv.size() * 0.5;
    (center - delta * dpi / image.max(Vec2::splat(1.))).clamp(half, Vec2::splat(1.) - half)
}

fn detail_sample(center: Vec2, image: Vec2, area: Rect, dpi: f32) -> (Rect, Rect) {
    let image = image.max(Vec2::splat(1.));
    let pixels = (area.size() * dpi).floor().max(Vec2::splat(1.)).min(image);
    let origin = (center.clamp(Vec2::ZERO, Vec2::splat(1.)) * image - pixels * 0.5)
        .round()
        .clamp(Vec2::ZERO, image - pixels);
    let logical = pixels / dpi;
    let min = ((area.center() - logical * 0.5) * dpi).round() / dpi;
    (
        Rect::from_min_size(min, logical),
        Rect::from_min_size((origin / image).to_pos2(), pixels / image),
    )
}

#[derive(Default)]
pub(super) struct Loupe {
    basis: Option<Basis>,
    fixed: Option<Vec2>,
    pane: Option<Box<ComparePane>>,
    detail: DetailPreview,
}

impl Loupe {
    pub(super) fn pending(&mut self, id: u64) -> Option<&mut ComparePane> {
        if self.pane.as_ref().is_some_and(|p| p.request == id) {
            return self.pane.as_deref_mut();
        }
        self.detail.pane.as_deref_mut().filter(|p| p.request == id)
    }
    pub(super) fn detail_full_pixels(&self) -> bool {
        self.detail.full_pixels
    }
    pub(super) fn active(&self) -> bool {
        self.basis.is_some()
    }
    pub(super) fn pin(&mut self, pt: Pos2, image: Rect) {
        if self.fixed.take().is_none() {
            self.fixed = Some((pt - image.min) / image.size());
        }
    }
    fn clear_overlay(&mut self) {
        self.basis = None;
        self.fixed = None;
        self.pane = None;
    }
    fn toggle(&mut self, basis: Basis) {
        if self.basis == Some(basis) {
            self.clear_overlay()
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
                self.loupe.clear_overlay()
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
        self.request_before_for(basis, false);
    }
    fn before_stamp(&self, basis: Basis) -> Option<CompareStamp> {
        let path = self.selected.clone()?;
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
        Some(CompareStamp {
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
        })
    }
    fn request_before_for(&mut self, basis: Basis, detail: bool) {
        let Some(stamp) = self.before_stamp(basis) else {
            return;
        };
        let slot = if detail {
            &mut self.loupe.detail.pane
        } else {
            &mut self.loupe.pane
        };
        if slot.as_ref().and_then(|p| p.stamp.as_ref()) == Some(&stamp) {
            return;
        }
        self.compare_serial += 1;
        let mut pane = Box::new(ComparePane {
            request: self.compare_serial,
            ..Default::default()
        });
        let req = Request {
                preview_edge: 2048,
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
        *slot = Some(pane);
    }

    /// Called only for an explicit user-selected canvas point; no loupe
    /// overlay or native zoom is activated by this selection.
    pub(super) fn detail_picking(&self) -> bool {
        self.loupe.detail.pick
            && self.can_compare_detail()
            && self.preview_state == PreviewState::Ready
    }
    pub(super) fn detail_canvas_pick(&mut self, point: Pos2, image: Rect) -> bool {
        if !self.detail_picking() || !image.is_positive() {
            return false;
        }
        self.loupe.detail.pick = false;
        self.loupe.detail.center =
            ((point - image.min) / image.size()).clamp(Vec2::ZERO, Vec2::splat(1.));
        true
    }
    /// A collapsed or hidden detail panel must not retain an in-flight
    /// baseline request or consume a later canvas click.
    pub(super) fn detail_hidden(&mut self) {
        self.loupe.detail.pick = false;
        self.loupe.detail.drag_center = None;
        self.loupe.detail.full_pixels = false;
        self.loupe.detail.pane = None;
        self.loupe.detail.mode = DetailMode::Current;
    }

    pub(super) fn detail_preview(&mut self, ui: &mut Ui) {
        if self.current_view() != ViewMode::Single || self.reference.is_some() {
            self.detail_hidden();
            ui.weak("等待单图预览");
            return;
        }
        let ready = self.preview_state == PreviewState::Ready;
        let lr = self.adjustment_layout == AdjustmentLayout::Lightroom;
        if !ready {
            self.loupe.detail.pick = false;
            self.loupe.detail.drag_center = None;
        }
        let Some(current) = self.canvas.clone() else {
            let sz = detail_size(ui.available_width(), false, lr);
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), sz.y), egui::Sense::hover());
            let area = Rect::from_center_size(rect.center(), sz);
            ui.painter().rect_filled(area, 4., Color32::from_gray(22));
            ui.painter().text(
                area.center(),
                egui::Align2::CENTER_CENTER,
                "等待预览",
                egui::FontId::proportional(11.),
                Color32::GRAY,
            );
            return;
        };
        let can_ai =
            self.can_compare_detail() && self.shown_edits.effective().ai_denoise != 0;
        if !can_ai {
            self.loupe.detail.mode = DetailMode::Current;
            self.loupe.detail.pane = None;
        }
        if can_ai {
            ui.add_enabled_ui(ready, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (mode, label) in [
                        (DetailMode::Current, "当前"),
                        (DetailMode::Before, "去杂色前"),
                        (DetailMode::Split, "前后"),
                    ] {
                        ui.selectable_value(&mut self.loupe.detail.mode, mode, label);
                    }
                });
            });
        } else if lr {
            // Reserve the title/switch row from the moment the Detail pane opens.
            // When the AI result becomes available its three tabs replace the
            // title in the same location, instead of pushing the square image down.
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), ui.spacing().interact_size.y),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.weak("当前预览");
                },
            );
        }
        let mode = self.loupe.detail.mode;
        if ready && mode != DetailMode::Current {
            // Basis::Ai clears AI only; the normal comparison worker renders
            // it without rerunning any AI model and checks the same generation.
            self.request_before_for(Basis::Ai, true);
        } else if ready && can_ai {
            // Keep one matching baseline for repeated Current/Before toggles.
            // A different recipe/geometry/source invalidates even a hidden pane.
            let stamp = self.before_stamp(Basis::Ai);
            if self
                .loupe
                .detail
                .pane
                .as_ref()
                .and_then(|p| p.stamp.as_ref())
                != stamp.as_ref()
            {
                self.loupe.detail.pane = None;
            }
        }
        let before = self
            .loupe
            .detail
            .pane
            .as_ref()
            .and_then(|pane| pane.texture.clone());
        let width = ui.available_width().max(1.);
        let size = detail_size(width, mode == DetailMode::Split, lr);
        let (outer, _) = ui.allocate_exact_size(vec2(width, size.y), egui::Sense::hover());
        let area = Rect::from_center_size(outer.center(), size);
        let response = ui.interact(
            area,
            ui.make_persistent_id("detail-preview-drag"),
            if ready {
                egui::Sense::click_and_drag()
            } else {
                egui::Sense::hover()
            },
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Image,
                ready && ui.is_enabled(),
                "细节预览；拖动平移",
            )
        });
        let dpi = ui.ctx().pixels_per_point().max(0.1);
        let image = current.size_vec2();
        let left = if mode == DetailMode::Split {
            Rect::from_min_max(area.min, egui::pos2(area.center().x - 2., area.bottom()))
        } else {
            area
        };
        if ready && response.dragged() {
            let origin = *self
                .loupe
                .detail
                .drag_center
                .get_or_insert(self.loupe.detail.center);
            let (_, uv) = detail_sample(origin, image, left, dpi);
            let delta = response
                .total_drag_delta()
                .unwrap_or_else(|| response.drag_delta());
            self.loupe.detail.center = detail_pan(origin, delta, image, uv, dpi);
        }
        if response.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
            self.loupe.detail.drag_center = None;
        }
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 5., Color32::from_gray(21));
        let (draw, uv) = detail_sample(self.loupe.detail.center, image, left, dpi);
        if mode == DetailMode::Before || mode == DetailMode::Split {
            if let Some(tex) = before.as_ref() {
                painter.image(tex.id(), draw, uv, Color32::WHITE);
            } else {
                // Preserve a useful current preview while the baseline loads;
                // do not present the current frame under a false 'before' label.
                painter.image(current.id(), draw, uv, Color32::WHITE);
                let text = if self.loupe.detail.pane.as_ref().is_some_and(|p| p.failed) {
                    "前图载入失败 · 当前"
                } else {
                    "前图载入中 · 当前"
                };
                painter.text(
                    left.left_top() + vec2(4., 4.),
                    egui::Align2::LEFT_TOP,
                    text,
                    egui::FontId::proportional(10.),
                    Color32::WHITE,
                );
            }
        } else {
            painter.image(current.id(), draw, uv, Color32::WHITE);
        }
        if mode == DetailMode::Split {
            let right = Rect::from_min_max(egui::pos2(area.center().x + 2., area.top()), area.max);
            let right_draw = Rect::from_min_size(
                ((right.center() - draw.size() * 0.5) * dpi).round() / dpi,
                draw.size(),
            );
            painter.image(current.id(), right_draw, uv, Color32::WHITE);
            if before.is_some() {
                painter.text(
                    left.left_top() + vec2(4., 4.),
                    egui::Align2::LEFT_TOP,
                    "前",
                    egui::FontId::proportional(10.),
                    Color32::WHITE,
                );
            }
            painter.text(
                right.left_top() + vec2(4., 4.),
                egui::Align2::LEFT_TOP,
                "后",
                egui::FontId::proportional(10.),
                Color32::WHITE,
            );
        }
        response.on_hover_text("拖动查看同一张照片的其他细节区域");
        let before_same = mode == DetailMode::Current
            || before
                .as_ref()
                .is_none_or(|tex| tex.size() == current.size());
        let before_native = mode == DetailMode::Current
            || before.is_none()
            || self
                .loupe
                .detail
                .pane
                .as_ref()
                .is_some_and(|p| p.native_ready);
        ui.horizontal_wrapped(|ui| {
            ui.weak(if self.preview_state == PreviewState::Failed {
                "处理失败 · 上次显示帧"
            } else if !ready {
                "处理中 · 上次显示帧"
            } else if !before_same {
                "同位置对比 · 纹理尺寸不同"
            } else if self.canvas_native && before_native {
                "原尺寸纹理 1:1"
            } else {
                "当前预览纹理 1:1"
            });
            if self.can_compare_detail()
                && ui
                    .add_enabled(
                        ready,
                        egui::Button::selectable(self.loupe.detail.pick, "画面选点"),
                    )
                    .on_hover_text("启用后单击照片选区，不改变画布倍率")
                    .clicked()
            {
                self.loupe.detail.pick = !self.loupe.detail.pick;
            }
            if ready
                && !self.canvas_native
                && !self.loupe.detail.full_pixels
                && ui
                    .small_button("原尺寸细节")
                    .on_hover_text("按原始像素加载细节，保留主图当前倍率")
                    .clicked()
            {
                self.loupe.detail.full_pixels = true;
                self.request();
            }
            if ready
                && mode != DetailMode::Current
                && self.loupe.detail.pane.as_ref().is_some_and(|p| p.failed)
                && ui.small_button("重试前图").clicked()
            {
                self.loupe.detail.pane = None;
                ui.ctx().request_repaint();
            }
        });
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
            self.loupe.clear_overlay();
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
    fn detail_responsive_square_split_and_drag_stay_in_bounds() {
        for width in [48., 120., 180., 244., 266., 300., 360., 520.] {
            for split in [false, true] {
                let size = detail_size(width, split, true);
                assert!(size.x <= width && size.x > 0. && size.y > 0.);
                if !split {
                    assert_eq!(size.x, size.y);
                }
                for dpi in [1., 1.25, 1.5, 2., 2.5] {
                    let area = Rect::from_min_size(
                        Pos2::ZERO,
                        if split {
                            vec2(((size.x - 4.) / 2.).max(1.), size.y)
                        } else {
                            size
                        },
                    );
                    let image = vec2(5568., 3712.);
                    let center = Vec2::splat(0.5);
                    let (_, uv) = detail_sample(center, image, area, dpi);
                    let moved = detail_pan(center, vec2(40., -30.), image, uv, dpi);
                    assert!(moved.x < center.x && moved.y > center.y);
                    let edge = detail_pan(center, vec2(100000., -100000.), image, uv, dpi);
                    let (_, last) = detail_sample(edge, image, area, dpi);
                    assert!(last.min.x >= 0. && last.max.y <= 1.000001);
                }
            }
        }
    }
    #[test]
    fn detail_preview_uv_is_pixel_exact_and_small_images_letterbox() {
        let area = Rect::from_min_size(egui::pos2(12., 17.), vec2(100., 90.));
        for dpi in [1., 1.25, 2.] {
            let size = vec2(1200., 800.);
            for center in [Vec2::ZERO, Vec2::splat(0.5), Vec2::splat(1.)] {
                let (draw, uv) = detail_sample(center, size, area, dpi);
                let pixels = (area.size() * dpi).floor();
                assert!((uv.size() * size - pixels).length() < 0.001);
                assert!((draw.size() * dpi - pixels).length() < 0.001);
                assert!(
                    (uv.min.to_vec2() * size - (uv.min.to_vec2() * size).round()).length() < 0.001
                );
                assert!(
                    uv.min.x >= 0.
                        && uv.min.y >= 0.
                        && uv.max.x <= 1.000001
                        && uv.max.y <= 1.000001
                );
            }
        }
        let (draw, uv) = detail_sample(Vec2::splat(0.5), vec2(100., 50.), area, 2.);
        assert_eq!(draw.size(), vec2(50., 25.));
        assert_eq!(uv, Rect::from_min_size(Pos2::ZERO, Vec2::splat(1.)));
    }
    #[test]
    fn detail_baseline_uses_separate_ticket_and_never_writes_recipe() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.png");
        image::RgbImage::new(64, 48).save(&path).unwrap();
        let source = std::fs::read(&path).unwrap();
        let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
        ws.selected = Some(path.clone());
        ws.grid = false;
        ws.embedded = false;
        ws.preview_state = PreviewState::Ready;
        ws.canvas = Some(ctx.load_texture(
            "detail fixture",
            egui::ColorImage::filled([64, 48], Color32::RED),
            egui::TextureOptions::LINEAR,
        ));
        ws.shown_edits.ai_denoise = 36;
        ws.loupe.detail.pick = true;
        let image = Rect::from_min_size(Pos2::ZERO, vec2(800., 400.));
        assert!(ws.detail_canvas_pick(egui::pos2(200., 100.), image));
        assert_eq!(ws.loupe.detail.center, Vec2::splat(0.25));
        assert!(!ws.loupe.active());
        assert!(!ws.detail_canvas_pick(image.center(), image));
        ws.loupe.detail.mode = DetailMode::Split;
        ws.request_before_for(Basis::Ai, true);
        let first = ws.compare_serial;
        assert_eq!(
            ws.loupe
                .detail
                .pane
                .as_ref()
                .unwrap()
                .stamp
                .as_ref()
                .unwrap()
                .edits
                .ai_denoise,
            0
        );
        ws.request_before_for(Basis::Ai, true);
        assert_eq!(ws.compare_serial, first);
        ws.request_before(Basis::Original);
        let overlay = ws.compare_serial;
        assert!(ws.loupe.pending(first).is_some() && ws.loupe.pending(overlay).is_some());
        ws.shown_edits.ev = 1.;
        ws.request_before_for(Basis::Ai, true);
        assert!(ws.loupe.pending(first).is_none());
        let detail = ws.compare_serial;
        let start = std::time::Instant::now();
        loop {
            ws.receive(&ctx);
            let pane = ws.loupe.detail.pane.as_ref().unwrap();
            assert!(!pane.failed, "{}", pane.label);
            if pane.texture.is_some() {
                break;
            }
            assert!(start.elapsed().as_secs() < 5);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        ws.loupe.detail.mode = DetailMode::Current;
        let paint = |ws: &mut Workspace| {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| ws.detail_preview(ui));
            });
        };
        paint(&mut ws);
        assert!(ws.loupe.pending(detail).is_some());
        ws.loupe.detail.mode = DetailMode::Before;
        paint(&mut ws);
        assert_eq!(ws.compare_serial, detail);
        // A cached AI amount adjustment must not close the comparison or
        // resubmit its unchanged non-AI baseline.
        ws.loupe.detail.mode = DetailMode::Split;
        ws.preview_state = PreviewState::Loading;
        ws.loupe.detail.full_pixels = true;
        paint(&mut ws);
        assert_eq!(ws.loupe.detail.mode as u8, DetailMode::Split as u8);
        assert!(ws.loupe.pending(detail).is_some());
        ws.shown_edits.ai_denoise = 51;
        ws.preview_state = PreviewState::Ready;
        paint(&mut ws);
        assert_eq!(ws.compare_serial, detail);
        assert!(ws.loupe.detail_full_pixels());
        assert!(!ws.native_zoom);
        ws.loupe.detail.mode = DetailMode::Current;
        ws.shown_edits.ev = 2.;
        paint(&mut ws);
        assert!(ws.loupe.pending(detail).is_none());
        assert_eq!(ws.compare_serial, detail);
        ws.detail_hidden();
        assert!(!ws.loupe.detail_full_pixels());
        assert!(ws.loupe.pending(overlay).is_some());
        assert_eq!(std::fs::read(&path).unwrap(), source);
        assert!(!dir.path().join("NefKon Edits").exists());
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

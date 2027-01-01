//! Desktop masks UI. Persisted geometry uses source coordinates; pointer drafts
//! never reach the recipe or renderer until release.
use crate::{
    jobs::{MaskOverlayRequest, MaskPreview},
    local_tools, nx_slider,
};
use eframe::egui::{self, Color32, Pos2, Rect, Ui};
use nefkon_core::{
    catalog::Edits,
    masks::{MaskAdjustments, MaskOp, MaskShape, MaskStack},
};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Tool {
    #[default]
    Linear,
    Radial,
    Brush,
}
struct Draft {
    before: Edits,
    shown: Edits,
    rect: Rect,
    layer: usize,
    tool: Tool,
    op: MaskOp,
    points: Vec<[f32; 2]>,
}
pub(super) struct State {
    selected: usize,
    component: Option<usize>,
    tool: Tool,
    operation: MaskOp,
    radius: f32,
    feather: f32,
    flow: f32,
    overlay: bool,
    picking: bool,
    preview: Option<(
        usize,
        egui::TextureHandle,
        Option<std::sync::Arc<egui::ColorImage>>,
    )>,
    draft: Option<Draft>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            selected: 0,
            component: None,
            tool: Tool::Linear,
            operation: MaskOp::Add,
            radius: 0.035,
            feather: 0.5,
            flow: 1.,
            overlay: true,
            picking: false,
            preview: None,
            draft: None,
        }
    }
}
impl State {
    pub(super) fn clear(&mut self) {
        self.draft = None;
        self.component = None;
        self.picking = false;
        self.preview = None;
    }
    pub(super) fn invalidate_preview(&mut self) {
        self.preview = None;
    }
    pub(super) fn request(&mut self, edit: &Edits) -> Option<MaskOverlayRequest> {
        self.select_valid(&edit.masks);
        if !edit.masks.layers[self.selected].active {
            return None;
        }
        if self.overlay || self.picking {
            Some(MaskOverlayRequest {
                layer: self.selected,
                sample_base: self.picking,
            })
        } else {
            None
        }
    }
    pub(super) fn accept_preview(&mut self, ctx: &egui::Context, preview: Option<MaskPreview>) {
        self.preview = preview.filter(|p| p.layer == self.selected).map(|p| {
            let texture = ctx.load_texture("mask-overlay", p.overlay, egui::TextureOptions::LINEAR);
            (p.layer, texture, p.sample_base)
        });
    }
    fn select_valid(&mut self, stack: &MaskStack) {
        if !stack.layers.get(self.selected).is_some_and(|l| l.active) {
            self.selected = stack.layers.iter().position(|l| l.active).unwrap_or(0);
            self.component = None;
            self.picking = false;
        }
        if self.component.is_some_and(|i| {
            i >= stack.count as usize || stack.components[i].layer as usize != self.selected
        }) {
            self.component = None;
            self.picking = false;
        }
        if self.picking
            && !self
                .component
                .is_some_and(|i| matches!(stack.components[i].shape, MaskShape::Color { .. }))
        {
            self.picking = false;
        }
    }
    pub(super) fn activate(edit: &mut Edits) {
        edit.disabled_groups &= !32;
        edit.bypass = false;
    }
    fn add_component(&mut self, edit: &mut Edits, shape: MaskShape, status: &mut String) {
        if let Some(i) = edit
            .masks
            .push_component(self.selected, self.operation, shape)
        {
            Self::activate(edit);
            self.component = Some(i);
            self.draft = None;
        } else {
            *status = "蒙版组件已满，最多 32 个".into();
        }
    }
    pub(super) fn panel(&mut self, ui: &mut Ui, edit: &mut Edits, status: &mut String) {
        self.select_valid(&edit.masks);
        ui.label(egui::RichText::new("蒙版").strong());
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    edit.masks.layers.iter().any(|l| !l.active),
                    egui::Button::new("新建蒙版"),
                )
                .clicked()
                && let Some(i) = edit.masks.add_layer()
            {
                self.selected = i;
                self.component = None;
                self.operation = MaskOp::Add;
                Self::activate(edit);
            }
            ui.checkbox(&mut self.overlay, "显示选区");
        });
        ui.weak(format!(
            "{} / 4 层 · {} / 32 组件",
            edit.masks.layers.iter().filter(|l| l.active).count(),
            edit.masks.count
        ));
        for (i, layer) in edit.masks.layers.iter().enumerate() {
            if layer.active
                && ui
                    .selectable_label(self.selected == i, format!("蒙版 {}", i + 1))
                    .clicked()
            {
                self.selected = i;
                self.component = None;
                self.draft = None;
                self.picking = false;
            }
        }
        if !edit.masks.layers[self.selected].active {
            ui.weak("新建蒙版后在照片上拖动，或添加色彩 / 亮度范围。");
            return;
        }
        ui.horizontal_wrapped(|ui| {
            let mut enabled = !edit.masks.layers[self.selected].disabled;
            if ui.checkbox(&mut enabled, "启用此蒙版").changed() {
                edit.masks.layers[self.selected].disabled = !enabled;
                if enabled {
                    Self::activate(edit);
                }
            }
            ui.checkbox(&mut edit.masks.layers[self.selected].invert, "反选整层");
            if ui.button("删除当前蒙版").clicked() {
                edit.masks.remove_layer(self.selected);
                self.clear();
            }
        });
        if !edit.masks.layers[self.selected].active {
            return;
        }
        ui.separator();
        ui.label("组合方式");
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.operation, MaskOp::Add, "添加");
            ui.selectable_value(&mut self.operation, MaskOp::Subtract, "减去 / 擦除");
            ui.selectable_value(&mut self.operation, MaskOp::Intersect, "相交");
        });
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.tool, Tool::Linear, "线性渐变");
            ui.selectable_value(&mut self.tool, Tool::Radial, "径向渐变");
            ui.selectable_value(&mut self.tool, Tool::Brush, "画笔");
        });
        if self.tool != Tool::Linear {
            nx_slider(
                ui,
                "羽化",
                "mask-new-feather",
                &mut self.feather,
                0.,
                100.,
                100.,
                1.,
            );
        }
        if self.tool == Tool::Brush {
            nx_slider(
                ui,
                "笔刷大小",
                "mask-new-radius",
                &mut self.radius,
                1.,
                25.,
                100.,
                1.,
            );
            nx_slider(
                ui,
                "笔刷透明度",
                "mask-new-flow",
                &mut self.flow,
                1.,
                100.,
                100.,
                1.,
            );
            ui.weak(if self.operation == MaskOp::Intersect {
                "相交画笔：拖动单条线段与现有选区相交。"
            } else {
                "拖动画笔，松手后应用；减去模式为擦除。连续轮廓受组件总量限制。"
            });
        } else {
            ui.weak(if self.tool == Tool::Linear {
                "从无选区端拖向全选区端"
            } else {
                "从中心拖向椭圆边缘"
            });
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("添加默认形状")
                .on_hover_text("将当前工具的形状放在照片中心，在组件中可直接调整坐标。")
                .clicked()
            {
                let shape = match self.tool {
                    Tool::Linear => MaskShape::Linear {
                        start: [0.25, 0.5],
                        end: [0.75, 0.5],
                    },
                    Tool::Radial => MaskShape::Radial {
                        center: [0.5, 0.5],
                        radii: [0.2, 0.24],
                        feather: self.feather,
                    },
                    Tool::Brush => MaskShape::Brush {
                        start: [0.45, 0.5],
                        end: [0.55, 0.5],
                        radius: self.radius,
                        feather: self.feather,
                        flow: self.flow,
                    },
                };
                self.add_component(edit, shape, status);
            }
            if ui.button("添加亮度范围").clicked() {
                self.add_component(
                    edit,
                    MaskShape::Luminance {
                        low: 0.25,
                        high: 0.75,
                        feather: 0.1,
                    },
                    status,
                );
            }
            if ui.button("添加色彩范围").clicked() {
                self.add_component(
                    edit,
                    MaskShape::Color {
                        target: [0.5, 0.5, 0.5],
                        tolerance: 0.2,
                        feather: 0.1,
                    },
                    status,
                );
            }
        });
        ui.separator();
        ui.label("当前组件");
        for (i, c) in edit
            .masks
            .components
            .iter()
            .copied()
            .take(edit.masks.count as usize)
            .enumerate()
        {
            if c.layer as usize != self.selected {
                continue;
            }
            let op = match c.operation {
                MaskOp::Add => "＋",
                MaskOp::Subtract => "－",
                MaskOp::Intersect => "∩",
            };
            let shape = match c.shape {
                MaskShape::Linear { .. } => "线性",
                MaskShape::Radial { .. } => "径向",
                MaskShape::Brush { .. } => "画笔",
                MaskShape::Luminance { .. } => "亮度范围",
                MaskShape::Color { .. } => "色彩范围",
            };
            if ui
                .selectable_label(self.component == Some(i), format!("{op} {shape} {}", i + 1))
                .clicked()
            {
                self.component = Some(i);
                self.draft = None;
                self.picking = false;
            }
        }
        if let Some(i) = self.component {
            let c = &mut edit.masks.components[i];
            ui.push_id(("mask-component", i), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut c.operation, MaskOp::Add, "添加组件");
                    ui.selectable_value(&mut c.operation, MaskOp::Subtract, "减去组件");
                    ui.selectable_value(&mut c.operation, MaskOp::Intersect, "相交组件");
                });
                match &mut c.shape {
                    MaskShape::Linear { start, end } => {
                        point_sliders(ui, "起点", start);
                        point_sliders(ui, "终点", end);
                    }
                    MaskShape::Radial {
                        center,
                        radii,
                        feather,
                    } => {
                        point_sliders(ui, "中心", center);
                        nx_slider(
                            ui,
                            "水平半径",
                            "mask-rad-x",
                            &mut radii[0],
                            1.,
                            100.,
                            100.,
                            1.,
                        );
                        nx_slider(
                            ui,
                            "垂直半径",
                            "mask-rad-y",
                            &mut radii[1],
                            1.,
                            100.,
                            100.,
                            1.,
                        );
                        nx_slider(ui, "羽化", "mask-rad-feather", feather, 0., 100., 100., 1.);
                    }
                    MaskShape::Brush {
                        start,
                        end,
                        radius,
                        feather,
                        flow,
                    } => {
                        point_sliders(ui, "起点", start);
                        point_sliders(ui, "终点", end);
                        nx_slider(ui, "大小", "mask-brush-size", radius, 1., 25., 100., 1.);
                        nx_slider(
                            ui,
                            "羽化",
                            "mask-brush-feather",
                            feather,
                            0.,
                            100.,
                            100.,
                            1.,
                        );
                        nx_slider(
                            ui,
                            "笔刷透明度",
                            "mask-brush-flow",
                            flow,
                            1.,
                            100.,
                            100.,
                            1.,
                        );
                    }
                    MaskShape::Luminance { low, high, feather } => {
                        nx_slider(ui, "亮度下限", "mask-light-low", low, 0., 100., 100., 1.);
                        nx_slider(ui, "亮度上限", "mask-light-high", high, 0., 100., 100., 1.);
                        if *low > *high {
                            std::mem::swap(low, high);
                        }
                        nx_slider(
                            ui,
                            "过渡",
                            "mask-light-feather",
                            feather,
                            0.,
                            100.,
                            100.,
                            1.,
                        );
                    }
                    MaskShape::Color {
                        target,
                        tolerance,
                        feather,
                    } => {
                        ui.horizontal(|ui| {
                            ui.label("目标颜色");
                            let [r, g, b] =
                                target.map(|x| (x * 255.).round().clamp(0., 255.) as u8);
                            let mut color = Color32::from_rgb(r, g, b);
                            if ui.color_edit_button_srgba(&mut color).changed() {
                                *target =
                                    [color.r(), color.g(), color.b()].map(|v| v as f32 / 255.);
                            }
                        });
                        nx_slider(
                            ui,
                            "颜色容差",
                            "mask-color-tol",
                            tolerance,
                            1.,
                            100.,
                            100.,
                            1.,
                        );
                        nx_slider(
                            ui,
                            "过渡",
                            "mask-color-feather",
                            feather,
                            0.,
                            100.,
                            100.,
                            1.,
                        );
                        if ui.selectable_label(self.picking, "吸管取样").clicked() {
                            self.picking = !self.picking;
                            self.draft = None;
                        }
                        if self.picking {
                            ui.weak(if self.preview.as_ref().is_some_and(|p| p.2.is_some()) {
                                "点击照片取样（蒙版前基础颜色）"
                            } else {
                                "正在准备蒙版前颜色…"
                            });
                        }
                    }
                }
            });
            if ui.button("删除当前组件").clicked() {
                edit.masks.remove_component(i);
                self.component = None;
                self.draft = None;
                self.picking = false;
            }
        }
        ui.separator();
        ui.label("蒙版调整");
        let a = &mut edit.masks.layers[self.selected].adjustments;
        nx_slider(ui, "曝光", "mask-adjust-ev", &mut a.ev, -3., 3., 1., 0.05);
        nx_slider(
            ui,
            "对比度",
            "mask-adjust-contrast",
            &mut a.contrast,
            -100.,
            100.,
            100.,
            1.,
        );
        nx_slider(
            ui,
            "高光",
            "mask-adjust-highlights",
            &mut a.highlights,
            -100.,
            100.,
            100.,
            1.,
        );
        nx_slider(
            ui,
            "阴影",
            "mask-adjust-shadows",
            &mut a.shadows,
            -100.,
            100.,
            100.,
            1.,
        );
        nx_slider(
            ui,
            "色温",
            "mask-adjust-warmth",
            &mut a.warmth,
            -100.,
            100.,
            100.,
            1.,
        );
        nx_slider(
            ui,
            "饱和度",
            "mask-adjust-sat",
            &mut a.saturation,
            -100.,
            100.,
            100.,
            1.,
        );
        if ui.button("复位蒙版调整").clicked() {
            *a = MaskAdjustments::default();
        }
        if has_range(&edit.masks, self.selected) && self.overlay && self.preview.is_none() {
            ui.weak("正在准备选区预览…");
        }
    }
    pub(super) fn canvas(
        &mut self,
        ui: &Ui,
        rect: Rect,
        response: &egui::Response,
        edits: (Edits, Edits),
        ready: bool,
        status: &mut String,
    ) -> Option<Edits> {
        let (edit, shown) = edits;
        self.select_valid(&edit.masks);
        if !ready || !edit.masks.layers[self.selected].active {
            self.draft = None;
            return None;
        }
        let clip = ui.clip_rect();
        let primary = egui::PointerButton::Primary;
        if self.picking {
            self.draw_preview(ui, rect);
            if response.clicked()
                && let Some(i) = self.component
                && let Some(pos) = response
                    .interact_pointer_pos()
                    .filter(|p| rect.contains(*p) && clip.contains(*p))
                && let Some(base) = self.preview.as_ref().and_then(|p| p.2.as_ref())
            {
                let mut after = edit;
                if let MaskShape::Color { target, .. } = &mut after.masks.components[i].shape {
                    let x = (((pos.x - rect.left()) / rect.width() * base.size[0] as f32) as usize)
                        .min(base.size[0] - 1);
                    let y = (((pos.y - rect.top()) / rect.height() * base.size[1] as f32) as usize)
                        .min(base.size[1] - 1);
                    let c = base.pixels[y * base.size[0] + x];
                    *target = [c.r(), c.g(), c.b()].map(|v| v as f32 / 255.);
                    self.picking = false;
                    Self::activate(&mut after);
                    return Some(after);
                }
            }
            return None;
        }
        if response.drag_started_by(primary)
            && let Some(start) = ui
                .input(|i| i.pointer.press_origin())
                .and_then(|p| local_tools::to_source(p, &shown, rect, clip))
        {
            self.draft = Some(Draft {
                before: edit,
                shown,
                rect,
                layer: self.selected,
                tool: self.tool,
                op: self.operation,
                points: vec![start],
            });
        }
        if response.clicked()
            && self.tool == Tool::Brush
            && let Some(position) = response
                .interact_pointer_pos()
                .and_then(|p| local_tools::to_source(p, &shown, rect, clip))
        {
            let mut after = edit;
            let shape = MaskShape::Brush {
                start: position,
                end: position,
                radius: self.radius,
                feather: self.feather,
                flow: self.flow,
            };
            if let Some(i) = after
                .masks
                .push_component(self.selected, self.operation, shape)
            {
                self.component = Some(i);
                Self::activate(&mut after);
                return Some(after);
            } else {
                *status = "蒙版组件已满，最多 32 个".into();
            }
        }
        let mut result = None;
        let mut paint = None;
        if let Some(mut draft) = self.draft.take()
            && draft.before == edit
            && draft.shown == shown
            && draft.rect == rect
            && draft.layer == self.selected
            && draft.tool == self.tool
            && draft.op == self.operation
            && ui.input(|i| i.focused)
        {
            let point = response
                .interact_pointer_pos()
                .or_else(|| ui.input(|i| i.pointer.latest_pos()))
                .and_then(|p| local_tools::to_source(p, &shown, rect, clip));
            if let Some(point) = point {
                if draft.tool == Tool::Brush && draft.op != MaskOp::Intersect {
                    // Keep meaningful motion points, without arbitrary truncation of a stroke.
                    let last = *draft.points.last().unwrap();
                    let delta = (point[0] - last[0]).hypot(point[1] - last[1]);
                    if (delta >= 0.007 || response.drag_stopped_by(primary))
                        && delta > 0.00001
                        && draft.points.len() < 34
                    {
                        draft.points.push(point);
                    }
                } else if draft.points.len() == 1 {
                    draft.points.push(point);
                } else {
                    draft.points[1] = point;
                }
            }
            let complete =
                response.drag_stopped_by(primary) && ui.input(|i| i.pointer.primary_released());
            if let Some((stack, index)) = draft_stack(&draft, self.radius, self.feather, self.flow)
            {
                paint = Some(stack);
                if complete && point.is_some() {
                    let mut after = edit;
                    after.masks = stack;
                    Self::activate(&mut after);
                    self.component = Some(index);
                    result = Some(after);
                }
            } else if complete && point.is_some() {
                *status = "画笔路径过长、形状过小或组件已满；本次未写入".into();
            }
            if !complete && ui.input(|i| i.pointer.primary_down()) {
                self.draft = Some(draft);
            }
        }
        if self.overlay {
            if let Some(paint) = paint.filter(|p| !has_range(p, self.selected)) {
                paint_overlay(ui, rect, &shown, &paint, self.selected);
            } else {
                self.draw_preview(ui, rect);
            }
        }
        result
    }
    fn draw_preview(&self, ui: &Ui, rect: Rect) {
        if self.overlay
            && let Some((layer, texture, _)) = &self.preview
            && *layer == self.selected
        {
            ui.painter()
                .with_clip_rect(rect.intersect(ui.clip_rect()))
                .image(
                    texture.id(),
                    rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
                    Color32::WHITE,
                );
        }
    }
}
fn point_sliders(ui: &mut Ui, label: &str, p: &mut [f32; 2]) {
    nx_slider(
        ui,
        &format!("{label} X"),
        &format!("mask-{label}-x"),
        &mut p[0],
        0.,
        100.,
        100.,
        1.,
    );
    nx_slider(
        ui,
        &format!("{label} Y"),
        &format!("mask-{label}-y"),
        &mut p[1],
        0.,
        100.,
        100.,
        1.,
    );
}
fn has_range(stack: &MaskStack, layer: usize) -> bool {
    stack.components[..stack.count as usize].iter().any(|c| {
        c.layer as usize == layer
            && matches!(
                c.shape,
                MaskShape::Color { .. } | MaskShape::Luminance { .. }
            )
    })
}
fn draft_stack(d: &Draft, radius: f32, feather: f32, flow: f32) -> Option<(MaskStack, usize)> {
    let mut stack = d.before.masks;
    let start = d.points[0];
    let end = *d.points.last()?;
    let index = match d.tool {
        Tool::Linear => {
            if (end[0] - start[0]).hypot(end[1] - start[1]) < 0.01 {
                return None;
            }
            stack.push_component(d.layer, d.op, MaskShape::Linear { start, end })?
        }
        Tool::Radial => {
            let radii = [
                (end[0] - start[0]).abs().max(0.01),
                (end[1] - start[1]).abs().max(0.01),
            ];
            stack.push_component(
                d.layer,
                d.op,
                MaskShape::Radial {
                    center: start,
                    radii,
                    feather,
                },
            )?
        }
        Tool::Brush => {
            let mut last = None;
            for pair in d.points.windows(2) {
                last = Some(stack.push_component(
                    d.layer,
                    d.op,
                    MaskShape::Brush {
                        start: pair[0],
                        end: pair[1],
                        radius,
                        feather,
                        flow,
                    },
                )?);
            }
            last?
        }
    };
    Some((stack, index))
}
fn paint_overlay(ui: &Ui, rect: Rect, shown: &Edits, stack: &MaskStack, layer: usize) {
    let clip = rect.intersect(ui.clip_rect());
    if !clip.is_positive() {
        return;
    }
    let [l, t, r, b] = shown.independent_effective().crop;
    let post = rect.width() / rect.height() * (1. - t - b) / (1. - l - r);
    let aspect = if shown.independent_effective().turns.is_multiple_of(2) {
        post
    } else {
        1. / post
    };
    // Vertex colors interpolate the exact analytical geometric mask. A small
    // mesh stays bounded even at very high zoom, with no CPU image copy.
    let Some(sampler) = stack.sampler(layer, aspect) else {
        return;
    };
    const N: usize = 40;
    let mut mesh = egui::Mesh::default();
    for y in 0..=N {
        for x in 0..=N {
            let pos = Pos2::new(
                clip.left() + clip.width() * x as f32 / N as f32,
                clip.top() + clip.height() * y as f32 / N as f32,
            );
            let weight = local_tools::to_source(pos, shown, rect, ui.clip_rect())
                .map_or(0., |p| sampler.weight(p, [0.; 3]));
            mesh.colored_vertex(
                pos,
                Color32::from_rgba_unmultiplied(
                    244,
                    71,
                    94,
                    (weight.clamp(0., 1.) * 112.).round() as u8,
                ),
            );
        }
    }
    for y in 0..N {
        for x in 0..N {
            let a = (y * (N + 1) + x) as u32;
            let b = a + 1;
            let c = a + (N + 1) as u32;
            mesh.add_triangle(a, b, c);
            mesh.add_triangle(b, c + 1, c);
        }
    }
    ui.painter()
        .with_clip_rect(clip)
        .add(egui::Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use super::*;
    fn initial_draft(tool: Tool, op: MaskOp, points: Vec<[f32; 2]>) -> Draft {
        let mut before = Edits::default();
        let layer = before.masks.add_layer().unwrap();
        Draft {
            before,
            shown: before,
            rect: Rect::from_min_max(Pos2::ZERO, Pos2::new(100., 100.)),
            layer,
            tool,
            op,
            points,
        }
    }
    #[test]
    fn draft_commit_candidate_is_bounded_and_preserves_prior_state() {
        let draft = initial_draft(
            Tool::Brush,
            MaskOp::Add,
            vec![[0.1, 0.1], [0.2, 0.2], [0.3, 0.3]],
        );
        let (after, last) = draft_stack(&draft, 0.05, 0.5, 0.9).unwrap();
        assert_eq!(last, 1);
        assert_eq!(after.count, 2);
        assert_eq!(draft.before.masks.count, 0);
        assert!(after.valid());
        let over = initial_draft(
            Tool::Brush,
            MaskOp::Subtract,
            (0..34).map(|i| [i as f32 / 35., 0.1]).collect(),
        );
        assert!(draft_stack(&over, 0.05, 0.5, 1.).is_none());
        assert_eq!(over.before.masks.count, 0);
    }
    #[test]
    fn source_geometry_and_range_request_are_explicit() {
        let d = initial_draft(Tool::Radial, MaskOp::Add, vec![[0.4, 0.4], [0.7, 0.6]]);
        let (m, _) = draft_stack(&d, 0.05, 0.5, 1.).unwrap();
        match m.components[0].shape {
            MaskShape::Radial { center, radii, .. } => {
                assert_eq!(center, [0.4, 0.4]);
                assert!((radii[0] - 0.3).abs() < 1e-6);
                assert!((radii[1] - 0.2).abs() < 1e-6);
            }
            _ => panic!(),
        }
        let mut state = State::default();
        let mut edit = d.before;
        edit.masks
            .push_component(
                0,
                MaskOp::Add,
                MaskShape::Color {
                    target: [0.5; 3],
                    tolerance: 0.2,
                    feather: 0.1,
                },
            )
            .unwrap();
        assert!(has_range(&edit.masks, 0));
        state.component = Some(0);
        state.picking = true;
        state.overlay = false;
        assert_eq!(
            state.request(&edit),
            Some(MaskOverlayRequest {
                layer: 0,
                sample_base: true
            })
        );
        state.clear();
        assert_eq!(state.request(&edit), None);
    }
}

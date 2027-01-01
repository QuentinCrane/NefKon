use super::{ACCENT, Workspace};
use eframe::egui::{self, Ui};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Block {
    Basic,
    Picture,
    Dynamic,
    Color,
    Curve,
    Lch,
    Portrait,
    Detail,
    Local,
    Crop,
    Lens,
    Version,
    Output,
    Batch,
}
impl Block {
    pub(super) const ALL: [Self; 14] = [
        Self::Basic,
        Self::Picture,
        Self::Dynamic,
        Self::Color,
        Self::Curve,
        Self::Lch,
        Self::Portrait,
        Self::Detail,
        Self::Local,
        Self::Crop,
        Self::Lens,
        Self::Version,
        Self::Output,
        Self::Batch,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Basic => "基本 / 白平衡与曝光",
            Self::Picture => "色彩风格",
            Self::Dynamic => "动态范围",
            Self::Color => "亮度与色彩 / 去雾",
            Self::Curve => "色调曲线",
            Self::Lch => "颜色混合器",
            Self::Portrait => "人像增强",
            Self::Detail => "降噪 / 锐化",
            Self::Local => "局部润饰",
            Self::Crop => "裁剪与构图",
            Self::Lens => "相机与镜头校正",
            Self::Version => "版本历史",
            Self::Output => "导出",
            Self::Batch => "批量导出与复制",
        }
    }
}
pub(super) fn restore(saved: &[String]) -> Vec<Block> {
    let mut result = Vec::new();
    for key in saved {
        if let Some(b) = Block::ALL.into_iter().find(|b| format!("{b:?}") == *key)
            && !result.contains(&b)
        {
            result.push(b);
        }
    }
    for b in Block::ALL {
        if !result.contains(&b) {
            result.push(b);
        }
    }
    result
}
/// Lightroom groups color and white balance in Basic. Its dedicated Develop
/// workspace keeps a predictable photographic sequence without usage-driven jumps.
pub(super) fn lightroom_order(workshop_order: &[Block]) -> Vec<Block> {
    use Block::*;
    if workshop_order != Block::ALL {
        return workshop_order.to_vec();
    }
    vec![
        Basic, Curve, Lch, Detail, Lens, Crop, Dynamic, Picture, Portrait, Local, Color, Version,
        Output, Batch,
    ]
}
fn relocate(order: &mut Vec<Block>, from: Block, to: Block) {
    let index = |b| order.iter().position(|x| *x == b).unwrap();
    let (i, j) = (index(from), index(to));
    order.remove(i);
    order.insert(j, from);
}
impl Workspace {
    pub(super) fn tool_sorter(&mut self, ui: &mut Ui, compact: bool) -> Vec<(Block, egui::Rect)> {
        if ui
            .selectable_label(
                self.sorting_tools,
                if self.sorting_tools {
                    "完成排序"
                } else {
                    "工具排序…"
                },
            )
            .clicked()
        {
            self.sorting_tools = !self.sorting_tools;
        }
        if !self.sorting_tools {
            return Vec::new();
        }
        ui.weak("拖动工具名称，或点击上移、下移");
        let mut next = self.tool_order.clone();
        let shown: Vec<_> = next
            .iter()
            .copied()
            .filter(|b| !compact || *b != Block::Color)
            .collect();
        let mut drag = None;
        let mut rows = Vec::new();
        for (i, &b) in shown.iter().enumerate() {
            let row = ui
                .push_id(("order", b), |ui| {
                    ui.horizontal(|ui| {
                        if ui.add_enabled(i > 0, egui::Button::new("上移")).clicked() {
                            relocate(&mut next, b, shown[i - 1]);
                        }
                        if ui
                            .add_enabled(i + 1 < shown.len(), egui::Button::new("下移"))
                            .clicked()
                        {
                            relocate(&mut next, b, shown[i + 1]);
                        }
                        let r = ui
                            .add(
                                egui::Label::new(format!("≡  {}", b.label()))
                                    .sense(egui::Sense::click_and_drag()),
                            )
                            .on_hover_cursor(egui::CursorIcon::Grab);
                        if (r.dragged() || r.drag_stopped())
                            && let Some(pos) = r.interact_pointer_pos()
                        {
                            drag = Some((b, pos, r.drag_stopped()));
                        }
                        r.rect
                    })
                    .inner
                })
                .inner;
            rows.push((b, row));
        }
        let clip = ui.clip_rect();
        if let Some((from, pos, stop)) = drag
            && clip.contains(pos)
            && let Some(&(to, row)) = rows.iter().min_by(|a, b| {
                (a.1.center().y - pos.y)
                    .abs()
                    .total_cmp(&(b.1.center().y - pos.y).abs())
            })
        {
            // Scroll only while the list continues beyond the visible edge.
            if !stop {
                let dy = if pos.y < clip.top() + 24. && rows[0].1.top() < clip.top() {
                    8.
                } else if pos.y > clip.bottom() - 24.
                    && rows.last().unwrap().1.bottom() > clip.bottom()
                {
                    -8.
                } else {
                    0.
                };
                if dy != 0. {
                    ui.scroll_with_delta(egui::vec2(0., dy));
                    ui.ctx().request_repaint();
                }
            }
            if from != to {
                let below = pos.y > rows.iter().find(|x| x.0 == from).unwrap().1.center().y;
                ui.painter().hline(
                    ui.available_rect_before_wrap().x_range(),
                    if below { row.bottom() } else { row.top() },
                    (2., ACCENT),
                );
                if stop {
                    relocate(&mut next, from, to);
                }
            }
        }
        if ui.button("恢复默认顺序").clicked() {
            next = Block::ALL.to_vec();
        }
        if next != self.tool_order {
            self.tool_order = next;
            if let Some(path) = &self.preference_path
                && let Err(e) = nefkon_core::preferences::update_tool_order(
                    path,
                    self.tool_order.iter().map(|b| format!("{b:?}")).collect(),
                )
            {
                self.status = format!("工具顺序保存失败：{e}");
            }
        }
        ui.separator();
        rows
    }
}
#[test]
fn sort_roundtrip_and_migration() {
    let mut order = restore(&["Detail".into(), "Removed".into(), "Detail".into()]);
    assert_eq!(order.len(), Block::ALL.len());
    assert_eq!(order[0], Block::Detail);
    relocate(&mut order, Block::Batch, Block::Detail);
    assert_eq!(order[0], Block::Batch);
    relocate(&mut order, Block::Batch, Block::Output);
    assert_eq!(order.last(), Some(&Block::Batch));
    assert_eq!(
        restore(&order.iter().map(|b| format!("{b:?}")).collect::<Vec<_>>()),
        order
    );
}

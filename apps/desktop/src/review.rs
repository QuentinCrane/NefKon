//! Rating and label controls shared by the viewer, thumbnails and inspector.
use super::*;
use egui::{Align2, FontId, Rect, Response, Sense, StrokeKind};

pub(super) const LABELS: [&str; 10] = [
    "无标签",
    "红色",
    "橙色",
    "黄色",
    "绿色",
    "青色",
    "蓝色",
    "紫色",
    "品红色",
    "粉红色",
];
const COLORS: [[u8; 3]; 10] = [
    [86, 86, 86],
    [208, 2, 27],
    [223, 88, 45],
    [240, 169, 13],
    [98, 166, 18],
    [25, 162, 204],
    [26, 100, 198],
    [85, 67, 171],
    [173, 36, 151],
    [223, 76, 126],
];
// Inactive swatches sampled from the local filter-bar reference.
const DIM: [[u8; 3]; 10] = [
    [86, 86, 86],
    [87, 21, 30],
    [91, 52, 41],
    [97, 66, 14],
    [50, 83, 13],
    [37, 74, 97],
    [29, 57, 89],
    [36, 36, 62],
    [68, 25, 61],
    [86, 42, 63],
];
pub(super) const RATINGS: [&str; 7] = ["待删除", "未评级", "一星", "二星", "三星", "四星", "五星"];

#[derive(Clone, Copy)]
pub(super) enum Change {
    Rating(i8),
    Label(u8),
    Protect(bool),
}
impl Change {
    pub(super) fn apply(self, edit: &mut Edits) {
        match self {
            Self::Rating(v) => edit.rating = v,
            Self::Label(v) => edit.label = v,
            Self::Protect(v) => edit.protected = v,
        }
    }
}

fn activated(r: &Response) -> bool {
    r.clicked() && components::first_action(&r.ctx, r.id)
}

fn review_motion(
    ui: &Ui,
    r: &Response,
    channel: &str,
    active: bool,
    token: super::motion::Token,
) -> f32 {
    super::motion::bounded_progress(
        ui.ctx(),
        egui::Id::new(("review-motion", channel)),
        r.id,
        active,
        token,
    )
}
fn review_popup(ui: &mut Ui, anchor: egui::Id) {
    // At most one label menu per viewport. Its trigger identity is a value,
    // not an unbounded persistent temp key for every photo.
    let ctx = ui.ctx();
    let frame = ctx.cumulative_frame_nr();
    let slot = egui::Id::new(("review-label-popup", ctx.viewport_id()));
    let generation = ctx.data_mut(|d| {
        let (last, last_anchor, mut generation) = d
            .get_temp::<(u64, egui::Id, u64)>(slot)
            .unwrap_or((frame, anchor, frame));
        if frame > last.saturating_add(1) || last_anchor != anchor {
            generation = frame;
        }
        d.insert_temp(slot, (frame, anchor, generation));
        generation
    });
    let a = super::motion::reveal(
        ctx,
        slot,
        egui::Id::new((anchor, generation)),
        super::motion::Token::Popup,
    );
    ui.multiply_opacity(0.72 + 0.28 * a);
}

fn tile(ui: &Ui, r: &Response, n: u8, dim: bool, selected: bool) {
    let hover = review_motion(
        ui,
        r,
        "hover",
        r.hovered() || r.has_focus(),
        super::motion::Token::Hover,
    );
    let active = review_motion(
        ui,
        r,
        "label-enabled",
        !dim,
        super::motion::Token::Selection,
    );
    let [dr, dg, db] = DIM[n as usize];
    let [red, green, blue] = COLORS[n as usize];
    let tile_color = super::motion::color(
        Color32::from_rgb(dr, dg, db),
        Color32::from_rgb(red, green, blue),
        active.max(hover),
    );
    let outline = review_motion(
        ui,
        r,
        "label-outline",
        selected || r.hovered() || r.has_focus(),
        super::motion::Token::Selection,
    );
    let p = ui.painter();
    let rect = Rect::from_center_size(
        r.rect.center(),
        Vec2::splat(r.rect.width().min(r.rect.height()).min(16.)),
    );
    p.rect_filled(rect, 1., tile_color);
    if outline > 0.001 {
        p.rect_stroke(
            rect,
            1.,
            (
                1.,
                Color32::from_white_alpha((255. * outline).round() as u8),
            ),
            StrokeKind::Inside,
        );
    }
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        n.to_string(),
        FontId::proportional(10.5),
        super::motion::color(Color32::from_gray(160), Color32::WHITE, active.max(hover)),
    );
}

fn choose(ui: &mut Ui, value: u8) -> Option<Change> {
    let mut change = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 1.;
        for n in 0..=9 {
            let r = chrome::hit(
                ui,
                &format!("标签 {n} {}", LABELS[n as usize]),
                Vec2::splat(18.),
                n == value,
            );
            tile(ui, &r, n, false, n == value);
            if activated(&r) {
                change = Some(Change::Label(n));
            }
        }
    });
    change
}

fn picker(ui: &Ui, r: &Response, value: u8, visible: bool) -> Option<Change> {
    let mut change = None;
    let pop = egui::Popup::menu(r).show(|ui| {
        review_popup(ui, r.id);
        if let Some(v) = choose(ui, value) {
            change = Some(v);
            ui.close();
        }
    });
    if visible || pop.is_some() || r.has_focus() {
        tile(ui, r, value, false, false);
    }
    change
}

fn bin(p: &egui::Painter, m: egui::Pos2, color: Color32) {
    p.rect_filled(
        Rect::from_center_size(m + vec2(0., 1.), vec2(8., 10.)),
        1.,
        color,
    );
    p.line_segment([m + vec2(-5., -5.5), m + vec2(5., -5.5)], (1., color));
    p.line_segment([m + vec2(-1., -7.), m + vec2(1., -7.)], (1., color));
    p.text(
        m + vec2(0., 1.),
        Align2::CENTER_CENTER,
        "★",
        FontId::proportional(7.),
        FIELD,
    );
}
fn star(ui: &Ui, r: &Response, value: i8, target: i8, visible: bool) -> Option<Change> {
    let lit = if target < 0 {
        value < 0
    } else {
        value >= target
    };
    let shown = review_motion(
        ui,
        r,
        "star-visible",
        visible || r.has_focus(),
        super::motion::Token::Hover,
    );
    let selected = review_motion(ui, r, "star-selected", lit, super::motion::Token::Selection);
    let hover = review_motion(
        ui,
        r,
        "hover",
        r.hovered() || r.has_focus(),
        super::motion::Token::Hover,
    );
    if shown > 0.001 {
        let c = super::motion::color(
            super::motion::color(Color32::from_gray(99), Color32::WHITE, selected),
            ACCENT,
            hover,
        )
        .gamma_multiply(shown);
        if target < 0 {
            bin(ui.painter(), r.rect.center(), c);
        } else {
            ui.painter().text(
                r.rect.center(),
                Align2::CENTER_CENTER,
                "★",
                FontId::proportional(12.),
                c,
            );
        }
    }
    activated(r).then_some(Change::Rating(if value == target { 0 } else { target }))
}

pub(super) fn controls(ui: &mut Ui, e: Edits, inspector: bool) -> Option<Change> {
    let mut change = None;
    let prefix = if inspector { "面板" } else { "" };
    for n in [-1, 1, 2, 3, 4, 5] {
        let name = if n < 0 {
            format!("{prefix}标记待删除")
        } else {
            format!("{prefix}{n}★")
        };
        let r = chrome::hit(
            ui,
            &name,
            vec2(15., 21.),
            if n < 0 { e.rating < 0 } else { e.rating >= n },
        );
        change = star(ui, &r, e.rating, n, true).or(change);
    }
    ui.add_space(4.);
    let label = chrome::hit(
        ui,
        &format!("{prefix}选择颜色标签"),
        vec2(18., 21.),
        e.label > 0,
    );
    picker(ui, &label, e.label, true).or(change)
}

pub(super) fn thumbnail(
    ui: &Ui,
    parent: &Response,
    area: Rect,
    path: &Path,
    e: Edits,
) -> Option<Change> {
    let id = parent.id.with(path);
    let hover = parent.contains_pointer() || ui.rect_contains_pointer(area);
    let touch = |rect: Rect, index: i8, title: &str| {
        let r = ui.interact(rect, id.with(index), Sense::click());
        r.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                true,
                format!("{} {title}", name(path)),
            )
        });
        r.on_hover_text(title)
    };
    let label = touch(
        Rect::from_center_size(area.right_center() - vec2(8., 0.), Vec2::splat(16.)),
        0,
        "选择颜色标签",
    );
    let mut result = picker(ui, &label, e.label, hover || e.label > 0);
    let spacing = ((area.width() - 19.) / 6.).clamp(8., 14.);
    for (idx, n) in [-1, 1, 2, 3, 4, 5].into_iter().enumerate() {
        let center = area.left_center() + vec2(spacing * (idx as f32 + 0.5), 0.);
        let caption = if n < 0 {
            "标记待删除".into()
        } else {
            format!("{n}★")
        };
        let r = touch(
            Rect::from_center_size(center, vec2(spacing, 16.)),
            n,
            &caption,
        );
        let visible = hover || (n < 0 && e.rating < 0) || (n > 0 && e.rating >= n);
        result = star(ui, &r, e.rating, n, visible).or(result);
    }
    result
}

impl Workspace {
    pub(super) fn selection_shortcuts(&mut self, ctx: &Context) {
        if self.selected.is_none() {
            return;
        }
        let change = ctx.input_mut(|i| {
            // Fast chords can have both key-down and modifier-up in one
            // display frame. The final modifier state no longer identifies them.
            let keys = [
                Key::Num0,
                Key::Num1,
                Key::Num2,
                Key::Num3,
                Key::Num4,
                Key::Num5,
                Key::Num6,
                Key::Num7,
                Key::Num8,
                Key::Num9,
            ];
            let mut last = None;
            i.events.retain(|event| {
                let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = event
                else {
                    return true;
                };
                let Some(n) = keys.iter().position(|k| k == key) else {
                    return true;
                };
                if modifiers.command && !modifiers.alt && !modifiers.shift && n <= 5 {
                    last = Some(Change::Rating(n as i8));
                } else if modifiers.is_none() {
                    last = Some(Change::Label(n as u8));
                } else {
                    return true;
                }
                false
            });
            last
        });
        if let Some(change) = change {
            self.apply_review(ctx, change);
        }
    }

    pub(super) fn apply_review(&mut self, ctx: &Context, change: Change) {
        let paths = if matches!(self.current_view(), ViewMode::Two | ViewMode::Four) {
            self.selected.iter().cloned().collect()
        } else {
            self.marked_paths()
        };
        let mut any = false;
        for path in paths {
            let before = self.edits.get(&path).copied().unwrap_or_default();
            let mut after = before;
            change.apply(&mut after);
            if after != before {
                self.history
                    .entry(path.clone())
                    .or_default()
                    .push(before, false);
                self.edits.insert(path.clone(), after);
                self.dirty.insert(path);
                any = true;
            }
        }
        if any {
            self.changed = std::time::Instant::now();
            self.save_error = false;
            // A rating should not sort and stat an entire card on every key
            // press when neither the active order nor membership can change.
            use nefkon_core::catalog::Sort;
            if self.filter.ratings.contains(&true)
                || self.filter.labels.contains(&true)
                || self.filter.protected.is_some()
                || matches!(
                    self.filter.sort,
                    Sort::Rating | Sort::RatingAsc | Sort::Label | Sort::LabelDesc
                )
            {
                self.refresh();
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(450));
        }
    }
    pub(super) fn inspector_review(&mut self, ui: &mut Ui, e: Edits) -> bool {
        let action = ui
            .horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.;
                let action = controls(ui, e, true);
                ui.add_space(5.);
                ui.weak(LABELS[e.label as usize]);
                action
            })
            .inner;
        if let Some(change) = action {
            self.apply_review(ui.ctx(), change);
            return true;
        }
        false
    }
}

impl Workspace {
    // Keep the draft separate from the filter and the selection until Apply.
    pub(super) fn show_review_selection(&mut self, ctx: &Context) {
        let Some(mut draft) = self.review_selection.take() else {
            return;
        };
        let mut apply = false;
        let mut cancel = false;
        let dialog = egui::Modal::new(egui::Id::new("compound_review_selection")).show(ctx, |ui| {
            super::motion::popup_entry(ui);
            ui.set_max_width(390.);
            ui.heading("组合选择照片");
            ui.label("同组条件任一匹配，两组同时设置时须同时匹配。只在当前可见照片中选择。");
            ui.separator();
            ui.label("评级");
            ui.horizontal_wrapped(|ui| {
                for (name, flag) in RATINGS.iter().zip(&mut draft.ratings) {
                    ui.checkbox(flag, *name);
                }
            });
            ui.label("颜色标签");
            ui.horizontal_wrapped(|ui| {
                for (name, flag) in LABELS.iter().zip(&mut draft.labels) {
                    ui.checkbox(flag, *name);
                }
            });
            ui.separator();
            let active = draft.active();
            let count = if active {
                self.visible
                    .iter()
                    .filter(|item| {
                        draft
                            .matches_review(self.edits.get(&item.path).unwrap_or(&Edits::default()))
                    })
                    .count()
            } else {
                0
            };
            ui.label(format!("匹配 {count} / {} 张", self.visible.len()));
            ui.horizontal(|ui| {
                apply = ui
                    .add_enabled(count > 0, egui::Button::new("选择匹配照片"))
                    .clicked();
                if ui
                    .add_enabled(active, egui::Button::new("重置条件"))
                    .clicked()
                {
                    draft.clear();
                }
                cancel = ui.button("取消选择条件").clicked();
            });
        });
        if apply {
            self.mark_matching(|_, edit| draft.matches_review(edit));
        } else if !cancel && !dialog.should_close() {
            self.review_selection = Some(draft);
        }
    }
}

pub(super) fn menu_filters(ui: &mut Ui, f: &mut Filter) -> bool {
    let mut changed = false;
    ui.menu_button("颜色标签", |ui| {
        super::motion::popup_entry(ui);
        for (flag, label) in f.labels.iter_mut().zip(LABELS) {
            changed |= ui.checkbox(flag, label).changed();
        }
    });
    for (i, flag) in f.ratings.iter_mut().enumerate() {
        let caption = if i > 1 {
            format!("{} 星", i - 1)
        } else {
            RATINGS[i].into()
        };
        changed |= ui.checkbox(flag, caption).changed();
    }
    ui.menu_button("保护状态", |ui| {
        super::motion::popup_entry(ui);
        for (value, label) in [
            (None, "全部"),
            (Some(true), "已保护"),
            (Some(false), "未保护"),
        ] {
            changed |= ui
                .selectable_value(&mut f.protected, value, label)
                .changed();
        }
    });
    changed
}

fn filter_buttons(ui: &mut Ui, f: &mut Filter) -> bool {
    let mut changed = false;
    for (i, flag) in f.ratings.iter_mut().enumerate() {
        let r = chrome::hit(ui, &format!("筛选{}", RATINGS[i]), vec2(20.25, 22.), *flag);
        let m = r.rect.center();
        let intensity = review_motion(
            ui,
            &r,
            "filter-rating",
            *flag || r.hovered() || r.has_focus(),
            super::motion::Token::Selection,
        );
        let color = super::motion::color(Color32::from_gray(116), Color32::WHITE, intensity);
        if i == 0 {
            bin(ui.painter(), m, color);
        } else {
            ui.painter().text(
                m - vec2(3., 0.),
                Align2::CENTER_CENTER,
                "★",
                FontId::proportional(12.),
                color,
            );
            ui.painter().text(
                m + vec2(5., 0.),
                Align2::CENTER_CENTER,
                (i - 1).to_string(),
                FontId::proportional(10.),
                color,
            );
        }
        if activated(&r) {
            *flag = !*flag;
            changed = true;
        }
    }
    ui.add_space(9.);
    for (n, flag) in f.labels.iter_mut().enumerate() {
        let r = chrome::hit(
            ui,
            &format!("筛选标签 {n} {}", LABELS[n]),
            vec2(17.3, 22.),
            *flag,
        );
        tile(ui, &r, n as u8, !*flag, *flag && n == 0);
        if activated(&r) {
            *flag = !*flag;
            changed = true;
        }
    }
    ui.add_space(11.);
    for (value, caption) in [(false, "筛选未保护"), (true, "筛选已保护")] {
        let selected = f.protected == Some(value);
        let r = chrome::hit(ui, caption, vec2(22., 22.), selected);
        let intensity = review_motion(
            ui,
            &r,
            "filter-protect",
            selected || r.hovered() || r.has_focus(),
            super::motion::Token::Selection,
        );
        let c = super::motion::color(Color32::GRAY, Color32::WHITE, intensity);
        let m = r.rect.center();
        let p = ui.painter();
        p.circle_stroke(m - vec2(3., 0.), 3., (1.7, c));
        p.line_segment([m, m + vec2(7., 0.)], (1.7, c));
        p.line_segment([m + vec2(5., 0.), m + vec2(5., 3.)], (1.7, c));
        if !value {
            p.line_segment([m - vec2(6., 6.), m + vec2(6., 6.)], (1.5, c));
        }
        if activated(&r) {
            f.protected = (!selected).then_some(value);
            changed = true;
        }
    }
    changed
}

impl Workspace {
    pub(super) fn review_filters(&mut self, ui: &mut Ui) {
        let mut changed = false;
        let f = &mut self.filter;
        egui::Frame::new()
            .fill(Color32::from_gray(35))
            .stroke((1., DIVIDER))
            .inner_margin(egui::Margin::symmetric(7, 5))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.;
                    let close = chrome::hit(ui, "关闭筛选栏", vec2(20., 22.), false);
                    chrome::triangle(
                        ui.painter(),
                        close.rect.center(),
                        true,
                        true,
                        Color32::LIGHT_GRAY,
                    );
                    if activated(&close) {
                        self.filter_open = false;
                        f.clear();
                        changed = true;
                    }
                    ui.add_space(5.);
                    changed |= filter_buttons(ui, f);
                    ui.add_space(9.);
                    let old = f.format;
                    egui::ComboBox::from_id_salt("filter-format")
                        .width(92.)
                        .selected_text(if f.format == catalog::FileFormat::All {
                            "所有格式"
                        } else {
                            f.format.label()
                        })
                        .show_ui(ui, |ui| {
                            super::motion::popup_entry(ui);
                            use catalog::FileFormat::*;
                            for format in [All, Raw, Jpeg, Tiff, Png] {
                                ui.selectable_value(
                                    &mut f.format,
                                    format,
                                    if format == All {
                                        "所有格式"
                                    } else {
                                        format.label()
                                    },
                                );
                            }
                        });
                    changed |= old != f.format;
                    ui.add_space(9.);
                    let old = f.search.clone();
                    ui.allocate_ui(vec2(135., 22.), |ui| {
                        utility::text_input(
                            ui,
                            ui.make_persistent_id("photo_search"),
                            "搜索文件名",
                            &mut f.search,
                        );
                    });
                    changed |= old != f.search;
                    ui.add_space((ui.available_width() - 48.).max(5.));
                    let clear = ui.add_enabled(
                        f.active(),
                        egui::Button::new("清除").min_size(vec2(45., 21.)),
                    );
                    clear.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, f.active(), "清除筛选")
                    });
                    if activated(&clear) {
                        f.clear();
                        changed = true;
                    }
                });
            });
        if changed {
            self.refresh();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn star_selection_changes_immediately_and_ink_settles_over_real_frames() {
        let ctx = Context::default();
        if super::super::motion::reduced_motion(&ctx) {
            return;
        }
        let frame = |time, rating| {
            let mut selection = 0.;
            let _ = ctx.run(
                egui::RawInput {
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (_, r) = ui.allocate_exact_size(vec2(20., 20.), Sense::click());
                        assert!(star(ui, &r, rating, 1, true).is_none());
                        selection = review_motion(
                            ui,
                            &r,
                            "star-selected",
                            rating >= 1,
                            super::super::motion::Token::Selection,
                        );
                    });
                },
            );
            selection
        };
        assert_eq!(frame(1., 0), 0.);
        assert_eq!(frame(1.03, 1), 0.);
        let partial = frame(1.07, 1);
        assert!(partial > 0. && partial < 1.);
        assert_eq!(frame(1.3, 1), 1.);
        assert_eq!(frame(1.4, 0), 1.);
        assert_eq!(frame(1.7, 0), 0.);
    }
    #[test]
    fn numeric_shortcuts_distinguish_stars_labels_and_ui_zoom() {
        let ctx = Context::default();
        let path = PathBuf::from("missing-test-folder/selected.NEF");
        let mut ws = Workspace::new(
            &ctx,
            PathBuf::from("missing-test-folder"),
            Mode::Independent,
            None,
        );
        ws.reference_layout = true;
        // Exercise a non-default zoom on every platform, including macOS.
        ws.ui_scale = 125;
        ws.files.push(path.clone());
        ws.selected = Some(path.clone());
        ws.refresh();
        let mut press = |key, ctrl, shift, alt| {
            let modifiers = egui::Modifiers {
                ctrl,
                command: ctrl,
                shift,
                alt,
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
            let _ = ctx.run(input, |ctx| {
                ws.scale_shortcuts(ctx);
                ws.selection_shortcuts(ctx);
            });
            ws.dirty.clear();
            let edit = ws.edits.get(&path).copied().unwrap_or_default();
            (edit.rating, edit.label, ws.ui_scale)
        };
        let keys = [
            Key::Num0,
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
        ];
        for (i, &key) in keys.iter().enumerate().skip(1) {
            assert_eq!(press(key, false, false, false), (0, i as u8, 125));
        }
        for (i, &key) in keys.iter().enumerate().take(6).skip(1) {
            assert_eq!(press(key, true, false, false), (i as i8, 9, 125));
        }
        assert_eq!(press(Key::Num2, false, true, false), (5, 9, 125));
        assert_eq!(press(Key::Num4, true, false, true), (5, 9, 125));
        assert_eq!(press(Key::Num0, true, false, false), (0, 9, 125));
        assert_eq!(press(Key::Num3, true, false, false), (3, 9, 125));
        assert_eq!(press(Key::Num0, true, true, false), (3, 9, 100));
        assert_eq!(press(Key::Num0, false, false, false), (3, 0, 100));
    }
}

//! Alternative control layout for the same edit record, history and preview pipeline.
use super::{ACCENT, AdjustmentLayout, Edits, Workspace, studio};
use eframe::egui::{self, Color32, RichText, Ui, pos2, vec2};

impl Workspace {
    pub(super) fn set_adjustment_layout(&mut self, layout: AdjustmentLayout) {
        if self.adjustment_layout == layout {
            return;
        }
        self.adjustment_layout = layout;
        if let Some(path) = &self.preference_path
            && let Err(error) = nefkon_core::preferences::update_adjustment_layout(path, layout)
        {
            self.status = format!("调整面板样式保存失败：{error}");
        }
    }

    pub(super) fn layout_switch(&mut self, ui: &mut Ui) {
        for (layout, label, width) in [
            (AdjustmentLayout::Workshop, "尼康工坊", 60.),
            (AdjustmentLayout::Lightroom, "Lightroom", 72.),
        ] {
            let active = self.adjustment_layout == layout;
            let r = studio::text_tab(ui, label, &format!("{label} 调整布局"), active, width);
            if r.on_hover_text("切换面板布局，保留所有照片参数和历史记录")
                .clicked()
            {
                self.set_adjustment_layout(layout);
                ui.ctx().request_repaint();
            }
        }
    }

    pub(super) fn white_balance_preset(&mut self, ui: &mut Ui, edit: &mut Edits, empty: bool) {
        let presets = [
            ("默认", 0),
            ("自动灰样估计（独立）", 0),
            ("白炽灯（独立）", 3000),
            ("晴天（独立）", 5200),
            ("阴天（独立）", 6000),
            ("背阴（独立）", 7500),
            ("闪光灯（独立）", 5600),
            ("手动色温（独立）", 5500),
        ];
        let prior = edit.wb_preset;
        let width = if ui.layout().main_dir == egui::Direction::RightToLeft {
            bounded_width(ui.available_width(), 68., 115.)
        } else {
            ui.available_width()
        };
        let combo = egui::ComboBox::from_id_salt("wb_preset")
            .width(width)
            .selected_text(if empty {
                ""
            } else {
                presets[edit.wb_preset.min(7) as usize].0
            })
            .show_ui(ui, |ui| {
                super::motion::popup_entry(ui);
                for (i, (label, _)) in presets.iter().enumerate() {
                    ui.selectable_value(&mut edit.wb_preset, i as u8, *label);
                }
            });
        combo.response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "白平衡预设")
        });
        if edit.wb_preset != prior {
            edit.wb_kelvin = presets[edit.wb_preset as usize].1;
            edit.warmth = 0.;
            edit.tint = 0.;
            if edit.wb_preset == 1 {
                let mut sum = [0_u64; 3];
                let mut n = 0_u64;
                if let Some(img) = &self.preview_pixels {
                    for px in img.pixels.iter().step_by(16) {
                        let [r, g, b, _] = px.to_array();
                        let hi = r.max(g).max(b);
                        let lo = r.min(g).min(b);
                        if lo > 35 && hi < 220 && hi - lo < 35 {
                            for (s, v) in sum.iter_mut().zip([r, g, b]) {
                                *s += u64::from(v);
                            }
                            n += 1;
                        }
                    }
                }
                if n >= 10 {
                    let sample = sum.map(|s| (s / n) as u8);
                    if let Some((w, t)) = nefkon_core::render::gray_balance(sample, 0., 0.) {
                        edit.warmth = w;
                        edit.tint = t;
                    }
                } else {
                    self.status = "没有足够中性样本供独立白平衡估计".into();
                }
            }
        }
    }

    pub(super) fn kelvin(ui: &mut Ui, edit: &mut Edits) {
        let open = edit.wb_kelvin > 0;
        let id = ui.make_persistent_id("wb-kelvin-disclosure");
        let value_key = id.with("last-kelvin");
        if open {
            ui.ctx()
                .data_mut(|d| d.insert_temp(value_key, edit.wb_kelvin));
        }
        let mut closing_value = ui
            .ctx()
            .data(|d| d.get_temp::<u16>(value_key))
            .unwrap_or(5500);
        animated_body(ui, id, open, |ui| {
            if !open {
                ui.disable();
            }
            ui.horizontal(|ui| {
                ui.label("色温 K");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let r = ui.add_sized(
                        [76., 18.],
                        egui::DragValue::new(if open {
                            &mut edit.wb_kelvin
                        } else {
                            &mut closing_value
                        })
                        .range(2500..=10000)
                        .speed(10),
                    );
                    r.widget_info(|| {
                        egui::WidgetInfo::slider(true, f64::from(edit.wb_kelvin), "独立色温 K")
                    });
                });
            });
        });
    }
}

impl Workspace {
    pub(super) fn develop_footer(&mut self, ui: &mut Ui) {
        let Some(path) = self.selected.as_ref() else {
            return;
        };
        let current = self.edits.get(path).copied().unwrap_or_default();
        // Revalidate the cached position after sorting, filtering or changing folders.
        let key = ui.make_persistent_id("develop-position");
        let index = ui
            .ctx()
            .data(|d| d.get_temp::<usize>(key))
            .filter(|i| self.visible.get(*i).is_some_and(|item| &item.path == path))
            .or_else(|| self.visible.iter().position(|item| &item.path == path));
        if let Some(i) = index {
            ui.ctx().data_mut(|d| d.insert_temp(key, i));
        }
        let previous = index
            .and_then(|i| i.checked_sub(1))
            .map(|i| &self.visible[i].path)
            .filter(|p| self.snapshots.contains_key(*p))
            .map(|p| self.edits.get(p).copied().unwrap_or_default());
        let can_edit = self.snapshots.contains_key(path)
            && !(self.embedded && nefkon_core::decode::is_raw(path));
        ui.add_space(3.);
        ui.columns(2, |cols| {
            cols[0].add_enabled_ui(can_edit && previous.is_some(), |ui| {
                if ui
                    .add_sized([ui.available_width(), 23.], egui::Button::new("上一张设置"))
                    .on_hover_text("套用当前排序中上一张照片的调整，可撤销")
                    .clicked()
                    && let Some(edit) = previous
                {
                    self.change_edit(
                        ui.ctx(),
                        Edits {
                            rating: current.rating,
                            label: current.label,
                            protected: current.protected,
                            camera_fit: current.camera_fit,
                            ..edit
                        },
                    );
                }
            });
            cols[1].add_enabled_ui(can_edit, |ui| {
                if ui
                    .add_sized([ui.available_width(), 23.], egui::Button::new("复位"))
                    .on_hover_text("复位当前照片的调整，保留评级和标签，可撤销")
                    .clicked()
                {
                    self.change_edit(
                        ui.ctx(),
                        Edits {
                            rating: current.rating,
                            label: current.label,
                            protected: current.protected,
                            ..Edits::default()
                        },
                    );
                }
            });
        });
    }
}

pub(super) fn group(
    ui: &mut Ui,
    compact: bool,
    module: super::Module,
    title: &str,
    body: impl FnOnce(&mut Ui),
) {
    if !compact {
        super::section(ui, module, |ui| {
            super::components::collapse(ui, title, body)
        });
        return;
    }
    let key = ui.make_persistent_id(("develop-group", title));
    let mut open = ui.ctx().data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
    header(
        ui,
        match module {
            super::Module::Lch => "颜色混合器",
            super::Module::Detail => "细节",
            super::Module::Lens => "镜头校正",
            _ => title,
        },
        &mut open,
    );
    ui.ctx().data_mut(|d| d.insert_temp(key, open));
    animated_body(ui, key.with("body"), open, |ui| {
        ui.push_id(key, |ui| {
            panel().inner_margin(6).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                body(ui);
            })
        });
    });
}

pub(super) fn animated_body(ui: &mut Ui, id: egui::Id, open: bool, content: impl FnOnce(&mut Ui)) {
    let mut state =
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, open);
    state.set_open(open);
    state.show_body_unindented(ui, content);
}

const BODY: Color32 = Color32::from_rgb(44, 47, 51);
const RULE: Color32 = Color32::from_rgb(62, 65, 70);

pub(super) fn panel() -> egui::Frame {
    egui::Frame::new().fill(BODY).corner_radius(8)
}

pub(super) fn header(ui: &mut Ui, title: &str, open: &mut bool) {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 23.), egui::Sense::click());
    r.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), *open, title)
    });
    if r.clicked() && super::components::first_action(ui.ctx(), r.id) {
        *open = !*open;
    }
    let p = ui.painter();
    let hover = super::motion::progress(
        ui.ctx(),
        r.id.with("header-hover"),
        r.hovered() || r.has_focus(),
        super::motion::Token::Hover,
    );
    let color = super::motion::color(Color32::from_gray(202), Color32::WHITE, hover);
    if hover > 0.001 {
        p.rect_filled(rect, 6., BODY.gamma_multiply(hover));
    } else if !*open {
        p.hline(rect.x_range(), rect.bottom(), (1., studio::BAR));
    }
    let c = rect.right_center() - vec2(10., 0.);
    let openness = super::motion::progress(
        ui.ctx(),
        r.id.with("chevron"),
        *open,
        super::motion::Token::Disclosure,
    );
    let dy = egui::lerp(-1.0..=1.0, openness);
    p.add(egui::Shape::line(
        vec![
            c + vec2(-3.5, -1.5 * dy),
            c + vec2(0., 1.5 * dy),
            c + vec2(3.5, -1.5 * dy),
        ],
        egui::Stroke::new(1.4_f32, if *open || r.hovered() { ACCENT } else { color }),
    ));
    p.text(
        rect.left_center() + vec2(7., 0.),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(12.5),
        color,
    );
}

fn divider(ui: &mut Ui, title: &str) {
    ui.add_space(3.);
    ui.painter().hline(
        ui.available_rect_before_wrap().x_range(),
        ui.cursor().top(),
        (1., RULE),
    );
    ui.add_space(3.);
    if !title.is_empty() {
        ui.horizontal(|ui| {
            ui.add_space(54.);
            ui.label(
                RichText::new(title)
                    .size(10.5)
                    .color(Color32::from_rgb(173, 179, 188)),
            );
        });
    }
}

impl Workspace {
    pub(super) fn basic_sliders(&mut self, ui: &mut Ui, e: &mut Edits, native_quick: bool) {
        panel().inner_margin(6).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            studio::flat_controls(ui);
            ui.spacing_mut().item_spacing = vec2(2., 0.);
            ui.spacing_mut().interact_size = vec2(18., 15.);
            ui.spacing_mut().button_padding = vec2(2., 1.);
            ui.style_mut().override_font_id = Some(egui::FontId::proportional(10.5));
            for (bit, label) in [(1, "启用独立优化"), (2, "启用白平衡"), (4, "启用曝光补偿")]
            {
                if e.disabled_groups & bit != 0 && ui.small_button(label).clicked() {
                    e.disabled_groups &= !bit;
                }
            }
            ui.add_enabled_ui(!e.bypass, |ui| {
                if !native_quick || self.advanced_tools || e.style!=0 {
                ui.add_enabled_ui(e.disabled_groups & 1 == 0, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(if native_quick {"独立色彩风格"}else{"色彩风格"}).on_hover_text("NefKon 自有色彩渲染风格。尼康原厂优化校准保留在拍摄信息，不等同于 Adobe 相机配对配置文件。");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                        let matched = self.shown_edits.camera_fit.is_some_and(|fit| fit.tone);
                        let name = |look: &nefkon_core::looks::Look| {
                            if look.id == 0 && matched { "机内基准" } else { look.name_zh }
                        };
                        let styles = egui::ComboBox::from_id_salt("develop-profile")
                            .width(bounded_width(ui.available_width(),68.,115.))
                            .selected_text(name(nefkon_core::looks::get(e.style)))
                            .show_ui(ui, |ui| { super::motion::popup_entry(ui);
                                for look in &nefkon_core::looks::LOOKS {
                                    ui.selectable_value(&mut e.style, look.id, name(look));
                                }
                            });
                        styles.response.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Button,
                                ui.is_enabled(),
                                "选择照片风格",
                            )
                        });
                        });
                    });
                });
                divider(ui, "");
                }
                if !native_quick || self.advanced_tools || e.wb_preset!=0 || e.wb_kelvin!=0 || e.warmth!=0. || e.tint!=0. {
                ui.add_enabled_ui(e.disabled_groups & 2 == 0, |ui| {
                    ui.horizontal(|ui| {
                        if super::edit_icon(
                            ui,
                            super::EditIcon::Gray,
                            "白平衡吸管",
                            true,
                            self.canvas_tool == super::CanvasTool::Gray,
                        ) {
                            self.set_view(super::ViewMode::Single);
                            self.canvas_tool = super::CanvasTool::Gray;
                        }
                        ui.label(if native_quick {"独立 RGB 白平衡"}else{"白平衡"});
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|self.white_balance_preset(ui,e,false));
                    });
                    Self::kelvin(ui, e);
                    row(ui, "色温", &mut e.warmth, Rail::Temperature);
                    row(ui, "色调", &mut e.tint, Rail::Tint);
                });
                }
                divider(ui, if native_quick {"独立后处理"}else{"色调"});
                if !native_quick {
                    let before = e.ev;
                    row(ui, "曝光度", &mut e.ev, Rail::Exposure);
                    if e.ev != before {e.disabled_groups &= !4;}
                }
                ui.add_enabled_ui(e.disabled_groups & 1 == 0, |ui| {
                    row(ui, "对比度", &mut e.contrast, Rail::Neutral);
                    ui.add_space(7.);
                    row(ui, "高光", &mut e.highlights, Rail::Neutral);
                    row(ui, "阴影", &mut e.shadows, Rail::Neutral);
                    row(ui, "白色色阶", &mut e.tone_ends[1], Rail::Neutral);
                    row(ui, "黑色色阶", &mut e.tone_ends[0], Rail::Neutral);
                });
                divider(ui, "偏好");
                ui.add_enabled_ui(e.disabled_groups & 1 == 0, |ui| {
                    row(ui, "纹理", &mut e.mid_sharp, Rail::Neutral);
                    row(ui, "清晰度", &mut e.clarity, Rail::Neutral);
                });
                row(ui, "去朦胧", &mut e.dehaze, Rail::Neutral);
                ui.add_space(6.);
                row(ui, "鲜艳度", &mut e.color_boost, Rail::Neutral);
                row(ui, "饱和度", &mut e.saturation, Rail::Neutral);
            });
        });
    }
}

#[derive(Clone, Copy)]
enum Rail {
    Neutral,
    Exposure,
    Temperature,
    Tint,
}

fn row(ui: &mut Ui, label: &str, value: &mut f32, rail: Rail) {
    let exposure = matches!(rail, Rail::Exposure);
    let (max, factor, step, decimals) = if exposure {
        (5., 1., 0.01, 2)
    } else {
        (100., 100., 1., 0)
    };
    let mut display = (*value * factor).clamp(-max, max);
    let key = if exposure { "EV" } else { label };
    ui.push_id(("develop", key), |ui| {
        ui.horizontal(|ui| {
            let (bounds, title) = ui.allocate_exact_size(vec2(53., 15.), egui::Sense::click());
            ui.painter().text(
                bounds.left_center() + vec2(2., 0.),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(10.5),
                Color32::from_gray(223),
            );
            let mut reset = title.double_clicked();
            title.on_hover_text(match rail {
                Rail::Temperature => "相对白平衡微调 · 冷 / 暖 · 双击复位",
                Rail::Tint => "绿 / 品红 · 双击复位",
                Rail::Exposure => "曝光补偿 EV · 双击复位",
                Rail::Neutral if label == "纹理" => "使用 NefKon 中等锐化，双击复位",
                Rail::Neutral if label == "鲜艳度" => "使用 NefKon 颜色增强，双击复位",
                Rail::Neutral => "双击名称或滑杆复位",
            });
            ui.spacing_mut().slider_width = (ui.available_width() - 42.).max(24.);
            let slider = ui.add(
                egui::Slider::new(&mut display, -max..=max)
                    .step_by(step)
                    .clamping(egui::SliderClamping::Edits)
                    .show_value(false)
                    .handle_shape(egui::style::HandleShape::Circle),
            );
            slider
                .widget_info(|| egui::WidgetInfo::slider(ui.is_enabled(), f64::from(display), key));
            if slider.is_pointer_button_down_on() || slider.drag_started() {
                slider.request_focus();
            }
            reset |= slider.double_clicked()
                || (slider.hovered()
                    && ui.input(|i| {
                        i.pointer
                            .button_double_clicked(egui::PointerButton::Primary)
                    }));
            let input = ui.add_sized(
                [40., 15.],
                egui::DragValue::new(&mut display)
                    .speed(step)
                    .range(-max..=max)
                    .fixed_decimals(decimals),
            );
            input.widget_info(|| {
                egui::WidgetInfo::slider(ui.is_enabled(), f64::from(display), format!("数值 {key}"))
            });
            let changed = input.changed() || slider.changed();
            input.on_hover_text("单击输入精确数值，拖动微调");
            if reset {
                display = 0.;
            }
            if reset || changed {
                *value = display / factor;
            }
            let r = slider.rect;
            let p = ui.painter_at(r.expand(1.));
            p.rect_filled(r.expand(1.), 0., BODY);
            let y = r.center().y;
            let a = r.left() + r.height() / 2.5;
            let b = r.right() - r.height() / 2.5;
            let center = (a + b) * 0.5;
            let x = egui::lerp(a..=b, 0.5 + display / (2. * max));
            let colors = match rail {
                Rail::Temperature => [
                    Color32::from_rgb(65, 142, 246),
                    Color32::from_rgb(248, 201, 78),
                ],
                Rail::Tint => [
                    Color32::from_rgb(70, 187, 117),
                    Color32::from_rgb(218, 106, 210),
                ],
                _ => [Color32::from_gray(91), Color32::from_gray(131)],
            };
            let mut mesh = egui::Mesh::default();
            for (x, c) in [
                (a, colors[0]),
                (center, Color32::from_gray(109)),
                (b, colors[1]),
            ] {
                mesh.colored_vertex(pos2(x, y - 1.), c);
                mesh.colored_vertex(pos2(x, y + 1.), c);
            }
            for i in [0, 2] {
                mesh.add_triangle(i, i + 1, i + 2);
                mesh.add_triangle(i + 2, i + 1, i + 3);
            }
            p.add(egui::Shape::mesh(mesh));
            for tick in 1..10 {
                let h = if tick == 5 { 4. } else { 2.5 };
                p.vline(
                    egui::lerp(a..=b, tick as f32 / 10.),
                    y - h..=y - 1.,
                    (0.75, Color32::from_gray(110)),
                );
            }
            let active = slider.hovered() || slider.has_focus() || slider.dragged();
            let emphasis = super::motion::progress(
                ui.ctx(),
                slider.id.with("thumb-emphasis"),
                active,
                super::motion::Token::Hover,
            );
            let thumb = pos2(x, y);
            if display != 0. && matches!(rail, Rail::Neutral | Rail::Exposure) {
                p.hline(center.min(x)..=center.max(x), y, (2., ACCENT));
            }
            p.circle_filled(
                thumb,
                3.5 + emphasis,
                super::motion::color(Color32::from_gray(212), ACCENT, emphasis),
            );
            slider.on_hover_text("方向键微调，双击复位");
        });
    });
}

fn bounded_width(value: f32, min: f32, max: f32) -> f32 {
    if value.is_nan() {
        max
    } else {
        value.clamp(min, max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kelvin_disclosure_closes_without_clamping_hidden_zero_value() {
        let ctx = egui::Context::default();
        let mut edit = Edits {
            wb_kelvin: 7300,
            ..Default::default()
        };
        let frame = |time, edit: &mut Edits| {
            let _ = ctx.run(
                egui::RawInput {
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| Workspace::kelvin(ui, edit));
                },
            );
        };
        frame(1., &mut edit);
        assert_eq!(edit.wb_kelvin, 7300);
        edit.wb_kelvin = 0;
        for time in [1.03, 1.06, 1.10, 1.30, 1.60] {
            frame(time, &mut edit);
            assert_eq!(edit.wb_kelvin, 0);
        }
    }
    #[test]
    fn compact_rows_scale_values_and_handle_keyboard_and_double_click() {
        for (rail, factor) in [
            (Rail::Exposure, 5.),
            (Rail::Temperature, 1.),
            (Rail::Neutral, 1.),
        ] {
            let ctx = egui::Context::default();
            let mut v = 0.;
            let frame = |events, time, val: &mut f32| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(330., 90.),
                        )),
                        events,
                        time: Some(time),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| row(ui, "control", val, rail));
                    },
                )
            };
            frame(vec![], 0., &mut v);
            let point = pos2(216., 18.);
            let click = |pressed| egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(
                vec![egui::Event::PointerMoved(point), click(true)],
                1.,
                &mut v,
            );
            frame(vec![click(false)], 1.05, &mut v);
            assert!((0.25..0.7).contains(&(v / factor)), "{v}");
            let prev = v;
            frame(
                vec![egui::Event::Key {
                    key: egui::Key::ArrowRight,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                2.,
                &mut v,
            );
            assert!((v - prev - 0.01).abs() < 0.0001, "{prev} -> {v}");
            for (t, pressed) in [(3., true), (3.05, false), (3.12, true), (3.17, false)] {
                frame(vec![click(pressed)], t, &mut v);
            }
            assert_eq!(v, 0.);
        }
    }
}

//! Vector symbols in logical points. Each icon and its optional caption share
//! one hit target, accessible name and keyboard focus stop.
use super::*;

#[derive(Clone, Copy)]
pub(crate) enum Icon {
    Mode(ViewMode),
    Pin,
    Filter,
    Options,
    Info,
    Metadata,
    Link,
    Fit,
    Zoom(bool),
    More,
    Pixels,
    Detail,
    FilmSize,
    Display,
    Panel,
    Keyboard,
    Accessibility,
    Folder,
    Engine,
    Save,
    Reset,
}

impl Icon {
    pub(crate) fn paint(self, p: &egui::Painter, center: egui::Pos2, color: Color32) {
        let pt = |x, y| center + vec2(x, y);
        let stroke = egui::Stroke::new(1.4_f32, color);
        let line = |x, y, u, v| {
            p.line_segment([pt(x, y), pt(u, v)], stroke);
        };
        let frame = |x, y, w, h| {
            p.rect_stroke(
                Rect::from_center_size(pt(x, y), vec2(w, h)),
                1.5,
                stroke,
                StrokeKind::Inside,
            );
        };
        match self {
            Self::Mode(ViewMode::Grid) => {
                for y in [-4., 4.] {
                    for x in [-6., 0., 6.] {
                        p.rect_filled(Rect::from_center_size(pt(x, y), vec2(4.5, 5.5)), 1., color);
                    }
                }
            }
            Self::Mode(ViewMode::List) => {
                for y in [-5., 0., 5.] {
                    p.circle_filled(pt(-7., y), 1.4, color);
                    line(-3., y, 8., y);
                }
            }
            Self::Mode(ViewMode::Single) => {
                frame(0., 0., 18., 14.);
                p.circle_filled(pt(-4., -2.), 1.4, color);
                line(-6., 4., -2., 0.);
                line(-2., 0., 0., 2.);
                line(0., 2., 4., -2.);
                line(4., -2., 8., 2.);
            }
            Self::Mode(ViewMode::Two) => {
                for x in [-5., 5.] {
                    frame(x, 0., 8., 15.);
                }
            }
            Self::Mode(ViewMode::Four) => {
                for x in [-5., 5.] {
                    for y in [-4.25, 4.25] {
                        frame(x, y, 8., 7.);
                    }
                }
            }
            Self::Mode(ViewMode::BeforeAfter) => {
                frame(0., 0., 18., 14.);
                p.rect_filled(Rect::from_min_max(pt(1.5, -5.), pt(7., 5.)), 0.5, color);
                line(0., -9., 0., 9.);
            }
            Self::Pin => {
                frame(0., 3., 14., 10.);
                p.rect_stroke(
                    Rect::from_min_max(pt(-4.5, -8.5), pt(4.5, -0.5)),
                    egui::CornerRadius {
                        nw: 4,
                        ne: 4,
                        sw: 0,
                        se: 0,
                    },
                    stroke,
                    StrokeKind::Inside,
                );
                p.circle_filled(pt(0., 2.5), 1.4, color);
                line(0., 3., 0., 5.);
            }
            Self::Filter => {
                for (y, w) in [(-5., 8.), (0., 5.5), (5., 2.5)] {
                    line(-w, y, w, y);
                }
            }
            Self::Info => {
                p.circle_stroke(center, 7.5, stroke);
                p.circle_filled(pt(0., -3.5), 1.1, color);
                line(-1.5, -0.5, 0.5, -0.5);
                line(0., -0.5, 0., 4.);
                line(-1.8, 4., 1.8, 4.);
            }
            Self::Metadata => {
                line(-7., -7., 1., -7.);
                line(1., -7., 8., 0.);
                line(8., 0., 0., 8.);
                line(0., 8., -7., 1.);
                line(-7., 1., -7., -7.);
                p.circle_stroke(pt(-2.8, -2.8), 1.5, stroke);
            }
            Self::Options => {
                for (y, x) in [(-5., -3.), (0., 3.), (5., -2.)] {
                    line(-8., y, x - 2., y);
                    p.circle_stroke(pt(x, y), 1.8, stroke);
                    line(x + 2., y, 8., y);
                }
            }
            Self::Link => {
                for (x, y) in [(-4., 2.), (4., -2.)] {
                    p.rect_stroke(
                        Rect::from_center_size(pt(x, y), vec2(10., 8.)),
                        4.,
                        stroke,
                        StrokeKind::Inside,
                    );
                }
                line(-4., 2., 4., -2.);
            }
            Self::Fit => {
                frame(0., 0., 10., 8.);
                for x in [-1., 1.] {
                    for y in [-1., 1.] {
                        line(x * 5., y * 7., x * 8.5, y * 7.);
                        line(x * 8., y * 7., x * 8., y * 3.5);
                    }
                }
            }
            Self::Pixels => {
                frame(0., 0., 15., 15.);
                for x in [-2.5, 2.5] {
                    for y in [-2.5, 2.5] {
                        p.rect_filled(Rect::from_center_size(pt(x, y), vec2(4., 4.)), 0.4, color);
                    }
                }
            }
            Self::Zoom(_) | Self::Detail => {
                p.circle_stroke(pt(-1.8, -1.8), 6.2, stroke);
                line(2.5, 2.5, 8., 8.);
                if let Self::Zoom(plus) = self {
                    line(-5., -1.8, 1.4, -1.8);
                    if plus {
                        line(-1.8, -5., -1.8, 1.4);
                    }
                } else {
                    line(-1.8, -7.5, -1.8, 4.);
                    p.circle_filled(pt(1., -1.8), 1.5, color);
                }
            }
            Self::More => {
                for x in [-6., 0., 6.] {
                    p.circle_filled(pt(x, 0.), 1.6, color);
                }
            }
            Self::FilmSize => {
                frame(0., 0., 18., 14.);
                line(-8., 1., 8., 1.);
                for x in [-3., 3.] {
                    line(x, 1., x, 6.);
                }
            }
            Self::Display => {
                frame(0., -2., 18., 12.);
                line(0., 4., 0., 8.);
                line(-5., 8., 5., 8.);
            }
            Self::Panel => {
                frame(0., 0., 18., 15.);
                line(-3., -7., -3., 7.);
                line(3., -7., 3., 7.);
            }
            Self::Keyboard => {
                frame(0., 0., 18., 13.);
                for y in [-3., 0.] {
                    for x in [-5., -1., 3.] {
                        p.circle_filled(pt(x, y), 0.8, color);
                    }
                }
                line(-4., 3., 5., 3.);
            }
            Self::Accessibility => {
                p.circle_stroke(pt(0., -5.5), 2., stroke);
                line(-7., -1., 7., -1.);
                line(0., -3.5, 0., 3.);
                line(0., 3., -5., 8.);
                line(0., 3., 5., 8.);
            }
            Self::Folder => {
                p.add(egui::Shape::line(
                    vec![
                        pt(-9., 7.),
                        pt(-9., -6.),
                        pt(-2., -6.),
                        pt(0., -3.),
                        pt(9., -3.),
                        pt(9., 7.),
                        pt(-9., 7.),
                    ],
                    stroke,
                ));
            }
            Self::Engine => {
                p.circle_stroke(center, 5., stroke);
                p.circle_stroke(center, 2., stroke);
                for (x, y) in [(1., 0.), (0., 1.), (-1., 0.), (0., -1.)] {
                    line(5. * x, 5. * y, 8. * x, 8. * y);
                }
            }
            Self::Save => {
                frame(0., 0., 16., 16.);
                frame(0., 4., 9., 6.);
                line(-4., -7., -4., -1.);
                line(-4., -1., 3., -1.);
                line(3., -1., 3., -7.);
            }
            Self::Reset => {
                p.add(egui::Shape::line(
                    vec![
                        pt(-6., -4.),
                        pt(-2., -7.),
                        pt(3., -6.),
                        pt(7., -2.),
                        pt(7., 3.),
                        pt(3., 7.),
                        pt(-2., 7.),
                        pt(-6., 4.),
                    ],
                    stroke,
                ));
                line(-6., -4., -7., -8.);
                line(-6., -4., -2., -3.);
            }
        }
    }

    pub(crate) fn button(
        self,
        ui: &mut Ui,
        label: &str,
        active: bool,
        caption: bool,
    ) -> egui::Response {
        self.named_button(ui, label, label, active, caption)
    }

    pub(crate) fn named_button(
        self,
        ui: &mut Ui,
        label: &str,
        accessible: &str,
        active: bool,
        caption: bool,
    ) -> egui::Response {
        let text = caption.then(|| {
            ui.painter().layout_no_wrap(
                label.into(),
                FontId::proportional(12.),
                Color32::PLACEHOLDER,
            )
        });
        let width = text.as_ref().map_or(28., |t| 32. + t.size().x);
        let (r, response) = ui.allocate_exact_size(vec2(width, 26.), Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::Button,
                ui.is_enabled(),
                active,
                accessible,
            )
        });
        #[cfg(test)]
        let frame_number = ui.ctx().cumulative_frame_nr();
        #[cfg(test)]
        ui.ctx().data_mut(|d| {
            d.insert_temp(egui::Id::new(("studio.icon", frame_number, accessible)), r)
        });
        let hovered = response.hovered() || response.has_focus();
        let p = ui.painter();
        if active || hovered {
            p.rect_filled(
                r,
                5.,
                if active {
                    SELECTED
                } else {
                    Color32::from_gray(62)
                },
            );
        }
        if response.has_focus() {
            p.rect_stroke(r, 5., (1., ORANGE), StrokeKind::Inside);
        }
        let color = if active {
            ORANGE
        } else if hovered {
            Color32::WHITE
        } else {
            Color32::from_gray(205)
        };
        self.paint(p, r.left_center() + vec2(14., 0.), color);
        if let Some(t) = text {
            p.galley(r.left_center() + vec2(27., -t.size().y * 0.5), t, color);
        }
        response
    }
}

pub(crate) fn mode_button(ui: &mut Ui, mode: ViewMode, active: bool, caption: bool) -> bool {
    let label = match mode {
        ViewMode::Two => "双图选片",
        ViewMode::Four => "四图选片",
        ViewMode::BeforeAfter => "同图前后",
        _ => mode.name(),
    };
    let response = Icon::Mode(mode).button(ui, label, active, caption && mode.count() > 0);
    response.on_hover_text(label).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewer_icons_do_not_overlap_at_compact_and_wide_widths() {
        for view in [
            ViewMode::Two,
            ViewMode::Four,
            ViewMode::BeforeAfter,
            ViewMode::Single,
        ] {
            let ctx = Context::default();
            let dir = tempfile::tempdir().unwrap();
            let mut ws = Workspace::new(&ctx, dir.path().to_owned(), Mode::Independent, None);
            components::set_mode(&ctx, Appearance::Studio);
            ws.set_view(view);
            for width in [370., 500., 560., 618., 630., 740., 930., 1200.] {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 300.))),
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            ws.context_bar(ctx, ui);
                        });
                    let frame_number = ctx.cumulative_frame_nr();
                    let rect = |label: &str| {
                        ctx.data(|d| {
                            d.get_temp::<Rect>(egui::Id::new(("studio.icon", frame_number, label)))
                        })
                    };
                    if width < 580. {
                        assert!(rect("切换查看模式").is_some());
                        assert!(rect("查看选项与筛选").is_some());
                    } else if view.count() > 0 {
                        for label in ["双图选片", "四图选片", "同图前后"] {
                            assert!(rect(label).is_some(), "{label} missing");
                        }
                    }
                    let fit = rect("适合窗口").unwrap();
                    for name in [
                        "筛选与排序",
                        "更多",
                        "切换查看模式",
                        "查看选项与筛选",
                        "联动缩放",
                        "比较选项",
                        "锁定参考图",
                        "固定对比",
                    ] {
                        if let Some(other) = rect(name) {
                            assert!(
                                !other.intersects(fit),
                                "{view:?} {width} {name} {other:?} {fit:?}"
                            );
                        }
                    }
                    for name in ["放大", "缩小", "100% 原尺寸", "适合窗口"] {
                        let bounds = rect(name).unwrap();
                        assert!(
                            ctx.content_rect().contains_rect(bounds),
                            "{view:?} {width} {name} {bounds:?}"
                        );
                    }
                });
            }
        }
    }
}

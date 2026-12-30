//! Windows-only title bar. Native window commands perform all moves/resizes.
use eframe::egui::{
    self, Align2, Color32, Context, CursorIcon, FontId, Id, Order, Rect, ResizeDirection, Sense,
    StrokeKind, Ui, ViewportCommand, pos2, vec2,
};
const HEIGHT: f32 = 32.;
const BUTTON_WIDTH: f32 = 46.;
const NATIVE_TITLE: &str = "NefKon   /   影像工作区";
#[derive(Clone, Copy)]
enum Caption {
    Minimize,
    Maximize(bool),
    Close,
}
impl Caption {
    fn label(self) -> &'static str {
        match self {
            Self::Minimize => "最小化窗口",
            Self::Maximize(true) => "还原窗口",
            Self::Maximize(false) => "最大化窗口",
            Self::Close => "关闭窗口",
        }
    }
    fn command(self) -> ViewportCommand {
        match self {
            Self::Minimize => ViewportCommand::Minimized(true),
            Self::Maximize(max) => ViewportCommand::Maximized(!max),
            Self::Close => ViewportCommand::Close,
        }
    }
}
/// Root viewport only; never apply to secondary windows or macOS.
pub(super) fn viewport(builder: egui::ViewportBuilder) -> egui::ViewportBuilder {
    builder.with_decorations(false).with_resizable(true)
}
/// Interactive menu and status rectangles are measured by the same layout pass;
/// only the actual gap between them, with a guard margin, may move the window.
fn blank_caption_rect(bar: Rect, menu_right: f32, gap: Option<(f32, f32)>) -> Option<Rect> {
    let (left, right) = gap?;
    let left = (left + 4.).max(bar.left() + 4.);
    let right = (right - 4.).min(menu_right - 4.);
    (right - left >= 16.)
        .then(|| Rect::from_min_max(pos2(left, bar.top() + 5.), pos2(right, bar.bottom())))
}
fn draggable(ctx: &Context, ui: &mut Ui, rect: Rect, id: Id, maximized: bool) {
    let target = ui.interact(rect, id, Sense::click_and_drag());
    target.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "窗口拖动区域（双击最大化）")
    });
    if target.double_clicked() && super::components::first_action(ctx, id.with("maximize")) {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    } else if target.drag_started_by(egui::PointerButton::Primary)
        && super::components::first_action(ctx, id.with("drag"))
    {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
}
pub(super) fn round_window_once(ctx: &Context) {
    // Fullscreen removes the maximize/resize styles; clear the subclass too, so no
    // stale titlebar target survives a mode change.
    if ctx.input(|i| i.viewport().fullscreen.unwrap_or(false)) {
        let id = Id::new("native_snap_target");
        if ctx.data(|d| d.get_temp::<([i32; 4], bool)>(id)).is_some() {
            ctx.data_mut(|d| d.remove::<([i32; 4], bool)>(id));
            let _ = nefkon_desktop::configure_snap_target(NATIVE_TITLE, None);
        }
    }
    let id = Id::new("windows_native_corner_preference");
    let tries = ctx.data(|d| d.get_temp::<u8>(id)).unwrap_or(0);
    if tries >= 30 {
        return;
    }
    let outcome = nefkon_desktop::prefer_rounded_window("NefKon   /   影像工作区");
    if let Some(applied) = outcome {
        ctx.data_mut(|d| d.insert_temp(id, 30_u8));
        if let Some(path) = std::env::var_os("NEFKON_WINDOW_TRACE") {
            use std::io::Write;
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
            {
                let verified = nefkon_desktop::rounded_window_preference("NefKon   /   影像工作区");
                let _ = writeln!(
                    file,
                    "DWM round preference accepted={applied}, readback={verified:?}"
                );
            }
        }
    } else {
        ctx.data_mut(|d| d.insert_temp(id, tries + 1));
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
}
/// Allocate exactly the available client width. At extreme DPI/zoom the
/// menu yields space to keep all three window controls visible; never invert
/// the drag rectangle or draw/hit through the neighboring region.
fn caption_geometry(bar: Rect) -> (Rect, Rect, [Rect; 3]) {
    let width = bar.width().max(0.);
    let button_width = BUTTON_WIDTH.min(width / 3.);
    let drag_right = (bar.right() - 3. * button_width).max(bar.left());
    let available = (drag_right - bar.left()).max(0.);
    let menu_right = if available >= 178. {
        drag_right - 98.
    } else {
        bar.left() + (available * 0.65).min(80.)
    };
    let menu = Rect::from_min_max(
        pos2((bar.left() + 4.).min(menu_right), bar.top() + 2.),
        pos2(menu_right, bar.bottom() - 2.),
    );
    let drag = Rect::from_min_max(
        pos2(menu_right, bar.top() + 5.),
        pos2(drag_right, bar.bottom()),
    );
    let controls = std::array::from_fn(|i| {
        Rect::from_min_max(
            pos2(drag_right + i as f32 * button_width, bar.top()),
            pos2(
                if i == 2 {
                    bar.right()
                } else {
                    drag_right + (i + 1) as f32 * button_width
                },
                bar.bottom(),
            ),
        )
    });
    (menu, drag, controls)
}
/// Call immediately before the menu panel in the normal workspace, not in fullscreen.
pub(super) fn title_bar<R>(
    ctx: &Context,
    background: Color32,
    menu: impl FnOnce(&mut Ui) -> R,
) -> R {
    let (maximized, focused) = ctx.input(|i| (i.viewport().maximized.unwrap_or(false), i.focused));
    egui::TopBottomPanel::top("windows_client_titlebar")
        .exact_height(HEIGHT)
        .frame(egui::Frame::new().fill(background))
        .show(ctx, |ui| {
            let (bar, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
            let (menu_area, drag, controls) = caption_geometry(bar);
            let menu_right = menu_area.right();
            let drag_right = drag.right();
            ctx.data_mut(|d| {
                d.insert_temp(egui::Id::new("windows-caption-blank"), None::<(f32, f32)>)
            });
            let menu_result = ui
                .scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(menu_area)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    |ui| {
                        ui.set_clip_rect(menu_area.intersect(ui.clip_rect()));
                        menu(ui)
                    },
                )
                .inner;

            // Reserve a top resize grip only in the known empty caption segment.
            // Never place an invisible foreground Area across menu/caption buttons.
            ctx.data_mut(|d| d.insert_temp(Id::new("window_resize_top_gap"), drag));
            let gap = ctx
                .data(|d| d.get_temp::<Option<(f32, f32)>>(Id::new("windows-caption-blank")))
                .flatten();
            if let Some(path) = std::env::var_os("NEFKON_WINDOW_TRACE") {
                let desc = format!(
                    "bar={bar:?} gap={gap:?} drag={drag:?} free={:?} controls_start={drag_right}",
                    blank_caption_rect(bar, menu_right, gap)
                );
                let last = Id::new("window_trace_last_geometry");
                let changed = ctx.data_mut(|d| {
                    let changed = d.get_temp::<String>(last).as_ref() != Some(&desc);
                    if changed {
                        d.insert_temp(last, desc.clone());
                    }
                    changed
                });
                if changed {
                    use std::io::Write;
                    if let Ok(mut file) = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(path)
                    {
                        let _ = writeln!(file, "{desc}");
                    }
                }
            }
            if let Some(blank) = blank_caption_rect(bar, menu_right, gap) {
                draggable(
                    ctx,
                    ui,
                    blank,
                    Id::new("windows_caption_blank_drag"),
                    maximized,
                );
            }
            if drag.is_positive() {
                draggable(ctx, ui, drag, Id::new("windows_caption_drag"), maximized);
            }
            if drag.width() >= 84. {
                ui.painter().text(
                    drag.center(),
                    Align2::CENTER_CENTER,
                    "影像工作台",
                    FontId::proportional(12.5),
                    Color32::from_gray(if focused { 190 } else { 140 }),
                );
            }
            for (index, action) in [
                Caption::Minimize,
                Caption::Maximize(maximized),
                Caption::Close,
            ]
            .into_iter()
            .enumerate()
            {
                let rect = controls[index];
                let native_hover = if index == 1 {
                    native_snap_hover(ctx, rect, maximized)
                } else {
                    false
                };
                caption_button(ui, rect, index, action, focused, native_hover);
            }
            menu_result
        })
        .inner
}
fn native_snap_hover(ctx: &Context, rect: Rect, _maximized: bool) -> bool {
    // Experimental native hit-test opt-in until a Windows 11 shell hover and click
    // smoke test verifies it. Both modes retain ordinary maximize and Win+Z.
    if std::env::var_os("NEFKON_NATIVE_SNAP").is_none() {
        return false;
    }
    let ppp = ctx.pixels_per_point();
    let viewport = ctx.viewport_rect();
    // Top resize is in the reserved blank caption zone only; maximize owns
    // its full button, including the top edge.
    let top = rect.top();
    let target = [
        ((viewport.right() - rect.left()) * ppp).round() as i32,
        ((top - viewport.top()) * ppp).round() as i32,
        ((viewport.right() - rect.right()) * ppp).round() as i32,
        ((rect.bottom() - viewport.top()) * ppp).round() as i32,
    ];
    let id = Id::new("native_snap_target");
    let existing = ctx.data(|d| d.get_temp::<([i32; 4], bool)>(id));
    let installed = match existing {
        Some((last, status)) if last == target => status,
        _ => match nefkon_desktop::configure_snap_target(NATIVE_TITLE, Some(target)) {
            Some(status) => {
                ctx.data_mut(|d| d.insert_temp(id, (target, status)));
                status
            }
            None => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                false
            }
        },
    };
    installed && nefkon_desktop::snap_target_hovered(NATIVE_TITLE, target)
}
fn caption_button(
    ui: &mut Ui,
    rect: Rect,
    index: usize,
    action: Caption,
    focused: bool,
    native_hover: bool,
) {
    let response = ui.interact(
        rect,
        Id::new(("windows_caption_button", index)),
        Sense::click(),
    );
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, action.label()));
    let p = ui.painter().with_clip_rect(rect);
    let mut state = super::components::control_motion(ui, &response, false);
    // The opt-in Win11 Snap hit-test uses non-client mouse messages; blend its
    // hover signal into the same visual state without altering native routing.
    let native = super::motion::bounded_progress(
        ui.ctx(),
        Id::new(("native-caption-motion", ui.ctx().viewport_id())),
        response.id.with("native-hover"),
        native_hover,
        super::motion::Token::Hover,
    );
    state.hover = state.hover.max(native);
    if state.emphasis() > 0.001 {
        let (hover, press) = if matches!(action, Caption::Close) {
            (
                Color32::from_rgb(196, 43, 58),
                Color32::from_rgb(174, 29, 46),
            )
        } else {
            (Color32::from_gray(58), Color32::from_gray(75))
        };
        p.rect_filled(
            rect,
            0.,
            state.background(Color32::TRANSPARENT, hover, press),
        );
    }
    state.focus_ring(ui, rect.shrink(2.), 2., super::studio::ORANGE);
    let c = rect.center();
    let color = super::motion::color(
        Color32::from_gray(if focused { 216 } else { 153 }),
        Color32::WHITE,
        state.emphasis(),
    );
    let stroke = (1.05, color);
    match action {
        Caption::Minimize => {
            p.line_segment([c - vec2(5., 0.), c + vec2(5., 0.)], stroke);
        }
        Caption::Maximize(false) => {
            p.rect_stroke(
                Rect::from_center_size(c, vec2(10., 10.)),
                0.,
                stroke,
                StrokeKind::Middle,
            );
        }
        Caption::Maximize(true) => {
            let rear = c + vec2(2., -2.);
            let front = c + vec2(-1.5, 1.5);
            p.line_segment([rear + vec2(-4., -4.), rear + vec2(4., -4.)], stroke);
            p.line_segment([rear + vec2(4., -4.), rear + vec2(4., 4.)], stroke);
            p.rect_stroke(
                Rect::from_center_size(front, vec2(8., 8.)),
                0.,
                stroke,
                StrokeKind::Middle,
            );
        }
        Caption::Close => {
            p.line_segment([c - vec2(5., 5.), c + vec2(5., 5.)], stroke);
            p.line_segment([c - vec2(-5., 5.), c + vec2(-5., 5.)], stroke);
        }
    }
    if response.clicked() && super::components::first_action(ui.ctx(), response.id) {
        ui.ctx().send_viewport_cmd(action.command());
    }
    super::components::animated_tip(response, action.label());
}
#[cfg(test)]
fn resize_regions(rect: Rect, edge: f32) -> [(Rect, ResizeDirection, CursorIcon); 8] {
    // Disjoint strips; corner grips own diagonal directions.
    let (x, y) = (rect.x_range(), rect.y_range());
    let (l, r, t, b) = (x.min + edge, x.max - edge, y.min + edge, y.max - edge);
    let area = |left, top, right, bottom| Rect::from_min_max(pos2(left, top), pos2(right, bottom));
    [
        (
            area(x.min, y.min, l, t),
            ResizeDirection::NorthWest,
            CursorIcon::ResizeNwSe,
        ),
        (
            area(l, y.min, r, t),
            ResizeDirection::North,
            CursorIcon::ResizeVertical,
        ),
        (
            area(r, y.min, x.max, t),
            ResizeDirection::NorthEast,
            CursorIcon::ResizeNeSw,
        ),
        (
            area(x.min, t, l, b),
            ResizeDirection::West,
            CursorIcon::ResizeHorizontal,
        ),
        (
            area(r, t, x.max, b),
            ResizeDirection::East,
            CursorIcon::ResizeHorizontal,
        ),
        (
            area(x.min, b, l, y.max),
            ResizeDirection::SouthWest,
            CursorIcon::ResizeNeSw,
        ),
        (
            area(l, b, r, y.max),
            ResizeDirection::South,
            CursorIcon::ResizeVertical,
        ),
        (
            area(r, b, x.max, y.max),
            ResizeDirection::SouthEast,
            CursorIcon::ResizeNwSe,
        ),
    ]
}
fn safe_resize_regions(
    rect: Rect,
    edge: f32,
    side: f32,
    top_gap: Option<Rect>,
) -> Vec<(Rect, ResizeDirection, CursorIcon)> {
    let mut regions = Vec::with_capacity(8);
    let (l, t, r, b) = (rect.left(), rect.top(), rect.right(), rect.bottom());
    let title_bottom = (t + HEIGHT).min(b);
    let area = |x0, y0, x1, y1, d, c| (Rect::from_min_max(pos2(x0, y0), pos2(x1, y1)), d, c);
    // Only a 2 physical px outer strip along the side and bottom. A wide
    // 6pt foreground overlay used to steal scrollbar/filmstrip input.
    regions.push(area(
        l,
        title_bottom,
        l + side,
        b - edge,
        ResizeDirection::West,
        CursorIcon::ResizeHorizontal,
    ));
    regions.push(area(
        r - side,
        title_bottom,
        r,
        b - edge,
        ResizeDirection::East,
        CursorIcon::ResizeHorizontal,
    ));
    regions.push(area(
        l,
        b - edge,
        l + edge,
        b,
        ResizeDirection::SouthWest,
        CursorIcon::ResizeNeSw,
    ));
    regions.push(area(
        r - edge,
        b - edge,
        r,
        b,
        ResizeDirection::SouthEast,
        CursorIcon::ResizeNwSe,
    ));
    regions.push(area(
        l + edge,
        b - side,
        r - edge,
        b,
        ResizeDirection::South,
        CursorIcon::ResizeVertical,
    ));
    if let Some(gap) = top_gap {
        regions.push(area(
            gap.left().max(l),
            t,
            gap.right().min(r),
            (t + edge).min(gap.top()),
            ResizeDirection::North,
            CursorIcon::ResizeVertical,
        ));
    }
    regions
}
/// Call once per normal frame after document panel, before dialogs.
/// OS owns resize tracking, constrained to work area when maximized; avoid
/// invisible grips over content and scale widths with OS DPI, not app zoom.
pub(super) fn resize_edges(ctx: &Context) {
    // Context::input holds an exclusive lock; never call Context readers inside it.
    let ppp = ctx.pixels_per_point();
    let (maximized, fullscreen, native_ppp) = ctx.input(|i| {
        let v = i.viewport();
        (
            v.maximized.unwrap_or(false),
            v.fullscreen.unwrap_or(false),
            v.native_pixels_per_point.unwrap_or(ppp),
        )
    });
    if maximized || fullscreen {
        return;
    }
    let rect = ctx.viewport_rect();
    let edge = (6. * native_ppp / ppp)
        .clamp(3., 10.)
        .min(rect.width().min(rect.height()) / 4.);
    let side = (2. / ppp).max(0.4).min(edge);
    let top_gap = ctx.data(|d| d.get_temp::<Rect>(Id::new("window_resize_top_gap")));
    for (index, (region, direction, cursor)) in safe_resize_regions(rect, edge, side, top_gap)
        .into_iter()
        .enumerate()
    {
        if !region.is_positive() {
            continue;
        }
        egui::Area::new(Id::new(("windows_resize", index)))
            .fixed_pos(region.min)
            .default_size(region.size())
            .movable(false)
            .constrain(false)
            .order(Order::Foreground)
            .show(ctx, |ui| {
                let (_, response) = ui.allocate_exact_size(region.size(), Sense::drag());
                if response.hovered() || response.dragged() {
                    ctx.set_cursor_icon(cursor);
                }
                if response.drag_started_by(egui::PointerButton::Primary)
                    && super::components::first_action(ctx, response.id)
                {
                    ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
                }
            });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn narrow_caption_geometry_has_no_overlap_or_reversed_rectangles() {
        for width in [40., 100., 138., 160., 200., 260., 320., 920., 1440.] {
            let bar = Rect::from_min_size(pos2(3., 2.), vec2(width, HEIGHT));
            let (menu, drag, controls) = caption_geometry(bar);
            assert!(
                menu.width() >= 0.
                    && drag.width() >= 0.
                    && bar.contains_rect(menu)
                    && bar.contains_rect(drag)
            );
            assert!(menu.right() <= drag.left());
            assert!(drag.right() <= controls[0].left());
            for (i, button) in controls.iter().enumerate() {
                assert!(button.is_positive() && bar.contains_rect(*button));
                for other in controls.iter().skip(i + 1) {
                    assert!(!button.intersect(*other).is_positive());
                }
            }
            assert_eq!(controls[2].right(), bar.right());
        }
    }
    #[test]
    fn caption_gap_does_not_cover_menu_status_or_resize_edge() {
        let bar = Rect::from_min_size(pos2(0., 0.), vec2(1280., 32.));
        let blank = blank_caption_rect(bar, 1044., Some((470., 862.))).unwrap();
        assert_eq!(blank.min, pos2(474., 5.));
        assert_eq!(blank.max, pos2(858., 32.));
        assert!(blank_caption_rect(bar, 1044., Some((930., 940.))).is_none());
        assert!(blank_caption_rect(bar, 1044., Some((1060., 1200.))).is_none());
    }
    #[test]
    fn resize_grips_only_cover_window_perimeter() {
        let rect = Rect::from_min_size(pos2(0., 0.), vec2(920., 620.));
        let edge = 6.;
        let regions = resize_regions(rect, edge);
        for (i, (grip, _, _)) in regions.iter().enumerate() {
            assert!(
                grip.is_positive() && rect.contains_rect(*grip) && !grip.contains(rect.center())
            );
            for (other, _, _) in regions.iter().skip(i + 1) {
                assert!(!other.intersect(*grip).is_positive());
            }
        }
        let actual: f32 = regions.iter().map(|(r, _, _)| r.area()).sum();
        assert!((actual - (rect.area() - rect.shrink(edge).area())).abs() < 0.01);
    }
    #[test]
    fn custom_caption_and_grips_render_a_frame_without_nested_context_lock() {
        let ctx = Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            title_bar(ctx, Color32::BLACK, |_| ());
            resize_edges(ctx);
        });
    }
    #[test]
    fn resize_grips_leave_caption_menu_buttons_and_scrollbar_target_free() {
        let rect = Rect::from_min_size(pos2(0., 0.), vec2(1200., 800.));
        let gap = Rect::from_min_max(pos2(900., 5.), pos2(1062., 32.));
        let regions = safe_resize_regions(rect, 6., 1., Some(gap));
        for (r, _, _) in regions {
            assert!(!r.contains(pos2(1199.5, 1.)));
            assert!(!r.contains(pos2(30., 2.)));
            assert!(!r.contains(pos2(1195., 400.)));
            assert!(!r.contains(pos2(950., 16.)));
        }
        assert!(
            safe_resize_regions(rect, 6., 1., Some(gap))
                .iter()
                .any(|(r, _, _)| r.contains(pos2(950., 1.)))
        );
    }
    #[test]
    fn caption_routes_to_native_commands() {
        assert_eq!(
            Caption::Minimize.command(),
            ViewportCommand::Minimized(true)
        );
        assert_eq!(
            Caption::Maximize(false).command(),
            ViewportCommand::Maximized(true)
        );
        assert_eq!(
            Caption::Maximize(true).command(),
            ViewportCommand::Maximized(false)
        );
        assert_eq!(Caption::Close.command(), ViewportCommand::Close);
    }
}

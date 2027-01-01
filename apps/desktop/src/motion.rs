//! Shared, finite UI motion. Animation states are visual only; never defer
//! application state, I/O, image delivery, or edits until a transition completes.
use eframe::egui::{self, Color32, Context, Id, Style};
use std::{sync::OnceLock, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Token {
    Hover,
    Selection,
    Disclosure,
    Popup,
    Page,
    Image,
}
impl Token {
    pub(super) const fn seconds(self) -> f32 {
        match self {
            Self::Hover => 0.09,
            Self::Selection => 0.12,
            Self::Disclosure => 0.17,
            Self::Popup => 0.14,
            Self::Page => 0.18,
            Self::Image => 0.20,
        }
    }
    fn ease(self, t: f32) -> f32 {
        let t = t.clamp(0., 1.);
        match self {
            Self::Hover | Self::Popup | Self::Image => 1. - (1. - t).powi(3),
            _ => t * t * (3. - 2. * t),
        }
    }
}

// The UI can publish a host/OS accessibility setting here. No default lock;
// an unset preference retains normal motion. Environment override is an
// accessibility/test escape hatch that does not require an application restart
// except when changing the environment itself.
fn reduced_key() -> Id {
    Id::new("nefkon.reduced_motion")
}
fn env_reduced() -> bool {
    static REDUCED: OnceLock<bool> = OnceLock::new();
    *REDUCED.get_or_init(|| {
        std::env::var("NEFKON_REDUCED_MOTION")
            .ok()
            .is_some_and(|value| {
                matches!(
                    value.to_ascii_lowercase().as_str(),
                    "1" | "true" | "yes" | "on"
                )
            })
    })
}
fn os_reduced_key() -> Id {
    Id::new("nefkon.os_reduced_motion")
}
pub(super) fn user_reduced_motion(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(reduced_key()))
        .unwrap_or(false)
}
pub(super) fn system_reduced_motion(ctx: &Context) -> bool {
    env_reduced()
        || ctx
            .data(|d| d.get_temp::<bool>(os_reduced_key()))
            .unwrap_or(false)
}
pub(super) fn reduced_motion(ctx: &Context) -> bool {
    system_reduced_motion(ctx) || user_reduced_motion(ctx) || ctx.style().animation_time <= 0.
}
fn sync_style(ctx: &Context) {
    let duration = if system_reduced_motion(ctx) || user_reduced_motion(ctx) {
        0.
    } else {
        Token::Disclosure.seconds()
    };
    if ctx.style().animation_time != duration {
        ctx.style_mut(|style| style.animation_time = duration);
    }
}
#[cfg(any(test, target_os = "windows", target_os = "macos"))]
fn set_system_reduced_motion(ctx: &Context, reduced: bool) {
    ctx.data_mut(|d| d.insert_temp(os_reduced_key(), reduced));
    sync_style(ctx);
}
/// Windows and macOS expose the accessibility preference as a system setting.
/// Refresh only on naturally scheduled frames, at most every two seconds:
/// no idle timer and no polling inside individual widgets.
#[cfg(any(target_os = "windows", target_os = "macos"))]
pub(super) fn sync_os_setting(ctx: &Context) {
    let now = ctx.input(|i| i.time);
    let key = Id::new("nefkon.os_reduced_motion_checked");
    let checked = ctx.data(|d| d.get_temp::<f64>(key));
    if checked.is_some_and(|t| now >= t && now - t < 2.) {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(key, now));
    if let Some(enabled) = nefkon_desktop::client_area_animations_enabled() {
        set_system_reduced_motion(ctx, !enabled);
    }
}
/// Use for the app's accessibility preference or a platform reduced-motion
/// signal. Sync built-in egui disclosure animations as well as these tweens.
pub(super) fn set_reduced_motion(ctx: &Context, reduced: bool) {
    let old = ctx.data(|d| d.get_temp::<bool>(reduced_key()));
    if old == Some(reduced) {
        sync_style(ctx);
        return;
    }
    ctx.data_mut(|d| d.insert_temp(reduced_key(), reduced));
    sync_style(ctx);
}
/// Initialize the application's global egui style. Existing CollapsingState
/// uses this timing and requests repaint only while partially open.
pub(super) fn configure_style(style: &mut Style) {
    style.animation_time = if env_reduced() {
        0.
    } else {
        Token::Disclosure.seconds()
    };
}

#[derive(Clone, Copy, Debug)]
struct Tween {
    from: f32,
    to: f32,
    start: f64,
    duration: f64,
    token: Token,
}
#[derive(Clone, Copy, Debug)]
struct Sample {
    value: f32,
    remaining: f64,
}
impl Tween {
    fn settled(value: f32, now: f64, token: Token) -> Self {
        Self {
            from: value,
            to: value,
            start: now,
            duration: 0.,
            token,
        }
    }
    fn animate(from: f32, to: f32, now: f64, token: Token) -> Self {
        Self {
            from,
            to,
            start: now,
            duration: f64::from(token.seconds()),
            token,
        }
    }
    fn sample(self, now: f64) -> Sample {
        let elapsed = (now - self.start).max(0.);
        if self.from == self.to || self.duration <= 0. || elapsed >= self.duration {
            return Sample {
                value: self.to,
                remaining: 0.,
            };
        }
        let t = (elapsed / self.duration) as f32;
        let amount = self.token.ease(t);
        Sample {
            value: egui::lerp(self.from..=self.to, amount),
            remaining: (self.duration - elapsed).max(0.),
        }
    }
    /// Retarget from the currently visible value, never from a stale endpoint.
    fn retarget(self, target: f32, now: f64, token: Token, reduced: bool) -> Self {
        if reduced {
            return Self::settled(target, now, token);
        }
        if self.to == target {
            return self;
        }
        Self::animate(self.sample(now).value, target, now, token)
    }
}
fn schedule(ctx: &Context, sample: Sample) {
    // Never request repaint from inside data/input/style locks. At rest, do not
    // request another frame. Maximum frame rate 60-ish, never busy-loop.
    if sample.remaining > 0. {
        ctx.request_repaint_after(Duration::from_secs_f64(
            sample.remaining.clamp(0.001, 1. / 60.),
        ));
    }
}
/// Animate scalar visual states. First observation snaps; subsequent changes
/// interpolate smoothly from the displayed value. Keys must identify widgets.
pub(super) fn value(ctx: &Context, id: Id, target: f32, token: Token) -> f32 {
    let target = if target.is_finite() { target } else { 0. };
    let now = ctx.input(|i| i.time);
    let reduced = reduced_motion(ctx);
    let key = id.with("nefkon_motion_tween");
    let sample = ctx.data_mut(|d| {
        let tween = d
            .get_temp::<Tween>(key)
            .unwrap_or(Tween::settled(target, now, token));
        let next = tween.retarget(target, now, token, reduced);
        let sample = next.sample(now);
        d.insert_temp(
            key,
            if sample.remaining == 0. {
                Tween::settled(target, now, token)
            } else {
                next
            },
        );
        sample
    });
    schedule(ctx, sample);
    sample.value
}
/// Popup entry is tracked by its own stable UI id. A closed frame separates
/// openings; the popup remains interactive during the finite reveal.
pub(super) fn popup_entry(ui: &mut egui::Ui) {
    let ctx = ui.ctx();
    let frame = ctx.cumulative_frame_nr();
    let slot = ui.id().with("popup_entry");
    let generation = ctx.data_mut(|d| {
        let (prior, mut generation) = d.get_temp::<(u64, u64)>(slot).unwrap_or((frame, frame));
        if frame > prior.saturating_add(1) {
            generation = frame;
        }
        d.insert_temp(slot, (frame, generation));
        generation
    });
    let amount = reveal(ctx, slot, Id::new(generation), Token::Popup);
    ui.multiply_opacity(0.68 + 0.32 * amount);
}
pub(super) fn progress(ctx: &Context, id: Id, active: bool, token: Token) -> f32 {
    value(ctx, id, if active { 1. } else { 0. }, token)
}
/// Retained visual state for virtualized rows/items. Only one egui slot per
/// namespace; never allocate an unbounded number of permanent item IDs.
#[derive(Clone, Default)]
struct VisibleMotion {
    frame: u64,
    entries: std::collections::HashMap<Id, (u64, Tween)>,
}
pub(super) fn bounded_progress(
    ctx: &Context,
    namespace: Id,
    key: Id,
    active: bool,
    token: Token,
) -> f32 {
    let now = ctx.input(|i| i.time);
    let frame = ctx.cumulative_frame_nr();
    let reduced = reduced_motion(ctx);
    let target = if active { 1. } else { 0. };
    let slot = namespace.with("bounded-motion");
    let sample = ctx.data_mut(|data| {
        let cache = data.get_temp_mut_or_default::<VisibleMotion>(slot);
        if cache.frame != frame {
            cache.frame = frame;
            cache
                .entries
                .retain(|_, (last, _)| frame.saturating_sub(*last) <= 2);
        }
        if cache.entries.len() >= 512 && !cache.entries.contains_key(&key) {
            // If an unusually dense display exceeds the capacity, current unseen
            // states snap rather than causing eviction churn or repaint storms.
            return Sample {
                value: target,
                remaining: 0.,
            };
        }
        let previous = cache
            .entries
            .get(&key)
            .map(|(_, t)| *t)
            .unwrap_or(Tween::settled(target, now, token));
        let next = previous.retarget(target, now, token, reduced);
        let sample = next.sample(now);
        cache.entries.insert(key, (frame, next));
        sample
    });
    schedule(ctx, sample);
    sample.value
}

/// Keep a native egui Window registered through its closing fade. Call every
/// frame, pass the original `open` flag to Window::open, and disable business
/// interactions when the original flag was false. Never delay business state.
pub(super) fn window_retained(ctx: &Context, id: Id, open: bool) -> bool {
    let retained = progress(ctx, id.with("window-retention"), open, Token::Disclosure);
    open || retained > 0.001
}
#[derive(Clone, Copy, Debug)]
struct Reveal {
    key: Id,
    tween: Tween,
}
/// Finite entry transition whenever the content identity changes. Keep the
/// slot ID stable and pass the new page/photo/preview identity separately:
/// memory remains bounded to one reveal state per visual region.
pub(super) fn reveal(ctx: &Context, slot: Id, content: Id, token: Token) -> f32 {
    let now = ctx.input(|i| i.time);
    let reduced = reduced_motion(ctx);
    let key = slot.with("nefkon_motion_reveal");
    let sample = ctx.data_mut(|d| {
        let prior = d.get_temp::<Reveal>(key);
        let next = match prior {
            Some(previous) if previous.key == content && !reduced => previous.tween,
            _ if reduced => Tween::settled(1., now, token),
            _ => Tween::animate(0., 1., now, token),
        };
        let sample = next.sample(now);
        d.insert_temp(
            key,
            Reveal {
                key: content,
                tween: if sample.remaining == 0. {
                    Tween::settled(1., now, token)
                } else {
                    next
                },
            },
        );
        sample
    });
    schedule(ctx, sample);
    sample.value
}
#[derive(Clone, Copy)]
struct RectMotion {
    from: egui::Rect,
    to: egui::Rect,
    started: f64,
    active: bool,
}
impl RectMotion {
    fn sample(self, now: f64) -> (egui::Rect, f64) {
        let duration = f64::from(Token::Selection.seconds());
        let elapsed = (now - self.started).max(0.);
        if !self.active || elapsed >= duration {
            return (self.to, 0.);
        }
        let t = Token::Selection.ease((elapsed / duration) as f32);
        (
            egui::Rect::from_min_max(
                self.from.min.lerp(self.to.min, t),
                self.from.max.lerp(self.to.max, t),
            ),
            duration - elapsed,
        )
    }
}
/// Optical click/fit interpolation preserves the anchor (both edges interpolate
/// with the same progress). Pointer-wheel and direct drag always snap: the input
/// is authoritative, never delayed by a visual transition.
pub(super) fn viewer_rect(
    ctx: &Context,
    slot: Id,
    target: egui::Rect,
    animate: bool,
    direct: bool,
) -> egui::Rect {
    let now = ctx.input(|i| i.time);
    let reduced = reduced_motion(ctx);
    let (result, remaining) = ctx.data_mut(|d| {
        let old = d.get_temp::<RectMotion>(slot).unwrap_or(RectMotion {
            from: target,
            to: target,
            started: now,
            active: false,
        });
        let mut next = old;
        if direct || reduced {
            next = RectMotion {
                from: target,
                to: target,
                started: now,
                active: false,
            };
        } else if target != old.to {
            next = RectMotion {
                from: old.sample(now).0,
                to: target,
                started: now,
                active: animate,
            };
        }
        let (result, remaining) = next.sample(now);
        if remaining == 0. {
            next.active = false;
        }
        d.insert_temp(slot, next);
        (result, remaining)
    });
    if remaining > 0. {
        ctx.request_repaint_after(Duration::from_secs_f64(remaining.clamp(0.001, 1. / 60.)));
    }
    result
}
/// Keep a transitioning panel at its normal content width, translating it out
/// of view and clipping the visible portion. The canvas allocation follows the
/// animated width, but controls never reflow into a succession of narrow panels.
fn slide_body_rect(visible: egui::Rect, width: f32, right: bool) -> egui::Rect {
    let left = if right {
        visible.left()
    } else {
        visible.right() - width
    };
    egui::Rect::from_min_size(
        egui::pos2(left, visible.top()),
        egui::vec2(width, visible.height()),
    )
}
#[allow(
    clippy::too_many_arguments,
    reason = "panel geometry and one closure form one cohesive interaction contract"
)]
pub(super) fn slide_side<R>(
    ctx: &Context,
    key: Id,
    right: bool,
    open: bool,
    panel: egui::SidePanel,
    frame: egui::Frame,
    fallback_width: f32,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<egui::InnerResponse<R>> {
    let amount = progress(ctx, key.with("slide"), open, Token::Disclosure);
    let label = if key == Id::new("film-side-motion") {
        Some("film-side")
    } else if key == Id::new("film-bottom-motion") {
        Some("film-bottom")
    } else if key == Id::new("develop-film-motion") {
        Some("develop-film")
    } else {
        None
    };
    if let Some(label) = label {
        probe(ctx, label, amount);
    }
    if amount <= 0.001 {
        return None;
    }
    let size_key = key.with("last-open-width");
    if amount >= 0.999 && open {
        let result = panel.frame(frame).show(ctx, contents);
        let width = result.response.rect.width();
        ctx.data_mut(|d| d.insert_temp(size_key, width));
        return Some(result);
    }
    let width = ctx
        .data(|d| d.get_temp::<f32>(size_key))
        .unwrap_or(fallback_width)
        .max(1.);
    let moving = if right {
        egui::SidePanel::right(key.with("moving"))
    } else {
        egui::SidePanel::left(key.with("moving"))
    };
    moving
        .resizable(false)
        .exact_width((width * amount).max(1.))
        .frame(frame)
        .show(ctx, |ui| {
            let visible = ui.max_rect().intersect(ui.clip_rect());
            let width =
                (width - f32::from(frame.inner_margin.left) - f32::from(frame.inner_margin.right))
                    .max(1.);
            let body = slide_body_rect(visible, width, right);
            // new_child deliberately doesn't allocate its full size back to the
            // shrinking panel or push any other layout element.
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("slide-content")
                    .max_rect(body)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            child.set_clip_rect(visible);
            child.disable();
            child.multiply_opacity(0.75 + 0.25 * amount);
            contents(&mut child);
        });
    None
}
/// Command bar collapses by translating its normal-height contents above the
/// clipping edge, not by replacing them with a blank block.
#[allow(
    clippy::too_many_arguments,
    reason = "panel geometry and one closure form one cohesive interaction contract"
)]
fn slide_horizontal<R>(
    ctx: &Context,
    key: Id,
    open: bool,
    bottom: bool,
    panel: egui::TopBottomPanel,
    frame: egui::Frame,
    fallback: f32,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<egui::InnerResponse<R>> {
    let amount = progress(ctx, key.with("slide"), open, Token::Disclosure);
    let label = if key == Id::new("film-side-motion") {
        Some("film-side")
    } else if key == Id::new("film-bottom-motion") {
        Some("film-bottom")
    } else if key == Id::new("develop-film-motion") {
        Some("develop-film")
    } else {
        None
    };
    if let Some(label) = label {
        probe(ctx, label, amount);
    }
    if amount <= 0.001 {
        return None;
    }
    let height_key = key.with("last-open-height");
    if amount >= 0.999 && open {
        let response = panel.frame(frame).show(ctx, contents);
        ctx.data_mut(|d| d.insert_temp(height_key, response.response.rect.height()));
        return Some(response);
    }
    let height = ctx
        .data(|d| d.get_temp::<f32>(height_key))
        .unwrap_or(fallback)
        .max(1.);
    let moving = if bottom {
        egui::TopBottomPanel::bottom(key.with("moving"))
    } else {
        egui::TopBottomPanel::top(key.with("moving"))
    };
    moving
        .exact_height((height * amount).max(1.))
        .frame(frame)
        .show(ctx, |ui| {
            let visible = ui.max_rect().intersect(ui.clip_rect());
            let h =
                (height - f32::from(frame.inner_margin.top) - f32::from(frame.inner_margin.bottom))
                    .max(1.);
            let rect = egui::Rect::from_min_size(
                egui::pos2(
                    visible.left(),
                    if bottom {
                        visible.top()
                    } else {
                        visible.bottom() - h
                    },
                ),
                egui::vec2(visible.width(), h),
            );
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("slide-top-content")
                    .max_rect(rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            child.set_clip_rect(visible);
            child.disable();
            child.multiply_opacity(0.75 + 0.25 * amount);
            contents(&mut child);
        });
    None
}
pub(super) fn slide_top<R>(
    ctx: &Context,
    key: Id,
    open: bool,
    panel: egui::TopBottomPanel,
    frame: egui::Frame,
    fallback: f32,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<egui::InnerResponse<R>> {
    slide_horizontal(ctx, key, open, false, panel, frame, fallback, contents)
}
pub(super) fn slide_bottom<R>(
    ctx: &Context,
    key: Id,
    open: bool,
    panel: egui::TopBottomPanel,
    frame: egui::Frame,
    fallback: f32,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<egui::InnerResponse<R>> {
    slide_horizontal(ctx, key, open, true, panel, frame, fallback, contents)
}
// Explicit diagnostic only, for background UIA evidence. It does not run during
// normal usage, impose animation timing, capture the desktop, or write photos.
#[derive(Clone)]
struct MotionCapture(std::path::PathBuf);
#[derive(Clone, Copy, Default)]
struct Probe {
    previous: Option<f32>,
    active: bool,
    middle: bool,
    serial: u8,
    direction: bool,
}
fn capture_config() -> Option<&'static (std::path::PathBuf, String)> {
    static CONFIG: OnceLock<Option<(std::path::PathBuf, String)>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let path = std::path::PathBuf::from(std::env::var_os("NEFKON_MOTION_CAPTURE_DIR")?);
            let label = std::env::var("NEFKON_MOTION_CAPTURE_LABEL").ok()?;
            path.is_dir().then_some((path, label))
        })
        .as_ref()
}
pub(super) fn probe(ctx: &Context, label: &str, amount: f32) {
    let Some((root, wanted)) = capture_config() else {
        return;
    };
    if wanted != label {
        return;
    }
    let id = Id::new(("motion-evidence", label));
    let frame = ctx.cumulative_frame_nr();
    let capture = ctx.data_mut(|d| {
        let p = d.get_temp_mut_or_default::<Probe>(id);
        let previous = p.previous.replace(amount)?;
        if p.serial >= 12 {
            return None;
        }
        let moved = (amount - previous).abs() > 0.0001;
        let interior = amount > 0.001 && amount < 0.999;
        let direction = amount > previous;
        let starting = moved && (!p.active || direction != p.direction) && interior;
        let stage = if starting {
            p.active = true;
            p.middle = false;
            p.direction = direction;
            "entry"
        } else if p.active && interior && !p.middle && amount > 0.20 && amount < 0.80 {
            p.middle = true;
            "middle"
        } else if p.active && !interior {
            p.active = false;
            "settled"
        } else {
            return None;
        };
        p.serial += 1;
        Some((stage, p.serial))
    });
    if let Some((stage, serial)) = capture {
        let path = root.join(format!(
            "{label}-{serial:02}-{stage}-f{frame}-{amount:.3}.png"
        ));
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::new(
            MotionCapture(path),
        )));
    }
}
pub(super) fn receive_probes(ctx: &Context) {
    if capture_config().is_none() {
        return;
    }
    let captures = ctx.input(|i| {
        i.events
            .iter()
            .filter_map(|event| {
                if let egui::Event::Screenshot {
                    user_data, image, ..
                } = event
                {
                    user_data
                        .data
                        .as_ref()
                        .and_then(|data| data.downcast_ref::<MotionCapture>())
                        .map(|tag| (tag.0.clone(), image.clone()))
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    });
    for (path, img) in captures {
        // Encoding must not steal animation-frame time. At most 12 screenshots
        // per requested region/process; the test waits for files before closing.
        std::thread::spawn(move || {
            use image::ImageEncoder;
            let temp = path.with_extension("png.part");
            if let Ok(file) = std::fs::File::create_new(&temp) {
                let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
                if image::codecs::png::PngEncoder::new(file)
                    .write_image(
                        &bytes,
                        img.size[0] as u32,
                        img.size[1] as u32,
                        image::ExtendedColorType::Rgba8,
                    )
                    .is_ok()
                {
                    let _ = std::fs::rename(&temp, &path);
                }
            }
        });
    }
}
/// Visual color interpolation only. Endpoint RGBA is unchanged and the blend
/// preserves normal hit boxes, keyboard focus, and accessibility semantics.
pub(super) fn color(from: Color32, to: Color32, t: f32) -> Color32 {
    let t = if t.is_finite() { t.clamp(0., 1.) } else { 1. };
    if t <= 0. {
        return from;
    }
    if t >= 1. {
        return to;
    }
    let a = from.to_array();
    let b = to.to_array();
    let out = std::array::from_fn::<_, 4, _>(|i| {
        egui::lerp(f32::from(a[i])..=f32::from(b[i]), t).round() as u8
    });
    Color32::from_rgba_premultiplied(out[0], out[1], out[2], out[3])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn system_motion_preference_cannot_be_overridden_by_app_toggle() {
        let ctx = Context::default();
        if env_reduced() {
            return;
        }
        set_system_reduced_motion(&ctx, true);
        assert!(reduced_motion(&ctx));
        assert_eq!(ctx.style().animation_time, 0.);
        set_reduced_motion(&ctx, true);
        set_reduced_motion(&ctx, false);
        assert!(reduced_motion(&ctx));
        assert_eq!(ctx.style().animation_time, 0.);
        set_system_reduced_motion(&ctx, false);
        assert!(!reduced_motion(&ctx));
        assert_eq!(ctx.style().animation_time, Token::Disclosure.seconds());
        set_reduced_motion(&ctx, true);
        set_system_reduced_motion(&ctx, false);
        assert!(reduced_motion(&ctx));
    }
    #[test]
    fn panel_transition_renders_content_in_intermediate_egui_frames() {
        let ctx = Context::default();
        let mut widths = Vec::new();
        for (n, (time, open)) in [
            (0., true),
            (0.02, false),
            (0.07, false),
            (0.12, false),
            (0.22, false),
        ]
        .into_iter()
        .enumerate()
        {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900., 600.),
                    )),
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    slide_side(
                        ctx,
                        Id::new("actual-panel-test"),
                        true,
                        open,
                        egui::SidePanel::right("panel-probe").exact_width(240.),
                        egui::Frame::NONE,
                        240.,
                        |ui| {
                            widths.push((n, ui.max_rect().width(), ui.clip_rect().width()));
                            ui.label("Retained inspector controls");
                        },
                    );
                },
            );
        }
        assert!(
            widths
                .iter()
                .any(|(n, w, clip)| *n >= 2 && *n <= 3 && *w > 230. && *clip < 230.),
            "{widths:?}"
        );
        assert!(widths.iter().all(|(n, _, _)| *n < 4), "{widths:?}");
    }
    #[test]
    fn panel_slide_preserves_normal_width_and_clips_outside_the_screen() {
        let visible = egui::Rect::from_min_size(egui::pos2(100., 50.), egui::vec2(60., 600.));
        let left = slide_body_rect(visible, 240., false);
        let right = slide_body_rect(visible, 240., true);
        assert_eq!(left.width(), 240.);
        assert_eq!(right.width(), 240.);
        assert_eq!(left.right(), visible.right());
        assert_eq!(right.left(), visible.left());
        assert_eq!(left.intersect(visible), visible);
        assert_eq!(right.intersect(visible), visible);
    }
    #[test]
    fn click_zoom_animation_keeps_the_subject_under_pointer() {
        let from = egui::Rect::from_min_size(egui::pos2(10., 20.), egui::vec2(400., 300.));
        let anchor = egui::vec2(0.3, 0.65);
        let point = from.min + from.size() * anchor;
        let size = from.size() * 3.;
        let to = egui::Rect::from_min_size(point - size * anchor, size);
        let animation = RectMotion {
            from,
            to,
            started: 0.,
            active: true,
        };
        for t in [0., 0.03, 0.06, 0.09, 0.12, 0.2] {
            let (rect, _) = animation.sample(t);
            assert!((rect.min + rect.size() * anchor - point).length() < 0.001);
        }
        assert_eq!(animation.sample(0.2).1, 0.);
    }
    #[test]
    fn interrupted_motion_has_no_jump_or_overshoot() {
        let first = Tween::animate(0., 1., 0., Token::Disclosure);
        let midway = first.sample(0.06).value;
        assert!(midway > 0. && midway < 1.);
        let changed = first.retarget(0., 0.06, Token::Disclosure, false);
        assert_eq!(changed.sample(0.06).value, midway);
        assert!(changed.sample(0.12).value < midway);
        assert_eq!(changed.sample(0.5).value, 0.);
        assert_eq!(changed.sample(0.5).remaining, 0.);
    }
    #[test]
    fn reduced_motion_finishes_immediately() {
        let t = Tween::animate(0., 1., 0., Token::Page).retarget(1., 0.01, Token::Page, true);
        assert_eq!(t.sample(0.01).value, 1.);
        assert_eq!(t.sample(0.01).remaining, 0.);
    }
    #[test]
    fn reveal_slot_settles_and_restarts_only_on_identity_change() {
        let ctx = Context::default();
        if env_reduced() {
            return;
        }
        let slot = Id::new("motion_test_reveal");
        let frame = |time, content| {
            let mut result = 0.;
            let _ = ctx.run(
                egui::RawInput {
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    result = reveal(ctx, slot, Id::new(content), Token::Image);
                },
            );
            result
        };
        assert_eq!(frame(1., 1), 0.);
        assert!(frame(1.05, 1) > 0.);
        assert_eq!(frame(2., 1), 1.);
        assert_eq!(frame(2.1, 1), 1.);
        assert_eq!(frame(3., 2), 0.);
    }
    #[test]
    fn virtual_rows_keep_a_hard_bound_and_prune_offscreen_ids() {
        let ctx = Context::default();
        let namespace = Id::new("virtual-items");
        let slot = namespace.with("bounded-motion");
        for frame in 0..8 {
            let _ = ctx.run(
                egui::RawInput {
                    time: Some(frame as f64 * 0.1),
                    ..Default::default()
                },
                |ctx| {
                    for index in 0..600 {
                        let _ = bounded_progress(
                            ctx,
                            namespace,
                            Id::new((frame, index)),
                            false,
                            Token::Selection,
                        );
                    }
                },
            );
            assert!(ctx.data(|d| d.get_temp::<VisibleMotion>(slot).unwrap().entries.len()) <= 512);
        }
        for frame in 8..13 {
            let _ = ctx.run(
                egui::RawInput {
                    time: Some(frame as f64 * 0.1),
                    ..Default::default()
                },
                |ctx| {
                    bounded_progress(ctx, namespace, Id::new("stable"), false, Token::Selection);
                },
            );
        }
        assert_eq!(
            ctx.data(|d| d.get_temp::<VisibleMotion>(slot).unwrap().entries.len()),
            1
        );
    }
    #[test]
    fn filmstrip_closes_with_full_height_and_intermediate_clips_then_reopens() {
        let ctx = Context::default();
        if env_reduced() {
            return;
        }
        let mut geometry = Vec::new();
        for (n, (time, open)) in [
            (0., true),
            (0.02, false),
            (0.06, false),
            (0.08, true),
            (0.13, true),
            (0.3, true),
        ]
        .into_iter()
        .enumerate()
        {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800., 600.),
                    )),
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    slide_bottom(
                        ctx,
                        Id::new("film-test"),
                        open,
                        egui::TopBottomPanel::bottom("film").exact_height(110.),
                        egui::Frame::NONE,
                        110.,
                        |ui| {
                            geometry.push((
                                n,
                                ui.max_rect().height(),
                                ui.clip_rect().height(),
                                ui.max_rect().top(),
                                ui.clip_rect().top(),
                                ui.is_enabled(),
                            ));
                            ui.label("Filmstrip tile");
                        },
                    );
                },
            );
        }
        assert!(
            geometry
                .iter()
                .any(|(n, h, clip, top, clip_top, enabled)| *n == 2
                    && *h > 100.
                    && *clip < 100.
                    && (*top - *clip_top).abs() < 1.
                    && !enabled),
            "{geometry:?}"
        );
        assert!(
            geometry
                .iter()
                .any(|(n, _, clip, _, _, enabled)| *n == 5 && *clip > 100. && *enabled),
            "{geometry:?}"
        );
    }
    #[test]
    fn windows_are_retained_only_during_fade_and_reduced_motion_closes_immediately() {
        let ctx = Context::default();
        let id = Id::new("dialog-test");
        if env_reduced() {
            return;
        }
        let run = |time, open| {
            let mut keep = false;
            let _ = ctx.run(
                egui::RawInput {
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| keep = window_retained(ctx, id, open),
            );
            keep
        };
        assert!(!run(0., false));
        assert!(run(0.1, true));
        assert!(run(0.3, true));
        assert!(run(0.31, false));
        assert!(run(0.36, false));
        assert!(!run(0.6, false));
        assert!(run(0.7, true));
        ctx.data_mut(|d| d.insert_temp(reduced_key(), true));
        assert!(!run(0.71, false));
    }
    #[test]
    fn a_settled_transition_does_not_keep_repainting() {
        let ctx = Context::default();
        if env_reduced() {
            return;
        }
        let id = Id::new("motion_test_value");
        let frame = |time, target| {
            ctx.run(
                egui::RawInput {
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    let _ = progress(ctx, id, target, Token::Page);
                },
            )
        };
        let _ = frame(1., false);
        let active = frame(1.1, true);
        assert!(
            active.viewport_output[&egui::ViewportId::ROOT].repaint_delay
                <= Duration::from_millis(30)
        );
        let _ = frame(1.5, true);
        let settled = frame(2., true);
        // egui itself can request initial/layout frames. Once motion is done it
        // must not retain our short paint deadline.
        assert!(
            settled.viewport_output[&egui::ViewportId::ROOT].repaint_delay
                > Duration::from_millis(30)
        );
    }
}

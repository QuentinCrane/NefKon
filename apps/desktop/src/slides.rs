//! Slideshow playback never drives the browser's selection or mutates its comparison panes.
use super::{
    Arc, Color32, Context, HashSet, Key, Path, PathBuf, Request, TextureHandle, Workspace, egui,
    vec2,
};
use nefkon_desktop::audio;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Default)]
enum Style {
    Cut,
    #[default]
    Fade,
    Push,
    Wipe,
}
pub struct Settings {
    paths: Vec<PathBuf>,
    selected: Option<bool>,
    style: Style,
    seconds: u64,
    repeat: bool,
    music: bool,
    file: String,
    error: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            paths: vec![],
            selected: None,
            style: Style::default(),
            seconds: 5,
            repeat: false,
            music: false,
            file: String::new(),
            error: String::new(),
        }
    }
}
fn scope<'a>(
    visible: &'a [PathBuf],
    marked: &'a HashSet<PathBuf>,
    active: Option<&'a Path>,
    selected: bool,
) -> impl Iterator<Item = &'a PathBuf> {
    visible.iter().filter(move |p| {
        nefkon_core::catalog::is_photo(p)
            && (!selected
                || if marked.is_empty() {
                    Some(p.as_path()) == active
                } else {
                    marked.contains(*p)
                })
    })
}
impl Settings {
    pub fn reopen(mut self) -> Self {
        self.paths = vec![];
        self.error.clear();
        self
    }
    pub fn dialog(
        &mut self,
        ctx: &Context,
        visible: &[PathBuf],
        marked: &HashSet<PathBuf>,
        active: Option<&Path>,
    ) -> Option<bool> {
        let mut open = true;
        let mut start = false;
        let mut cancel = false;
        let count = scope(visible, marked, active, true).count();
        let all = scope(visible, marked, active, false).count();
        let selected = self.selected.get_or_insert(!marked.is_empty());
        egui::Window::new("幻灯片设置")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(395.)
            .show(ctx, |ui| {
                crate::motion::popup_entry(ui);
                ui.set_width(390.);
                ui.strong("播放范围");
                ui.horizontal(|ui| {
                    ui.radio_value(selected, true, format!("所选照片（{count} 张）"));
                    ui.radio_value(selected, false, format!("当前筛选（{all} 张）"));
                });
                ui.separator();
                ui.strong("样式");
                ui.horizontal(|ui| {
                    for (kind, name) in [
                        (Style::Cut, "直接切换"),
                        (Style::Fade, "淡入淡出"),
                        (Style::Push, "向左推移"),
                        (Style::Wipe, "向右擦除"),
                    ] {
                        ui.selectable_value(&mut self.style, kind, name);
                    }
                });
                ui.strong("照片持续时间");
                ui.horizontal(|ui| {
                    for (s, name) in [(3, "缩短 · 3 秒"), (5, "标准 · 5 秒"), (10, "延长 · 10 秒")]
                    {
                        ui.selectable_value(&mut self.seconds, s, name);
                    }
                });
                ui.add(
                    egui::Slider::new(&mut self.seconds, 1..=30)
                        .suffix(" 秒")
                        .text("自定时长"),
                );
                ui.separator();
                ui.checkbox(&mut self.repeat, "循环幻灯片播放");
                ui.checkbox(&mut self.music, "添加背景音乐");
                if self.music {
                    ui.horizontal(|ui| {
                        if ui.button("浏览…").clicked() {
                            match audio::browse() {
                                Ok(Some(file)) => {
                                    self.file = file;
                                    self.error.clear();
                                }
                                Ok(None) => {}
                                Err(e) => self.error = e,
                            }
                        }
                        super::utility::text_input(
                            ui,
                            egui::Id::new("slide_music_path"),
                            "背景音乐路径",
                            &mut self.file,
                        );
                    });
                    ui.weak("一首本地 WAV 或 MP3，播放时循环。");
                    if !self.error.is_empty() {
                        ui.colored_label(Color32::LIGHT_RED, &self.error);
                    }
                }
                ui.separator();
                ui.weak("按图库顺序播放。空格暂停，左右键翻页，单击画面退出。");
                ui.horizontal(|ui| {
                    start = ui
                        .add_enabled(
                            if *selected { count > 0 } else { all > 0 },
                            egui::Button::new("开始幻灯片"),
                        )
                        .clicked();
                    cancel = ui.button("取消").clicked();
                });
            });
        if start {
            if self.music && !Path::new(&self.file).is_file() {
                self.error = "请选择可读取的声音文件".into();
                return None;
            }
            self.paths = scope(visible, marked, active, *selected).cloned().collect();
            Some(true)
        } else if !open || cancel || ctx.input(|i| i.key_pressed(Key::Escape)) {
            Some(false)
        } else {
            None
        }
    }
}

type Image = Result<TextureHandle, String>;
struct Pending {
    index: usize,
    id: u64,
    _ticket: Arc<()>,
    image: Option<Image>,
}
#[derive(Default)]
struct Timer {
    elapsed: Duration,
    paused: bool,
    last: Option<Instant>,
}
impl Timer {
    fn tick(&mut self, now: Instant) {
        if let Some(last) = self.last.replace(now)
            && !self.paused
        {
            self.elapsed += now.saturating_duration_since(last);
        }
    }
    fn reset(&mut self, now: Instant) {
        self.last = Some(now);
        self.elapsed = Duration::ZERO;
    }
}
pub struct Run {
    settings: Settings,
    timer: Timer,
    index: usize,
    current: Option<Image>,
    previous: Option<TextureHandle>,
    pending: Option<Pending>,
    seek: Option<usize>,
    finished: bool,
    failures: usize,
    bars: Instant,
    music: Option<audio::Track>,
    audio_error: String,
    audio_check: Instant,
}
const TRANSITION: Duration = Duration::from_millis(650);
#[derive(Clone, Copy, PartialEq)]
enum Command {
    Exit,
    Settings,
    Pause,
    Next,
    Back,
    Replay,
    Loop,
}
impl Run {
    fn new(settings: Settings) -> Self {
        let now = Instant::now();
        Self {
            settings,
            timer: Timer::default(),
            index: 0,
            current: None,
            previous: None,
            pending: None,
            seek: Some(0),
            finished: false,
            failures: 0,
            bars: now,
            music: None,
            audio_error: String::new(),
            audio_check: now,
        }
    }
    fn following(&self) -> Option<usize> {
        if self.index + 1 < self.settings.paths.len() {
            Some(self.index + 1)
        } else if self.settings.repeat && self.failures < self.settings.paths.len() {
            Some(0)
        } else {
            None
        }
    }
    pub fn owns(&self, id: u64) -> bool {
        self.pending.as_ref().is_some_and(|p| p.id == id)
    }
    pub fn receive(&mut self, id: u64, ctx: &Context, result: Result<super::jobs::Frame, String>) {
        if let Some(p) = self.pending.as_mut()
            && p.id == id
        {
            p.image = Some(result.map(|f| {
                ctx.load_texture(format!("slide_{id}"), f.image, egui::TextureOptions::LINEAR)
            }));
        }
    }
    fn sync_music(&mut self, now: Instant) {
        if self.finished
            || !self.settings.music
            || !self.audio_error.is_empty()
            || self.current.is_none()
        {
            return;
        }
        let result = if let Some(track) = &self.music {
            if self.timer.paused {
                track.pause()
            } else {
                track.play()
            }
        } else if !self.timer.paused {
            audio::Track::start(&self.settings.file).map(|track| self.music = Some(track))
        } else {
            Ok(())
        };
        self.audio_check = now;
        if let Err(error) = result {
            self.music = None;
            self.audio_error = error;
        }
    }
    fn toggle_pause(&mut self, now: Instant) {
        self.timer.paused = !self.timer.paused;
        self.sync_music(now);
    }
    fn navigate(&mut self, forward: bool) {
        let at = self.seek.unwrap_or(self.index);
        let n = self.settings.paths.len();
        let next = if forward {
            (at + 1) % n
        } else {
            (at + n - 1) % n
        };
        self.seek = Some(next);
        self.previous = None;
    }
    fn tick(&mut self, ctx: &Context, workspace: &mut Workspace, now: Instant) {
        if self.finished {
            return;
        }
        self.timer.tick(now);
        if !self.timer.paused
            && now.duration_since(self.audio_check) > Duration::from_millis(250)
            && let Some(track) = &self.music
        {
            self.audio_check = now;
            if let Err(e) = track.maintain() {
                self.audio_error = e;
                self.music = None;
            }
        }
        if self.timer.elapsed >= TRANSITION || crate::motion::reduced_motion(ctx) {
            self.previous = None;
        }
        let elapsed = self.timer.elapsed >= Duration::from_secs(self.settings.seconds);
        let due = self.seek.is_some() || (elapsed && !self.timer.paused);
        let Some(next) = self.seek.or_else(|| self.following()) else {
            if due {
                self.finished = true;
                self.music = None;
                ctx.request_repaint();
            }
            return;
        };
        // Only one lookahead. Replacing its ticket cancels obsolete decodes on a manual jump.
        if self.pending.as_ref().is_none_or(|p| p.index != next) {
            let path = self.settings.paths[next].clone();
            let ticket = Arc::new(());
            workspace.compare_serial += 1;
            let id = workspace.compare_serial;
            let request = Request {
                preview_edge: 2048,
                mask_overlay: None,
                id,
                edit: workspace.edits.get(&path).copied().unwrap_or_default(),
                path,
                embedded: workspace.embedded,
                mode: workspace.mode,
                full_pixels: false,
            };
            let sent = workspace
                .jobs
                .comparison
                .send((request, Arc::downgrade(&ticket)));
            self.pending = Some(Pending {
                index: next,
                id,
                _ticket: ticket,
                image: sent.err().map(|_| Err("显影线程已结束".into())),
            });
        }
        if due && let Some(image) = self.pending.as_mut().and_then(|p| p.image.take()) {
            self.pending = None;
            let manual = self.seek.take().is_some();
            self.previous = if !manual
                && !crate::motion::reduced_motion(ctx)
                && self.settings.style != Style::Cut
                && self.index != next
                && image.is_ok()
            {
                self.current.take().and_then(Result::ok)
            } else {
                None
            };
            if self.current.is_none() && self.previous.is_none() {
                self.bars = now;
            }
            self.index = next;
            self.failures = if image.is_err() { self.failures + 1 } else { 0 };
            self.current = Some(image);
            self.timer.reset(now);
            if self.music.is_none() {
                self.sync_music(now);
            }
            ctx.request_repaint();
        }
    }

    fn paint(&self, ui: &mut egui::Ui, rect: egui::Rect) {
        let painter = ui.painter();
        let fit = |image: &TextureHandle, area: egui::Rect| {
            let size = image.size_vec2();
            let scale = (area.width() / size.x).min(area.height() / size.y);
            egui::Rect::from_center_size(area.center(), size * scale)
        };
        let draw = |image: &TextureHandle, area: egui::Rect, clip: egui::Rect, alpha: f32| {
            let dest = fit(image, area);
            painter.with_clip_rect(clip).image(
                image.id(),
                dest,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                Color32::from_white_alpha((255. * alpha).round() as u8),
            );
        };
        match &self.current {
            Some(Ok(image)) => {
                if let Some(old) = &self.previous {
                    let t = (self.timer.elapsed.as_secs_f32() / TRANSITION.as_secs_f32()).min(1.);
                    let t = t * t * (3. - 2. * t);
                    let delta = vec2(rect.width(), 0.);
                    match self.settings.style {
                        Style::Fade => {
                            draw(old, rect, rect, 1.);
                            // Fade the letterbox to black, but blend overlapping pixels only once.
                            let dest = fit(image, rect);
                            let black = Color32::from_black_alpha((255. * t).round() as u8);
                            for (min, max) in [
                                (rect.min, egui::pos2(rect.max.x, dest.min.y)),
                                (egui::pos2(rect.min.x, dest.max.y), rect.max),
                                (
                                    egui::pos2(rect.min.x, dest.min.y),
                                    egui::pos2(dest.min.x, dest.max.y),
                                ),
                                (
                                    egui::pos2(dest.max.x, dest.min.y),
                                    egui::pos2(rect.max.x, dest.max.y),
                                ),
                            ] {
                                if min.x < max.x && min.y < max.y {
                                    painter.rect_filled(
                                        egui::Rect::from_min_max(min, max),
                                        0.,
                                        black,
                                    );
                                }
                            }
                            draw(image, rect, rect, t);
                        }
                        Style::Push => {
                            draw(old, rect.translate(-delta * t), rect, 1.);
                            draw(image, rect.translate(delta * (1. - t)), rect, 1.);
                        }
                        Style::Wipe => {
                            draw(old, rect, rect, 1.);
                            let mut clip = rect;
                            clip.max.x = rect.min.x + delta.x * t;
                            painter.rect_filled(clip, 0., Color32::BLACK);
                            draw(image, rect, clip, 1.);
                        }
                        Style::Cut => draw(image, rect, rect, 1.),
                    }
                } else {
                    draw(image, rect, rect, 1.);
                }
            }
            _ => {
                let msg = match &self.current {
                    Some(Err(e)) => format!("无法播放 {}   {e}", self.name()),
                    _ => "正在准备照片…".into(),
                };
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    msg,
                    egui::FontId::proportional(17.),
                    Color32::WHITE,
                );
            }
        }
    }
    fn name(&self) -> String {
        self.settings.paths[self.index]
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
    fn ui(&mut self, ctx: &Context, now: Instant) -> Option<Command> {
        let mut command = None;
        let moved = ctx.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
        if moved {
            self.bars = now;
        }
        let visible = self.finished
            || self.current.is_none()
            || self.timer.paused
            || now.duration_since(self.bars) < Duration::from_secs(3)
            || !self.audio_error.is_empty();
        if !self.finished && !self.timer.paused {
            if self.previous.is_some() {
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(Duration::from_millis(65));
            }
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(Color32::BLACK))
            .show(ctx, |ui| {
                let (rect, response) =
                    ui.allocate_exact_size(ui.available_size(), egui::Sense::click());
                self.paint(ui, rect);
                if response.clicked() {
                    command = Some(Command::Exit);
                }
            });
        if !visible {
            ctx.set_cursor_icon(egui::CursorIcon::None);
        }
        let controls_opacity = crate::motion::progress(
            ctx,
            egui::Id::new("slideshow-visibility"),
            visible,
            crate::motion::Token::Popup,
        );
        if controls_opacity > 0.001 {
            let anchor = if self.finished {
                egui::Align2::CENTER_CENTER
            } else {
                egui::Align2::CENTER_BOTTOM
            };
            egui::Area::new("slideshow_controls".into())
                .order(egui::Order::Foreground)
                .anchor(anchor, vec2(0., -22.))
                .movable(false)
                .interactable(visible)
                .show(ctx, |ui| {
                    ui.multiply_opacity(controls_opacity);
                    if !visible {
                        ui.disable();
                    }
                    egui::Frame::new()
                        .fill(Color32::from_black_alpha(216))
                        .corner_radius(9.)
                        .inner_margin(14)
                        .show(ui, |ui| {
                            ui.set_max_width((ctx.content_rect().width() - 44.).min(580.));
                            if self.finished {
                                ui.heading("幻灯片播放结束");
                            }
                            if let Some(Err(_)) = &self.current {
                                ui.colored_label(Color32::LIGHT_RED, "无法读取这张照片");
                            }
                            if !self.audio_error.is_empty() {
                                ui.colored_label(Color32::LIGHT_RED, &self.audio_error);
                            }
                            let mut button = |ui: &mut egui::Ui, label: &str, cmd| {
                                if ui.button(label).clicked() {
                                    command = Some(cmd);
                                }
                            };
                            ui.horizontal_wrapped(|ui| {
                                if self.finished {
                                    button(ui, "重新播放", Command::Replay);
                                    button(ui, "循环播放", Command::Loop);
                                } else {
                                    button(ui, "上一张幻灯片", Command::Back);
                                    button(
                                        ui,
                                        if self.timer.paused {
                                            "继续幻灯片"
                                        } else {
                                            "暂停幻灯片"
                                        },
                                        Command::Pause,
                                    );
                                    button(ui, "下一张幻灯片", Command::Next);
                                }
                                button(ui, "更改设置", Command::Settings);
                                button(ui, "退出全屏 Esc", Command::Exit);
                            });
                            if self.current.is_some() {
                                ui.label(format!(
                                    "第 {} / {} 张 · {}",
                                    self.index + 1,
                                    self.settings.paths.len(),
                                    self.name()
                                ));
                            }
                            if self.seek.is_some() {
                                ui.weak("正在读取照片…");
                            }
                            if self.music.is_some() {
                                ui.weak(if self.timer.paused {
                                    "背景音乐已暂停"
                                } else {
                                    "背景音乐播放中"
                                });
                            }
                        });
                });
        }
        ctx.input(|i| {
            if i.key_pressed(Key::Escape) || i.key_pressed(Key::F) {
                command = Some(Command::Exit);
            } else if i.key_pressed(Key::Space) {
                command = Some(if self.finished {
                    Command::Replay
                } else {
                    Command::Pause
                });
            } else if !self.finished && i.key_pressed(Key::ArrowRight) {
                command = Some(Command::Next);
            } else if !self.finished && i.key_pressed(Key::ArrowLeft) {
                command = Some(Command::Back);
            }
        });
        command
    }
}
impl Workspace {
    pub fn start_slides(&mut self, ctx: &Context, settings: Settings) {
        if settings.paths.is_empty() {
            return;
        }
        self.slide_run = Some(Run::new(settings));
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
        ctx.request_repaint();
    }
    pub fn play_slides(&mut self, ctx: &Context) {
        let Some(mut run) = self.slide_run.take() else {
            return;
        };
        let now = Instant::now();
        run.tick(ctx, self, now);
        if let Some(command) = run.ui(ctx, now) {
            run.bars = now;
            match command {
                Command::Exit | Command::Settings => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.full_frame));
                    if command == Command::Settings {
                        self.utility.edit_slides(run.settings.reopen());
                    }
                    ctx.request_repaint();
                    return;
                }
                Command::Loop | Command::Replay => {
                    run.settings.repeat = command == Command::Loop;
                    run = Run::new(run.settings);
                }
                Command::Pause => run.toggle_pause(now),
                Command::Next | Command::Back => run.navigate(command == Command::Next),
            }
            ctx.request_repaint();
        }
        self.slide_run = Some(run);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scope_keeps_gallery_order_and_excludes_hidden_and_nonphotos() {
        let visible = ["z.NEF", "film.MOV", "a.jPg", "stack.nefx", "b.png"].map(PathBuf::from);
        let marked = HashSet::from(
            ["a.jPg", "missing.jpg", "z.NEF", "film.MOV", "stack.nefx"].map(PathBuf::from),
        );
        let paths = |marks: &HashSet<PathBuf>, only| {
            scope(&visible, marks, Some(&visible[4]), only)
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(
            paths(&marked, true),
            [visible[0].clone(), visible[2].clone()]
        );
        assert_eq!(paths(&HashSet::new(), true), [visible[4].clone()]);
        assert_eq!(paths(&marked, false).len(), 3);
        assert!(paths(&HashSet::from(["missing.jpg".into()]), true).is_empty());
    }
    #[test]
    fn pause_freezes_remaining_time_not_a_fresh_duration() {
        let mut timer = Timer::default();
        let now = Instant::now();
        timer.reset(now);
        timer.tick(now + Duration::from_secs(2));
        timer.paused = true;
        timer.tick(now + Duration::from_secs(20));
        timer.paused = false;
        timer.tick(now + Duration::from_secs(21));
        assert_eq!(timer.elapsed, Duration::from_secs(3));
    }
    #[test]
    fn ends_and_wraps_without_spinning_on_unreadable_photos() {
        let mut run = Run::new(Settings {
            paths: vec!["1.nef".into(), "2.nef".into(), "3.nef".into()],
            ..Default::default()
        });
        run.navigate(false);
        assert_eq!(run.seek, Some(2));
        run.navigate(true);
        run.navigate(true);
        assert_eq!(run.seek, Some(1));
        run.index = 2;
        assert_eq!(run.following(), None);
        run.settings.repeat = true;
        assert_eq!(run.following(), Some(0));
        run.failures = 3;
        assert_eq!(run.following(), None);
    }
}

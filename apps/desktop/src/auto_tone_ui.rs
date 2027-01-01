//! One-click desktop treatment actions. The user-facing state owns only a
//! generation ticket; the actual RGB16 analysis runs on the shared preview worker.
use super::*;
use nefkon_core::auto_tone::{self, AutoTone};
use std::sync::{Arc, mpsc};

#[derive(Default)]
pub(super) struct State {
    pending: Option<Pending>,
}
struct Pending {
    path: PathBuf,
    before: Edits,
    generation: u64,
    mode: Mode,
    _ticket: Arc<()>,
    receiver: mpsc::Receiver<std::result::Result<jobs::AutoResult, String>>,
}
impl State {
    pub(super) fn busy(&self) -> bool {
        self.pending.is_some()
    }
    pub(super) fn cancel(&mut self) {
        self.pending = None;
    }
    fn start(
        &mut self,
        jobs: &Jobs,
        path: PathBuf,
        before: Edits,
        generation: u64,
        mode: Mode,
        preview_edge: u32,
    ) -> bool {
        self.cancel();
        let ticket = Arc::new(());
        let (result, receiver) = mpsc::channel();
        let request = jobs::AutoRequest {
            generation,
            path: path.clone(),
            edit: before,
            mode,
            preview_edge,
            ticket: Arc::downgrade(&ticket),
            result,
        };
        if !jobs.preview.auto(request) {
            return false;
        }
        self.pending = Some(Pending {
            path,
            before,
            generation,
            mode,
            _ticket: ticket,
            receiver,
        });
        true
    }
    fn poll(
        &mut self,
        selected: Option<&Path>,
        current: Edits,
        generation: u64,
        mode: Mode,
    ) -> Option<std::result::Result<AutoTone, String>> {
        let task = self.pending.as_ref()?;
        if selected != Some(task.path.as_path())
            || current.appearance() != task.before.appearance()
            || generation != task.generation
            || mode != task.mode
        {
            self.cancel();
            return None;
        }
        let result = match task.receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err("自动分析已中断".into()),
        };
        let task = self.pending.take().unwrap();
        Some(result.and_then(|result| {
            if result.stamp.is_some() && jobs::FileStamp::read(&task.path) != result.stamp {
                Err("照片已变化，请重新自动调整".into())
            } else {
                Ok(result.tone)
            }
        }))
    }
}

impl Workspace {
    pub(super) fn poll_auto_tone(&mut self, ctx: &Context) {
        let current = self
            .selected
            .as_ref()
            .and_then(|p| self.edits.get(p))
            .copied()
            .unwrap_or_default();
        let was_busy = self.auto_tone.busy();
        let Some(result) =
            self.auto_tone
                .poll(self.selected.as_deref(), current, self.id, self.mode)
        else {
            if was_busy && !self.auto_tone.busy() && self.status == "正在自动分析照片…" {
                self.status.clear();
            }
            return;
        };
        match result {
            Ok(tone) => {
                let next = auto_tone::apply(current, tone);
                if next == current {
                    self.status = "当前光影已平衡".into();
                } else {
                    self.change_edit(ctx, next);
                    self.status = "已自动调整".into();
                }
            }
            Err(err) => self.status = format!("自动调整未完成：{err}"),
        }
    }

    pub(super) fn quick_treatments(
        &mut self,
        ui: &mut Ui,
        edit: &mut Edits,
        raw: bool,
        empty: bool,
    ) {
        if components::filtering(ui.ctx()) && !components::visible(ui, Module::Picture) {
            return;
        }
        let allowed = !empty
            && (!raw || (!self.embedded && self.mode != Mode::AlternateRequired))
            && !self.ai_initial_busy()
            && !edit.bypass;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            if self.auto_tone.busy() {
                ui.spinner();
                ui.weak("自动调整…");
                if ui.small_button("取消").clicked() {
                    self.auto_tone.cancel();
                    self.status = "已取消自动调整".into();
                }
            } else {
                let response = ui.add_enabled(
                    allowed
                        && self.preview_state == PreviewState::Ready
                        && auto_tone::can_apply(edit),
                    egui::Button::new(RichText::new("自动").strong()).min_size(vec2(63., 25.)),
                );
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        response.enabled(),
                        "自动调色",
                    )
                });
                if response
                    .on_hover_text("根据当前照片自动调整光影与色彩，可继续手动调节")
                    .on_disabled_hover_text("预览完成并启用调整后可使用")
                    .clicked()
                    && let Some(path) = self.selected.clone()
                {
                    if self.auto_tone.start(
                        &self.jobs,
                        path,
                        *edit,
                        self.id,
                        self.mode,
                        self.fitted_sdk_edge,
                    ) {
                        self.status = "正在自动分析照片…".into();
                    } else {
                        self.status = "自动分析暂不可用".into();
                    }
                }
            }
            let response = ui.add_enabled(
                allowed,
                egui::Button::new("黑白")
                    .selected(edit.monochrome)
                    .min_size(vec2(63., 25.)),
            );
            response.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::Button,
                    response.enabled(),
                    edit.monochrome,
                    "黑白处理",
                )
            });
            if response
                .on_hover_text("独立黑白处理，关闭可还原原有彩色调整")
                .on_disabled_hover_text("当前显影模式暂不支持独立黑白")
                .clicked()
            {
                edit.monochrome = !edit.monochrome;
            }
        });
        if edit.monochrome {
            let source_already_mono = nefkon_core::looks::get(edit.style).monochrome
                || (edit.style == 0
                    && nefkon_core::native_raw::PICTURE
                        .get(usize::from(edit.native_picture))
                        .is_some_and(|p| nefkon_core::looks::get(p.2).monochrome));
            if source_already_mono {
                ui.weak("当前色彩风格已是单色");
            }
            ui.add_enabled_ui(allowed && !source_already_mono, |ui| {
                egui::CollapsingHeader::new("黑白混合")
                    .default_open(false)
                    .show(ui, |ui| {
                        if ui.small_button("重置混合").clicked() {
                            edit.bw_mix = [0.; 8];
                        }
                        for (index, (name, key)) in [
                            ("红色", "黑白红色"),
                            ("橙色", "黑白橙色"),
                            ("黄色", "黑白黄色"),
                            ("绿色", "黑白绿色"),
                            ("青色", "黑白青色"),
                            ("蓝色", "黑白蓝色"),
                            ("紫色", "黑白紫色"),
                            ("洋红", "黑白洋红"),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            nx_slider(
                                ui,
                                name,
                                key,
                                &mut edit.bw_mix[index],
                                -100.,
                                100.,
                                100.,
                                1.,
                            );
                        }
                    });
            });
        }
        ui.separator();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn completed(
        path: &Path,
        before: Edits,
        generation: u64,
        mode: Mode,
        tone: AutoTone,
    ) -> (State, std::sync::Weak<()>) {
        let ticket = Arc::new(());
        let weak = Arc::downgrade(&ticket);
        let (send, receiver) = mpsc::channel();
        send.send(Ok(jobs::AutoResult {
            tone,
            stamp: jobs::FileStamp::read(path),
            reused: true,
        }))
        .unwrap();
        (
            State {
                pending: Some(Pending {
                    path: path.to_owned(),
                    before,
                    generation,
                    mode,
                    _ticket: ticket,
                    receiver,
                }),
            },
            weak,
        )
    }
    #[test]
    fn stale_auto_photo_recipe_mode_generation_and_replacement_are_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("a.png");
        std::fs::write(&path, b"source").unwrap();
        let old = Edits::default();
        let tone = AutoTone {
            ev: 0.5,
            ..Default::default()
        };
        let (mut state, weak) = completed(&path, old, 1, Mode::Independent, tone);
        assert!(
            state
                .poll(Some(&path), Edits { ev: 0.2, ..old }, 1, Mode::Independent)
                .is_none()
        );
        assert_eq!(weak.strong_count(), 0);
        let (mut state, _) = completed(&path, old, 1, Mode::Independent, tone);
        assert!(state.poll(Some(&path), old, 2, Mode::Independent).is_none());
        let (mut state, _) = completed(&path, old, 1, Mode::Independent, tone);
        assert!(
            state
                .poll(Some(&path), old, 1, Mode::CameraMatched)
                .is_none()
        );
        let (mut state, _) = completed(&path, old, 1, Mode::Independent, tone);
        assert!(
            state
                .poll(
                    Some(&tmp.path().join("other.png")),
                    old,
                    1,
                    Mode::Independent
                )
                .is_none()
        );
        let (mut state, _) = completed(&path, old, 1, Mode::Independent, tone);
        std::fs::write(&path, b"replacement source with a different length").unwrap();
        assert!(
            state
                .poll(Some(&path), old, 1, Mode::Independent)
                .unwrap()
                .is_err()
        );
    }
    #[test]
    fn automatic_adjustment_commits_once_and_single_undo_preserves_review() {
        let tmp = tempfile::tempdir().unwrap();
        let photo = tmp.path().join("a.png");
        image::RgbImage::from_pixel(64, 48, image::Rgb([45, 70, 90]))
            .save(&photo)
            .unwrap();
        let ctx = Context::default();
        let mut ws = Workspace::new(&ctx, photo.clone(), Mode::Independent, None);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while ws.browser.opening() {
            ws.poll_open(&ctx);
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(ws.selected.as_ref(), Some(&photo));
        let before = Edits {
            rating: 4,
            style: 2,
            warmth: 0.2,
            ..Default::default()
        };
        ws.edits.insert(photo.clone(), before);
        let tone = AutoTone {
            ev: 0.55,
            contrast: 0.13,
            highlights: -0.2,
            shadows: 0.3,
            tone_ends: [-0.1, 0.05],
            saturation: -0.05,
            color_boost: 0.1,
        };
        ws.auto_tone = completed(&photo, before, ws.id, ws.mode, tone).0;
        ws.poll_auto_tone(&ctx);
        assert_eq!(ws.edits[&photo], auto_tone::apply(before, tone));
        assert_eq!(ws.history[&photo].undo.len(), 1);
        let same = ws.edits[&photo];
        ws.auto_tone = completed(&photo, same, ws.id, ws.mode, tone).0;
        ws.poll_auto_tone(&ctx);
        assert_eq!(ws.history[&photo].undo.len(), 1);
        ws.history_step(false);
        assert_eq!(ws.edits[&photo], before);
        ws.history_step(true);
        assert_eq!(ws.edits[&photo], same);
    }
}

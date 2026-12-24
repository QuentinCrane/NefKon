//! Opt-in, one-way review. Never serialize a Nikon packet or infer missing fields.
use super::*;
use nefkon_core::{nikon, recipe};

pub(super) struct Review {
    photo: PathBuf,
    local: Edits,
    packet: Result<nikon::Snapshot, String>,
    take: [bool; 3],
    error: Option<String>,
}

impl Review {
    fn load(photo: PathBuf, local: Edits) -> Self {
        let packet = nikon::sidecar_for(&photo)
            .ok_or_else(|| "没有对应的尼康记录路径".to_owned())
            .and_then(|p| {
                nikon::Snapshot::open(&p).map_err(|e| format!("无法读取 {}：{e}", p.display()))
            });
        Self {
            photo,
            local,
            packet,
            take: [false; 3],
            error: None,
        }
    }

    fn commit(&self, workspace: &mut Workspace, ctx: &Context) -> Result<(), String> {
        if workspace.selected.as_ref() != Some(&self.photo)
            || workspace
                .edits
                .get(&self.photo)
                .copied()
                .unwrap_or_default()
                != self.local
        {
            return Err("当前选择或本地调整已经变化，请重新核对。".into());
        }
        let packet = self.packet.as_ref().map_err(Clone::clone)?;
        let desired = packet
            .fields()
            .apply_selected(self.local, self.take)
            .map_err(|e| e.to_string())?;
        if desired == self.local {
            return Err("没有可应用的差异。".into());
        }
        let old = workspace
            .snapshots
            .get(&self.photo)
            .ok_or("独立记录无法读取，已取消写入。")?;
        packet
            .check_current()
            .map_err(|e| format!("尼康记录已变化或无法重读，请刷新后核对。{e}"))?;
        let saved = recipe::save(&self.photo, old, desired)
            .map_err(|e| format!("未写入独立配方。请取消并重新打开照片。{e}"))?;
        workspace
            .history
            .entry(self.photo.clone())
            .or_default()
            .push(self.local, false);
        workspace.snapshots.insert(self.photo.clone(), saved);
        workspace.edits.insert(self.photo.clone(), desired);
        workspace.dirty.remove(&self.photo);
        workspace.refresh();
        workspace.request();
        workspace.status = "已更新独立配方。尼康记录保持原样。".into();
        ctx.request_repaint();
        Ok(())
    }
}

impl Workspace {
    pub(super) fn open_sidecar_review(&mut self) {
        if let Some(path) = self.selected.clone() {
            self.sidecar_review = Some(Review::load(
                path.clone(),
                self.edits.get(&path).copied().unwrap_or_default(),
            ));
        }
    }
    pub(super) fn sidecar_window(&mut self, ctx: &Context) {
        let Some(mut review) = self.sidecar_review.take() else {
            return;
        };
        let (mut apply, mut reload, mut close) = (false, false, false);
        let mut open = true;
        egui::Window::new("核对尼康旁文件")
            .open(&mut open)
            .collapsible(false)
            .default_width(430.)
            .show(ctx, |ui| {
                ui.strong(name(&review.photo));
                ui.label("只将勾选的字段写入 NefKon 独立配方。原片与尼康记录保持不变。");
                match &review.packet {
                    Ok(snapshot) => {
                        let f = snapshot.fields();
                        let (rating, label) = f.selection();
                        let ev = f.exposure_ev.filter(|v| (-5.0..=5.0).contains(v));
                        let local = review.local;
                        let stars = |v: i8| match v {
                            -1 => "待删除".into(),
                            0 => "未评级".into(),
                            n => format!("{n} 星"),
                        };
                        let color = |v: u8| review::LABELS[usize::from(v)].to_owned();
                        let rows = [
                            (
                                "采用曝光",
                                format!("{:+.2} EV", local.ev),
                                ev.map(|v| format!("{v:+.2} EV")),
                                ev.is_some_and(|v| v != local.ev),
                            ),
                            (
                                "采用评级",
                                stars(local.rating),
                                rating.map(stars),
                                rating.is_some_and(|v| {
                                    v != local.rating && !(v < 0 && local.protected)
                                }),
                            ),
                            (
                                "采用标签",
                                color(local.label),
                                (label != 0).then(|| color(label)),
                                label != 0 && label != local.label,
                            ),
                        ];
                        egui::Grid::new("sidecar-values")
                            .striped(true)
                            .spacing(vec2(22., 9.))
                            .show(ui, |ui| {
                                ui.strong("应用到本地");
                                ui.strong("本地配方");
                                ui.strong("尼康旁文件");
                                ui.end_row();
                                for (i, (title, current, value, allowed)) in
                                    rows.into_iter().enumerate()
                                {
                                    ui.add_enabled(
                                        allowed,
                                        egui::Checkbox::new(&mut review.take[i], title),
                                    );
                                    ui.label(current);
                                    ui.label(value.unwrap_or_else(|| "无可用值".into()));
                                    ui.end_row();
                                }
                            });
                        if local.protected && rating == Some(-1) {
                            ui.weak("受保护的照片不能采用待删除标记。");
                        }
                        if local.bypass || local.disabled_groups != 0 {
                            ui.weak("当前配方有停用的调整。采用数值不会改变工具开关。");
                        }
                        ui.weak("空白、无法识别或越界的字段不会清空本地值。其他调整继续保留。");
                    }
                    Err(e) => {
                        ui.colored_label(GOLD, e);
                    }
                }
                if let Some(e) = &review.error {
                    ui.colored_label(GOLD, e);
                }
                ui.horizontal_wrapped(|ui| {
                    apply = ui
                        .add_enabled(
                            review.take.contains(&true) && review.error.is_none(),
                            egui::Button::new("保存所选到独立配方"),
                        )
                        .clicked();
                    reload = ui.button("重新核对").clicked();
                    close = ui.button("取消核对").clicked();
                });
            });
        if close || !open {
            return;
        }
        if reload {
            self.open_sidecar_review();
            return;
        }
        if apply {
            match review.commit(self, ctx) {
                Ok(()) => return,
                Err(e) => review.error = Some(e),
            }
        }
        self.sidecar_review = Some(review);
    }
}

//! Review and exchange explicitly selected groups for one photo at a time.
use super::*;
use nefkon_core::{nikon, recipe};
use nikon::sync::{self, Direction, Scope, State};

pub(super) struct Review {
    photo: PathBuf,
    local: Edits,
    packet: Result<nikon::Snapshot, String>,
    take: [bool; 4],
    selection: Option<nikon::SelectionSource>,
    curves: Option<nikon::CurveSet>,
    curve_notice: Option<String>,
    plan: Result<sync::Plan, String>,
    confirmed: bool,
    scope: Scope,
    linked: bool,
    error: Option<String>,
}

impl Review {
    fn load(photo: PathBuf, local: Edits, root: Option<&Path>) -> Self {
        let packet = nikon::sidecar_for(&photo)
            .ok_or_else(|| "没有对应的尼康记录路径".to_owned())
            .and_then(|p| {
                nikon::Snapshot::open(&p).map_err(|e| format!("无法读取 {}：{e}", p.display()))
            });
        let plan = packet.as_ref().map_err(Clone::clone).and_then(|p| {
            let root = root.ok_or_else(|| "没有可用设置目录".to_owned())?;
            sync::Plan::inspect(root, &photo, local, p).map_err(|e| e.to_string())
        });
        let selection = packet
            .as_ref()
            .ok()
            .and_then(|p| p.selection_source(&photo).ok());
        let (curves, curve_notice) = match packet.as_ref().ok().map(|p| p.inspect_curves()) {
            Some(Ok(info)) if info.writable() => (Some(info.curves), None),
            Some(Ok(info)) => (
                None,
                Some(match info.state {
                    nikon::CurveState::InactiveStraight => {
                        "尼康旁文件中的「色阶和色调曲线」当前未启用（active=false），暂不擅自修改 active 标记；请先在 NX Studio 中启用并保存后再同步曲线。".to_owned()
                    }
                    nikon::CurveState::InactiveWithNodes => {
                        "尼康旁文件中的「色阶和色调曲线」处于停用状态（active=false）但保留了既有节点，为避免破坏未启用记录已拒绝同步。".to_owned()
                    }
                    nikon::CurveState::Active => unreachable!(),
                }),
            ),
            _ => (None, None),
        };
        let scope = plan.as_ref().map(|p| p.scope()).unwrap_or_default();
        Self {
            scope,
            plan,
            confirmed: false,
            linked: root.is_some_and(|r| sync::linked(r, &photo).unwrap_or(false)),
            photo,
            local,
            packet,
            take: [false; 4],
            selection,
            curves,
            curve_notice,
            error: None,
        }
    }

    fn commit(
        &self,
        workspace: &mut Workspace,
        ctx: &Context,
        direction: Option<Direction>,
    ) -> Result<(), String> {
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
        if let Some(direction) = direction {
            if !self.confirmed || self.take.contains(&true) {
                return Err("请单独确认同步范围".into());
            }
            let plan = self.plan.as_ref().map_err(Clone::clone)?;
            let old = workspace
                .snapshots
                .get(&self.photo)
                .ok_or("独立记录不可用")?;
            let saved = plan
                .commit(packet, old, direction, false)
                .map_err(|e| format!("未确认同步完成，请重新核对。{e}"))?;
            workspace.status = workspace.apply_sync_result(&self.photo, saved);
            workspace.refresh();
            workspace.request();
            ctx.request_repaint();
            return Ok(());
        }
        let [exposure, rating, label, curves] = self.take;
        let mut desired = packet
            .fields()
            .apply_selected(self.local, [exposure, rating, label])
            .map_err(|e| e.to_string())?;
        if curves {
            desired = self
                .curves
                .ok_or("没有可用的曲线")?
                .apply(desired)
                .map_err(|e| e.to_string())?;
        }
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

fn curve_summary(set: &nikon::CurveSet) -> String {
    let [rgb, r, g, b] = set.channels().map(|c| c.count);
    if [rgb, r, g, b] == [0; 4] {
        "四通道直线".to_owned()
    } else {
        format!("RGB {rgb} · 红 {r} · 绿 {g} · 蓝 {b}")
    }
}

fn show_curve_points(ui: &mut egui::Ui, local: &nikon::CurveSet, remote: &nikon::CurveSet) {
    for (i, name) in ["RGB", "红色", "绿色", "蓝色"].into_iter().enumerate() {
        let a = local.channels()[i];
        let b = remote.channels()[i];
        if a == b {
            continue;
        }
        ui.strong(name);
        for (label, c) in [("本地", a), ("尼康", b)] {
            let points: Vec<_> = c.nodes[..usize::from(c.count)]
                .iter()
                .map(|[x, y]| format!("{x:.4} → {y:.4}"))
                .collect();
            let text = if points.is_empty() {
                "直线".to_string()
            } else {
                points.join("  /  ")
            };
            ui.label(format!("{label}   {text}"));
        }
    }
}

impl Workspace {
    pub(super) fn open_sidecar_review(&mut self) {
        if let Some(path) = self.selected.clone() {
            self.sidecar_review = Some(Review::load(
                path.clone(),
                self.edits.get(&path).copied().unwrap_or_default(),
                self.sync.root.as_deref(),
            ));
        }
    }
    pub(super) fn sidecar_window(&mut self, ctx: &Context) {
        self.sync_dialogs(ctx);
        let mut direction = None;
        let mut unlink = false;
        let Some(mut review) = self.sidecar_review.take() else {
            return;
        };
        let (mut apply, mut reload, mut close) = (false, false, false);
        let mut open = true;
        egui::Window::new("核对尼康旁文件")
            .open(&mut open)
            .collapsible(false)
            .default_width(515.).vscroll(true)
            .show(ctx, |ui| {
                crate::motion::popup_entry(ui);
                ui.strong(name(&review.photo));
                ui.label("表格勾选项只导入独立配方。双向同步需单独确认。");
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
                        let local_curves = nikon::CurveSet::from_edits(&local);
                        let rows = [
                            (
                                if decode::is_raw(&review.photo) {"采用曝光"}else{"采用后期曝光"},
                                input_edit::exposure_caption(&review.photo,local.ev),
                                ev.map(|v|input_edit::exposure_caption(&review.photo,v)),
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
                                if let Some(set) = review.curves {
                                    let available = local_curves.as_ref().is_ok_and(|v| *v != set);
                                    ui.add_enabled(available, egui::Checkbox::new(&mut review.take[3], "采用曲线"));
                                    ui.label(local_curves.as_ref().map(curve_summary).unwrap_or_else(|_| "暂不可用".to_string()));
                                    ui.label(curve_summary(&set));
                                    ui.end_row();
                                }
                            });
                        if let Some(set) = &review.curves {
                            match &local_curves {
                                Ok(v) if v != set => {
                                    ui.collapsing("查看曲线节点差异", |ui| show_curve_points(ui, v, set));
                                }
                                Err(e) => { ui.weak(e.to_string()); }
                                _ => {}
                            }
                            ui.weak("四通道一起替换，直线会清空对应节点。采用工坊节点会启用平滑曲线。");
                            if !local.smooth_curves && local.free_curves.iter().any(|c| c.active && c.count > 0) {
                                ui.weak("本地使用线性插值。写回相同节点后，工坊会按平滑曲线处理。");
                            }
                        } else if let Some(note) = &review.curve_notice {
                            ui.weak(note);
                        }
                        if local.protected && rating == Some(-1) {
                            ui.weak("受保护的照片不能采用待删除标记。");
                        }
                        if local.bypass || local.disabled_groups != 0 {
                            ui.weak("当前配方有停用的调整。采用数值不会改变工具开关。");
                        }
                        ui.weak("空白、无法识别或越界的字段不会清空本地值。其他调整继续保留。");
                    }
                    Err(e) => {
                        ui.colored_label(ACCENT, e);
                    }
                }
                ui.separator();
                ui.strong("同步范围 · 实验功能");
                if !review.linked && let Ok(packet)=&review.packet && let Some(root)=&self.sync.root{
                    let old=review.scope;
                    if let Some(meta) = self.meta.as_ref().filter(|m| Scope::Exposure.supported_on(m)) {
                        let exposure = packet.fields().exposure_ev.is_some();
                        let available = |scope: Scope| {
                            scope.supported_on(meta)
                                && (!scope.exposure() || exposure)
                                && (!scope.selection() || review.selection.is_some())
                                && (!scope.selection() || !scope.curves() || review.selection == Some(nikon::SelectionSource::Studio))
                                && (!scope.curves() || review.curves.is_some())
                        };
                        ui.horizontal_wrapped(|ui| {
                            for scope in [Scope::Exposure, Scope::Selection, Scope::Both,
                                Scope::Curves, Scope::ExposureCurves, Scope::SelectionCurves, Scope::All] {
                                if available(scope) {
                                    ui.selectable_value(&mut review.scope,scope,scope.title());
                                }
                            }
                        });
                        if review.selection.is_none() {
                            ui.weak("此旁文件没有可同步的选片 XMP。可识别的评级和标签仍可单向导入。");
                        } else if review.selection == Some(nikon::SelectionSource::Initial) && !review.scope.selection() {
                            ui.weak("可从本地星级和颜色标签创建选片记录。仅同步曝光会保留现有 XMP。");
                        }
                    }
                    if old!=review.scope{
                        review.confirmed=false;
                        review.error=None;
                        review.plan=sync::Plan::inspect_scope(root,&review.photo,review.local,packet,Some(review.scope)).map_err(|e|e.to_string());
                    }
                }
                if let Ok(plan)=&review.plan{
                    if review.linked {ui.strong(format!("已关联范围 · {}",plan.scope().title()));}
                    if let Some(ev)=plan.previous_ev(){ui.label(format!("上次一致 {ev:+.2} EV"));}
                    let selection=|m:nikon::Marks|format!("{} 星 · {}",m.rating,review::LABELS[usize::from(m.label)]);
                    if let Some(m)=plan.previous_marks(){ui.label(format!("上次选片记录 · {}",selection(m)));}
                    if plan.starts_selection() {
                        ui.label(format!("首次建立选片记录 · 将写入 {}",selection(nikon::Marks::from_edits(&review.local))));
                        ui.weak("将先备份旁文件。原片保持不变。工坊再次保存选片时，可能移除旁文件中的机内参数副本。");
                    } else if let Some(m)=plan.current_marks(){
                        ui.label(format!("尼康选片记录 · {}",selection(m)));
                        ui.weak("同步范围包含清空星级和标签。选择一端后，以该端的全部已选字段为准。");
                    }
                    let status=match plan.state(){
                        State::Unlinked=>"尚未关联。确认后记住这张照片的同步基准。",
                        State::Incoming=>"尼康工坊更改了关联字段。",
                        State::Outgoing=>"本地更改了关联字段。",
                        State::Conflict=>"同步冲突。两端都改过，请明确选择要保留的值。",
                        State::OtherChanges=>"尼康记录还有其他变化，请核对后再关联。",
                        State::Equal=>"关联字段一致。",
                    };
                    ui.label(status);
                    ui.label(format!("目标 {}",nikon::sidecar_for(&review.photo).unwrap().display()));
                    ui.weak(format!("保存方式为「{}」。写入前备份旁文件。请先在尼康工坊完成保存并切换到其他照片。",self.sync.label()));
                    ui.add_enabled(!review.take.contains(&true),egui::Checkbox::new(&mut review.confirmed,format!("确认关联当前照片 · {}",plan.scope().title())));
                    ui.add_enabled_ui(review.confirmed&&!review.take.contains(&true)&&review.error.is_none(),|ui|{
                        ui.horizontal_wrapped(|ui|{
                            if plan.starts_selection(){
                                if ui.button("备份并创建选片记录").clicked(){direction=Some(Direction::SendLocal)}
                            }else if plan.same(){
                                if ui.button("确认相同记录并关联").clicked(){direction=Some(Direction::TakeNikon)}
                            }else{
                                if ui.button("以尼康记录更新本地并关联").clicked(){direction=Some(Direction::TakeNikon)}
                                if ui.button("备份并写入尼康旁文件").clicked(){direction=Some(Direction::SendLocal)}
                            }
                        });
                    });
                }else if let Err(e)=&review.plan && review.packet.is_ok(){
                    ui.weak(format!("当前范围仅可读取。{e}"));
                }
                if review.linked {
                    unlink=ui.button("解除当前照片的同步关联").clicked();
                }
                if let Some(e) = &review.error {
                    ui.colored_label(ACCENT, e);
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
        if unlink && let Some(root) = &self.sync.root {
            if self.selected.as_ref() != Some(&review.photo) {
                review.error = Some("请选择原照片".into());
            } else {
                match sync::unlink(root, &review.photo) {
                    Ok(()) => {
                        self.status = "已解除同步关联，两端记录和备份保持不变。".into();
                        return;
                    }
                    Err(e) => review.error = Some(e.to_string()),
                }
            }
        }
        if reload {
            self.open_sidecar_review();
            return;
        }
        if apply || direction.is_some() {
            match review.commit(self, ctx, direction) {
                Ok(()) => return,
                Err(e) => review.error = Some(e),
            }
        }
        self.sidecar_review = Some(review);
    }
}

#[derive(Default)]
pub(super) struct Settings {
    pub(super) root: Option<PathBuf>,
    mode: Option<sync::Mode>,
    pub(super) choosing: bool,
    asked: bool,
    preview: Option<String>,
    pub(super) notice: Option<String>,
}
impl Settings {
    pub(super) fn automatic(&self) -> bool {
        self.mode == Some(sync::Mode::Automatic)
    }
    pub(super) fn label(&self) -> &'static str {
        if self.automatic() {
            "自动同步已关联的 NEF"
        } else {
            "独立保存，手动同步"
        }
    }
}

impl Workspace {
    pub(super) fn load_sync_mode(&mut self) {
        let Some(path) = self.preference_path.as_ref() else {
            return;
        };
        let root = path.with_file_name("ExposureSync");
        match sync::mode(&root) {
            Ok(m) => self.sync.mode = m,
            Err(e) => self.sync.notice = Some(e.to_string()),
        }
        self.sync.root = Some(root);
        self.check_selected_sync();
    }
    pub(super) fn choose_sync_mode(&mut self) {
        self.sync.choosing = true;
        self.sync.asked = true;
        self.sync.preview = self.selected.as_ref().and_then(|path| {
            let record = nikon::sidecar_for(path)?;
            let fields = nikon::read(&record).ok()?;
            let local = self.edits.get(path).copied().unwrap_or_default();
            let remote = fields.selection();
            let ev = fields
                .exposure_ev
                .map(|v| format!("{v:+.2} EV"))
                .unwrap_or_else(|| "无曝光值".into());
            Some(format!(
                "本地 {:+.2} EV · {} 星 · {}\\n尼康 {} · {} 星 · {}\\n{}",
                local.ev,
                local.rating,
                review::LABELS[local.label as usize],
                ev,
                remote.0.unwrap_or_default(),
                review::LABELS[remote.1 as usize],
                record.display()
            ))
        });
    }
    pub(super) fn check_selected_sync(&mut self) {
        let Some(path) = self.selected.clone() else {
            return;
        };
        if self.sync.root.is_none()
            || !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("nef"))
        {
            return;
        }
        if self.sync.mode.is_none()
            && !self.sync.asked
            && self.meta.as_ref().is_some_and(|m| {
                Scope::Exposure.supported_on(m)
                    && nikon::sidecar_for(&path)
                        .filter(|p| p.is_file())
                        .and_then(|p| nikon::Snapshot::open(&p).ok())
                        .is_some_and(|packet| {
                            packet.fields().exposure_ev.is_some()
                                || packet.selection_source(&path).is_ok()
                                || (Scope::Curves.supported_on(m) && packet.curves().is_ok())
                        })
            })
        {
            self.choose_sync_mode();
        }
        if self.sync.automatic() && !self.dirty.contains(&path) {
            match self.auto_sync(&path, true) {
                Ok(Some(message)) => self.status = message,
                Err(e) => self.sync.notice = Some(format!("{} · {e}", name(&path))),
                _ => {}
            }
        }
    }
    fn apply_sync_result(&mut self, path: &Path, saved: sync::Saved) -> String {
        let old = self.edits.get(path).copied().unwrap_or_default();
        if old != saved.edits {
            self.history
                .entry(path.to_owned())
                .or_default()
                .push(old, false);
        }
        self.snapshots.insert(path.to_owned(), saved.recipe);
        self.edits.insert(path.to_owned(), saved.edits);
        self.dirty.remove(path);
        let scope = saved.scope.title();
        if let Some(p) = saved.backup {
            format!("已写入尼康旁文件 · {scope}。备份 {}", p.display())
        } else {
            format!("已关联 · {scope}，原片未改动。")
        }
    }
    pub(super) fn auto_sync(
        &mut self,
        path: &Path,
        opening: bool,
    ) -> nefkon_core::Result<Option<String>> {
        let Some(root) = self.sync.root.as_deref().filter(|_| self.sync.automatic()) else {
            return Ok(None);
        };
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("nef"))
            || !sync::linked(root, path)?
        {
            return Ok(None);
        }
        let local = self.edits.get(path).copied().unwrap_or_default();
        let packet = nikon::Snapshot::open(&nikon::sidecar_for(path).ok_or("找不到尼康旁文件")?)?;
        let plan = sync::Plan::inspect(root, path, local, &packet)?;
        let direction = match plan.state() {
            State::Incoming if opening => Direction::TakeNikon,
            State::Outgoing if !opening => Direction::SendLocal,
            State::Equal if plan.unchanged() => return Ok(None),
            State::Equal => Direction::TakeNikon,
            State::Unlinked => return Ok(None),
            State::Incoming => return Err("尼康关联字段已变化，请重新打开或手动核对".into()),
            State::Outgoing => {
                return Err("本地关联字段尚未同步，可重新保存或手动核对".into());
            }
            State::Conflict => return Err("两端都改过关联字段，已暂停同步".into()),
            State::OtherChanges => return Err("尼康记录有其他变化，已暂停同步".into()),
        };
        let old = self.snapshots.get(path).ok_or("本地配方不可用")?;
        let saved = plan.commit(&packet, old, direction, true)?;
        Ok(Some(self.apply_sync_result(path, saved)))
    }
    pub(super) fn save_with_sync(&mut self) {
        if !self.dirty.is_empty() {
            self.flush();
            return;
        }
        if let Some(p) = self.selected.clone() {
            match self.auto_sync(&p, false) {
                Ok(Some(s)) => self.status = s,
                Err(e) => self.sync.notice = Some(format!("{} · {e}", name(&p))),
                _ => {}
            }
        }
    }
    fn sync_dialogs(&mut self, ctx: &Context) {
        if crate::motion::window_retained(
            ctx,
            egui::Id::new("sync-mode-dialog"),
            self.sync.choosing,
        ) {
            let mut open = self.sync.choosing;
            let interactive = open;
            let mut choice = None;
            let mut cancel = false;
            egui::Window::new("选择保存方式").open(&mut open).collapsible(false).default_width(460.).show(ctx,|ui|{
                if !interactive {ui.disable();}
                crate::motion::popup_entry(ui);
                ui.label("手动保存与自动保存都会更新独立配方。两种方式均不写原片。");
                if let Some(preview)=&self.sync.preview{ui.label(preview);}
                ui.separator();
                if ui.button("独立保存，手动同步").clicked(){choice=Some(sync::Mode::Independent);}
                ui.label("仅在「编辑 → 核对尼康旁文件」中明确确认后才写入旁文件。");
                if ui.button("自动同步已关联的 NEF").clicked(){choice=Some(sync::Mode::Automatic);}
                ui.label("仅对逐张确认关联的 NEF 生效。打开时读入尼康的更改，保存时回写本地更改。可同步的字段因机型而异，冲突时暂停。");
                ui.weak("此处只保存模式，不批量关联已有照片。原旁文件备份保存在当前账户设置目录的 ExposureSync/backups。");
                cancel=ui.button("暂不选择").clicked();
            });
            if let Some(m) = choice {
                let result = self
                    .sync
                    .root
                    .as_deref()
                    .ok_or_else(|| "没有可用设置目录".to_owned())
                    .and_then(|r| sync::set_mode(r, m).map_err(|e| e.to_string()));
                match result {
                    Ok(()) => {
                        self.sync.mode = Some(m);
                        self.status = format!("保存方式已更新 · {}", self.sync.label());
                        open = false;
                    }
                    Err(e) => self.sync.notice = Some(e),
                }
            }
            self.sync.choosing = open && !cancel;
        }
        if let Some(message) = self.sync.notice.clone() {
            let mut close = false;
            egui::Window::new("尼康同步待核对")
                .collapsible(false)
                .default_width(415.)
                .show(ctx, |ui| {
                    crate::motion::popup_entry(ui);
                    ui.label(&message);
                    ui.weak("核对前请保留两边的记录。可通过「编辑 → 核对尼康旁文件」手动处理。");
                    close = ui.button("知道了").clicked();
                });
            if close {
                self.sync.notice = None;
            }
        }
    }
}

//! Optional native satellite windows. The normal NX-style root layout stays unchanged.
use super::*;
use nefkon_core::preferences::MonitorPanel;
pub(super) use nefkon_core::preferences::MonitorRole as Role;
use nefkon_desktop::{self as native, Screen};

#[derive(Default)]
struct Panel {
    open: bool,
    placement: Option<[i32; 4]>,
    rendered: bool,
    check: Option<([i32; 4], std::time::Instant, u8)>,
}
impl Panel {
    fn moving(&self) -> bool {
        self.placement.is_some() || self.check.is_some()
    }

    // Moving to a monitor with a different DPI can cause a second resize after
    // SetWindowPos. Check the actual outer bounds after Windows has handled it.
    fn place(&mut self, ctx: &Context, role: Role) -> bool {
        use std::time::{Duration, Instant};
        if !self.moving() {
            return true;
        }
        let now = Instant::now();
        let (target, attempts) = if let Some(target) = self.placement {
            self.check = None;
            (target, 0)
        } else if let Some((target, due, attempts)) = self.check {
            if now < due {
                ctx.request_repaint_after(due - now);
                return true;
            }
            (target, attempts)
        } else {
            return true;
        };
        let Some(actual) = native::rect(title(role)).filter(|_| self.rendered) else {
            ctx.request_repaint_after(Duration::from_millis(80));
            return true;
        };
        self.placement = None;
        self.check = None;
        if actual.iter().zip(target).all(|(a, b)| a.abs_diff(b) <= 2) {
            return true;
        }
        if attempts >= 3 {
            return false;
        }
        let delay = Duration::from_millis(240);
        self.check = Some((target, now + delay, attempts + 1));
        #[cfg(target_os = "macos")]
        native::move_window(title(role), target);
        #[cfg(not(target_os = "macos"))]
        std::thread::spawn(move || {
            native::move_window(title(role), target);
        });
        ctx.request_repaint_after(delay);
        true
    }
}

#[derive(Default)]
pub(super) struct Desktop {
    panels: [Panel; 3],
    screens: Vec<Screen>,
    checked: Option<std::time::Instant>,
    pending_restore: bool,
    restore_queue: std::collections::VecDeque<MonitorPanel>,
    restore_after: Option<std::time::Instant>,
}
impl Desktop {
    pub(super) fn open(&self, role: Role) -> bool {
        self.panels[index(role)].open
    }
    pub(super) fn split_compare(&self, view: ViewMode) -> bool {
        self.open(Role::Compare) && view == ViewMode::Two
    }
}
const ROLES: [Role; 3] = [Role::Inspector, Role::Browser, Role::Compare];
fn index(role: Role) -> usize {
    match role {
        Role::Inspector => 0,
        Role::Browser => 1,
        Role::Compare => 2,
    }
}
fn title(role: Role) -> &'static str {
    match role {
        Role::Inspector => "NefKon · 独立调整 / 信息",
        Role::Browser => "NefKon · 独立浏览器 / 胶片",
        Role::Compare => "NefKon · 第二张照片",
    }
}
fn caption(role: Role) -> &'static str {
    match role {
        Role::Inspector => "调整 / 信息",
        Role::Browser => "浏览器 / 胶片",
        Role::Compare => "双屏第二张照片",
    }
}
fn clamp_to(rect: [i32; 4], screen: Screen) -> [i32; 4] {
    let [x, y, w, h] = screen.work;
    let rw = rect[2].clamp(200, w.max(200));
    let rh = rect[3].clamp(150, h.max(150));
    [
        rect[0].clamp(x, x + (w - rw).max(0)),
        rect[1].clamp(y, y + (h - rh).max(0)),
        rw,
        rh,
    ]
}
fn intersects(a: [i32; 4], b: [i32; 4]) -> bool {
    a[0] < b[0] + b[2] && a[0] + a[2] > b[0] && a[1] < b[1] + b[3] && a[1] + a[3] > b[1]
}
fn display_for(rect: [i32; 4], screens: &[Screen]) -> Option<usize> {
    let [x, y, w, h] = rect;
    screens
        .iter()
        .enumerate()
        .max_by_key(|(_, s)| {
            let [left, top, width, height] = s.work;
            let dx = ((x + w).min(left + width) - x.max(left)).max(0);
            let dy = ((y + h).min(top + height) - y.max(top)).max(0);
            (i64::from(dx) * i64::from(dy), s.primary)
        })
        .map(|(i, _)| i)
}

fn safe_position(rect: [i32; 4], screens: &[Screen]) -> Option<[i32; 4]> {
    Some(clamp_to(rect, screens[display_for(rect, screens)?]))
}

// Keep the root available for the photo. Group satellite windows on the remaining
// screens, splitting a portrait screen vertically and a landscape screen horizontally.
fn arrange(screens: &[Screen], root: [i32; 4], roles: &[Role]) -> Vec<(Role, [i32; 4])> {
    let Some(main) = display_for(root, screens) else {
        return Vec::new();
    };
    let mut displays: Vec<_> = screens
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != main)
        .map(|(_, s)| *s)
        .collect();
    if displays.is_empty() {
        return Vec::new();
    }
    displays.sort_by_key(|s| (s.work[2] >= s.work[3], s.work[2]));
    let mut groups = vec![Vec::new(); displays.len()];
    for role in [Role::Inspector, Role::Compare, Role::Browser] {
        if !roles.contains(&role) {
            continue;
        }
        let slot = if role == Role::Inspector {
            0
        } else {
            (0..displays.len())
                .max_by_key(|&i| {
                    let [_, _, w, h] = displays[i].work;
                    (
                        std::cmp::Reverse(groups[i].len()),
                        i64::from(w) * i64::from(h),
                        w,
                    )
                })
                .unwrap()
        };
        groups[slot].push(role);
    }
    let mut result = Vec::new();
    for (screen, group) in displays.into_iter().zip(groups) {
        let [x, y, w, h] = screen.work;
        let n = group.len() as i32;
        for (i, role) in group.into_iter().enumerate() {
            let i = i as i32;
            let bounds = if w >= h {
                [x + i * w / n + 8, y + 8, w / n - 16, h - 16]
            } else {
                [x + 8, y + i * h / n + 8, w - 16, h / n - 16]
            };
            result.push((role, clamp_to(bounds, screen)));
        }
    }
    result
}

fn target_rect(role: Role, screen: Screen) -> [i32; 4] {
    let [x, y, w, h] = screen.work;
    // Leave room around the window instead of automatically taking over a monitor.
    let rw = if role == Role::Inspector {
        w.min(650)
    } else {
        (w - 48).clamp(350, 1100)
    };
    let rh = (h - 64).clamp(250, 850);
    clamp_to([x + (w - rw) / 2, y + (h - rh) / 2, rw, rh], screen)
}
impl Workspace {
    pub(super) fn desktop_menu(&mut self, ui: &mut Ui) {
        self.refresh_screens();
        let restore = ui.button("恢复已保存多屏布局");
        if restore.clicked() && components::first_action(ui.ctx(), restore.id) {
            self.monitors.pending_restore = true;
            ui.close();
            ui.ctx().request_repaint();
        }
        ui.menu_button("多显示器工作区", |ui| {
            ui.weak(format!("已检测到 {} 块显示器", self.monitors.screens.len()));
            for role in ROLES {
                let label = format!(
                    "{}{}",
                    if self.monitors.open(role) {
                        "收回"
                    } else {
                        "分离"
                    },
                    caption(role)
                );
                let allowed =
                    role != Role::Compare || self.monitors.open(role) || self.visible.len() >= 2;
                if ui
                    .add_enabled(allowed, egui::Button::new(label))
                    .on_disabled_hover_text("请先打开至少两张照片")
                    .clicked()
                {
                    if self.monitors.open(role) {
                        self.monitors.panels[index(role)] = Panel::default();
                    } else {
                        self.open_monitor_panel(role, None);
                    }
                    ui.close();
                }
            }
            if self.monitors.split_compare(self.current_view()) {
                if let Some(v) = &mut self.compare_view {
                    ui.checkbox(&mut v.linked, "双屏联动缩放与平移");
                }
                if ui.button("第二张照片适窗").clicked() {
                    self.activate_comparison_pane(1);
                    self.fit_view();
                    ui.close();
                }
                if ui.button("第二张照片100%").clicked() {
                    self.activate_comparison_pane(1);
                    self.native_view();
                    ui.close();
                }
            }
            ui.separator();
            let open: Vec<_> = ROLES
                .into_iter()
                .filter(|&role| self.monitors.open(role))
                .collect();
            let ready = self.monitors.restore_after.is_none() && !open.is_empty();
            if ui
                .add_enabled(
                    ready && self.monitors.screens.len() > 1,
                    egui::Button::new("自动排列到副屏"),
                )
                .on_disabled_hover_text("需要副屏和至少一个已分离的窗口")
                .clicked()
            {
                if let Some(root) = native::rect("NefKon   /   影像工作区") {
                    for (role, rect) in arrange(&self.monitors.screens, root, &open) {
                        self.monitors.panels[index(role)].placement = Some(rect);
                    }
                    self.status = format!("已请求将 {} 个独立窗口排列到副屏", open.len());
                    ui.ctx().request_repaint();
                } else {
                    self.status = "未找到主窗口，保留当前布局".into();
                }
                ui.close();
            }
            ui.menu_button("分配窗口到显示器", |ui| {
                for role in ROLES {
                    if self.monitors.open(role) {
                        ui.menu_button(caption(role), |ui| {
                            for (i, screen) in self.monitors.screens.iter().copied().enumerate() {
                                if ui
                                    .button(format!(
                                        "显示器 {} · {}×{}{}",
                                        i + 1,
                                        screen.work[2],
                                        screen.work[3],
                                        if screen.primary { " 主屏" } else { "" }
                                    ))
                                    .clicked()
                                {
                                    self.monitors.panels[index(role)].placement =
                                        Some(target_rect(role, screen));
                                    ui.close();
                                }
                            }
                        });
                    }
                }
                ui.menu_button("主窗口", |ui| {
                    for (i, screen) in self.monitors.screens.iter().copied().enumerate() {
                        if ui
                            .button(format!(
                                "显示器 {} · {}×{}{}",
                                i + 1,
                                screen.work[2],
                                screen.work[3],
                                if screen.primary { " 主屏" } else { "" }
                            ))
                            .clicked()
                        {
                            let [x, y, w, h] = screen.work;
                            native::move_window(
                                "NefKon   /   影像工作区",
                                [x + 12, y + 12, w - 24, h - 24],
                            );
                            ui.close();
                        }
                    }
                });
            });
            if ui
                .add_enabled(ready, egui::Button::new("记住当前多屏布局"))
                .clicked()
            {
                let mut panels = Vec::new();
                for r in ROLES {
                    if self.monitors.open(r)
                        && self.monitors.panels[index(r)].rendered
                        && let Some(rect) = native::rect(title(r))
                    {
                        panels.push(MonitorPanel { role: r, rect });
                    }
                }
                if panels.len() != open.len()
                    || open
                        .iter()
                        .any(|r| self.monitors.panels[index(*r)].moving())
                {
                    self.status = "窗口尚未就绪，未覆盖已保存布局".into();
                } else if let Some(p) = &self.preference_path {
                    self.status = match nefkon_core::preferences::update_monitors(p, panels) {
                        Ok(()) => "多屏布局已保存".into(),
                        Err(e) => format!("布局保存失败：{e}"),
                    };
                }
                ui.close();
            }
            let restore = ui.button("恢复上次多屏布局");
            if restore.clicked() && components::first_action(ui.ctx(), restore.id) {
                self.monitors.pending_restore = true;
                ui.close();
                ui.ctx().request_repaint();
            }
            if ui.button("全部收回主窗口").clicked() {
                self.monitors.restore_after = None;
                self.monitors.restore_queue.clear();
                self.monitors.panels = Default::default();
                ui.close();
            }
        });
    }
    fn refresh_screens(&mut self) {
        let now = std::time::Instant::now();
        if self
            .monitors
            .checked
            .is_some_and(|t| now.duration_since(t).as_secs_f32() < 2.)
        {
            return;
        }
        self.monitors.checked = Some(now);
        let screens = native::screens();
        if screens != self.monitors.screens {
            self.monitors.screens = screens;
            // If the OS did not relocate a disconnected window, move it onto a surviving display.
            for r in ROLES {
                if self.monitors.open(r)
                    && let Some(rect) = native::rect(title(r))
                    && !self
                        .monitors
                        .screens
                        .iter()
                        .any(|s| intersects([rect[0], rect[1], rect[2], 24], s.work))
                {
                    self.monitors.panels[index(r)].placement =
                        safe_position(rect, &self.monitors.screens);
                }
            }
        }
    }
    fn open_monitor_panel(&mut self, role: Role, restore: Option<[i32; 4]>) {
        self.refresh_screens();
        if role == Role::Compare {
            if self.visible.len() < 2 {
                self.status = "需要至少两张照片才能双屏比较".into();
                return;
            }
            self.set_view(ViewMode::Two);
        } else if role == Role::Browser && self.grid {
            self.set_view(ViewMode::Single);
        }
        let p = &mut self.monitors.panels[index(role)];
        p.open = true;
        p.placement = restore.and_then(|r| safe_position(r, &self.monitors.screens));
        // New windows start as movable native windows, not maximized/auto-activated.
        // Explicitly select a screen from each satellite toolbar.
    }
    pub(super) fn queue_restore(&mut self) {
        self.monitors.pending_restore = true;
    }
    fn restore_monitor_layout(&mut self, ctx: &Context) {
        match self
            .preference_path
            .as_ref()
            .map(|p| nefkon_core::preferences::load(p))
        {
            Some(Ok(saved)) => {
                let saved = saved.monitor_panels;
                let n = saved.len();
                if n > 0 {
                    self.monitors.panels = Default::default();
                    self.monitors.restore_queue = saved.into();
                    self.monitors.restore_after =
                        Some(std::time::Instant::now() + std::time::Duration::from_millis(500));
                    self.status = format!("恢复 {n} 个独立窗口中");
                    ctx.request_repaint_after(std::time::Duration::from_millis(500));
                    ctx.request_repaint();
                } else {
                    self.status = "尚未保存多屏布局".into();
                }
            }
            Some(Err(e)) => self.status = format!("多屏布局读取失败：{e}"),
            None => self.status = "未配置独立设置路径".into(),
        }
    }
    pub(super) fn desktop_windows(&mut self, ctx: &Context) {
        if std::mem::take(&mut self.monitors.pending_restore) {
            self.restore_monitor_layout(ctx);
        }
        if let Some(when) = self.monitors.restore_after {
            if std::time::Instant::now() >= when {
                let needs_gallery = self
                    .monitors
                    .restore_queue
                    .front()
                    .is_some_and(|p| p.role == Role::Compare);
                if needs_gallery && self.browser.scanning() {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                } else if let Some(p) = self.monitors.restore_queue.pop_front() {
                    self.open_monitor_panel(p.role, Some(p.rect));
                    if self.monitors.restore_queue.is_empty() {
                        let count = ROLES.into_iter().filter(|&r| self.monitors.open(r)).count();
                        self.status = if needs_gallery && !self.monitors.open(Role::Compare) {
                            format!("已恢复 {count} 个窗口，双屏比较需要至少两张照片")
                        } else {
                            format!("已恢复 {count} 个独立窗口")
                        };
                    }
                }
                self.monitors.restore_after = (!self.monitors.restore_queue.is_empty())
                    .then(|| std::time::Instant::now() + std::time::Duration::from_millis(900));
            }
            if self.monitors.restore_after.is_some() {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        if !ROLES.into_iter().any(|r| self.monitors.open(r)) {
            return;
        }
        self.refresh_screens();
        ctx.request_repaint_after(std::time::Duration::from_secs(2));
        for role in ROLES {
            if !self.monitors.open(role) {
                continue;
            }
            if !self.monitors.panels[index(role)].place(ctx, role) {
                self.status = format!("{}未能完全适配目标显示器，请检查窗口位置", caption(role));
            }
            let vp = egui::ViewportId::from_hash_of(("desktop-panel", index(role)));
            let builder = egui::ViewportBuilder::default()
                .with_title(title(role))
                .with_active(false)
                .with_inner_size(if role == Role::Inspector {
                    [460., 620.]
                } else {
                    [820., 600.]
                })
                .with_min_inner_size([280., 200.]);
            let mut close = false;
            ctx.show_viewport_immediate(vp, builder, |child, class| {
                if class == egui::ViewportClass::Embedded {
                    close = true;
                    return;
                }
                if child.input(|i| i.viewport().close_requested()) {
                    close = true;
                    return;
                }
                egui::TopBottomPanel::top("satellite-tools")
                    .frame(egui::Frame::new().fill(PANEL).inner_margin(5))
                    .show(child, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("收回主窗口").clicked() {
                                close = true;
                            }
                            ui.menu_button("放到显示器", |ui| {
                                for (i, screen) in self.monitors.screens.iter().copied().enumerate()
                                {
                                    let name = format!(
                                        "显示器 {} · {}×{}{}",
                                        i + 1,
                                        screen.work[2],
                                        screen.work[3],
                                        if screen.primary { " 主屏" } else { "" }
                                    );
                                    if ui.button(name).clicked() {
                                        self.monitors.panels[index(role)].placement =
                                            Some(target_rect(role, screen));
                                        ui.close();
                                    }
                                }
                            });
                            if role == Role::Browser {
                                self.gallery_ui.menu(ui);
                                ui.weak(format!(
                                    "{} 项 / {} 个文件",
                                    self.visible.len(),
                                    self.files.len()
                                ));
                            }
                            if role == Role::Compare {
                                if self.current_view() != ViewMode::Two {
                                    if ui.button("恢复双屏比较").clicked() {
                                        self.set_view(ViewMode::Two);
                                    }
                                } else {
                                    if ui.button("第二张适窗").clicked() {
                                        self.activate_comparison_pane(1);
                                        self.fit_view();
                                    }
                                    if ui.button("第二张100%").clicked() {
                                        self.activate_comparison_pane(1);
                                        self.native_view();
                                    }
                                    if let Some(v) = &mut self.compare_view {
                                        ui.checkbox(&mut v.linked, "联动两屏缩放");
                                    }
                                }
                            }
                        });
                    });
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::new()
                            .fill(if role == Role::Compare { INK } else { PANEL })
                            .inner_margin(4),
                    )
                    .show(child, |ui| match role {
                        Role::Inspector => {
                            if components::modern(child)
                                && !child.wants_keyboard_input()
                                && child
                                    .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::F))
                            {
                                self.locate_tool(child, "");
                            }
                            if let Some(p) = &self.selected {
                                ui.label(format!("当前照片：{}", name(p)));
                            }
                            self.inspector_ui(ui);
                        }
                        Role::Browser => {
                            self.gallery_keys(child, true);
                            let nav = ui.available_width() > 530.;
                            if nav {
                                let w = (ui.available_width() * 0.3).clamp(160., 260.);
                                ui.horizontal_top(|ui| {
                                    ui.allocate_ui_with_layout(
                                        vec2(w, ui.available_height()),
                                        egui::Layout::top_down(egui::Align::Min),
                                        |ui| self.navigation(ui),
                                    );
                                    ui.separator();
                                    ui.allocate_ui_with_layout(
                                        vec2(ui.available_width(), ui.available_height()),
                                        egui::Layout::top_down(egui::Align::Min),
                                        |ui| self.browser_panel(ui),
                                    );
                                });
                            } else {
                                self.browser_panel(ui);
                            }
                        }
                        Role::Compare => {
                            if self.current_view() == ViewMode::Two {
                                self.compare_area(ui, Some(1));
                            } else {
                                ui.centered_and_justified(|ui| {
                                    ui.label("请选择两张图像进行双屏对比。")
                                });
                            }
                        }
                    });
            });
            self.monitors.panels[index(role)].rendered = true;
            if close {
                self.monitors.panels[index(role)] = Panel::default();
                ctx.request_repaint();
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arrange_uses_auxiliary_work_areas_without_overlap() {
        let root = Screen {
            work: [0, 40, 2560, 1400],
            primary: true,
        };
        let left = Screen {
            work: [-1350, 56, 1350, 2360],
            primary: false,
        };
        let right = Screen {
            work: [3200, 510, 1920, 1160],
            primary: false,
        };
        for screens in [
            &[left, root, right][..],
            &[root, left][..],
            &[root, right][..],
        ] {
            let result = arrange(screens, root.work, &ROLES);
            assert_eq!(result.len(), 3);
            for (i, (_, rect)) in result.iter().enumerate() {
                assert!(!intersects(*rect, root.work));
                assert_eq!(safe_position(*rect, screens), Some(*rect));
                assert!(result[..i].iter().all(|(_, r)| !intersects(*r, *rect)));
            }
        }
        assert!(arrange(&[root], root.work, &ROLES).is_empty());
        assert_eq!(display_for([3660, 200, 920, 520], &[root, right]), Some(1));
    }

    #[test]
    fn restore_negative_coordinates_and_disconnect() {
        let primary = Screen {
            work: [0, 30, 2048, 1120],
            primary: true,
        };
        let left = Screen {
            work: [-1080, 45, 1080, 1888],
            primary: false,
        };
        let rect = [-1000, 100, 500, 700];
        assert_eq!(safe_position(rect, &[primary, left]), Some(rect));
        let recovered = safe_position(rect, &[primary]).unwrap();
        assert!(recovered[0] >= 0 && recovered[1] >= 30);
    }
}

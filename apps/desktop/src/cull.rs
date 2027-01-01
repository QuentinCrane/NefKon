//! Optional capture-time culling flow, independent from the normal Nikon-style workspace.
use super::*;
mod history;
use history::{Operation, Records, Timeline};
use std::sync::mpsc::{self, Receiver};

#[derive(Clone)]
struct Shot {
    path: PathBuf,
    camera: String,
    ticks: Option<i64>,
}
fn timestamp(time: &str, fraction: &str) -> Option<i64> {
    let v: Vec<i64> = time
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .map(str::parse)
        .collect::<std::result::Result<_, _>>()
        .ok()?;
    let [y, m, d, h, min, s] = v[..] else {
        return None;
    };
    if !(1900..=2200).contains(&y)
        || !(1..=12).contains(&m)
        || !(1..=31).contains(&d)
        || !(0..=23).contains(&h)
        || !(0..=59).contains(&min)
        || !(0..=59).contains(&s)
    {
        return None;
    }
    let leap = |y: i64| y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let months = [
        31,
        if leap(y) { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if d > months[m as usize - 1] {
        return None;
    }
    let days = (1900..y)
        .map(|y| if leap(y) { 366 } else { 365 })
        .sum::<i64>()
        + months[..m as usize - 1].iter().sum::<i64>()
        + d
        - 1;
    let sub = fraction
        .chars()
        .filter(|c| c.is_ascii_digit())
        .chain("000".chars())
        .take(3)
        .collect::<String>()
        .parse::<i64>()
        .ok()?;
    Some((((days * 24 + h) * 60 + min) * 60 + s) * 1000 + sub)
}
fn groups(shots: &[Shot], gap: i64) -> Vec<Vec<PathBuf>> {
    let mut rows: Vec<_> = shots.iter().collect();
    rows.sort_by(|a, b| {
        a.path
            .parent()
            .cmp(&b.path.parent())
            .then(a.camera.cmp(&b.camera))
            .then(a.ticks.cmp(&b.ticks))
            .then(a.path.cmp(&b.path))
    });
    let mut out: Vec<Vec<PathBuf>> = Vec::new();
    let mut prev: Option<&Shot> = None;
    for s in rows {
        let adjacent = prev.is_some_and(|p| {
            p.path.parent() == s.path.parent()
                && p.camera == s.camera
                && !s.camera.is_empty()
                && p.ticks
                    .zip(s.ticks)
                    .is_some_and(|(a, b)| b - a <= gap * 1000)
        });
        if !adjacent {
            out.push(Vec::new());
        }
        out.last_mut().unwrap().push(s.path.clone());
        prev = Some(s);
    }
    out
}
pub(super) struct Session {
    rx: Option<Receiver<Vec<Shot>>>,
    shots: Vec<Shot>,
    groups: Vec<Vec<PathBuf>>,
    group: usize,
    page: usize,
    pinned: Option<PathBuf>,
    selections: Vec<PathBuf>,
    gap: i64,
    manual: bool,
    fields: [bool; 6],
    values: [f32; 6],
    relative: bool,
    status: String,
    timeline: Timeline,
    return_view: ViewMode,
}
fn adjustment(mut e: Edits, fields: [bool; 6], values: [f32; 6], relative: bool) -> Edits {
    if fields[0] {
        e.disabled_groups &= !4;
    }
    for (i, ((enabled, n), v)) in fields
        .into_iter()
        .zip(values)
        .zip([
            &mut e.ev,
            &mut e.shadows,
            &mut e.highlights,
            &mut e.contrast,
            &mut e.warmth,
            &mut e.tint,
        ])
        .enumerate()
    {
        if enabled {
            let (n, limit) = if i == 0 { (n, 5.) } else { (n / 100., 1.) };
            *v = (if relative { *v + n } else { n }).clamp(-limit, limit);
        }
    }
    e
}
fn comparison_order(group: &[PathBuf], pinned: Option<&Path>) -> (Vec<PathBuf>, usize) {
    let Some(p) = pinned.filter(|p| group.iter().any(|v| v == p)) else {
        return (group.to_vec(), 4);
    };
    let mut order = vec![p.to_path_buf()];
    order.extend(group.iter().filter(|v| *v != p).cloned());
    (order, 3)
}
fn comparison_page(order: &[PathBuf], capacity: usize, page: usize) -> Vec<PathBuf> {
    let fixed = usize::from(capacity == 3);
    order
        .iter()
        .take(fixed)
        .chain(order.iter().skip(fixed + page * capacity).take(capacity))
        .cloned()
        .collect()
}

// Repeated paths (especially the fixed candidate) retain their own independent
// viewport. A new path inherits its slot's viewport; linked comparisons always
// inherit the active viewport, irrespective of slot or page size.
type PreviousComparison = (bool, Vec<(Option<PathBuf>, PaneView)>, usize);
fn carry_viewport(
    prior: Option<&PreviousComparison>,
    slot: usize,
    path: Option<&Path>,
) -> PaneView {
    let Some((linked, entries, active)) = prior else {
        return PaneView::default();
    };
    let active_view = entries[*active].1;
    if *linked {
        return active_view;
    }
    path.and_then(|path| entries.iter().find(|(old, _)| old.as_deref() == Some(path)))
        .or_else(|| entries.get(slot))
        .map(|(_, view)| *view)
        .unwrap_or(active_view)
}
fn promotion_page(group: &[PathBuf], new: &Path, old: &Path) -> usize {
    let (order, capacity) = comparison_order(group, Some(new));
    order
        .iter()
        .position(|p| p == old)
        .and_then(|i| i.checked_sub(1))
        .map(|i| i / capacity)
        .unwrap_or(0)
}

impl Workspace {
    pub(super) fn open_culling(&mut self, ctx: &Context) {
        if self.culling.is_some() {
            return;
        }
        let paths: Vec<_> = self
            .visible
            .iter()
            .map(|v| v.path.clone())
            .filter(|p| decode::is_raw(p))
            .collect();
        let selected: Vec<_> = self
            .marked_paths()
            .into_iter()
            .filter(|p| decode::is_raw(p))
            .collect();
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let rows = paths
                .into_iter()
                .map(|path| {
                    let meta = nefkon_core::photo::read(&path).ok();
                    let (camera, ticks) = meta
                        .map(|m| {
                            (
                                format!("{} {}", m.make, m.model).trim().to_owned(),
                                timestamp(&m.time, &m.subsecond),
                            )
                        })
                        .unwrap_or_default();
                    Shot {
                        path,
                        camera,
                        ticks,
                    }
                })
                .collect();
            let _ = tx.send(rows);
            ctx.request_repaint();
        });
        let manual = selected.len() > 1;
        self.culling = Some(Session {
            rx: Some(rx),
            shots: Vec::new(),
            groups: if manual {
                vec![selected.clone()]
            } else {
                Vec::new()
            },
            group: 0,
            page: 0,
            pinned: None,
            selections: selected,
            gap: 2,
            manual,
            fields: [true, false, false, false, false, false],
            values: [0.; 6],
            relative: true,
            status: String::new(),
            timeline: Timeline::default(),
            return_view: self.current_view(),
        });
    }
    fn cull_show(&mut self, group: &[PathBuf], page: usize, pinned: Option<&Path>) {
        let (order, capacity) = comparison_order(group, pinned);
        let items = comparison_page(&order, capacity, page);
        if items.is_empty() {
            return;
        }
        // A burst is compared at the same optical detail across pages. Preserve the
        // linked viewport (or the individual slot viewport when unlinked) instead
        // of reconstructing every pane at fit-to-window.
        let prior = self
            .compare_view
            .as_ref()
            .filter(|v| matches!(v.kind, ViewMode::Two | ViewMode::Four))
            .map(|v| {
                let mut positions: Vec<_> =
                    v.panes.iter().map(|p| (p.path.clone(), p.view)).collect();
                positions[v.active].1.native = self.native_zoom;
                positions[v.active].1.zoom = self.zoom;
                (v.linked, positions, v.active)
            });
        self.set_view(ViewMode::Single);
        self.marked.clear();
        if items.len() == 1 {
            self.select(Some(items[0].clone()));
            return;
        }
        let mode = if items.len() > 2 {
            ViewMode::Four
        } else {
            ViewMode::Two
        };
        self.set_view(mode);
        if let Some(view) = &mut self.compare_view {
            if let Some((linked, _, _)) = &prior {
                view.linked = *linked;
            }
            for (i, p) in view.panes.iter_mut().enumerate() {
                let path = items.get(i).cloned();
                let position = carry_viewport(prior.as_ref(), i, path.as_deref());
                *p = ComparePane::for_path(path);
                p.view = position;
            }
            view.active = usize::from(capacity == 3);
        }
        let active = usize::from(capacity == 3);
        self.select(Some(items[active].clone()));
    }
    pub(super) fn culling_window(&mut self, ctx: &Context) {
        let Some(mut s) = self.culling.take() else {
            return;
        };
        if s.rx.as_ref().is_some_and(|r| match r.try_recv() {
            Ok(rows) => {
                s.shots = rows;
                true
            }
            Err(mpsc::TryRecvError::Disconnected) => true,
            Err(mpsc::TryRecvError::Empty) => false,
        }) {
            s.rx = None;
            if !s.manual {
                s.groups = groups(&s.shots, s.gap);
                s.group = s
                    .groups
                    .iter()
                    .position(|g| self.selected.as_ref().is_some_and(|p| g.contains(p)))
                    .unwrap_or(0);
                s.page = 0;
            }
        }
        // Folder/album replacement closes this session at the navigation entry.
        let mut open = true;
        egui::Window::new("连拍审片 · 独立工作台").open(&mut open).default_width(330.).default_pos(egui::pos2(28.,100.)).resizable(true).show(ctx,|ui|{
                crate::motion::popup_entry(ui);
            ui.weak("先统一微调，再逐张比较与标记；不会删除任何原片。");
            if s.rx.is_some(){ui.spinner();ui.label("读取拍摄时间…");}
            ui.horizontal_wrapped(|ui|{
                if ui.selectable_label(!s.manual,"拍摄时间分组").clicked(){
                    s.manual=false;s.groups=groups(&s.shots,s.gap);s.group=0;s.page=0;s.pinned=None;
                }
                if ui.add_enabled(s.selections.len()>1,egui::Button::new("手选组（进入时多选）")).clicked(){
                    s.manual=true;s.groups=vec![s.selections.clone()];s.group=0;s.page=0;s.pinned=None;
                }
            });
            if !s.manual{
                if ui.add(egui::Slider::new(&mut s.gap,1..=30).text("相邻间隔（秒）")).changed(){s.groups=groups(&s.shots,s.gap);s.group=0;s.page=0;s.pinned=None;}
                ui.weak("同目录、机型及原始拍摄时间近邻；不是图像内容或原厂连拍识别。时间缺失单独成组。");
            }
            ui.horizontal(|ui|{
                if ui.add_enabled(s.group>0,egui::Button::new("上一组")).clicked(){s.group-=1;s.page=0;s.pinned=None;self.cull_show(&s.groups[s.group],0,None);}
                ui.label(format!("组 {} / {}",if s.groups.is_empty(){0}else{s.group+1},s.groups.len()));
                if ui.add_enabled(s.group+1<s.groups.len(),egui::Button::new("下一组")).clicked(){s.group+=1;s.page=0;s.pinned=None;self.cull_show(&s.groups[s.group],0,None);}
            });
            let Some(g)=s.groups.get(s.group) else {return};
            let ratings:Vec<_>=g.iter().map(|p|self.edits.get(p).copied().unwrap_or_default().rating).collect();
            ui.label(format!("本组 {} 张 · 保留 {} · 待删除 {} · 未决定 {}",g.len(),ratings.iter().filter(|&&r|r>0).count(),ratings.iter().filter(|&&r|r<0).count(),ratings.iter().filter(|&&r|r==0).count()));
            ui.horizontal_wrapped(|ui|{
                if let Some(pin)=s.pinned.as_ref(){
                    ui.label(format!("固定：{}",name(pin)));
                    if let Some(current)=self.selected.clone().filter(|p|p!=pin&&g.contains(p))
                        && ui.button("将当前换为固定候选").clicked(){
                        s.page=promotion_page(g,&current,pin);s.pinned=Some(current);
                        self.cull_show(g,s.page,s.pinned.as_deref());
                    }
                    if ui.button("取消固定本组").clicked(){s.pinned=None;s.page=0;self.cull_show(g,0,None);}
                }else if ui.add_enabled(g.len()>1 && self.selected.as_ref().is_some_and(|p|g.contains(p)),egui::Button::new("跨批固定当前照片")).clicked(){
                    s.pinned=self.selected.clone();s.page=0;self.cull_show(g,0,s.pinned.as_deref());
                }
            });
            let (order,capacity)=comparison_order(g,s.pinned.as_deref());
            let fixed=usize::from(capacity==3);
            let pages=(g.len()-fixed).div_ceil(capacity);
            ui.horizontal_wrapped(|ui|{
                if ui.add_enabled(s.page>0,egui::Button::new("上一批")).clicked(){s.page-=1;self.cull_show(g,s.page,s.pinned.as_deref());}
                if ui.button("比较本批").clicked(){self.cull_show(g,s.page,s.pinned.as_deref());}
                if ui.add_enabled(s.page+1<pages,egui::Button::new("下一批")).clicked(){s.page+=1;self.cull_show(g,s.page,s.pinned.as_deref());}
                ui.label(format!("批 {} / {}",s.page+1,pages));
            });
            if let Some(view)=self.compare_view.as_mut().filter(|view|matches!(view.kind,ViewMode::Two|ViewMode::Four)){
                ui.checkbox(&mut view.linked,"本批联动缩放和平移");
            }
            ui.separator();ui.strong("1. 整组统一微调");
            ui.horizontal(|ui|{ui.selectable_value(&mut s.relative,true,"相对增量");ui.selectable_value(&mut s.relative,false,"同一绝对值");});
            for (i,(title,range)) in [("后期曝光",-2.0..=2.0),("阴影",-100.0..=100.0),("亮部",-100.0..=100.0),("对比度",-100.0..=100.0),("冷暖",-100.0..=100.0),("色调",-100.0..=100.0)].into_iter().enumerate(){
                ui.horizontal(|ui|{
                    ui.checkbox(&mut s.fields[i],title);
                    let r=ui.add_enabled(s.fields[i],egui::Slider::new(&mut s.values[i],range).step_by(if i==0{0.01}else{1.0}).fixed_decimals(if i==0{2}else{0}));
                    r.widget_info(||egui::WidgetInfo::slider(s.fields[i],f64::from(s.values[i]),format!("整组{title}")));
                });
            }
            let (undo,redo)=s.timeline.available(g);
            let can_apply=s.fields.iter().any(|&v|v)&&(!s.relative||s.values.iter().zip(s.fields).any(|(v,en)|en&&v.abs()>0.0001));
            let mut op=None;
            ui.horizontal_wrapped(|ui|{
                if ui.add_enabled(can_apply,egui::Button::new("应用整组微调")).clicked(){
                    op=Some(Operation::Apply{fields:s.fields,values:s.values,relative:s.relative});
                }
                if ui.add_enabled(undo,egui::Button::new("撤销整组微调")).clicked(){op=Some(Operation::Undo);}
                if ui.add_enabled(redo,egui::Button::new("重做整组微调")).clicked(){op=Some(Operation::Redo);}
            });
            if let Some(op)=op{
                let label=match op{Operation::Apply{..}=>"已更新",Operation::Undo=>"已撤销",Operation::Redo=>"已重做"};
                let reset=s.relative && matches!(op,Operation::Apply{..});
                let records=Records{edits:&mut self.edits,snapshots:&self.snapshots,history:&mut self.history,dirty:&mut self.dirty};
                match s.timeline.run(g,op,records){
                    Ok(0)=>s.status="本组没有需要修改的照片".into(),
                    Ok(n)=>{
                        self.changed=std::time::Instant::now();
                        self.save_error=false;
                        self.request();
                        ctx.request_repaint_after(std::time::Duration::from_millis(450));
                        s.status=format!("{label} {n} / {} 张的整组微调，保留其他调整与评级。",g.len());
                        if reset{s.values=[0.;6];}
                    }
                    Err(e)=>s.status=format!("整组未改动 · {e}"),
                }
            }
            ui.separator();ui.strong("2. 逐张判断（保留为至少一星）");
            let active=self.selected.clone().filter(|p|g.contains(p));
            if let Some(path)=active{
                ui.label(format!("当前：{}",name(&path)));
                let before=self.edits.get(&path).copied().unwrap_or_default();
                ui.horizontal_wrapped(|ui|{
                    for (title,rating) in [("保留并前进",before.rating.max(1)),("待删除并前进",-1),("取消标记",0)]{
                        if ui.add_enabled(rating!=-1||!before.protected,egui::Button::new(title)).clicked(){
                            let mut after=before;after.rating=rating;
                            if after!=before{
                                self.history.entry(path.clone()).or_default().push(before,false);
                                self.edits.insert(path.clone(),after);self.dirty.insert(path.clone());
                                self.changed=std::time::Instant::now();self.save_error=false;
                                ctx.request_repaint_after(std::time::Duration::from_millis(450));
                            }
                            if rating!=0&&let Some(next)=order.iter().position(|p|p==&path).and_then(|i|order.get(if fixed==1 && i==0 {1+s.page*capacity} else {i+1})).cloned(){
                                let i=order.iter().position(|p|p==&next).unwrap()-fixed;
                                if i/capacity!=s.page{s.page=i/capacity;self.cull_show(g,s.page,s.pinned.as_deref());}
                                else if let Some(pane)=self.compare_view.as_ref().and_then(|v|v.panes.iter().position(|p|p.path.as_ref()==Some(&next))){self.activate_comparison_pane(pane);}
                                else{self.select(Some(next));}
                            }
                        }
                    }
                });
            }else{ui.weak("先打开本批，点击想判断的图片。");}
            if !s.status.is_empty(){ui.label(&s.status);}
        });
        if open {
            self.culling = Some(s);
        } else {
            self.set_view(s.return_view);
            self.refresh();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pinned_photo_stays_first_across_pages_without_duplicates() {
        let group = ["a", "b", "c", "d", "e", "f"].map(PathBuf::from);
        let (order, size) = comparison_order(&group, Some(&group[2]));
        assert_eq!(
            comparison_page(&order, size, 0),
            ["c", "a", "b", "d"].map(PathBuf::from)
        );
        assert_eq!(
            comparison_page(&order, size, 1),
            ["c", "e", "f"].map(PathBuf::from)
        );
        assert_eq!(
            comparison_order(&group, Some(Path::new("unknown"))),
            (group.to_vec(), 4)
        );
    }
    #[test]
    fn burst_viewports_follow_linked_or_path_and_slot_independently() {
        let pin = PaneView {
            native: true,
            zoom: 1.,
            offset: vec2(0.1, -0.1),
            anchor: None,
        };
        let second = PaneView {
            native: false,
            zoom: 1.5,
            offset: vec2(-0.2, 0.3),
            anchor: None,
        };
        let old = vec![
            (Some(PathBuf::from("a")), pin),
            (Some(PathBuf::from("b")), second),
        ];
        let prior = (false, old.clone(), 1);
        assert_eq!(
            carry_viewport(Some(&prior), 0, Some(Path::new("b"))),
            second
        );
        assert_eq!(
            carry_viewport(Some(&prior), 1, Some(Path::new("c"))),
            second
        );
        assert_eq!(carry_viewport(Some(&prior), 2, Some(Path::new("a"))), pin);
        assert_eq!(
            carry_viewport(Some(&(true, old, 0)), 1, Some(Path::new("z"))),
            pin
        );
    }
    #[test]
    fn promoting_a_new_candidate_brings_the_former_candidate_back_into_view() {
        let group = ["a", "b", "c", "d", "e", "f", "g", "h"].map(PathBuf::from);
        let page = promotion_page(&group, Path::new("e"), Path::new("a"));
        let (order, capacity) = comparison_order(&group, Some(Path::new("e")));
        assert_eq!(comparison_page(&order, capacity, page)[0], Path::new("e"));
        assert!(comparison_page(&order, capacity, page).contains(&PathBuf::from("a")));
    }
    #[test]
    fn batch_white_balance_preserves_presets_and_clamps() {
        let e = Edits {
            warmth: 0.9,
            tint: -0.3,
            wb_preset: 2,
            ..Default::default()
        };
        let fields = [false, false, false, false, true, true];
        let delta = [0., 0., 0., 0., 25., -80.];
        assert_eq!(
            adjustment(e, fields, delta, true),
            Edits {
                warmth: 1.,
                tint: -1.,
                ..e
            }
        );
        assert_eq!(
            adjustment(e, fields, delta, false),
            Edits {
                warmth: 0.25,
                tint: -0.8,
                ..e
            }
        );
    }
    #[test]
    fn time_grouping() {
        let shot = |p: &str, t: &str| Shot {
            path: PathBuf::from(p),
            camera: "Z30".into(),
            ticks: timestamp(t, "10"),
        };
        let rows = [
            shot("a", "2026:12:24 23:59:59"),
            shot("b", "2026:12:25 00:00:00"),
            shot("c", "2026:12:25 00:00:07"),
            shot("d", "unknown"),
        ];
        assert_eq!(
            groups(&rows, 2).iter().map(Vec::len).collect::<Vec<_>>(),
            [1, 2, 1]
        );
    }
    #[test]
    fn relative_edits_preserve_review_and_other_fields() {
        let e = Edits {
            ev: 4.9,
            rating: 4,
            label: 9,
            protected: true,
            saturation: 0.2,
            ..Default::default()
        };
        let a = adjustment(
            e,
            [true, false, false, false, false, false],
            [0.5, 1., 1., 1., 1., 1.],
            true,
        );
        assert_eq!(a, Edits { ev: 5., ..e });
    }
}

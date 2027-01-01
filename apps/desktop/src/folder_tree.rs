//! The tree can browse other branches without changing the active photo directory.
use crate::{ACCENT, components, motion, name};
use eframe::egui::{self, Color32, Context, Ui, vec2};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
};

type Listing = Result<Vec<PathBuf>, String>;

fn list(path: &Path) -> Listing {
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(path)
        .map_err(|error| error.to_string())?
        .flatten()
    {
        if nefkon_core::catalog::is_dot_hidden_name(&entry.file_name()) {
            continue;
        }
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            paths.push(entry.path());
        }
    }
    paths.sort_by_cached_key(|path| {
        (
            name(path).to_lowercase(),
            path.file_name().map(ToOwned::to_owned),
        )
    });
    Ok(paths)
}

#[derive(Default)]
struct Branches {
    expanded: HashSet<PathBuf>,
    listings: HashMap<PathBuf, Listing>,
    rows: Vec<(PathBuf, usize)>,
}

impl Branches {
    // Keep a direct route to the active folder even when an ancestor cannot be enumerated.
    fn rebuild(&mut self, current: &Path) {
        self.rows.clear();
        let Some(root) = current
            .ancestors()
            .last()
            .filter(|p| !p.as_os_str().is_empty())
        else {
            return;
        };
        let mut pending = vec![(root.to_owned(), 0)];
        while let Some((path, depth)) = pending.pop() {
            if self.expanded.contains(&path) {
                let children = self.listings.get(&path).and_then(|r| r.as_ref().ok());
                let mut next = current
                    .strip_prefix(&path)
                    .ok()
                    .and_then(|suffix| suffix.components().next())
                    .map(|part| path.join(part));
                for child in children.into_iter().flatten().rev() {
                    if next.as_ref() == Some(child) {
                        next = None;
                    }
                    pending.push((child.clone(), depth + 1));
                }
                if let Some(child) = next {
                    pending.push((child, depth + 1));
                }
            }
            self.rows.push((path, depth));
        }
    }
}

pub struct FolderTree {
    branches: Branches,
    browsing: Option<PathBuf>,
    drives: u32,
    checked_drives: std::time::Instant,
    requests: Sender<PathBuf>,
    results: Receiver<(PathBuf, Listing)>,
    loading: HashSet<PathBuf>,
    reveal: bool,
    viewport_height: f32,
}

fn drive_roots(mask: u32) -> impl Iterator<Item = PathBuf> {
    (b'A'..=b'Z')
        .filter(move |c| mask & (1 << (c - b'A')) != 0)
        .map(|c| PathBuf::from(format!("{}:\\", char::from(c))))
}

const HEIGHT: f32 = 23.;

impl FolderTree {
    pub fn new(ctx: &Context) -> Self {
        let (requests, work) = mpsc::channel::<PathBuf>();
        let (send, results) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            while let Ok(path) = work.recv() {
                let result = list(&path);
                if send.send((path, result)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self {
            branches: Branches::default(),
            browsing: None,
            drives: nefkon_desktop::drive_letters(),
            checked_drives: std::time::Instant::now(),
            requests,
            results,
            loading: HashSet::new(),
            reveal: false,
            viewport_height: 0.,
        }
    }

    fn expand(&mut self, path: &Path) {
        self.branches.expanded.insert(path.to_owned());
        if self.loading.insert(path.to_owned()) {
            let _ = self.requests.send(path.to_owned());
        }
    }

    pub fn select(&mut self, current: &Path) {
        self.browsing = None;
        for path in current.ancestors() {
            if !self.branches.expanded.contains(path)
                || path == current
                || Some(path) == current.parent()
            {
                self.expand(path);
            }
        }
        self.branches.rebuild(current);
        self.reveal = true;
    }

    fn poll(&mut self, current: &Path) {
        let mut changed = false;
        for (path, listing) in self.results.try_iter() {
            self.loading.remove(&path);
            self.reveal |= current.starts_with(&path) && self.branches.expanded.contains(&path);
            self.branches.listings.insert(path, listing);
            changed = true;
        }
        if changed {
            self.branches
                .rebuild(self.browsing.as_deref().unwrap_or(current));
        }
    }

    // Share the background listing with the tree even when the navigation pane is hidden.
    pub fn film_folders(&mut self, ui: &mut Ui, current: &Path, side: f32) -> Option<PathBuf> {
        self.poll(current);
        let children = self.branches.listings.get(current)?.as_ref().ok()?;
        let mut open = None;
        egui::ScrollArea::vertical()
            .id_salt(("film-folders", current))
            .show_rows(ui, side + 92., children.len(), |ui, visible| {
                for index in visible {
                    let path = &children[index];
                    let (rect, r) = ui.allocate_exact_size(
                        vec2(ui.available_width(), side + 92.),
                        egui::Sense::click(),
                    );
                    r.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            ui.is_enabled(),
                            format!("胶片文件夹 {}", name(path)),
                        )
                    });
                    if r.clicked() {
                        open = Some(path.clone());
                    }
                    let p = ui.painter_at(rect);
                    let frame =
                        egui::Rect::from_min_size(rect.min + vec2(30.5, 18.5), vec2(side, side));
                    let hover = motion::bounded_progress(
                        ui.ctx(),
                        egui::Id::new(("film-folder-feedback", ui.ctx().viewport_id())),
                        r.id,
                        r.hovered() || r.has_focus(),
                        motion::Token::Hover,
                    );
                    let resting = if index == 0 {
                        Color32::WHITE
                    } else {
                        Color32::TRANSPARENT
                    };
                    if index == 0 || hover > 0.001 {
                        p.rect_stroke(
                            frame,
                            0.,
                            (2.6, motion::color(resting, ACCENT, hover)),
                            egui::StrokeKind::Inside,
                        );
                    }
                    let at = |x, y| frame.min + vec2(x, y) * side;
                    let back = Color32::from_rgb(246, 178, 21);
                    let radius = (side * 0.05) as u8;
                    p.rect_filled(
                        egui::Rect::from_min_max(at(0.09, 0.16), at(0.44, 0.40)),
                        radius,
                        back,
                    );
                    p.rect_filled(
                        egui::Rect::from_min_max(at(0.09, 0.25), at(0.91, 0.81)),
                        radius,
                        back,
                    );
                    let front = egui::Rect::from_min_max(at(0.09, 0.30), at(0.91, 0.79));
                    p.rect_filled(front, radius, Color32::from_rgb(255, 212, 87));
                    p.hline(
                        front.shrink(radius as f32).x_range(),
                        front.top(),
                        (1., Color32::from_rgb(255, 241, 189)),
                    );
                    p.text(
                        frame.left_bottom() + vec2(4., 29.),
                        egui::Align2::LEFT_TOP,
                        name(path),
                        egui::FontId::proportional(12.),
                        Color32::LIGHT_GRAY,
                    );
                    r.on_hover_text(path.display().to_string());
                }
            });
        open
    }

    // Switching drives only browses the tree. It never scans photos or discards a selection.
    fn drive_bar(&mut self, ui: &mut Ui, current: &Path) {
        #[cfg(target_os = "macos")]
        ui.horizontal_wrapped(|ui| {
            let width = ((ui.available_width() - 10.) / 3.).max(44.);
            for label in ["当前", "图片", "磁盘"] {
                let response = crate::studio::text_tab(ui, label, label, false, width);
                if response.clicked() {
                    let root = match label {
                        "图片" => crate::platform::start_folder(),
                        "磁盘" => PathBuf::from("/Volumes"),
                        _ => current.to_owned(),
                    };
                    // A shortcut only expands the tree. Re-read /Volumes on
                    // demand so newly mounted cards appear without polling.
                    for ancestor in root.ancestors() {
                        if ancestor == root || !self.branches.expanded.contains(ancestor) {
                            self.expand(ancestor);
                        }
                    }
                    self.branches.rebuild(&root);
                    self.browsing = (root != current).then_some(root);
                    self.reveal = true;
                    ui.ctx().request_repaint();
                }
            }
        });
        if !cfg!(windows) {
            return;
        }
        let interval = std::time::Duration::from_secs(3);
        if self.checked_drives.elapsed() >= interval {
            self.drives = nefkon_desktop::drive_letters();
            self.checked_drives = std::time::Instant::now();
            if self
                .browsing
                .as_ref()
                .is_some_and(|root| !drive_roots(self.drives).any(|p| p == *root))
            {
                self.browsing = None;
                self.branches.rebuild(current);
                self.reveal = true;
            }
        }
        ui.ctx().request_repaint_after(interval);
        if self.drives == 0 {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(1., 0.);
            let width = ((ui.available_width() + 1.) / self.drives.count_ones() as f32 - 1.)
                .clamp(25., 38.);
            for root in drive_roots(self.drives) {
                let label = root.to_string_lossy();
                let here = self
                    .browsing
                    .as_deref()
                    .unwrap_or(current)
                    .starts_with(&root);
                let r = crate::studio::text_tab(
                    ui,
                    &label[..2],
                    &format!("浏览磁盘 {}", &label[..2]),
                    here,
                    width,
                );
                if r.on_hover_text(format!("浏览 {label}，点文件夹名打开图库"))
                    .clicked()
                {
                    self.browsing = Some(root.clone());
                    self.expand(&root);
                    self.branches
                        .rebuild(self.browsing.as_deref().unwrap_or(current));
                    self.reveal = true;
                    ui.ctx().request_repaint();
                }
            }
        });
        if let Some(root) = self.browsing.as_ref()
            && !self.loading.contains(root)
            && let Some(Err(reason)) = self.branches.listings.get(root)
        {
            ui.weak(format!("无法访问 {}，点盘符重试", root.display()))
                .on_hover_text(reason);
        }
    }

    pub fn show(&mut self, ui: &mut Ui, current: &Path) -> Option<PathBuf> {
        self.poll(current);
        self.drive_bar(ui, current);
        if self.drives != 0 {
            ui.add_space(4.);
        }
        let rows = &self.branches.rows;
        ui.spacing_mut().item_spacing.y = 0.;
        let mut area = egui::ScrollArea::vertical()
            .id_salt("folder_tree")
            .auto_shrink([false, false]);
        let height = ui.available_height();
        if (height - self.viewport_height).abs() > 1. {
            self.reveal = true;
            self.viewport_height = height;
        }
        if std::mem::take(&mut self.reveal)
            && let Some(index) = rows
                .iter()
                .position(|(path, _)| path == self.browsing.as_deref().unwrap_or(current))
        {
            let offset = (index as f32 * HEIGHT - (ui.available_height() * 0.33).floor()).max(0.);
            area = area.vertical_scroll_offset(offset);
        }
        let mut action = None;
        area.show_rows(ui, HEIGHT, rows.len(), |ui, visible| {
            for (path, depth) in &rows[visible] {
                let expanded = self.branches.expanded.contains(path);
                let error = self
                    .branches
                    .listings
                    .get(path)
                    .and_then(|r| r.as_ref().err());
                let state = if self.loading.contains(path) {
                    Some("正在读取文件夹…")
                } else {
                    error.map(String::as_str)
                };
                let empty = matches!(self.branches.listings.get(path), Some(Ok(v)) if v.is_empty())
                    && !(current != path && current.starts_with(path));
                if let Some(choice) = row(
                    ui,
                    path,
                    *depth,
                    path == current,
                    (!empty).then_some(expanded),
                    state,
                ) {
                    action = Some((path.clone(), choice));
                }
            }
        });
        match action {
            Some((path, Action::Select)) => Some(path),
            Some((path, Action::Toggle)) => {
                if !self.branches.expanded.remove(&path) {
                    self.expand(&path);
                }
                self.branches
                    .rebuild(self.browsing.as_deref().unwrap_or(current));
                ui.ctx().request_repaint();
                None
            }
            None => None,
        }
    }
}

enum Action {
    Select,
    Toggle,
}

fn row(
    ui: &mut Ui,
    path: &Path,
    depth: usize,
    selected: bool,
    expanded: Option<bool>,
    state: Option<&str>,
) -> Option<Action> {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), egui::Sense::hover());
    let x = r.left() + (depth as f32 * 13.).min((r.width() - 80.).max(0.)) + 4.;
    let cy = r.center().y;
    let id = ui.id().with(path);
    let mut body = r;
    body.min.x = (x + 13.).min(r.right());
    let response = ui.interact(body, id.with("select"), egui::Sense::click());
    let p = ui.painter();
    let label = if path.file_name().is_some() {
        name(path)
    } else {
        path.display().to_string()
    };
    let row_scope = egui::Id::new(("folder-row-motion", ui.ctx().viewport_id()));
    let selected_t = motion::bounded_progress(
        ui.ctx(),
        row_scope,
        id.with("selected"),
        selected,
        motion::Token::Selection,
    );
    let hover_t = motion::bounded_progress(
        ui.ctx(),
        row_scope,
        id.with("hover"),
        response.hovered(),
        motion::Token::Hover,
    );
    if selected_t.max(hover_t) > 0.001 {
        p.rect_filled(
            r,
            if components::reference(ui.ctx()) {
                0.
            } else {
                4.
            },
            motion::color(
                motion::color(Color32::TRANSPARENT, Color32::from_gray(47), hover_t),
                if components::studio(ui.ctx()) {
                    crate::studio::SELECTED
                } else {
                    Color32::from_gray(61)
                },
                selected_t,
            ),
        );
    }
    if response.has_focus() {
        p.rect_stroke(body, 2., (1., ACCENT), egui::StrokeKind::Inside);
    }
    if let Some(open) = expanded {
        let mut arrow = r;
        arrow.min.x = x - 4.;
        arrow.max.x = body.left();
        let toggle = ui.interact(arrow, id.with("expand"), egui::Sense::click());
        let title = format!("{}文件夹 {}", if open { "收起" } else { "展开" }, label);
        toggle.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &title));
        let color = if toggle.hovered() || toggle.has_focus() {
            ACCENT
        } else {
            Color32::from_gray(171)
        };
        let c = egui::pos2(x + 4., cy);
        let angle = motion::bounded_progress(
            ui.ctx(),
            row_scope,
            id.with("expanded"),
            open,
            motion::Token::Disclosure,
        ) * std::f32::consts::FRAC_PI_2;
        let (sin, cos) = angle.sin_cos();
        let points = [vec2(-1.75, -3.5), vec2(1.75, 0.), vec2(-1.75, 3.5)]
            .map(|p| vec2(p.x * cos - p.y * sin, p.x * sin + p.y * cos));
        for pair in points.windows(2) {
            p.line_segment([c + pair[0], c + pair[1]], (1.4, color));
        }
        if toggle.on_hover_text(title).clicked() && components::first_action(ui.ctx(), id) {
            return Some(Action::Toggle);
        }
    }
    let f = body.left();
    let desk = components::studio(ui.ctx());
    if desk {
        let tint = if selected {
            ACCENT
        } else {
            Color32::from_rgb(149, 155, 164)
        };
        let corner = egui::pos2(f, cy);
        let shape = [
            (0., 5.),
            (0., -5.),
            (5., -5.),
            (7., -3.),
            (14., -3.),
            (14., 5.),
            (0., 5.),
        ];
        p.add(egui::Shape::line(
            shape.iter().map(|&(x, y)| corner + vec2(x, y)).collect(),
            (1.3, tint),
        ));
        if selected {
            p.vline(r.left() + 1., cy - 6. ..=cy + 6., (2., ACCENT));
        }
    } else {
        p.rect_filled(
            egui::Rect::from_min_size(egui::pos2(f, cy - 6.), vec2(7., 4.)),
            1.,
            Color32::from_rgb(197, 155, 66),
        );
        p.rect_filled(
            egui::Rect::from_min_size(egui::pos2(f, cy - 3.), vec2(14., 10.)),
            1.,
            Color32::from_rgb(224, 189, 92),
        );
    }
    let color = if selected {
        Color32::WHITE
    } else {
        Color32::from_gray(208)
    };
    let font = egui::FontId::proportional(12.);
    let max = (r.right() - f - 23.).max(1.);
    let mut job = egui::text::LayoutJob::simple_singleline(label.clone(), font, color);
    job.wrap.max_width = max;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let text = p.layout_job(job);
    p.with_clip_rect(r)
        .galley(egui::pos2(f + 20., cy - text.size().y / 2.), text, color);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, true, selected, &label)
    });
    let mut tip = path.display().to_string();
    if let Some(status) = state {
        tip.push('\n');
        tip.push_str(status);
        p.circle_filled(egui::pos2(f + 12., cy + 4.), 2.5, ACCENT);
    }
    (response.on_hover_text(tip).clicked() && components::first_action(ui.ctx(), id))
        .then_some(Action::Select)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drive_mask_is_sorted_and_ignores_reserved_bits() {
        assert_eq!(drive_roots(0).count(), 0);
        assert_eq!(
            drive_roots((1 << 31) | (1 << 25) | 20).collect::<Vec<_>>(),
            ["C:\\", "E:\\", "Z:\\"].map(PathBuf::from)
        );
    }

    #[test]
    fn expand_a_different_branch_without_moving_the_active_directory() {
        let root = std::env::current_dir()
            .unwrap()
            .ancestors()
            .last()
            .unwrap()
            .to_owned();
        let a = root.join("甲");
        let b = root.join("乙");
        let leaf = b.join("子目录");
        let mut tree = Branches::default();
        tree.expanded.extend([root.clone(), b.clone()]);
        tree.listings
            .insert(root.clone(), Ok(vec![a.clone(), b.clone()]));
        tree.listings.insert(b.clone(), Ok(vec![leaf.clone()]));
        tree.rebuild(&a);
        let expected = vec![
            (root.clone(), 0),
            (a.clone(), 1),
            (b.clone(), 1),
            (leaf.clone(), 2),
        ];
        assert_eq!(tree.rows, expected);
        tree.expanded.remove(&root);
        tree.rebuild(&a);
        assert_eq!(tree.rows, vec![(root.clone(), 0)]);
        tree.expanded.insert(root);
        tree.rebuild(&a);
        assert_eq!(tree.rows, expected);
    }

    #[test]
    fn keep_a_direct_route_while_loading_or_when_an_ancestor_is_unreadable() {
        let current = std::env::current_dir().unwrap().join("根").join("目标");
        let parent = current.parent().unwrap().to_owned();
        let mut tree = Branches::default();
        tree.expanded
            .extend(current.ancestors().map(Path::to_owned));
        tree.listings.insert(parent.clone(), Err("无法访问".into()));
        tree.rebuild(&current);
        let mut route: Vec<_> = current.ancestors().map(Path::to_owned).collect();
        route.reverse();
        assert_eq!(
            tree.rows.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>(),
            route
        );
        tree.listings.insert(parent, Ok(vec![current.clone()]));
        tree.rebuild(&current);
        assert_eq!(tree.rows.len(), route.len());
        tree.rebuild(Path::new(""));
        assert!(tree.rows.is_empty());
    }

    #[test]
    fn delayed_listing_does_not_reopen_a_collapsed_parent() {
        let current = std::env::current_dir().unwrap().join("相册");
        let mut tree = Branches::default();
        tree.expanded
            .extend(current.ancestors().skip(1).map(Path::to_owned));
        tree.listings
            .insert(current.clone(), Ok(vec![current.join("新增")]));
        tree.rebuild(&current);
        assert_eq!(tree.rows.last().unwrap().0, current);
        tree.expanded.insert(current.clone());
        tree.rebuild(&current);
        assert_eq!(tree.rows.last().unwrap().0, current.join("新增"));
    }
    #[test]
    fn dot_hidden_tree_children_are_omitted_but_direct_route_remains() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let ordinary = root.join("相片");
        let hidden = root.join(".隐藏");
        let explicit = hidden.join("album");
        std::fs::create_dir_all(&ordinary).unwrap();
        std::fs::create_dir_all(&explicit).unwrap();
        assert_eq!(list(root).unwrap(), [ordinary]);
        assert_eq!(list(&hidden).unwrap().as_slice(), std::slice::from_ref(&explicit));
        let mut tree = Branches::default();
        tree.expanded
            .extend(explicit.ancestors().map(Path::to_owned));
        tree.listings.insert(root.to_owned(), list(root));
        tree.listings.insert(hidden.clone(), list(&hidden));
        tree.rebuild(&explicit);
        assert!(tree.rows.iter().any(|(path, _)| path == &hidden));
        assert!(tree.rows.iter().any(|(path, _)| path == &explicit));
    }
}

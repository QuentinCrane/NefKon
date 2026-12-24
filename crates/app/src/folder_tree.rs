//! The tree can browse other branches without changing the active photo directory.
use crate::{GOLD, components, name};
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
    requests: Sender<PathBuf>,
    results: Receiver<(PathBuf, Listing)>,
    loading: HashSet<PathBuf>,
    reveal: bool,
    viewport_height: f32,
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

    pub fn show(&mut self, ui: &mut Ui, current: &Path) -> Option<PathBuf> {
        let mut changed = false;
        for (path, listing) in self.results.try_iter() {
            self.loading.remove(&path);
            self.reveal |= current.starts_with(&path) && self.branches.expanded.contains(&path);
            self.branches.listings.insert(path, listing);
            changed = true;
        }
        if changed {
            self.branches.rebuild(current);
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
            && let Some(index) = rows.iter().position(|(path, _)| path == current)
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
                self.branches.rebuild(current);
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
    if selected || response.hovered() {
        p.rect_filled(
            r,
            if components::reference(ui.ctx()) {
                0.
            } else {
                4.
            },
            Color32::from_gray(if selected { 61 } else { 47 }),
        );
    }
    if response.has_focus() {
        p.rect_stroke(body, 2., (1., GOLD), egui::StrokeKind::Inside);
    }
    if let Some(open) = expanded {
        let mut arrow = r;
        arrow.min.x = x - 4.;
        arrow.max.x = body.left();
        let toggle = ui.interact(arrow, id.with("expand"), egui::Sense::click());
        let title = format!("{}文件夹 {}", if open { "收起" } else { "展开" }, label);
        toggle.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &title));
        let color = if toggle.hovered() || toggle.has_focus() {
            GOLD
        } else {
            Color32::from_gray(171)
        };
        let c = egui::pos2(x + 4., cy);
        let points = if open {
            [vec2(-3.5, -1.75), vec2(0., 1.75), vec2(3.5, -1.75)]
        } else {
            [vec2(-1.75, -3.5), vec2(1.75, 0.), vec2(-1.75, 3.5)]
        };
        for pair in points.windows(2) {
            p.line_segment([c + pair[0], c + pair[1]], (1.4, color));
        }
        if toggle.on_hover_text(title).clicked() && components::first_action(ui.ctx(), id) {
            return Some(Action::Toggle);
        }
    }
    let f = body.left();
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
        p.circle_filled(egui::pos2(f + 12., cy + 4.), 2.5, GOLD);
    }
    (response.on_hover_text(tip).clicked() && components::first_action(ui.ctx(), id))
        .then_some(Action::Select)
}

#[cfg(test)]
mod tests {
    use super::*;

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
}

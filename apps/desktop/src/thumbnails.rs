//! Demand-driven thumbnail decoding. Only the UI thread owns textures.
use crate::{Context, Item, TextureHandle, egui};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    ops::Range,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, mpsc},
    thread,
};

const CACHE_SIZE: usize = 384;
const UPLOADS: usize = 8;
const MAX_DRAIN: usize = UPLOADS * 8;
const AHEAD: usize = 24;

/// Reuse raw demand path storage across root frames. Prefixes are compared
/// in order; a stable pair of viewports creates no new PathBuf allocations.
#[derive(Default)]
struct FrameDraft {
    next: usize,
    changed: bool,
}
impl FrameDraft {
    fn record(&mut self, previous: &mut Vec<PathBuf>, path: &Path) {
        if let Some(p)=previous.get_mut(self.next) {
            if p.as_path()!=path {
                p.clear();
                p.push(path);
                self.changed=true;
            }
        } else {
            previous.push(path.to_owned());
            self.changed=true;
        }
        self.next+=1;
    }
    fn finish(self, previous: &mut Vec<PathBuf>) -> bool {
        let changed=self.changed || self.next!=previous.len();
        previous.truncate(self.next);
        changed
    }
}
#[derive(Default)]
struct FrameSnapshot {
    raw: Vec<PathBuf>,
    selected: Option<PathBuf>,
    ordered: Vec<PathBuf>,
    valid: bool,
}

#[derive(Default)]
struct Queue {
    generation: u64,
    pending: VecDeque<PathBuf>,
    // Only outstanding work, including completed images until the UI acknowledges.
    // A generation-scoped monotonic ticket replaces retained per-path revision history.
    active: HashMap<PathBuf, u64>,
    next_revision: u64,
    closed: bool,
}

impl Queue {
    fn start(&mut self, path: &Path) -> Option<u64> {
        if self.active.contains_key(path) { return None; }
        self.next_revision = self.next_revision.wrapping_add(1).max(1);
        let revision = self.next_revision;
        self.active.insert(path.to_owned(), revision);
        Some(revision)
    }
}

struct ResultImage {
    generation: u64,
    revision: u64,
    path: PathBuf,
    stamp: Option<crate::jobs::FileStamp>,
    image: Option<egui::ColorImage>,
}

type Pool = Arc<(Mutex<Queue>, Condvar)>;

fn gallery_image(path: &Path) -> Option<egui::ColorImage> {
    #[cfg(windows)]
    if let Some((size, rgba)) = nefkon_desktop::raster_thumbnail(path, [200, 140]) {
        return Some(egui::ColorImage::from_rgba_premultiplied(size, &rgba));
    }
    #[cfg(target_os = "macos")]
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"))
        && let Some(([w, h], bytes)) = nefkon_desktop::jpeg_thumbnail(path)
    {
        if h <= 140 {
            return Some(egui::ColorImage::from_rgba_premultiplied([w, h], &bytes));
        }
        let pixels = image::RgbaImage::from_raw(w as u32, h as u32, bytes)?;
        let thumb = image::DynamicImage::ImageRgba8(pixels).thumbnail(200, 140);
        return Some(super::jobs::to_color(&thumb));
    }
    let small = nefkon_core::decode::thumbnail(path).ok()?;
    Some(super::jobs::to_color(&small))
}

/// An identity-less filesystem can still supply readable pictures. Prefer a
/// strong stamp for cache validation, retry once if the identity changes during
/// decode, and never publish pixels from an unstable first attempt.
fn load_stable_thumbnail(
    path: &Path,
    mut stamp_of: impl FnMut(&Path) -> Option<crate::jobs::FileStamp>,
    mut decode: impl FnMut(&Path) -> Option<egui::ColorImage>,
) -> (Option<crate::jobs::FileStamp>, Option<egui::ColorImage>) {
    for attempt in 0..=1 {
        let before = stamp_of(path);
        if before.is_none() && !path.is_file() {
            return (None, None);
        }
        let image = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| decode(path)))
            .ok()
            .flatten();
        let after = stamp_of(path);
        if before == after && (after.is_some() || path.is_file()) {
            return (after, image);
        }
        if attempt == 1 {
            return (after, None);
        }
    }
    (None, None)
}
fn worker(pool: Pool, send: mpsc::SyncSender<ResultImage>, ctx: Context) {
    loop {
        let (generation, revision, path) = {
            let mut q = pool.0.lock().unwrap();
            loop {
                while q.pending.is_empty() && !q.closed {
                    q = pool.1.wait(q).unwrap();
                }
                if q.closed {
                    return;
                }
                let path = q.pending.pop_front().unwrap();
                if let Some(revision) = q.start(&path) {
                    break (q.generation, revision, path);
                }
            }
        };
        let (stamp, image) =
            load_stable_thumbnail(&path, crate::jobs::FileStamp::read, gallery_image);
        if send
            .send(ResultImage {
                generation,
                revision,
                path,
                stamp,
                image,
            })
            .is_err()
        {
            return;
        }
        ctx.request_repaint();
    }
}

pub(super) struct Thumbnails {
    pool: Pool,
    ready: mpsc::Receiver<ResultImage>,
    // A failed decode is cached as well, so corrupt files cannot cause a retry loop.
    // FileStamp tracks device/inode/size/mtime so same-name remounted cards never reuse stale art.
    cache: HashMap<PathBuf, (u64, Option<crate::jobs::FileStamp>, Option<TextureHandle>)>,
    // Expected stamps for paths whose sync_stamp arrived while a worker was already decoding them.
    expected_stamps: HashMap<PathBuf, crate::jobs::FileStamp>,
    wanted: HashSet<PathBuf>,
    epoch: u64,
    last: Option<(Range<usize>, Option<PathBuf>)>,
    frame_wants: Option<FrameDraft>,
    frame_snapshot: FrameSnapshot,
}

impl Drop for Thumbnails {
    fn drop(&mut self) {
        self.pool.0.lock().unwrap().closed = true;
        self.pool.1.notify_all();
    }
}

impl Thumbnails {
    pub fn new(ctx: &Context) -> Self {
        let pool = Pool::default();
        let (send, ready) = mpsc::sync_channel(UPLOADS * 2);
        let count = thread::available_parallelism().map_or(2, usize::from);
        // Leave room for the main viewer, export and the OS.
        for _ in 0..(count / 2).clamp(1, 4) {
            let args = (pool.clone(), send.clone(), ctx.clone());
            thread::spawn(move || worker(args.0, args.1, args.2));
        }
        Self {
            pool,
            ready,
            cache: HashMap::new(),
            expected_stamps: HashMap::new(),
            wanted: HashSet::new(),
            epoch: 0,
            last: None,
            frame_wants: None,
            frame_snapshot: FrameSnapshot::default(),
        }
    }

    pub fn clear(&mut self) {
        let mut q = self.pool.0.lock().unwrap();
        q.generation += 1;
        q.pending.clear();
        q.active.clear();
        q.next_revision = 0;
        self.cache.clear();
        self.expected_stamps.clear();
        self.wanted.clear();
        self.last = None;
        self.frame_snapshot = FrameSnapshot::default();
        if self.frame_wants.is_some() { self.frame_wants = Some(FrameDraft::default()); }
    }

    pub fn invalidate_order(&mut self) {
        self.last = None;
        self.frame_snapshot.valid = false;
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&Path) -> bool) {
        self.cache.retain(|p, _| keep(p));
        self.expected_stamps.retain(|p, _| keep(p));
        self.wanted.retain(|p| keep(p));
        self.last = None;
        self.frame_snapshot.valid = false;
        let mut q = self.pool.0.lock().unwrap();
        q.pending.retain(|p| keep(p));
        q.active.retain(|p, _| keep(p));
    }

    pub fn evict(&mut self, path: &Path) {
        self.cache.remove(path);
        self.expected_stamps.remove(path);
        self.wanted.remove(path);
        self.last = None;
        self.frame_snapshot.valid = false;
        let mut q = self.pool.0.lock().unwrap();
        q.pending.retain(|p| p != path);
        q.active.remove(path);
    }

    pub fn sync_stamp(&mut self, path: &Path, current: crate::jobs::FileStamp) {
        if let Some((_, cached, _)) = self.cache.get(path) {
            if *cached == Some(current) {
                return;
            }
            self.cache.remove(path);
            self.last = None;
            self.frame_snapshot.valid = false;
            self.expected_stamps.insert(path.to_owned(), current);
            let mut q = self.pool.0.lock().unwrap();
            q.pending.retain(|p| p != path);
            q.active.remove(path);
            q.pending.push_front(path.to_owned());
            self.wanted.insert(path.to_owned());
            drop(q);
            self.pool.1.notify_all();
            return;
        }
        let q = self.pool.0.lock().unwrap();
        if q.active.contains_key(path) {
            self.expected_stamps.insert(path.to_owned(), current);
        }
    }

    fn evict_lru(&mut self) {
        let limit = CACHE_SIZE.max(self.wanted.len());
        while self.cache.len() > limit {
            let Some(old) = self
                .cache
                .iter()
                .filter(|(_, (age, _, _))| *age != self.epoch)
                .min_by_key(|(_, (age, _, _))| *age)
                .map(|(p, _)| p.clone())
            else {
                break;
            };
            self.cache.remove(&old);
        }
    }

    pub fn get(&self, path: &Path) -> Option<&TextureHandle> {
        self.cache.get(path)?.2.as_ref()
    }

    pub fn failed(&self, path: &Path) -> bool {
        self.cache
            .get(path)
            .is_some_and(|(_, _, texture)| texture.is_none())
    }

    pub fn viewport_ready(&self, items: &[Item]) -> bool {
        self.last.as_ref().is_some_and(|(range, _)| {
            items
                .get(range.clone())
                .is_some_and(|cells| cells.iter().all(|item| self.cache.contains_key(&item.path)))
        })
    }

    /// Gather demand from all visible panes in one root frame. Do not let a
    /// detached browser clear the filmstrip's work queue, or vice versa.
    pub fn begin_frame(&mut self) {
        // An interrupted frame may have rewritten part of raw storage but
        // never committed its worker queue. Force the next frame to replan.
        if self.frame_wants.is_some() { self.frame_snapshot.valid = false; }
        self.frame_wants = Some(FrameDraft::default());
    }
    pub fn end_frame(&mut self, selected: Option<&Path>) {
        let Some(draft) = self.frame_wants.take() else { return; };
        let raw_changed = draft.finish(&mut self.frame_snapshot.raw);
        let selection_changed = self.frame_snapshot.selected.as_deref() != selected;
        let was_valid = self.frame_snapshot.valid;
        if was_valid && !raw_changed && !selection_changed { return; }
        if selection_changed { self.frame_snapshot.selected = selected.map(Path::to_owned); }
        let mut wanted = HashSet::new();
        let ordered: Vec<_> = self.frame_snapshot.selected.iter()
            .chain(self.frame_snapshot.raw.iter())
            .filter(|path| wanted.insert((*path).clone()))
            .cloned().collect();
        self.frame_snapshot.valid = true;
        // Priority changes even if membership doesn't. For example selecting
        // another photo in the same viewport must move it to the queue front.
        if was_valid && ordered == self.frame_snapshot.ordered && wanted == self.wanted {
            return;
        }
        self.frame_snapshot.ordered = ordered;
        self.epoch += 1;
        self.wanted = wanted;
        let mut q = self.pool.0.lock().unwrap();
        q.pending.clear();
        for p in &self.frame_snapshot.ordered {
            if let Some(entry) = self.cache.get_mut(p) {
                entry.0 = self.epoch;
            } else if !q.active.contains_key(p) {
                q.pending.push_back(p.clone());
            }
        }
        let wake = !q.pending.is_empty();
        drop(q);
        self.evict_lru();
        if wake { self.pool.1.notify_all(); }
    }
    pub fn plan(&mut self, items: &[Item], range: Range<usize>, selected: Option<&Path>) {
        let start = range.start.min(items.len());
        let end = range.end.clamp(start, items.len());
        let range = start..end;
        if let Some(draft) = &mut self.frame_wants {
            if let Some((last_range, last_selected)) = &mut self.last {
                *last_range = range.clone();
                if last_selected.as_deref() != selected {
                    *last_selected = selected.map(Path::to_owned);
                }
            } else {
                self.last = Some((range.clone(), selected.map(Path::to_owned)));
            }
            let raw = &mut self.frame_snapshot.raw;
            if let Some(p) = selected { draft.record(raw,p); }
            for item in &items[range.clone()] { draft.record(raw,&item.path); }
            for i in 0..AHEAD {
                if let Some(item) = items.get(range.end + i) { draft.record(raw,&item.path); }
                if let Some(j) = range.start.checked_sub(i + 1) { draft.record(raw,&items[j].path); }
            }
            return;
        }
        // Non-root direct plans also mutate the queue/order: the next root
        // frame must not reuse a snapshot from before that change.
        self.frame_snapshot.valid = false;
        if self
            .last
            .as_ref()
            .is_some_and(|(r, s)| *r == range && s.as_deref() == selected)
        {
            return;
        }
        self.last = Some((range.clone(), selected.map(Path::to_owned)));
        self.epoch += 1;
        self.wanted.clear();
        let mut q = self.pool.0.lock().unwrap();
        q.pending.clear();
        let mut want = |path: &Path| {
            if !self.wanted.insert(path.to_owned()) {
                return;
            }
            if let Some(entry) = self.cache.get_mut(path) {
                entry.0 = self.epoch;
            } else if !q.active.contains_key(path) {
                q.pending.push_back(path.to_owned());
            }
        };
        if let Some(path) = selected {
            want(path);
        }
        for item in &items[range.clone()] {
            want(&item.path);
        }
        // Interleave both directions after the visible region.
        for i in 0..AHEAD {
            if let Some(item) = items.get(range.end + i) {
                want(&item.path);
            }
            if let Some(j) = range.start.checked_sub(i + 1) {
                want(&items[j].path);
            }
        }
        let wake = !q.pending.is_empty();
        drop(q);
        self.evict_lru();
        if wake {
            self.pool.1.notify_all();
        }
    }

    pub fn receive(&mut self, ctx: &Context) {
        let mut uploaded = 0;
        let mut drained = 0;
        while uploaded < UPLOADS && drained < MAX_DRAIN {
            let Ok(result) = self.ready.try_recv() else {
                return;
            };
            drained += 1;
            {
                let mut q = self.pool.0.lock().unwrap();
                if q.generation != result.generation || q.active.get(&result.path) != Some(&result.revision) {
                    continue;
                }
                q.active.remove(&result.path);
            }
            if let Some(expected) = self.expected_stamps.remove(&result.path)
                && result.stamp != Some(expected)
            {
                if self.wanted.contains(&result.path) {
                    let mut q = self.pool.0.lock().unwrap();
                    q.pending.retain(|p| p != &result.path);
                    if !q.active.contains_key(&result.path) {
                        q.pending.push_front(result.path);
                        drop(q);
                        self.pool.1.notify_all();
                    }
                }
                continue;
            }
            if !self.wanted.contains(&result.path) {
                continue;
            }
            let texture = result
                .image
                .map(|img| ctx.load_texture("thumb", img, egui::TextureOptions::LINEAR));
            if texture.is_some() {
                uploaded += 1;
            }
            self.cache
                .insert(result.path, (self.epoch, result.stamp, texture));
            self.evict_lru();
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(n: usize) -> Vec<Item> {
        (0..n)
            .map(|i| Item {
                path: PathBuf::from(format!("{i}.jpg")),
                jpeg: None,
            })
            .collect()
    }

    #[test]
    fn readable_thumbnail_survives_missing_native_file_id() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("photo.png");
        std::fs::write(&path, b"synthetic").unwrap();
        let (stamp, image) = load_stable_thumbnail(
            &path,
            |_| None,
            |_| Some(egui::ColorImage::filled([1, 1], egui::Color32::RED)),
        );
        assert!(stamp.is_none());
        assert_eq!(image.unwrap().pixels[0], egui::Color32::RED);
    }
    #[test]
    fn thumbnail_replacement_during_decode_drops_first_image() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("photo.png");
        let old = root.path().join("old.png");
        std::fs::write(&path, b"first").unwrap();
        let mut calls = 0;
        let (stamp, image) = load_stable_thumbnail(&path, crate::jobs::FileStamp::read, |p| {
            calls += 1;
            if calls == 1 {
                std::fs::rename(p, &old).unwrap();
                std::fs::write(p, b"second").unwrap();
                Some(egui::ColorImage::filled([1, 1], egui::Color32::RED))
            } else {
                Some(egui::ColorImage::filled([1, 1], egui::Color32::BLUE))
            }
        });
        assert_eq!(calls, 2);
        assert_eq!(stamp, crate::jobs::FileStamp::read(&path));
        assert_eq!(image.unwrap().pixels[0], egui::Color32::BLUE);
    }
    #[test]
    fn two_viewports_merge_demand_without_clearing_each_other() {
        let (_tx, ready) = mpsc::sync_channel(1);
        let mut t = Thumbnails {
            pool: Pool::default(),
            ready,
            cache: HashMap::new(),
            expected_stamps: HashMap::new(),
            wanted: HashSet::new(),
            epoch: 0,
            last: None,
            frame_wants: None,
            frame_snapshot: FrameSnapshot::default(),
        };
        let items = files(1000);
        t.begin_frame();
        t.plan(&items, 10..20, None);
        t.plan(&items, 800..810, None);
        t.end_frame(None);
        assert!(t.wanted.contains(Path::new("10.jpg")) && t.wanted.contains(Path::new("805.jpg")));
        assert!(
            t.pool
                .0
                .lock()
                .unwrap()
                .pending
                .contains(&PathBuf::from("805.jpg"))
        );
        let epoch = t.epoch;
        t.begin_frame();
        t.plan(&items, 10..20, None);
        t.plan(&items, 800..810, None);
        t.end_frame(None);
        assert_eq!(t.epoch, epoch);
    }
    #[test]
    fn jump_replaces_backlog_and_reset_rejects_old_results() {
        let (tx, ready) = mpsc::sync_channel(3);
        let mut t = Thumbnails {
            pool: Pool::default(),
            ready,
            cache: HashMap::new(),
            expected_stamps: HashMap::new(),
            wanted: HashSet::new(),
            epoch: 0,
            last: None,
            frame_wants: None,
            frame_snapshot: FrameSnapshot::default(),
        };
        let items = files(10_000);
        t.plan(&items, 0..32, None);
        t.plan(&items, 9000..9012, Some(&items[9007].path));
        {
            let q = t.pool.0.lock().unwrap();
            assert_eq!(q.pending.len(), 12 + 2 * AHEAD);
            assert_eq!(q.pending[0], items[9007].path);
            assert_eq!(q.pending[1], items[9000].path);
            assert_eq!(q.pending[12], items[9012].path);
        }
        t.clear();
        t.plan(&items, 0..1, None);
        let live = t.pool.0.lock().unwrap().start(&items[2].path).unwrap();
        for (generation, i) in [(0, 0), (1, 9000), (1, 2)] {
            tx.send(ResultImage {
                generation,
                revision: if i == 2 { live } else { 0 },
                path: items[i].path.clone(),
                stamp: None,
                image: None,
            })
            .unwrap();
        }
        t.receive(&Context::default());
        assert_eq!(t.cache.len(), 1);
        assert!(!t.viewport_ready(&items));
        assert!(t.cache.contains_key(&items[2].path));
    }

    #[test]
    fn stale_channel_backlog_does_not_starve_uploads_and_evict_invalidates_inflight() {
        let (tx, ready) = mpsc::sync_channel(UPLOADS * 2);
        let mut t = Thumbnails {
            pool: Pool::default(),
            ready,
            cache: HashMap::new(),
            expected_stamps: HashMap::new(),
            wanted: HashSet::new(),
            epoch: 0,
            last: None,
            frame_wants: None,
            frame_snapshot: FrameSnapshot::default(),
        };
        let items = files(600);
        let ctx = Context::default();
        t.plan(&items, 500..504, None);
        // Simulate 12 stale decodes from rapid scrolling ahead of 4 visible images.
        for item in &items[..12] {
            let revision = t.pool.0.lock().unwrap().start(&item.path).unwrap();
            tx.send(ResultImage {
                generation: 0,
                revision,
                path: item.path.clone(),
                stamp: None,
                image: Some(egui::ColorImage::filled([8, 8], egui::Color32::RED)),
            })
            .unwrap();
        }
        for item in &items[500..504] {
            let revision = t.pool.0.lock().unwrap().start(&item.path).unwrap();
            tx.send(ResultImage {
                generation: 0,
                revision,
                path: item.path.clone(),
                stamp: None,
                image: Some(egui::ColorImage::filled([8, 8], egui::Color32::GREEN)),
            })
            .unwrap();
        }
        // A single receive() call must drain stale items and upload all 4 visible thumbnails.
        t.receive(&ctx);
        for item in &items[500..504] {
            assert!(
                t.get(&item.path).is_some(),
                "visible {:?} starved",
                item.path
            );
        }
        assert_eq!(t.cache.len(), 4);

        // Simulate an active in-flight decode whose path gets evicted before completion.
        let stale = t.pool.0.lock().unwrap().start(&items[500].path).unwrap();
        t.evict(&items[500].path);
        t.plan(&items, 500..501, None);
        tx.send(ResultImage {
            generation: 0,
            revision: stale,
            path: items[500].path.clone(),
            stamp: None,
            image: Some(egui::ColorImage::filled([8, 8], egui::Color32::BLUE)),
        })
        .unwrap();
        t.receive(&ctx);
        assert!(
            t.get(&items[500].path).is_none(),
            "superseded in-flight decode must be rejected after evict()"
        );
    }

    #[test]
    fn lru_eviction_preserves_warm_recent_entries_when_shrinking_from_large_viewport() {
        let (_tx, ready) = mpsc::sync_channel(4);
        let mut t = Thumbnails {
            pool: Pool::default(),
            ready,
            cache: HashMap::new(),
            expected_stamps: HashMap::new(),
            wanted: HashSet::new(),
            epoch: 0,
            last: None,
            frame_wants: None,
            frame_snapshot: FrameSnapshot::default(),
        };
        let items = files(500);
        // Populate 420 cached entries across epochs 1..=420 (higher epoch = more recent).
        for (i, item) in items.iter().take(420).enumerate() {
            t.cache
                .insert(item.path.clone(), (i as u64 + 1, None, None));
        }
        t.epoch = 420;
        // Shrink viewport to 20 items at the end: LRU should trim only oldest 36 entries down to CACHE_SIZE,
        // NOT wipe all 364 warm entries.
        t.plan(&items, 400..420, None);
        assert_eq!(t.cache.len(), CACHE_SIZE);
        // The oldest 36 items (0..36) must be evicted, while warm recent items (e.g. 200..400) survive!
        for item in &items[..36] {
            assert!(!t.cache.contains_key(&item.path));
        }
        for item in &items[200..420] {
            assert!(t.cache.contains_key(&item.path));
        }
        // Out-of-bounds plan range must clamp safely instead of panicking.
        t.plan(&items, 490..600, None);
        assert!(t.cache.len() <= CACHE_SIZE);
    }

    #[test]
    fn inflight_same_name_card_swap_rejects_stale_stamp_and_requeues() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("A.jpg");
        let b = tmp.path().join("B.jpg");
        std::fs::write(&a, b"card-a").unwrap();
        std::fs::write(&b, b"card-b-longer").unwrap();
        let stamp_a = crate::jobs::FileStamp::read(&a).unwrap();
        let stamp_b = crate::jobs::FileStamp::read(&b).unwrap();
        assert_ne!(stamp_a, stamp_b);

        let (tx, ready) = mpsc::sync_channel(4);
        let mut t = Thumbnails {
            pool: Pool::default(),
            ready,
            cache: HashMap::new(),
            expected_stamps: HashMap::new(),
            wanted: HashSet::new(),
            epoch: 0,
            last: None,
            frame_wants: None,
            frame_snapshot: FrameSnapshot::default(),
        };
        let items = vec![Item {
            path: a.clone(),
            jpeg: None,
        }];
        t.plan(&items, 0..1, Some(&a));
        let revision = {
            let mut q = t.pool.0.lock().unwrap();
            q.pending.clear();
            q.start(&a).unwrap()
        };
        // Viewer already decoded card B's newer stamp while thumbnail worker was still decoding card A.
        t.sync_stamp(&a, stamp_b);
        tx.send(ResultImage {
            generation: 0,
            revision,
            path: a.clone(),
            stamp: Some(stamp_a),
            image: Some(egui::ColorImage::filled([8, 8], egui::Color32::RED)),
        })
        .unwrap();
        t.receive(&Context::default());
        assert!(
            t.get(&a).is_none(),
            "stale card A decode must not enter cache"
        );
        let q = t.pool.0.lock().unwrap();
        assert_eq!(q.pending.front(), Some(&a));
    }

    #[test]
    fn unchanged_root_demand_reuses_paths_and_selection_reprioritizes_same_set() {
        let (_tx, ready)=mpsc::sync_channel(1);
        let mut t=Thumbnails {
            pool:Pool::default(),ready,cache:HashMap::new(),expected_stamps:HashMap::new(),
            wanted:HashSet::new(),epoch:0,last:None,frame_wants:None,frame_snapshot:FrameSnapshot::default(),
        };
        let items=files(200);
        t.begin_frame();t.plan(&items,40..50,None);t.end_frame(Some(&items[43].path));
        let wanted=t.wanted.clone();
        let age=t.epoch;
        let buffer=t.frame_snapshot.raw.as_ptr();
        let pending=|t:&Thumbnails|t.pool.0.lock().unwrap().pending.front().cloned();
        assert_eq!(pending(&t),Some(items[43].path.clone()));
        t.begin_frame();t.plan(&items,40..50,None);t.end_frame(Some(&items[43].path));
        assert_eq!(t.epoch,age);
        assert_eq!(t.frame_snapshot.raw.as_ptr(),buffer);
        // Selection changes inside the same demand set: the previous set-only
        // equality returned prematurely, leaving the newly selected photo behind.
        t.begin_frame();t.plan(&items,40..50,None);t.end_frame(Some(&items[47].path));
        assert_eq!(t.wanted,wanted);
        assert_eq!(pending(&t),Some(items[47].path.clone()));
        assert!(t.epoch>age);
        t.evict(&items[47].path);
        assert!(!t.wanted.contains(&items[47].path));
        t.begin_frame();t.plan(&items,40..50,None);t.end_frame(Some(&items[47].path));
        assert_eq!(pending(&t),Some(items[47].path.clone()));
        assert!(t.wanted.contains(&items[47].path));
        // An interrupted frame must not make mutated raw path storage look
        // valid while the real worker queue still holds the earlier demand.
        t.begin_frame();t.plan(&items,120..130,None);
        t.begin_frame();t.plan(&items,120..130,None);t.end_frame(Some(&items[125].path));
        assert_eq!(pending(&t),Some(items[125].path.clone()));
        assert!(!t.wanted.contains(&items[47].path));
    }

    #[test]
    #[ignore = "release diagnostic of actual root thumbnail demand construction"]
    fn benchmark_actual_frame_demand_reuse() {
        use std::{hint::black_box,time::Instant};
        let items:Vec<Item>=(0..50000).map(|i|Item {
            path:PathBuf::from(format!("E:/synthetic-workspace/long-photo-directory/raw/NIKON-Z30/2026/December/DSC_{i:06}.NEF")),
            jpeg:None,
        }).collect();
        let new=|| {
            let (_tx,ready)=mpsc::sync_channel(1);
            Thumbnails {pool:Pool::default(),ready,cache:HashMap::new(),expected_stamps:HashMap::new(),wanted:HashSet::new(),epoch:0,last:None,frame_wants:None,frame_snapshot:FrameSnapshot::default()}
        };
        // Actual previous path collection and set-only plan semantics,
        // with the same empty texture cache and locked worker queue.
        let old_frame=|t:&mut Thumbnails, ranges:[Range<usize>;2],selected:&Path|{
            let mut paths=Vec::new();
            for range in ranges {
                paths.push(selected.to_owned());
                paths.extend(items[range.clone()].iter().map(|v|v.path.clone()));
                for i in 0..AHEAD {
                    if let Some(item)=items.get(range.end+i){paths.push(item.path.clone());}
                    if let Some(j)=range.start.checked_sub(i+1){paths.push(items[j].path.clone());}
                }
            }
            paths.insert(0,selected.to_owned());
            let mut wanted=HashSet::new();
            paths.retain(|p|wanted.insert(p.clone()));
            if wanted==t.wanted{return;}
            t.epoch+=1;t.wanted=wanted;
            let mut q=t.pool.0.lock().unwrap();q.pending.clear();
            for p in paths {
                if let Some(entry)=t.cache.get_mut(&p){entry.0=t.epoch;}
                else if !q.active.contains_key(&p){q.pending.push_back(p);}
            }
            drop(q);t.evict_lru();
        };
        for (label,mode) in [("steady",0),("selection",1),("scroll",2),("mixed",3)] {
            let mut times=[Vec::new(),Vec::new()];
            for n in 0..12{
                for i in [n%2,1-n%2] {
                    let mut t=new();
                    let now=Instant::now();
                    for f in 0..500{
                        let shift=match mode{2=>f/2,3=>f/40,_=>0};
                        let selected=&items[201+shift+if mode==1||mode==3{f%32}else{0}].path;
                        let ranges=[200+shift..280+shift,24000+shift..24024+shift];
                        if i==0 {old_frame(&mut t,ranges,selected);}
                        else {t.begin_frame();for range in ranges {t.plan(&items,range,Some(selected));}t.end_frame(Some(selected));}
                        black_box(&t);
                    }
                    if n>=2{times[i].push(now.elapsed().as_secs_f64()*1000./500.);}
                }
            }
            for t in &mut times {t.sort_by(f64::total_cmp);}
            println!("{label} actual demand CPU old={:.6}ms new={:.6}ms per frame",times[0][5],times[1][5]);
        }
    }

    #[test]
    fn request_tickets_are_bounded_and_stale_completion_cannot_steal_current_work() {
        let (tx, ready) = mpsc::sync_channel(4);
        let mut t = Thumbnails {
            pool:Pool::default(),ready,cache:HashMap::new(),expected_stamps:HashMap::new(),
            wanted:HashSet::new(),epoch:0,last:None,frame_wants:None,frame_snapshot:FrameSnapshot::default(),
        };
        // Unique invalidated paths used to leave permanent revision entries.
        for i in 0..50_000 {
            let p=PathBuf::from(format!("evicted-{i}.jpg"));
            t.pool.0.lock().unwrap().start(&p).unwrap();
            t.evict(&p);
        }
        {
            let q=t.pool.0.lock().unwrap();
            assert!(q.active.is_empty());
            assert!(q.active.capacity()<32);
            assert_eq!(q.next_revision,50_000);
        }
        let items=files(1);
        let path=items[0].path.clone();
        t.plan(&items,0..1,None);
        let stale=t.pool.0.lock().unwrap().start(&path).unwrap();
        t.evict(&path);
        t.plan(&items,0..1,None);
        let live=t.pool.0.lock().unwrap().start(&path).unwrap();
        assert_ne!(stale,live);
        tx.send(ResultImage {generation:0,revision:stale,path:path.clone(),stamp:None,image:None}).unwrap();
        t.receive(&Context::default());
        assert!(!t.cache.contains_key(&path));
        assert_eq!(t.pool.0.lock().unwrap().active.get(&path),Some(&live));
        tx.send(ResultImage {generation:0,revision:live,path:path.clone(),stamp:None,image:Some(egui::ColorImage::filled([8,8],egui::Color32::GREEN))}).unwrap();
        t.receive(&Context::default());
        assert!(t.get(&path).is_some());
        assert!(t.pool.0.lock().unwrap().active.is_empty());
    }

    #[test]
    fn same_name_replacement_invalidates_cached_thumbnail() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        let mut t = Thumbnails::new(&ctx);
        let photo = tmp.path().join("DSC_0001.jpg");
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            32,
            24,
            image::Rgb([220, 20, 20]),
        ))
        .save(&photo)
        .unwrap();
        let items = vec![Item {
            path: photo.clone(),
            jpeg: None,
        }];
        t.plan(&items, 0..1, Some(&photo));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while t.get(&photo).is_none() {
            assert!(std::time::Instant::now() < deadline);
            t.receive(&ctx);
            thread::sleep(std::time::Duration::from_millis(1));
        }
        let first_id = t.get(&photo).unwrap().id();
        let first_stamp = crate::jobs::FileStamp::read(&photo).unwrap();

        // Simulate swapping in a same-name SD card with a different image at the exact same path.
        std::fs::remove_file(&photo).unwrap();
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            48,
            32,
            image::Rgb([20, 20, 220]),
        ))
        .save(&photo)
        .unwrap();
        let second_stamp = crate::jobs::FileStamp::read(&photo).unwrap();
        assert_ne!(first_stamp, second_stamp);

        t.sync_stamp(&photo, second_stamp);
        assert!(
            t.get(&photo).is_none(),
            "stale card A thumbnail must be evicted"
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while t.get(&photo).is_none() {
            assert!(std::time::Instant::now() < deadline);
            t.receive(&ctx);
            thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_ne!(t.get(&photo).unwrap().id(), first_id);
        assert_eq!(t.cache[&photo].1, Some(second_stamp));
    }

    #[test]
    fn scrolling_bounds_cache_and_recovers_after_a_bad_image() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        let mut t = Thumbnails::new(&ctx);
        let mut items = files(500);
        let src = tmp.path().join("source.jpg");
        image::DynamicImage::new_rgb8(32, 24).save(&src).unwrap();
        for (i, item) in items.iter_mut().enumerate() {
            item.path = tmp.path().join(&item.path);
            if i != 3 {
                std::fs::copy(&src, &item.path).unwrap();
            }
        }
        for start in (0..500).step_by(50).chain([0]) {
            t.plan(&items, start..start + 50, Some(&items[start].path));
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !t.wanted.iter().all(|p| t.cache.contains_key(p)) {
                assert!(std::time::Instant::now() < deadline);
                t.receive(&ctx);
                thread::sleep(std::time::Duration::from_millis(1));
            }
            assert!(t.viewport_ready(&items));
            assert!(t.cache.len() <= CACHE_SIZE);
            for (i, item) in items.iter().enumerate().skip(start).take(50) {
                assert_eq!(t.get(&item.path).is_some(), i != 3);
            }
        }
    }

    #[test]
    fn selecting_distant_photos_reveals_their_cells_in_all_layouts() {
        use crate::{GalleryLayout, Mode, Workspace, vec2};
        for layout in [
            GalleryLayout::Grid,
            GalleryLayout::List,
            GalleryLayout::Vertical,
            GalleryLayout::Horizontal,
        ] {
            let ctx = Context::default();
            let mut ws =
                Workspace::new(&ctx, "missing-test-folder".into(), Mode::Independent, None);
            ws.visible = files(10_000);
            let mut tick = 0;
            for index in [0, 9999, 5000, 1] {
                ws.select(Some(ws.visible[index].path.clone()));
                for _ in 0..12 {
                    tick += 1;
                    let input = egui::RawInput {
                        time: Some(tick as f64 / 15.),
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(660., 480.),
                        )),
                        ..Default::default()
                    };
                    let _ = ctx.run(input, |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| ws.gallery(ui, layout));
                    });
                }
                let range = &ws.thumbs.last.as_ref().unwrap().0;
                assert!(range.contains(&index), "selected {index} outside {range:?}");
                assert!(range.len() < 40);
            }
        }
    }

    #[test]
    #[ignore = "requires local RAW samples, release-mode benchmark"]
    fn raw_gallery_sweep() {
        let ctx = Context::default();
        let mut t = Thumbnails::new(&ctx);
        let dir = std::env::var_os("NEFKON_GALLERY_DIR").expect("set NEFKON_GALLERY_DIR");
        let paths = nefkon_core::catalog::scan(Path::new(&dir)).unwrap();
        let items: Vec<_> = paths
            .into_iter()
            .filter(|p| nefkon_core::decode::is_raw(p))
            .map(|path| Item { path, jpeg: None })
            .collect();
        assert!(items.len() >= 1000);
        let start = std::time::Instant::now();
        let mut times = Vec::new();
        let last = items.len() - 40;
        for page in [0, last].into_iter().chain((40..last).step_by(40)) {
            let tick = std::time::Instant::now();
            let range = page..if page == last {
                items.len()
            } else {
                (page + 40).min(last)
            };
            t.plan(&items, range.clone(), Some(&items[page].path));
            while items[range.clone()]
                .iter()
                .any(|i| t.get(&i.path).is_none())
            {
                assert!(tick.elapsed().as_secs() < 20, "timeout at {page}");
                let _ = ctx.run(Default::default(), |ctx| t.receive(ctx));
                thread::sleep(std::time::Duration::from_millis(1));
            }
            times.push(tick.elapsed().as_secs_f64() * 1000.);
            assert!(t.viewport_ready(&items));
            assert!(t.cache.len() <= CACHE_SIZE);
        }
        println!(
            "first_40_ms={:.2} jump_last_40_ms={:.2} total_ms={:.2} count={} cache={}",
            times[0],
            times[1],
            start.elapsed().as_secs_f64() * 1000.,
            items.len(),
            t.cache.len()
        );
    }
}

#[cfg(all(test, target_os = "macos"))]
mod mac_tests {
    use super::*;
    use image::{ImageEncoder, Rgb, RgbImage, codecs::jpeg::JpegEncoder};

    #[test]
    fn image_io_respects_orientation_channels_and_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("测试 图.JPEG");
        let image = RgbImage::from_fn(600, 400, |x, y| {
            Rgb([
                if x < 300 { 255 } else { 0 },
                if y < 200 { 255 } else { 0 },
                0,
            ])
        });
        let mut enc = JpegEncoder::new(std::fs::File::create(&file).unwrap());
        // Little-endian IFD0, orientation 6 (90 degrees clockwise).
        enc.set_exif_metadata(
            b"II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0".to_vec(),
        )
        .unwrap();
        enc.encode_image(&image).unwrap();
        drop(enc);
        assert!(nefkon_desktop::jpeg_thumbnail(&file).is_some());
        let thumb = gallery_image(&file).unwrap();
        let [w, h] = thumb.size;
        assert!(w < h && h == 140);
        let [r, g, b, a] = thumb[(w / 4, h / 4)].to_array();
        assert!(r > 220 && g < 20 && b < 20 && a == 255);
        image
            .save_with_format(&file, image::ImageFormat::Png)
            .unwrap();
        assert!(nefkon_desktop::jpeg_thumbnail(&file).is_none());
        assert_eq!(gallery_image(&file).unwrap().size, [200, 133]);
        std::fs::write(&file, b"broken").unwrap();
        assert!(gallery_image(&file).is_none());
    }

    #[test]
    #[ignore = "release timing, synthetic 24 MP JPEG"]
    fn macos_gallery_benchmark() {
        use std::time::Instant;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("24mp.jpg");
        RgbImage::from_fn(6000, 4000, |x, y| {
            Rgb([(x / 8) as u8, (y / 8) as u8, (x ^ y) as u8])
        })
        .save(&file)
        .unwrap();
        assert!(nefkon_desktop::jpeg_thumbnail(&file).is_some());
        let legacy =
            || super::super::jobs::to_color(&nefkon_core::decode::thumbnail(&file).unwrap());
        let native = || gallery_image(&file).unwrap();
        let measure = |decode: &dyn Fn() -> egui::ColorImage| {
            let start = Instant::now();
            let image = decode();
            assert_eq!(image.size, [200, 133]);
            std::hint::black_box(image);
            start.elapsed()
        };
        let mut old = Vec::new();
        let mut new = Vec::new();
        for i in 0..12 {
            if i % 2 == 0 {
                old.push(measure(&legacy));
                new.push(measure(&native));
            } else {
                new.push(measure(&native));
                old.push(measure(&legacy));
            }
        }
        old.remove(0);
        new.remove(0);
        old.sort();
        new.sort();
        println!(
            "24 MP JPEG gallery n=11 median Rust={:?} ImageIO={:?}",
            old[5], new[5]
        );
    }
}

#[test]
#[ignore = "local Windows project JPEGs, native vs existing thumbnail"]
#[cfg(windows)]
fn windows_bare_jpeg_real_ab() {
    let root =
        PathBuf::from(std::env::var_os("NEFKON_JPEG_BENCH_DIR").expect("local copied JPEGs"));
    let mut paths: Vec<_> = std::fs::read_dir(root)
        .unwrap()
        .map(|p| p.unwrap().path())
        .filter(|p| p.extension().is_some_and(|v| v.eq_ignore_ascii_case("jpg")))
        .collect();
    paths.sort();
    let mut old = Vec::new();
    let mut new = Vec::new();
    let mut native_count = 0;
    for path in paths {
        let Some((size, rgba)) = nefkon_desktop::raster_thumbnail(&path, [200, 140]) else {
            println!(
                "JPEG {} fallback",
                path.file_name().unwrap().to_string_lossy()
            );
            continue;
        };
        native_count += 1;
        let expected = super::jobs::to_color(&nefkon_core::decode::thumbnail(&path).unwrap());
        let actual = egui::ColorImage::from_rgba_premultiplied(size, &rgba);
        assert_eq!(expected.size, actual.size);
        let channels = (0..expected.pixels.len())
            .flat_map(|i| {
                let a = expected.pixels[i].to_array();
                let b = actual.pixels[i].to_array();
                assert_eq!(a[3], b[3]);
                [
                    a[0].abs_diff(b[0]),
                    a[1].abs_diff(b[1]),
                    a[2].abs_diff(b[2]),
                ]
            })
            .collect::<Vec<_>>();
        let mae = channels.iter().map(|&x| f64::from(x)).sum::<f64>() / channels.len() as f64;
        let mse =
            channels.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>() / channels.len() as f64;
        let psnr = 10.0 * (255.0f64.powi(2) / mse.max(1e-12)).log10();
        println!(
            "JPEG {} size={size:?} mae={mae:.4} psnr={psnr:.2} max={}",
            path.file_name().unwrap().to_string_lossy(),
            channels.iter().max().unwrap()
        );
        for i in 0..4 {
            for native in [i % 2 == 0, i % 2 != 0] {
                let t = std::time::Instant::now();
                let image = if native {
                    gallery_image(&path).unwrap()
                } else {
                    super::jobs::to_color(&nefkon_core::decode::thumbnail(&path).unwrap())
                };
                let dt = t.elapsed().as_secs_f64() * 1000.;
                assert_eq!(image, if native { &actual } else { &expected }.clone());
                if native { new.push(dt) } else { old.push(dt) }
            }
        }
    }
    assert!(native_count > 0);
    println!("JPEG native_count={native_count} baseline_ms={old:?} native_ms={new:?}");
}

#[test]
#[ignore = "isolated local JPEG thumbnail worker RSS probe"]
#[cfg(windows)]
fn windows_bare_jpeg_worker_memory_probe() {
    let root =
        PathBuf::from(std::env::var_os("NEFKON_JPEG_BENCH_DIR").expect("local copied JPEGs"));
    let mode = std::env::var("NEFKON_JPEG_BENCH_MODE").unwrap();
    let mut paths: Vec<_> = std::fs::read_dir(root)
        .unwrap()
        .map(|p| p.unwrap().path())
        .filter(|p| {
            p.extension().is_some_and(|v| v.eq_ignore_ascii_case("jpg"))
                && p.file_name().is_some_and(|v| v != "DSC_4305.JPG")
        })
        .collect();
    paths.sort();
    assert_eq!(paths.len(), 10);
    let start = std::time::Instant::now();
    for _ in 0..4 {
        for path in &paths {
            let result = if mode == "native" {
                gallery_image(path).unwrap()
            } else {
                assert_eq!(mode, "fallback");
                super::jobs::to_color(&nefkon_core::decode::thumbnail(path).unwrap())
            };
            assert_eq!(result.size, [200, 133]);
            std::hint::black_box(result);
        }
    }
    println!(
        "JPEG mode={mode} images=40 elapsed_ms={:.2}",
        start.elapsed().as_secs_f64() * 1000.
    );
}

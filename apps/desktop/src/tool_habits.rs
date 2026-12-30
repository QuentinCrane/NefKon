//! Local, opt-in recommendations. Only tool-group usage is stored; never paths,
//! image contents, edit values or identities. An order is frozen until restart
//! or an explicit refresh, so controls cannot move during an interaction.
use super::tool_order::Block;
use eframe::egui::Ui;
use nefkon_core::{Result, catalog::Edits};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const QUIET: Duration = Duration::from_millis(900);
const HALF_LIFE: f64 = 14. * 24. * 3600.;
const LIMIT: usize = 16 * 1024;
const MIN_EVENTS: u32 = 2;
const MAX_PINNED: usize = 3;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
struct Usage {
    events: u32,
    score: f64,
    updated: u64,
}
impl Usage {
    fn score_at(self, now: u64) -> f64 {
        self.score * 2_f64.powf(-(now.saturating_sub(self.updated) as f64) / HALF_LIFE)
    }
    fn add(&mut self, now: u64) {
        let now = now.max(self.updated);
        self.score = (self.score_at(now) + 1.).min(1_000_000.);
        self.events = self.events.saturating_add(1);
        self.updated = now;
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    version: u32,
    enabled: bool,
    tools: BTreeMap<String, Usage>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            version: 1,
            enabled: false,
            tools: BTreeMap::new(),
        }
    }
}
impl Settings {
    fn validate(&self) -> Result<()> {
        if self.version != 1
            || self.tools.len() > Block::ALL.len()
            || self.tools.iter().any(|(key, v)| {
                !Block::ALL.iter().any(|b| key == &format!("{b:?}"))
                    || !v.score.is_finite()
                    || !(0. ..=1_000_000.).contains(&v.score)
            })
        {
            return Err("invalid local tool recommendations".into());
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct ToolHabits {
    settings: Settings,
    /// Session snapshot, not updated on a drag, click, or slider movement.
    recommended: Vec<Block>,
    last_seen: HashMap<Block, Instant>,
    writer: Option<Writer>,
}

// Only the initial opt-in, explicit controls or close may wait for persistence.
// Slider/gesture updates send tiny bounded-frequency snapshots to one worker.
struct WriteTask {
    path: PathBuf,
    settings: Settings,
    done: Option<std::sync::mpsc::Sender<Result<()>>>,
}
struct Writer {
    send: Option<std::sync::mpsc::Sender<WriteTask>>,
    errors: std::sync::mpsc::Receiver<String>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Writer {
    fn start() -> Self {
        let (send, recv) = std::sync::mpsc::channel::<WriteTask>();
        let (error, errors) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            for job in recv {
                let result = write(&job.path, &job.settings);
                if let Some(done) = job.done {
                    let _ = done.send(result);
                } else if let Err(e) = result {
                    let _ = error.send(e.to_string());
                }
            }
        });
        Self {
            send: Some(send),
            errors,
            thread: Some(thread),
        }
    }
    fn enqueue(&self, path: PathBuf, settings: Settings, wait: bool) -> Result<()> {
        let (done, ack) = std::sync::mpsc::channel();
        self.send
            .as_ref()
            .ok_or("tool writer closed")?
            .send(WriteTask {
                path,
                settings,
                done: wait.then_some(done),
            })
            .map_err(|_| "tool writer closed")?;
        if wait {
            ack.recv().map_err(|_| "tool writer stopped")??;
        }
        Ok(())
    }
}
impl Drop for Writer {
    fn drop(&mut self) {
        drop(self.send.take());
        if let Some(worker) = self.thread.take() {
            let _ = worker.join();
        }
    }
}
fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn key(block: Block) -> String {
    format!("{block:?}")
}
fn eligible(block: Block) -> bool {
    !matches!(block, Block::Version | Block::Output | Block::Batch)
}
fn label(block: Block) -> &'static str {
    match block {
        Block::Basic => "基础",
        Block::Picture => "色彩风格",
        Block::Dynamic => "动态范围",
        Block::Color => "亮度与色彩",
        Block::Curve => "曲线",
        Block::Lch => "颜色调整",
        Block::Portrait => "人像",
        Block::Detail => "细节与降噪",
        Block::Local => "局部调整",
        Block::Crop => "裁剪与构图",
        Block::Lens => "镜头校正",
        Block::Version => "历史",
        Block::Output => "输出",
        Block::Batch => "批量",
    }
}
fn path_for_preferences(path: &Path) -> PathBuf {
    path.with_file_name("tool-habits.toml")
}
fn read(path: &Path) -> Result<Settings> {
    let f = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Settings::default()),
        Err(e) => return Err(e.into()),
    };
    let mut data = String::new();
    f.take((LIMIT + 1) as u64).read_to_string(&mut data)?;
    if data.len() > LIMIT {
        return Err("tool recommendations file too large".into());
    }
    let settings: Settings = toml::from_str(&data)?;
    settings.validate()?;
    Ok(settings)
}
fn write(path: &Path, data: &Settings) -> Result<()> {
    data.validate()?;
    let dir = path.parent().ok_or("missing settings directory")?;
    fs::create_dir_all(dir)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    lock.try_lock().map_err(|_| "tool recommendations busy")?;
    // Fail closed rather than overwriting an invalid file unexpectedly.
    read(path)?;
    let bytes = toml::to_string_pretty(data)?;
    if bytes.len() > LIMIT {
        return Err("tool recommendations file too large".into());
    }
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes.as_bytes())?;
    tmp.as_file().sync_all()?;
    if path.exists() {
        tmp.persist(path)?;
    } else {
        tmp.persist_noclobber(path)?;
    }
    Ok(())
}

impl ToolHabits {
    pub(super) fn load(preference_path: Option<&Path>, baseline: &[Block]) -> Result<Self> {
        let settings = match preference_path {
            Some(path) => read(&path_for_preferences(path))?,
            None => Settings::default(),
        };
        let mut this = Self {
            settings,
            ..Self::default()
        };
        this.refresh_at(baseline, unix_now());
        Ok(this)
    }
    fn persist(&mut self, preference_path: Option<&Path>) -> Result<()> {
        if let Some(path) = preference_path {
            if let Some(writer) = &self.writer {
                writer.enqueue(path_for_preferences(path), self.settings.clone(), true)?;
            } else {
                write(&path_for_preferences(path), &self.settings)?;
            }
        }
        Ok(())
    }
    fn queue_persist(&mut self, preference_path: Option<&Path>) -> Result<()> {
        if let Some(path) = preference_path {
            self.writer.get_or_insert_with(Writer::start).enqueue(
                path_for_preferences(path),
                self.settings.clone(),
                false,
            )?;
        }
        Ok(())
    }
    pub(super) fn poll_error(&self) -> Option<String> {
        self.writer.as_ref()?.errors.try_iter().last()
    }
    pub(super) fn flush(&mut self, preference_path: Option<&Path>) -> Result<()> {
        if self.writer.is_some() {
            self.persist(preference_path)?;
        }
        Ok(())
    }
    /// Call after a valid, actual change in a tool block. Repeated frames in a
    /// single continuous drag only count once, including the trailing pause.
    pub(super) fn record(
        &mut self,
        block: Block,
        before: &Edits,
        after: &Edits,
        preference_path: Option<&Path>,
    ) -> Result<()> {
        if before != after
            && after.validate().is_ok()
            && self.note_at(block, Instant::now(), unix_now())
        {
            self.queue_persist(preference_path)?;
        }
        Ok(())
    }
    /// For genuine tool commands not expressed as direct Edits changes (e.g. rotate).
    /// Invoke only when the requested operation really succeeded.
    pub(super) fn record_action(
        &mut self,
        block: Block,
        preference_path: Option<&Path>,
    ) -> Result<()> {
        if self.note_at(block, Instant::now(), unix_now()) {
            self.queue_persist(preference_path)?;
        }
        Ok(())
    }
    fn note_at(&mut self, block: Block, instant: Instant, now: u64) -> bool {
        if !self.settings.enabled || !eligible(block) {
            return false;
        }
        let previous = self.last_seen.insert(block, instant);
        if previous.is_some_and(|p| instant.saturating_duration_since(p) < QUIET) {
            return false;
        }
        self.settings.tools.entry(key(block)).or_default().add(now);
        true
    }
    fn refresh_at(&mut self, baseline: &[Block], now: u64) {
        self.recommended.clear();
        if !self.settings.enabled {
            return;
        }
        let mut scores: Vec<_> = baseline
            .iter()
            .copied()
            .filter(|b| eligible(*b))
            .filter_map(|b| {
                let s = self.settings.tools.get(&key(b))?;
                let score = s.score_at(now);
                (s.events >= MIN_EVENTS && score >= 0.25).then_some((b, score))
            })
            .collect();
        // Stable sort preserves the manually configured order for tied scores.
        scores.sort_by(|a, b| b.1.total_cmp(&a.1));
        self.recommended = scores
            .into_iter()
            .take(MAX_PINNED)
            .map(|(b, _)| b)
            .collect();
    }
    /// Do not change the saved manual ordering. Move only eligible editing tools
    /// within editing slots; historical/export/batch commands stay put.
    pub(super) fn is_recommended(&self, block: Block) -> bool {
        self.settings.enabled && self.recommended.contains(&block)
    }
    pub(super) fn order(&self, baseline: &[Block], compact: bool) -> Vec<Block> {
        if !self.settings.enabled {
            return baseline.to_vec();
        }
        let use_here = |b: Block| eligible(b) && (!compact || b != Block::Color);
        let mut ordered = Vec::new();
        for b in self.recommended.iter().copied() {
            if use_here(b) && baseline.contains(&b) && !ordered.contains(&b) {
                ordered.push(b);
            }
        }
        for b in baseline.iter().copied() {
            if use_here(b) && !ordered.contains(&b) {
                ordered.push(b);
            }
        }
        let mut next = ordered.into_iter();
        baseline
            .iter()
            .copied()
            .map(|b| {
                if use_here(b) {
                    next.next().unwrap_or(b)
                } else {
                    b
                }
            })
            .collect()
    }
    /// Render the compact local recommendation controls in an existing tool UI.
    /// Caller can display any returned save error in its normal status area.
    pub(super) fn controls(
        &mut self,
        ui: &mut Ui,
        baseline: &[Block],
        preference_path: Option<&Path>,
    ) -> Result<()> {
        let mut enabled = self.settings.enabled;
        let mut save = false;
        ui.horizontal(|ui| {
            if ui.checkbox(&mut enabled, "常用工具推荐").on_hover_text("仅在本机记录使用次数和最近操作时间；不保存照片或调整值。顺序在下次启动或手动更新时改变。").changed() { self.settings.enabled = enabled; self.last_seen.clear(); self.refresh_at(baseline, unix_now()); save = true; }
            if enabled && ui.small_button("更新").on_hover_text("根据目前使用习惯更新建议顺序").clicked() { self.refresh_at(baseline, unix_now()); }
        });
        if enabled {
            if self.recommended.is_empty() {
                ui.weak("使用几次编辑工具后自动生成推荐。");
            } else {
                ui.weak(format!(
                    "已推荐：{}",
                    self.recommended
                        .iter()
                        .map(|b| label(*b))
                        .collect::<Vec<_>>()
                        .join(" · ")
                ));
            }
            if ui
                .small_button("清除使用记录")
                .on_hover_text("恢复原有手动顺序，清空本机工具记录")
                .clicked()
            {
                self.settings.tools.clear();
                self.last_seen.clear();
                self.recommended.clear();
                save = true;
            }
        }
        if save {
            self.persist(preference_path)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_counts_once_and_ranking_stays_frozen_until_refresh() {
        let mut h = ToolHabits::default();
        h.settings.enabled = true;
        let t = Instant::now();
        let now = 1_000_000;
        assert!(h.note_at(Block::Detail, t, now));
        for i in 1..15 {
            assert!(!h.note_at(Block::Detail, t + Duration::from_millis(i * 100), now));
        }
        assert_eq!(h.settings.tools["Detail"].events, 1);
        assert!(h.note_at(Block::Detail, t + Duration::from_secs(3), now + 3));
        assert_eq!(h.order(&Block::ALL, false), Block::ALL);
        h.refresh_at(&Block::ALL, now + 3);
        assert_eq!(h.order(&Block::ALL, false)[0], Block::Detail);
        assert_eq!(h.order(&Block::ALL, false)[11..], Block::ALL[11..]);
        assert!(!h.note_at(Block::Output, t + Duration::from_secs(5), now + 5));
    }
    #[test]
    fn recommendation_recency_opt_out_and_persistence() {
        let root = tempfile::tempdir().unwrap();
        let prefs = root.path().join("preferences.toml");
        let mut h = ToolHabits::default();
        let t = Instant::now();
        let now = 10_000_000;
        assert!(!h.note_at(Block::Basic, t, now));
        h.settings.enabled = true;
        for (b, seconds) in [
            (Block::Picture, 0),
            (Block::Picture, 2),
            (Block::Detail, 3),
            (Block::Detail, 5),
        ] {
            assert!(h.note_at(b, t + Duration::from_secs(seconds), now + seconds));
        }
        h.settings.tools.get_mut("Picture").unwrap().updated = now - 60 * 86400;
        h.refresh_at(&Block::ALL, now + 5);
        assert_eq!(h.order(&Block::ALL, false)[0], Block::Detail);
        h.persist(Some(&prefs)).unwrap();
        assert!(!prefs.exists());
        assert_eq!(read(&path_for_preferences(&prefs)).unwrap(), h.settings);
        h.settings.enabled = false;
        assert_eq!(h.order(&Block::ALL, false), Block::ALL);
        assert!(!h.note_at(Block::Detail, t + Duration::from_secs(20), now + 20));
    }
    #[test]
    fn background_writer_flushes_latest_snapshot_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let prefs = dir.path().join("prefs.toml");
        let mut h = ToolHabits::default();
        h.settings.enabled = true;
        h.queue_persist(Some(&prefs)).unwrap();
        h.settings.tools.insert(
            "Basic".into(),
            Usage {
                events: 2,
                score: 2.,
                updated: unix_now(),
            },
        );
        h.queue_persist(Some(&prefs)).unwrap();
        h.flush(Some(&prefs)).unwrap();
        assert_eq!(read(&path_for_preferences(&prefs)).unwrap(), h.settings);
    }
    #[test]
    fn invalid_file_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("tool-habits.toml");
        fs::write(&p, "wrong = 'field'").unwrap();
        assert!(write(&p, &Settings::default()).is_err());
        assert_eq!(fs::read_to_string(&p).unwrap(), "wrong = 'field'");
    }
}

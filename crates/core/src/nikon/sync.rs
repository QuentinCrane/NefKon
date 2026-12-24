//! Per-user exposure agreements for existing, verified NX Studio sidecars.
//! A photo directory alone must never grant permission to automatically write.
use super::*;
use crate::recipe;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::PathBuf,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Independent,
    Automatic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Unlinked,
    Equal,
    Incoming,
    Outgoing,
    Conflict,
    OtherChanges,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    TakeNikon,
    SendLocal,
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
struct Agreement {
    version: u8,
    photo: String,
    // Fingerprint the exact packet with a fixed placeholder gain.
    other_fields: String,
    hundredths: i16,
}

fn hundredths(value: f32) -> Result<i16> {
    let units = (value * 100.).round();
    if !value.is_finite() || units.abs() > 500. || (value - units / 100.).abs() > 0.00001 {
        return Err("曝光值不在可核对的百分之一档范围内".into());
    }
    Ok(units as i16)
}
fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn identity(photo: &Path) -> Result<String> {
    let mut input = File::open(photo)?;
    let mut h = Sha256::new();
    let mut buf = vec![0; 128 * 1024];
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(format!("{:x}", h.finalize()))
}
fn bounded(path: &Path) -> Result<Option<String>> {
    let f = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let mut s = String::new();
    f.take(4097).read_to_string(&mut s)?;
    if s.len() > 4096 {
        return Err("同步记录过大".into());
    }
    Ok(Some(s))
}
fn lock(dir: &Path) -> Result<File> {
    fs::create_dir_all(dir)?;
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("sync.lock"))?;
    f.try_lock().map_err(|_| "另一个窗口正在同步")?;
    Ok(f)
}
fn stage(path: &Path, data: &str) -> Result<tempfile::NamedTempFile> {
    let mut f = tempfile::NamedTempFile::new_in(path.parent().ok_or("无目标目录")?)?;
    f.write_all(data.as_bytes())?;
    f.as_file().sync_all()?;
    Ok(f)
}
fn write_settings(path: &Path, text: &str) -> Result<()> {
    let f = stage(path, text)?;
    if path.try_exists()? {
        f.persist(path)?;
    } else {
        f.persist_noclobber(path)?;
    }
    Ok(())
}
pub fn mode(root: &Path) -> Result<Option<Mode>> {
    match bounded(&root.join("mode"))?.as_deref() {
        None => Ok(None),
        Some("independent") => Ok(Some(Mode::Independent)),
        Some("exposure-v1") => Ok(Some(Mode::Automatic)),
        _ => Err("未知同步选项，已停止自动同步".into()),
    }
}
pub fn set_mode(root: &Path, chosen: Mode) -> Result<()> {
    let _lock = lock(root)?;
    mode(root)?;
    write_settings(
        &root.join("mode"),
        match chosen {
            Mode::Independent => "independent",
            Mode::Automatic => "exposure-v1",
        },
    )
}
fn record(root: &Path, photo: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(photo)?;
    let key = digest(absolute.to_str().ok_or("路径无法编码")?.as_bytes());
    Ok(root.join(format!("{key}.toml")))
}
pub fn linked(root: &Path, photo: &Path) -> Result<bool> {
    Ok(record(root, photo)?.try_exists()?)
}

/// Revoking permission never changes either application's edits or backups.
pub fn unlink(root: &Path, photo: &Path) -> Result<()> {
    let _lock = lock(root)?;
    let p = record(root, photo)?;
    if p.try_exists()? {
        fs::remove_file(p)?;
    }
    Ok(())
}

fn classify(base: Option<&Agreement>, current: &Agreement, local: i16) -> State {
    let Some(old) = base else {
        return State::Unlinked;
    };
    if current.other_fields != old.other_fields {
        State::OtherChanges
    } else if local == current.hundredths {
        State::Equal
    } else if local == old.hundredths {
        State::Incoming
    } else if current.hundredths == old.hundredths {
        State::Outgoing
    } else {
        State::Conflict
    }
}

#[derive(PartialEq)]
pub struct Plan {
    root: PathBuf,
    photo: PathBuf,
    previous: Option<Agreement>,
    current: Agreement,
    local: Edits,
    packet_hash: String,
}
pub struct Saved {
    pub recipe: recipe::Snapshot,
    pub edits: Edits,
    pub backup: Option<PathBuf>,
}
impl Plan {
    pub fn inspect(root: &Path, photo: &Path, local: Edits, snapshot: &Snapshot) -> Result<Self> {
        if !photo
            .extension()
            .is_some_and(|v| v.eq_ignore_ascii_case("nef"))
            || sidecar_for(photo).as_ref() != Some(&snapshot.path)
            || !fs::symlink_metadata(photo)?.is_file()
            || !fs::symlink_metadata(&snapshot.path)?.is_file()
            || !fs::symlink_metadata(snapshot.path.parent().ok_or("无旁文件目录")?)?.is_dir()
            || crate::photo::read(photo)?.model.trim() != "NIKON Z 30"
        {
            return Err("仅支持已验证的 Z30 NEF 和原位旁文件".into());
        }
        local.validate()?;
        if local.bypass || local.disabled_groups & 4 != 0 {
            return Err("请先启用曝光调整".into());
        }
        hundredths(local.ev)?;
        let gain = hundredths(snapshot.fields.exposure_ev.ok_or("没有已启用的曝光值")?)?;
        let other_fields = digest(snapshot.exposure_packet(0.)?.as_bytes());
        let previous: Option<Agreement> = bounded(&record(root, photo)?)?
            .as_deref()
            .map(toml::from_str)
            .transpose()?;
        let hash = identity(photo)?;
        if let Some(old) = &previous
            && (old.version != 1 || old.photo != hash || !(-500..=500).contains(&old.hundredths))
        {
            return Err("照片内容或同步记录已变化，保留两端数据".into());
        }
        Ok(Self {
            root: root.to_owned(),
            photo: photo.to_owned(),
            previous,
            current: Agreement {
                version: 1,
                photo: hash,
                other_fields,
                hundredths: gain,
            },
            local,
            packet_hash: digest(snapshot.xml.as_bytes()),
        })
    }
    pub fn state(&self) -> State {
        classify(
            self.previous.as_ref(),
            &self.current,
            (self.local.ev * 100.).round() as i16,
        )
    }
    pub fn previous_ev(&self) -> Option<f32> {
        self.previous.as_ref().map(|a| a.hundredths as f32 / 100.)
    }
    pub fn current_ev(&self) -> f32 {
        self.current.hundredths as f32 / 100.
    }
    pub fn commit(
        &self,
        snapshot: &Snapshot,
        old: &recipe::Snapshot,
        direction: Direction,
        automatic: bool,
    ) -> Result<Saved> {
        let _lock = lock(&self.root)?;
        if automatic
            && (mode(&self.root)? != Some(Mode::Automatic)
                || !matches!(
                    (self.state(), direction),
                    (State::Incoming, Direction::TakeNikon)
                        | (State::Outgoing, Direction::SendLocal)
                        | (State::Equal, _)
                ))
        {
            return Err("须先人工核对两端曝光".into());
        }
        // Allow reading but refuse concurrent in-place writers. The packet
        // must still be renameable for the final same-directory replacement.
        #[cfg(windows)]
        let (_source_guard, _record_guard) = {
            use std::os::windows::fs::OpenOptionsExt;
            (
                OpenOptions::new()
                    .read(true)
                    .share_mode(1)
                    .open(&self.photo)?,
                OpenOptions::new()
                    .read(true)
                    .share_mode(1 | 4)
                    .open(&snapshot.path)?,
            )
        };
        if Self::inspect(&self.root, &self.photo, self.local, snapshot)? != *self {
            return Err("同步基准已改变，请重新核对".into());
        }
        snapshot.check_current()?;
        old.verify(&self.photo)?;
        let existing = recipe::load(&self.photo)?.1;
        if automatic && existing != Some(self.local) {
            return Err("本地配方已变化或丢失".into());
        }
        let mut edits = self.local;
        if direction == Direction::TakeNikon {
            edits.ev = self.current_ev();
        }
        let value = hundredths(edits.ev)?;
        let mut backup = None;
        let replacement = if value != self.current.hundredths {
            if fs::metadata(&snapshot.path)?.permissions().readonly() {
                return Err("尼康记录为只读，解除只读后可按 Ctrl+S 重试".into());
            }
            let xml = snapshot.exposure_packet(value as f32 / 100.)?;
            let folder = self.root.join("backups").join(&self.current.photo);
            fs::create_dir_all(&folder)?;
            let path = folder.join(format!("{}.nksc", self.packet_hash));
            if !path.try_exists()? {
                stage(&path, &snapshot.xml)?.persist_noclobber(&path)?;
            }
            if packet(&path)? != snapshot.xml {
                return Err("原记录备份校验失败".into());
            }
            backup = Some(path);
            Some((stage(&snapshot.path, &xml)?, xml))
        } else {
            None
        };
        let saved = if existing == Some(edits) {
            old.clone()
        } else {
            recipe::save(&self.photo, old, edits)?
        };
        saved.verify(&self.photo)?;
        snapshot.check_current()?;
        if let Some((file, new_xml)) = replacement {
            if fs::metadata(&snapshot.path)?.permissions().readonly() {
                return Err("尼康记录为只读".into());
            }
            // The original is backed up first. Replacement is a single rename
            // in NKSC_PARAM. Never remove a record as a fallback.
            // MoveFileEx may reject replacement while our own read handle
            // is open even with FILE_SHARE_DELETE. Hold the handle through
            // verification and release it immediately before the rename.
            snapshot.check_current()?;
            #[cfg(windows)]
            drop(_record_guard);
            file.persist(&snapshot.path)?;
            if packet(&snapshot.path)? != new_xml {
                return Err("尼康旁文件提交后内容变化，请核对备份".into());
            }
        }
        let agreement = Agreement {
            version: 1,
            photo: self.current.photo.clone(),
            other_fields: self.current.other_fields.clone(),
            hundredths: value,
        };
        write_settings(
            &record(&self.root, &self.photo)?,
            &toml::to_string(&agreement)?,
        )?;
        Ok(Saved {
            recipe: saved,
            edits,
            backup,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn base(value: i16) -> Agreement {
        Agreement {
            version: 1,
            photo: "photo".into(),
            other_fields: "fields".into(),
            hundredths: value,
        }
    }
    #[test]
    fn three_way_direction_and_foreign_metadata() {
        let b = base(100);
        let old = Some(&b);
        assert_eq!(classify(None, &b, 100), State::Unlinked);
        assert_eq!(classify(old, &b, 50), State::Outgoing);
        assert_eq!(classify(old, &base(75), 100), State::Incoming);
        assert_eq!(classify(old, &base(75), 75), State::Equal);
        assert_eq!(classify(old, &base(75), 50), State::Conflict);
        assert_eq!(
            classify(
                old,
                &Agreement {
                    other_fields: "new".into(),
                    ..base(100)
                },
                50
            ),
            State::OtherChanges
        );
    }
    #[test]
    fn normalize_observed_gain_without_hiding_finer_edits() {
        assert_eq!(hundredths(0.7500006).unwrap(), 75);
        assert_eq!(hundredths(-0.2500002).unwrap(), -25);
        for ev in [0.751, 4.9999, 5.1, f32::INFINITY, f32::NAN] {
            assert!(hundredths(ev).is_err())
        }
    }
    #[test]
    fn unlink_is_scoped_to_one_photo_and_settings_profile() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a").join("same.NEF");
        let b = d.path().join("b").join("same.NEF");
        let r = d.path().join("user1");
        let s = d.path().join("user2");
        for root in [&r, &s] {
            fs::create_dir_all(root).unwrap();
            for photo in [&a, &b] {
                fs::write(record(root, photo).unwrap(), "saved").unwrap();
            }
        }
        unlink(&r, &a).unwrap();
        assert!(!linked(&r, &a).unwrap());
        assert!(linked(&r, &b).unwrap());
        assert!(linked(&s, &a).unwrap());
    }
    #[test]
    fn settings_locked_invalid_or_unset_do_not_grant_permission() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        assert_eq!(mode(root).unwrap(), None);
        set_mode(root, Mode::Independent).unwrap();
        let held = lock(root).unwrap();
        assert!(set_mode(root, Mode::Automatic).is_err());
        drop(held);
        assert_eq!(mode(root).unwrap(), Some(Mode::Independent));
        set_mode(root, Mode::Automatic).unwrap();
        assert_eq!(mode(root).unwrap(), Some(Mode::Automatic));
        fs::write(root.join("mode"), "unknown").unwrap();
        assert!(mode(root).is_err());
        assert!(set_mode(root, Mode::Automatic).is_err());
    }
}

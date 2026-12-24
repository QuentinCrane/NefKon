//! Per-user field agreements for existing, verified NX Studio sidecars.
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scope {
    #[default]
    Exposure,
    Selection,
    Both,
}
impl Scope {
    pub fn exposure(self) -> bool {
        self != Self::Selection
    }
    pub fn selection(self) -> bool {
        self != Self::Exposure
    }
    fn legacy(&self) -> bool {
        *self == Self::Exposure
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Exposure => "仅曝光",
            Self::Selection => "仅评级和标签",
            Self::Both => "曝光、评级和标签",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Values {
    pub(super) hundredths: i16,
    pub(super) marks: Option<Marks>,
}
impl Values {
    fn from_edits(scope: Scope, edit: &Edits) -> Result<Self> {
        let hundredths = if scope.exposure() {
            if edit.bypass || edit.disabled_groups & 4 != 0 {
                return Err("请先启用曝光调整".into());
            }
            hundredths(edit.ev)?
        } else {
            0
        };
        let marks = scope.selection().then(|| Marks::from_edits(edit));
        if let Some(m) = marks {
            m.validate()?;
        }
        Ok(Self { hundredths, marks })
    }
    fn apply(self, scope: Scope, mut edit: Edits) -> Result<Edits> {
        if scope.exposure() {
            edit.ev = self.hundredths as f32 / 100.;
        }
        if let Some(m) = self.marks {
            edit.rating = m.rating;
            edit.label = m.label;
        }
        edit.validate()?;
        Ok(edit)
    }
}
#[derive(Serialize, Deserialize, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
struct Agreement {
    version: u8,
    photo: String,
    #[serde(default, skip_serializing_if = "Scope::legacy")]
    scope: Scope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    marks: Option<Marks>,
    // Exact fingerprint with just the agreed fields neutralized.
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

/// Keep the exact pair shown in the confirmation dialog. A rename never
/// grants automatic write permission for another path.
pub struct RenamePlan {
    root: Option<PathBuf>,
    source: PathBuf,
    pair: Option<(Snapshot, String)>,
}

impl RenamePlan {
    pub fn inspect(root: Option<&Path>, source: &Path) -> Result<Self> {
        let side = sidecar_for(source).ok_or("无旁文件路径")?;
        if let Some(dir) = root
            && linked(dir, source)?
        {
            return Err("请先在「核对尼康旁文件」中解除当前照片的同步关联。".into());
        }
        let pair = if side.try_exists()? {
            if root.is_none()
                || !source
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("nef"))
                || !fs::symlink_metadata(source)?.is_file()
                || !fs::symlink_metadata(&side)?.is_file()
                || !fs::symlink_metadata(side.parent().ok_or("无旁文件目录")?)?.is_dir()
                || crate::photo::read(source)?.model.trim() != "NIKON Z 30"
            {
                return Err("此照片带有尼康记录，当前只支持已验证的 Z30 NEF 配对重命名。".into());
            }
            let snapshot = Snapshot::open(&side)?;
            super::exchange::verified_container(&Document::parse(&snapshot.xml)?, &snapshot.xml)?;
            Some((snapshot, identity(source)?))
        } else {
            None
        };
        Ok(Self {
            root: root.map(Path::to_owned),
            source: source.to_owned(),
            pair,
        })
    }

    pub fn sidecar(&self) -> Option<&Path> {
        self.pair.as_ref().map(|(packet, _)| packet.path.as_path())
    }

    pub fn commit(self, new_name: &str, confirmed: bool) -> Result<PathBuf> {
        crate::file_ops::validate_leaf(new_name)?;
        let target = self.source.with_file_name(new_name);
        let _guard = if let Some(root) = self.root.as_deref() {
            let guard = lock(root)?;
            if linked(root, &self.source)? || linked(root, &target)? {
                return Err("原名称或目标名称存在同步关联，请先解除关联或换用新名称。".into());
            }
            Some(guard)
        } else {
            None
        };
        if let Some((packet, expected)) = &self.pair {
            if !confirmed || identity(&self.source)? != *expected {
                return Err("尚未确认或照片已经变化，请重新核对。".into());
            }
            crate::file_ops::rename_checked(&self.source, new_name, Some(packet))
        } else {
            crate::file_ops::rename_photo(&self.source, new_name)
        }
    }
}

impl Agreement {
    fn values(&self) -> Values {
        Values {
            hundredths: self.hundredths,
            marks: self.marks,
        }
    }
    fn valid(&self) -> bool {
        self.version == if self.scope.selection() { 2 } else { 1 }
            && self.scope.selection() == self.marks.is_some()
            && self.marks.is_none_or(|m| m.validate().is_ok())
            && (-500..=500).contains(&self.hundredths)
            && (self.scope.exposure() || self.hundredths == 0)
    }
}
fn classify(base: Option<&Agreement>, current: &Agreement, local: Values) -> State {
    let Some(old) = base else {
        return State::Unlinked;
    };
    if old.scope != current.scope || old.other_fields != current.other_fields {
        State::OtherChanges
    } else if local == current.values() {
        State::Equal
    } else if local == old.values() {
        State::Incoming
    } else if current.values() == old.values() {
        State::Outgoing
    } else {
        State::Conflict
    }
}

// Normalize every agreed field for fingerprints. For real writes, keep
// the exact spelling of an unchanged Gain, including NX's rounding residue.
pub(super) fn replacement(
    snapshot: &Snapshot,
    scope: Scope,
    current: Values,
    desired: Values,
) -> Result<String> {
    if scope == Scope::Both && current.hundredths == desired.hundredths {
        return snapshot.with_marks(desired.marks.ok_or("缺少选片记录")?);
    }
    patch(snapshot, scope, desired)
}

fn patch(snapshot: &Snapshot, scope: Scope, values: Values) -> Result<String> {
    let xml = if scope.exposure() {
        snapshot.exposure_packet(values.hundredths as f32 / 100.)?
    } else {
        snapshot.xml.clone()
    };
    if let Some(m) = values.marks {
        Snapshot {
            path: snapshot.path.clone(),
            fields: parse(&xml)?,
            xml,
        }
        .with_marks(m)
    } else {
        Ok(xml)
    }
}

#[derive(PartialEq)]
pub struct Plan {
    root: PathBuf,
    photo: PathBuf,
    previous: Option<Agreement>,
    current: Agreement,
    local: Edits,
    local_values: Values,
    packet_hash: String,
}
pub struct Saved {
    pub scope: Scope,
    pub recipe: recipe::Snapshot,
    pub edits: Edits,
    pub backup: Option<PathBuf>,
}
impl Plan {
    pub fn inspect(root: &Path, photo: &Path, local: Edits, snapshot: &Snapshot) -> Result<Self> {
        Self::inspect_scope(root, photo, local, snapshot, None)
    }
    pub fn inspect_scope(
        root: &Path,
        photo: &Path,
        local: Edits,
        snapshot: &Snapshot,
        requested: Option<Scope>,
    ) -> Result<Self> {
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
        let previous: Option<Agreement> = bounded(&record(root, photo)?)?
            .as_deref()
            .map(toml::from_str)
            .transpose()?;
        let scope = previous
            .as_ref()
            .map(|old| old.scope)
            .or(requested)
            .unwrap_or_else(|| {
                if snapshot.fields.exposure_ev.is_some() {
                    Scope::Exposure
                } else {
                    Scope::Selection
                }
            });
        if requested.is_some_and(|v| v != scope) {
            return Err("请先解除原有关联，再更改同步范围".into());
        }
        let local_values = Values::from_edits(scope, &local)?;
        let gain = if scope.exposure() {
            hundredths(snapshot.fields.exposure_ev.ok_or("没有已启用的曝光值")?)?
        } else {
            0
        };
        let marks = if scope.selection() {
            Some(snapshot.marks()?)
        } else {
            None
        };
        let other_fields = digest(
            patch(
                snapshot,
                scope,
                Values {
                    hundredths: 0,
                    marks: marks.map(|_| Marks::default()),
                },
            )?
            .as_bytes(),
        );
        let hash = identity(photo)?;
        if let Some(old) = &previous
            && (!old.valid() || old.photo != hash)
        {
            return Err("照片内容或同步记录已变化，保留两端数据".into());
        }
        Ok(Self {
            root: root.to_owned(),
            photo: photo.to_owned(),
            previous,
            current: Agreement {
                version: if scope.selection() { 2 } else { 1 },
                scope,
                marks,
                photo: hash,
                other_fields,
                hundredths: gain,
            },
            local,
            local_values,
            packet_hash: digest(snapshot.xml.as_bytes()),
        })
    }
    pub fn scope(&self) -> Scope {
        self.current.scope
    }
    pub fn state(&self) -> State {
        classify(self.previous.as_ref(), &self.current, self.local_values)
    }
    pub fn same(&self) -> bool {
        self.local_values == self.current.values()
    }
    pub fn unchanged(&self) -> bool {
        self.previous.as_ref() == Some(&self.current)
    }
    pub fn previous_ev(&self) -> Option<f32> {
        self.previous
            .as_ref()
            .filter(|a| a.scope.exposure())
            .map(|a| a.hundredths as f32 / 100.)
    }
    pub fn previous_marks(&self) -> Option<Marks> {
        self.previous.as_ref()?.marks
    }
    pub fn current_marks(&self) -> Option<Marks> {
        self.current.marks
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
            return Err("须先人工核对两端记录".into());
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
        if Self::inspect_scope(
            &self.root,
            &self.photo,
            self.local,
            snapshot,
            Some(self.scope()),
        )? != *self
        {
            return Err("同步基准已改变，请重新核对".into());
        }
        snapshot.check_current()?;
        old.verify(&self.photo)?;
        let existing = recipe::load(&self.photo)?.1;
        if automatic && existing != Some(self.local) {
            return Err("本地配方已变化或丢失".into());
        }
        let edits = match direction {
            Direction::TakeNikon => self.current.values().apply(self.scope(), self.local)?,
            Direction::SendLocal => self.local,
        };
        let value = Values::from_edits(self.scope(), &edits)?;
        let mut backup = None;
        let replacement = if value != self.current.values() {
            if fs::metadata(&snapshot.path)?.permissions().readonly() {
                return Err("尼康记录为只读，解除只读后可按 Ctrl+S 重试".into());
            }
            let xml = replacement(snapshot, self.scope(), self.current.values(), value)?;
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
            version: self.current.version,
            scope: self.scope(),
            marks: value.marks,
            photo: self.current.photo.clone(),
            other_fields: self.current.other_fields.clone(),
            hundredths: value.hundredths,
        };
        write_settings(
            &record(&self.root, &self.photo)?,
            &toml::to_string(&agreement)?,
        )?;
        Ok(Saved {
            scope: self.scope(),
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
            scope: Scope::Exposure,
            marks: None,
            other_fields: "fields".into(),
            hundredths: value,
        }
    }
    #[test]
    fn legacy_permissions_stay_exposure_only() {
        let raw = "version = 1\nphoto = 'photo'\nother_fields = 'fields'\nhundredths = 100\n";
        let mut agreement: Agreement = toml::from_str(raw).unwrap();
        assert_eq!(agreement, base(100));
        assert!(agreement.valid());
        assert!(!toml::to_string(&agreement).unwrap().contains("scope"));
        agreement.scope = Scope::Both;
        assert!(!agreement.valid());
        agreement.marks = Some(Marks::default());
        assert!(!agreement.valid());
        agreement.version = 2;
        assert!(agreement.valid());
        agreement.scope = Scope::Selection;
        assert!(!agreement.valid());
        agreement.hundredths = 0;
        assert!(agreement.valid());
        agreement.marks.as_mut().unwrap().rating = -1;
        assert!(!agreement.valid());
        let rejected = Edits {
            rating: -1,
            ..Default::default()
        };
        assert!(Values::from_edits(Scope::Selection, &rejected).is_err());
        assert!(Values::from_edits(Scope::Exposure, &rejected).is_ok());
    }

    #[test]
    fn selection_conflicts_include_clears_and_disjoint_edits() {
        for scope in [Scope::Selection, Scope::Both] {
            let record = |rating, label| Agreement {
                scope,
                version: 2,
                marks: Some(Marks { rating, label }),
                ..base(0)
            };
            let old = record(3, 1);
            let remote = record(0, 0);
            let local = record(3, 8).values();
            assert_eq!(classify(Some(&old), &remote, old.values()), State::Incoming);
            assert_eq!(classify(Some(&old), &old, local), State::Outgoing);
            assert_eq!(classify(Some(&old), &remote, remote.values()), State::Equal);
            assert_eq!(classify(Some(&old), &remote, local), State::Conflict);
            assert_eq!(classify(Some(&old), &record(2, 1), local), State::Conflict);
            let edit = Edits {
                rating: 3,
                label: 1,
                ev: 0.25,
                saturation: 0.5,
                ..Default::default()
            };
            let taken = remote.values().apply(scope, edit).unwrap();
            assert_eq!((taken.rating, taken.label, taken.saturation), (0, 0, 0.5));
            assert_eq!(taken.ev, if scope == Scope::Selection { 0.25 } else { 0. });
        }
    }
    #[test]
    fn three_way_direction_and_foreign_metadata() {
        fn check(base: Option<&Agreement>, current: &Agreement, ev: i16) -> State {
            classify(
                base,
                current,
                Values {
                    hundredths: ev,
                    marks: None,
                },
            )
        }
        let b = base(100);
        let old = Some(&b);
        assert_eq!(check(None, &b, 100), State::Unlinked);
        assert_eq!(check(old, &b, 50), State::Outgoing);
        assert_eq!(check(old, &base(75), 100), State::Incoming);
        assert_eq!(check(old, &base(75), 75), State::Equal);
        assert_eq!(check(old, &base(75), 50), State::Conflict);
        assert_eq!(
            check(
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
    fn rename_needs_fresh_consent_and_moves_only_one_pair() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("settings");
        let src = dir.path().join("pair.NEF");
        let jpg = src.with_extension("JPG");
        let dst = src.with_file_name("only.NEF");
        let side = sidecar_for(&src).unwrap();
        let other = sidecar_for(&jpg).unwrap();
        fs::create_dir_all(side.parent().unwrap()).unwrap();
        fs::write(&src, b"original").unwrap();
        fs::write(&jpg, b"jpeg").unwrap();
        fs::write(&other, b"unrelated").unwrap();
        let xml = super::super::exchange::tests::sample();
        fs::write(&side, &xml).unwrap();
        let inspect = || RenamePlan {
            root: Some(root.clone()),
            source: src.clone(),
            pair: Some((Snapshot::open(&side).unwrap(), identity(&src).unwrap())),
        };
        assert!(crate::file_ops::rename_photo(&src, "only.NEF").is_err());
        assert!(inspect().commit("only.NEF", false).is_err());
        let plan = inspect();
        fs::write(&side, format!("{xml} ")).unwrap();
        assert!(plan.commit("only.NEF", true).is_err());
        fs::write(&side, &xml).unwrap();
        let plan = inspect();
        fs::write(&src, b"changed").unwrap();
        assert!(plan.commit("only.NEF", true).is_err());
        fs::write(&src, b"original").unwrap();
        for path in [&src, &dst] {
            let plan = inspect();
            fs::write(record(&root, path).unwrap(), "active").unwrap();
            assert!(plan.commit("only.NEF", true).is_err());
            unlink(&root, path).unwrap();
        }
        assert_eq!(inspect().commit("only.NEF", true).unwrap(), dst);
        assert!(!side.exists() && !src.exists());
        assert_eq!(fs::read(&dst).unwrap(), b"original");
        assert_eq!(fs::read_to_string(sidecar_for(&dst).unwrap()).unwrap(), xml);
        assert_eq!(fs::read(&jpg).unwrap(), b"jpeg");
        assert_eq!(fs::read(&other).unwrap(), b"unrelated");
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

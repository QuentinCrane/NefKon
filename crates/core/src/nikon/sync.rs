//! Per-user field agreements for existing, verified NX Studio sidecars.
//! A photo directory alone must never grant permission to automatically write.
#[cfg(test)]
mod exposure_tests;

use super::marks::CameraSelection;
use super::*;
use crate::{decode::file_digest as identity, recipe};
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
    Curves,
    ExposureCurves,
    SelectionCurves,
    All,
}
impl Scope {
    /// In-place agreements are narrower than read-only sidecar inspection.
    /// Other Nikon bodies keep their existing import-only behaviour.
    pub fn supported_on(self, photo: &crate::photo::Photo) -> bool {
        if photo.make.trim() != "NIKON CORPORATION" {
            return false;
        }
        match photo.model.trim() {
            "NIKON Z 30" => true,
            "NIKON 1 J1" | "NIKON D90" | "NIKON D700" | "NIKON Z 6" | "NIKON Z 50"
            | "NIKON Z 5" | "NIKON Z 8" | "NIKON Z50_2" => !self.curves(),
            _ => false,
        }
    }

    pub fn exposure(self) -> bool {
        matches!(
            self,
            Self::Exposure | Self::Both | Self::ExposureCurves | Self::All
        )
    }
    pub fn selection(self) -> bool {
        matches!(
            self,
            Self::Selection | Self::Both | Self::SelectionCurves | Self::All
        )
    }
    pub fn curves(self) -> bool {
        matches!(
            self,
            Self::Curves | Self::ExposureCurves | Self::SelectionCurves | Self::All
        )
    }
    fn version(self) -> u8 {
        if self.curves() {
            3
        } else if self.selection() {
            2
        } else {
            1
        }
    }
    fn legacy(&self) -> bool {
        *self == Self::Exposure
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Exposure => "仅曝光",
            Self::Selection => "仅评级和标签",
            Self::Both => "曝光、评级和标签",
            Self::Curves => "仅曲线",
            Self::ExposureCurves => "曝光与曲线",
            Self::SelectionCurves => "评级、标签与曲线",
            Self::All => "曝光、评级、标签与曲线",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Values {
    pub(super) hundredths: i16,
    pub(super) marks: Option<Marks>,
    pub(super) curves: Option<CurveSet>,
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
        let curves = scope
            .curves()
            .then(|| CurveSet::from_edits(edit))
            .transpose()?;
        Ok(Self {
            hundredths,
            marks,
            curves,
        })
    }
    fn apply(self, scope: Scope, mut edit: Edits) -> Result<Edits> {
        if scope.exposure() {
            edit.ev = self.hundredths as f32 / 100.;
        }
        if let Some(m) = self.marks {
            edit.rating = m.rating;
            edit.label = m.label;
        }
        if let Some(curves) = self.curves {
            edit = curves.apply(edit)?;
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    curves: Option<CurveSet>,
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
// tempfile's Windows rename needs the extended path for *both* operands.
// Backup names include two full hashes, even for a short source filename.
fn stage(path: &Path, data: &str) -> Result<(tempfile::NamedTempFile, PathBuf)> {
    let parent = path.parent().ok_or("无目标目录")?;
    #[cfg(windows)]
    let parent = parent.canonicalize()?;
    let target = parent.join(path.file_name().ok_or("无目标文件名")?);
    let mut f = tempfile::NamedTempFile::new_in(parent)?;
    f.write_all(data.as_bytes())?;
    f.as_file().sync_all()?;
    Ok((f, target))
}
fn write_settings(path: &Path, text: &str) -> Result<()> {
    let (f, path) = stage(path, text)?;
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
    record_path(root, photo, false)
}

fn record_path(root: &Path, photo: &Path, requested_leaf: bool) -> Result<PathBuf> {
    let absolute = std::path::absolute(photo)?;
    let encode = |path: &Path| -> Result<PathBuf> {
        let key = digest(path.to_str().ok_or("path cannot be encoded")?.as_bytes());
        Ok(root.join(format!("{key}.toml")))
    };
    let legacy = encode(&absolute)?;
    #[cfg(not(windows))]
    {
        let _ = requested_leaf;
        Ok(legacy)
    }
    #[cfg(windows)]
    {
        // Resolve aliases (drive letter case, directory spelling, extended
        // prefix) to the actual filesystem spelling. A rename destination
        // must retain its requested leaf even while the old alias exists.
        let resolve = |path: &Path| match path.canonicalize() {
            Ok(real) => Ok(Some(real)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        };
        let current = if requested_leaf {
            None
        } else {
            resolve(&absolute)?
        };
        let actual = if let Some(current) = current {
            current
        } else if let (Some(parent), Some(name)) = (absolute.parent(), absolute.file_name()) {
            match resolve(parent)? {
                Some(parent) => parent.join(name),
                None => absolute.clone(),
            }
        } else {
            absolute.clone()
        };
        let text = actual.to_str().ok_or("path cannot be encoded")?;
        // Win32 canonicalize returns an extended path. Match the ordinary
        // representation used by pre-existing records when possible.
        let normalized = if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
            PathBuf::from(format!(r"\\{unc}"))
        } else if text.starts_with(r"\\?\") && text.as_bytes().get(5) == Some(&b':') {
            PathBuf::from(&text[4..])
        } else {
            actual
        };
        let primary = encode(&normalized)?;
        if primary != legacy && legacy.try_exists()? {
            if primary.try_exists()? {
                return Err(
                    "conflicting legacy and normalized Nikon sync records; preserve both".into(),
                );
            }
            return Ok(legacy);
        }
        Ok(primary)
    }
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

/// Only an explicitly confirmed, up-to-date agreement may follow a pair.
pub struct RenamePlan {
    root: Option<PathBuf>,
    source: PathBuf,
    pair: Option<(Snapshot, String)>,
    agreement: Option<(Scope, String, recipe::Snapshot)>,
}

/// A batch review can stay open while other editors change the library.
/// Bind each row to its reviewed destination, photo and local recipe.
pub struct MovePlan {
    plan: RenamePlan,
    folder: PathBuf,
    resolved: PathBuf,
    photo: Option<String>,
    local: recipe::Snapshot,
}

impl MovePlan {
    pub fn inspect(root: Option<&Path>, source: &Path, folder: &Path) -> Result<Self> {
        let resolved = folder.canonicalize()?;
        let name = source.file_name().ok_or("无照片名称")?;
        if !fs::symlink_metadata(source)?.is_file() {
            return Err("原片不是普通文件".into());
        }
        let target = folder.join(name);
        if let Some(path) = crate::file_ops::occupied_path(&target)? {
            return Err(format!("目标已有照片或记录 {}", path.display()).into());
        }
        if let Some(root) = root
            && linked(root, &target)?
        {
            return Err("目标名称已有关联".into());
        }
        let (local, edit) = recipe::load(source)?;
        if edit.is_some_and(|e| e.protected) || fs::metadata(source)?.permissions().readonly() {
            return Err("照片已保护或只读".into());
        }
        let plan = RenamePlan::inspect(root, source)?;
        plan.check_folder(folder)?;
        let photo = plan.pair.is_none().then(|| identity(source)).transpose()?;
        Ok(Self {
            plan,
            folder: folder.to_owned(),
            resolved,
            photo,
            local,
        })
    }
    pub fn sidecar(&self) -> Option<&Path> {
        self.plan.sidecar()
    }
    pub fn linked_scope(&self) -> Option<Scope> {
        self.plan.linked_scope()
    }
    pub fn commit(self, confirmed: bool, keep: bool) -> Result<PathBuf> {
        self.local.verify(&self.plan.source)?;
        if self.folder.canonicalize()? != self.resolved
            || (self.photo.is_some() && Some(identity(&self.plan.source)?) != self.photo)
        {
            return Err("目标目录或原片已变化，请重新核对。".into());
        }
        self.plan.move_to(&self.folder, confirmed, keep)
    }
}

impl RenamePlan {
    pub fn inspect(root: Option<&Path>, source: &Path) -> Result<Self> {
        let side = sidecar_for(source).ok_or("无旁文件路径")?;
        let mut agreement = None;
        let linked = root
            .map(|dir| linked(dir, source))
            .transpose()?
            .unwrap_or(false);
        let pair = if side.try_exists()? {
            if root.is_none()
                || !source
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("nef"))
                || !fs::symlink_metadata(source)?.is_file()
                || !fs::symlink_metadata(&side)?.is_file()
                || !fs::symlink_metadata(side.parent().ok_or("无旁文件目录")?)?.is_dir()
                || !Scope::Exposure.supported_on(&crate::photo::read(source)?)
            {
                return Err("仅支持已验证机型的 NEF 与同目录尼康旁文件配对改名。".into());
            }
            let snapshot = Snapshot::open(&side)?;
            super::exchange::verified_container(&Document::parse(&snapshot.xml)?, &snapshot.xml)?;
            let hash = if linked {
                let dir = root.ok_or("缺少同步目录")?;
                let path = record(dir, source)?;
                let raw = bounded(&path)?.ok_or("同步关联已变化")?;
                let (saved, edits) = recipe::load(source)?;
                let plan = Plan::inspect(dir, source, edits.ok_or("缺少本地配方")?, &snapshot)?;
                if !plan.unchanged()
                    || plan.state() != State::Equal
                    || plan.previous != Some(toml::from_str(&raw)?)
                {
                    return Err("请先核对两端调整并完成同步，或解除关联后再改名。".into());
                }
                agreement = Some((plan.scope(), raw, saved));
                plan.current.photo
            } else {
                identity(source)?
            };
            Some((snapshot, hash))
        } else if linked {
            return Err("已关联的尼康旁文件缺失，请先恢复或解除关联。".into());
        } else {
            None
        };
        Ok(Self {
            root: root.map(Path::to_owned),
            source: source.to_owned(),
            pair,
            agreement,
        })
    }

    pub fn sidecar(&self) -> Option<&Path> {
        self.pair.as_ref().map(|(packet, _)| packet.path.as_path())
    }

    pub fn linked_scope(&self) -> Option<Scope> {
        self.agreement.as_ref().map(|a| a.0)
    }

    pub fn commit(self, new_name: &str, confirmed: bool) -> Result<PathBuf> {
        self.commit_with_link(new_name, confirmed, false)
    }

    pub fn commit_with_link(self, new_name: &str, confirmed: bool, keep: bool) -> Result<PathBuf> {
        crate::file_ops::validate_leaf(new_name)?;
        let target = self.source.with_file_name(new_name);
        self.relocate(target, confirmed, keep)
    }

    pub fn move_to(self, folder: &Path, confirmed: bool, keep: bool) -> Result<PathBuf> {
        self.check_folder(folder)?;
        let target = folder.join(self.source.file_name().ok_or("missing name")?);
        self.relocate(target, confirmed, keep)
    }

    fn check_folder(&self, folder: &Path) -> Result<()> {
        if !folder.is_absolute()
            || !folder.is_dir()
            || folder
                .components()
                .any(|c| c == std::path::Component::ParentDir)
        {
            return Err("请输入已存在的目标文件夹的完整路径。".into());
        }
        let resolved = folder.canonicalize()?;
        if resolved
            == self
                .source
                .parent()
                .ok_or("missing source")?
                .canonicalize()?
        {
            return Err("照片已在这个文件夹中。".into());
        }
        if resolved.components().any(|c| {
            [
                "NKSC_PARAM",
                "NefKon Edits",
                "NefKon Metadata",
                "NefKon Versions",
                "NefKon Masks",
            ]
            .iter()
            .any(|name| c.as_os_str().eq_ignore_ascii_case(name))
        }) {
            return Err("请勿将照片移入调整记录文件夹。".into());
        }
        Ok(())
    }

    fn relocate(self, target: PathBuf, confirmed: bool, keep: bool) -> Result<PathBuf> {
        let mut transfer = None;
        let _guard = if let Some(root) = self.root.as_deref() {
            let guard = lock(root)?;
            let source_record = record(root, &self.source)?;
            let target_record = record_path(root, &target, true)?;
            if (target_record != source_record && target_record.try_exists()?)
                || source_record.try_exists()? != self.agreement.is_some()
            {
                return Err("原同步关联已变化或目标名称已关联，请重新核对。".into());
            }
            if let Some((_, raw, saved)) = &self.agreement {
                let old = source_record;
                if !keep
                    || !fs::symlink_metadata(&old)?.is_file()
                    || bounded(&old)?.as_ref() != Some(raw)
                {
                    return Err("尚未确认保留同步关联或关联已变化。".into());
                }
                transfer = Some((old, target_record, saved));
            }
            Some(guard)
        } else {
            None
        };
        if let Some((packet, expected)) = &self.pair {
            if !confirmed || identity(&self.source)? != *expected {
                return Err("尚未确认或照片已经变化，请重新核对。".into());
            }
            crate::file_ops::relocate_checked(&self.source, target, Some(packet), transfer)
        } else {
            crate::file_ops::relocate_checked(&self.source, target, None, None)
        }
    }
}

impl Agreement {
    fn values(&self) -> Values {
        Values {
            hundredths: self.hundredths,
            marks: self.marks,
            curves: self.curves,
        }
    }
    fn valid(&self) -> bool {
        self.version == self.scope.version()
            && self.scope.selection() == self.marks.is_some()
            && self.marks.is_none_or(|m| m.validate().is_ok())
            && self.scope.curves() == self.curves.is_some()
            && self.curves.is_none_or(|c| c.valid())
            && (-500..=500).contains(&self.hundredths)
            && (self.scope.exposure() || self.hundredths == 0)
    }
}
fn classify(base: Option<&Agreement>, current: &Agreement, local: Values) -> State {
    let Some(old) = base else {
        return State::Unlinked;
    };
    if old.scope != current.scope || old.other_fields != current.other_fields {
        return State::OtherChanges;
    }
    compare_values(old, current, local)
}

fn compare_values(old: &Agreement, current: &Agreement, local: Values) -> State {
    if local == current.values() {
        State::Equal
    } else if local == old.values() {
        State::Incoming
    } else if current.values() == old.values() {
        State::Outgoing
    } else {
        State::Conflict
    }
}

// NX Studio (1.11 W / 1.10 M) changes the subject of a newly created description
// on its second save. Accept only that direction on an incoming exposure change.
// Reconstruct the previous byte stream in memory and check its full digest.
// The packet itself and the next agreement keep NX's actual subject.
fn exposure_subject_changed(old: &Agreement, current: &Agreement, neutral: &str) -> bool {
    if old.scope != current.scope
        || !matches!(current.scope, Scope::Exposure | Scope::Both)
        || old.marks != current.marks
        || old.hundredths == current.hundredths
        || old.other_fields == current.other_fields
    {
        return false;
    }
    prior_subject_matches(old, neutral)
}

fn prior_subject_matches(old: &Agreement, neutral: &str) -> bool {
    let Ok(doc) = Document::parse(neutral) else {
        return false;
    };
    let Ok((container, _)) = exchange::verified_container(&doc, neutral) else {
        return false;
    };
    const PREFIX: &str = "<rdf:Description rdf:about=\"";
    if container.attribute((RDF, "about")) != Some("")
        || !neutral[container.range()].starts_with(PREFIX)
    {
        return false;
    }
    let offset = container.range().start + PREFIX.len();
    if neutral.as_bytes().get(offset) != Some(&b'"') {
        return false;
    }
    let mut prior = Sha256::new();
    prior.update(&neutral.as_bytes()[..offset]);
    prior.update(b"core-sidear-tags/1.0");
    prior.update(&neutral.as_bytes()[offset..]);
    format!("{:x}", prior.finalize()) == old.other_fields
}

// NX Studio (1.11 W / 1.10 M) rewrites its selection packet on a rating/label change.
// Accept only the exact previous packet, including any camera defaults
// recovered from the same original NEF, with or without the subject change.
fn selection_return_matches(
    old: &Agreement,
    current: &Agreement,
    neutral: &str,
    photo: &Path,
) -> bool {
    if old.scope != current.scope
        || !matches!(current.scope, Scope::Selection | Scope::Both)
        || old.marks == current.marks
        || old.other_fields == current.other_fields
    {
        return false;
    }
    prior_subject_matches(old, neutral)
        || CameraSelection::restore_defaults(photo, neutral).is_ok_and(|prior| {
            digest(prior.as_bytes()) == old.other_fields || prior_subject_matches(old, &prior)
        })
}

// Normalize every agreed field for fingerprints. For real writes, keep
// the exact spelling of an unchanged Gain, including NX's rounding residue.
pub(super) fn replacement(
    snapshot: &Snapshot,
    scope: Scope,
    current: Values,
    desired: Values,
    camera: Option<&CameraSelection>,
) -> Result<String> {
    patch(snapshot, scope, desired, Some(current), camera)
}

fn patch(
    snapshot: &Snapshot,
    scope: Scope,
    values: Values,
    old: Option<Values>,
    camera: Option<&CameraSelection>,
) -> Result<String> {
    let mut copy = Snapshot {
        path: snapshot.path.clone(),
        fields: parse(&snapshot.xml)?,
        xml: snapshot.xml.clone(),
    };
    // Use any range checked against the source XML before changing its length.
    if let Some(m) = values.marks
        && old.is_none_or(|v| v.marks != Some(m))
    {
        copy.xml = if let Some(c) = camera {
            c.write(&copy.xml, m)?
        } else {
            copy.with_marks(m)?
        };
        copy.fields = parse(&copy.xml)?;
    }
    if scope.exposure() && old.is_none_or(|v| v.hundredths != values.hundredths) {
        copy.xml = copy.exposure_packet(values.hundredths as f32 / 100.)?;
        copy.fields = parse(&copy.xml)?;
    }
    if let Some(curves) = values.curves
        && old.is_none_or(|v| v.curves != Some(curves))
    {
        copy.xml = if old.is_none() {
            copy.neutral_curves()?
        } else {
            copy.with_curves(curves)?
        };
    }
    Ok(copy.xml)
}

#[derive(PartialEq)]
pub struct Plan {
    root: PathBuf,
    photo: PathBuf,
    previous: Option<Agreement>,
    current: Agreement,
    verified_return: bool,
    camera: Option<CameraSelection>,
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
        {
            return Err("需要同一张 NEF 与对应的原位旁文件".into());
        }
        let metadata = crate::photo::read(photo)?;
        if !Scope::Exposure.supported_on(&metadata) {
            return Err("此机型尚未验证旁文件写回，可单向导入已识别的调整。".into());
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
                } else if Scope::Curves.supported_on(&metadata)
                    && snapshot.marks().is_err()
                    && snapshot.curves().is_ok()
                {
                    Scope::Curves
                } else {
                    Scope::Selection
                }
            });
        if requested.is_some_and(|v| v != scope) {
            return Err("请先解除原有关联，再更改同步范围".into());
        }
        if !scope.supported_on(&metadata) {
            return Err("此机型尚未验证曲线写回。可选择曝光或选片同步。".into());
        }
        let local_values = Values::from_edits(scope, &local)?;
        let gain = if scope.exposure() {
            hundredths(snapshot.fields.exposure_ev.ok_or("没有已启用的曝光值")?)?
        } else {
            0
        };
        let (marks, camera) = if scope.selection() {
            let (m, c) = snapshot.selection_packet(photo)?;
            if c.as_ref().is_some_and(|c| c.initial) {
                if previous.is_some() {
                    return Err("已关联的选片记录缺失或被重置，请先核对原始记录与备份。".into());
                }
                if local_values.marks == Some(Marks::default()) {
                    return Err("请先在本地评星或设置颜色标签，再建立选片记录。".into());
                }
            }
            if c.is_some() && scope.curves() {
                return Err("带机内初始记录的选片暂不与曲线一起写回。".into());
            }
            (Some(m), c)
        } else {
            (None, None)
        };
        let curves = scope.curves().then(|| snapshot.curves()).transpose()?;
        let neutral = patch(
            snapshot,
            scope,
            Values {
                hundredths: 0,
                marks: marks.map(|_| Marks::default()),
                curves: curves.map(|_| CurveSet::default()),
            },
            None,
            camera.as_ref(),
        )?;
        let hash = identity(photo)?;
        if let Some(old) = &previous
            && (!old.valid() || old.photo != hash)
        {
            return Err("照片内容或同步记录已变化，保留两端数据".into());
        }
        let current = Agreement {
            version: scope.version(),
            scope,
            marks,
            curves,
            photo: hash,
            other_fields: digest(neutral.as_bytes()),
            hundredths: gain,
        };
        let verified_return = previous.as_ref().is_some_and(|old| {
            exposure_subject_changed(old, &current, &neutral)
                || selection_return_matches(old, &current, &neutral, photo)
        });
        Ok(Self {
            root: root.to_owned(),
            photo: photo.to_owned(),
            previous,
            current,
            verified_return,
            camera,
            local,
            local_values,
            packet_hash: digest(snapshot.xml.as_bytes()),
        })
    }
    pub fn scope(&self) -> Scope {
        self.current.scope
    }
    pub fn state(&self) -> State {
        if self.verified_return
            && let Some(old) = &self.previous
        {
            return compare_values(old, &self.current, self.local_values);
        }
        classify(self.previous.as_ref(), &self.current, self.local_values)
    }
    pub fn same(&self) -> bool {
        self.local_values == self.current.values()
    }
    pub fn starts_selection(&self) -> bool {
        self.camera.as_ref().is_some_and(|c| c.initial)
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
        if self.starts_selection() && (automatic || direction != Direction::SendLocal) {
            return Err("首次创建选片记录只能手动确认从本地写入。".into());
        }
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
                return Err("尼康记录为只读，解除只读后可重新保存".into());
            }
            let xml = replacement(
                snapshot,
                self.scope(),
                self.current.values(),
                value,
                self.camera.as_ref(),
            )?;
            let folder = self.root.join("backups").join(&self.current.photo);
            fs::create_dir_all(&folder)?;
            let path = folder.join(format!("{}.nksc", self.packet_hash));
            if !path.try_exists()? {
                let (staged, target) = stage(&path, &snapshot.xml)?;
                staged.persist_noclobber(target)?;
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
        if let Some(((file, target), new_xml)) = replacement {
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
            file.persist(target)?;
            if packet(&snapshot.path)? != new_xml {
                return Err("尼康旁文件提交后内容变化，请核对备份".into());
            }
        }
        let agreement = Agreement {
            version: self.current.version,
            scope: self.scope(),
            marks: value.marks,
            curves: value.curves,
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
    #[test]
    fn long_nested_profile_supports_backups_and_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let parent = dir
            .path()
            .join("工作区".repeat(24))
            .join("设置".repeat(36))
            .join("backups")
            .join("a".repeat(64));
        fs::create_dir_all(&parent).unwrap();
        let path = parent.join(format!("{}.nksc", "b".repeat(64)));
        let (file, dest) = stage(&path, "original").unwrap();
        file.persist_noclobber(dest).unwrap();
        assert_eq!(packet(&path).unwrap(), "original");
        let (file, dest) = stage(&path, "different").unwrap();
        assert!(file.persist_noclobber(dest).is_err());
        assert_eq!(packet(&path).unwrap(), "original");
        write_settings(&path, "replacement").unwrap();
        assert_eq!(packet(&path).unwrap(), "replacement");
    }
    fn base(value: i16) -> Agreement {
        Agreement {
            version: 1,
            photo: "photo".into(),
            scope: Scope::Exposure,
            marks: None,
            curves: None,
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
    fn curves_have_separate_consent_and_support_three_way_conflicts() {
        let mut edited = Edits::default();
        edited.free_curves[0].active = true;
        edited.free_curves[0].insert([0.5, 0.75]).unwrap();
        for scope in [
            Scope::Curves,
            Scope::ExposureCurves,
            Scope::SelectionCurves,
            Scope::All,
        ] {
            let initial = Agreement {
                version: 3,
                scope,
                marks: scope.selection().then(Marks::default),
                curves: Some(CurveSet::default()),
                ..base(0)
            };
            let mut changed = Agreement {
                curves: Some(CurveSet::from_edits(&edited).unwrap()),
                ..base(0)
            };
            assert!(!changed.valid());
            changed.scope = scope;
            changed.marks = initial.marks;
            changed.version = 3;
            assert!(initial.valid() && changed.valid());
            let stored = toml::to_string(&changed).unwrap();
            assert_eq!(toml::from_str::<Agreement>(&stored).unwrap(), changed);
            let old = Some(&initial);
            assert_eq!(classify(old, &changed, initial.values()), State::Incoming);
            assert_eq!(classify(old, &initial, changed.values()), State::Outgoing);
            assert_eq!(classify(old, &changed, changed.values()), State::Equal);
            let mut other = edited;
            other.free_curves[0].move_node(0, [0.5, 0.25]);
            assert_eq!(
                classify(old, &changed, Values::from_edits(scope, &other).unwrap()),
                State::Conflict
            );
        }
    }

    #[test]
    #[ignore = "requires the private Z30 CURVE-001 sidecar and matching samples/DSC_4333.NEF"]
    fn curve_commit_on_disposable_z30_and_reload() -> Result<()> {
        let file = "DSC_4333.NEF";
        let dir = PathBuf::from(
            std::env::var_os("NEFKON_CURVE_SIDECARS").ok_or("missing reference directory")?,
        );
        let work = tempfile::tempdir()?;
        let root = work.path().join("settings");
        let photo = work.path().join(file);
        let sidecar = sidecar_for(&photo).unwrap();
        fs::create_dir_all(sidecar.parent().unwrap())?;
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../samples")
                .join(file),
            &photo,
        )?;
        let original = fs::read(dir.join(format!("{file}.nksc")))?;
        fs::write(&sidecar, &original)?;
        let snapshot = Snapshot::open(&sidecar)?;
        let prior = snapshot.curves()?.apply(Edits {
            ev: 0.25,
            rating: 5,
            ..Default::default()
        })?;
        let mut local = prior;
        local.free_curves[0].move_node(0, [prior.free_curves[0].nodes[0][0], 0.625]);
        let saved = recipe::save(&photo, &Default::default(), local)?;
        set_mode(&root, Mode::Automatic)?;
        let plan = Plan::inspect_scope(&root, &photo, local, &snapshot, Some(Scope::Curves))?;
        let outgoing = plan.commit(&snapshot, &saved, Direction::SendLocal, false)?;
        assert_eq!(fs::read(outgoing.backup.unwrap())?, original);
        let after = Snapshot::open(&sidecar)?;
        assert_eq!(after.curves()?, CurveSet::from_edits(&local)?);
        let reloaded = Plan::inspect(&root, &photo, local, &after)?;
        assert_eq!(reloaded.state(), State::Equal);
        assert!(reloaded.unchanged());
        fs::write(&sidecar, &original)?;
        let incoming = Plan::inspect(&root, &photo, local, &snapshot)?;
        assert_eq!(incoming.state(), State::Incoming);
        let returned = incoming.commit(&snapshot, &outgoing.recipe, Direction::TakeNikon, true)?;
        assert_eq!(returned.edits, prior);
        assert_eq!(recipe::load(&photo)?.1, Some(prior));
        assert_eq!(fs::read(sidecar)?, original);
        Ok(())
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
                    curves: None,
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
            agreement: None,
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

    #[cfg(windows)]
    #[test]
    fn windows_sync_identity_recognizes_existing_case_and_verbatim_aliases() -> Result<()> {
        let d = tempfile::tempdir()?;
        let photo = d.path().join("Photo.NEF");
        fs::write(&photo, b"raw")?;
        let root = d.path().join("settings");
        fs::create_dir(&root)?;
        let key = record(&root, &photo)?;
        fs::write(&key, b"saved")?;
        let alias = d.path().join("photo.nef");
        assert_eq!(record(&root, &alias)?, key);
        assert_eq!(record(&root, &photo.canonicalize()?)?, key);
        if let Some(text) = photo.to_str() {
            let alternate =
                PathBuf::from(format!("{}{}", text[..1].to_ascii_lowercase(), &text[1..]));
            assert_eq!(record(&root, &alternate)?, key);
        }
        let target_record = record_path(&root, &alias, true)?;
        // New spelling after actual rename has its own deterministic key.
        assert_ne!(target_record, key);
        assert!(!target_record.exists());
        Ok(())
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

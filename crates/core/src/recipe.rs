//! Independent recipes: never write Nikon records or photos.
use crate::{Result, catalog::Edits};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Doc {
    version: u32,
    edits: Edits,
}
#[derive(Default, Clone, Debug)]
pub struct Snapshot(Option<Vec<u8>>);
pub fn path_for(photo: &Path) -> Result<PathBuf> {
    let mut n = photo.file_name().ok_or("invalid file name")?.to_owned();
    n.push(".toml");
    Ok(photo
        .parent()
        .ok_or("missing parent")?
        .join("NefKon Edits")
        .join(n))
}
fn bytes(p: &Path) -> Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(p) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
        Ok(m) if !m.is_file() => return Err("recipe path is not a regular file".into()),
        _ => {}
    }
    let f = File::open(p)?;
    let mut b = Vec::new();
    f.take(65537).read_to_end(&mut b)?;
    if b.len() > 65536 {
        return Err("oversized recipe".into());
    }
    Ok(Some(b))
}
fn verify_folder(photo: &Path, dir: &Path) -> Result<()> {
    if dir.try_exists()? {
        let photo_dir = photo
            .parent()
            .ok_or("missing photo directory")?
            .canonicalize()?;
        if !fs::symlink_metadata(dir)?.is_dir() || !dir.canonicalize()?.starts_with(&photo_dir) {
            return Err("recipe folder redirected outside photo library".into());
        }
    }
    Ok(())
}
const VERSION: u32 = 2;

fn decode(b: &[u8]) -> Result<Edits> {
    let mut value: toml::Value = toml::from_str(std::str::from_utf8(b)?)?;
    match value.get("version").and_then(toml::Value::as_integer) {
        Some(1) => {
            let fields = value
                .get_mut("edits")
                .and_then(toml::Value::as_table_mut)
                .ok_or("missing recipe edits")?;
            if fields.contains_key("label")
                || fields
                    .get("rating")
                    .and_then(toml::Value::as_integer)
                    .is_some_and(|r| r < 0)
            {
                return Err("invalid legacy review fields".into());
            }
            if let Some(old) = fields.remove("red") {
                let red = old.as_bool().ok_or("invalid legacy red label")?;
                fields.insert("label".into(), toml::Value::Integer(i64::from(red)));
            }
        }
        Some(v) if v == i64::from(VERSION) => {}
        _ => return Err("unsupported recipe version".into()),
    }
    let doc: Doc = value.try_into()?;
    doc.edits.validate()?;
    Ok(doc.edits)
}
/// A folder-scoped read-only inventory. Canonicalize the same library/recipe
/// directory once, not once per photo. Writes retain the existing per-file
/// verification and conflict snapshot. Each read still rejects links/non-files.
pub struct FolderReader {
    parent: PathBuf,
    dir: Option<PathBuf>,
}
impl FolderReader {
    pub fn new(parent: &Path) -> Result<Self> {
        let recipe_dir = parent.join("NefKon Edits");
        if !recipe_dir.try_exists()? {
            return Ok(Self {
                parent: parent.to_owned(),
                dir: None,
            });
        }
        verify_folder(&parent.join("inventory"), &recipe_dir)?;
        Ok(Self {
            parent: parent.to_owned(),
            dir: Some(recipe_dir.canonicalize()?),
        })
    }
    pub fn load(&self, photo: &Path) -> Result<(Snapshot, Option<Edits>)> {
        if photo.parent() != Some(self.parent.as_path()) {
            return Err("photo outside recipe inventory".into());
        }
        let Some(dir) = &self.dir else {
            return Ok((Snapshot::default(), None));
        };
        let metadata = fs::symlink_metadata(dir)?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err("recipe folder changed during inventory".into());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 {
                return Err("recipe folder reparse point".into());
            }
        }
        let mut name = photo.file_name().ok_or("invalid file name")?.to_owned();
        name.push(".toml");
        let b = bytes(&dir.join(name))?;
        let edit = b.as_deref().map(decode).transpose()?;
        Ok((Snapshot(b), edit))
    }
}
pub fn load(photo: &Path) -> Result<(Snapshot, Option<Edits>)> {
    let path = path_for(photo)?;
    if let Some(dir) = path.parent() {
        verify_folder(photo, dir)?;
    }
    let b = bytes(&path)?;
    let e = b.as_deref().map(decode).transpose()?;
    Ok((Snapshot(b), e))
}
impl Snapshot {
    pub fn verify(&self, photo: &Path) -> Result<()> {
        let path = path_for(photo)?;
        if let Some(dir) = path.parent() {
            verify_folder(photo, dir)?;
        }
        if bytes(&path)? != self.0 {
            return Err("本地配方已变化，请重新打开照片".into());
        }
        Ok(())
    }
}
pub fn decode_toml(bytes: &[u8]) -> Result<Edits> {
    decode(bytes)
}
pub fn encode_toml(edits: Edits) -> Result<Vec<u8>> {
    encoded(edits)
}
pub(crate) fn encoded(edits: Edits) -> Result<Vec<u8>> {
    edits.validate()?;
    Ok(toml::to_string_pretty(&Doc {
        version: VERSION,
        edits,
    })?
    .into_bytes())
}
// Explicit unlock on all exits matters on Unix when another thread forks
// an AI/SDK child during save: a duplicated open file description may retain
// a flock until that child execs. Closing only our fd is insufficient.
struct RecipeLock(File);
impl RecipeLock {
    fn acquire(path: &Path) -> Result<Self> {
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        lock.try_lock()
            .map_err(|_| "recipe busy in another editor")?;
        Ok(Self(lock))
    }
}
impl Drop for RecipeLock {
    fn drop(&mut self) {
        // If explicit unlock fails, closing still provides the OS fallback.
        // Do not report a completed atomic save as a failure at this point.
        let _ = self.0.unlock();
    }
}

pub fn save(photo: &Path, old: &Snapshot, e: Edits) -> Result<Snapshot> {
    let b = encoded(e)?;
    // Verify every authored raster reference including disabled layers before publishing.
    crate::mask_assets::verify_references(photo, &e)?;
    let target = path_for(photo)?;
    let dir = target.parent().ok_or("invalid recipe path")?;
    fs::create_dir_all(dir)?;
    verify_folder(photo, dir)?;
    // Keep the lock inode and reject genuine simultaneous writers.
    let _lock = RecipeLock::acquire(&target.with_extension("lock"))?;
    if bytes(&target)? != old.0 {
        return Err("recipe changed on disk; reopen before saving".into());
    }
    let mut f = tempfile::NamedTempFile::new_in(dir)?;
    f.write_all(&b)?;
    f.as_file().sync_all()?;
    crate::atomic_save::publish(f, &target, old.0.is_some(), || {
        old.verify(photo)?;
        if e.masks.contains_raster() {
            crate::mask_assets::verify_references(photo, &e)?;
        }
        Ok(())
    })?;
    Ok(Snapshot(Some(b)))
}
fn versions_folder(photo: &Path) -> Result<PathBuf> {
    let name = photo.file_name().ok_or("invalid photo")?;
    Ok(photo
        .parent()
        .ok_or("missing parent")?
        .join("NefKon Versions")
        .join(name))
}
fn version_path(photo: &Path, name: &str) -> Result<PathBuf> {
    crate::file_ops::validate_leaf(name)?;
    if name.len() > 150 {
        return Err("version name too long".into());
    }
    Ok(versions_folder(photo)?.join(format!("{name}.toml")))
}
pub fn versions(photo: &Path) -> Result<Vec<String>> {
    let dir = versions_folder(photo)?;
    verify_folder(photo, &dir)?;
    let it = match fs::read_dir(dir) {
        Ok(r) => r,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.into()),
    };
    let mut result = Vec::new();
    for entry in it {
        let entry = entry?;
        if entry.file_type()?.is_file()
            && entry.path().extension().is_some_and(|v| v == "toml")
            && let Some(n) = entry.path().file_stem()
        {
            result.push(n.to_string_lossy().to_string());
        }
    }
    result.sort();
    Ok(result)
}
pub fn save_version(photo: &Path, name: &str, edits: Edits) -> Result<()> {
    edits.validate()?;
    crate::mask_assets::verify_references(photo, &edits)?;
    let path = version_path(photo, name)?;
    let parent = path.parent().ok_or("missing version folder")?;
    let root = parent.parent().ok_or("missing versions root")?;
    // Check the existing shared and per-photo folders before creating any
    // child paths. An out-of-library junction must not cause even an empty
    // directory to be created on the redirected target.
    verify_folder(photo, root)?;
    fs::create_dir_all(root)?;
    verify_folder(photo, root)?;
    verify_folder(photo, parent)?;
    fs::create_dir_all(parent)?;
    verify_folder(photo, parent)?;
    verify_folder(photo, root)?;
    let data = encoded(edits)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(&data)?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
}
pub fn load_version(photo: &Path, name: &str) -> Result<Edits> {
    let path = version_path(photo, name)?;
    if let Some(parent) = path.parent() {
        verify_folder(photo, parent)?;
    }
    let b = bytes(&path)?.ok_or("version missing")?;
    decode(&b)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(any(unix, windows))]
    #[test]
    fn redirected_versions_root_never_creates_directory_outside_photo_root() -> Result<()> {
        let d = tempfile::tempdir()?;
        let library = d.path().join("library");
        let outside = d.path().join("outside");
        fs::create_dir(&library)?;
        fs::create_dir(&outside)?;
        let photo = library.join("photo.NEF");
        fs::write(&photo, b"camera")?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, library.join("NefKon Versions"))?;
        #[cfg(windows)]
        {
            if let Err(e) =
                std::os::windows::fs::symlink_dir(&outside, library.join("NefKon Versions"))
            {
                if e.kind() == std::io::ErrorKind::PermissionDenied
                    || e.raw_os_error() == Some(1314)
                {
                    eprintln!("symlink fixture skipped: {e}");
                    return Ok(());
                }
                return Err(e.into());
            }
        }
        assert!(save_version(&photo, "one", Edits::default()).is_err());
        assert!(!outside.join("photo.NEF").exists());
        assert_eq!(fs::read(&photo)?, b"camera");
        Ok(())
    }

    #[test]
    fn locked_recipe_preserves_winner_and_retries_after_release() -> Result<()> {
        let d = tempfile::tempdir()?;
        let photo = d.path().join("locked.NEF");
        fs::write(&photo, b"source")?;
        let target = path_for(&photo)?;
        fs::create_dir_all(target.parent().unwrap())?;
        let (old, _) = load(&photo)?;
        let lock_path = target.with_extension("lock");
        let held = RecipeLock::acquire(&lock_path)?;
        assert!(save(&photo, &old, Edits::default()).is_err());
        assert!(!target.exists());
        drop(held);
        let winning = Edits {
            ev: 1.0,
            ..Default::default()
        };
        let _ = save(&photo, &old, winning)?;
        let before = fs::read(&target)?;
        assert!(save(&photo, &old, Edits::default()).is_err());
        assert_eq!(fs::read(&target)?, before);
        assert_eq!(fs::read(&photo)?, b"source");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn drop_unlocks_even_if_a_descriptor_is_still_inherited() -> Result<()> {
        let d = tempfile::tempdir()?;
        let path = d.path().join("forked.lock");
        let held = RecipeLock::acquire(&path)?;
        let inherited = held.0.try_clone()?;
        assert!(RecipeLock::acquire(&path).is_err());
        drop(held);
        // A live duplicate models the open description inherited across fork.
        // Without explicit unlock on drop, this second acquisition fails.
        let fresh = RecipeLock::acquire(&path)?;
        drop(inherited);
        drop(fresh);
        Ok(())
    }

    #[test]
    fn legacy_red_migrates_only_on_write_and_named_versions_still_load() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.NEF");
        let path = path_for(&p).unwrap();
        let v = version_path(&p, "legacy").unwrap();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::create_dir_all(v.parent().unwrap()).unwrap();
        for red in [false, true] {
            let old = format!("version=1\n[edits]\nred={red}\nrating=4\nev=-0.5\nprotected=true\n");
            fs::write(&path, &old).unwrap();
            fs::write(&v, &old).unwrap();
            let (snap, edit) = load(&p).unwrap();
            let e = edit.unwrap();
            assert_eq!(
                e,
                Edits {
                    rating: 4,
                    label: u8::from(red),
                    ev: -0.5,
                    protected: true,
                    ..Default::default()
                }
            );
            assert_eq!(load_version(&p, "legacy").unwrap(), e);
            assert_eq!(fs::read_to_string(&path).unwrap(), old);
            let e = Edits {
                rating: -1,
                label: 9,
                ..e
            };
            save(&p, &snap, e).unwrap();
            let new = fs::read_to_string(&path).unwrap();
            assert!(new.starts_with("version = 2") && !new.contains("red ="));
            assert_eq!(load(&p).unwrap().1, Some(e));
            assert_eq!(fs::read_to_string(&v).unwrap(), old);
            assert!(save(&p, &snap, e).is_err());
        }
    }
    #[test]
    fn malformed_review_fields_rejected() {
        for (version, fields) in [
            (1, "red=1"),
            (1, "label=2"),
            (1, "rating=-1"),
            (2, "red=false"),
            (2, "label=10"),
            (2, "label=-1"),
            (2, "rating=-2"),
            (2, "rating=6"),
            (2, "label=true"),
            (3, "label=1"),
        ] {
            assert!(decode(format!("version={version}\n[edits]\n{fields}").as_bytes()).is_err());
        }
    }
    #[test]
    fn named_version_preserves_original_and_is_no_clobber() {
        let d = tempfile::tempdir().unwrap();
        let photo = d.path().join("a.NEF");
        fs::write(&photo, b"source").unwrap();
        let e = Edits {
            ev: 1.25,
            ..Default::default()
        };
        save_version(&photo, "第一版", e).unwrap();
        assert!(save_version(&photo, "第一版", Edits::default()).is_err());
        assert_eq!(versions(&photo).unwrap(), vec!["第一版"]);
        assert_eq!(load_version(&photo, "第一版").unwrap(), e);
        assert_eq!(fs::read(photo).unwrap(), b"source");
    }
    #[test]
    fn restart_and_conflict() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.NEF");
        let j = d.path().join("a.jpg");
        fs::write(&p, b"source").unwrap();
        let (base, none) = load(&p).unwrap();
        assert!(none.is_none());
        let e = Edits {
            ev: 1.,
            crop: [0.1, 0., 0., 0.],
            ..Default::default()
        };
        let n = save(&p, &base, e).unwrap();
        assert_eq!(load(&p).unwrap().1, Some(e));
        assert!(load(&j).unwrap().1.is_none());
        assert!(save(&p, &base, Edits::default()).is_err());
        save(&p, &n, Edits::default()).unwrap();
        let (b, _) = load(&p).unwrap();
        let t = path_for(&p).unwrap();
        fs::write(&t, b"version=77").unwrap();
        assert!(load(&p).is_err());
        assert!(save(&p, &b, e).is_err());
        assert_eq!(fs::read(t).unwrap(), b"version=77");
        assert_eq!(fs::read(p).unwrap(), b"source");
    }

    #[test]
    fn full_recipe_and_version_roundtrip_without_dropping_fields_or_leaving_temps() {
        use crate::catalog::{ClonePatch, FreeCurve, LocalPoint};
        let d = tempfile::tempdir().unwrap();
        let photo = d.path().join("full.NEF");
        fs::write(&photo, b"source").unwrap();
        let mut curve = FreeCurve {
            active: true,
            ..Default::default()
        };
        curve.insert([0.2, 0.25]).unwrap();
        curve.insert([0.8, 0.9]).unwrap();
        let mut edits = Edits {
            rating: 4,
            label: 6,
            protected: true,
            ev: 0.75,
            warmth: -0.25,
            wb_preset: 3,
            wb_kelvin: 4800,
            tint: 0.15,
            mid: 0.1,
            shadows: 0.3,
            highlights: -0.2,
            contrast: 0.2,
            saturation: 0.15,
            bypass: false,
            disabled_groups: 0b001010,
            style: 2,
            brightness: 0.05,
            dehaze: 0.25,
            hue: -12.5,
            color_boost: 0.2,
            lch: [0.05, -0.1, 0.15],
            skin_softness: 0.3,
            skin_tone: -0.1,
            denoise: 0.4,
            sharpness: 1.2,
            quick_sharp: 0.15,
            mid_sharp: -0.05,
            clarity: 0.2,
            dynamic_tone: 0.45,
            grain: 0.3,
            grain_seed: 12345,
            negative: true,
            turns: 2,
            straighten: -3.25,
            perspective: [0.1, -0.05],
            distortion: 0.15,
            vignette: -0.2,
            levels: [0.04, 0.06],
            tone_ends: [-0.35, 0.4],
            curves: [[0.02, -0.03, 0.04]; 4],
            smooth_curves: true,
            crop: [0.05, 0.06, 0.07, 0.08],
            ..Default::default()
        };
        edits.local[0] = LocalPoint {
            active: true,
            position: [0.3, 0.7],
            radius: 0.18,
            ev: -0.5,
            saturation: 0.2,
        };
        edits.patches[0] = ClonePatch {
            active: true,
            source: [0.2, 0.2],
            target: [0.5, 0.5],
            radius: 0.05,
        };
        edits.free_curves[0] = curve;

        let (snap, none) = load(&photo).unwrap();
        assert!(none.is_none());
        let saved = save(&photo, &snap, edits).unwrap();
        assert_eq!(load(&photo).unwrap().1, Some(edits));
        save_version(&photo, "完整参数", edits).unwrap();
        assert_eq!(load_version(&photo, "完整参数").unwrap(), edits);

        // Collision on save_version must immediately clean up its temp file.
        let err = save_version(&photo, "完整参数", edits).unwrap_err();
        let ver_dir = versions_folder(&photo).unwrap();
        let entries: Vec<_> = fs::read_dir(&ver_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["完整参数.toml"]);
        drop(err);

        // Conflicting save must keep the previous recipe intact and leave no temp files.
        assert!(save(&photo, &snap, Edits::default()).is_err());
        assert_eq!(load(&photo).unwrap().1, Some(edits));
        let _ = saved;
    }
}

#[cfg(test)]
#[test]
fn independent_looks_and_dynamic_levels_round_trip_without_original_changes() {
    let scratch = tempfile::tempdir().unwrap();
    let photo = scratch.path().join("test.nef");
    fs::write(&photo, b"unchanged original").unwrap();
    for look in crate::looks::LOOKS {
        for (_, value) in crate::looks::DYNAMIC_LEVELS {
            let edit = Edits {
                style: look.id,
                dynamic_tone: value,
                ..Default::default()
            };
            let (snapshot, _) = load(&photo).unwrap();
            save(&photo, &snapshot, edit).unwrap();
            assert_eq!(load(&photo).unwrap().1, Some(edit));
        }
    }
    assert_eq!(fs::read(&photo).unwrap(), b"unchanged original");
}

#[cfg(test)]
#[test]
fn native_raw_controls_persist_without_changing_legacy_recipe_or_original() {
    let dir = tempfile::tempdir().unwrap();
    let photo = dir.path().join("sample.nef");
    fs::write(&photo, b"original").unwrap();
    let (snapshot, _) = load(&photo).unwrap();
    let e = Edits {
        native_wb: 3,
        native_kelvin: 6400,
        native_picture: 3,
        native_adl: 4,
        ev: 1.,
        ..Default::default()
    };
    save(&photo, &snapshot, e).unwrap();
    assert_eq!(load(&photo).unwrap().1, Some(e));
    assert_eq!(e.style, 0);
    assert_eq!(e.independent_effective().style, 2);
    assert_eq!(
        Edits {
            disabled_groups: 3,
            ..e
        }
        .effective()
        .native_wb,
        0
    );
    assert_eq!(
        Edits {
            disabled_groups: 3,
            ..e
        }
        .effective()
        .native_picture,
        0
    );
    assert_eq!(Edits { bypass: true, ..e }.effective().native_adl, 0);
    let old = decode(b"version = 2\n[edits]\nev = 0.5\n").unwrap();
    assert!(!crate::native_raw::active(&old));
    assert_eq!(fs::read(&photo).unwrap(), b"original");
}

#[test]
fn new_monochrome_and_dynamic_fields_preserve_legacy_recipe_bytes_when_default() {
    let old = Edits {
        style: 3,
        native_adl: 3,
        dynamic_tone: 0.5,
        ..Default::default()
    };
    let text = String::from_utf8(encode_toml(old).unwrap()).unwrap();
    assert!(
        !text.contains("monochrome =")
            && !text.contains("bw_mix =")
            && !text.contains("dynamic_tone_explicit =")
    );
    assert_eq!(decode_toml(text.as_bytes()).unwrap(), old);
    let mut new = Edits {
        monochrome: true,
        dynamic_tone_explicit: true,
        ..old
    };
    new.bw_mix[2] = -0.3;
    let encoded = encode_toml(new).unwrap();
    assert_eq!(decode_toml(&encoded).unwrap(), new);
    new.monochrome = false;
    assert_eq!(
        decode_toml(&encode_toml(new).unwrap()).unwrap().bw_mix[2],
        -0.3
    );
    new.bw_mix[1] = f32::NAN;
    assert!(new.validate().is_err());
}

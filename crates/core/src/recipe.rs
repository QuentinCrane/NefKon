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
    let f = match File::open(p) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let mut b = Vec::new();
    f.take(65537).read_to_end(&mut b)?;
    if b.len() > 65536 {
        return Err("oversized recipe".into());
    }
    Ok(Some(b))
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
pub fn load(photo: &Path) -> Result<(Snapshot, Option<Edits>)> {
    let b = bytes(&path_for(photo)?)?;
    let e = b.as_deref().map(decode).transpose()?;
    Ok((Snapshot(b), e))
}
impl Snapshot {
    pub(crate) fn verify(&self, photo: &Path) -> Result<()> {
        if bytes(&path_for(photo)?)? != self.0 {
            return Err("本地配方已变化，请重新打开照片".into());
        }
        Ok(())
    }
}
pub(crate) fn encoded(edits: Edits) -> Result<Vec<u8>> {
    edits.validate()?;
    Ok(toml::to_string_pretty(&Doc {
        version: VERSION,
        edits,
    })?
    .into_bytes())
}
pub fn save(photo: &Path, old: &Snapshot, e: Edits) -> Result<Snapshot> {
    let b = encoded(e)?;
    let target = path_for(photo)?;
    let dir = target.parent().ok_or("invalid recipe path")?;
    fs::create_dir_all(dir)?;
    // Keep the lock inode; the OS releases the advisory lock when a process exits.
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(target.with_extension("lock"))?;
    lock.try_lock()
        .map_err(|_| "recipe busy in another editor")?;
    if bytes(&target)? != old.0 {
        return Err("recipe changed on disk; reopen before saving".into());
    }
    let mut f = tempfile::NamedTempFile::new_in(dir)?;
    f.write_all(&b)?;
    f.as_file().sync_all()?;
    if old.0.is_some() {
        f.persist(&target)?;
    } else {
        f.persist_noclobber(&target)?;
    }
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
    let path = version_path(photo, name)?;
    let parent = path.parent().ok_or("missing version folder")?;
    fs::create_dir_all(parent)?;
    let photo_dir = photo
        .parent()
        .ok_or("missing photo directory")?
        .canonicalize()?;
    if !parent.canonicalize()?.starts_with(photo_dir) {
        return Err("version folder redirected outside photo library".into());
    }
    let data = encoded(edits)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(&data)?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(path)?;
    Ok(())
}
pub fn load_version(photo: &Path, name: &str) -> Result<Edits> {
    let b = bytes(&version_path(photo, name)?)?.ok_or("version missing")?;
    decode(&b)
}
#[cfg(test)]
mod tests {
    use super::*;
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
}

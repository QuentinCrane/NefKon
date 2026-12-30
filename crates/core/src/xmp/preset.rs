//! XMP/IPTC presets. Namespace-qualified keys keep older fields stable if the UI is reordered.
use super::{FIELDS, Field, Kind, Packet};
use crate::Result;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

const LIMIT: usize = 4 * 1024 * 1024;

impl Field {
    pub fn id(&self) -> String {
        format!("{}:{}", self.prefix, self.key)
    }
    pub fn multiline(&self) -> bool {
        matches!(self.kind, Kind::Bag | Kind::Seq)
            || matches!(self.key, "description" | "rights" | "Instructions")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    pub name: String,
    // Absent = leave untouched. An explicit empty entry clears only the chosen property.
    fields: BTreeMap<String, String>,
}

impl Preset {
    pub fn new(name: &str, rows: &[Option<String>]) -> Result<Self> {
        if rows.len() != FIELDS.len() {
            return Err("预设字段数量不正确".into());
        }
        let fields = FIELDS
            .iter()
            .zip(rows)
            .filter_map(|(f, v)| {
                let value = v.as_ref()?.replace("\r\n", "\n").replace('\r', "\n");
                let value = if matches!(f.kind, Kind::Bag | Kind::Seq) {
                    value
                        .lines()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join("\n")
                } else {
                    value
                };
                Some((f.id(), value))
            })
            .collect();
        let preset = Self {
            name: name.trim().to_owned(),
            fields,
        };
        preset.validate()?;
        Ok(preset)
    }
    pub fn validate(&self) -> Result<()> {
        if self.name.trim().is_empty()
            || self.name.trim() != self.name
            || self.name.chars().count() > 80
            || self.name.chars().any(char::is_control)
        {
            return Err("请填写有效的预设名称，最多 80 个字符".into());
        }
        if self.fields.is_empty() {
            return Err("请至少选择一项预设字段".into());
        }
        for (id, v) in &self.fields {
            if !FIELDS.iter().any(|f| f.id() == *id) {
                return Err(format!("无法识别的预设字段 {id}").into());
            }
            super::validate_text(v)?;
        }
        Ok(())
    }
    pub fn value(&self, f: Field) -> Option<&str> {
        self.fields.get(&f.id()).map(String::as_str)
    }
    pub fn summary(&self) -> String {
        let clear = FIELDS
            .iter()
            .filter(|f| self.value(**f) == Some(""))
            .map(|f| f.label)
            .collect::<Vec<_>>();
        if clear.is_empty() {
            format!("写入 {} 项", self.fields.len())
        } else {
            format!(
                "写入 {} 项，清空 {}",
                self.fields.len() - clear.len(),
                clear.join("、")
            )
        }
    }
    pub fn apply(&self, packet: &Packet, current: &[String]) -> Result<Vec<String>> {
        self.validate()?;
        if current.len() != FIELDS.len() {
            return Err("当前字段数量不正确".into());
        }
        let mut values = current.to_vec();
        for (f, v) in FIELDS.iter().zip(&mut values) {
            if let Some(value) = self.value(*f) {
                *v = value.to_owned();
            }
        }
        // Refuse ambiguous or qualified fields before updating the in-memory editor.
        packet.check_editable(|_, field| self.value(field).is_some())?;
        packet.render(&values)?;
        Ok(values)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Book {
    version: u32,
    presets: Vec<Preset>,
}

impl Book {
    fn validate(&self) -> Result<()> {
        if self.version != 1 || self.presets.len() > 256 {
            return Err("不支持的预设版本或数量超过 256".into());
        }
        let mut names = HashSet::new();
        for p in &self.presets {
            p.validate()?;
            if !names.insert(p.name.to_lowercase()) {
                return Err("预设名称重复".into());
            }
        }
        Ok(())
    }
}

// Serialize changes made by NefKon instances and compare the exact input before publishing.
fn read(path: &Path) -> Result<Option<String>> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
        Ok(m) if !m.is_file() => return Err("记录路径不是普通文件".into()),
        _ => {}
    }
    let mut s = String::new();
    File::open(path)?
        .take(LIMIT as u64 + 1)
        .read_to_string(&mut s)?;
    if s.len() > LIMIT {
        return Err("文件超过 4 MiB".into());
    }
    Ok(Some(s))
}

fn store(path: &Path, expected: Option<&str>, value: &str) -> Result<()> {
    if value.len() > LIMIT {
        return Err("保存内容超过 4 MiB".into());
    }
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    lock.try_lock()
        .map_err(|_| "另一窗口正在保存，请稍后重试")?;
    if read(path)?.as_deref() != expected {
        return Err("磁盘记录已变化，请重新读取后再试".into());
    }
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(value.as_bytes())?;
    tmp.as_file().sync_all()?;
    if expected.is_some() {
        tmp.persist(path).map_err(|e| e.error)?;
    } else {
        tmp.persist_noclobber(path).map_err(|e| e.error)?;
    }
    Ok(())
}

pub struct Library {
    path: PathBuf,
    previous: Option<String>,
    presets: Vec<Preset>,
}
impl Library {
    pub fn load(path: PathBuf) -> Result<Self> {
        let previous = read(&path)?;
        let presets = match &previous {
            None => Vec::new(),
            Some(s) => {
                let book: Book = toml::from_str(s)?;
                book.validate()?;
                book.presets
            }
        };
        Ok(Self {
            path,
            previous,
            presets,
        })
    }
    pub fn entries(&self) -> &[Preset] {
        &self.presets
    }
    pub fn save(&mut self, index: Option<usize>, preset: Preset) -> Result<usize> {
        let mut next = self.presets.clone();
        let position = if let Some(i) = index {
            *next.get_mut(i).ok_or("找不到要更新的预设")? = preset;
            i
        } else {
            next.push(preset);
            next.len() - 1
        };
        self.commit(next)?;
        Ok(position)
    }
    pub fn delete(&mut self, index: usize) -> Result<()> {
        if index >= self.presets.len() {
            return Err("找不到要删除的预设".into());
        }
        let mut next = self.presets.clone();
        next.remove(index);
        self.commit(next)
    }
    fn commit(&mut self, presets: Vec<Preset>) -> Result<()> {
        let book = Book {
            version: 1,
            presets,
        };
        book.validate()?;
        let data = toml::to_string_pretty(&book)?;
        store(&self.path, self.previous.as_deref(), &data)?;
        self.presets = book.presets;
        self.previous = Some(data);
        Ok(())
    }
}

pub fn local_path(photo: &Path) -> Result<PathBuf> {
    let mut n = photo.file_name().ok_or("missing photo name")?.to_owned();
    n.push(".xmp");
    Ok(photo
        .parent()
        .ok_or("missing parent")?
        .join("NefKon Metadata")
        .join(n))
}

fn verify_folder(photo: &Path, path: &Path) -> Result<()> {
    let dir = path.parent().ok_or("缺少记录目录")?;
    if dir.try_exists()?
        && (!fs::symlink_metadata(dir)?.is_dir()
            || dir.canonicalize()?.parent()
                != Some(
                    photo
                        .parent()
                        .ok_or("照片没有上级目录")?
                        .canonicalize()?
                        .as_path(),
                ))
    {
        return Err("独立 XMP 目录不是照片旁的普通目录".into());
    }
    Ok(())
}

pub struct Local {
    photo: PathBuf,
    previous: Option<String>,
}
impl Local {
    pub fn load(photo: &Path) -> Result<(Self, Packet)> {
        let path = local_path(photo)?;
        verify_folder(photo, &path)?;
        let previous = read(&path)?;
        let packet = match &previous {
            Some(raw) => Packet::parse(raw.clone())?,
            None => Packet::empty(),
        };
        Ok((
            Self {
                photo: photo.to_owned(),
                previous,
            },
            packet,
        ))
    }
    pub fn exists(&self) -> bool {
        self.previous.is_some()
    }
    pub fn save(&mut self, packet: &Packet, values: &[String]) -> Result<Packet> {
        if !self.photo.is_file() {
            return Err("原片已离线或改名".into());
        }
        if self.previous.as_ref().is_some_and(|old| old != &packet.raw) {
            return Err("来源不同，不能替换已有本地记录。请另存副本或重新读取本地记录".into());
        }
        let path = local_path(&self.photo)?;
        verify_folder(&self.photo, &path)?;
        let updated = Packet::parse(packet.render(values)?)?;
        store(&path, self.previous.as_deref(), &updated.raw)?;
        self.previous = Some(updated.raw.clone());
        Ok(updated)
    }
}

/// The original packet stays on the card. Local records have a full filename
/// including extension. A conventional sidecar is shared by same-stem siblings.
pub(crate) fn import(source: &Path, target: &Path, preset: &Preset) -> Result<()> {
    let (mut local, _) = Local::load(target)?;
    if local.exists() {
        return Err("已存在独立 XMP，未覆盖".into());
    }
    let (original, mut packet) = Local::load(source)?;
    if !original.exists() {
        let sidecar = source.with_extension("xmp");
        if let Some(text) = read(&sidecar)? {
            packet = Packet::parse(text)?;
        }
    }
    let values = preset.apply(&packet, &packet.values)?;
    local.save(&packet, &values)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xmp::{DC, PS, RDF};
    fn preset(name: &str, pairs: &[(usize, &str)]) -> Preset {
        let mut rows = vec![None; FIELDS.len()];
        for &(i, value) in pairs {
            rows[i] = Some(value.to_owned());
        }
        Preset::new(name, &rows).unwrap()
    }
    fn packet(body: &str) -> Packet {
        Packet::parse(format!(r#"<r:RDF xmlns:r="{RDF}" xmlns:d="{DC}" xmlns:p="{PS}" xmlns:u="other"><r:Description u:unknown="keep">{body}</r:Description></r:RDF>"#)).unwrap()
    }
    #[test]
    fn preset_library_preserves_clear_but_not_unselected_fields_and_rejects_stale_changes() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("settings/presets.toml");
        let mut l = Library::load(file.clone()).unwrap();
        let mut stale = Library::load(file.clone()).unwrap();
        let p = preset("Copyright", &[(4, "© 鸟类"), (0, ""), (3, "One\r\nTwo")]);
        l.save(None, p.clone()).unwrap();
        assert!(stale.save(None, preset("other", &[(0, "oops")])).is_err());
        let mut restored = Library::load(file.clone()).unwrap();
        assert_eq!(restored.entries(), &[p]);
        assert_eq!(restored.entries()[0].value(FIELDS[3]), Some("One\nTwo"));
        assert_eq!(restored.entries()[0].value(FIELDS[0]), Some(""));
        assert_eq!(restored.entries()[0].value(FIELDS[5]), None);
        assert!(
            restored
                .save(None, preset("COPYRIGHT", &[(4, "")]))
                .is_err()
        );
        restored
            .save(Some(0), preset("新名称", &[(0, "ok")]))
            .unwrap();
        assert!(l.delete(0).is_err());
        restored.delete(0).unwrap();
        assert!(Library::load(file).unwrap().entries().is_empty());
    }
    #[test]
    fn invalid_library_values_and_unknown_keys_never_replace_saved_work() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("presets.toml");
        let mut lib = Library::load(file.clone()).unwrap();
        let mut p = preset("Title", &[(0, "Hello")]);
        p.fields.insert("alien:Title".into(), String::new());
        assert!(lib.save(None, p).is_err());
        assert!(Preset::new("Empty", &vec![None; FIELDS.len()]).is_err());
        fs::write(&file, b"version=777\npresets=[]").unwrap();
        assert!(Library::load(file.clone()).is_err());
        assert!(lib.save(None, preset("again", &[(0, "title")])).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"version=777\npresets=[]");
    }
    #[test]
    fn selected_clear_keeps_alternate_language_and_unselected_draft() {
        let x = packet(
            r#"<d:title><r:Alt><r:li xml:lang="x-default">old</r:li><r:li xml:lang="de">Wald</r:li></r:Alt></d:title><p:City/><d:subject><r:Bag/></d:subject><u:extensions>keep me</u:extensions>"#,
        );
        let mut v = x.values.clone();
        v[2] = "A\nB".into();
        let updated = preset("Entries", &[(0, ""), (8, "广州 & 佛山"), (3, " 鸟\n\n水")])
            .apply(&x, &v)
            .unwrap();
        let raw = x.render(&updated).unwrap();
        assert!(
            raw.contains("xml:lang=\"de\">Wald")
                && raw.contains("<u:extensions>keep me</u:extensions>")
        );
        assert!(!raw.contains("old"));
        let read = Packet::parse(raw).unwrap();
        assert_eq!(read.values, updated);
        assert_eq!(read.values[2], "A\nB");
        assert_eq!(read.values[3], "鸟\n水");
    }
    #[test]
    fn ambiguous_defaults_and_qualified_properties_refuse_even_blank_presets() {
        for (field, body) in [
            (
                0,
                r#"<d:title><r:Alt><r:li xml:lang="x-default">A</r:li><r:li xml:lang="x-default">B</r:li></r:Alt></d:title>"#,
            ),
            (
                2,
                r#"<d:creator><r:Seq><r:li u:q="id">A</r:li></r:Seq></d:creator>"#,
            ),
            (8, r#"<p:City r:resource="link"/>"#),
            (8, "<p:City><u:name>old</u:name></p:City>"),
        ] {
            let p = packet(body);
            assert!(
                preset("clear", &[(field, "")])
                    .apply(&p, &p.values)
                    .is_err()
            );
            let values = preset("other", &[(5, "headline")])
                .apply(&p, &p.values)
                .unwrap();
            assert!(p.render(&values).unwrap().contains(body));
        }
    }
    #[test]
    fn local_edit_reopens_and_refuses_conflicting_or_foreign_packet() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("照片.NEF");
        fs::write(&p, "original").unwrap();
        let (mut state, _) = Local::load(&p).unwrap();
        let (mut stale, _) = Local::load(&p).unwrap();
        let x = packet("<p:City>city</p:City>");
        let mut v = x.values.clone();
        v[0] = "Title".into();
        let x = state.save(&x, &v).unwrap();
        assert!(stale.save(&x, &v).is_err());
        assert!(state.save(&Packet::empty(), &v).is_err());
        v[1] = "Description".into();
        state.save(&x, &v).unwrap();
        let (_, updated) = Local::load(&p).unwrap();
        assert_eq!(updated.values, v);
        assert!(updated.raw.contains("u:unknown=\"keep\""));
        assert_eq!(fs::read_to_string(&p).unwrap(), "original");
        assert!(!Local::load(&p.with_extension("jpg")).unwrap().0.exists());
    }
    #[test]
    fn import_uses_separate_full_names_and_preserves_disabled_metadata_and_occupied_targets() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("card");
        let dst = d.path().join("library");
        fs::create_dir_all(&src).unwrap();
        for f in ["a.NEF", "a.JPG", "b.NEF", "c.JPG", "d.JPG"] {
            fs::write(src.join(f), b"photo").unwrap();
        }
        let old = packet("<p:City>old</p:City><p:Credit>keep</p:Credit>");
        fs::write(src.join("a.xmp"), &old.raw).unwrap();
        let raw = src.join("a.NEF");
        let (mut state, blank) = Local::load(&raw).unwrap();
        let mut v = blank.values.clone();
        v[6] = "local".into();
        state.save(&blank, &v).unwrap();
        fs::write(src.join("b.xmp"), b"bad").unwrap();
        let orphan = local_path(&dst.join("c.JPG")).unwrap();
        fs::create_dir_all(orphan.parent().unwrap()).unwrap();
        fs::write(&orphan, &old.raw).unwrap();
        fs::write(dst.join("d.JPG"), b"existing").unwrap();
        let p = preset("shoot", &[(8, "new")]);
        let result = crate::ingest::copy_with_preset(
            &src,
            &dst,
            true,
            Some(Default::default()),
            Some(&p),
            || false,
            |_, _, _| {},
        )
        .unwrap();
        assert_eq!(
            (
                result.copied,
                result.skipped,
                result.metadata,
                result.applied,
                result.errors.len()
            ),
            (3, 1, 2, 2, 2)
        );
        for (name, credit) in [("a.NEF", "local"), ("a.JPG", "keep")] {
            let (_, packet) = Local::load(&dst.join(name)).unwrap();
            assert_eq!(packet.values[8], "new");
            assert_eq!(packet.values[6], credit);
        }
        assert_eq!(fs::read_to_string(src.join("a.xmp")).unwrap(), old.raw);
        assert!(!local_path(&dst.join("b.NEF")).unwrap().exists());
        assert!(!dst.join("c.JPG").exists());
        assert_eq!(fs::read_to_string(orphan).unwrap(), old.raw);
        assert_eq!(fs::read(dst.join("d.JPG")).unwrap(), b"existing");
        let untouched = d.path().join("no-preset");
        let result = crate::ingest::copy_directory(&src, &untouched, true, |_, _, _| {}).unwrap();
        assert_eq!((result.copied, result.metadata), (5, 0));
        assert!(!untouched.join("NefKon Metadata").exists());
    }
}

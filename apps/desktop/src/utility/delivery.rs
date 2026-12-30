//! The original source root and the chosen batch folder travel with the queue.
//! Retrying a subset must never change its directory hierarchy or numbering.
use super::{ExportForm, ExportQueue, Naming, journal::Queue};
use nefkon_core::{Result, file_ops::validate_leaf};
use std::{
    collections::HashMap,
    fs,
    io::ErrorKind,
    path::{Component, Path, PathBuf},
};

#[derive(Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) enum Location {
    #[default]
    Target,
    Mirror(PathBuf),
    Original,
}

pub(super) fn four() -> usize {
    4
}

fn leaf(name: &str) -> Result<()> {
    validate_leaf(name)?;
    if name.encode_utf16().count() > 255 {
        return Err("文件或目录名称过长".into());
    }
    Ok(())
}

fn normal(component: Component<'_>) -> Result<&str> {
    let Component::Normal(value) = component else {
        return Err("子目录不能包含跳转路径".into());
    };
    let name = value.to_str().ok_or("目录名称不是有效 Unicode")?;
    leaf(name)?;
    Ok(name)
}

// Compare directory components, so "Album" does not also match "Album2".
fn under(path: &Path, root: &Path) -> bool {
    #[cfg(windows)]
    {
        let mut parts = path.components();
        root.components().all(|r| {
            parts
                .next()
                .is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(r.as_os_str()))
        })
    }
    #[cfg(not(windows))]
    path.starts_with(root)
}

// An offline input is still a reserved name. Otherwise the renderer might
// create an output in its place and then read that output as the next source.
#[derive(Default)]
pub(super) struct Inputs<'a>(HashMap<String, Vec<&'a Path>>);

impl<'a> Inputs<'a> {
    pub(super) fn new(paths: impl Iterator<Item = &'a Path>) -> Self {
        let mut lookup = Self::default();
        for p in paths {
            if let (Some(name), Some(dir)) = (p.file_name(), p.parent()) {
                lookup
                    .0
                    .entry(name.to_string_lossy().to_lowercase())
                    .or_default()
                    .push(dir);
            }
        }
        lookup
    }

    fn reserved(&self, path: &Path) -> bool {
        let Some(name) = path.file_name() else {
            return false;
        };
        let Some(dirs) = self.0.get(&name.to_string_lossy().to_lowercase()) else {
            return false;
        };
        let Some(target) = path.parent().and_then(|p| p.canonicalize().ok()) else {
            return true;
        };
        dirs.iter()
            .any(|dir| dir.canonicalize().is_ok_and(|p| p == target))
    }
}

impl ExportForm {
    pub(super) fn extension(&self) -> &'static str {
        if self.format == 0 { "jpg" } else { "tif" }
    }

    pub(super) fn basename(&self, photo: &Path, number: usize) -> Result<String> {
        if !(1..=9).contains(&self.digits) {
            return Err("流水号位数无效".into());
        }
        let stem = photo
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or("照片名称无效")?;
        let width = self.digits;
        let body = match self.naming {
            Naming::Export => format!("{stem}_export"),
            Naming::Original => stem.to_owned(),
            Naming::Sequence => format!("{number:0width$}"),
            Naming::StemSequence => format!("{stem}_{number:0width$}"),
        };
        let base = format!("{}{}{}", self.prefix, body, self.suffix);
        leaf(&base)?;
        leaf(&format!("{base}.{}", self.extension()))?;
        Ok(base)
    }

    // Exclude previous deliveries when the selected output is inside a recursively
    // browsed folder. Explicit single / selected exports remain possible.
    pub(super) fn exclude_target(&self, root: &Path) -> Option<PathBuf> {
        if !self.all || self.location == Location::Original || self.destination.trim().is_empty() {
            return None;
        }
        let target = std::path::absolute(&self.destination).ok()?;
        let root = std::path::absolute(root).ok()?;
        (under(&target, &root) && !under(&root, &target)).then_some(target)
    }

    pub(super) fn in_target(source: &Path, excluded: &Path) -> bool {
        if source.is_absolute() {
            under(source, excluded)
        } else {
            std::path::absolute(source).is_ok_and(|p| under(&p, excluded))
        }
    }

    pub(super) fn base_dir(&self) -> Option<PathBuf> {
        if self.location == Location::Original {
            return None;
        }
        let mut path = PathBuf::from(&self.destination);
        if let Some(name) = &self.batch {
            path.push(name);
        }
        Some(path)
    }

    fn relative(&self, source: &Path) -> Result<PathBuf> {
        let Location::Mirror(root) = &self.location else {
            return Ok(PathBuf::new());
        };
        let parent = source.parent().ok_or("原片没有上级文件夹")?;
        let relative = if let Ok(relative) = parent.strip_prefix(root) {
            relative.to_owned()
        } else {
            #[cfg(windows)]
            {
                if under(parent, root) {
                    parent
                        .components()
                        .skip(root.components().count())
                        .collect::<PathBuf>()
                } else {
                    let canonical_parent = parent.canonicalize()?;
                    let canonical_root = root.canonicalize()?;
                    canonical_parent
                        .strip_prefix(canonical_root)
                        .map_err(|_| "原片位于所选根目录之外")?
                        .to_owned()
                }
            }
            #[cfg(not(windows))]
            {
                return Err("原片位于所选根目录之外".into());
            }
        };
        for part in relative.components() {
            normal(part)?;
        }
        Ok(relative)
    }
    pub(super) fn validate_options(&self) -> Result<()> {
        if let Some(name) = &self.batch {
            if self.location == Location::Original {
                return Err("原片所在目录不支持统一批次文件夹".into());
            }
            leaf(name)?;
        }
        if let Location::Mirror(root) = &self.location
            && (!root.is_absolute() || root.components().any(|c| c == Component::ParentDir))
        {
            return Err("需要有效的源根目录".into());
        }
        Ok(())
    }

    pub(super) fn preview(&self, source: &Path, number: usize) -> Result<PathBuf> {
        let name = self.basename(source, number)?;
        let mut dir = match self.base_dir() {
            Some(base) => base.join(self.relative(source)?),
            None => source.parent().ok_or("原片没有上级文件夹")?.to_owned(),
        };
        dir.push(format!("{name}.{}", self.extension()));
        Ok(dir)
    }

    fn allocate_batch(&mut self) -> Result<()> {
        let Some(preferred) = &self.batch else {
            return Ok(());
        };
        fs::create_dir_all(&self.destination)?;
        for index in 1_u64.. {
            let candidate = if index == 1 {
                preferred.clone()
            } else {
                format!("{preferred}_{index}")
            };
            leaf(&candidate)?;
            match fs::create_dir(Path::new(&self.destination).join(&candidate)) {
                Ok(()) => {
                    self.batch = Some(candidate);
                    break;
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    fn directory(&self, source: &Path) -> Result<PathBuf> {
        if self.location == Location::Original {
            return Ok(source.parent().ok_or("原片没有上级文件夹")?.to_owned());
        }
        let relative = self.relative(source)?;
        let target = Path::new(&self.destination);
        fs::create_dir_all(target)?;
        let root = target.canonicalize()?;
        let mut dir = root.clone();
        let batch = self.batch.as_deref().unwrap_or("");
        for part in Path::new(batch).components().chain(relative.components()) {
            dir.push(normal(part)?);
            if !dir.try_exists()? {
                fs::create_dir(&dir)?;
            }
            if !fs::symlink_metadata(&dir)?.is_dir() || !dir.canonicalize()?.starts_with(&root) {
                return Err("目标子目录不可用或指向所选目录以外".into());
            }
        }
        Ok(dir)
    }

    pub(super) fn output_path(
        &self,
        photo: &Path,
        number: usize,
        inputs: &Inputs<'_>,
    ) -> Result<PathBuf> {
        let stem = self.basename(photo, number)?;
        let dir = self.directory(photo)?;
        let extension = self.extension();
        let mut path = dir.join(format!("{stem}.{extension}"));
        for index in 2_u64.. {
            if nefkon_core::file_ops::occupied_path(&path)?.is_none() && !inputs.reserved(&path) {
                break;
            }
            let name = format!("{stem}_{index}.{extension}");
            leaf(&name)?;
            path = dir.join(name);
        }
        Ok(path)
    }
}

impl ExportQueue {
    pub(super) fn prepare(&mut self, report_xmp: impl Fn(usize, &Path)) -> Result<()> {
        if self.form.location == Location::Original {
            // Keep a valid legacy destination, even if the unused text field was cleared.
            self.form.destination = self
                .items
                .first()
                .and_then(|(_, p, _)| p.parent())
                .ok_or("缺少原片目录")?
                .display()
                .to_string();
        }
        self.form.destination = std::path::absolute(&self.form.destination)?
            .into_os_string()
            .into_string()
            .map_err(|_| "输出路径不是有效 Unicode")?;
        if let Location::Mirror(root) = &mut self.form.location {
            *root = std::path::absolute(&*root)?;
        }
        for (_, source, _) in &mut self.items {
            *source = std::path::absolute(&*source)?;
        }
        if let Some(data) = &mut self.form.xmp {
            let mut size = 0;
            for (i, (n, path, _)) in self.items.iter().enumerate() {
                report_xmp(i + 1, path);
                if let Some(record) = nefkon_core::xmp::delivery::Fields::snapshot(path)
                    .map_err(|e| format!("{}：{e}", path.display()))?
                {
                    size += record.packet(self.form.format == 0)?.len();
                    if size > 96 * 1024 * 1024 {
                        return Err("XMP 批次过大，请分批导出".into());
                    }
                    data.insert(n.to_string(), record);
                }
            }
        }
        self.validate()?;
        self.form.allocate_batch()
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Edits, Mode, Utility, journal::Journal};
    use super::*;

    fn form(folder: &Path) -> ExportForm {
        let mut app = Utility::default();
        app.export(folder);
        app.exporter.unwrap()
    }

    #[test]
    fn generated_names_are_single_windows_components_and_numbered() {
        let photo = Path::new("nested/风光.NEF");
        let mut f = form(Path::new("nested"));
        for (template, expected) in [
            (Naming::Export, "样片_风光_export"),
            (Naming::Original, "样片_风光"),
            (Naming::Sequence, "样片_0017"),
            (Naming::StemSequence, "样片_风光_0017"),
        ] {
            f.naming = template;
            f.prefix = "样片_".into();
            assert_eq!(f.basename(photo, 17).unwrap(), expected);
            f.prefix = "../".into();
            assert!(f.basename(photo, 17).is_err());
        }
        f.prefix.clear();
        f.naming = Naming::Original;
        assert!(f.basename(Path::new("CON.jpg"), 1).is_err());
        f.naming = Naming::StemSequence;
        f.digits = 6;
        f.suffix = "_完成".into();
        assert_eq!(f.basename(photo, 17).unwrap(), "风光_000017_完成");
        assert_eq!(f.basename(photo, 1234567).unwrap(), "风光_1234567_完成");
        f.suffix = "../危险".into();
        assert!(f.basename(photo, 1).is_err());
        f.suffix = "影".repeat(250);
        assert!(f.basename(photo, 1).is_err());
        f.suffix.clear();
        for digits in [0, 10, usize::MAX] {
            f.digits = digits;
            assert!(f.basename(photo, 1).is_err());
        }
    }

    #[test]
    fn legacy_form_keeps_the_original_four_digit_flat_layout() {
        let mut f = form(Path::new("old"));
        f.naming = Naming::Sequence;
        let snapshot = toml::to_string(&f).unwrap();
        let old = snapshot
            .lines()
            .filter(|s| {
                !["location", "suffix", "digits"]
                    .iter()
                    .any(|k| s.starts_with(k))
            })
            .collect::<Vec<_>>()
            .join("\n");
        let restored: ExportForm = toml::from_str(&old).unwrap();
        assert!(restored == f);
        assert_eq!(
            restored.preview(Path::new("old/nested/a.nef"), 21).unwrap(),
            Path::new("old/NefKon Exports/0021.jpg")
        );
    }

    #[test]
    fn mirror_preflights_every_item_and_rejects_escapes_before_allocating() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("图库");
        let mut f = form(&source);
        f.location = Location::Mirror(source.clone());
        f.batch = Some("交付".into());
        let mut queue = ExportQueue {
            form: f,
            mode: Mode::Auto,
            items: vec![
                (1, source.join("a.nef"), Edits::default()),
                (2, source.join("sub/b.nef"), Edits::default()),
            ],
        };
        for path in [
            tmp.path().join("外部/a.nef"),
            source.join("../b.nef"),
            source.join("CON/a.nef"),
        ] {
            queue.items[1].1 = path;
            assert!(queue.prepare(|_, _| {}).is_err());
            assert!(!Path::new(&queue.form.destination).exists());
        }
        queue.items[1].1 = source.join("sub/b.nef");
        for name in ["..", "a/b", "D:foo", "NUL", "tail."] {
            queue.form.batch = Some(name.into());
            assert!(queue.prepare(|_, _| {}).is_err());
        }
    }

    #[test]
    fn folder_numbers_and_paths_survive_restart_with_only_one_nested_item_left() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("拍摄");
        let mut f = form(&root);
        f.location = Location::Mirror(root.clone());
        f.naming = Naming::StemSequence;
        f.digits = 3;
        f.batch = Some("成片".into());
        fs::create_dir_all(f.base_dir().unwrap()).unwrap();
        let mut q = ExportQueue {
            form: f,
            mode: Mode::Auto,
            items: vec![
                (1, root.join("1/a.nef"), Edits::default()),
                (2, root.join("2/3/a.nef"), Edits::default()),
            ],
        };
        q.prepare(|_, _| {}).unwrap();
        let path = tmp.path().join("pending.toml");
        let mut j = Journal::begin(&path, &q, false).unwrap();
        j.complete(1).unwrap();
        drop(j);
        let r = Journal::restore::<ExportQueue>(&path).unwrap().unwrap();
        assert_eq!(r.items.len(), 1);
        let (n, p, _) = &r.items[0];
        let expected = root.join("NefKon Exports/成片_2/2/3/a_002.jpg");
        assert_eq!(r.form.preview(p, *n).unwrap(), expected);
        let actual = r.form.output_path(p, *n, &Inputs::default()).unwrap();
        assert_eq!(
            actual.parent().unwrap(),
            expected.parent().unwrap().canonicalize().unwrap()
        );
        fs::write(&actual, b"existing").unwrap();
        let retry = r.form.output_path(p, *n, &Inputs::default()).unwrap();
        assert_eq!(retry.file_name().unwrap(), "a_002_2.jpg");
        assert_eq!(fs::read(&actual).unwrap(), b"existing");
    }

    #[test]
    fn only_implicit_all_excludes_an_output_tree_below_the_source_root() {
        let root = std::path::absolute("source").unwrap();
        let mut f = form(&root);
        assert!(f.exclude_target(&root).is_none());
        f.all = true;
        let target = f.exclude_target(&root).unwrap();
        assert!(ExportForm::in_target(
            &root.join("NefKon Exports/old/a.jpg"),
            &target
        ));
        assert!(!ExportForm::in_target(
            &root.join("NefKon Exports2/a.jpg"),
            &target
        ));
        f.destination = root.display().to_string();
        assert!(f.exclude_target(&root).is_none());
        f.destination = root.parent().unwrap().display().to_string();
        assert!(f.exclude_target(&root).is_none());
    }

    #[test]
    fn offline_inputs_and_orphan_records_are_reserved_even_without_image_bytes() {
        let tmp = tempfile::tempdir().unwrap();
        let mut f = form(tmp.path());
        f.location = Location::Original;
        f.naming = Naming::Sequence;
        let source = tmp.path().join("a.nef");
        let missing = tmp.path().join("0001.JPG");
        let inputs = Inputs::new([source.as_path(), missing.as_path()].into_iter());
        for (dir, name) in [
            ("NefKon Edits", "0001_2.jpg.toml"),
            ("NKSC_PARAM", "0001_3.jpg.nksc"),
            ("NefKon Metadata", "0001_4.jpg.xmp"),
            ("NefKon Versions", "0001_5.jpg"),
        ] {
            let base = tmp.path().join(dir);
            fs::create_dir(&base).unwrap();
            fs::write(base.join(name), b"reserved").unwrap();
        }
        let path = f.output_path(&source, 1, &inputs).unwrap();
        assert_eq!(path.file_name().unwrap(), "0001_6.jpg");
        assert!(!missing.exists());
    }

    #[test]
    fn original_location_preserves_each_parent_and_never_overwrites() {
        let tmp = tempfile::tempdir().unwrap();
        let mut f = form(tmp.path());
        f.location = Location::Original;
        f.naming = Naming::Original;
        for name in ["甲", "乙"] {
            let dir = tmp.path().join(name);
            fs::create_dir(&dir).unwrap();
            let src = dir.join("photo.jpg");
            fs::write(&src, b"existing").unwrap();
            assert_eq!(
                f.output_path(&src, 1, &Inputs::default()).unwrap(),
                dir.join("photo_2.jpg")
            );
        }
    }
}

//! Each export workflow keeps its own queue in the settings directory. The
//! snapshot is replaced atomically. Each confirmed output costs one log line.
use super::ExportQueue;
use nefkon_core::{Result, catalog::Edits};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};

const MARKER: &str = "\n# NefKon completed v1\n";
const LIMIT: u64 = 128 * 1024 * 1024;

pub(crate) struct Journal {
    path: PathBuf,
    _lock: File,
    log: Option<File>,
}

pub(crate) trait Queue: PartialEq + serde::Serialize + serde::de::DeserializeOwned {
    fn count(&self) -> usize;
    fn validate(&self) -> Result<()>;
    fn items_mut(&mut self) -> &mut Vec<(usize, PathBuf, Edits)>;
}

impl Queue for ExportQueue {
    fn count(&self) -> usize {
        self.items.len()
    }
    fn items_mut(&mut self) -> &mut Vec<(usize, PathBuf, Edits)> {
        &mut self.items
    }
    fn validate(&self) -> Result<()> {
        let q = self;
        let f = &q.form;
        if q.items.is_empty()
            || f.format > 2
            || f.resize > 2
            || !(1..=100).contains(&f.quality)
            || !(32..=16000).contains(&f.edge)
            || !Path::new(&f.destination).is_absolute()
            || !(1..=9_999_999).contains(&f.start)
        {
            return Err("invalid export options".into());
        }
        f.validate_options()?;
        f.validate_profile()?;
        if let Some(data) = &f.xmp {
            for (key, record) in data {
                let number = key.parse::<usize>()?;
                if number < f.start as usize || number.to_string() != *key {
                    return Err("invalid XMP index".into());
                }
                record.packet(f.format == 0)?;
            }
        }
        let mut previous = 0;
        for (n, p, e) in &q.items {
            if *n <= previous
                || *n < f.start as usize
                || !p.is_absolute()
                || p.file_name().is_none()
            {
                return Err("invalid export sequence".into());
            }
            f.preview(p, *n)?;
            previous = *n;
            e.validate()?;
        }
        Ok(())
    }
}

impl Journal {
    fn lock(path: &Path) -> Result<Self> {
        fs::create_dir_all(path.parent().ok_or("missing settings directory")?)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.try_lock().map_err(|_| "另一个窗口正在导出")?;
        Ok(Self {
            path: path.to_owned(),
            _lock: lock,
            log: None,
        })
    }

    fn read<Q: Queue>(&self) -> Result<Option<Q>> {
        if !self.path.try_exists()? {
            return Ok(None);
        }
        let mut text = String::new();
        File::open(&self.path)?
            .take(LIMIT + 1)
            .read_to_string(&mut text)?;
        if text.len() as u64 > LIMIT {
            return Err("queue too large".into());
        }
        let (snapshot, log) = text
            .split_once(MARKER)
            .ok_or("incomplete export snapshot")?;
        let mut q: Q = toml::from_str(snapshot)?;
        q.validate()?;
        let mut completed = HashSet::new();
        // Only a full, newline-terminated entry confirms an output. A torn
        // final line cannot mark an unrelated shorter sequence number done.
        for line in log.split_inclusive('\n') {
            if !line.ends_with('\n') {
                break;
            }
            let n = line
                .trim_end()
                .strip_prefix("# done ")
                .ok_or("invalid progress")?
                .parse::<usize>()?;
            if !completed.insert(n) {
                return Err("duplicate progress".into());
            }
        }
        q.items_mut().retain(|(n, _, _)| !completed.remove(n));
        if !completed.is_empty() {
            return Err("unknown completed item".into());
        }
        Ok(Some(q))
    }

    pub(crate) fn restore<Q: Queue>(path: &Path) -> Result<Option<Q>> {
        if !path.try_exists()? {
            return Ok(None);
        }
        let journal = Self::lock(path)?;
        let queue = journal.read::<Q>()?;
        if queue.as_ref().is_some_and(|q| q.count() == 0) {
            journal.clear()?;
            return Ok(None);
        }
        Ok(queue)
    }

    pub(crate) fn begin<Q: Queue>(path: &Path, queue: &Q, retry: bool) -> Result<Self> {
        queue.validate()?;
        let mut journal = Self::lock(path)?;
        if journal.read::<Q>()?.as_ref() != retry.then_some(queue) {
            return Err("队列已在其他窗口更改".into());
        }
        let snapshot = toml::to_string(queue)?;
        if snapshot.len() + MARKER.len() + queue.count() * 32 > LIMIT as usize
            || snapshot.contains(MARKER)
        {
            return Err("cannot store export snapshot".into());
        }
        let mut f = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
        f.write_all(snapshot.as_bytes())?;
        f.write_all(MARKER.as_bytes())?;
        f.as_file().sync_all()?;
        if retry {
            f.persist(path)?;
        } else {
            f.persist_noclobber(path)?;
        }
        journal.log = Some(OpenOptions::new().append(true).open(path)?);
        Ok(journal)
    }

    pub(crate) fn complete(&mut self, n: usize) -> Result<()> {
        let log = self.log.as_mut().ok_or("no open export log")?;
        writeln!(log, "# done {n}")?;
        log.sync_all()?;
        Ok(())
    }
    pub(crate) fn clear(mut self) -> Result<()> {
        drop(self.log.take());
        fs::remove_file(&self.path)?;
        Ok(())
    }
    pub(crate) fn discard<Q: Queue>(path: &Path, expected: &Q) -> Result<()> {
        let journal = Self::lock(path)?;
        if journal.read::<Q>()?.as_ref() != Some(expected) {
            return Err("队列已改变".into());
        }
        journal.clear()
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Edits, Mode, Naming, Utility};
    use super::*;
    fn queue() -> ExportQueue {
        let mut app = Utility::default();
        app.export(&std::path::absolute("相册").unwrap());
        let mut form = app.exporter.unwrap();
        form.naming = Naming::Sequence;
        let edits = Edits {
            ev: 0.75,
            ..Default::default()
        };
        ExportQueue {
            mode: Mode::Auto,
            form,
            items: vec![
                (1, std::path::absolute("照片.png").unwrap(), edits),
                (12, std::path::absolute("b.nef").unwrap(), Edits::default()),
            ],
        }
    }
    #[test]
    #[cfg(windows)]
    fn profile_must_match_the_original_batch_after_restart() {
        let tmp = tempfile::tempdir().unwrap();
        let journal = tmp.path().join("pending.toml");
        let file = tmp.path().join("输出颜色.icm");
        let original = crate::platform::srgb_profile().unwrap().unwrap();
        fs::write(&file, &original).unwrap();
        let mut q = queue();
        q.form.custom_icc.get_or_insert_default().path = file.display().to_string();
        assert!(q.validate().is_err());
        q.form.output_color(false).unwrap();
        let mut j = Journal::begin(&journal, &q, false).unwrap();
        j.complete(1).unwrap();
        drop(j);
        fs::remove_file(&file).unwrap();
        let mut restored = Journal::restore::<ExportQueue>(&journal).unwrap().unwrap();
        assert_eq!(restored.items, q.items[1..]);
        assert!(restored.form.output_color(true).is_err());
        // Another valid ICC with a different creator signature at the same path.
        let mut replacement = original.clone();
        replacement[80..84].copy_from_slice(b"TEST");
        fs::write(&file, replacement).unwrap();
        let error = restored.form.output_color(true).err().unwrap();
        assert!(error.to_string().contains("已更改"), "{error}");
        fs::write(&file, original).unwrap();
        restored.form.output_color(true).unwrap();
        let mut j = Journal::begin(&journal, &restored, true).unwrap();
        j.complete(12).unwrap();
        j.clear().unwrap();
    }

    #[test]
    fn generated_profile_queue_retains_identity_and_rejects_changed_fingerprint() {
        use super::super::color::BuiltinFile;
        use nefkon_core::color::BuiltinRgb;
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("built-in.toml");
        let mut q = queue();
        assert!(q.form.builtin_icc.is_none());
        q.form.builtin_icc = Some(BuiltinFile::new(BuiltinRgb::DisplayP3));
        assert!(q.validate().is_err());
        let original = q.form.output_color(false).unwrap();
        let expected = original.icc().unwrap().to_vec();
        let mut j = Journal::begin(&path, &q, false).unwrap();
        j.complete(1).unwrap();
        drop(j);
        let mut restored = Journal::restore::<ExportQueue>(&path).unwrap().unwrap();
        assert_eq!(restored.items, q.items[1..]);
        assert_eq!(
            restored.form.output_color(true).unwrap().icc().unwrap(),
            expected
        );
        restored.form.embed = false;
        assert!(restored.validate().is_err());
        restored.form.embed = true;
        let mut serialized = toml::Value::try_from(&restored.form).unwrap();
        serialized["builtin_icc"]["sha256"] = toml::Value::String("0".repeat(64));
        let mut changed: super::super::ExportForm = serialized.try_into().unwrap();
        assert!(changed.output_color(true).is_err());
    }

    #[test]
    fn restart_retries_only_confirmed_remainder_and_rejects_stale_windows() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("queue.toml");
        let mut j = Journal::begin(&path, &queue(), false).unwrap();
        assert!(Journal::begin(&path, &queue(), true).is_err());
        j.complete(12).unwrap();
        drop(j);
        let q = Journal::restore::<ExportQueue>(&path).unwrap().unwrap();
        assert_eq!(q.items, queue().items[..1]);
        assert!(Journal::discard(&path, &queue()).is_err());
        assert!(Journal::begin(&path, &queue(), false).is_err());
        let mut j = Journal::begin(&path, &q, true).unwrap();
        j.complete(1).unwrap();
        drop(j);
        assert!(Journal::restore::<ExportQueue>(&path).unwrap().is_none());
        assert!(!path.exists());
        assert!(Journal::begin(&path, &q, true).is_err());
    }
    #[test]
    fn restored_queue_uses_saved_xmp_snapshot_for_the_original_sequence_number() {
        use nefkon_core::xmp::preset::Local;
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("pending.toml");
        let mut q = queue();
        q.form.xmp = Some(Default::default());
        q.items[0].1 = d.path().join("a.NEF");
        let photo = d.path().join("b.NEF");
        fs::write(&photo, b"source").unwrap();
        q.items[1].1 = photo.clone();
        let (mut state, packet) = Local::load(&photo).unwrap();
        let mut v = packet.values.clone();
        v[0] = "入队标题".into();
        let packet = state.save(&packet, &v).unwrap();
        q.prepare(|_, _| {}).unwrap();
        let mut j = Journal::begin(&path, &q, false).unwrap();
        j.complete(1).unwrap();
        drop(j);
        v[0] = "later".into();
        state.save(&packet, &v).unwrap();
        let restored = Journal::restore::<ExportQueue>(&path).unwrap().unwrap();
        assert_eq!(restored.items.len(), 1);
        let saved = restored.form.xmp.as_ref().unwrap();
        assert_eq!(saved.len(), 1);
        let text = String::from_utf8(saved["12"].packet(true).unwrap()).unwrap();
        assert!(text.contains("入队标题") && !text.contains("later"));
        let mut resumed = Journal::begin(&path, &restored, true).unwrap();
        resumed.complete(12).unwrap();
        drop(resumed);
        assert!(Journal::restore::<ExportQueue>(&path).unwrap().is_none());
    }

    #[test]
    fn incomplete_progress_replays_conservatively_and_bad_manifest_survives() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("queue.toml");
        let mut j = Journal::begin(&path, &queue(), false).unwrap();
        j.log.as_mut().unwrap().write_all(b"# done 1").unwrap();
        drop(j);
        assert!(Journal::restore::<ExportQueue>(&path).unwrap().unwrap() == queue());
        Journal::discard(&path, &queue()).unwrap();
        fs::write(&path, "broken").unwrap();
        assert!(Journal::restore::<ExportQueue>(&path).is_err());
        assert!(Journal::begin(&path, &queue(), false).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "broken");
    }
}

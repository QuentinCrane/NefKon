//! One speculative fitted RAW, independent of the viewer and export caches.
//! Never publish from this worker. The foreground checks file identity and
//! the current request again before displaying anything.
use super::*;
use std::sync::Mutex;

pub(super) struct Plan {
    pub path: PathBuf,
    pub edit: Edits,
    pub limit: u32,
}

pub(super) struct Loaded {
    pub data: Box<dyn engine::Prepared>,
    pub rendered: Option<Frame>,
}

struct Pending {
    plan: Plan,
    stamp: FileStamp,
    result: Receiver<Loaded>,
}

#[derive(Clone, Default)]
pub(super) struct Slot(Arc<Mutex<Option<Pending>>>);

impl Slot {
    pub fn take(
        &self,
        r: &Request,
        stamp: Option<FileStamp>,
        limit: u32,
        active: &AtomicU64,
    ) -> Option<Loaded> {
        let pending = self.0.lock().ok()?.take()?;
        if r.full_pixels
            || r.embedded
            || pending.plan.path != r.path
            || Some(pending.stamp) != stamp
            || pending.plan.edit.effective().raw_denoise != r.edit.effective().raw_denoise
            || r.edit.effective().ai_denoise > 0
        {
            return None;
        }
        // Join an in-flight decode instead of allocating a second sensor.
        // No mutex is held while waiting. A failed worker drops the sender.
        let mut loaded = loop {
            match pending
                .result
                .recv_timeout(std::time::Duration::from_millis(8))
            {
                Ok(data) => break data,
                Err(mpsc::RecvTimeoutError::Timeout) if active.load(Ordering::Acquire) == r.id => {
                    continue;
                }
                Err(_) => return None,
            }
        };
        if FileStamp::read(&r.path) != stamp {
            return None;
        }
        if pending.plan.edit.appearance() != r.edit.appearance() || pending.plan.limit != limit {
            loaded.rendered = None;
        }
        Some(loaded)
    }
}

fn eligible_local_source(path: &Path) -> bool {
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        if metadata.st_flags() & 0x4000_0000 != 0 {
            return false;
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Reparse, offline, recall-on-open/recall-on-data-access cloud placeholders.
        if metadata.file_attributes() & (0x400 | 0x1000 | 0x4_0000 | 0x40_0000) != 0 {
            return false;
        }
    }
    true
}
pub(super) fn start(engines: Registry) -> (Sender<Option<Plan>>, Slot) {
    let (send, rx) = mpsc::channel::<Option<Plan>>();
    let slot = Slot::default();
    let worker = slot.clone();
    thread::spawn(move || {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        nefkon_apple::utility_worker();
        while let Ok(first) = rx.recv() {
            let next = rx.try_iter().last().unwrap_or(first);
            *worker.0.lock().unwrap() = None;
            let Some(plan) = next else { continue };
            let path = plan.path.clone();
            // Skip symlinks, devices, pipes and offline placeholders. Only a
            // deliberate selection should cause an iCloud download.
            if plan.edit.effective().ai_denoise > 0 || !eligible_local_source(&path) {
                continue;
            }
            let Some(stamp) = FileStamp::read(&path) else {
                continue;
            };
            let edit = plan.edit;
            let limit = plan.limit;
            let (tx, result) = mpsc::channel();
            *worker.0.lock().unwrap() = Some(Pending {
                plan,
                stamp,
                result,
            });
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Option<()> {
                let choice = engines.select(Mode::Independent, &path, &edit).ok()?;
                let data = choice.prepare(&path, Quality::Preview(2048)).ok()?;
                let rendered = data.render(&edit).ok().map(|rgb| {
                    frame(
                        &image::DynamicImage::ImageRgb16(rgb),
                        String::new(),
                        false,
                        limit,
                    )
                });
                tx.send(Loaded { data, rendered }).ok()
            }));
        }
    });
    (send, slot)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dummy;
    impl engine::Prepared for Dummy {
        fn description(&self) -> &str {
            "dummy"
        }
        fn render(&self, _: &Edits) -> Result<nefkon_core::Rgb16> {
            unreachable!()
        }
    }

    #[test]
    fn invalidate_replaced_sources_and_only_reuse_compatible_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shot.NEF");
        std::fs::write(&path, b"old").unwrap();
        let before = FileStamp::read(&path);
        let make = || {
            let slot = Slot::default();
            let (tx, result) = mpsc::channel();
            let plan = Plan {
                path: path.clone(),
                edit: Edits::default(),
                limit: 2048,
            };
            *slot.0.lock().unwrap() = Some(Pending {
                plan,
                stamp: before.unwrap(),
                result,
            });
            let rendered = Some(frame(
                &image::DynamicImage::new_rgb8(3, 2),
                String::new(),
                false,
                2048,
            ));
            tx.send(Loaded {
                data: Box::new(Dummy),
                rendered,
            })
            .unwrap();
            slot
        };
        let mut r = Request {
                preview_edge: 2048,
            mask_overlay: None,
            id: 1,
            path: path.clone(),
            edit: Edits::default(),
            embedded: false,
            full_pixels: false,
            mode: Mode::Independent,
        };
        let active = AtomicU64::new(1);
        assert!(
            make()
                .take(&r, before, 2048, &active)
                .unwrap()
                .rendered
                .is_some()
        );
        assert!(
            make()
                .take(&r, before, 1024, &active)
                .unwrap()
                .rendered
                .is_none()
        );
        r.edit.ev = 0.5;
        assert!(
            make()
                .take(&r, before, 2048, &active)
                .unwrap()
                .rendered
                .is_none()
        );
        r.full_pixels = true;
        assert!(make().take(&r, before, 2048, &active).is_none());
        r.full_pixels = false;
        let new = dir.path().join("replacement");
        std::fs::write(&new, b"new").unwrap();
        std::fs::rename(new, &path).unwrap();
        assert!(make().take(&r, before, 2048, &active).is_none());
    }
}

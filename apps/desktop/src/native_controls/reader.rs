//! Latest-only capability reads. Never block the UI or apply another photo's values.
use crate::jobs::FileStamp;
use eframe::egui::Context;
use nefkon_core::{
    catalog::Edits,
    engine::Registry,
    native_capabilities::{Capabilities, Selection},
};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
};

#[derive(Clone, Debug, Eq, PartialEq)]
struct Key {
    path: PathBuf,
    stamp: FileStamp,
    choice: Selection,
}
struct Request {
    generation: u64,
    key: Key,
    registry: Registry,
    ctx: Context,
}
type Finished = (u64, Key, Result<Capabilities, String>);
#[derive(Default)]
pub(crate) struct Reader {
    key: Option<Key>,
    generation: Arc<AtomicU64>,
    tx: Option<mpsc::Sender<Request>>,
    rx: Option<mpsc::Receiver<Finished>>,
    cache: VecDeque<(Key, Capabilities)>,
    result: Option<Result<Capabilities, String>>,
}
#[derive(Clone, Default)]
pub(crate) struct View {
    choice: Selection,
    result: Option<Result<Capabilities, String>>,
    pub(crate) enabled: bool,
}
impl View {
    pub(crate) fn caps(&self, e: &Edits) -> Option<&Capabilities> {
        (self.choice == Selection::from_edits(e)).then_some(())?;
        self.result.as_ref()?.as_ref().ok()
    }
    pub(crate) fn message(&self) -> Option<&str> {
        if !self.enabled {
            return Some("原厂显影未启用");
        }
        match &self.result {
            None => Some("读取相机参数…"),
            Some(Err(_)) => Some("当前参数能力不可用"),
            Some(Ok(_)) => None,
        }
    }
}
impl Reader {
    fn bump(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::AcqRel) + 1
    }
    pub(crate) fn refresh(
        &mut self,
        ctx: &Context,
        registry: &Registry,
        raw: Option<&Path>,
        edit: &Edits,
        enabled: bool,
    ) -> View {
        // Snapshot metadata and file identity; the worker additionally hashes
        // bytes before/after independent reads. Obsolete results are discarded.
        let next = raw.filter(|_| enabled).and_then(|path| {
            Some(Key {
                path: path.to_owned(),
                stamp: FileStamp::read(path)?,
                choice: Selection::from_edits(edit),
            })
        });
        if let Some(rx) = &self.rx {
            for (n, key, result) in rx.try_iter() {
                if self.generation.load(Ordering::Acquire) == n && self.key.as_ref() == Some(&key) {
                    if let Ok(cap) = &result {
                        self.cache.retain(|(k, _)| k != &key);
                        self.cache.push_front((key, cap.clone()));
                        self.cache.truncate(16);
                    }
                    self.result = Some(result);
                }
            }
        }
        if self.key != next {
            self.key = next;
            self.result = None;
            let n = self.bump();
            if let Some(key) = self.key.clone() {
                if let Some((_, cap)) = self.cache.iter().find(|(k, _)| k == &key) {
                    self.result = Some(Ok(cap.clone()));
                } else {
                    if self.tx.is_none() {
                        let (tx, rx) = mpsc::channel::<Request>();
                        let (done_tx, done_rx) = mpsc::channel::<Finished>();
                        let active = self.generation.clone();
                        std::thread::spawn(move || {
                            while let Ok(mut r) = rx.recv() {
                                while let Ok(next) = rx.try_recv() {
                                    r = next;
                                }
                                let cancelled = || active.load(Ordering::Acquire) != r.generation;
                                if cancelled() {
                                    continue;
                                }
                                let result = r
                                    .registry
                                    .native_capabilities(&r.key.path, r.key.choice, &cancelled)
                                    .map_err(|e| e.to_string());
                                if !cancelled() {
                                    let _ = done_tx.send((r.generation, r.key, result));
                                    r.ctx.request_repaint();
                                }
                            }
                        });
                        self.tx = Some(tx);
                        self.rx = Some(done_rx);
                    }
                    if self
                        .tx
                        .as_ref()
                        .unwrap()
                        .send(Request {
                            generation: n,
                            key,
                            registry: registry.clone(),
                            ctx: ctx.clone(),
                        })
                        .is_err()
                    {
                        self.result = Some(Err("capability worker stopped".into()));
                    }
                }
            }
        }
        View {
            choice: Selection::from_edits(edit),
            result: self.result.clone(),
            enabled,
        }
    }
    pub(crate) fn retry(&mut self) {
        self.key = None;
        self.result = None;
        self.bump();
    }
}
impl Drop for Reader {
    fn drop(&mut self) {
        self.bump();
    }
}
#[test]
fn old_capability_cannot_seed_controls_after_selection_changes() {
    let e = Edits::default();
    let mut view = View {
        choice: Selection::from_edits(&e),
        result: Some(Ok(Capabilities {
            schema: 1,
            pc_contrast: Some([-3., -3., 3., 0.25]),
            ..Default::default()
        })),
        enabled: true,
    };
    assert_eq!(view.caps(&e).unwrap().pc_contrast.unwrap()[0], -3.);
    assert!(
        view.caps(&Edits {
            native_picture: 3,
            ..e
        })
        .is_none()
    );
    view.choice = Selection::from_edits(&Edits {
        native_picture: 3,
        ..e
    });
    assert!(view.caps(&e).is_none());
}

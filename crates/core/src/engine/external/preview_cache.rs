//! Shared, bounded memory-only sensor-to-RGB preview bases for one explicit provider.
use crate::{Rgb16, catalog::Edits};
use std::{collections::VecDeque, path::PathBuf, sync::Arc};
const LIMIT_BYTES: usize = 48 * 1024 * 1024;
const LIMIT_ENTRIES: usize = 4;

#[derive(Clone, PartialEq)]
pub(super) struct Key {
    pub source: PathBuf,
    pub source_hash: String,
    pub provider: String,
    pub edge: u32,
    pub edits: Edits,
}
struct Entry {
    key: Key,
    raster: Arc<Rgb16>,
    bytes: usize,
}
pub(super) struct Cache {
    entries: VecDeque<Entry>,
    total: usize,
    max_bytes: usize,
    max_entries: usize,
}
impl Default for Cache {
    fn default() -> Self {
        Self::new(LIMIT_BYTES, LIMIT_ENTRIES)
    }
}
impl Cache {
    pub(super) fn fits(raster: &Rgb16) -> bool {
        raster.as_raw().len().saturating_mul(2) <= LIMIT_BYTES
    }
    fn new(max_bytes: usize, max_entries: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            total: 0,
            max_bytes,
            max_entries,
        }
    }
    pub(super) fn get(&mut self, key: &Key) -> Option<Arc<Rgb16>> {
        let i = self.entries.iter().position(|e| &e.key == key)?;
        let item = self.entries.remove(i)?;
        let result = item.raster.clone();
        self.entries.push_back(item);
        Some(result)
    }
    pub(super) fn put(&mut self, key: Key, raster: Arc<Rgb16>) {
        let bytes = raster.as_raw().len().saturating_mul(2);
        if bytes > self.max_bytes || self.max_entries == 0 {
            return;
        }
        if let Some(i) = self.entries.iter().position(|e| e.key == key) {
            self.total -= self.entries.remove(i).unwrap().bytes;
        }
        while self.total.saturating_add(bytes) > self.max_bytes
            || self.entries.len() >= self.max_entries
        {
            let Some(old) = self.entries.pop_front() else {
                break;
            };
            self.total -= old.bytes;
        }
        self.total += bytes;
        self.entries.push_back(Entry { key, raster, bytes });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn key(name: &str) -> Key {
        Key {
            source: PathBuf::from(name),
            source_hash: "source".into(),
            provider: "worker".into(),
            edge: 8,
            edits: Edits::default(),
        }
    }
    #[test]
    fn exact_identity_and_bounded_lru() {
        let mut c = Cache::new(12, 2);
        let p = Arc::new(Rgb16::new(1, 1)); // 6 bytes each
        let (a, b, d) = (key("a"), key("b"), key("d"));
        c.put(a.clone(), p.clone());
        c.put(b.clone(), p.clone());
        assert!(c.get(&a).is_some());
        c.put(d.clone(), p.clone());
        assert!(c.get(&b).is_none());
        assert!(c.get(&a).is_some());
        assert!(c.get(&d).is_some());
        assert_eq!(c.total, 12);
        let mut changed = a.clone();
        changed.edge += 1;
        assert!(c.get(&changed).is_none());
        let mut changed = a.clone();
        changed.source_hash = "different".into();
        assert!(c.get(&changed).is_none());
        let mut changed = a.clone();
        changed.provider = "different".into();
        assert!(c.get(&changed).is_none());
        let mut changed = a.clone();
        changed.edits.ev = 1.;
        assert!(c.get(&changed).is_none());
        c.put(key("oversize"), Arc::new(Rgb16::new(2, 2)));
        assert_eq!(c.total, 12);
        assert_eq!(c.entries.len(), 2);
    }
}

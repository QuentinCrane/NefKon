//! Small prepared preview cache; drop evicted buffers before source decoding.
use std::collections::VecDeque;
pub(super) struct PreviewLru<K, V>(VecDeque<(K, V)>);
impl<K: PartialEq, V> PreviewLru<K, V> {
    pub(super) const fn new() -> Self {
        Self(VecDeque::new())
    }
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
    pub(super) fn get(&mut self, key: &K) -> Option<&V> {
        let i = self.0.iter().position(|(k, _)| k == key)?;
        let entry = self.0.remove(i)?;
        self.0.push_front(entry);
        self.0.front().map(|(_, v)| v)
    }
    pub(super) fn get_or_load<E>(
        &mut self,
        key: K,
        limit: usize,
        load: impl FnOnce() -> Result<V, E>,
    ) -> Result<&V, E> {
        let limit = limit.clamp(1, 2);
        // Promote matching entry before reducing the limit on low-RAM devices.
        if let Some(i) = self.0.iter().position(|(k, _)| k == &key) {
            let entry = self.0.remove(i).unwrap();
            self.0.push_front(entry);
            self.0.truncate(limit);
        } else {
            self.0.truncate(limit - 1);
            self.0.push_front((key, load()?));
        }
        Ok(&self.0.front().unwrap().1)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn returning_to_recent_preview_does_not_decode_again_and_low_ram_drops_before_loading() {
        use std::cell::Cell;
        let count = Cell::new(0);
        let mut lru = PreviewLru::new();
        let load = || {
            count.set(count.get() + 1);
            Ok::<_, ()>(count.get())
        };
        assert_eq!(*lru.get_or_load(1, 2, load).unwrap(), 1);
        assert_eq!(*lru.get_or_load(2, 2, load).unwrap(), 2);
        assert_eq!(*lru.get_or_load(1, 2, load).unwrap(), 1);
        assert_eq!(count.get(), 2);
        assert_eq!(*lru.get_or_load(3, 2, load).unwrap(), 3);
        assert!(lru.get(&2).is_none());
        assert_eq!(*lru.get_or_load(1, 1, load).unwrap(), 1);
        assert!(lru.get(&3).is_none());
        lru.clear();
        assert!(lru.get(&1).is_none());
    }
}

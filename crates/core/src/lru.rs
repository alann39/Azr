use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;

/// Fixed-capacity map that incrementally evicts the least-recently-used batch when full.
pub struct LruMap<K, V> {
    map: HashMap<K, (V, u64)>,
    cap: usize,
    evict_batch: usize,
    clock: u64,
}

impl<K: Eq + Hash + Clone, V> LruMap<K, V> {
    pub fn new(cap: usize) -> Self {
        let evict_batch = (cap / 10).max(1);
        Self {
            map: HashMap::with_capacity(cap.min(256)),
            cap,
            evict_batch,
            clock: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn contains_key<Q>(&self, k: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.map.contains_key(k)
    }

    pub fn peek<Q>(&self, k: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.map.get(k).map(|(v, _)| v)
    }

    pub fn get<Q>(&mut self, k: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        if !self.map.contains_key(k) {
            return None;
        }
        self.clock += 1;
        let stamp = self.clock;
        if let Some(entry) = self.map.get_mut(k) {
            entry.1 = stamp;
            Some(&entry.0)
        } else {
            None
        }
    }

    pub fn insert(&mut self, k: K, v: V) {
        if self.cap == 0 {
            return;
        }
        self.clock += 1;
        let stamp = self.clock;
        if let Some(entry) = self.map.get_mut(&k) {
            *entry = (v, stamp);
            return;
        }
        if self.map.len() >= self.cap {
            let need = (self.map.len() - self.cap + 1)
                .max(self.evict_batch)
                .min(self.map.len());
            let mut order: Vec<(u64, K)> = self
                .map
                .iter()
                .map(|(ek, (_, ts))| (*ts, ek.clone()))
                .collect();
            order.select_nth_unstable_by_key(need - 1, |&(ts, _)| ts);
            for (_, evict_key) in order.into_iter().take(need) {
                self.map.remove(&evict_key);
            }
        }
        self.map.insert(k, (v, stamp));
    }

    pub fn remove(&mut self, k: &K) -> Option<V> {
        self.map.remove(k).map(|(v, _)| v)
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.clock = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::LruMap;

    #[test]
    fn evicts_oldest_and_preserves_hot_keys() {
        let mut m = LruMap::new(4);
        m.insert("a", 1);
        m.insert("b", 2);
        m.insert("c", 3);
        m.insert("d", 4);
        assert_eq!(m.get(&"a"), Some(&1));

        m.insert("e", 5);
        assert!(m.len() <= 4);
        assert_eq!(m.peek(&"a"), Some(&1));
        assert_eq!(m.peek(&"b"), None);
        assert_eq!(m.peek(&"e"), Some(&5));
    }

    #[test]
    fn never_exceeds_capacity_and_clears_cleanly() {
        let mut m = LruMap::new(10);
        for i in 0..35 {
            m.insert(i, i * 10);
            assert!(m.len() <= 10);
        }
        assert!(m.peek(&34).is_some());
        assert!(m.peek(&0).is_none());

        m.clear();
        assert_eq!(m.len(), 0);
        assert!(m.is_empty());
    }
}

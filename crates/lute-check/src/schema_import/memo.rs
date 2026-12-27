//! `Memo`, a per-invocation cache of immutable values.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

#[cfg(doc)]
use lute_manifest::deps::Recorded;

/// A per-invocation cache of immutable values.
///
/// Entries are stored behind `Arc`; cache hits clone only the pointer. The
/// per-key `OnceLock` keeps unrelated keys independent while avoiding holding
/// the map lock during an expensive parse. Each entry carries a `M` beside
/// its value: what a tracked cache records about the entry's build
/// ([`Recorded`]), `()` elsewhere.
#[derive(Debug)]
pub struct Memo<K, V, M = ()> {
    map: Mutex<HashMap<K, MemoCell<V, M>>>,
}

type MemoCell<V, M> = Arc<OnceLock<(Arc<V>, M)>>;

impl<K, V, M> Default for Memo<K, V, M> {
    fn default() -> Self {
        Memo {
            map: Mutex::new(HashMap::new()),
        }
    }
}

impl<K: Eq + std::hash::Hash, V, M: Default> Memo<K, V, M> {
    /// Return the shared value for `key`, computing it once on first use.
    pub fn get_or_init(&self, key: K, init: impl FnOnce() -> V) -> Arc<V> {
        self.get_or_init_with(key, || (init(), M::default()))
    }
}

impl<K: Eq + std::hash::Hash, V, M> Memo<K, V, M> {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<K, MemoCell<V, M>>> {
        self.map
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Return the shared value for `key`, computing it and its entry
    /// metadata once on first use.
    pub fn get_or_init_with(&self, key: K, init: impl FnOnce() -> (V, M)) -> Arc<V> {
        let cell = Arc::clone(self.lock().entry(key).or_default());
        Arc::clone(
            &cell
                .get_or_init(|| {
                    let (value, meta) = init();
                    (Arc::new(value), meta)
                })
                .0,
        )
    }

    /// Remove `key`'s entry; whether there was one. A value handed out
    /// stays alive in its holders' `Arc`s.
    pub fn remove(&self, key: &K) -> bool {
        self.lock().remove(key).is_some()
    }

    /// Keep the built entries `keep` accepts, and every entry still being
    /// built (its builder holds it).
    pub fn retain(&self, mut keep: impl FnMut(&K) -> bool) {
        self.lock()
            .retain(|k, cell| cell.get().is_none() || keep(k));
    }

    /// `f` over the metadata of `key`'s built entry.
    pub fn meta<R>(&self, key: &K, f: impl FnOnce(&M) -> R) -> Option<R> {
        let cell = self.lock().get(key).map(Arc::clone)?;
        cell.get().map(|(_, m)| f(m))
    }

    /// `f` over the metadata of every built entry (outside the map lock);
    /// returns how many there are.
    pub fn for_each_meta(&self, mut f: impl FnMut(&M)) -> usize {
        let cells: Vec<MemoCell<V, M>> = self.lock().values().map(Arc::clone).collect();
        let mut n = 0;
        for (_, m) in cells.iter().filter_map(|c| c.get()) {
            f(m);
            n += 1;
        }
        n
    }
}

//! A bounded least-recently-used map: the layout and run-bitmap caches of the bridge.
//!
//! Each entry has a cost; when the total passes the limit, the least recently used quarter
//! of the entries (by use tick) is dropped at once, so an eviction costs one sort per many
//! inserts instead of one scan per insert.

use std::collections::BTreeMap;

pub(crate) struct Lru<K: Ord, V> {
    map: BTreeMap<K, (u64, V)>,
    tick: u64,
    cost: usize,
    limit: usize,
    cost_of: fn(&V) -> usize,
    pub(crate) evictions: u64,
}

impl<K: Ord + Clone, V> Lru<K, V> {
    /// An empty map that keeps the total cost at or under `limit`.
    pub(crate) fn new(limit: usize, cost_of: fn(&V) -> usize) -> Self {
        Self {
            map: BTreeMap::new(),
            tick: 0,
            cost: 0,
            limit,
            cost_of,
            evictions: 0,
        }
    }

    /// The value of `key`, marked as used now.
    pub(crate) fn get(&mut self, key: &K) -> Option<&V> {
        self.tick += 1;
        let tick = self.tick;
        self.map.get_mut(key).map(|e| {
            e.0 = tick;
            &e.1
        })
    }

    /// Stores `value` under `key` (replacing what was there) and evicts past the limit.
    pub(crate) fn insert(&mut self, key: K, value: V) {
        self.tick += 1;
        self.cost += (self.cost_of)(&value);
        if let Some((_, old)) = self.map.insert(key, (self.tick, value)) {
            self.cost -= (self.cost_of)(&old);
        }
        if self.cost > self.limit {
            self.evict();
        }
    }

    /// Drops the least recently used quarter (at least one entry) until under the limit.
    fn evict(&mut self) {
        while self.cost > self.limit && !self.map.is_empty() {
            let mut ticks: Vec<u64> = self.map.values().map(|e| e.0).collect();
            let quarter = ticks.len() / 4;
            let (_, cut, _) = ticks.select_nth_unstable(quarter);
            let cut = *cut;
            let cost_of = self.cost_of;
            let (mut freed, mut dropped) = (0, 0);
            self.map.retain(|_, e| {
                let keep = e.0 > cut;
                if !keep {
                    freed += cost_of(&e.1);
                    dropped += 1;
                }
                keep
            });
            self.cost -= freed;
            self.evictions += dropped;
        }
    }

    /// The number of entries.
    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }

    /// The total cost of the entries.
    pub(crate) fn cost(&self) -> usize {
        self.cost
    }

    /// Drops every entry.
    pub(crate) fn clear(&mut self) {
        self.map.clear();
        self.cost = 0;
    }
}

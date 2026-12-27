use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crate::types::{RenderedSpecimen, SpecimenCacheKey};

/// Bounded in-memory LRU cache of rasterized font specimen strips.
pub struct SpecimenCache {
    max_bytes: usize,
    total_bytes: usize,
    tick: u64,
    entries: HashMap<Arc<SpecimenCacheKey>, (Arc<RenderedSpecimen>, u64)>,
    by_tick: BTreeMap<u64, Arc<SpecimenCacheKey>>,
}

impl SpecimenCache {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            total_bytes: 0,
            tick: 0,
            entries: HashMap::new(),
            by_tick: BTreeMap::new(),
        }
    }

    pub fn from_mb(max_mb: usize) -> Self {
        Self::new(max_mb.saturating_mul(1024 * 1024))
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    pub fn get(&mut self, key: &SpecimenCacheKey) -> Option<Arc<RenderedSpecimen>> {
        let (stored_key, (specimen, old_tick)) = self.entries.get_key_value(key)?;
        let stored_key = Arc::clone(stored_key);
        let specimen = Arc::clone(specimen);
        let old_tick = *old_tick;

        self.by_tick.remove(&old_tick);
        self.tick = self.tick.wrapping_add(1);
        let new_tick = self.tick;
        if let Some(entry) = self.entries.get_mut(&stored_key) {
            entry.1 = new_tick;
        }
        self.by_tick.insert(new_tick, stored_key);
        Some(specimen)
    }

    pub fn insert(&mut self, key: SpecimenCacheKey, specimen: Arc<RenderedSpecimen>) {
        let size = specimen.byte_size();
        if let Some((old, old_tick)) = self.entries.remove(&key) {
            self.by_tick.remove(&old_tick);
            self.total_bytes = self.total_bytes.saturating_sub(old.byte_size());
        }

        // Never store an oversized specimen that would wipe the entire cache and still breach
        // `max_bytes`.
        if self.max_bytes == 0 || size > self.max_bytes {
            return;
        }

        let arc_key = Arc::new(key);
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        self.total_bytes = self.total_bytes.saturating_add(size);
        self.entries.insert(Arc::clone(&arc_key), (specimen, tick));
        self.by_tick.insert(tick, Arc::clone(&arc_key));

        self.evict_over_limit(&arc_key);
    }

    /// Removes all cached specimens belonging to `font_key`.
    pub fn remove_font(&mut self, font_key: &str) {
        let doomed: Vec<Arc<SpecimenCacheKey>> = self
            .entries
            .keys()
            .filter(|k| k.font_key == font_key)
            .cloned()
            .collect();
        for key in doomed {
            if let Some((removed, tick)) = self.entries.remove(&key) {
                self.by_tick.remove(&tick);
                self.total_bytes = self.total_bytes.saturating_sub(removed.byte_size());
            }
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.by_tick.clear();
        self.total_bytes = 0;
    }

    fn evict_over_limit(&mut self, protected: &Arc<SpecimenCacheKey>) {
        while self.total_bytes > self.max_bytes && self.entries.len() > 1 {
            let Some((tick, victim_key)) = self.by_tick.pop_first() else {
                break;
            };
            if victim_key == *protected {
                self.by_tick.insert(tick, victim_key);
                break;
            }
            if let Some((removed, _)) = self.entries.remove(&victim_key) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.byte_size());
            }
        }
    }
}

use std::collections::HashMap;
use std::sync::Arc;

use crate::types::{RenderedSpecimen, SpecimenCacheKey};

/// Bounded in-memory LRU cache of rasterized font specimen strips.
pub struct SpecimenCache {
    max_bytes: usize,
    total_bytes: usize,
    tick: u64,
    entries: HashMap<SpecimenCacheKey, (Arc<RenderedSpecimen>, u64)>,
}

impl SpecimenCache {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            total_bytes: 0,
            tick: 0,
            entries: HashMap::new(),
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
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        let entry = self.entries.get_mut(key)?;
        entry.1 = tick;
        Some(Arc::clone(&entry.0))
    }

    pub fn insert(&mut self, key: SpecimenCacheKey, specimen: Arc<RenderedSpecimen>) {
        let size = specimen.byte_size();
        if let Some((old, _)) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(old.byte_size());
        }

        if self.max_bytes == 0 {
            return;
        }

        self.tick = self.tick.wrapping_add(1);
        self.total_bytes = self.total_bytes.saturating_add(size);
        self.entries.insert(key.clone(), (specimen, self.tick));

        self.evict_over_limit(&key);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.total_bytes = 0;
    }

    fn evict_over_limit(&mut self, protected: &SpecimenCacheKey) {
        while self.total_bytes > self.max_bytes && self.entries.len() > 1 {
            let victim = self
                .entries
                .iter()
                .filter(|(k, _)| *k != protected)
                .min_by_key(|(_, (_, last_used))| *last_used)
                .map(|(k, _)| k.clone());

            let Some(victim_key) = victim else {
                break;
            };
            if let Some((removed, _)) = self.entries.remove(&victim_key) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.byte_size());
            }
        }
    }
}

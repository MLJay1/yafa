use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::cache::SpecimenCache;
use crate::error::{RenderError, Result};
use crate::raster::{check_text_coverage, inspect_font_bytes, render_specimen_bytes};
use crate::types::{FontInspection, RenderRequest, RenderedSpecimen, TextCoverage};

const DEFAULT_SPECIMEN_CACHE_MB: usize = 64;
const DEFAULT_MAX_CACHED_FONTS: usize = 96;

/// Thread-safe, framework-agnostic font specimen renderer designed to run on
/// background worker threads (`spawn_blocking` / rayon / thread pool).
pub struct FontRenderer {
    specimens: Mutex<SpecimenCache>,
    fonts: Mutex<FontByteLru>,
}

struct FontByteLru {
    entries: HashMap<String, (Arc<Vec<u8>>, u64)>,
    tick: u64,
    max_entries: usize,
}

impl FontByteLru {
    fn new(max_entries: usize) -> Self {
        Self {
            entries: HashMap::new(),
            tick: 0,
            max_entries,
        }
    }

    fn get(&mut self, key: &str) -> Option<Arc<Vec<u8>>> {
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        let entry = self.entries.get_mut(key)?;
        entry.1 = tick;
        Some(Arc::clone(&entry.0))
    }

    fn insert(&mut self, key: String, bytes: Arc<Vec<u8>>) {
        if self.entries.len() >= self.max_entries
            && !self.entries.contains_key(&key)
            && let Some(victim) = self
                .entries
                .iter()
                .min_by_key(|(_, (_, last_used))| *last_used)
                .map(|(k, _)| k.clone())
        {
            self.entries.remove(&victim);
        }
        self.tick = self.tick.wrapping_add(1);
        self.entries.insert(key, (bytes, self.tick));
    }
}

impl Default for FontRenderer {
    fn default() -> Self {
        Self::new(DEFAULT_SPECIMEN_CACHE_MB)
    }
}

impl FontRenderer {
    pub fn new(specimen_cache_mb: usize) -> Self {
        Self {
            specimens: Mutex::new(SpecimenCache::from_mb(specimen_cache_mb)),
            fonts: Mutex::new(FontByteLru::new(DEFAULT_MAX_CACHED_FONTS)),
        }
    }

    pub fn with_specimen_cache_bytes(max_bytes: usize) -> Self {
        Self {
            specimens: Mutex::new(SpecimenCache::new(max_bytes)),
            fonts: Mutex::new(FontByteLru::new(DEFAULT_MAX_CACHED_FONTS)),
        }
    }

    /// Renders a specimen from a font file path, caching both font bytes and the RGBA output.
    pub fn render_from_path(
        &self,
        path: &Path,
        req: &RenderRequest,
    ) -> Result<Arc<RenderedSpecimen>> {
        let key = req.cache_key();
        if let Some(hit) = self
            .specimens
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
        {
            return Ok(hit);
        }

        let font_bytes = self.load_or_get_font_bytes(&req.font_key, path)?;
        let rendered = Arc::new(render_specimen_bytes(&font_bytes, req)?);
        self.specimens
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, Arc::clone(&rendered));
        Ok(rendered)
    }

    /// Renders a specimen directly from raw font bytes, caching the RGBA output.
    pub fn render_from_bytes(
        &self,
        bytes: &[u8],
        req: &RenderRequest,
    ) -> Result<Arc<RenderedSpecimen>> {
        let key = req.cache_key();
        if let Some(hit) = self
            .specimens
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
        {
            return Ok(hit);
        }

        let rendered = Arc::new(render_specimen_bytes(bytes, req)?);
        self.specimens
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, Arc::clone(&rendered));
        Ok(rendered)
    }

    /// Inspects axes, OpenType features, glyph count, and character coverage for a font path.
    pub fn inspect_from_path(
        &self,
        font_key: &str,
        path: &Path,
        face_index: u32,
    ) -> Result<FontInspection> {
        let font_bytes = self.load_or_get_font_bytes(font_key, path)?;
        inspect_font_bytes(&font_bytes, face_index)
    }

    /// Checks which unique non-whitespace characters in `text` are supported by the font at `path`.
    pub fn check_coverage_from_path(
        &self,
        font_key: &str,
        path: &Path,
        face_index: u32,
        text: &str,
    ) -> Result<TextCoverage> {
        let font_bytes = self.load_or_get_font_bytes(font_key, path)?;
        check_text_coverage(&font_bytes, face_index, text)
    }

    /// Evicts cached raw bytes for a font (e.g. when the file is modified or removed).
    pub fn evict_font(&self, font_key: &str) {
        self.fonts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .remove(font_key);
    }

    /// Clears both the specimen RGBA LRU cache and cached font bytes.
    pub fn clear_cache(&self) {
        self.specimens
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.fonts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .clear();
    }

    fn load_or_get_font_bytes(&self, font_key: &str, path: &Path) -> Result<Arc<Vec<u8>>> {
        if let Some(cached) = self
            .fonts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(font_key)
        {
            return Ok(cached);
        }

        let bytes = Arc::new(fs::read(path).map_err(|e| RenderError::io(path, e))?);
        self.fonts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(font_key.to_string(), Arc::clone(&bytes));
        Ok(bytes)
    }
}

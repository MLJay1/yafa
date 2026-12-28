use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::cache::SpecimenCache;
use crate::error::{RenderError, Result};
use crate::raster::{
    check_text_coverage, inspect_font_bytes, render_specimen_bytes, render_specimen_with_face,
};
use crate::types::{FontInspection, RenderRequest, RenderedSpecimen, TextCoverage};

const DEFAULT_SPECIMEN_CACHE_MB: usize = 64;
const DEFAULT_MAX_CACHED_FONTS: usize = 96;
const DEFAULT_MAX_CACHED_FONT_BYTES: usize = 128 * 1024 * 1024;
const MAX_FONT_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// A parsed `rustybuzz::Face` paired with its owning `Arc<[u8]>` so GSUB/GPOS lookup tables
/// and coverage digests are parsed once per font instead of on every render.
pub(crate) struct CachedRbFace {
    // Field order is load-bearing: `face` and `var_face` borrow from `_bytes` and MUST drop first.
    face: rustybuzz::Face<'static>,
    /// Reusable mutable clone for variable-axis shaping so dragging sliders doesn't deep-clone
    /// GSUB/GPOS lookup tables on every tick. Paired with the active variation tags so resetting
    /// an axis back to default cleanly re-initializes from `face`.
    var_face: Mutex<Option<(Vec<rustybuzz::ttf_parser::Tag>, rustybuzz::Face<'static>)>>,
    _bytes: Arc<[u8]>,
}

impl CachedRbFace {
    fn parse(bytes: Arc<[u8]>, face_index: u32) -> Option<Self> {
        let ptr = bytes.as_ptr();
        let len = bytes.len();
        // SAFETY: `bytes` is an immutable heap allocation kept alive by `_bytes`, which is
        // declared after `face` and `var_face` so both are always dropped before `_bytes`
        // releases the memory. We never expose `'static`; callers only receive
        // `&rustybuzz::Face<'_>` bound to a closure or `&self`.
        let static_slice: &'static [u8] = unsafe { std::slice::from_raw_parts(ptr, len) };
        let face = rustybuzz::Face::from_slice(static_slice, face_index)?;
        Some(Self {
            face,
            var_face: Mutex::new(None),
            _bytes: bytes,
        })
    }

    pub(crate) fn with_variations<R>(
        &self,
        variations: &[rustybuzz::Variation],
        f: impl FnOnce(&rustybuzz::Face<'_>) -> R,
    ) -> R {
        if variations.is_empty() {
            return f(&self.face);
        }
        let mut guard = self.var_face.lock().unwrap_or_else(|e| e.into_inner());
        let needs_reset = match guard.as_ref() {
            Some((prev_tags, _)) => prev_tags
                .iter()
                .any(|tag| !variations.iter().any(|v| v.tag == *tag)),
            None => true,
        };
        if needs_reset {
            *guard = Some((Vec::new(), self.face.clone()));
        }
        let (tags, face) = guard.as_mut().expect("var_face initialized above");
        face.set_variations(variations);
        tags.clear();
        tags.extend(variations.iter().map(|v| v.tag));
        f(face)
    }
}

struct CachedFont {
    bytes: Arc<[u8]>,
    faces: Mutex<HashMap<u32, Arc<CachedRbFace>>>,
}

impl CachedFont {
    fn new(bytes: Vec<u8>) -> Self {
        Self {
            bytes: Arc::from(bytes),
            faces: Mutex::new(HashMap::new()),
        }
    }

    fn rb_face(&self, face_index: u32) -> Option<Arc<CachedRbFace>> {
        if let Some(hit) = self
            .faces
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&face_index)
        {
            return Some(Arc::clone(hit));
        }
        let parsed = Arc::new(CachedRbFace::parse(Arc::clone(&self.bytes), face_index)?);
        let mut map = self.faces.lock().unwrap_or_else(|e| e.into_inner());
        Some(Arc::clone(map.entry(face_index).or_insert(parsed)))
    }
}

/// Thread-safe, framework-agnostic font specimen renderer designed to run on
/// background worker threads (`spawn_blocking` / rayon / thread pool).
pub struct FontRenderer {
    specimens: Mutex<SpecimenCache>,
    fonts: Mutex<FontByteLru>,
}

struct FontByteLru {
    entries: HashMap<Arc<str>, (Arc<CachedFont>, u64)>,
    by_tick: BTreeMap<u64, Arc<str>>,
    tick: u64,
    total_bytes: usize,
    max_entries: usize,
    max_bytes: usize,
}

impl FontByteLru {
    fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            entries: HashMap::new(),
            by_tick: BTreeMap::new(),
            tick: 0,
            total_bytes: 0,
            max_entries,
            max_bytes,
        }
    }

    fn get(&mut self, key: &str) -> Option<Arc<CachedFont>> {
        let (stored_key, (font, old_tick)) = self.entries.get_key_value(key)?;
        let stored_key = Arc::clone(stored_key);
        let font = Arc::clone(font);
        let old_tick = *old_tick;

        self.by_tick.remove(&old_tick);
        self.tick = self.tick.wrapping_add(1);
        let new_tick = self.tick;
        if let Some(entry) = self.entries.get_mut(&stored_key) {
            entry.1 = new_tick;
        }
        self.by_tick.insert(new_tick, stored_key);
        Some(font)
    }

    fn insert(&mut self, key: String, font: Arc<CachedFont>) {
        let size = font.bytes.len();
        if let Some((old, old_tick)) = self.entries.remove(key.as_str()) {
            self.by_tick.remove(&old_tick);
            self.total_bytes = self.total_bytes.saturating_sub(old.bytes.len());
        }
        if self.max_entries == 0 || size > self.max_bytes {
            return;
        }
        while self.entries.len() >= self.max_entries
            || self.total_bytes.saturating_add(size) > self.max_bytes
        {
            let Some((_, victim)) = self.by_tick.pop_first() else {
                break;
            };
            if let Some((removed, _)) = self.entries.remove(&victim) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.bytes.len());
            }
        }
        let arc_key: Arc<str> = Arc::from(key);
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        self.total_bytes = self.total_bytes.saturating_add(size);
        self.entries.insert(Arc::clone(&arc_key), (font, tick));
        self.by_tick.insert(tick, arc_key);
    }

    fn remove(&mut self, key: &str) {
        if let Some((removed, tick)) = self.entries.remove(key) {
            self.by_tick.remove(&tick);
            self.total_bytes = self.total_bytes.saturating_sub(removed.bytes.len());
        }
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.by_tick.clear();
        self.total_bytes = 0;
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
            fonts: Mutex::new(FontByteLru::new(
                DEFAULT_MAX_CACHED_FONTS,
                DEFAULT_MAX_CACHED_FONT_BYTES,
            )),
        }
    }

    pub fn with_specimen_cache_bytes(max_bytes: usize) -> Self {
        Self {
            specimens: Mutex::new(SpecimenCache::new(max_bytes)),
            fonts: Mutex::new(FontByteLru::new(
                DEFAULT_MAX_CACHED_FONTS,
                DEFAULT_MAX_CACHED_FONT_BYTES,
            )),
        }
    }

    /// Renders a specimen from a font file path, caching font bytes, parsed layout tables, and
    /// the RGBA output.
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

        let cached_font = self.load_or_get_font(&req.font_key, path)?;
        let cached_face = cached_font.rb_face(req.face_index);
        let rendered = Arc::new(render_specimen_with_face(
            &cached_font.bytes,
            cached_face.as_deref(),
            req,
        )?);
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
        let font = self.load_or_get_font(font_key, path)?;
        inspect_font_bytes(&font.bytes, face_index)
    }

    /// Checks which unique non-whitespace characters in `text` are supported by the font at `path`.
    pub fn check_coverage_from_path(
        &self,
        font_key: &str,
        path: &Path,
        face_index: u32,
        text: &str,
    ) -> Result<TextCoverage> {
        let font = self.load_or_get_font(font_key, path)?;
        check_text_coverage(&font.bytes, face_index, text)
    }

    /// Evicts cached raw bytes, parsed layout tables, and rendered RGBA specimens for a font
    /// (e.g. when the file is modified or removed).
    pub fn evict_font(&self, font_key: &str) {
        self.specimens
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove_font(font_key);
        self.fonts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(font_key);
    }

    /// Clears both the specimen RGBA LRU cache and cached font bytes.
    pub fn clear_cache(&self) {
        self.specimens
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.fonts.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    fn load_or_get_font(&self, font_key: &str, path: &Path) -> Result<Arc<CachedFont>> {
        if let Some(cached) = self
            .fonts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(font_key)
        {
            return Ok(cached);
        }

        let meta = fs::metadata(path).map_err(|e| RenderError::io(path, e))?;
        if meta.len() > MAX_FONT_FILE_BYTES {
            return Err(RenderError::InvalidFont(format!(
                "font file exceeds {} MiB limit",
                MAX_FONT_FILE_BYTES / (1024 * 1024)
            )));
        }
        let bytes = fs::read(path).map_err(|e| RenderError::io(path, e))?;
        let font = Arc::new(CachedFont::new(bytes));
        self.fonts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(font_key.to_string(), Arc::clone(&font));
        Ok(font)
    }
}

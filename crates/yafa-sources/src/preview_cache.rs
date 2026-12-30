use std::collections::HashMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError, Weak};
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};
use tokio::sync::Mutex as AsyncMutex;

use crate::archive::plainest_font_in_zip;
use crate::error::{Result, SourceError};
use crate::http::{HttpClient, HttpRequestHeaders};
use crate::install::{
    fetch_gf_download_list, is_gf_download_list, to_desktop_font, woff2_alternative,
};
use crate::model::MergedCatalogFamily;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Serializes cache eviction/clear operations and tracks approximate cached bytes per directory
/// so normal `put()` calls under the byte budget avoid O(N) `read_dir` + `stat` scans.
static CACHE_SIZES: LazyLock<Mutex<HashMap<PathBuf, u64>>> = LazyLock::new(Mutex::default);

/// Previews being fetched right now, so that one shown in two places is downloaded once.
static IN_FLIGHT: LazyLock<Mutex<HashMap<PathBuf, Weak<AsyncMutex<()>>>>> =
    LazyLock::new(Mutex::default);

/// Ending of a Google Fonts download list address that stands for the variable font.
pub(crate) const VARIABLE_FRAGMENT: &str = "#variable";
/// Same for the italic variable font.
pub(crate) const VARIABLE_ITALIC_FRAGMENT: &str = "#variable-italic";

/// Summary of files currently stored in [`PreviewCache`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheStats {
    pub file_count: usize,
    pub total_bytes: u64,
}

/// Bounded disk LRU cache for lazily fetched online font preview subsets.
#[derive(Debug, Clone)]
pub struct PreviewCache {
    dir: PathBuf,
    max_bytes: u64,
    touch_interval: Duration,
}

impl PreviewCache {
    pub fn new(dir: PathBuf, max_bytes: u64) -> Self {
        Self {
            dir,
            max_bytes,
            touch_interval: Duration::ZERO,
        }
    }

    pub fn from_mb(dir: PathBuf, max_mb: u64) -> Self {
        Self {
            dir,
            max_bytes: max_mb.saturating_mul(1024 * 1024),
            touch_interval: Duration::from_secs(300),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Returns the cached file path for `key` if present, updating its modification time for LRU
    /// once its age exceeds `touch_interval`.
    pub fn get(&self, key: &str) -> Option<PathBuf> {
        let path = self.entry_path(key);
        let meta = fs::metadata(&path).ok()?;
        if !meta.is_file() {
            return None;
        }
        let should_touch = self.touch_interval.is_zero()
            || meta
                .modified()
                .ok()
                .and_then(|modified| SystemTime::now().duration_since(modified).ok())
                .is_none_or(|age| age >= self.touch_interval);
        if should_touch && let Ok(file) = File::options().write(true).open(&path) {
            let _ = file.set_modified(SystemTime::now());
        }
        Some(path)
    }

    /// Removes a cached entry (e.g. if a cached preview file turns out to be corrupted).
    pub fn remove(&self, key: &str) {
        let path = self.entry_path(key);
        let mut sizes = CACHE_SIZES.lock().unwrap_or_else(PoisonError::into_inner);
        let old_len = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if fs::remove_file(path).is_ok()
            && let Some(total) = sizes.get_mut(&self.dir)
        {
            *total = total.saturating_sub(old_len);
        }
    }

    /// Stores `bytes` under `key` atomically (temp write + rename) and evicts oldest
    /// entries until total cache size `<= max_bytes`.
    pub fn put(&self, key: &str, bytes: &[u8]) -> Result<PathBuf> {
        fs::create_dir_all(&self.dir).map_err(|e| SourceError::io(&self.dir, e))?;
        let path = self.entry_path(key);
        let prev_len = fs::metadata(&path)
            .ok()
            .filter(|m| m.is_file())
            .map(|m| m.len())
            .unwrap_or(0);
        let nonce = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp_path = self.dir.join(format!(
            ".{}.{}.{nonce}.tmp",
            std::process::id(),
            hash_key_hex(key)
        ));
        if let Err(err) = fs::write(&tmp_path, bytes) {
            let _ = fs::remove_file(&tmp_path);
            return Err(SourceError::io(&tmp_path, err));
        }
        if let Err(first_err) = fs::rename(&tmp_path, &path) {
            // On Windows, `rename` fails if `path` exists and isn't replaced atomically.
            let _ = fs::remove_file(&path);
            if let Err(second_err) = fs::rename(&tmp_path, &path) {
                let _ = fs::remove_file(&tmp_path);
                return Err(SourceError::io(&path, second_err));
            }
            let _ = first_err;
        }
        self.record_put_and_evict(&path, prev_len, bytes.len() as u64)?;
        Ok(path)
    }

    /// Returns the cached preview font for `url`, downloading it first if necessary.
    ///
    /// `url` may be the font itself, a Google Fonts stylesheet naming it, or a Google Fonts
    /// download list with a `#variable` or `#variable-italic` ending. It can also be a `.zip` of
    /// the whole family, but nobody should have to wait for that without asking for it.
    pub async fn get_or_fetch_preview(&self, url: &str, http: &dyn HttpClient) -> Result<PathBuf> {
        let key = Self::key(url);
        let cache = self.clone();
        let key_lookup = key.clone();
        if let Some(hit) = tokio::task::spawn_blocking(move || cache.get(&key_lookup))
            .await
            .ok()
            .flatten()
        {
            return Ok(hit);
        }

        let lock = self.fetch_lock(&key);
        let _guard = lock.lock().await;
        // Another caller may have finished the same download in the meantime.
        let cache = self.clone();
        let key_lookup = key.clone();
        if let Some(hit) = tokio::task::spawn_blocking(move || cache.get(&key_lookup))
            .await
            .ok()
            .flatten()
        {
            return Ok(hit);
        }
        let bytes = fetch_preview_font(url, http).await?;
        let cache = self.clone();
        tokio::task::spawn_blocking(move || cache.put(&key, &bytes))
            .await
            .map_err(|e| SourceError::Parse(format!("preview cache write task failed: {e}")))?
    }

    /// Makes use of the packages that were downloaded for a preview, see
    /// [`FontSourceOffer::package_url`].
    pub fn add_known_previews(&self, families: &mut [MergedCatalogFamily]) {
        for family in families {
            for offer in family.offers_mut() {
                if let Some(url) = offer.package_url()
                    && self.entry_path(&Self::key(url)).is_file()
                {
                    offer.preview_font_url = Some(url.to_string());
                }
            }
        }
    }

    /// Forgets the preview font for `url`, e.g. because it turned out to be damaged.
    pub fn forget_preview(&self, url: &str) {
        self.remove(&Self::key(url));
    }

    fn key(url: &str) -> String {
        format!("v4:{url}")
    }

    fn fetch_lock(&self, key: &str) -> Arc<AsyncMutex<()>> {
        let mut locks = IN_FLIGHT.lock().unwrap_or_else(PoisonError::into_inner);
        locks.retain(|_, lock| lock.strong_count() > 0);
        let path = self.entry_path(key);
        if let Some(lock) = locks.get(&path).and_then(Weak::upgrade) {
            return lock;
        }
        let lock = Arc::new(AsyncMutex::new(()));
        locks.insert(path, Arc::downgrade(&lock));
        lock
    }

    /// Returns the number of cached files and their combined byte size.
    pub fn stats(&self) -> CacheStats {
        let Ok(read_dir) = fs::read_dir(&self.dir) else {
            return CacheStats::default();
        };
        let mut stats = CacheStats::default();
        for entry in read_dir.flatten() {
            let path = entry.path();
            if is_temp_file(&path) {
                continue;
            }
            if let Ok(meta) = entry.metadata()
                && meta.is_file()
            {
                stats.file_count += 1;
                stats.total_bytes = stats.total_bytes.saturating_add(meta.len());
            }
        }
        stats
    }

    /// Removes all cached files in `self.dir` without deleting the directory itself,
    /// returning the count and total bytes removed.
    pub fn clear(&self) -> Result<CacheStats> {
        let mut sizes = CACHE_SIZES.lock().unwrap_or_else(PoisonError::into_inner);
        let read_dir = match fs::read_dir(&self.dir) {
            Ok(rd) => rd,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                sizes.remove(&self.dir);
                return Ok(CacheStats::default());
            }
            Err(err) => return Err(SourceError::io(&self.dir, err)),
        };

        let mut removed = CacheStats::default();
        for entry in read_dir {
            let entry = entry.map_err(|e| SourceError::io(&self.dir, e))?;
            let path = entry.path();
            if is_temp_file(&path) {
                continue;
            }
            let meta = match entry.metadata() {
                Ok(meta) if meta.is_file() => meta,
                _ => continue,
            };
            let len = meta.len();
            if fs::remove_file(&path).is_ok() {
                removed.file_count += 1;
                removed.total_bytes = removed.total_bytes.saturating_add(len);
            }
        }
        sizes.insert(self.dir.clone(), 0);
        Ok(removed)
    }

    /// Computes total bytes currently stored in the preview cache directory.
    pub fn total_bytes(&self) -> u64 {
        self.stats().total_bytes
    }

    fn entry_path(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{}.font", hash_key_hex(key)))
    }

    fn record_put_and_evict(
        &self,
        protected_path: &Path,
        prev_len: u64,
        new_len: u64,
    ) -> Result<()> {
        let mut sizes = CACHE_SIZES.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(approx) = sizes.get_mut(&self.dir) {
            *approx = approx.saturating_sub(prev_len).saturating_add(new_len);
            if *approx <= self.max_bytes {
                return Ok(());
            }
        }

        let mut entries = Vec::new();
        let mut total = 0u64;

        for entry in fs::read_dir(&self.dir).map_err(|e| SourceError::io(&self.dir, e))? {
            let entry = entry.map_err(|e| SourceError::io(&self.dir, e))?;
            let path = entry.path();
            if is_temp_file(&path) {
                continue;
            }
            let meta = match entry.metadata() {
                Ok(meta) if meta.is_file() => meta,
                Ok(_) => continue,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                Err(err) => return Err(SourceError::io(&path, err)),
            };
            let len = meta.len();
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            total = total.saturating_add(len);
            entries.push((path, len, modified));
        }

        // If a single entry exceeds the whole budget, avoid wiping out every other cached font.
        if total > self.max_bytes && new_len <= self.max_bytes {
            entries.sort_by_key(|(_, _, modified)| *modified);
            for (path, len, _) in entries {
                if total <= self.max_bytes {
                    break;
                }
                if path == protected_path {
                    continue;
                }
                if fs::remove_file(&path).is_ok() {
                    total = total.saturating_sub(len);
                }
            }
        }

        sizes.insert(self.dir.clone(), total);
        Ok(())
    }
}

fn is_temp_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("tmp"))
}

async fn fetch_preview_font(url: &str, http: &dyn HttpClient) -> Result<Vec<u8>> {
    if is_gf_download_list(url) {
        let list_url = url.split('#').next().unwrap_or(url);
        let list = fetch_gf_download_list(list_url, http).await?;
        let font_url = list
            .variable_font_url(url.ends_with(VARIABLE_ITALIC_FRAGMENT))
            .ok_or_else(|| SourceError::Parse("no variable font available".into()))?;
        return fetch_font(font_url, http).await;
    }

    let body = match fetch(url, http).await {
        Err(err) => match woff2_alternative(url, &err) {
            Some(woff2) => fetch(&woff2, http).await?,
            None => return Err(err),
        },
        Ok(body) => body,
    };
    match extract_css_font_url(&body, url) {
        Some(font_url) => fetch_font(&font_url, http).await,
        None => unpack_font(body).await,
    }
}

async fn fetch_font(url: &str, http: &dyn HttpClient) -> Result<Vec<u8>> {
    unpack_font(fetch(url, http).await?).await
}

async fn unpack_font(bytes: Vec<u8>) -> Result<Vec<u8>> {
    let is_zip = bytes.starts_with(b"PK");
    if is_zip || bytes.starts_with(b"wOF2") {
        let unpack = move || {
            to_desktop_font(if is_zip {
                plainest_font_in_zip(&bytes)?
            } else {
                bytes
            })
        };
        tokio::task::spawn_blocking(unpack)
            .await
            .map_err(|e| SourceError::Parse(format!("unpacking the preview failed: {e}")))?
    } else {
        to_desktop_font(bytes)
    }
}

async fn fetch(url: &str, http: &dyn HttpClient) -> Result<Vec<u8>> {
    let resp = http.get(url, &HttpRequestHeaders::default()).await?;
    Ok(resp.require_ok(url)?.body)
}

/// Address of the font that suits a preview best in the stylesheet from `css_url`: one with Latin
/// letters, and rather a regular than a bold or italic one.
fn extract_css_font_url(body: &[u8], css_url: &str) -> Option<String> {
    let text = std::str::from_utf8(body).ok()?;
    let mut best: Option<((u8, bool), String)> = None;
    let mut cursor = 0usize;

    while let Some(rel_face) = text[cursor..].find("@font-face") {
        let face_pos = cursor + rel_face;
        let prefix = &text[cursor..face_pos];
        let comment = extract_last_css_comment(prefix);

        let after_face = face_pos + "@font-face".len();
        let Some(rel_open) = text[after_face..].find('{') else {
            break;
        };
        let block_start = after_face + rel_open + 1;
        let Some(rel_close) = text[block_start..].find('}') else {
            break;
        };
        let block = &text[block_start..block_start + rel_close];
        cursor = block_start + rel_close + 1;

        let Some(url) = extract_url_from_css_block(block, css_url) else {
            continue;
        };
        let lower_block = block.to_ascii_lowercase();
        let has_unicode_range = lower_block.contains("unicode-range");
        let covers_basic_latin =
            has_unicode_range && unicode_range_covers_basic_latin(&lower_block);

        let score = if comment
            .as_deref()
            .is_some_and(|c| c.eq_ignore_ascii_case("latin"))
        {
            3
        } else if covers_basic_latin {
            2
        } else if !has_unicode_range && comment.is_none() {
            1
        } else {
            0
        };
        let score = (score, is_regular_face(&lower_block));

        if best
            .as_ref()
            .is_none_or(|(best_score, _)| score > *best_score)
        {
            best = Some((score, url));
            if score == (3, true) {
                break;
            }
        }
    }

    best.map(|(_, url)| url)
}

fn extract_last_css_comment(prefix: &str) -> Option<String> {
    let end = prefix.rfind("*/")?;
    let start = prefix[..end].rfind("/*")?;
    let content = prefix[start + 2..end].trim();
    (!content.is_empty()).then(|| content.to_string())
}

/// Whether a lowercase `@font-face` block is for upright text of normal weight.
fn is_regular_face(lower_block: &str) -> bool {
    let value_of = |property: &str| {
        lower_block.split(';').find_map(|declaration| {
            let (name, value) = declaration.split_once(':')?;
            (name.trim() == property).then(|| value.trim())
        })
    };
    matches!(value_of("font-style"), None | Some("normal"))
        && matches!(value_of("font-weight"), None | Some("normal" | "400"))
}

fn extract_url_from_css_block(block: &str, css_url: &str) -> Option<String> {
    let mut rest = block;
    while let Some(pos) = rest.find("url(") {
        rest = &rest[pos + 4..];
        let end = rest.find(')')?;
        let raw = rest[..end].trim().trim_matches('"').trim_matches('\'');
        if raw.starts_with("http://") || raw.starts_with("https://") {
            return Some(raw.to_string());
        }
        // Relative to the site.
        if raw.starts_with('/') && !raw.starts_with("//") {
            let after_scheme = css_url.find("://")? + 3;
            let site_end = css_url[after_scheme..].find('/')? + after_scheme;
            return Some(format!("{}{raw}", &css_url[..site_end]));
        }
        rest = &rest[end + 1..];
    }
    None
}

fn unicode_range_covers_basic_latin(lower_block: &str) -> bool {
    let Some(pos) = lower_block.find("unicode-range") else {
        return false;
    };
    let rest = &lower_block[pos..];
    let range_text = rest.split(';').next().unwrap_or(rest);
    range_text.contains("u+0000")
        || range_text.contains("u+0020")
        || range_text.contains("u+0041")
        || range_text.contains("u+0-")
}

/// 128-bit truncated SHA-256 hex digest (32 chars) for collision-resistant cache filenames.
fn hash_key_hex(key: &str) -> String {
    use std::fmt::Write;
    let digest = Sha256::digest(key.as_bytes());
    let mut out = String::with_capacity(32);
    for byte in &digest[..16] {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

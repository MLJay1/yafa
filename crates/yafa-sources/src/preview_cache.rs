use std::collections::HashMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError, Weak};
use std::time::SystemTime;

use tokio::sync::Mutex as AsyncMutex;

use crate::error::{Result, SourceError};
use crate::http::{HttpClient, HttpRequestHeaders};
use crate::install::{
    fetch_gf_download_list, is_gf_download_list, to_desktop_font, woff2_alternative,
};

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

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
}

impl PreviewCache {
    pub fn new(dir: PathBuf, max_bytes: u64) -> Self {
        Self { dir, max_bytes }
    }

    pub fn from_mb(dir: PathBuf, max_mb: u64) -> Self {
        Self::new(dir, max_mb.saturating_mul(1024 * 1024))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Returns the cached file path for `key` if present, updating its modification time for LRU.
    pub fn get(&self, key: &str) -> Option<PathBuf> {
        let path = self.entry_path(key);
        if !path.is_file() {
            return None;
        }
        if let Ok(file) = File::options().write(true).open(&path) {
            let _ = file.set_modified(SystemTime::now());
        }
        Some(path)
    }

    /// Removes a cached entry (e.g. if a cached preview file turns out to be corrupted).
    pub fn remove(&self, key: &str) {
        let path = self.entry_path(key);
        let _ = fs::remove_file(path);
    }

    /// Stores `bytes` under `key` atomically (temp write + rename) and evicts oldest
    /// entries until total cache size `<= max_bytes`.
    pub fn put(&self, key: &str, bytes: &[u8]) -> Result<PathBuf> {
        fs::create_dir_all(&self.dir).map_err(|e| SourceError::io(&self.dir, e))?;
        let path = self.entry_path(key);
        let nonce = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp_path = self.dir.join(format!(
            ".{}.{}.{nonce}.tmp",
            std::process::id(),
            fnv1a_64(key.as_bytes())
        ));
        fs::write(&tmp_path, bytes).map_err(|e| SourceError::io(&tmp_path, e))?;
        if fs::rename(&tmp_path, &path).is_err() {
            // Fallback on Windows if another reader momentarily has `path` open.
            let _ = fs::remove_file(&tmp_path);
            if !path.is_file() {
                fs::write(&path, bytes).map_err(|e| SourceError::io(&path, e))?;
            }
        }
        self.evict_over_limit(&path)?;
        Ok(path)
    }

    /// Returns the cached preview font for `url`, downloading it first if necessary.
    ///
    /// `url` may be the font itself, a Google Fonts stylesheet naming it, or a Google Fonts
    /// download list with a `#variable` or `#variable-italic` ending.
    pub async fn get_or_fetch_preview(&self, url: &str, http: &dyn HttpClient) -> Result<PathBuf> {
        let key = Self::key(url);
        if let Some(hit) = self.get(&key) {
            return Ok(hit);
        }

        let lock = self.fetch_lock(&key);
        let _guard = lock.lock().await;
        // Another caller may have finished the same download in the meantime.
        if let Some(hit) = self.get(&key) {
            return Ok(hit);
        }
        let bytes = fetch_preview_font(url, http).await?;
        self.put(&key, &bytes)
    }

    /// Forgets the preview font for `url`, e.g. because it turned out to be damaged.
    pub fn forget_preview(&self, url: &str) {
        self.remove(&Self::key(url));
    }

    fn key(url: &str) -> String {
        format!("v3:{url}")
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
        for meta in read_dir
            .flatten()
            .filter_map(|e| e.metadata().ok())
            .filter(|m| m.is_file())
        {
            stats.file_count += 1;
            stats.total_bytes = stats.total_bytes.saturating_add(meta.len());
        }
        stats
    }

    /// Removes all cached files in `self.dir` without deleting the directory itself,
    /// returning the count and total bytes removed.
    pub fn clear(&self) -> Result<CacheStats> {
        let read_dir = match fs::read_dir(&self.dir) {
            Ok(rd) => rd,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(CacheStats::default());
            }
            Err(err) => return Err(SourceError::io(&self.dir, err)),
        };

        let mut removed = CacheStats::default();
        for entry in read_dir {
            let entry = entry.map_err(|e| SourceError::io(&self.dir, e))?;
            let path = entry.path();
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
        Ok(removed)
    }

    /// Computes total bytes currently stored in the preview cache directory.
    pub fn total_bytes(&self) -> u64 {
        self.stats().total_bytes
    }

    fn entry_path(&self, key: &str) -> PathBuf {
        let hash = fnv1a_64(key.as_bytes());
        self.dir.join(format!("{hash:016x}.font"))
    }

    fn evict_over_limit(&self, protected_path: &Path) -> Result<()> {
        let mut entries = Vec::new();
        let mut total = 0u64;

        for entry in fs::read_dir(&self.dir).map_err(|e| SourceError::io(&self.dir, e))? {
            let entry = entry.map_err(|e| SourceError::io(&self.dir, e))?;
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let meta = entry.metadata().map_err(|e| SourceError::io(&path, e))?;
            let len = meta.len();
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            total = total.saturating_add(len);
            entries.push((path, len, modified));
        }

        if total <= self.max_bytes {
            return Ok(());
        }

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

        Ok(())
    }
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
    match extract_css_font_url(&body) {
        Some(font_url) => fetch_font(&font_url, http).await,
        None => to_desktop_font(body),
    }
}

async fn fetch_font(url: &str, http: &dyn HttpClient) -> Result<Vec<u8>> {
    to_desktop_font(fetch(url, http).await?)
}

async fn fetch(url: &str, http: &dyn HttpClient) -> Result<Vec<u8>> {
    let resp = http.get(url, &HttpRequestHeaders::default()).await?;
    Ok(resp.require_ok(url)?.body)
}

fn extract_css_font_url(body: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(body).ok()?;
    if !text.contains("@font-face") {
        return None;
    }
    let start = text.find("url(")? + 4;
    let rest = &text[start..];
    let end = rest.find(')')?;
    let raw = rest[..end].trim().trim_matches('"').trim_matches('\'');
    if raw.starts_with("http://") || raw.starts_with("https://") {
        Some(raw.to_string())
    } else {
        None
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

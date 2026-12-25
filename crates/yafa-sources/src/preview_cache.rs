use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

use crate::error::{Result, SourceError};
use crate::http::{HttpClient, HttpRequestHeaders};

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

    /// Returns a cached preview subset path, or fetches and stores it from `url` on miss.
    pub async fn get_or_fetch(
        &self,
        key: &str,
        url: &str,
        http: &dyn HttpClient,
    ) -> Result<PathBuf> {
        if let Some(hit) = self.get(key) {
            return Ok(hit);
        }

        let resp = http.get(url, &HttpRequestHeaders::default()).await?;
        if resp.status != 200 {
            return Err(SourceError::Http(format!(
                "preview fetch from '{url}' returned HTTP {}",
                resp.status
            )));
        }

        self.put(key, &resp.body)
    }

    /// Fetches a lazy online font preview binary (full Latin TTF for Google Fonts CSS2
    /// endpoints via `@font-face` `url(...)` extraction, avoiding single-string subsets
    /// that break when the user changes sample text).
    pub async fn get_or_fetch_preview(
        &self,
        key: &str,
        url: &str,
        _sample_text: Option<&str>,
        http: &dyn HttpClient,
    ) -> Result<PathBuf> {
        if let Some(hit) = self.get(key) {
            return Ok(hit);
        }

        let resp = http.get(url, &HttpRequestHeaders::default()).await?;
        if resp.status != 200 {
            return Err(SourceError::Http(format!(
                "preview fetch from '{url}' returned HTTP {}",
                resp.status
            )));
        }

        if let Some(font_url) = extract_css_font_url(&resp.body) {
            let font_resp = http.get(&font_url, &HttpRequestHeaders::default()).await?;
            if font_resp.status != 200 {
                return Err(SourceError::Http(format!(
                    "preview font binary from '{font_url}' returned HTTP {}",
                    font_resp.status
                )));
            }
            if !looks_like_desktop_font(&font_resp.body) {
                return Err(SourceError::Parse(format!(
                    "preview response from '{font_url}' is not a valid TTF/OTF binary"
                )));
            }
            return self.put(key, &font_resp.body);
        }

        if !looks_like_desktop_font(&resp.body) {
            return Err(SourceError::Parse(format!(
                "preview response from '{url}' is not a valid TTF/OTF binary"
            )));
        }

        self.put(key, &resp.body)
    }

    /// Computes total bytes currently stored in the preview cache directory.
    pub fn total_bytes(&self) -> u64 {
        let Ok(read_dir) = fs::read_dir(&self.dir) else {
            return 0;
        };
        read_dir
            .flatten()
            .filter_map(|e| e.metadata().ok())
            .filter(|m| m.is_file())
            .map(|m| m.len())
            .sum()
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

fn looks_like_desktop_font(bytes: &[u8]) -> bool {
    bytes.len() >= 12
        && (bytes.starts_with(&[0x00, 0x01, 0x00, 0x00])
            || bytes.starts_with(b"OTTO")
            || bytes.starts_with(b"true")
            || bytes.starts_with(b"ttcf"))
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

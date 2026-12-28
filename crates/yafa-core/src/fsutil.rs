//! Small filesystem helpers shared by state persistence and font ingestion.

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::{Result, YafaError};

static ATOMIC_WRITE_NONCE: AtomicU64 = AtomicU64::new(0);

/// Writes `bytes` to a temporary sibling, flushes it to disk, then renames it over `path`,
/// so an interrupted write never leaves a truncated file behind.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| YafaError::io(parent, e))?;

    let filename = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let nonce = ATOMIC_WRITE_NONCE.fetch_add(1, Ordering::Relaxed);
    let tmp_path = parent.join(format!(".{filename}.tmp-{}-{nonce}", std::process::id()));

    let written = File::create(&tmp_path)
        .and_then(|mut file| file.write_all(bytes).and_then(|()| file.sync_all()))
        .map_err(|e| YafaError::io(&tmp_path, e))
        .and_then(|()| fs::rename(&tmp_path, path).map_err(|e| YafaError::io(path, e)));
    if written.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    written
}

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
    write_atomic_after(path, bytes, || Ok(()))
}

/// Like [`write_atomic`], but calls `make_way` once the new content is safely on the disk and
/// before it takes its place. If that fails, everything stays as it was.
pub(crate) fn write_atomic_after(
    path: &Path,
    bytes: &[u8],
    make_way: impl FnOnce() -> Result<()>,
) -> Result<()> {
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
        .and_then(|()| make_way())
        .and_then(|()| fs::rename(&tmp_path, path).map_err(|e| YafaError::io(path, e)));
    if written.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    written
}

/// Whether Windows takes it for a device instead of a file, with any extension.
pub fn is_windows_reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

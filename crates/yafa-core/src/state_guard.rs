//! Protects `yafa.toml` against being replaced by an empty state.
//!
//! `yafa.toml` usually lives in a synced folder, so "missing" and "unreadable" are normal,
//! temporary conditions. They must never be mistaken for "the user has no fonts".

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::YafaState;
use crate::error::{Result, YafaError};
use crate::ingest::sha256_hex;
use crate::paths::YafaPaths;

/// How many distinct versions of `yafa.toml` are kept per library.
const MAX_BACKUPS: usize = 20;

/// A condition under which yafa must not write state or change OS fonts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryProblem {
    /// The library folder is gone, e.g. an unplugged drive.
    FolderMissing { path: PathBuf },
    /// `yafa.toml` is gone although this library had one before.
    StateMissing { path: PathBuf },
    /// `yafa.toml` exists but cannot be read, e.g. a sync conflict.
    StateUnreadable { path: PathBuf, reason: String },
    /// `library/` has no family folders although fonts were indexed before.
    LibraryEmpty { path: PathBuf, indexed_files: usize },
}

/// A previous version of `yafa.toml` stored in the machine-local cache directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateBackup {
    pub path: PathBuf,
    pub saved_at_secs: i64,
    pub state: YafaState,
}

/// Loads the library state, treating only a genuinely new library as empty.
///
/// `previously_used` tells whether this machine has opened this library before.
pub fn open_library_state(
    paths: &YafaPaths,
    previously_used: bool,
) -> std::result::Result<YafaState, LibraryProblem> {
    let backup = latest_state_backup(paths);

    let folder_missing = || LibraryProblem::FolderMissing {
        path: paths.root.clone(),
    };
    if !paths.root.is_dir() && (previously_used || backup.is_some()) {
        return Err(folder_missing());
    }
    paths.ensure_dirs().map_err(|_| folder_missing())?;

    match YafaState::load(&paths.state_file) {
        Ok(state) => Ok(state),
        Err(err) if err.is_not_found() => {
            if backup.is_some_and(|b| b.state != YafaState::default()) {
                Err(LibraryProblem::StateMissing {
                    path: paths.state_file.clone(),
                })
            } else {
                Ok(YafaState::default())
            }
        }
        Err(err) => Err(LibraryProblem::StateUnreadable {
            path: paths.state_file.clone(),
            reason: err.to_string(),
        }),
    }
}

/// Stores `state` as a backup unless it equals the newest one.
pub fn record_state_backup(paths: &YafaPaths, state: &YafaState) -> Result<()> {
    if latest_state_backup(paths).is_some_and(|b| b.state == *state) {
        return Ok(());
    }

    let dir = backup_dir(paths);
    let mut millis = unix_millis();
    let mut path = backup_path(&dir, millis);
    while path.exists() {
        millis += 1;
        path = backup_path(&dir, millis);
    }
    state.save(&path)?;

    for (old, _) in list_backup_files(&dir).into_iter().skip(MAX_BACKUPS) {
        let _ = fs::remove_file(old);
    }
    Ok(())
}

/// Returns the newest backup that can still be parsed.
pub fn latest_state_backup(paths: &YafaPaths) -> Option<StateBackup> {
    list_backup_files(&backup_dir(paths))
        .into_iter()
        .find_map(|(path, millis)| {
            let state = YafaState::load(&path).ok()?;
            Some(StateBackup {
                path,
                saved_at_secs: millis / 1000,
                state,
            })
        })
}

/// Replaces `yafa.toml` with `state`. An existing file is renamed, never overwritten.
/// Returns where the previous file was moved to.
pub fn replace_library_state(paths: &YafaPaths, state: &YafaState) -> Result<Option<PathBuf>> {
    paths.ensure_dirs()?;
    let file = &paths.state_file;
    let moved_to = if file.exists() {
        let mut n = unix_millis() / 1000;
        let mut target = paths.root.join(format!("yafa.toml.replaced-{n}"));
        while target.exists() {
            n += 1;
            target = paths.root.join(format!("yafa.toml.replaced-{n}"));
        }
        fs::rename(file, &target).map_err(|e| YafaError::io(file, e))?;
        Some(target)
    } else {
        None
    };
    if let Err(err) = state.save(file) {
        if let Some(backup) = &moved_to {
            let _ = fs::rename(backup, file);
        }
        return Err(err);
    }
    Ok(moved_to)
}

/// Backups are kept per library root so switching libraries never mixes them up.
fn backup_dir(paths: &YafaPaths) -> PathBuf {
    let mut normalized = paths.root.to_string_lossy().replace('\\', "/");
    while normalized.ends_with('/') && normalized.len() > 1 {
        // Preserve Windows drive roots like `C:/`.
        if normalized.len() == 3 && normalized.as_bytes().get(1) == Some(&b':') {
            break;
        }
        normalized.pop();
    }
    #[cfg(windows)]
    normalized.make_ascii_lowercase();
    let key = sha256_hex(normalized.as_bytes());
    paths.cache_dir.join("state-backups").join(&key[..16])
}

fn backup_path(dir: &Path, millis: i64) -> PathBuf {
    dir.join(format!("yafa-{millis:015}.toml"))
}

/// Backup files with their timestamp, newest first.
fn list_backup_files(dir: &Path) -> Vec<(PathBuf, i64)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<(PathBuf, i64)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let name = path.file_name()?.to_str()?;
            let millis = name
                .strip_prefix("yafa-")?
                .strip_suffix(".toml")?
                .parse()
                .ok()?;
            Some((path, millis))
        })
        .collect();
    files.sort_by_key(|(_, millis)| std::cmp::Reverse(*millis));
    files
}

fn unix_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

//! Lightweight, handle-free debounced watcher for `YafaFonts/inbox/`, `library/`, and `yafa.toml`.
//!
//! Uses periodic shallow directory scans instead of holding OS directory handles so folders
//! stay freely movable and sync-friendly on Windows and Linux.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use yafa_core::{FontFormat, SKIPPED_DIR_NAME, YafaPaths};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct EntryStamp {
    name: String,
    is_dir: bool,
    size: u64,
    mtime_secs: i64,
    mtime_nanos: u32,
}

/// Snapshot of the watched locations used to detect external changes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WatchFingerprint {
    inbox: Vec<EntryStamp>,
    loose_library: Vec<EntryStamp>,
    family_dirs: Vec<String>,
    state_file: Option<(u64, i64, u32)>,
}

impl WatchFingerprint {
    /// Captures the current state of `inbox/`, top-level `library/`, and `yafa.toml`.
    /// Paths listed in `ignored_sources` (e.g. unresolved collisions) are excluded so
    /// the watcher does not re-trigger while waiting for user input.
    pub fn scan(paths: &YafaPaths, ignored_sources: &HashSet<PathBuf>) -> Self {
        let mut fp = Self::default();

        if let Ok(entries) = fs::read_dir(&paths.inbox) {
            for entry in entries.flatten() {
                let path = entry.path();
                if ignored_sources.contains(&path) {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                if name == SKIPPED_DIR_NAME || is_ignored_name(&name) {
                    continue;
                }
                if let Ok(meta) = entry.metadata() {
                    fp.inbox.push(stamp_of(name, &meta));
                }
            }
            fp.inbox.sort_by(|a, b| a.name.cmp(&b.name));
        }

        if let Ok(entries) = fs::read_dir(&paths.library) {
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().into_owned();
                if is_ignored_name(&name) {
                    continue;
                }
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                if meta.is_dir() {
                    fp.family_dirs.push(name);
                } else if meta.is_file() && !ignored_sources.contains(&path) {
                    let ext = path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|s| s.to_ascii_lowercase())
                        .unwrap_or_default();
                    if ext == "zip"
                        || FontFormat::is_supported_font_extension(&ext)
                        || FontFormat::is_webfont_extension(&ext)
                    {
                        fp.loose_library.push(stamp_of(name, &meta));
                    }
                }
            }
            fp.family_dirs.sort();
            fp.loose_library.sort_by(|a, b| a.name.cmp(&b.name));
        }

        if let Ok(meta) = fs::metadata(&paths.state_file) {
            let (secs, nanos) = mtime_parts(&meta);
            fp.state_file = Some((meta.len(), secs, nanos));
        }

        fp
    }

    pub fn has_inbox_items(&self) -> bool {
        !self.inbox.is_empty() || !self.loose_library.is_empty()
    }
}

/// Debounces consecutive [`WatchFingerprint`] snapshots so files that are still being copied
/// finish writing before a library reconcile starts.
#[derive(Debug, Default)]
pub struct DebouncedWatcher {
    baseline: Option<WatchFingerprint>,
    pending: Option<WatchFingerprint>,
}

impl DebouncedWatcher {
    /// Accepts what yafa itself changed. New files waiting to be imported still count as a
    /// change: they may have arrived just now.
    pub fn accept(&mut self, mut current: WatchFingerprint) {
        let known = self.baseline.take().unwrap_or_default();
        current.inbox.retain(|entry| known.inbox.contains(entry));
        current
            .loose_library
            .retain(|entry| known.loose_library.contains(entry));
        self.baseline = Some(current);
    }

    /// Feeds a fresh scan result. Returns `true` only once a change has remained stable
    /// across two consecutive polls (or immediately if the first scan is establishing a baseline,
    /// returns `false`).
    pub fn poll(&mut self, current: WatchFingerprint) -> bool {
        let Some(baseline) = &self.baseline else {
            self.baseline = Some(current);
            return false;
        };

        if current == *baseline {
            self.pending = None;
            return false;
        }

        if self.pending.as_ref() == Some(&current) {
            self.baseline = Some(current);
            self.pending = None;
            true
        } else {
            self.pending = Some(current);
            false
        }
    }
}

fn stamp_of(name: String, meta: &fs::Metadata) -> EntryStamp {
    let (mtime_secs, mtime_nanos) = mtime_parts(meta);
    EntryStamp {
        name,
        is_dir: meta.is_dir(),
        size: meta.len(),
        mtime_secs,
        mtime_nanos,
    }
}

fn mtime_parts(meta: &fs::Metadata) -> (i64, u32) {
    match meta.modified() {
        Ok(modified) => match modified.duration_since(UNIX_EPOCH) {
            Ok(d) => (d.as_secs() as i64, d.subsec_nanos()),
            Err(_) => (0, 0),
        },
        Err(_) => (0, 0),
    }
}

fn is_ignored_name(name: &str) -> bool {
    name.starts_with('.')
        || name == "__MACOSX"
        || [".ds_store", "thumbs.db", "desktop.ini"]
            .iter()
            .any(|junk| name.eq_ignore_ascii_case(junk))
}

/// Returns `true` when `path` is inside `paths.inbox` or directly inside `paths.library`.
pub fn is_managed_drop_source(path: &Path, paths: &YafaPaths) -> bool {
    path.starts_with(&paths.inbox)
        || path
            .parent()
            .is_some_and(|parent| parent == paths.library.as_path())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debouncer_waits_for_changes_to_stabilize_before_firing() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = YafaPaths::from_roots(tmp.path().join("YafaFonts"), tmp.path().join("cache"));
        paths.ensure_dirs().unwrap();
        let ignored = HashSet::new();

        let mut watcher = DebouncedWatcher::default();
        // Initial scan establishes baseline without firing.
        assert!(!watcher.poll(WatchFingerprint::scan(&paths, &ignored)));
        assert!(!watcher.poll(WatchFingerprint::scan(&paths, &ignored)));

        // File appears in inbox (still being written: grows on second tick).
        let dropped = paths.inbox.join("NewFont.ttf");
        fs::write(&dropped, b"part1").unwrap();
        assert!(!watcher.poll(WatchFingerprint::scan(&paths, &ignored)));

        fs::write(&dropped, b"part1-part2").unwrap();
        assert!(!watcher.poll(WatchFingerprint::scan(&paths, &ignored)));

        // Next tick sees identical size + mtime -> fires once!
        assert!(watcher.poll(WatchFingerprint::scan(&paths, &ignored)));
        // Steady state does not fire again.
        assert!(!watcher.poll(WatchFingerprint::scan(&paths, &ignored)));
    }

    #[test]
    fn files_that_arrive_while_yafa_saves_are_not_missed() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = YafaPaths::from_roots(tmp.path().join("YafaFonts"), tmp.path().join("cache"));
        paths.ensure_dirs().unwrap();
        let scan = || WatchFingerprint::scan(&paths, &HashSet::new());
        let mut watcher = DebouncedWatcher::default();
        assert!(!watcher.poll(scan()));

        // yafa saves its state and adds a family while the user copies a file to the inbox.
        fs::write(&paths.state_file, b"version = 1").unwrap();
        fs::create_dir_all(paths.family_dir("inter")).unwrap();
        watcher.accept(scan());
        assert!(!watcher.poll(scan()) && !watcher.poll(scan()));

        fs::write(paths.inbox.join("New.ttf"), b"font").unwrap();
        watcher.accept(scan());
        assert!(!watcher.poll(scan()));
        assert!(watcher.poll(scan()));

        // A file that stays there, for example because it is locked, is not reported forever.
        watcher.accept(scan());
        assert!(!watcher.poll(scan()) && !watcher.poll(scan()));
    }

    #[test]
    fn ignored_collision_sources_and_skipped_dir_do_not_trigger() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = YafaPaths::from_roots(tmp.path().join("YafaFonts"), tmp.path().join("cache"));
        paths.ensure_dirs().unwrap();

        let skipped_dir = paths.inbox.join(SKIPPED_DIR_NAME);
        fs::create_dir_all(&skipped_dir).unwrap();
        fs::write(skipped_dir.join("notes.pdf"), b"pdf").unwrap();

        let colliding = paths.inbox.join("Inter-Regular.ttf");
        fs::write(&colliding, b"font-v2").unwrap();
        let ignored = HashSet::from([colliding]);

        let fp = WatchFingerprint::scan(&paths, &ignored);
        assert!(!fp.has_inbox_items());
    }
}

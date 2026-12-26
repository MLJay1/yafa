//! Loads the library from disk into a [`LibrarySnapshot`] and recovers it when `yafa.toml`
//! or the folder is unavailable. Takes the OS layer as a parameter so it can be tested.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use yafa_core::{
    CacheDb, FontStyle, IndexedFontFile, LibraryIssue, LibraryProblem, ReconcileOptions,
    ReconcileReport, YafaPaths, YafaState, latest_state_backup, open_library_state,
    reconcile_library, record_state_backup, replace_library_state,
};
use yafa_os::{OsFontManager, sync_active_fonts};

use crate::edits::StateEdit;
use crate::state::LibrarySnapshot;

#[derive(Debug, Clone, Copy, Default)]
pub struct LoadOptions {
    /// This machine has opened this library before, so a missing folder is not a new library.
    pub previously_used: bool,
    /// The user confirmed that the library is meant to be empty.
    pub allow_empty_library: bool,
}

impl LoadOptions {
    /// For a library that is already open.
    pub fn again() -> Self {
        Self {
            previously_used: true,
            allow_empty_library: false,
        }
    }
}

/// What the user chose when the library could not be opened normally.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recovery {
    RestoreBackup,
    StartFresh,
    AcceptEmptyLibrary,
}

/// Reads the library as it was indexed last time, without checking the folder for changes.
/// Returns `None` if there is nothing to show yet or something is wrong.
pub fn read_library(paths: YafaPaths) -> Option<LibrarySnapshot> {
    let mut snap = LibrarySnapshot::empty(paths);
    snap.state = open_library_state(&snap.paths, true).ok()?;
    let db = CacheDb::open(&snap.paths.cache_db).ok()?;
    read_index(&mut snap, &db);
    (!snap.local_families.is_empty()).then_some(snap)
}

/// Repeats `edits` on the current `yafa.toml` and saves it. Returns the new state.
/// Edits up to `saved_revision` are in the file already.
pub fn save_edits(
    paths: &YafaPaths,
    edits: &[StateEdit],
    saved_revision: u64,
) -> Result<YafaState, String> {
    let unsaved = edits.iter().filter(|edit| edit.revision > saved_revision);
    let mut state = match (open_library_state(paths, true), edits.last()) {
        (Ok(state), _) => state,
        // Someone removed the file while yafa was running. The app still knows all of it.
        (Err(LibraryProblem::StateMissing { .. }), Some(edit)) => YafaState::clone(&edit.after),
        (Err(problem), _) => {
            return Err(format!("Not saved: {}.", describe_problem(&problem).0));
        }
    };
    let mut has_changes = false;
    for edit in unsaved {
        state.apply_edit(&edit.before, &edit.after);
        has_changes = true;
    }
    if has_changes {
        state
            .save(&paths.state_file)
            .map_err(|err| format!("Your changes could not be saved: {err}"))?;
    }
    Ok(state)
}

/// Reconciles and loads the library.
///
/// If the library or its state is unavailable, the snapshot carries a `problem` and neither
/// `yafa.toml` nor any OS font has been changed.
pub fn load_library(
    paths: YafaPaths,
    os: Option<&dyn OsFontManager>,
    options: LoadOptions,
) -> LibrarySnapshot {
    let mut snap = LibrarySnapshot::empty(paths);

    let state = match open_library_state(&snap.paths, options.previously_used) {
        Ok(state) => Some(state),
        Err(problem) => {
            snap.problem = Some(problem);
            None
        }
    };
    let backup = latest_state_backup(&snap.paths);

    match CacheDb::open(&snap.paths.cache_db) {
        Ok(mut db) => {
            if let Some(state) = state {
                snap.state = state;
                reconcile_and_sync(&mut snap, &mut db, os, options);
            } else if let Some(backup) = &backup {
                // Show what the user knows; nothing is saved while `problem` is set.
                snap.state = backup.state.clone();
            }
            read_index(&mut snap, &db);
        }
        Err(err) => {
            snap.state = state.unwrap_or_default();
            snap.issues.push(LibraryIssue::warning(
                "Font index",
                format!("The local index could not be opened, so fonts can't be listed: {err}"),
            ));
        }
    }

    if snap.problem.is_some() {
        snap.backup_age = backup.map(|b| describe_age(b.saved_at_secs));
    } else if let Err(err) = record_state_backup(&snap.paths, &snap.state) {
        snap.issues.push(LibraryIssue::info(
            "yafa.toml",
            format!("No backup could be stored: {err}"),
        ));
    }
    snap
}

/// Applies the user's choice, then loads the library again.
pub fn recover_library(
    paths: YafaPaths,
    os: Option<&dyn OsFontManager>,
    recovery: Recovery,
) -> LibrarySnapshot {
    let result = match recovery {
        Recovery::RestoreBackup => match latest_state_backup(&paths) {
            Some(backup) => replace_library_state(&paths, &backup.state).map(|_| ()),
            None => Ok(()),
        },
        Recovery::StartFresh => replace_library_state(&paths, &YafaState::default()).map(|_| ()),
        Recovery::AcceptEmptyLibrary => Ok(()),
    };

    let mut snap = load_library(
        paths,
        os,
        LoadOptions {
            previously_used: true,
            allow_empty_library: recovery == Recovery::AcceptEmptyLibrary,
        },
    );
    if let Err(err) = result {
        snap.issues.push(LibraryIssue::warning(
            "yafa.toml",
            format!("Could not be replaced: {err}"),
        ));
    }
    snap
}

fn reconcile_and_sync(
    snap: &mut LibrarySnapshot,
    db: &mut CacheDb,
    os: Option<&dyn OsFontManager>,
    options: LoadOptions,
) {
    let reconcile_options = ReconcileOptions {
        allow_empty_library: options.allow_empty_library,
        ..Default::default()
    };
    let report = match reconcile_library(&snap.paths, db, &mut snap.state, reconcile_options) {
        Ok(report) => report,
        Err(err) => {
            // The index may be incomplete now; syncing from it could deactivate fonts.
            snap.issues.push(LibraryIssue::warning(
                "Library",
                format!("The library could not be checked: {err}"),
            ));
            return;
        }
    };
    if report.problem.is_some() {
        snap.problem = report.problem;
        return;
    }

    if report.state_modified
        && let Err(err) = snap.state.save(&snap.paths.state_file)
    {
        snap.issues.push(LibraryIssue::warning(
            "yafa.toml",
            format!("Could not be saved: {err}"),
        ));
    }
    snap.notice = reconcile_notice(&report);
    snap.issues.extend(report.issues);
    snap.missing_active = report.missing_active_entries;

    if let Some(os) = os {
        match sync_active_fonts(os, &snap.paths, db, &snap.state) {
            Ok(sync) => {
                snap.activation_problem = sync.failure_summary();
                snap.issues.extend(sync.failures.into_iter().map(|f| {
                    let detail = format!("Could not be activated: {}", f.reason);
                    LibraryIssue::warning(f.filename, detail)
                }));
            }
            Err(err) => {
                snap.activation_problem = Some(err.to_string());
                snap.issues.push(LibraryIssue::warning(
                    "Active fonts",
                    format!("Could not be updated: {err}"),
                ));
            }
        }
    }
}

fn reconcile_notice(report: &ReconcileReport) -> Option<String> {
    let (added, removed) = (report.ingested_files.len(), report.removed_files.len());
    (added + removed > 0).then(|| format!("Library updated: {added} added, {removed} removed."))
}

/// Fills the snapshot from the local index.
fn read_index(snap: &mut LibrarySnapshot, db: &CacheDb) {
    let families = db.list_all_families().unwrap_or_default();
    let mut previews = HashMap::new();
    for fam in &families {
        if let Ok(files) = db.list_family_files(&fam.slug) {
            if let Some(best) = preview_file(&files) {
                previews.insert(fam.slug.clone(), snap.paths.library.join(&best.rel_path));
            }
            snap.local_files_by_family.insert(fam.slug.clone(), files);
        }
        if let Some(name) = &fam.license_text_file
            && let Ok(text) = fs::read_to_string(snap.paths.family_dir(&fam.slug).join(name))
        {
            snap.license_texts.insert(fam.slug.clone(), text);
        }
    }
    snap.local_preview_files = previews;
    snap.local_families = families;
}

/// Picks the file that represents a family best: variable upright, then regular, then any.
fn preview_file(files: &[IndexedFontFile]) -> Option<&IndexedFontFile> {
    let upright = |f: &&IndexedFontFile| f.style == FontStyle::Normal;
    files
        .iter()
        .find(|f| f.is_variable && upright(f))
        .or_else(|| files.iter().find(|f| f.weight == 400 && upright(f)))
        .or_else(|| files.iter().find(upright))
        .or_else(|| files.iter().find(|f| f.is_variable))
        .or_else(|| files.iter().find(|f| f.weight == 400))
        .or_else(|| files.first())
}

fn describe_age(saved_at_secs: i64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(saved_at_secs);
    let minutes = (now - saved_at_secs).max(0) / 60;
    let unit = |n: i64, name: &str| format!("{n} {name}{} ago", if n == 1 { "" } else { "s" });
    match minutes {
        0 => "just now".to_string(),
        1..=59 => unit(minutes, "minute"),
        60..=1439 => unit(minutes / 60, "hour"),
        _ => unit(minutes / 1440, "day"),
    }
}

impl LibrarySnapshot {
    fn empty(paths: YafaPaths) -> Self {
        Self {
            paths,
            state: YafaState::default(),
            local_families: Vec::new(),
            local_preview_files: HashMap::<String, PathBuf>::new(),
            local_files_by_family: HashMap::new(),
            license_texts: HashMap::new(),
            notice: None,
            problem: None,
            backup_age: None,
            issues: Vec::new(),
            missing_active: Vec::new(),
            activation_problem: None,
            saved_revision: 0,
            sequence: 0,
        }
    }
}

/// Title and explanation shown for a [`LibraryProblem`].
pub fn describe_problem(problem: &LibraryProblem) -> (&'static str, String) {
    match problem {
        LibraryProblem::FolderMissing { path } => (
            "Your library folder isn't available",
            format!(
                "{} can't be opened. Connect the drive or wait for your sync app, then check \
                 again. Active fonts keep working.",
                path.display()
            ),
        ),
        LibraryProblem::StateMissing { path } => (
            "yafa.toml is missing",
            format!(
                "{} holds your favorites, collections and active fonts. It may still be syncing. \
                 Nothing was changed.",
                path.display()
            ),
        ),
        LibraryProblem::StateUnreadable { path, .. } => (
            "yafa.toml can't be read",
            format!(
                "{} may contain a sync conflict. Fix the file or restore a backup. Until then, \
                 changes aren't saved and active fonts stay as they are.",
                path.display()
            ),
        ),
        LibraryProblem::LibraryEmpty {
            path,
            indexed_files,
        } => (
            "Your library folder is empty",
            format!(
                "yafa remembers {indexed_files} font file(s) that are no longer in {}. They may \
                 still be syncing. Nothing was changed.",
                path.display()
            ),
        ),
    }
}

//! Loads the library from disk into a [`LibrarySnapshot`] and recovers it when `yafa.toml`
//! or the folder is unavailable. Takes the OS layer as a parameter so it can be tested.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use yafa_core::{
    CacheDb, CollisionPolicy, FamilyCollision, FontStyle, IndexedFontFile, IngestOptions,
    InstallFamily, LibraryIssue, LibraryProblem, ReconcileOptions, ReconcileReport, YafaPaths,
    YafaState, ingest_and_settle_source_with_woff2, ingest_with_options, latest_state_backup,
    open_library_state, reconcile_library, record_state_backup, replace_library_state,
};
use yafa_os::{OsFontManager, sync_active_fonts};

use crate::edits::StateEdit;
use crate::installs::plural;
use crate::state::{LibrarySnapshot, ToastNotice};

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

/// What became of the fonts that were to be uninstalled.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UninstallReport {
    /// Names by slug.
    pub removed: BTreeMap<String, String>,
    /// Names of fonts that are still there, and why.
    pub failed: Vec<(String, String)>,
}

impl UninstallReport {
    pub fn toast(&self) -> ToastNotice {
        let mut message = match self.removed.values().next() {
            None => String::new(),
            Some(name) if self.removed.len() == 1 => format!("Moved '{name}' to Recycle Bin."),
            _ => format!("Moved {} fonts to Recycle Bin.", self.removed.len()),
        };
        let Some((name, reason)) = self.failed.first() else {
            return ToastNotice::info(message);
        };
        if !message.is_empty() {
            message.push(' ');
        }
        message.push_str(&format!("'{name}' could not be removed: {reason}"));
        if self.failed.len() > 1 {
            message.push_str(&format!(
                " The same goes for {} more.",
                self.failed.len() - 1
            ));
        }
        ToastNotice::warning(message)
    }
}

/// Deactivates installed families, moves their folders to the recycle bin with `trash` and
/// forgets the user data of those that are gone. Fonts that can't be moved stay as they were.
pub fn uninstall_families(
    paths: YafaPaths,
    os: Option<&dyn OsFontManager>,
    slugs: &[String],
    mut trash: impl FnMut(&Path) -> Result<(), String>,
) -> Result<(UninstallReport, LibrarySnapshot), String> {
    let mut state =
        open_library_state(&paths, true).map_err(|p| describe_problem(&p).0.to_string())?;
    let mut names = HashMap::new();
    if let Ok(db) = CacheDb::open(&paths.cache_db) {
        for family in db.list_all_families().unwrap_or_default() {
            names.insert(family.slug, family.name);
        }
        // The OS keeps the files of active fonts open, and open files can't be moved.
        let mut deactivated = state.clone();
        for slug in slugs {
            deactivated.active.remove(slug);
        }
        if deactivated.active != state.active
            && let Some(os) = os
        {
            let _ = sync_active_fonts(os, &paths, &db, &deactivated);
        }
    }

    let mut report = UninstallReport::default();
    for slug in slugs {
        let name = names.remove(slug).unwrap_or_else(|| slug.clone());
        let dir = paths.family_dir(slug);
        match if dir.exists() { trash(&dir) } else { Ok(()) } {
            Ok(()) => {
                state.remove_family(slug);
                report.removed.insert(slug.clone(), name);
            }
            Err(reason) => report.failed.push((name, reason)),
        }
    }
    let saved = if report.removed.is_empty() {
        Ok(())
    } else {
        state.save(&paths.state_file)
    };

    // Activates the fonts again that could not be moved. The last font may be gone now.
    let mut snap = load_library(
        paths,
        os,
        LoadOptions {
            previously_used: true,
            allow_empty_library: !report.removed.is_empty(),
        },
    );
    if let Err(err) = saved {
        snap.issues.push(LibraryIssue::warning(
            "yafa.toml",
            format!("Uninstalled fonts are still listed in it: {err}"),
        ));
    }
    Ok((report, snap))
}

/// Imports files or folders dropped onto the app window without ever deleting or moving
/// the user's originals.
pub fn import_dropped_paths(
    paths: YafaPaths,
    os: Option<&dyn OsFontManager>,
    dropped: &[PathBuf],
) -> Result<LibrarySnapshot, String> {
    let mut state =
        open_library_state(&paths, true).map_err(|p| describe_problem(&p).0.to_string())?;
    let db = CacheDb::open(&paths.cache_db).map_err(|e| format!("Failed to open cache DB: {e}"))?;

    let mut installed_count = 0usize;
    let mut duplicates_skipped = 0usize;
    let mut touched_families: BTreeSet<String> = BTreeSet::new();
    let mut collisions: Vec<FamilyCollision> = Vec::new();
    let mut issues: Vec<LibraryIssue> = Vec::new();

    for source in dropped {
        match ingest_and_settle_source_with_woff2(
            source,
            &paths,
            &db,
            CollisionPolicy::Prompt,
            "local-drop",
            false,
            state.preferences.convert_woff2_on_import,
        ) {
            Ok((report, item_issues)) => {
                installed_count += report.installed_files.len();
                duplicates_skipped += report.duplicates_skipped;
                touched_families.extend(report.touched_families);
                collisions.extend(report.collisions);
                issues.extend(item_issues);
            }
            Err(err) => {
                let subject = source
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| source.display().to_string());
                issues.push(LibraryIssue::warning(
                    subject,
                    format!("Could not be imported: {err}"),
                ));
            }
        }
    }
    drop(db);

    if state.preferences.activate_on_install && !touched_families.is_empty() {
        let mut modified = false;
        for slug in &touched_families {
            if !state.active.contains_key(slug) {
                state.set_family_active(slug, true);
                modified = true;
            }
        }
        if modified {
            let _ = state.save(&paths.state_file);
        }
    }

    let mut snap = load_library(paths, os, LoadOptions::again());
    snap.issues.extend(issues);
    snap.collisions.extend(collisions);

    let collision_count = snap.collisions.len();
    snap.notice = if installed_count > 0 {
        let imported = plural(installed_count, "font file");
        Some(match collision_count {
            0 => format!("Imported {imported}."),
            1 => format!("Imported {imported}. One conflict needs your choice."),
            n => format!("Imported {imported}. {n} conflicts need your choice."),
        })
    } else if collision_count > 0 {
        Some(match collision_count {
            1 => "One font conflict needs your choice.".to_string(),
            n => format!("{n} font conflicts need your choice."),
        })
    } else if duplicates_skipped > 0 {
        Some("Already in your library — no new font files added.".to_string())
    } else if !snap.issues.is_empty() {
        Some("Nothing imported — see library notes for details.".to_string())
    } else {
        Some("No fonts found to import.".to_string())
    };

    Ok(snap)
}

/// Adds the files of a system font to the library. The originals stay as they are.
///
/// The copy is not activated: the system font already works, and apps would list it twice.
pub fn copy_system_family(
    paths: YafaPaths,
    os: Option<&dyn OsFontManager>,
    family: InstallFamily<'_>,
    files: &[PathBuf],
) -> Result<LibrarySnapshot, String> {
    open_library_state(&paths, true).map_err(|p| describe_problem(&p).0.to_string())?;
    let index_error = |err| format!("The font index could not be opened: {err}");
    let db = CacheDb::open(&paths.cache_db).map_err(index_error)?;
    let mut known_fonts = db.known_font_paths(&paths.library).map_err(index_error)?;
    drop(db);
    let name = family.name;
    let options = IngestOptions {
        // Files from different font folders may share a name. Both belong to the family.
        policy: CollisionPolicy::KeepBoth,
        source_label: Some("system"),
        family: Some(family),
        ..Default::default()
    };
    let mut copied = 0;
    let mut duplicates = 0;
    let mut problems = Vec::new();
    for file in files {
        match ingest_with_options(file, &paths, &known_fonts, &options) {
            Ok(report) => {
                copied += report.installed_files.len();
                duplicates += report.duplicates_skipped;
                problems.extend(
                    report
                        .write_failure()
                        .map(|reason| (file, reason.to_string())),
                );
                known_fonts.extend(report.installed_hashes);
            }
            Err(err) => problems.push((file, err.to_string())),
        }
    }
    if copied == 0 {
        return Err(match problems.first() {
            Some((_, reason)) => format!("'{name}' could not be copied: {reason}"),
            None if duplicates > 0 => {
                format!("The files of '{name}' are already in your library, in another family.")
            }
            None => format!("'{name}' has no files that can be copied."),
        });
    }

    let mut snap = load_library(paths, os, LoadOptions::again());
    snap.issues
        .extend(problems.into_iter().map(|(file, reason)| {
            let subject = file.file_name().unwrap_or(file.as_os_str());
            let detail = format!("Could not be copied: {reason}");
            LibraryIssue::warning(subject.to_string_lossy(), detail)
        }));
    let files = plural(copied, "font file");
    snap.notice = Some(format!("Copied '{name}' to My Library ({files})."));
    Ok(snap)
}

/// Resolves a filename collision by re-ingesting `source` with the user's chosen `policy`.
/// When `settle_in_place` is `true` (e.g. an inbox file), the source is deleted if fully
/// consumed or moved to `inbox/_skipped/` if skipped/leftover.
/// Applies a collision policy to one or more sources in a single pass, then reloads and syncs
/// the library once at the end.
pub fn resolve_collisions(
    paths: YafaPaths,
    os: Option<&dyn OsFontManager>,
    items: &[(PathBuf, bool)],
    policy: CollisionPolicy,
) -> Result<LibrarySnapshot, String> {
    let mut state =
        open_library_state(&paths, true).map_err(|p| describe_problem(&p).0.to_string())?;
    let db = CacheDb::open(&paths.cache_db).map_err(|e| format!("Failed to open cache DB: {e}"))?;

    let mut seen_sources = std::collections::HashSet::new();
    let mut all_issues = Vec::new();
    let mut touched_families = BTreeSet::new();
    let mut total_installed = 0usize;

    for (source, settle_in_place) in items {
        if !seen_sources.insert(source.clone()) {
            continue;
        }
        let source_label = if *settle_in_place {
            "inbox"
        } else {
            "local-drop"
        };
        match ingest_and_settle_source_with_woff2(
            source,
            &paths,
            &db,
            policy,
            source_label,
            *settle_in_place,
            state.preferences.convert_woff2_on_import,
        ) {
            Ok((report, issues)) => {
                total_installed += report.installed_files.len();
                touched_families.extend(report.touched_families);
                all_issues.extend(issues);
            }
            Err(err) => {
                let subject = source
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| source.display().to_string());
                all_issues.push(LibraryIssue::warning(
                    subject,
                    format!("Could not resolve conflict: {err}"),
                ));
            }
        }
    }
    drop(db);

    if state.preferences.activate_on_install && !touched_families.is_empty() {
        let mut modified = false;
        for slug in &touched_families {
            if !state.active.contains_key(slug) {
                state.set_family_active(slug, true);
                modified = true;
            }
        }
        if modified {
            let _ = state.save(&paths.state_file);
        }
    }

    let mut snap = load_library(paths, os, LoadOptions::again());
    snap.issues.extend(all_issues);
    snap.notice = Some(match policy {
        CollisionPolicy::Overwrite if total_installed > 0 => {
            format!(
                "Updated {total_installed} font file{}.",
                if total_installed == 1 { "" } else { "s" }
            )
        }
        CollisionPolicy::KeepBoth if total_installed > 0 => {
            format!(
                "Kept both versions ({total_installed} file{} added).",
                if total_installed == 1 { "" } else { "s" }
            )
        }
        CollisionPolicy::Skip => "Skipped conflicting font.".to_string(),
        _ => "Conflict handled.".to_string(),
    });
    Ok(snap)
}

/// Applies the user's collision policy to a single source.
pub fn resolve_collision(
    paths: YafaPaths,
    os: Option<&dyn OsFontManager>,
    source: &Path,
    policy: CollisionPolicy,
    settle_in_place: bool,
) -> Result<LibrarySnapshot, String> {
    resolve_collisions(
        paths,
        os,
        &[(source.to_path_buf(), settle_in_place)],
        policy,
    )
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
    snap.collisions.extend(report.collisions);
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

pub(crate) fn describe_age(saved_at_secs: i64) -> String {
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
            collisions: Vec::new(),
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

//! Loads the library from disk into a [`LibrarySnapshot`] and recovers it when `yafa.toml`
//! or the folder is unavailable. Takes the OS layer as a parameter so it can be tested.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use yafa_core::{
    ActiveSelection, CacheDb, CollisionPolicy, Discard, FamilyCollision, FamilyDetails,
    FamilyManifest, FontBuild, FontStyle, FontUpdate, FormatPreference, IndexedFontFile,
    IngestOptions, IngestReport, InstallFamily, LibraryIssue, LibraryProblem, LicenseKind,
    ReconcileOptions, ReconcileReport, YafaPaths, YafaState, decode_text, ingest_and_settle_source,
    ingest_with_options, latest_state_backup, library_copy_of, open_library_state, parse_font_file,
    reconcile_library, record_state_backup, replace_library_state,
};
use yafa_os::{OsError, OsFontManager, Removal, sync_active_fonts};
use yafa_sources::{FontSourceOffer, InstalledVersion, UpdateStatus};

use crate::doubles::{Copy, read_copies};
use crate::edits::StateEdit;
use crate::installs::{listed, plural};
use crate::linking::FontLink;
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

/// Saves what an operation changed since it read `before`. Other computers may have synced their
/// changes to `yafa.toml` in the meantime, and those stay.
pub(crate) fn save_changes(
    paths: &YafaPaths,
    before: &YafaState,
    after: &YafaState,
) -> Result<(), String> {
    let mut state = match open_library_state(paths, true) {
        Ok(state) => state,
        Err(LibraryProblem::StateMissing { .. }) => before.clone(),
        Err(problem) => return Err(describe_problem(&problem).0.to_string()),
    };
    state.apply_edit(before, after);
    state.save(&paths.state_file).map_err(|err| err.to_string())
}

/// Activates fonts that were just added, unless the user chose files of them before.
fn activate_new(
    paths: &YafaPaths,
    before: &YafaState,
    families: &BTreeSet<String>,
) -> Option<LibraryIssue> {
    let mut state = before.clone();
    for slug in families {
        if !state.active.contains_key(slug) {
            state.set_family_active(slug, true);
        }
    }
    if state == *before {
        return None;
    }
    let problem = save_changes(paths, before, &state).err()?;
    let detail = format!("The new fonts could not be activated: {problem}");
    Some(LibraryIssue::warning("yafa.toml", detail))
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
    let before = state.clone();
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
        save_changes(&paths, &before, &state)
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
        snap.add_events([LibraryIssue::warning(
            "yafa.toml",
            format!("Uninstalled fonts are still listed in it: {err}"),
        )]);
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
    import_paths(paths, os, dropped, None)
}

/// Imports what was downloaded from a link. `page` is where the user can read more about it.
pub fn import_linked_fonts(
    paths: YafaPaths,
    os: Option<&dyn OsFontManager>,
    downloaded: &Path,
    page: &str,
) -> Result<LibrarySnapshot, String> {
    import_paths(paths, os, &[downloaded.to_path_buf()], Some(page))
}

fn import_paths(
    paths: YafaPaths,
    os: Option<&dyn OsFontManager>,
    dropped: &[PathBuf],
    page: Option<&str>,
) -> Result<LibrarySnapshot, String> {
    let state = open_library_state(&paths, true).map_err(|p| describe_problem(&p).0.to_string())?;
    let db = CacheDb::open(&paths.cache_db).map_err(|e| format!("Failed to open cache DB: {e}"))?;

    let options = IngestOptions {
        source_label: Some(if page.is_some() { "link" } else { "local-drop" }),
        source_url: page,
        // Projects often have every font in both formats. Own files are all wanted.
        format_preference: page.map(|_| state.preferences.format_preference),
        convert_woff2: state.preferences.convert_woff2_on_import,
        ..Default::default()
    };
    let mut known_fonts = db
        .known_font_paths(&paths.library)
        .map_err(|e| e.to_string())?;
    drop(db);
    let mut installed_count = 0usize;
    let mut duplicates_skipped = 0usize;
    let mut touched_families: BTreeSet<String> = BTreeSet::new();
    let mut collisions: Vec<FamilyCollision> = Vec::new();
    let mut issues: Vec<LibraryIssue> = Vec::new();

    for source in dropped {
        match ingest_and_settle_source(source, &paths, &mut known_fonts, &options, false) {
            Ok((report, item_issues)) => {
                installed_count += report.installed_files.len();
                duplicates_skipped += report.duplicates_skipped;
                touched_families.extend(report.touched_families);
                // The user is asked about conflicts, and then the note is outdated.
                if report.collisions.is_empty() {
                    issues.extend(item_issues.into_iter().map(LibraryIssue::as_event));
                } else {
                    issues.extend(item_issues);
                }
                collisions.extend(report.collisions);
            }
            Err(err) => {
                let subject = source
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| source.display().to_string());
                let detail = format!("Could not be imported: {err}");
                issues.push(LibraryIssue::warning(subject, detail).as_event());
            }
        }
    }

    if state.preferences.activate_on_install && !touched_families.is_empty() {
        issues.extend(activate_new(&paths, &state, &touched_families));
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

/// Saves what the user entered about a font in its `family.toml`.
pub fn save_family_details(
    paths: YafaPaths,
    os: Option<&dyn OsFontManager>,
    slug: &str,
    details: FamilyDetails,
) -> Result<LibrarySnapshot, String> {
    let file = paths.family_manifest(slug);
    let mut manifest =
        FamilyManifest::load(&file).map_err(|err| format!("Not saved, because {err}"))?;
    manifest.set_details(details);
    manifest
        .save(&file)
        .map_err(|err| format!("The details could not be saved: {err}"))?;
    let mut snap = load_library(paths, os, LoadOptions::again());
    snap.notice = Some(format!("Saved the details of '{}'.", manifest.name));
    Ok(snap)
}

/// A font with missing details, and what the online source of that name knows about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailsLookup {
    pub slug: String,
    pub online: Option<(String, FamilyDetails)>,
}

/// What came out of a search for missing details.
#[derive(Debug, Clone)]
pub struct Rediscovery {
    /// The library with the new details, if there are any.
    pub snapshot: Option<Box<LibrarySnapshot>>,
    pub notice: String,
}

/// Fills in what is missing about fonts without asking. Fonts whose details the user has edited
/// stay as they are. Returns the library if that has changed anything.
pub fn fill_missing_details(
    paths: YafaPaths,
    os: Option<&dyn OsFontManager>,
    lookups: &[DetailsLookup],
) -> Option<LibrarySnapshot> {
    let mut has_changed = false;
    for lookup in lookups {
        let file = paths.family_manifest(&lookup.slug);
        // Problems with this file are shown when the library is read.
        if let Some((_, online)) = &lookup.online
            && let Ok(mut manifest) = FamilyManifest::load(&file)
            && !manifest.details_edited
            && !manifest.fill_missing(online).is_empty()
        {
            has_changed |= manifest.save(&file).is_ok();
        }
    }
    has_changed.then(|| load_library(paths, os, LoadOptions::again()))
}

/// Looks for missing details of a font in its own files first, then in what is known online.
pub fn rediscover_details(
    paths: YafaPaths,
    os: Option<&dyn OsFontManager>,
    lookup: &DetailsLookup,
) -> Result<Rediscovery, String> {
    let file = paths.family_manifest(&lookup.slug);
    let mut manifest =
        FamilyManifest::load(&file).map_err(|err| format!("Nothing was changed, because {err}"))?;
    let in_files = details_in_files(&paths.family_dir(&lookup.slug), &manifest);
    let mut added = Vec::new();
    let from_files = manifest.fill_missing(&in_files);
    if !from_files.is_empty() {
        added.push(format!("{} from the font files", listed(&from_files)));
    }
    if let Some((source, online)) = &lookup.online {
        let from_source = manifest.fill_missing(online);
        if !from_source.is_empty() {
            added.push(format!("{} from {source}", listed(&from_source)));
        }
    }
    if added.is_empty() {
        let name = &manifest.name;
        return Ok(Rediscovery {
            snapshot: None,
            notice: match &lookup.online {
                Some((source, _)) => format!("{source} doesn't know more about '{name}'."),
                None => format!("Nothing more was found about '{name}'."),
            },
        });
    }
    manifest
        .save(&file)
        .map_err(|err| format!("The details could not be saved: {err}"))?;
    Ok(Rediscovery {
        snapshot: Some(Box::new(load_library(paths, os, LoadOptions::again()))),
        notice: format!("Added {}.", added.join(", and ")),
    })
}

/// What the font files in `folder` and the license beside them say.
fn details_in_files(folder: &Path, manifest: &FamilyManifest) -> FamilyDetails {
    let mut found = FamilyDetails::default();
    let license = manifest.license_text_file.as_deref().map(Path::new);
    if let Some(name) = license.and_then(Path::file_name)
        && let Ok(text) = fs::read(folder.join(name))
    {
        found.license = LicenseKind::infer_from_text(&decode_text(&text));
    }
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut files: Vec<PathBuf> = entries.map(|entry| entry.path()).collect();
    files.sort();
    for file in files {
        if found.missing().is_empty() {
            break;
        }
        for font in parse_font_file(&file).unwrap_or_default() {
            found.fill_missing(&FamilyDetails::from(&font));
        }
    }
    found
}

/// Which files an installed font gets instead of its current ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rebuild {
    /// The same styles in the other format.
    Switch(FormatPreference),
    /// The same files again, as the source has them now.
    Again(FormatPreference),
    /// A new version of the same files.
    Update(FormatPreference),
}

impl Rebuild {
    pub fn format(self) -> FormatPreference {
        match self {
            Self::Switch(format) | Self::Again(format) | Self::Update(format) => format,
        }
    }
}

/// What a newly downloaded build of an installed font has changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RebuildReport {
    /// Files that are new or have been overwritten.
    pub written: usize,
    /// Files of the old build that are in the recycle bin now.
    pub removed: usize,
    /// The first file of the old build that could not be removed, and why.
    pub not_removed: Option<(String, String)>,
    /// Whether there are fonts in the wanted format. Not every source has both.
    pub has_wanted_format: bool,
}

/// Puts another build of an installed font in the place of its files: static ones instead of a
/// variable font, the other way round, or the same again. Favorites, collections and tags stay,
/// and so does a choice of single active files as far as the new build has them.
///
/// `add` files the new build in the library and overwrites files of the same name. After that,
/// `trash` receives the old files that the new ones have a replacement for.
pub fn rebuild_family(
    paths: YafaPaths,
    os: Option<&dyn OsFontManager>,
    slug: &str,
    rebuild: Rebuild,
    add: impl FnOnce(&CacheDb) -> Result<IngestReport, String>,
    mut trash: impl FnMut(&Path) -> Result<(), String>,
) -> Result<(RebuildReport, LibrarySnapshot), String> {
    let mut state =
        open_library_state(&paths, true).map_err(|p| describe_problem(&p).0.to_string())?;
    let db = CacheDb::open(&paths.cache_db)
        .map_err(|err| format!("The font index could not be opened: {err}"))?;
    let before = state.clone();
    // The OS keeps the files of active fonts open, and open files can't be replaced.
    if state.active.contains_key(slug)
        && let Some(os) = os
    {
        let mut deactivated = state.clone();
        deactivated.active.remove(slug);
        let _ = sync_active_fonts(os, &paths, &db, &deactivated);
    }

    let added = match add(&db) {
        Ok(added) => added,
        Err(problem) => {
            drop(db);
            // Activates the font again.
            load_library(paths, os, LoadOptions::again());
            return Err(problem);
        }
    };
    drop(db);

    let mut report = RebuildReport {
        written: added.installed_files.len(),
        ..RebuildReport::default()
    };
    let is_new = |path: &Path| added.installed_files.iter().any(|new| new == path);
    let files = font_builds(&paths.family_dir(slug));
    let wants_variable = rebuild.format() == FormatPreference::VariablePreferred;
    let is_switch = matches!(rebuild, Rebuild::Switch(_));
    let is_wanted = |build: &FontBuild| build.is_variable() == wants_variable;
    // A new version can come as a variable font only.
    let is_update = matches!(rebuild, Rebuild::Update(_));
    let may_become_variable = is_update && !wants_variable;
    report.has_wanted_format = is_update || files.iter().any(|(_, build)| is_wanted(build));

    let mut selection_changed = false;
    for (old, old_build) in files.iter().filter(|(path, _)| !is_new(path)) {
        let replacements: Vec<&Path> = files
            .iter()
            .filter(|(path, build)| {
                path != old
                    && (is_new(path) && build.is_same_style(old_build)
                        || is_switch && is_wanted(build) && build.covers(old_build)
                        || may_become_variable && is_new(path) && build.covers(old_build))
            })
            .map(|(path, _)| path.as_path())
            .collect();
        if replacements.is_empty() {
            continue;
        }
        let name = file_name(old);
        if let Err(reason) = trash(old) {
            report.not_removed.get_or_insert((name, reason));
            continue;
        }
        report.removed += 1;
        if let Some(ActiveSelection::Files(active)) = state.active.get_mut(slug)
            && active.remove(&name)
        {
            active.extend(replacements.into_iter().map(file_name));
            selection_changed = true;
        }
    }
    let saved = if selection_changed {
        save_changes(&paths, &before, &state)
    } else {
        Ok(())
    };

    let mut snap = load_library(paths, os, LoadOptions::again());
    if let Err(err) = saved {
        snap.add_events([LibraryIssue::warning(
            "yafa.toml",
            format!("The active files of '{slug}' could not be updated: {err}"),
        )]);
    }
    Ok((report, snap))
}

/// Links a font to one from an online list, or removes the link. The files stay as they are.
pub fn link_family(
    paths: YafaPaths,
    os: Option<&dyn OsFontManager>,
    slug: &str,
    link: Option<&FontLink>,
) -> Result<LibrarySnapshot, String> {
    let file = paths.family_manifest(slug);
    let mut manifest =
        FamilyManifest::load(&file).map_err(|err| format!("Nothing was changed, because {err}"))?;
    manifest.source = link.map(|link| link.offer.provider.as_str().to_string());
    manifest.source_font = link
        .map(|link| link.font.clone())
        .filter(|font| font != slug);
    // It is not known which version the files are.
    manifest.source_version = None;
    if let Some(url) = link.and_then(|link| link.offer.homepage_url.clone())
        && !manifest.details_edited
    {
        manifest.source_url = Some(url);
    }
    manifest
        .save(&file)
        .map_err(|err| format!("The link could not be saved: {err}"))?;
    if let Ok(db) = CacheDb::open(&paths.cache_db) {
        let _ = db.delete_font_update(slug);
    }
    Ok(load_library(paths, os, LoadOptions::again()))
}

/// Remembers that the files of a font come from another source now.
pub(crate) fn set_family_source(paths: &YafaPaths, slug: &str, offer: &FontSourceOffer) {
    let file = paths.family_manifest(slug);
    if let Ok(mut manifest) = FamilyManifest::load(&file)
        && manifest.source.as_deref() != Some(offer.provider.as_str())
    {
        manifest.source = Some(offer.provider.as_str().to_string());
        if !manifest.details_edited && offer.homepage_url.is_some() {
            manifest.source_url = offer.homepage_url.clone();
        }
        // Only the name of the source would be outdated.
        let _ = manifest.save(&file);
    }
}

/// Remembers which version of a font has just been downloaded from `source`.
pub(crate) fn set_family_version(
    paths: &YafaPaths,
    db: &CacheDb,
    slug: &str,
    source: &str,
    version: Option<&str>,
) {
    let file = paths.family_manifest(slug);
    if let Ok(mut manifest) = FamilyManifest::load(&file)
        && manifest.source.as_deref() == Some(source)
    {
        manifest.source_version = version.map(str::to_string);
        // Without it, Yafa goes by the dates of the files.
        let _ = manifest.save(&file);
        let _ = db.delete_font_update(slug);
    }
}

/// What the user wants to know about a font, and the library if it has changed.
#[derive(Debug, Clone)]
pub struct UpdateCheck {
    pub snapshot: Option<Box<LibrarySnapshot>>,
    pub status: UpdateStatus,
}

/// Fills in the versions of `fonts` that `family.toml` knows, and leaves out the fonts that come
/// from another source by now.
pub fn read_versions(paths: &YafaPaths, fonts: Vec<InstalledVersion>) -> Vec<InstalledVersion> {
    let read = |mut font: InstalledVersion| {
        let manifest = FamilyManifest::load(&paths.family_manifest(&font.slug)).ok()?;
        font.version = manifest.source_version;
        (manifest.source.as_deref() == Some(font.offer.provider.as_str())).then_some(font)
    };
    fonts.into_iter().filter_map(read).collect()
}

/// Remembers what the sources have said about `fonts`. Returns the library if that has changed
/// which ones can be updated.
pub fn save_update_checks(
    paths: YafaPaths,
    os: Option<&dyn OsFontManager>,
    fonts: &[InstalledVersion],
    answers: &[UpdateStatus],
) -> Result<Option<LibrarySnapshot>, String> {
    let index_error = |err| format!("The font index could not be opened: {err}");
    let mut db = CacheDb::open(&paths.cache_db).map_err(index_error)?;
    let before = db.font_updates().map_err(index_error)?;
    let mut newer = Vec::new();
    let mut current = Vec::new();
    for (font, answer) in fonts.iter().zip(answers) {
        let file = paths.family_manifest(&font.slug);
        let source = font.offer.provider.as_str();
        // It can have been updated or removed while the source was asked.
        let Ok(mut manifest) = FamilyManifest::load(&file) else {
            continue;
        };
        if manifest.source.as_deref() != Some(source) || manifest.source_version != font.version {
            continue;
        }
        match answer {
            UpdateStatus::Available(latest) => newer.push(FontUpdate {
                slug: font.slug.clone(),
                source: source.to_string(),
                installed_version: font.version.clone(),
                latest_version: latest.clone(),
            }),
            UpdateStatus::UpToDate(version) | UpdateStatus::CannotTell(version) => {
                if font.version.is_none() {
                    manifest.source_version = Some(version.clone());
                    // Tried again next time.
                    let _ = manifest.save(&file);
                }
                current.push(font.slug.as_str());
            }
            UpdateStatus::Failed(_) => {}
        }
    }
    db.save_font_updates(&newer, &current)
        .map_err(index_error)?;
    let has_changed = db.font_updates().map_err(index_error)? != before;
    drop(db);
    Ok(has_changed.then(|| load_library(paths, os, LoadOptions::again())))
}

/// New versions that are still newer than what is in the library.
fn valid_updates(paths: &YafaPaths, db: &CacheDb) -> HashMap<String, String> {
    let updates = db.font_updates().unwrap_or_default().into_iter();
    let is_valid = |update: &FontUpdate| {
        FamilyManifest::load(&paths.family_manifest(&update.slug)).is_ok_and(|manifest| {
            manifest.source.as_ref() == Some(&update.source)
                && manifest.source_version == update.installed_version
        })
    };
    updates
        .filter(is_valid)
        .map(|update| (update.slug, update.latest_version))
        .collect()
}

/// The fonts in a folder that hold a single style or are variable.
fn font_builds(folder: &Path) -> Vec<(PathBuf, FontBuild)> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter_map(|entry| {
            let path = entry.path();
            match &parse_font_file(&path).ok()?[..] {
                [font] => Some((path, FontBuild::of(font))),
                _ => None,
            }
        })
        .collect()
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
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
    snap.add_events(problems.into_iter().map(|(file, reason)| {
        let subject = file.file_name().unwrap_or(file.as_os_str());
        let detail = format!("Could not be copied: {reason}");
        LibraryIssue::warning(subject.to_string_lossy(), detail)
    }));
    let files = plural(copied, "font file");
    snap.notice = Some(format!("Copied '{name}' to My Library ({files})."));
    Ok(snap)
}

/// A font that was installed without yafa, and the files of it that can be taken over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemFamily {
    pub slug: String,
    pub name: String,
    pub files: Vec<PathBuf>,
    /// Files are not needed if the library has their style in the same or a newer version. Of
    /// several files with the same style, only the newest is taken over.
    pub keep_newest: bool,
}

/// What became of the system fonts that were to be moved to the library.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MoveReport {
    /// Names of the fonts of which at least one file was moved.
    pub moved: BTreeSet<String>,
    /// Files that are still where they were, and why.
    pub kept: Vec<(String, String)>,
    /// Fonts that are in the library now, with the old files that could not be removed yet.
    pub in_use: Vec<SystemFamily>,
    /// The user has not let Yafa remove the fonts of everyone on this computer.
    pub is_refused: bool,
}

/// How far [`move_system_fonts`] is. `done` of `total` files are through the current step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MoveProgress {
    pub step: MoveStep,
    pub done: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveStep {
    Copying,
    Activating,
    Removing,
    /// Files are in use.
    WaitingForPrograms,
    /// Windows asks the user, and then removes the fonts of everyone.
    WaitingForPermission,
}

impl MoveStep {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Copying => "copying",
            Self::Activating => "activating",
            Self::Removing => "removing",
            Self::WaitingForPrograms => "waiting-for-programs",
            Self::WaitingForPermission => "waiting-for-permission",
        }
    }
}

impl MoveProgress {
    pub fn detail(&self) -> String {
        let Self { step, done, total } = self;
        match step {
            MoveStep::Copying => format!("Copying {done} of {total} files"),
            MoveStep::Activating => "Activating the copies".to_string(),
            MoveStep::Removing => format!("Removing old files, {done} of {total}"),
            MoveStep::WaitingForPrograms => "Waiting for files in use".to_string(),
            MoveStep::WaitingForPermission => "Removing with permission".to_string(),
        }
    }

    /// Share of the whole move from 0 to 1.
    pub fn fraction(&self) -> f32 {
        let part = self.done as f32 / self.total.max(1) as f32;
        match self.step {
            MoveStep::Copying => 0.5 * part,
            MoveStep::Activating => 0.5,
            MoveStep::Removing => 0.6 + 0.3 * part,
            MoveStep::WaitingForPrograms => 0.9,
            MoveStep::WaitingForPermission => 0.95,
        }
    }
}

/// Programs look at all fonts when some are added, and have the old files open meanwhile.
const PAUSES_FOR_FILES_IN_USE: [Duration; 3] = [
    Duration::from_millis(500),
    Duration::from_secs(1),
    Duration::from_secs(2),
];

impl MoveReport {
    pub fn toast(&self) -> ToastNotice {
        let in_use: usize = self.in_use.iter().map(|family| family.files.len()).sum();
        let kept = plural(self.kept.len() + in_use, "file");
        let what = match self.moved.first() {
            Some(name) if self.moved.len() == 1 => format!("'{name}'"),
            _ => plural(self.moved.len(), "font"),
        };
        if self.moved.is_empty() {
            return ToastNotice::warning(match &self.kept[..] {
                [] if self.is_refused => format!(
                    "The fonts are in My Library now, but {kept} are still installed for \
                     everyone, because Windows did not get your permission."
                ),
                [] if in_use > 0 => {
                    format!("Another program is using {kept}. The library notes say what to do.")
                }
                [] => "There was nothing left to move.".to_string(),
                [(file, reason)] if in_use == 0 => format!("{file} was not moved. {reason}"),
                _ => format!("Nothing was moved. The library notes say why {kept} stayed."),
            });
        }
        let moved = format!("Moved {what} to My Library.");
        if self.kept.is_empty() && in_use == 0 {
            ToastNotice::info(format!("{moved} The old files are in the Recycle Bin."))
        } else {
            ToastNotice::warning(format!("{moved} The library notes say why {kept} stayed."))
        }
    }
}

/// Moves fonts that were installed without yafa to the library.
///
/// They stay available to other apps all the time: a file only goes to `trash` once its copy in
/// the library is identical and active. Files for which that fails stay installed as they were.
/// `pause` waits for other programs to close a file. Fonts of everyone on this computer come
/// last, because the user has to give permission for them.
pub fn move_system_fonts(
    paths: YafaPaths,
    os: &dyn OsFontManager,
    families: &[SystemFamily],
    mut trash: impl FnMut(&Path) -> yafa_os::Result<()>,
    mut pause: impl FnMut(Duration),
    mut progress: impl FnMut(MoveProgress),
) -> Result<(MoveReport, LibrarySnapshot), String> {
    let mut state =
        open_library_state(&paths, true).map_err(|p| describe_problem(&p).0.to_string())?;
    let before = state.clone();
    let known_fonts = || {
        let db = CacheDb::open(&paths.cache_db).map_err(|err| err.to_string())?;
        db.known_font_paths(&paths.library)
            .map_err(|err| err.to_string())
    };
    let mut known =
        known_fonts().map_err(|err| format!("The font index could not be opened: {err}"))?;

    // 1. Copy everything into the library.
    let mut report = MoveReport::default();
    // The last one is another file of the library that is used from now on.
    let mut copied: Vec<(&SystemFamily, &Path, Option<PathBuf>)> = Vec::new();
    let mut seen = BTreeSet::new();
    let total = families
        .iter()
        .flat_map(|family| &family.files)
        .collect::<BTreeSet<_>>()
        .len();
    for family in families {
        let options = IngestOptions {
            policy: CollisionPolicy::KeepBoth,
            source_label: Some("system"),
            family: Some(InstallFamily {
                slug: &family.slug,
                name: &family.name,
            }),
            ..Default::default()
        };
        let folder = paths.family_dir(&family.slug);
        let builds = font_builds(&folder);
        let mut files: Vec<&PathBuf> = family.files.iter().collect();
        let mut own = Vec::new();
        if family.keep_newest {
            own = library_copies(&folder);
            files = newest_first(files);
        }
        let mut added: Vec<Copy> = Vec::new();
        for file in files {
            // A collection with several families is among the files of each. Others may have
            // been removed since the fonts were listed.
            if !seen.insert(file) {
                continue;
            }
            progress(MoveProgress {
                step: MoveStep::Copying,
                done: seen.len(),
                total,
            });
            if !file.exists() {
                continue;
            }
            let mut copy = library_copy_of(file, &known);
            let mut other = None;
            if copy.is_none()
                && family.keep_newest
                && let Some(font) = Copy::alone_in(file)
            {
                let own = own.iter().find(|own| own.replaces(&font));
                let own = own.or_else(|| added.iter().find(|own| own.is_as_new_as(&font)));
                other = own.map(|own| own.path.clone());
                copy = other.clone();
            }
            if copy.is_none() {
                if has_other_version(file, &builds) {
                    let reason = "My Library has another version of this style. Uninstall one of \
                                  the two to keep only the other.";
                    report.kept.push((file_name(file), reason.to_string()));
                    continue;
                }
                let failure = match ingest_with_options(file, &paths, &known, &options) {
                    Ok(ingested) => {
                        let failure = ingested.write_failure().map(str::to_string);
                        known.extend(ingested.installed_hashes);
                        failure
                    }
                    Err(err) => Some(err.to_string()),
                };
                copy = library_copy_of(file, &known);
                if copy.is_none() {
                    let reason = failure.unwrap_or_else(|| "Yafa can't use this file.".to_string());
                    let reason = format!("Could not be copied: {reason}");
                    report.kept.push((file_name(file), reason));
                }
            }
            if let Some(copy) = copy {
                let (slug, name) = place_in_library(&copy);
                if state.active.contains_key(&slug) {
                    state.set_file_active(&slug, &name, true);
                } else {
                    state.set_family_active(&slug, true);
                }
                if family.keep_newest {
                    added.extend(Copy::alone_in(&copy));
                }
                copied.push((family, file, other));
            }
        }
    }

    // 2. Activate the copies.
    let mut step = |step, done, total| progress(MoveProgress { step, done, total });
    step(MoveStep::Activating, 0, copied.len());
    if !copied.is_empty() {
        let saved = save_changes(&paths, &before, &state);
        saved
            .map_err(|err| format!("Nothing was moved, because yafa.toml can't be saved: {err}"))?;
    }
    let mut snap = load_library(paths.clone(), Some(os), LoadOptions::again());

    // 3. Only now the old files can go.
    let known = known_fonts().unwrap_or_default();
    let active: BTreeSet<(String, String)> = os
        .list_active_managed()
        .unwrap_or_default()
        .into_iter()
        .filter(|font| font.is_registered)
        .map(|font| (font.family_slug, font.filename))
        .collect();
    copied.retain(|(_, file, other)| {
        let copy = match other {
            Some(other) => other.exists().then(|| other.clone()),
            None => library_copy_of(file, &known),
        };
        let is_replaced = copy.is_some_and(|copy| active.contains(&place_in_library(&copy)));
        if !is_replaced {
            let reason = "The copy in My Library could not be activated.";
            report.kept.push((file_name(file), reason.to_string()));
        }
        is_replaced
    });
    let not_removed = |err| format!("In My Library, but the old file could not be removed: {err}");
    let (for_everyone, mut own): (Vec<_>, Vec<_>) = copied
        .into_iter()
        .map(|(family, file, _)| (family, file))
        .partition(|(_, file)| os.removal_of(file) == Removal::NeedsAdmin);
    // Returns whether the file is in use.
    let mut remove = |family: &SystemFamily, file: &Path| {
        match os.remove_system_font(file, &mut trash) {
            Ok(()) => {
                report.moved.insert(family.name.clone());
            }
            Err(OsError::InUse) => return true,
            Err(err) => report.kept.push((file_name(file), not_removed(err))),
        }
        false
    };
    let (mut done, total) = (0, own.len());
    own.retain(|(family, file)| {
        done += 1;
        step(MoveStep::Removing, done, total);
        remove(family, file)
    });
    for duration in PAUSES_FOR_FILES_IN_USE {
        if own.is_empty() {
            break;
        }
        step(MoveStep::WaitingForPrograms, 0, own.len());
        pause(duration);
        own.retain(|(family, file)| remove(family, file));
    }
    let mut left = own;
    if !for_everyone.is_empty() {
        step(MoveStep::WaitingForPermission, 0, for_everyone.len());
        let files: Vec<PathBuf> = for_everyone
            .iter()
            .map(|(_, file)| file.to_path_buf())
            .collect();
        let result = os.remove_for_everyone(&files);
        report.is_refused = matches!(result, Err(OsError::NotPermitted));
        let problem = match result {
            Err(err) if !report.is_refused => Some(not_removed(err)),
            _ => None,
        };
        for (family, file) in for_everyone {
            if !file.exists() {
                report.moved.insert(family.name.clone());
            } else if let Some(problem) = &problem {
                report.kept.push((file_name(file), problem.clone()));
            } else {
                left.push((family, file));
            }
        }
    }
    for (family, file) in left {
        match report.in_use.last_mut() {
            Some(last) if last.slug == family.slug => last.files.push(file.to_path_buf()),
            _ => report.in_use.push(SystemFamily {
                files: vec![file.to_path_buf()],
                ..family.clone()
            }),
        }
    }
    if !report.moved.is_empty() {
        let _ = os.flush_os_cache();
    }
    let notes = report.kept.iter();
    snap.add_events(notes.map(|(file, reason)| LibraryIssue::warning(file, reason)));
    Ok((report, snap))
}

/// The fonts in a folder of the library.
fn library_copies(folder: &Path) -> Vec<Copy> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .flat_map(|entry| read_copies(&entry.path(), None, None))
        .collect()
}

fn newest_first(files: Vec<&PathBuf>) -> Vec<&PathBuf> {
    let mut files: Vec<(&PathBuf, Option<Copy>)> = files
        .into_iter()
        .map(|file| (file, Copy::alone_in(file)))
        .collect();
    files.sort_by(|(_, a), (_, b)| match (a, b) {
        (Some(a), Some(b)) => b.version_key().cmp(&a.version_key()),
        _ => b.is_some().cmp(&a.is_some()),
    });
    files.into_iter().map(|(file, _)| file).collect()
}

/// Whether one of `builds` is the same style as the font in this file.
fn has_other_version(file: &Path, builds: &[(PathBuf, FontBuild)]) -> bool {
    let faces = parse_font_file(file).unwrap_or_default();
    let [font] = &faces[..] else {
        return false;
    };
    let build = FontBuild::of(font);
    builds.iter().any(|(_, other)| other.is_same_style(&build))
}

/// The family folder and the name of a file in the library.
fn place_in_library(file: &Path) -> (String, String) {
    (file_name(file.parent().unwrap_or(file)), file_name(file))
}

/// Resolves a filename collision by re-ingesting `source` with the user's chosen `policy`.
/// When `settle_in_place` is `true` (e.g. an inbox file), the source is deleted if fully
/// consumed or moved to `inbox/_skipped/` if skipped/leftover.
/// Applies a collision policy to one or more sources in a single pass, then reloads and syncs
/// the library once at the end. `discard` receives the files that are replaced.
pub fn resolve_collisions(
    paths: YafaPaths,
    os: Option<&dyn OsFontManager>,
    items: &[(PathBuf, bool)],
    policy: CollisionPolicy,
    discard: &Discard<'_>,
) -> Result<LibrarySnapshot, String> {
    let state = open_library_state(&paths, true).map_err(|p| describe_problem(&p).0.to_string())?;
    let db = CacheDb::open(&paths.cache_db).map_err(|e| format!("Failed to open cache DB: {e}"))?;

    let mut known_fonts = db
        .known_font_paths(&paths.library)
        .map_err(|e| e.to_string())?;
    drop(db);
    let mut seen_sources = std::collections::HashSet::new();
    let mut all_issues = Vec::new();
    let mut touched_families = BTreeSet::new();
    let mut total_installed = 0usize;

    for (source, settle_in_place) in items {
        if !seen_sources.insert(source.clone()) {
            continue;
        }
        let options = IngestOptions {
            policy,
            discard: Some(discard),
            source_label: Some(if *settle_in_place {
                "inbox"
            } else {
                "local-drop"
            }),
            convert_woff2: state.preferences.convert_woff2_on_import,
            ..Default::default()
        };
        match ingest_and_settle_source(source, &paths, &mut known_fonts, &options, *settle_in_place)
        {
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

    if state.preferences.activate_on_install && !touched_families.is_empty() {
        all_issues.extend(activate_new(&paths, &state, &touched_families));
    }

    let mut snap = load_library(paths, os, LoadOptions::again());
    snap.add_events(all_issues);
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
    discard: &Discard<'_>,
) -> Result<LibrarySnapshot, String> {
    resolve_collisions(
        paths,
        os,
        &[(source.to_path_buf(), settle_in_place)],
        policy,
        discard,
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
    let slugs: Vec<&str> = families.iter().map(|family| family.slug.as_str()).collect();
    snap.local_files_by_family = db.list_files_for_families(&slugs).unwrap_or_default();
    let mut previews = HashMap::new();
    for fam in &families {
        if let Some(files) = snap.local_files_by_family.get(&fam.slug)
            && let Some(best) = preview_file(files)
        {
            previews.insert(fam.slug.clone(), snap.paths.library.join(&best.rel_path));
        }
    }
    snap.font_updates = valid_updates(&snap.paths, db);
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
    /// Adds notes about what has just been done. They stay until the user closes them.
    fn add_events(&mut self, issues: impl IntoIterator<Item = LibraryIssue>) {
        let events = issues.into_iter().map(LibraryIssue::as_event);
        self.issues.extend(events);
    }

    pub fn empty(paths: YafaPaths) -> Self {
        Self {
            paths,
            state: YafaState::default(),
            local_families: Vec::new(),
            local_preview_files: HashMap::<String, PathBuf>::new(),
            local_files_by_family: HashMap::new(),
            font_updates: HashMap::new(),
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
                "Yafa remembers {indexed_files} font file(s) that are no longer in {}. They may \
                 still be syncing. Nothing was changed.",
                path.display()
            ),
        ),
    }
}

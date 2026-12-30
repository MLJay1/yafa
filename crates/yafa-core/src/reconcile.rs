use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use crate::config::{FamilyManifest, YafaState};
use crate::db::{CacheDb, FamilyRecord, FileStamp, IndexedFontFile};
use crate::error::{Result, YafaError};
use crate::ingest::{
    CollisionPolicy, FamilyCollision, IngestNotice, IngestOptions, IngestReport, KnownFonts,
    ingest_with_options, is_junk_path, is_os_junk, sha256_hex,
};
use crate::metadata::parse_font_bytes;
use crate::model::{AxisInfo, FontFormat, LicenseKind, ParsedFontMetadata};
use crate::paths::{YafaPaths, normalize_rel_path};
use crate::state_guard::LibraryProblem;

/// Folder inside `inbox/` that receives everything yafa could not import. Never scanned.
pub const SKIPPED_DIR_NAME: &str = "_skipped";

/// Summary of work performed during [`reconcile_startup`].
#[derive(Debug, Default, Clone)]
pub struct ReconcileReport {
    pub ingested_files: Vec<PathBuf>,
    pub ingested_families: BTreeSet<String>,
    pub indexed_new_or_updated: usize,
    pub unchanged_skipped: usize,
    pub removed_files: Vec<String>,
    pub removed_families: Vec<String>,
    /// `active` entries whose fonts are currently not in the library. They stay in `yafa.toml`.
    pub missing_active_entries: Vec<String>,
    pub duplicates_skipped: usize,
    pub collisions: Vec<FamilyCollision>,
    pub notices: Vec<IngestNotice>,
    pub state_modified: bool,
    /// Things the user should know about; none of them stopped reconciliation.
    pub issues: Vec<LibraryIssue>,
    /// Set when nothing was changed because the library looks unavailable.
    pub problem: Option<LibraryProblem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueSeverity {
    Info,
    Warning,
}

/// A user-facing note about a single file, archive or family.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryIssue {
    pub severity: IssueSeverity,
    pub subject: String,
    pub detail: String,
    /// It is about something that has happened, so the next look at the library won't find it
    /// again. Other notes disappear once what they are about is solved.
    pub is_event: bool,
}

impl LibraryIssue {
    pub fn info(subject: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            severity: IssueSeverity::Info,
            subject: subject.into(),
            detail: detail.into(),
            is_event: false,
        }
    }

    pub fn warning(subject: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            severity: IssueSeverity::Warning,
            ..Self::info(subject, detail)
        }
    }

    pub fn as_event(self) -> Self {
        Self {
            is_event: true,
            ..self
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ReconcileOptions {
    pub collision_policy: CollisionPolicy,
    /// The user confirmed that an empty `library/` is intended.
    pub allow_empty_library: bool,
}

/// [`reconcile_library`] with default options apart from the collision policy.
pub fn reconcile_startup(
    paths: &YafaPaths,
    db: &mut CacheDb,
    state: &mut YafaState,
    collision_policy: CollisionPolicy,
) -> Result<ReconcileReport> {
    reconcile_library(
        paths,
        db,
        state,
        ReconcileOptions {
            collision_policy,
            allow_empty_library: false,
        },
    )
}

/// Runs startup reconciliation:
/// 1. Auto-ingests items in `YafaFonts/inbox/`.
/// 2. Auto-ingests loose font/archive files sitting directly in `YafaFonts/library/`.
/// 3. Performs a fast `(path, size, mtime)` diff against SQLite for the fonts and the
///    `family.toml` in `library/<family-slug>/`.
/// 4. Removes deleted files/families from SQLite.
///
/// A problem with one file or family is reported in `issues` and never stops the rest.
/// If the library looks unavailable, nothing is changed and `problem` is set.
pub fn reconcile_library(
    paths: &YafaPaths,
    db: &mut CacheDb,
    state: &mut YafaState,
    options: ReconcileOptions,
) -> Result<ReconcileReport> {
    paths.ensure_dirs()?;

    let mut report = ReconcileReport::default();

    let existing_fingerprints = db.get_file_fingerprints()?;
    let indexed_files = existing_fingerprints.len();
    if indexed_files > 0 && !options.allow_empty_library && !has_family_dirs(&paths.library)? {
        report.problem = Some(LibraryProblem::LibraryEmpty {
            path: paths.library.clone(),
            indexed_files,
        });
        return Ok(report);
    }

    let mut known_fonts = KnownFonts::new();
    for (rel_path, fp) in &existing_fingerprints {
        known_fonts
            .entry(fp.sha256.clone())
            .or_default()
            .push(paths.library.join(rel_path));
    }

    let convert_woff2 = state.preferences.convert_woff2_on_import;

    // 1. Auto-ingest `inbox/`.
    ingest_top_level_entries(
        &paths.inbox,
        false,
        paths,
        &mut known_fonts,
        options.collision_policy,
        convert_woff2,
        &mut report,
    )?;

    // 2. Auto-ingest loose files dropped directly in `library/`.
    ingest_top_level_entries(
        &paths.library,
        true,
        paths,
        &mut known_fonts,
        options.collision_policy,
        convert_woff2,
        &mut report,
    )?;

    // 3. Fast `(path, size, mtime)` scan of `library/<family-slug>/*`.
    let mut seen_rel_paths: HashSet<String> = HashSet::new();
    let mut populated_families: BTreeSet<String> = BTreeSet::new();
    let mut dirty_families: BTreeSet<String> = BTreeSet::new();
    let manifest_stamps = db.manifest_stamps()?;
    let mut new_manifest_stamps: BTreeMap<String, FileStamp> = BTreeMap::new();
    let mut new_files: Vec<(IndexedFontFile, ParsedFontMetadata)> = Vec::new();

    for entry in fs::read_dir(&paths.library).map_err(|e| YafaError::io(&paths.library, e))? {
        let entry = entry.map_err(|e| YafaError::io(&paths.library, e))?;
        let family_dir = entry.path();
        if !family_dir.is_dir() {
            continue;
        }
        let Some(slug) = family_dir
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
        else {
            continue;
        };
        if is_junk_path(Path::new(&slug)) {
            continue;
        }

        let mut family_has_font = false;
        let mut family_meta_sample = None;

        let entries: Vec<PathBuf> = match fs::read_dir(&family_dir)
            .and_then(|entries| entries.map(|e| e.map(|e| e.path())).collect())
        {
            Ok(entries) => entries,
            Err(err) => {
                // Unreadable is not deleted: keep what the index already knows.
                let prefix = format!("{slug}/");
                let known = existing_fingerprints
                    .keys()
                    .filter(|rel| rel.starts_with(&prefix));
                for rel in known {
                    seen_rel_paths.insert(rel.clone());
                    populated_families.insert(slug.clone());
                }
                report.issues.push(LibraryIssue::warning(
                    slug,
                    format!("The folder could not be read: {err}"),
                ));
                continue;
            }
        };

        for path in entries {
            if !path.is_file() {
                continue;
            }
            let Some(file_name) = path.file_name() else {
                continue;
            };
            if is_junk_path(Path::new(file_name)) {
                continue;
            }

            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if !FontFormat::is_supported_font_extension(&ext) {
                continue;
            }

            let rel_path_buf = path.strip_prefix(&paths.library).unwrap_or(&path);
            let rel_path = normalize_rel_path(rel_path_buf);
            let filename = path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();

            let mut keep_indexed = |err: std::io::Error| {
                report.issues.push(LibraryIssue::warning(
                    rel_path.clone(),
                    format!("The font file could not be read: {err}"),
                ));
                let known = existing_fingerprints.contains_key(&rel_path);
                if known {
                    seen_rel_paths.insert(rel_path.clone());
                }
                known
            };

            let stamp = match fs::metadata(&path) {
                Ok(meta) => FileStamp::of(&meta),
                Err(err) => {
                    family_has_font |= keep_indexed(err);
                    continue;
                }
            };
            if existing_fingerprints
                .get(&rel_path)
                .is_some_and(|known| known.stamp == stamp)
            {
                seen_rel_paths.insert(rel_path);
                family_has_font = true;
                report.unchanged_skipped += 1;
                continue;
            }

            let bytes = match fs::read(&path) {
                Ok(bytes) => bytes,
                Err(err) => {
                    family_has_font |= keep_indexed(err);
                    continue;
                }
            };
            let faces = match parse_font_bytes(&bytes) {
                Ok(f) => f,
                Err(err) => {
                    report.issues.push(LibraryIssue::warning(
                        rel_path.clone(),
                        format!("Not a readable font: {err}"),
                    ));
                    report.notices.push(IngestNotice::CorruptFontSkipped {
                        path: rel_path,
                        reason: err.to_string(),
                    });
                    continue;
                }
            };

            let Some(face) = faces.into_iter().next() else {
                continue;
            };
            if family_meta_sample.is_none() {
                family_meta_sample = Some(face.clone());
            }

            let sha256 = sha256_hex(&bytes);
            let indexed = IndexedFontFile {
                rel_path: rel_path.clone(),
                family_slug: slug.clone(),
                filename,
                size: stamp.size,
                mtime_secs: stamp.mtime_secs,
                mtime_nanos: stamp.mtime_nanos,
                sha256,
                format: face.format,
                subfamily: face.subfamily_name.clone(),
                full_name: face.full_name.clone(),
                postscript_name: face.postscript_name.clone(),
                weight: face.weight,
                width: face.width,
                style: face.style,
                is_variable: face.is_variable,
                axes: face.axes.clone(),
                scripts: face.scripts.clone(),
            };

            new_files.push((indexed, face));
            seen_rel_paths.insert(rel_path);
            family_has_font = true;
            dirty_families.insert(slug.clone());
            report.indexed_new_or_updated += 1;
        }

        if family_has_font {
            populated_families.insert(slug.clone());
            let manifest_path = paths.family_manifest(&slug);
            // One that is there but can't be read may still hold the user's details.
            let is_missing = fs::symlink_metadata(&manifest_path)
                .is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound);
            if is_missing {
                let sample = match family_meta_sample {
                    Some(m) => Some(m),
                    None => db.list_family_files(&slug)?.first().and_then(|f| {
                        let full = paths.library.join(&f.rel_path);
                        fs::read(full)
                            .ok()
                            .and_then(|b| parse_font_bytes(&b).ok())
                            .and_then(|v| v.into_iter().next())
                    }),
                };
                if let Some(meta) = sample {
                    let manifest = FamilyManifest::from_metadata(
                        slug.clone(),
                        &meta,
                        Some("local".to_string()),
                        LicenseKind::Unknown,
                        None,
                    );
                    if let Err(err) = manifest.save(&manifest_path) {
                        report.issues.push(LibraryIssue::warning(
                            slug.clone(),
                            format!("family.toml could not be saved: {err}"),
                        ));
                    }
                }
            }
            // Edits to `family.toml` count as changes too.
            if let Ok(meta) = fs::metadata(&manifest_path) {
                let stamp = FileStamp::of(&meta);
                if manifest_stamps.get(&slug) != Some(&stamp) {
                    new_manifest_stamps.insert(slug.clone(), stamp);
                    dirty_families.insert(slug);
                }
            }
        }
    }

    // 4. Remove deleted files from SQLite and track affected families.
    let removed_files: Vec<String> = existing_fingerprints
        .keys()
        .filter(|rel| !seen_rel_paths.contains(*rel))
        .cloned()
        .collect();

    for rel in &removed_files {
        if let Some((slug, _)) = rel.split_once('/') {
            dirty_families.insert(slug.to_string());
        }
    }

    // Mark families dirty whenever their custom tags in `yafa.toml` differ from what was
    // last indexed (covering additions, edits, and removals without re-indexing unchanged ones).
    let indexed_custom_tags = db.indexed_custom_tags()?;
    let empty_tags = BTreeSet::new();
    for slug in state.custom_tags.keys().chain(indexed_custom_tags.keys()) {
        if !populated_families.contains(slug) {
            continue;
        }
        let current = state.custom_tags.get(slug).unwrap_or(&empty_tags);
        let indexed = indexed_custom_tags.get(slug).unwrap_or(&empty_tags);
        if current != indexed {
            dirty_families.insert(slug.clone());
        }
    }

    // An index of an older version lacks the scripts of files that have not changed since.
    let mut scripts_to_add = Vec::new();
    for rel in db.files_without_scripts()? {
        // Without the file, the next start tries again.
        if let Ok(bytes) = fs::read(paths.library.join(&rel)) {
            let faces = parse_font_bytes(&bytes).unwrap_or_default();
            let scripts = faces.into_iter().next().map(|face| face.scripts);
            if let Some((slug, _)) = rel.split_once('/') {
                dirty_families.insert(slug.to_string());
            }
            scripts_to_add.push((rel, scripts.unwrap_or_default()));
        }
    }

    // Everything is written at once, which is much faster than one write per font.
    let issues = &mut report.issues;
    let removed_families = db.batch(|db| {
        for (rel, scripts) in &scripts_to_add {
            db.set_file_scripts(rel, scripts)?;
        }
        let mut updated_families = BTreeSet::new();
        for (file, face) in &new_files {
            // The family row must exist first (foreign key constraint).
            if updated_families.insert(&file.family_slug) && !db.family_exists(&file.family_slug)? {
                db.upsert_family(&placeholder_record(file, face), &file.subfamily)?;
            }
            db.upsert_file(file)?;
        }
        for slug in updated_families {
            db.mark_family_updated(slug)?;
        }

        db.delete_files(&removed_files)?;
        let removed_families = db.prune_empty_families()?;

        for slug in dirty_families
            .iter()
            .filter(|slug| populated_families.contains(*slug))
        {
            let manifest_is_readable = refresh_family_record(paths, db, state, slug, issues)?;
            // An unreadable file is checked and reported again next time.
            if manifest_is_readable && let Some(stamp) = new_manifest_stamps.get(slug) {
                db.set_manifest_stamp(slug, *stamp)?;
            }
        }
        Ok(removed_families)
    })?;
    report.removed_files = removed_files;
    report.removed_families = removed_families;

    // 5. Auto-activate newly ingested families when enabled in preferences.
    if state.preferences.activate_on_install && !report.ingested_families.is_empty() {
        for slug in &report.ingested_families {
            if populated_families.contains(slug) && !state.active.contains_key(slug) {
                state.set_family_active(slug, true);
                report.state_modified = true;
            }
        }
    }

    // 6. Report active entries that cannot be served right now.
    let existing_family_set: HashSet<String> = populated_families.into_iter().collect();
    report.missing_active_entries =
        state.missing_active_entries(&seen_rel_paths, &existing_family_set);

    Ok(report)
}

/// Ingests a single source path (file, archive, or directory) into the library and reports
/// user-facing issues for anything that could not be imported.
///
/// When `settle_in_place` is `true` (for sources inside `inbox/` or loose files in `library/`),
/// fully consumed sources are removed and leftovers/skipped items are moved to `inbox/_skipped/`.
/// Sources with unresolved collisions or write failures are never removed.
///
/// Fonts in `known_fonts` are not added again. It receives those that were.
///
/// When `settle_in_place` is `false` (e.g. external files dragged into the app), `source` is
/// never moved or deleted.
pub fn ingest_and_settle_source(
    source: &Path,
    paths: &YafaPaths,
    known_fonts: &mut KnownFonts,
    options: &IngestOptions<'_>,
    settle_in_place: bool,
) -> Result<(IngestReport, Vec<LibraryIssue>)> {
    let mut issues = Vec::new();
    let subject = source
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| source.display().to_string());

    if settle_in_place
        && source
            .symlink_metadata()
            .is_ok_and(|meta| meta.file_type().is_symlink())
    {
        issues.push(LibraryIssue::warning(
            subject,
            "This is a link. Copy the actual files here to import them.",
        ));
        return Ok((IngestReport::default(), issues));
    }

    let ingested = match ingest_with_options(source, paths, known_fonts, options) {
        Ok(ingested) => ingested,
        Err(YafaError::Zip(err)) => {
            let reason = format!("The archive could not be opened: {err}");
            if settle_in_place {
                set_aside(
                    source,
                    IssueSeverity::Warning,
                    subject,
                    reason,
                    paths,
                    false,
                    &mut issues,
                );
            } else {
                issues.push(LibraryIssue::warning(subject, reason));
            }
            return Ok((IngestReport::default(), issues));
        }
        Err(err) => return Err(err),
    };

    for (sha256, stored_at) in &ingested.installed_hashes {
        let known = known_fonts.entry(sha256.clone()).or_default();
        known.extend(stored_at.iter().cloned());
    }

    if settle_in_place {
        settle_source(source, subject, &ingested, paths, false, &mut issues);
    } else {
        report_unsettled_issues(source, subject, &ingested, &mut issues);
    }

    Ok((ingested, issues))
}

fn has_family_dirs(library: &Path) -> Result<bool> {
    let entries = fs::read_dir(library).map_err(|e| YafaError::io(library, e))?;
    Ok(entries
        .flatten()
        .any(|e| e.path().is_dir() && !is_junk_path(Path::new(&e.file_name()))))
}

fn ingest_top_level_entries(
    dir: &Path,
    files_only: bool,
    paths: &YafaPaths,
    known_fonts: &mut KnownFonts,
    collision_policy: CollisionPolicy,
    convert_woff2: bool,
    report: &mut ReconcileReport,
) -> Result<()> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| YafaError::io(dir, e))? {
        let entry = entry.map_err(|e| YafaError::io(dir, e))?;
        entries.push(entry.path());
    }
    entries.sort();

    for path in entries {
        let Some(name) = path.file_name() else {
            continue;
        };
        if is_junk_path(Path::new(name)) || (!files_only && name == SKIPPED_DIR_NAME) {
            continue;
        }
        let subject = name.to_string_lossy().into_owned();
        if files_only {
            if !path.is_file() {
                continue;
            }
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if ext != "zip"
                && !FontFormat::is_supported_font_extension(&ext)
                && !FontFormat::is_webfont_extension(&ext)
            {
                continue;
            }
        }

        // Deleting an imported source through a link would delete the user's originals.
        if path
            .symlink_metadata()
            .is_ok_and(|meta| meta.file_type().is_symlink())
        {
            report.issues.push(LibraryIssue::warning(
                subject,
                "This is a link. Copy the actual files here to import them.",
            ));
            continue;
        }
        if is_in_use(&path) {
            report.issues.push(LibraryIssue::info(
                subject,
                "Still in use, probably because it is being copied. Refresh to try again.",
            ));
            continue;
        }

        let source_label = if files_only { "local-drop" } else { "inbox" };
        let mut ingested = match ingest_with_options(
            &path,
            paths,
            known_fonts,
            &IngestOptions {
                policy: collision_policy,
                source_label: Some(source_label),
                convert_woff2,
                ..Default::default()
            },
        ) {
            Ok(ingested) => ingested,
            Err(YafaError::Zip(err)) => {
                let reason = format!("The archive could not be opened: {err}");
                set_aside(
                    &path,
                    IssueSeverity::Warning,
                    subject,
                    reason,
                    paths,
                    true,
                    &mut report.issues,
                );
                continue;
            }
            Err(err) => {
                report.issues.push(LibraryIssue::warning(
                    subject,
                    format!("Could not be imported: {err}"),
                ));
                continue;
            }
        };

        for (sha256, stored_at) in std::mem::take(&mut ingested.installed_hashes) {
            known_fonts.entry(sha256).or_default().extend(stored_at);
        }
        settle_source(&path, subject, &ingested, paths, true, &mut report.issues);

        report.ingested_files.extend(ingested.installed_files);
        report.ingested_families.extend(ingested.touched_families);
        report.duplicates_skipped += ingested.duplicates_skipped;
        report.collisions.extend(ingested.collisions);
        report.notices.extend(ingested.notices);
    }

    Ok(())
}

/// Decides what happens to an ingested source. Only files that are verifiably in the library
/// are deleted; everything else stays in place or moves to `inbox/_skipped/`.
fn settle_source(
    path: &Path,
    subject: String,
    ingested: &IngestReport,
    paths: &YafaPaths,
    defer_recent: bool,
    issues: &mut Vec<LibraryIssue>,
) {
    for notice in &ingested.notices {
        if let IngestNotice::ManifestUnreadable {
            family_slug,
            reason,
        } = notice
        {
            issues.push(LibraryIssue::warning(
                family_slug.clone(),
                format!("family.toml could not be updated: {reason}"),
            ));
        }
    }

    if let Some(reason) = ingested.write_failure() {
        issues.push(LibraryIssue::warning(
            subject,
            format!("Could not be saved to the library, so it stays where it is: {reason}"),
        ));
        return;
    }
    if !ingested.collisions.is_empty() {
        issues.push(LibraryIssue::warning(
            subject,
            format!(
                "The library already has a different version of {}. Both are unchanged.",
                summarize_names(ingested.collisions.iter().filter_map(|c| {
                    Some(c.target_path.file_name()?.to_string_lossy().into_owned())
                }))
            ),
        ));
        return;
    }

    if path.is_dir() {
        for rel in &ingested.consumed {
            let _ = fs::remove_file(path.join(rel));
        }
        remove_empty_tree(path);
        if !path.exists() {
            return;
        }
    } else if ingested.leftovers.is_empty() {
        if let Err(err) = fs::remove_file(path) {
            issues.push(LibraryIssue::info(
                subject,
                format!("Imported, but the original could not be removed: {err}"),
            ));
        }
        return;
    }

    let severity = if ingested.consumed.is_empty() {
        IssueSeverity::Warning
    } else {
        IssueSeverity::Info
    };
    let reason = leftover_reason(path, ingested);
    set_aside(path, severity, subject, reason, paths, defer_recent, issues);
}

/// Reports user-facing issues for an external source that must never be moved or deleted.
fn report_unsettled_issues(
    path: &Path,
    subject: String,
    ingested: &IngestReport,
    issues: &mut Vec<LibraryIssue>,
) {
    for notice in &ingested.notices {
        if let IngestNotice::ManifestUnreadable {
            family_slug,
            reason,
        } = notice
        {
            issues.push(LibraryIssue::warning(
                family_slug.clone(),
                format!("family.toml could not be updated: {reason}"),
            ));
        }
    }

    if let Some(reason) = ingested.write_failure() {
        issues.push(LibraryIssue::warning(
            subject,
            format!("Could not be saved to the library: {reason}"),
        ));
        return;
    }
    if !ingested.collisions.is_empty() {
        issues.push(LibraryIssue::warning(
            subject,
            format!(
                "The library already has a different version of {}. Both are unchanged.",
                summarize_names(ingested.collisions.iter().filter_map(|c| {
                    Some(c.target_path.file_name()?.to_string_lossy().into_owned())
                }))
            ),
        ));
        return;
    }

    if !ingested.leftovers.is_empty() {
        let severity = if ingested.consumed.is_empty() {
            IssueSeverity::Warning
        } else {
            IssueSeverity::Info
        };
        issues.push(LibraryIssue {
            severity,
            subject,
            detail: leftover_reason(path, ingested),
            is_event: true,
        });
    }
}

/// Moves a source yafa could not (fully) import to `inbox/_skipped/` and reports why.
fn set_aside(
    path: &Path,
    severity: IssueSeverity,
    subject: String,
    reason: String,
    paths: &YafaPaths,
    defer_recent: bool,
    issues: &mut Vec<LibraryIssue>,
) {
    if defer_recent && recently_modified(path) {
        issues.push(LibraryIssue::info(
            subject,
            format!(
                "{reason} It was changed just now, so it stays in place until the next refresh."
            ),
        ));
        return;
    }

    let moved = move_to_skipped(path, paths);
    let is_event = moved.is_ok();
    let detail = match moved {
        Ok(()) => format!("{reason} Moved to inbox/{SKIPPED_DIR_NAME}."),
        Err(err) => format!("{reason} It stays in place because moving it failed: {err}"),
    };
    issues.push(LibraryIssue {
        severity,
        subject,
        detail,
        is_event,
    });
}

fn move_to_skipped(path: &Path, paths: &YafaPaths) -> std::io::Result<()> {
    let dir = paths.inbox.join(SKIPPED_DIR_NAME);
    fs::create_dir_all(&dir)?;

    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let mut target = dir.join(format!("{stem}{ext}"));
    let mut n = 2;
    while target.symlink_metadata().is_ok() {
        target = dir.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    fs::rename(path, target)
}

fn leftover_reason(path: &Path, ingested: &IngestReport) -> String {
    if path.is_file() && ingested.leftovers.len() == 1 && ingested.consumed.is_empty() {
        for notice in &ingested.notices {
            match notice {
                IngestNotice::WebfontSkipped { .. } => {
                    return "Web fonts (.woff, .woff2) can't be installed.".into();
                }
                IngestNotice::CorruptFontSkipped { reason, .. } => {
                    return format!("Not a readable font: {reason}.");
                }
                IngestNotice::UnreadableSkipped { reason, .. } => {
                    return format!("Could not be read: {reason}.");
                }
                IngestNotice::UnsafeArchivePathSkipped { .. } => {
                    return "Contains an unsafe archive path and was skipped.".into();
                }
                _ => {}
            }
        }
    }
    let names = summarize_names(ingested.leftovers.iter().cloned());
    match ingested.installed_files.len() {
        0 if ingested.duplicates_skipped > 0 => {
            format!("The fonts are already in the library. Not imported: {names}.")
        }
        0 => format!("No installable fonts found. Not imported: {names}."),
        n => format!("Imported {n} font file(s). Not imported: {names}."),
    }
}

fn summarize_names(names: impl Iterator<Item = String>) -> String {
    let names: Vec<String> = names.collect();
    let shown = names.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
    match names.len().saturating_sub(3) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

/// Deletes OS junk and empty folders below (and including) `dir`; keeps everything else.
fn remove_empty_tree(dir: &Path) {
    for entry in WalkDir::new(dir)
        .follow_links(false)
        .contents_first(true)
        .into_iter()
        .flatten()
    {
        let path = entry.path();
        if entry.file_type().is_dir() {
            // Fails on non-empty folders, which is exactly what should be kept.
            let _ = fs::remove_dir(path);
        } else if is_os_junk(path.strip_prefix(dir).unwrap_or(path)) {
            let _ = fs::remove_file(path);
        }
    }
}

/// Returns `true` while another program has the file (or a file in the folder) open,
/// e.g. Explorer or a browser still writing it.
#[cfg(windows)]
fn is_in_use(path: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    const ERROR_SHARING_VIOLATION: i32 = 32;
    const ERROR_LOCK_VIOLATION: i32 = 33;

    WalkDir::new(path)
        .follow_links(false)
        .into_iter()
        .flatten()
        .filter(|entry| entry.file_type().is_file())
        .any(|entry| {
            fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(entry.path())
                .is_err_and(|err| {
                    matches!(
                        err.raw_os_error(),
                        Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)
                    )
                })
        })
}

/// Other platforms have no mandatory locks; [`recently_modified`] covers unfinished copies.
#[cfg(not(windows))]
fn is_in_use(_path: &Path) -> bool {
    false
}

#[cfg(windows)]
fn recently_modified(_path: &Path) -> bool {
    false
}

#[cfg(not(windows))]
fn recently_modified(path: &Path) -> bool {
    const SETTLE_TIME: std::time::Duration = std::time::Duration::from_secs(10);
    WalkDir::new(path)
        .follow_links(false)
        .into_iter()
        .flatten()
        .filter(|entry| entry.file_type().is_file())
        .filter_map(|entry| entry.metadata().ok()?.modified().ok())
        .any(|modified| modified.elapsed().is_ok_and(|age| age < SETTLE_TIME))
}

/// Stands in until [`refresh_family_record`] has read the whole family.
fn placeholder_record(file: &IndexedFontFile, face: &ParsedFontMetadata) -> FamilyRecord {
    FamilyRecord {
        slug: file.family_slug.clone(),
        name: face.family_name.clone(),
        designer: face.designer.clone(),
        foundry: face.manufacturer.clone(),
        source: None,
        source_font: None,
        source_url: face.license_url.clone(),
        license: LicenseKind::Unknown,
        license_text_file: None,
        notes: None,
        is_variable: face.is_variable,
        style_count: 1,
        tags: BTreeSet::new(),
        axes: face.axes.clone(),
        scripts: face.scripts.clone(),
    }
}

/// Rebuilds the index entry of a family from its files and `family.toml`.
/// Returns `false` if `family.toml` exists but can't be read.
fn refresh_family_record(
    paths: &YafaPaths,
    db: &mut CacheDb,
    state: &YafaState,
    slug: &str,
    issues: &mut Vec<LibraryIssue>,
) -> Result<bool> {
    let files = db.list_family_files(slug)?;
    if files.is_empty() {
        return Ok(true);
    }

    let mut manifest_is_readable = true;
    let manifest_path = paths.family_manifest(slug);
    let manifest = match FamilyManifest::load_optional(&manifest_path) {
        Ok(manifest) => manifest,
        Err(err) => {
            manifest_is_readable = false;
            issues.push(LibraryIssue::warning(
                slug,
                format!("family.toml can't be read, so its details are not updated: {err}"),
            ));
            // Fall back to what was indexed last instead of dropping name, license and source.
            db.get_family_detail(slug)?.map(|detail| FamilyManifest {
                schema_version: 1,
                slug: slug.to_string(),
                name: detail.family.name,
                source: detail.family.source,
                source_font: detail.family.source_font,
                source_version: None,
                source_url: detail.family.source_url,
                designer: detail.family.designer,
                foundry: detail.family.foundry,
                license: detail.family.license,
                license_text_file: detail.family.license_text_file,
                notes: detail.family.notes,
                details_edited: false,
                tags: detail.family.tags,
            })
        }
    };

    let mut tags = manifest
        .as_ref()
        .map(|m| m.tags.clone())
        .unwrap_or_default();
    if let Some(custom) = state.custom_tags.get(slug) {
        tags.extend(custom.iter().cloned());
    }

    let is_variable = files.iter().any(|f| f.is_variable);
    let axes: Vec<AxisInfo> = files
        .iter()
        .find(|f| !f.axes.is_empty())
        .map(|f| f.axes.clone())
        .unwrap_or_default();

    let subfamilies_text = files
        .iter()
        .map(|f| f.subfamily.as_str())
        .collect::<Vec<_>>()
        .join(" ");

    let name = manifest
        .as_ref()
        .map(|m| m.name.clone())
        .unwrap_or_else(|| slug.to_string());

    let record = FamilyRecord {
        slug: slug.to_string(),
        name,
        designer: manifest.as_ref().and_then(|m| m.designer.clone()),
        foundry: manifest.as_ref().and_then(|m| m.foundry.clone()),
        source: manifest.as_ref().and_then(|m| m.source.clone()),
        source_font: manifest.as_ref().and_then(|m| m.source_font.clone()),
        source_url: manifest.as_ref().and_then(|m| m.source_url.clone()),
        license: manifest
            .as_ref()
            .map(|m| m.license)
            .unwrap_or(LicenseKind::Unknown),
        license_text_file: manifest.as_ref().and_then(|m| m.license_text_file.clone()),
        notes: manifest.as_ref().and_then(|m| m.notes.clone()),
        is_variable,
        style_count: files.len(),
        tags,
        axes,
        scripts: files.iter().flat_map(|f| f.scripts.clone()).collect(),
    };

    db.upsert_family(&record, &subfamilies_text)?;
    db.set_indexed_custom_tags(slug, state.custom_tags.get(slug))?;
    Ok(manifest_is_readable)
}

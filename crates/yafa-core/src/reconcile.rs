use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::config::{FamilyManifest, YafaState};
use crate::db::{CacheDb, FamilyRecord, IndexedFontFile};
use crate::error::{Result, YafaError};
use crate::ingest::{
    CollisionPolicy, FamilyCollision, IngestNotice, ingest_path, is_junk_path, sha256_hex,
};
use crate::metadata::parse_font_bytes;
use crate::model::{AxisInfo, FontFormat, LicenseKind};
use crate::paths::{YafaPaths, normalize_rel_path};

/// Summary of work performed during [`reconcile_startup`].
#[derive(Debug, Default, Clone)]
pub struct ReconcileReport {
    pub ingested_files: Vec<PathBuf>,
    pub ingested_families: BTreeSet<String>,
    pub indexed_new_or_updated: usize,
    pub unchanged_skipped: usize,
    pub removed_files: Vec<String>,
    pub removed_families: Vec<String>,
    pub removed_active_entries: Vec<String>,
    pub duplicates_skipped: usize,
    pub collisions: Vec<FamilyCollision>,
    pub notices: Vec<IngestNotice>,
    pub state_modified: bool,
}

/// Runs startup reconciliation:
/// 1. Auto-ingests items in `YafaFonts/inbox/`.
/// 2. Auto-ingests loose font/archive files sitting directly in `YafaFonts/library/`.
/// 3. Performs a fast `(path, size, mtime)` diff against SQLite for `library/<family-slug>/`.
/// 4. Removes deleted files/families from SQLite and cleans stale `yafa.toml` `active` entries.
pub fn reconcile_startup(
    paths: &YafaPaths,
    db: &mut CacheDb,
    state: &mut YafaState,
    collision_policy: CollisionPolicy,
) -> Result<ReconcileReport> {
    paths.ensure_dirs()?;

    let mut report = ReconcileReport::default();
    let mut known_sha256 = db.all_known_sha256()?;

    // 1. Auto-ingest `inbox/`.
    ingest_top_level_entries(
        &paths.inbox,
        false,
        paths,
        &mut known_sha256,
        collision_policy,
        &mut report,
    )?;

    // 2. Auto-ingest loose files dropped directly in `library/`.
    ingest_top_level_entries(
        &paths.library,
        true,
        paths,
        &mut known_sha256,
        collision_policy,
        &mut report,
    )?;

    // 3. Fast `(path, size, mtime)` scan of `library/<family-slug>/*`.
    let existing_fingerprints = db.get_file_fingerprints()?;
    let mut seen_rel_paths: HashSet<String> = HashSet::new();
    let mut populated_families: BTreeSet<String> = BTreeSet::new();
    let mut dirty_families: BTreeSet<String> = BTreeSet::new();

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

        for file_entry in fs::read_dir(&family_dir).map_err(|e| YafaError::io(&family_dir, e))? {
            let file_entry = file_entry.map_err(|e| YafaError::io(&family_dir, e))?;
            let path = file_entry.path();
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

            let fs_meta = fs::metadata(&path).map_err(|e| YafaError::io(&path, e))?;
            let size = fs_meta.len();
            let (mtime_secs, mtime_nanos) = system_time_to_pair(fs_meta.modified().ok());

            if let Some(fp) = existing_fingerprints.get(&rel_path)
                && fp.size == size
                && fp.mtime_secs == mtime_secs
                && fp.mtime_nanos == mtime_nanos
            {
                seen_rel_paths.insert(rel_path);
                family_has_font = true;
                report.unchanged_skipped += 1;
                continue;
            }

            let bytes = fs::read(&path).map_err(|e| YafaError::io(&path, e))?;
            let faces = match parse_font_bytes(&bytes) {
                Ok(f) => f,
                Err(err) => {
                    report.notices.push(IngestNotice::CorruptFontSkipped {
                        path: rel_path,
                        reason: err.to_string(),
                    });
                    continue;
                }
            };

            let face = &faces[0];
            if family_meta_sample.is_none() {
                family_meta_sample = Some(face.clone());
            }

            let sha256 = sha256_hex(&bytes);
            let indexed = IndexedFontFile {
                rel_path: rel_path.clone(),
                family_slug: slug.clone(),
                filename,
                size,
                mtime_secs,
                mtime_nanos,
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
            };

            // Ensure parent row exists before inserting `local_files` (foreign key constraint).
            if db.get_family_detail(&slug)?.is_none() {
                let placeholder = FamilyRecord {
                    slug: slug.clone(),
                    name: face.family_name.clone(),
                    designer: face.designer.clone(),
                    foundry: face.manufacturer.clone(),
                    source: None,
                    source_url: face.license_url.clone(),
                    license: LicenseKind::Unknown,
                    license_text_file: None,
                    is_variable: face.is_variable,
                    style_count: 1,
                    tags: BTreeSet::new(),
                    axes: face.axes.clone(),
                };
                db.upsert_family(&placeholder, &face.subfamily_name)?;
            }

            db.upsert_file(&indexed)?;
            seen_rel_paths.insert(rel_path);
            family_has_font = true;
            dirty_families.insert(slug.clone());
            report.indexed_new_or_updated += 1;
        }

        if family_has_font {
            populated_families.insert(slug.clone());
            let manifest_path = paths.family_manifest(&slug);
            if !manifest_path.exists() {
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
                    manifest.save(&manifest_path)?;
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

    if !removed_files.is_empty() {
        db.delete_files(&removed_files)?;
        report.removed_files = removed_files;
    }

    // Prune families with zero remaining files.
    let removed_families = db.prune_empty_families()?;
    for slug in &removed_families {
        dirty_families.remove(slug);
    }
    report.removed_families = removed_families;

    // Ensure dirty families (and any families with custom tags in `yafa.toml`) have synced
    // `local_families` + `families_fts` rows.
    for slug in state.custom_tags.keys() {
        if populated_families.contains(slug) {
            dirty_families.insert(slug.clone());
        }
    }
    for slug in dirty_families {
        if populated_families.contains(&slug) {
            refresh_family_record(paths, db, state, &slug)?;
        }
    }

    // 5. Auto-activate newly ingested families when enabled in preferences.
    if state.preferences.activate_on_install && !report.ingested_families.is_empty() {
        for slug in &report.ingested_families {
            if populated_families.contains(slug) && !state.active.contains_key(slug) {
                state.set_family_active(slug, true);
                report.state_modified = true;
            }
        }
    }

    // 6. Clean stale `active` entries from `yafa.toml`.
    let existing_family_set: HashSet<String> = populated_families.into_iter().collect();
    let removed_active = state.remove_missing_files(&seen_rel_paths, &existing_family_set);
    if !removed_active.is_empty() {
        report.state_modified = true;
        report.removed_active_entries = removed_active;
    }

    Ok(report)
}

fn ingest_top_level_entries(
    dir: &Path,
    files_only: bool,
    paths: &YafaPaths,
    known_sha256: &mut HashSet<String>,
    collision_policy: CollisionPolicy,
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
        if is_junk_path(Path::new(name)) {
            continue;
        }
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

        let source_label = if files_only { "local-drop" } else { "inbox" };
        let ingest_report = ingest_path(
            &path,
            paths,
            known_sha256,
            collision_policy,
            Some(source_label),
        )?;

        let had_collisions = !ingest_report.collisions.is_empty();
        report.ingested_files.extend(ingest_report.installed_files);
        report
            .ingested_families
            .extend(ingest_report.touched_families);
        report.duplicates_skipped += ingest_report.duplicates_skipped;
        report.collisions.extend(ingest_report.collisions);
        report.notices.extend(ingest_report.notices);
        known_sha256.extend(ingest_report.installed_sha256);

        // Keep source intact when unresolved Prompt collisions occurred so nothing is lost.
        if !had_collisions {
            if path.is_file() {
                let _ = fs::remove_file(&path);
            } else if path.is_dir() && !files_only {
                let _ = fs::remove_dir_all(&path);
            }
        }
    }

    Ok(())
}

fn refresh_family_record(
    paths: &YafaPaths,
    db: &mut CacheDb,
    state: &YafaState,
    slug: &str,
) -> Result<()> {
    let files = db.list_family_files(slug)?;
    if files.is_empty() {
        return Ok(());
    }

    let manifest_path = paths.family_manifest(slug);
    let manifest = FamilyManifest::load_optional(&manifest_path)?;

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
        source_url: manifest.as_ref().and_then(|m| m.source_url.clone()),
        license: manifest
            .as_ref()
            .map(|m| m.license)
            .unwrap_or(LicenseKind::Unknown),
        license_text_file: manifest.as_ref().and_then(|m| m.license_text_file.clone()),
        is_variable,
        style_count: files.len(),
        tags,
        axes,
    };

    db.upsert_family(&record, &subfamilies_text)?;
    Ok(())
}

fn system_time_to_pair(time: Option<std::time::SystemTime>) -> (i64, u32) {
    let Some(t) = time else {
        return (0, 0);
    };
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => (d.as_secs() as i64, d.subsec_nanos()),
        Err(e) => {
            let d = e.duration();
            (-(d.as_secs() as i64), d.subsec_nanos())
        }
    }
}

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::Path;

use yafa_core::{
    ActiveMode, ActiveSelection, CacheDb, FontFormat, YafaPaths, YafaState, parse_font_file,
};

use crate::error::{OsError, Result};
use crate::types::{ActivationFailure, ActivationTarget, OsFontManager, SyncReport};

/// Attempts to delete previously locked active font copies recorded in `cache.db`'s
/// `pending_cleanup` table. Returns how many entries were cleared.
pub fn process_pending_cleanup(db: &CacheDb) -> Result<usize> {
    let entries = db.list_pending_cleanup()?;
    let mut cleared = 0;

    for raw_path in entries {
        let path = Path::new(&raw_path);
        if !path.exists() {
            db.remove_pending_cleanup(&raw_path)?;
            cleared += 1;
            continue;
        }

        match fs::remove_file(path) {
            Ok(()) => {
                if let Some(parent) = path.parent() {
                    let _ = remove_dir_if_empty(parent);
                }
                db.remove_pending_cleanup(&raw_path)?;
                cleared += 1;
            }
            Err(_) => {
                // Still locked by an open application; retry on next launch.
            }
        }
    }

    Ok(cleared)
}

/// Reconciles OS-active fonts managed by `yafa` to match the declarative `state.active`
/// list in `YafaFonts/yafa.toml`.
///
/// Fails without touching any font if the library folder is unavailable: "no library" must
/// not be read as "no fonts wanted".
pub fn sync_active_fonts(
    manager: &dyn OsFontManager,
    paths: &YafaPaths,
    db: &CacheDb,
    state: &YafaState,
) -> Result<SyncReport> {
    let mut report = SyncReport::default();
    fs::read_dir(&paths.library).map_err(|e| OsError::io(&paths.library, e))?;

    // Resolve desired active `(family_slug, filename)` -> `ActivationTarget`.
    let active_slugs: Vec<&str> = state.active.keys().map(String::as_str).collect();
    let files_by_family = db.list_files_for_families(&active_slugs)?;
    let mut desired: BTreeMap<(String, String), ActivationTarget> = BTreeMap::new();
    for (slug, selection) in &state.active {
        let Some(family_files) = files_by_family.get(slug) else {
            continue;
        };
        let allowed_files: Option<&BTreeSet<String>> = match selection {
            ActiveSelection::Mode(ActiveMode::All) => None,
            ActiveSelection::Files(files) => Some(files),
        };

        for file in family_files {
            if let Some(set) = allowed_files
                && !set.contains(&file.filename)
            {
                continue;
            }

            let source_path = paths.library.join(&file.rel_path);
            if !source_path.is_file() {
                continue;
            }

            let display_name = file
                .full_name
                .clone()
                .or_else(|| Some(format!("{slug} {}", file.subfamily)));
            let key = (slug.clone(), file.filename.clone());
            desired.insert(
                key,
                ActivationTarget {
                    family_slug: slug.clone(),
                    filename: file.filename.clone(),
                    source_path,
                    display_name,
                    format: FontFormat::from_str_lossy(file.format.as_str()),
                },
            );
        }
    }

    // Compare desired state against currently managed OS font files.
    let current_list = manager.list_active_managed()?;
    let current_map: HashMap<(String, String), _> = current_list
        .into_iter()
        .map(|entry| ((entry.family_slug.clone(), entry.filename.clone()), entry))
        .collect();

    // Any file still present on disk ONLY because it was locked during a previous deactivation
    // (listed in `pending_cleanup`) is NOT actually registered in the OS anymore. If the user
    // re-activates it, cancel its pending cleanup and include it in `to_activate`.
    let pending_set: HashSet<String> = db.list_pending_cleanup()?.into_iter().collect();
    let mut reactivated_from_pending: HashSet<(String, String)> = HashSet::new();
    for (key, entry) in &current_map {
        let active_str = entry.active_path.to_string_lossy();
        if desired.contains_key(key) && pending_set.contains(active_str.as_ref()) {
            db.remove_pending_cleanup(active_str.as_ref())?;
            reactivated_from_pending.insert(key.clone());
        }
    }

    report.pending_cleanup_cleared = process_pending_cleanup(db)?;

    // Refresh current_map if pending cleanup deleted stale files.
    let current_map: HashMap<(String, String), _> = if report.pending_cleanup_cleared > 0 {
        manager
            .list_active_managed()?
            .into_iter()
            .map(|entry| ((entry.family_slug.clone(), entry.filename.clone()), entry))
            .collect()
    } else {
        current_map
    };

    let mut to_activate: Vec<ActivationTarget> = Vec::new();
    let mut outdated: Vec<ActivationTarget> = Vec::new();
    for (key, target) in &desired {
        match current_map.get(key) {
            Some(active) if reactivated_from_pending.contains(key) || !active.is_registered => {
                to_activate.push(target.clone());
            }
            Some(active) if !manager.is_up_to_date(target, active) => outdated.push(target.clone()),
            Some(_) => {}
            None => to_activate.push(target.clone()),
        }
    }

    let remaining_pending: HashSet<String> = if pending_set.is_empty() {
        HashSet::new()
    } else {
        db.list_pending_cleanup()?.into_iter().collect()
    };

    let to_deactivate: Vec<(String, String)> = current_map
        .iter()
        .filter(|(key, entry)| {
            !desired.contains_key(*key)
                && !remaining_pending.contains(entry.active_path.to_string_lossy().as_ref())
        })
        .map(|(key, _)| key.clone())
        .collect();

    // Replace copies whose library file changed, but only with a file that is a usable font.
    outdated.retain(|target| match parse_font_file(&target.source_path) {
        Ok(_) => true,
        Err(err) => {
            report.failures.push(failure(
                target,
                format!("the new version can't be used, so the old one stays active ({err})"),
            ));
            false
        }
    });
    let mut any_os_change = false;
    if !outdated.is_empty() {
        let keys: Vec<(String, String)> = outdated
            .iter()
            .map(|t| (t.family_slug.clone(), t.filename.clone()))
            .collect();
        let removed = manager.deactivate_fonts_deferred(&keys)?;
        any_os_change |= !removed.deactivated.is_empty() || !removed.pending_cleanup.is_empty();
        // A copy locked by an open app is still the old version. It is re-registered below
        // and picked up again by the next sync, so it must not be queued for deletion.
        let mut locked = 0;
        for target in &outdated {
            let suffix = Path::new(&target.family_slug).join(&target.filename);
            if removed.pending_cleanup.iter().any(|p| p.ends_with(&suffix)) {
                locked += 1;
                report.failures.push(failure(
                    target,
                    "in use by another app; the new version is activated once that app is closed"
                        .into(),
                ));
            }
        }
        report.updated = outdated.len() - locked;
        report.failures.extend(removed.failed);
        to_activate.extend(outdated);
    }

    if !to_activate.is_empty() {
        let act = manager.activate_fonts_deferred(&to_activate)?;
        any_os_change |= !act.activated.is_empty();
        report.activated = act.activated.len();
        report.failures.extend(act.failed);
    }

    if !to_deactivate.is_empty() {
        let deact = manager.deactivate_fonts_deferred(&to_deactivate)?;
        any_os_change |= !deact.deactivated.is_empty() || !deact.pending_cleanup.is_empty();
        report.deactivated = deact.deactivated.len();
        report.failures.extend(deact.failed);
        for locked in deact.pending_cleanup {
            db.add_pending_cleanup(&locked.to_string_lossy())?;
            report.pending_cleanup_recorded += 1;
        }
    }

    if any_os_change {
        manager.flush_os_cache()?;
    }

    Ok(report)
}

fn failure(target: &ActivationTarget, reason: String) -> ActivationFailure {
    ActivationFailure {
        family_slug: target.family_slug.clone(),
        filename: target.filename.clone(),
        reason,
    }
}

/// Compares two files by content, skipping the read when size and modification time agree.
/// (Copying a file keeps its modification time on Windows.)
pub(crate) fn files_match(a: &Path, b: &Path) -> std::io::Result<bool> {
    let (meta_a, meta_b) = (fs::metadata(a)?, fs::metadata(b)?);
    if meta_a.len() != meta_b.len() {
        return Ok(false);
    }
    if meta_a.modified()? == meta_b.modified()? {
        return Ok(true);
    }
    Ok(fs::read(a)? == fs::read(b)?)
}

pub(crate) fn remove_dir_if_empty(dir: &Path) -> std::io::Result<()> {
    let mut iter = fs::read_dir(dir)?;
    if iter.next().is_none() {
        fs::remove_dir(dir)?;
    }
    Ok(())
}

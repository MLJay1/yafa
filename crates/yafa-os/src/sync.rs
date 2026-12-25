use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::Path;

use yafa_core::{ActiveMode, ActiveSelection, CacheDb, FontFormat, YafaPaths, YafaState};

use crate::error::Result;
use crate::types::{ActivationTarget, OsFontManager, SyncReport};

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
pub fn sync_active_fonts(
    manager: &dyn OsFontManager,
    paths: &YafaPaths,
    db: &CacheDb,
    state: &YafaState,
) -> Result<SyncReport> {
    let mut report = SyncReport::default();

    // Resolve desired active `(family_slug, filename)` -> `ActivationTarget`.
    let mut desired: BTreeMap<(String, String), ActivationTarget> = BTreeMap::new();
    for (slug, selection) in &state.active {
        let family_files = db.list_family_files(slug)?;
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
                    filename: file.filename,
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

    let to_activate: Vec<ActivationTarget> = desired
        .iter()
        .filter(|(key, _)| !current_map.contains_key(*key) || reactivated_from_pending.contains(*key))
        .map(|(_, target)| target.clone())
        .collect();

    let to_deactivate: Vec<(String, String)> = current_map
        .keys()
        .filter(|key| !desired.contains_key(*key))
        .cloned()
        .collect();

    if !to_activate.is_empty() {
        let act = manager.activate_fonts(&to_activate)?;
        report.activated = act.activated.len();
    }

    if !to_deactivate.is_empty() {
        let deact = manager.deactivate_fonts(&to_deactivate)?;
        report.deactivated = deact.deactivated.len();
        for locked in deact.pending_cleanup {
            db.add_pending_cleanup(&locked.to_string_lossy())?;
            report.pending_cleanup_recorded += 1;
        }
    }

    Ok(report)
}

pub(crate) fn remove_dir_if_empty(dir: &Path) -> std::io::Result<()> {
    let mut iter = fs::read_dir(dir)?;
    if iter.next().is_none() {
        fs::remove_dir(dir)?;
    }
    Ok(())
}

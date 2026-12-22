use std::collections::{BTreeMap, BTreeSet, HashMap};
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
    let mut report = SyncReport {
        pending_cleanup_cleared: process_pending_cleanup(db)?,
        ..Default::default()
    };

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

    let to_activate: Vec<ActivationTarget> = desired
        .iter()
        .filter(|(key, _)| !current_map.contains_key(*key))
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

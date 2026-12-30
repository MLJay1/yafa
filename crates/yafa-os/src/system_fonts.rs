use std::collections::HashMap;
use std::fs;

use yafa_core::{CacheDb, FileStamp, SystemFontFile, parse_font_file};

use crate::error::Result;
use crate::types::{OsFontManager, Removal, SystemFontEntry, SystemFontOrigin};

/// Lists the faces of all system fonts, except those yafa activated itself.
///
/// With a `cache`, only files that are new or changed since the last scan are read.
pub fn scan_system_fonts<O: OsFontManager + ?Sized>(
    os: &O,
    mut cache: Option<&mut CacheDb>,
) -> Result<Vec<SystemFontEntry>> {
    let files = os.system_font_files()?;
    // The cache only saves time, so problems with it are not worth reporting.
    let mut known = match &cache {
        Some(db) => db.system_font_files().unwrap_or_default(),
        None => HashMap::new(),
    };
    let mut changed: Vec<(String, SystemFontFile)> = Vec::new();
    let mut fonts = Vec::new();

    for (path, origin) in files {
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        let stamp = FileStamp::of(&meta);
        // Paths that are not valid Unicode have no unambiguous key and are always read.
        let key = path.to_str().map(str::to_owned);
        let cached = key.as_ref().and_then(|key| known.remove(key));
        let faces = match cached {
            Some(file) if file.stamp == stamp => file.faces,
            _ => {
                let mut faces = parse_font_file(&path).unwrap_or_default();
                for face in &mut faces {
                    // Long texts that are never shown for system fonts.
                    face.license = None;
                    face.license_url = None;
                    face.version = None;
                }
                if let Some(key) = key {
                    let faces = faces.clone();
                    changed.push((key, SystemFontFile { stamp, faces }));
                }
                faces
            }
        };
        let removal = match origin {
            SystemFontOrigin::UserInstalled => os.removal_of(&path),
            SystemFontOrigin::OsBundled => Removal::Never,
        };
        fonts.extend(faces.into_iter().map(|face| SystemFontEntry {
            family_name: face.family_name,
            subfamily_name: face.subfamily_name,
            designer: face.designer,
            foundry: face.manufacturer,
            path: path.clone(),
            face_index: face.face_index,
            format: face.format,
            is_variable: face.is_variable,
            axes: face.axes,
            weight: face.weight,
            style: face.style,
            origin,
            removal,
            scripts: face.scripts,
        }));
    }

    if let Some(db) = &mut cache {
        let removed: Vec<String> = known.into_keys().collect();
        let _ = db.update_system_font_files(&changed, &removed);
    }
    Ok(fonts)
}

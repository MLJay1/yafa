//! What the font folders of all systems have in common.

use std::fs;
use std::path::{Path, PathBuf};

use walkdir::WalkDir;
use yafa_core::FontFormat;

use crate::error::{OsError, Result};
use crate::types::ManagedActiveFont;

pub(crate) fn is_font_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(FontFormat::is_supported_font_extension)
}

/// All files in a folder that may be missing, down to `max_depth`. Skips what can't be read.
pub(crate) fn files_in(dir: &Path, max_depth: usize) -> impl Iterator<Item = PathBuf> + use<> {
    WalkDir::new(dir)
        .follow_links(cfg!(not(target_os = "windows")))
        .max_depth(max_depth)
        .into_iter()
        .flatten()
        .filter(|entry| entry.file_type().is_file())
        .map(walkdir::DirEntry::into_path)
}

/// A number for the times of all folders in `roots`, without what is in `excluded`.
#[cfg(any(not(target_os = "windows"), test))]
pub(crate) fn stamp_of_folders(roots: impl IntoIterator<Item = PathBuf>, excluded: &Path) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};

    let mut stamp = DefaultHasher::new();
    for root in roots {
        let folders = WalkDir::new(root)
            .follow_links(true)
            .sort_by_file_name()
            .into_iter()
            .filter_entry(|entry| entry.file_type().is_dir() && entry.path() != excluded);
        for folder in folders.flatten() {
            folder.path().hash(&mut stamp);
            // Windows updates the time in the list of its parent folder late.
            let time = fs::metadata(folder.path()).and_then(|meta| meta.modified());
            time.ok().hash(&mut stamp);
        }
    }
    stamp.finish()
}

/// The entries of yafa's own folder for active fonts, which has a folder for each family.
/// Links count even if the file they lead to is gone.
pub(crate) fn list_managed(
    dir: &Path,
    is_registered: impl Fn(&Path) -> bool,
) -> Result<Vec<ManagedActiveFont>> {
    let mut fonts = Vec::new();
    if !dir.exists() {
        return Ok(fonts);
    }
    for family in fs::read_dir(dir).map_err(|e| OsError::io(dir, e))? {
        let family = family.map_err(|e| OsError::io(dir, e))?;
        let family_dir = family.path();
        if !family_dir.is_dir() {
            continue;
        }
        for file in fs::read_dir(&family_dir).map_err(|e| OsError::io(&family_dir, e))? {
            let file = file.map_err(|e| OsError::io(&family_dir, e))?;
            let active_path = file.path();
            if file.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            fonts.push(ManagedActiveFont {
                family_slug: family.file_name().to_string_lossy().into_owned(),
                filename: file.file_name().to_string_lossy().into_owned(),
                is_registered: is_registered(&active_path),
                active_path,
            });
        }
    }
    Ok(fonts)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::{files_in, is_font_file, list_managed, stamp_of_folders};

    #[test]
    fn fonts_that_come_and_go_change_the_stamp() {
        let dir = TempDir::new().unwrap();
        let yafa = dir.path().join("yafa");
        fs::create_dir_all(dir.path().join("a/b")).unwrap();
        fs::create_dir_all(&yafa).unwrap();
        let stamp = || stamp_of_folders([dir.path().to_path_buf()], &yafa);
        let before = stamp();
        // Some file systems count time in coarse steps.
        std::thread::sleep(std::time::Duration::from_millis(30));
        fs::write(yafa.join("Own.ttf"), "").unwrap();
        assert_eq!(stamp(), before);
        fs::write(dir.path().join("a/b/New.ttf"), "").unwrap();
        let with_font = stamp();
        assert_ne!(with_font, before);
        std::thread::sleep(std::time::Duration::from_millis(30));
        fs::remove_file(dir.path().join("a/b/New.ttf")).unwrap();
        assert_ne!(stamp(), with_font);
    }

    #[test]
    fn lists_the_files_of_each_family() {
        let dir = TempDir::new().unwrap();
        assert!(
            list_managed(&dir.path().join("missing"), |_| true)
                .unwrap()
                .is_empty()
        );

        fs::create_dir_all(dir.path().join("inter/folder")).unwrap();
        fs::write(dir.path().join("inter/Inter.ttf"), "").unwrap();
        fs::write(dir.path().join("Stray.ttf"), "").unwrap();
        let fonts = list_managed(dir.path(), |path| path.ends_with("Inter.ttf")).unwrap();
        assert_eq!(fonts.len(), 1);
        assert_eq!(fonts[0].family_slug, "inter");
        assert_eq!(fonts[0].filename, "Inter.ttf");
        assert!(fonts[0].is_registered);
    }

    #[test]
    fn finds_font_files_down_to_a_depth() {
        let dir = TempDir::new().unwrap();
        fs::create_dir_all(dir.path().join("a/b")).unwrap();
        for name in ["One.TTF", "a/Two.otf", "a/b/Three.ttc", "a/readme.txt"] {
            fs::write(dir.path().join(name), "").unwrap();
        }
        let count = |depth| {
            files_in(dir.path(), depth)
                .filter(|path| is_font_file(path))
                .count()
        };
        assert_eq!(count(2), 2);
        assert_eq!(count(usize::MAX), 3);
        assert_eq!(files_in(&dir.path().join("missing"), 2).count(), 0);
    }
}

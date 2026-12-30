use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

use directories::BaseDirs;

use crate::error::{OsError, Result};
use crate::font_files::{files_in, is_font_file, list_managed, stamp_of_folders};
use crate::sync::remove_dir_if_empty;
use crate::types::{
    ActivationFailure, ActivationReport, ActivationTarget, DeactivationReport, ManagedActiveFont,
    OsFontManager, Removal, SystemFontOrigin, not_removable,
};

/// Linux font activation manager using symlinks under `~/.local/share/fonts/yafa/`
/// and `fc-cache` refreshes.
pub struct LinuxFontManager {
    yafa_fonts_dir: PathBuf,
}

impl LinuxFontManager {
    /// Creates a manager targeting `$XDG_DATA_HOME/fonts/yafa` (or `~/.local/share/fonts/yafa`).
    pub fn new() -> Result<Self> {
        let base = BaseDirs::new()
            .ok_or_else(|| OsError::Config("could not determine XDG data directory".into()))?;
        let yafa_fonts_dir = base.data_local_dir().join("fonts").join("yafa");
        Ok(Self::with_fonts_dir(yafa_fonts_dir))
    }

    /// Creates a manager with an explicit fonts directory (useful for isolated tests).
    pub fn with_fonts_dir(yafa_fonts_dir: PathBuf) -> Self {
        Self { yafa_fonts_dir }
    }

    pub fn yafa_fonts_dir(&self) -> &Path {
        &self.yafa_fonts_dir
    }
}

impl OsFontManager for LinuxFontManager {
    fn activate_fonts(&self, targets: &[ActivationTarget]) -> Result<ActivationReport> {
        let mut report = ActivationReport::default();
        if targets.is_empty() {
            return Ok(report);
        }

        fs::create_dir_all(&self.yafa_fonts_dir)
            .map_err(|e| OsError::io(&self.yafa_fonts_dir, e))?;

        for target in targets {
            let family_dir = self.yafa_fonts_dir.join(&target.family_slug);
            let link_path = family_dir.join(&target.filename);
            if link_path.symlink_metadata().is_ok() {
                report.skipped_already_active += 1;
                continue;
            }

            let abs_source = std::path::absolute(&target.source_path)
                .unwrap_or_else(|_| target.source_path.clone());
            let linked =
                fs::create_dir_all(&family_dir).and_then(|()| symlink(&abs_source, &link_path));
            match linked {
                Ok(()) => report.activated.push(link_path),
                Err(err) => report.failed.push(ActivationFailure {
                    family_slug: target.family_slug.clone(),
                    filename: target.filename.clone(),
                    reason: OsError::io(&link_path, err).to_string(),
                }),
            }
        }

        Ok(report)
    }

    fn deactivate_fonts(&self, targets: &[(String, String)]) -> Result<DeactivationReport> {
        let mut report = DeactivationReport::default();
        if targets.is_empty() {
            return Ok(report);
        }

        for (family_slug, filename) in targets {
            let family_dir = self.yafa_fonts_dir.join(family_slug);
            let link_path = family_dir.join(filename);
            if link_path.symlink_metadata().is_ok() {
                if let Err(err) = fs::remove_file(&link_path) {
                    report.failed.push(ActivationFailure {
                        family_slug: family_slug.clone(),
                        filename: filename.clone(),
                        reason: OsError::io(&link_path, err).to_string(),
                    });
                    continue;
                }
                let _ = remove_dir_if_empty(&family_dir);
                report.deactivated.push(link_path);
            }
        }

        Ok(report)
    }

    fn list_active_managed(&self) -> Result<Vec<ManagedActiveFont>> {
        list_managed(&self.yafa_fonts_dir, |_| true)
    }

    /// Links always show the current library file; only a link to another place is outdated.
    fn is_up_to_date(&self, target: &ActivationTarget, active: &ManagedActiveFont) -> bool {
        let expected =
            std::path::absolute(&target.source_path).unwrap_or_else(|_| target.source_path.clone());
        fs::read_link(&active.active_path).is_ok_and(|to| to == expected)
    }

    fn system_font_files(&self) -> Result<Vec<(PathBuf, SystemFontOrigin)>> {
        // Prefer `fc-list`, fall back to standard font directories if unavailable.
        let listed = Command::new("fc-list")
            .args(["--format=%{file}\n"])
            .output()
            .ok()
            .filter(|output| output.status.success());
        let candidates: Vec<PathBuf> = if let Some(output) = listed {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(|line| PathBuf::from(line.trim()))
                .collect()
        } else {
            let user_fonts = BaseDirs::new().map(|base| base.data_local_dir().join("fonts"));
            ["/usr/share/fonts", "/usr/local/share/fonts"]
                .into_iter()
                .map(PathBuf::from)
                .chain(user_fonts)
                .flat_map(|root| files_in(&root, usize::MAX))
                .collect()
        };

        let mut seen = HashSet::new();
        Ok(candidates
            .into_iter()
            .filter(|path| !path.starts_with(&self.yafa_fonts_dir) && is_font_file(path))
            .filter(|path| seen.insert(path.clone()) && path.is_file())
            .map(|path| {
                let origin = classify_linux_font_origin(&path);
                (path, origin)
            })
            .collect())
    }

    /// A font that comes or goes changes the time of its folder.
    fn system_fonts_stamp(&self) -> Option<u64> {
        let base = BaseDirs::new()?;
        let folders = [
            Some(PathBuf::from("/usr/share/fonts")),
            Some(PathBuf::from("/usr/local/share/fonts")),
            Some(base.home_dir().join(".fonts")),
            self.yafa_fonts_dir.parent().map(Path::to_path_buf),
        ];
        let folders = folders.into_iter().flatten();
        Some(stamp_of_folders(folders, &self.yafa_fonts_dir))
    }

    /// Fonts in the folders of the user. A linked folder, such as one managed by Nix, only looks
    /// as if it was there.
    fn removal_of(&self, path: &Path) -> Removal {
        let Some(folder) = path.parent().and_then(|dir| dir.canonicalize().ok()) else {
            return Removal::Never;
        };
        let data_fonts = self.yafa_fonts_dir.parent().map(Path::to_path_buf);
        let home_fonts = BaseDirs::new().map(|base| base.home_dir().join(".fonts"));
        let is_of_user = !path.starts_with(&self.yafa_fonts_dir)
            && [data_fonts, home_fonts]
                .into_iter()
                .flatten()
                .filter_map(|dir| dir.canonicalize().ok())
                .any(|dir| folder.starts_with(dir));
        if is_of_user {
            Removal::Allowed
        } else {
            Removal::Never
        }
    }

    /// Being in the folder is all it takes to be available.
    fn remove_system_font(
        &self,
        path: &Path,
        trash: &mut dyn FnMut(&Path) -> Result<()>,
    ) -> Result<()> {
        if self.removal_of(path) != Removal::Allowed {
            return Err(not_removable(path));
        }
        trash(path)
    }

    fn flush_os_cache(&self) -> Result<()> {
        match Command::new("fc-cache")
            .arg("-f")
            .arg(&self.yafa_fonts_dir)
            .output()
        {
            Ok(out) if out.status.success() => Ok(()),
            Ok(out) => Err(OsError::Command {
                command: "fc-cache".to_string(),
                message: String::from_utf8_lossy(&out.stderr).trim().to_string(),
            }),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(OsError::io("fc-cache", err)),
        }
    }
}

fn classify_linux_font_origin(path: &Path) -> SystemFontOrigin {
    if path.starts_with("/usr/share/fonts")
        || path.starts_with("/lib/fonts")
        || path.starts_with("/usr/lib/fonts")
        || path.starts_with("/system/fonts")
    {
        SystemFontOrigin::OsBundled
    } else {
        SystemFontOrigin::UserInstalled
    }
}

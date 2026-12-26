use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use directories::BaseDirs;
use walkdir::WalkDir;
use yafa_core::{FontFormat, parse_font_file};

use crate::error::{OsError, Result};
use crate::sync::remove_dir_if_empty;
use crate::types::{
    ActivationFailure, ActivationReport, ActivationTarget, DeactivationReport, ManagedActiveFont,
    OsFontManager, SystemFontEntry, SystemFontOrigin,
};

/// Linux font activation manager using symlinks under `~/.local/share/fonts/yafa/`
/// and debounced `fc-cache` refreshes.
pub struct LinuxFontManager {
    yafa_fonts_dir: PathBuf,
    fc_cache_debounce: Duration,
    last_fc_cache: Mutex<Option<Instant>>,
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
        Self {
            yafa_fonts_dir,
            fc_cache_debounce: Duration::from_millis(500),
            last_fc_cache: Mutex::new(None),
        }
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

            let linked = fs::create_dir_all(&family_dir)
                .and_then(|()| symlink(&target.source_path, &link_path));
            match linked {
                Ok(()) => report.activated.push(link_path),
                Err(err) => report.failed.push(ActivationFailure {
                    family_slug: target.family_slug.clone(),
                    filename: target.filename.clone(),
                    reason: OsError::io(&link_path, err).to_string(),
                }),
            }
        }

        if !report.activated.is_empty() {
            self.flush_os_cache()?;
        }

        Ok(report)
    }

    fn deactivate_fonts(&self, targets: &[(String, String)]) -> Result<DeactivationReport> {
        let mut report = DeactivationReport::default();
        if targets.is_empty() {
            return Ok(report);
        }

        let mut any_changed = false;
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
                any_changed = true;
            }
        }

        if any_changed {
            self.flush_os_cache()?;
        }

        Ok(report)
    }

    fn list_active_managed(&self) -> Result<Vec<ManagedActiveFont>> {
        let mut entries = Vec::new();
        if !self.yafa_fonts_dir.exists() {
            return Ok(entries);
        }

        for fam_entry in
            fs::read_dir(&self.yafa_fonts_dir).map_err(|e| OsError::io(&self.yafa_fonts_dir, e))?
        {
            let fam_entry = fam_entry.map_err(|e| OsError::io(&self.yafa_fonts_dir, e))?;
            let fam_path = fam_entry.path();
            if !fam_path.is_dir() {
                continue;
            }
            let Some(family_slug) = fam_path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
            else {
                continue;
            };

            for file_entry in fs::read_dir(&fam_path).map_err(|e| OsError::io(&fam_path, e))? {
                let file_entry = file_entry.map_err(|e| OsError::io(&fam_path, e))?;
                let active_path = file_entry.path();
                if active_path.symlink_metadata().is_err() {
                    continue;
                }
                let Some(filename) = active_path
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                else {
                    continue;
                };
                entries.push(ManagedActiveFont {
                    family_slug: family_slug.clone(),
                    filename,
                    active_path,
                });
            }
        }

        Ok(entries)
    }

    /// Links always show the current library file; only a link to another place is outdated.
    fn is_up_to_date(&self, target: &ActivationTarget, active: &ManagedActiveFont) -> bool {
        fs::read_link(&active.active_path).is_ok_and(|to| to == target.source_path)
    }

    fn discover_system_fonts(&self) -> Result<Vec<SystemFontEntry>> {
        let excluded = &self.yafa_fonts_dir;
        let mut paths = Vec::new();
        let mut seen = HashSet::new();

        let mut push_path = |path: PathBuf| {
            if path.starts_with(excluded) {
                return;
            }
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if !FontFormat::is_supported_font_extension(&ext) {
                return;
            }
            if seen.insert(path.clone()) && path.is_file() {
                paths.push(path);
            }
        };

        // Prefer `fc-list`, fall back to standard font directories if unavailable.
        if let Ok(output) = Command::new("fc-list")
            .args(["--format=%{file}\n"])
            .output()
            && output.status.success()
        {
            for line in String::from_utf8_lossy(&output.stdout).lines() {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    push_path(PathBuf::from(trimmed));
                }
            }
        } else {
            let mut roots = vec![
                PathBuf::from("/usr/share/fonts"),
                PathBuf::from("/usr/local/share/fonts"),
            ];
            if let Some(base) = BaseDirs::new() {
                roots.push(base.data_local_dir().join("fonts"));
            }
            for root in roots {
                if !root.is_dir() {
                    continue;
                }
                for entry in WalkDir::new(root).follow_links(true) {
                    if let Ok(e) = entry
                        && e.file_type().is_file()
                    {
                        push_path(e.into_path());
                    }
                }
            }
        }

        let mut results = Vec::new();
        for path in paths {
            let Ok(faces) = parse_font_file(&path) else {
                continue;
            };
            let origin = classify_linux_font_origin(&path);
            for face in faces {
                results.push(SystemFontEntry {
                    family_name: face.family_name,
                    subfamily_name: face.subfamily_name,
                    designer: face.designer,
                    foundry: face.manufacturer,
                    path: path.clone(),
                    format: face.format,
                    is_variable: face.is_variable,
                    axes: face.axes,
                    weight: face.weight,
                    style: face.style,
                    origin,
                });
            }
        }

        Ok(results)
    }

    fn flush_os_cache(&self) -> Result<()> {
        let mut last = self.last_fc_cache.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if let Some(prev) = *last
            && now.duration_since(prev) < self.fc_cache_debounce
        {
            return Ok(());
        }
        *last = Some(now);
        drop(last);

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

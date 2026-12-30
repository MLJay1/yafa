use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use yafa_core::{AxisInfo, FontFormat, FontStyle};

use crate::error::{OsError, Result};
use crate::sync::files_match;
use crate::system_fonts::scan_system_fonts;

/// A single local library font file requested to be activated in the OS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivationTarget {
    pub family_slug: String,
    pub filename: String,
    pub source_path: PathBuf,
    pub display_name: Option<String>,
    pub format: FontFormat,
}

/// A font file currently managed/activated by `yafa` in the OS user font folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedActiveFont {
    pub family_slug: String,
    pub filename: String,
    pub active_path: PathBuf,
    /// Whether the OS registry / activation table currently references this file.
    pub is_registered: bool,
}

/// A single font the OS could not activate, deactivate or update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivationFailure {
    pub family_slug: String,
    pub filename: String,
    pub reason: String,
}

/// Summary returned by [`OsFontManager::activate_fonts`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ActivationReport {
    pub activated: Vec<PathBuf>,
    pub skipped_already_active: usize,
    pub failed: Vec<ActivationFailure>,
}

/// Summary returned by [`OsFontManager::deactivate_fonts`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DeactivationReport {
    pub deactivated: Vec<PathBuf>,
    pub pending_cleanup: Vec<PathBuf>,
    pub failed: Vec<ActivationFailure>,
}

/// Summary returned by `sync_active_fonts`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SyncReport {
    pub activated: usize,
    pub deactivated: usize,
    pub pending_cleanup_recorded: usize,
    pub pending_cleanup_cleared: usize,
    /// Active copies replaced because the library file changed.
    pub updated: usize,
    /// Fonts that could not be processed. All other fonts were still synced.
    pub failures: Vec<ActivationFailure>,
}

impl SyncReport {
    /// One-line description of `failures`, or `None` if everything worked.
    pub fn failure_summary(&self) -> Option<String> {
        let first = self.failures.first()?;
        let more = match self.failures.len() - 1 {
            0 => String::new(),
            n => format!(" (and {n} more)"),
        };
        Some(format!("{}: {}{more}", first.filename, first.reason))
    }
}

/// Distinguishes built-in OS fonts from unmanaged fonts installed by the user or third-party apps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SystemFontOrigin {
    /// Built-in font shipped with the operating system (e.g. Windows TrustedInstaller fonts,
    /// Linux distro `/usr/share/fonts`).
    OsBundled,
    /// Pre-existing or unmanaged font installed outside `yafa` by the user or third-party apps
    /// (e.g. Windows per-user Fonts folder or non-OS fonts in `C:\Windows\Fonts`; Linux user/local fonts).
    UserInstalled,
}

impl SystemFontOrigin {
    pub fn label(self) -> &'static str {
        match self {
            Self::OsBundled => "System",
            Self::UserInstalled => "User Installed",
        }
    }
}

/// What it takes to remove a system font.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Removal {
    /// It belongs to the system or to another font manager.
    #[default]
    Never,
    /// It was installed for this user only.
    Allowed,
    /// It was installed for everyone on this computer.
    NeedsAdmin,
}

/// Read-only font discovered from the host OS.
#[derive(Debug, Clone, PartialEq)]
pub struct SystemFontEntry {
    pub family_name: String,
    pub subfamily_name: String,
    pub designer: Option<String>,
    pub foundry: Option<String>,
    pub path: PathBuf,
    pub face_index: u32,
    pub format: FontFormat,
    pub is_variable: bool,
    pub axes: Vec<AxisInfo>,
    pub weight: u16,
    pub style: FontStyle,
    pub origin: SystemFontOrigin,
    pub removal: Removal,
    /// Ids of the writing systems it has letters for.
    pub scripts: BTreeSet<String>,
}

/// Cross-platform OS font activation and read-only system font discovery interface.
pub trait OsFontManager: Send + Sync {
    /// Activates the provided library fonts in the OS user font space.
    /// A font that cannot be activated is listed in `failed` and does not stop the others.
    /// Call [`Self::flush_os_cache`] after the last change.
    fn activate_fonts(&self, targets: &[ActivationTarget]) -> Result<ActivationReport>;

    /// Deactivates the provided `(family_slug, filename)` pairs from the OS user font space.
    /// Call [`Self::flush_os_cache`] after the last change.
    fn deactivate_fonts(&self, targets: &[(String, String)]) -> Result<DeactivationReport>;

    /// Lists all font files currently present under `yafa`'s managed OS activation folder.
    fn list_active_managed(&self) -> Result<Vec<ManagedActiveFont>>;

    /// Returns `false` when the active copy no longer matches the library file.
    /// Must return `true` when the library file cannot be read, so working fonts stay active.
    fn is_up_to_date(&self, target: &ActivationTarget, active: &ManagedActiveFont) -> bool {
        files_match(&target.source_path, &active.active_path).unwrap_or(true)
    }

    /// Lists the font files of the system, without `yafa`'s managed activation folder.
    fn system_font_files(&self) -> Result<Vec<(PathBuf, SystemFontOrigin)>>;

    /// Reads all system fonts. [`scan_system_fonts`] can do this faster with a cache.
    fn discover_system_fonts(&self) -> Result<Vec<SystemFontEntry>> {
        scan_system_fonts(self, None)
    }

    /// Changes whenever fonts were installed or removed without `yafa`. Has to be cheap, because
    /// it is asked for all the time. `None` if that can't be told.
    fn system_fonts_stamp(&self) -> Option<u64> {
        None
    }

    /// What it takes to remove a font that [`Self::system_font_files`] has listed.
    fn removal_of(&self, _path: &Path) -> Removal {
        Removal::Never
    }

    /// Takes a system font away from all apps and hands its file to `trash`. If that fails, the
    /// font is available again as before.
    /// Call [`Self::flush_os_cache`] after the last change.
    fn remove_system_font(
        &self,
        path: &Path,
        _trash: &mut dyn FnMut(&Path) -> Result<()>,
    ) -> Result<()> {
        Err(not_removable(path))
    }

    /// Removes fonts that were installed for everyone, see [`Removal::NeedsAdmin`]. The system
    /// asks the user for permission, and this returns once all is done. What could not be
    /// removed is still there afterwards, as it was before.
    fn remove_for_everyone(&self, paths: &[PathBuf]) -> Result<()> {
        paths
            .first()
            .map_or(Ok(()), |path| Err(not_removable(path)))
    }

    /// Notifies the OS font subsystem of changes (`WM_FONTCHANGE` on Windows, `fc-cache` on Linux).
    fn flush_os_cache(&self) -> Result<()>;
}

pub(crate) fn not_removable(path: &Path) -> OsError {
    OsError::Config(format!(
        "{} was not installed for this user alone",
        path.display()
    ))
}

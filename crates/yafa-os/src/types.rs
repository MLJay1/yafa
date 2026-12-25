use std::path::PathBuf;

use yafa_core::{AxisInfo, FontFormat, FontStyle};

use crate::error::Result;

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
}

/// Summary returned by [`OsFontManager::activate_fonts`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ActivationReport {
    pub activated: Vec<PathBuf>,
    pub skipped_already_active: usize,
}

/// Summary returned by [`OsFontManager::deactivate_fonts`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DeactivationReport {
    pub deactivated: Vec<PathBuf>,
    pub pending_cleanup: Vec<PathBuf>,
}

/// Summary returned by `sync_active_fonts`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SyncReport {
    pub activated: usize,
    pub deactivated: usize,
    pub pending_cleanup_recorded: usize,
    pub pending_cleanup_cleared: usize,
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
            Self::OsBundled => "OS System",
            Self::UserInstalled => "User Installed",
        }
    }
}

/// Read-only font discovered from the host OS.
#[derive(Debug, Clone, PartialEq)]
pub struct SystemFontEntry {
    pub family_name: String,
    pub subfamily_name: String,
    pub designer: Option<String>,
    pub foundry: Option<String>,
    pub path: PathBuf,
    pub format: FontFormat,
    pub is_variable: bool,
    pub axes: Vec<AxisInfo>,
    pub weight: u16,
    pub style: FontStyle,
    pub origin: SystemFontOrigin,
}

/// Cross-platform OS font activation and read-only system font discovery interface.
pub trait OsFontManager: Send + Sync {
    /// Activates the provided library fonts in the OS user font space.
    fn activate_fonts(&self, targets: &[ActivationTarget]) -> Result<ActivationReport>;

    /// Deactivates the provided `(family_slug, filename)` pairs from the OS user font space.
    fn deactivate_fonts(&self, targets: &[(String, String)]) -> Result<DeactivationReport>;

    /// Lists all font files currently present under `yafa`'s managed OS activation folder.
    fn list_active_managed(&self) -> Result<Vec<ManagedActiveFont>>;

    /// Discovers read-only system fonts excluding `yafa`'s managed activation folder.
    fn discover_system_fonts(&self) -> Result<Vec<SystemFontEntry>>;

    /// Notifies the OS font subsystem of changes (`WM_FONTCHANGE` on Windows, `fc-cache` on Linux).
    fn flush_os_cache(&self) -> Result<()>;
}

//! OS font activation, deactivation, and read-only system font discovery for Windows and Linux.

pub mod error;
mod file_manager;
mod font_files;
pub mod graphics;
pub mod open;
pub mod sync;
pub mod system_fonts;
pub mod trash;
pub mod types;
#[cfg(any(target_os = "windows", test))]
mod win_path;
pub mod window;

#[cfg(target_os = "windows")]
mod admin;
#[cfg(target_os = "windows")]
mod registry;
#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(target_os = "linux")]
pub mod linux;

pub use error::{OsError, Result};
pub use file_manager::reveal_in_file_manager;
pub use graphics::display_vulkan_driver;
pub use open::{open_web_url, parse_web_url};
pub use sync::{process_pending_cleanup, sync_active_fonts};
pub use system_fonts::scan_system_fonts;
pub use trash::move_to_trash;
pub use types::{
    ActivationFailure, ActivationReport, ActivationTarget, DeactivationReport, ManagedActiveFont,
    OsFontManager, Removal, SyncReport, SystemFontEntry, SystemFontOrigin,
};
pub use window::{is_on_a_screen, set_cloaked, set_taskbar_icon};

#[cfg(target_os = "windows")]
pub use admin::run_admin_task;
#[cfg(target_os = "windows")]
pub use windows::{
    DEFAULT_FONTS_REG_SUBKEY, WindowsFontManager as PlatformFontManager, WindowsFontManager,
    is_font_family_loaded_in_gdi,
};

#[cfg(target_os = "linux")]
pub use linux::{LinuxFontManager as PlatformFontManager, LinuxFontManager};

/// Yafa never needs administrator rights here.
#[cfg(not(target_os = "windows"))]
pub fn run_admin_task() -> Option<i32> {
    None
}

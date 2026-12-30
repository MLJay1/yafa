use std::fs;
use std::path::{Path, PathBuf};

use directories::{BaseDirs, UserDirs};

use crate::config::AppConfig;
use crate::error::{Result, YafaError};

/// Returns the default OS config file path:
/// - Windows: `%APPDATA%\yafa\config.toml`
/// - Linux: `~/.config/yafa/config.toml`
pub fn default_config_file() -> Result<PathBuf> {
    let base = BaseDirs::new()
        .ok_or_else(|| YafaError::Config("could not determine OS config directory".into()))?;
    Ok(base.config_dir().join("yafa").join("config.toml"))
}

/// Returns the default disposable OS cache directory:
/// - Windows: `%LOCALAPPDATA%\yafa`
/// - Linux: `~/.cache/yafa`
pub fn default_cache_dir() -> Result<PathBuf> {
    let base = BaseDirs::new()
        .ok_or_else(|| YafaError::Config("could not determine OS cache directory".into()))?;
    Ok(base.cache_dir().join("yafa"))
}

/// Returns the default strict user font folder (`~/YafaFonts`).
pub fn default_library_root() -> Result<PathBuf> {
    let base = BaseDirs::new()
        .ok_or_else(|| YafaError::Config("could not determine user home directory".into()))?;
    Ok(base.home_dir().join("YafaFonts"))
}

/// Returns where browsers put their downloads, unless they were told otherwise.
pub fn downloads_folder() -> Option<PathBuf> {
    let dirs = UserDirs::new()?;
    let known = dirs.download_dir().map(Path::to_path_buf);
    Some(known.unwrap_or_else(|| dirs.home_dir().join("Downloads")))
}

/// Resolved filesystem layout for a `yafa` library and its disposable cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YafaPaths {
    pub root: PathBuf,
    pub inbox: PathBuf,
    pub library: PathBuf,
    pub state_file: PathBuf,
    pub cache_dir: PathBuf,
    pub cache_db: PathBuf,
    pub preview_cache_dir: PathBuf,
}

impl YafaPaths {
    /// Builds paths from explicit library root and cache directory roots.
    pub fn from_roots(library_root: PathBuf, cache_dir: PathBuf) -> Self {
        let inbox = library_root.join("inbox");
        let library = library_root.join("library");
        let state_file = library_root.join("yafa.toml");
        let cache_db = cache_dir.join("cache.db");
        let preview_cache_dir = cache_dir.join("preview-cache");

        Self {
            root: library_root,
            inbox,
            library,
            state_file,
            cache_dir,
            cache_db,
            preview_cache_dir,
        }
    }

    /// Builds paths from the user's `AppConfig` and the platform default cache directory.
    pub fn from_app_config(cfg: &AppConfig) -> Result<Self> {
        let cache_dir = default_cache_dir()?;
        Ok(Self::from_roots(cfg.library_path.clone(), cache_dir))
    }

    /// Ensures all required library and cache directories exist on disk.
    pub fn ensure_dirs(&self) -> Result<()> {
        for dir in [
            &self.root,
            &self.inbox,
            &self.library,
            &self.cache_dir,
            &self.preview_cache_dir,
        ] {
            fs::create_dir_all(dir).map_err(|e| YafaError::io(dir, e))?;
        }
        Ok(())
    }

    /// Returns `YafaFonts/library/<slug>`.
    pub fn family_dir(&self, slug: &str) -> PathBuf {
        self.library.join(slug)
    }

    /// Returns `YafaFonts/library/<slug>/family.toml`.
    pub fn family_manifest(&self, slug: &str) -> PathBuf {
        self.family_dir(slug).join("family.toml")
    }
}

/// Normalizes a relative path under `library/` to use forward slashes on all platforms.
pub fn normalize_rel_path(path: &Path) -> String {
    path.components()
        .filter_map(|c| match c {
            std::path::Component::Normal(os) => Some(os.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

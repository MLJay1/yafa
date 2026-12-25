use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static ATOMIC_WRITE_NONCE: AtomicU64 = AtomicU64::new(0);

use serde::{Deserialize, Serialize};

use crate::error::{Result, YafaError};
use crate::model::{FormatPreference, LicenseKind, ParsedFontMetadata, normalize_tag};
use crate::paths::default_library_root;

const CURRENT_SCHEMA_VERSION: u32 = 1;

/// Machine-local pointer configuration stored at:
/// - Windows: `%APPDATA%\yafa\config.toml`
/// - Linux: `~/.config/yafa/config.toml`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppConfig {
    pub library_path: PathBuf,
}

impl AppConfig {
    pub fn default_with_os_paths() -> Result<Self> {
        Ok(Self {
            library_path: default_library_root()?,
        })
    }

    pub fn load(path: &Path) -> Result<Self> {
        read_toml(path)
    }

    pub fn load_or_default(path: &Path) -> Result<Self> {
        if path.exists() {
            Self::load(path)
        } else {
            Self::default_with_os_paths()
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_toml_atomic(path, self)
    }
}

/// Tag representing family-wide activation in `yafa.toml` (`family = "all"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActiveMode {
    All,
}

/// Declarative activation state for a font family in `yafa.toml`.
///
/// Serializes as either:
/// - `my-family = "all"` (all font files in the family active)
/// - `my-family = ["MyFamily-Bold.otf", "MyFamily-Regular.otf"]` (per-weight active)
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ActiveSelection {
    Mode(ActiveMode),
    Files(BTreeSet<String>),
}

impl ActiveSelection {
    pub fn all() -> Self {
        Self::Mode(ActiveMode::All)
    }

    pub fn files(files: impl IntoIterator<Item = String>) -> Self {
        Self::Files(files.into_iter().collect())
    }

    pub fn is_all(&self) -> bool {
        matches!(self, Self::Mode(ActiveMode::All))
    }
}

/// Syncable user preferences stored inside `YafaFonts/yafa.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserPreferences {
    #[serde(default)]
    pub format_preference: FormatPreference,
    #[serde(default = "default_true")]
    pub commercial_safe_only: bool,
    #[serde(default = "default_true")]
    pub activate_on_install: bool,
    #[serde(default = "default_preview_cache_max_mb")]
    pub preview_cache_max_mb: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_text: Option<String>,
    #[serde(default)]
    pub disabled_providers: BTreeSet<String>,
}

fn default_true() -> bool {
    true
}

fn default_preview_cache_max_mb() -> u64 {
    200
}

fn default_schema_version() -> u32 {
    CURRENT_SCHEMA_VERSION
}

impl Default for UserPreferences {
    fn default() -> Self {
        Self {
            format_preference: FormatPreference::default(),
            commercial_safe_only: true,
            activate_on_install: true,
            preview_cache_max_mb: default_preview_cache_max_mb(),
            sample_text: None,
            disabled_providers: BTreeSet::new(),
        }
    }
}

/// Portable declarative library state stored at `YafaFonts/yafa.toml`.
///
/// Machine-specific transient state (such as Windows `pending_cleanup`) lives in
/// disposable `cache.db` so `YafaFonts/` stays 100% portable across OSes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct YafaState {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub preferences: UserPreferences,
    #[serde(default)]
    pub favorites: BTreeSet<String>,
    #[serde(default)]
    pub active: BTreeMap<String, ActiveSelection>,
    #[serde(default)]
    pub collections: BTreeMap<String, BTreeSet<String>>,
    #[serde(default)]
    pub custom_tags: BTreeMap<String, BTreeSet<String>>,
}

impl Default for YafaState {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            preferences: UserPreferences::default(),
            favorites: BTreeSet::new(),
            active: BTreeMap::new(),
            collections: BTreeMap::new(),
            custom_tags: BTreeMap::new(),
        }
    }
}

impl YafaState {
    pub fn load(path: &Path) -> Result<Self> {
        read_toml(path)
    }

    pub fn load_or_default(path: &Path) -> Result<Self> {
        if path.exists() {
            Self::load(path)
        } else {
            Ok(Self::default())
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_toml_atomic(path, self)
    }

    pub fn set_favorite(&mut self, slug: &str, is_favorite: bool) {
        if is_favorite {
            self.favorites.insert(slug.to_string());
        } else {
            self.favorites.remove(slug);
        }
    }

    pub fn add_to_collection(&mut self, collection: &str, slug: &str) {
        self.collections
            .entry(collection.to_string())
            .or_default()
            .insert(slug.to_string());
    }

    pub fn add_custom_tag(&mut self, slug: &str, tag: &str) {
        let normalized = normalize_tag(tag);
        if !normalized.is_empty() {
            self.custom_tags
                .entry(slug.to_string())
                .or_default()
                .insert(normalized);
        }
    }

    pub fn remove_custom_tag(&mut self, slug: &str, tag: &str) {
        let normalized = normalize_tag(tag);
        if let Some(tags) = self.custom_tags.get_mut(slug) {
            tags.remove(&normalized);
            if tags.is_empty() {
                self.custom_tags.remove(slug);
            }
        }
    }

    pub fn set_family_active(&mut self, slug: &str, active: bool) {
        if active {
            self.active.insert(slug.to_string(), ActiveSelection::all());
        } else {
            self.active.remove(slug);
        }
    }

    pub fn set_file_active(&mut self, slug: &str, filename: &str, active: bool) {
        if active {
            match self.active.get_mut(slug) {
                Some(ActiveSelection::Mode(ActiveMode::All)) => {}
                Some(ActiveSelection::Files(files)) => {
                    files.insert(filename.to_string());
                }
                None => {
                    let mut files = BTreeSet::new();
                    files.insert(filename.to_string());
                    self.active
                        .insert(slug.to_string(), ActiveSelection::Files(files));
                }
            }
        } else if let Some(ActiveSelection::Files(files)) = self.active.get_mut(slug) {
            files.remove(filename);
            if files.is_empty() {
                self.active.remove(slug);
            }
        }
    }

    /// Removes `active` entries referencing families or files that no longer exist
    /// under `YafaFonts/library/`.
    ///
    /// `existing_rel_paths` must use forward slashes (`"<family-slug>/<filename>"`).
    /// Returns human-readable descriptions of the removed entries.
    pub fn remove_missing_files(
        &mut self,
        existing_rel_paths: &HashSet<String>,
        existing_families: &HashSet<String>,
    ) -> Vec<String> {
        let mut removed = Vec::new();
        let slugs: Vec<String> = self.active.keys().cloned().collect();

        for slug in slugs {
            if !existing_families.contains(&slug) {
                self.active.remove(&slug);
                removed.push(slug);
                continue;
            }

            if let Some(ActiveSelection::Files(files)) = self.active.get_mut(&slug) {
                let stale_files: Vec<String> = files
                    .iter()
                    .filter(|filename| {
                        let rel = format!("{slug}/{filename}");
                        !existing_rel_paths.contains(&rel)
                    })
                    .cloned()
                    .collect();

                for stale in stale_files {
                    files.remove(&stale);
                    removed.push(format!("{slug}/{stale}"));
                }

                if files.is_empty() {
                    self.active.remove(&slug);
                }
            }
        }

        removed
    }
}

/// Per-family metadata manifest stored at `YafaFonts/library/<family-slug>/family.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FamilyManifest {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub slug: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub designer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub foundry: Option<String>,
    #[serde(default)]
    pub license: LicenseKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license_text_file: Option<String>,
    #[serde(default)]
    pub tags: BTreeSet<String>,
}

impl FamilyManifest {
    pub fn load(path: &Path) -> Result<Self> {
        read_toml(path)
    }

    pub fn load_optional(path: &Path) -> Result<Option<Self>> {
        if path.exists() {
            Ok(Some(Self::load(path)?))
        } else {
            Ok(None)
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_toml_atomic(path, self)
    }

    /// Creates a new manifest from parsed font metadata.
    pub fn from_metadata(
        slug: String,
        meta: &ParsedFontMetadata,
        source: Option<String>,
        license_hint: LicenseKind,
        license_text_file: Option<String>,
    ) -> Self {
        let license = if license_hint != LicenseKind::Unknown {
            license_hint
        } else {
            meta.license
                .as_deref()
                .map(LicenseKind::infer_from_text)
                .unwrap_or(LicenseKind::Unknown)
        };

        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            slug,
            name: meta.family_name.clone(),
            source,
            source_url: meta.license_url.clone(),
            designer: meta.designer.clone(),
            foundry: meta.manufacturer.clone(),
            license,
            license_text_file,
            tags: BTreeSet::new(),
        }
    }

    /// Fills missing fields from newly ingested metadata without overwriting user edits.
    pub fn merge_from_metadata(
        &mut self,
        meta: &ParsedFontMetadata,
        source: Option<&str>,
        license_hint: LicenseKind,
        license_text_file: Option<&str>,
    ) -> bool {
        let mut changed = false;

        if self.name.trim().is_empty() && !meta.family_name.trim().is_empty() {
            self.name = meta.family_name.clone();
            changed = true;
        }
        if self.source.is_none()
            && let Some(src) = source
        {
            self.source = Some(src.to_string());
            changed = true;
        }
        if self.source_url.is_none()
            && let Some(url) = &meta.license_url
        {
            self.source_url = Some(url.clone());
            changed = true;
        }
        if self.designer.is_none()
            && let Some(designer) = &meta.designer
        {
            self.designer = Some(designer.clone());
            changed = true;
        }
        if self.foundry.is_none()
            && let Some(foundry) = &meta.manufacturer
        {
            self.foundry = Some(foundry.clone());
            changed = true;
        }
        if self.license == LicenseKind::Unknown {
            let inferred = if license_hint != LicenseKind::Unknown {
                license_hint
            } else {
                meta.license
                    .as_deref()
                    .map(LicenseKind::infer_from_text)
                    .unwrap_or(LicenseKind::Unknown)
            };
            if inferred != LicenseKind::Unknown {
                self.license = inferred;
                changed = true;
            }
        }
        if self.license_text_file.is_none()
            && let Some(lic_file) = license_text_file
        {
            self.license_text_file = Some(lic_file.to_string());
            changed = true;
        }

        changed
    }
}

fn read_toml<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    let contents = fs::read_to_string(path).map_err(|e| YafaError::io(path, e))?;
    toml::from_str(&contents).map_err(|source| YafaError::TomlDeserialize {
        path: path.to_path_buf(),
        source,
    })
}

fn write_toml_atomic<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let rendered = toml::to_string_pretty(value)?;
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| YafaError::io(parent, e))?;

    let filename = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "config.toml".to_string());
    let nonce = ATOMIC_WRITE_NONCE.fetch_add(1, Ordering::Relaxed);
    let tmp_path = parent.join(format!(
        ".{filename}.tmp-{}-{nonce}",
        std::process::id()
    ));

    fs::write(&tmp_path, rendered.as_bytes()).map_err(|e| YafaError::io(&tmp_path, e))?;
    if let Err(err) = fs::rename(&tmp_path, path) {
        // On Windows, a concurrent reader (or antivirus scan) can momentarily block rename;
        // clean up temp file and surface error cleanly if replacement still fails.
        let _ = fs::remove_file(&tmp_path);
        return Err(YafaError::io(path, err));
    }

    Ok(())
}

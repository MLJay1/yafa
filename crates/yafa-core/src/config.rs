use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};

use crate::db::FamilySummary;
use crate::error::{Result, YafaError};
use crate::fsutil::write_atomic;
use crate::license::is_license_page;
use crate::model::{
    FormatPreference, LicenseKind, NerdFontVariant, ParsedFontMetadata, PreviewAlignment,
    normalize_tag,
};
use crate::paths::default_library_root;

const CURRENT_SCHEMA_VERSION: u32 = 1;

/// Persisted desktop window dimensions and optional screen position in `config.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowGeometry {
    pub width: u32,
    pub height: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<i32>,
    /// Then the size and position are those the window has when it isn't maximized.
    #[serde(default, skip_serializing_if = "is_false")]
    pub maximized: bool,
}

impl WindowGeometry {
    /// The size of the window when it is opened for the first time.
    pub const DEFAULT: Self = Self {
        width: 1320,
        height: 860,
        x: None,
        y: None,
        maximized: false,
    };

    /// Older versions stored a maximized window as one with the size of the screen, whose
    /// title bar then was partly above the screen. Windows moves other windows never there.
    pub fn repaired(self) -> Self {
        if !self.maximized && self.y.is_some_and(|y| (-12..0).contains(&y)) {
            return Self {
                maximized: true,
                ..Self::DEFAULT
            };
        }
        self
    }
}

/// How buttons, cards and corners look, whatever the colors are. Users know it as the theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Design {
    Standard,
    Fluent,
    Cupertino,
    Soft,
    Swiss,
    Terminal,
    Brutalist,
    #[default]
    #[serde(other)]
    Editorial,
}

impl Design {
    pub const ALL: [Self; 8] = [
        Self::Editorial,
        Self::Standard,
        Self::Fluent,
        Self::Cupertino,
        Self::Soft,
        Self::Swiss,
        Self::Terminal,
        Self::Brutalist,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Editorial => "Editorial",
            Self::Standard => "Standard",
            Self::Fluent => "Fluent",
            Self::Cupertino => "Cupertino",
            Self::Soft => "Soft",
            Self::Swiss => "Swiss",
            Self::Terminal => "Terminal",
            Self::Brutalist => "Brutalist",
        }
    }
}

/// The colors of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppPalette {
    Graphite,
    Midnight,
    Espresso,
    Paper,
    Daylight,
    Blossom,
    Apricot,
    Mint,
    Sky,
    Lavender,
    Dusk,
    /// Also stands in for palettes this version doesn't know, or the whole file couldn't be read.
    #[default]
    #[serde(other)]
    Obsidian,
}

impl AppPalette {
    pub const ALL: [Self; 12] = [
        Self::Obsidian,
        Self::Graphite,
        Self::Midnight,
        Self::Espresso,
        Self::Paper,
        Self::Daylight,
        Self::Blossom,
        Self::Apricot,
        Self::Mint,
        Self::Sky,
        Self::Lavender,
        Self::Dusk,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Obsidian => "Obsidian",
            Self::Graphite => "Graphite",
            Self::Midnight => "Midnight",
            Self::Espresso => "Espresso",
            Self::Paper => "Paper",
            Self::Daylight => "Daylight",
            Self::Blossom => "Blossom",
            Self::Apricot => "Apricot",
            Self::Mint => "Mint",
            Self::Sky => "Sky",
            Self::Lavender => "Lavender",
            Self::Dusk => "Dusk",
        }
    }

    pub fn is_light(self) -> bool {
        match self {
            Self::Obsidian | Self::Graphite | Self::Midnight | Self::Espresso | Self::Dusk => false,
            Self::Paper
            | Self::Daylight
            | Self::Blossom
            | Self::Apricot
            | Self::Mint
            | Self::Sky
            | Self::Lavender => true,
        }
    }
}

/// The picture in the title bar and the taskbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppIcon {
    /// Only the letter, outlined so that it can be seen on any background.
    Letter,
    /// The letter on a black tile.
    DarkTile,
    /// The letter on a cream tile, like the icon of the program file.
    #[default]
    #[serde(other)]
    Tile,
}

impl AppIcon {
    pub const ALL: [Self; 3] = [Self::Tile, Self::DarkTile, Self::Letter];

    pub fn label(self) -> &'static str {
        match self {
            Self::Letter => "Letter",
            Self::Tile => "Tile",
            Self::DarkTile => "Dark tile",
        }
    }
}

/// How the window looks. Stored per computer, because it depends on the display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub design: Design,
    /// Has the name from before there were designs.
    #[serde(rename = "theme")]
    pub palette: AppPalette,
    /// How much the contrast of a palette is raised, from 0 to [`Self::MAX_CONTRAST`].
    pub contrast: u8,
    pub icon: AppIcon,
}

impl Appearance {
    pub const MAX_CONTRAST: u8 = 100;

    /// The contrast from 0 to 1.
    pub fn contrast_amount(self) -> f32 {
        f32::from(self.contrast.min(Self::MAX_CONTRAST)) / f32::from(Self::MAX_CONTRAST)
    }
}

/// How the fonts of a view are arranged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GridLayout {
    /// One line per font.
    List,
    OneColumn,
    ThreeColumns,
    #[default]
    #[serde(other)]
    TwoColumns,
}

impl GridLayout {
    pub const ALL: [Self; 4] = [
        Self::List,
        Self::OneColumn,
        Self::TwoColumns,
        Self::ThreeColumns,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::List => "List",
            Self::OneColumn => "1 col",
            Self::TwoColumns => "2 col",
            Self::ThreeColumns => "3 col",
        }
    }

    pub fn is_list(self) -> bool {
        self == Self::List
    }

    pub fn columns(self) -> usize {
        match self {
            Self::List | Self::OneColumn => 1,
            Self::TwoColumns => 2,
            Self::ThreeColumns => 3,
        }
    }
}

/// The layout of each view. Stored per computer, because it depends on the display.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewLayouts {
    /// For views in which no other layout was chosen.
    pub default: GridLayout,
    /// The layouts chosen by the user, by the name of the view.
    pub views: BTreeMap<String, GridLayout>,
}

impl ViewLayouts {
    pub fn of(&self, view: &str) -> GridLayout {
        self.views.get(view).copied().unwrap_or(self.default)
    }
}

/// What is on display when yafa starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartView {
    BrowseOnline,
    Active,
    System,
    Favorites,
    /// An empty library gives way to the online fonts.
    #[default]
    #[serde(other)]
    MyLibrary,
}

impl StartView {
    /// In the order of the sidebar.
    pub const ALL: [Self; 5] = [
        Self::BrowseOnline,
        Self::MyLibrary,
        Self::Active,
        Self::System,
        Self::Favorites,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::BrowseOnline => "Browse Online",
            Self::MyLibrary => "My Library",
            Self::Active => "Active",
            Self::System => "System",
            Self::Favorites => "Favorites",
        }
    }
}

/// Machine-local pointer configuration stored at:
/// - Windows: `%APPDATA%\yafa\config.toml`
/// - Linux: `~/.config/yafa/config.toml`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppConfig {
    pub library_path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowGeometry>,
    #[serde(default)]
    pub appearance: Appearance,
    #[serde(default)]
    pub layouts: ViewLayouts,
    #[serde(default)]
    pub start_view: StartView,
    #[serde(default)]
    pub app_updates: AppUpdates,
    /// Whether to offer the import of fonts that land in the downloads folder.
    #[serde(default)]
    pub watch_downloads: bool,
}

/// Looking for new versions of Yafa itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppUpdates {
    /// Once a day.
    pub check: bool,
    /// The version whose notice the user has closed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dismissed: Option<String>,
}

impl Default for AppUpdates {
    fn default() -> Self {
        Self {
            check: true,
            dismissed: None,
        }
    }
}

impl AppConfig {
    pub fn default_with_os_paths() -> Result<Self> {
        Ok(Self {
            library_path: default_library_root()?,
            window: None,
            appearance: Appearance::default(),
            layouts: ViewLayouts::default(),
            start_view: StartView::default(),
            app_updates: AppUpdates::default(),
            watch_downloads: false,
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
    /// Asks the online sources of installed fonts for new versions once a day.
    #[serde(default = "default_true")]
    pub check_font_updates: bool,
    #[serde(default = "default_true")]
    pub confirm_uninstall: bool,
    #[serde(default)]
    pub convert_woff2_on_import: bool,
    /// A click on a preview lets the user type in it. Otherwise it selects the font.
    #[serde(default = "default_true")]
    pub edit_previews: bool,
    #[serde(default)]
    pub preview_alignment: PreviewAlignment,
    #[serde(default = "default_preview_cache_max_mb")]
    pub preview_cache_max_mb: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_text: Option<String>,
    /// Text color of previews, instead of the one of the palette.
    #[serde(default, with = "hex_color", skip_serializing_if = "Option::is_none")]
    pub preview_fg: Option<[u8; 4]>,
    /// Background of previews, instead of the one of the palette.
    #[serde(default, with = "hex_color", skip_serializing_if = "Option::is_none")]
    pub preview_bg: Option<[u8; 4]>,
    #[serde(default)]
    pub disabled_providers: BTreeSet<String>,
    /// Nerd Fonts builds to install in addition to the standard one.
    #[serde(default)]
    pub nerd_font_extras: BTreeSet<NerdFontVariant>,
    /// Keyboard shortcuts the user has changed, such as `undo = "Ctrl+Z"`.
    #[serde(
        default,
        deserialize_with = "texts_only",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub shortcuts: BTreeMap<String, String>,
}

/// Leaves out what isn't a text, or the whole file couldn't be read.
fn texts_only<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<BTreeMap<String, String>, D::Error> {
    let toml::Value::Table(entries) = toml::Value::deserialize(deserializer)? else {
        return Ok(BTreeMap::new());
    };
    let texts = entries.into_iter().filter_map(|(key, value)| match value {
        toml::Value::String(text) => Some((key, text)),
        _ => None,
    });
    Ok(texts.collect())
}

/// Reads `#RRGGBB`, with or without the `#`, and the short form `#RGB`.
pub fn parse_hex_color(text: &str) -> Option<[u8; 4]> {
    let digits = text.trim();
    let digits = digits.strip_prefix('#').unwrap_or(digits);
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    let [_, r, g, b] = value.to_be_bytes();
    match digits.len() {
        6 => Some([r, g, b, 255]),
        3 => {
            let double = |shift: u32| ((value >> shift) & 0xF) as u8 * 0x11;
            Some([double(8), double(4), double(0), 255])
        }
        _ => None,
    }
}

/// Such as `#1A2B3C`.
pub fn format_hex_color([r, g, b, _]: [u8; 4]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

mod hex_color {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(
        color: &Option<[u8; 4]>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match color {
            Some(color) => serializer.serialize_str(&super::format_hex_color(*color)),
            None => serializer.serialize_none(),
        }
    }

    /// A color that makes no sense is ignored, or the whole file couldn't be read.
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<[u8; 4]>, D::Error> {
        let value = toml::Value::deserialize(deserializer)?;
        Ok(value.as_str().and_then(super::parse_hex_color))
    }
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
            check_font_updates: true,
            confirm_uninstall: true,
            convert_woff2_on_import: false,
            edit_previews: true,
            preview_alignment: PreviewAlignment::default(),
            preview_cache_max_mb: default_preview_cache_max_mb(),
            sample_text: None,
            preview_fg: None,
            preview_bg: None,
            disabled_providers: BTreeSet::new(),
            nerd_font_extras: BTreeSet::new(),
            shortcuts: BTreeMap::new(),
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

    /// Loads the state, returning the default only when the file does not exist.
    pub fn load_or_default(path: &Path) -> Result<Self> {
        match Self::load(path) {
            Err(err) if err.is_not_found() => Ok(Self::default()),
            other => other,
        }
    }

    /// Saves the state atomically. Refuses to replace an existing file that cannot be read,
    /// because it may hold favorites, collections and activations this process never saw.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Err(err) = Self::load(path)
            && !err.is_not_found()
        {
            return Err(YafaError::Config(format!(
                "not overwriting an unreadable file: {err}"
            )));
        }
        write_toml_atomic(path, self)
    }

    /// Repeats the edit that turned `before` into `after`, leaving everything else as it is.
    ///
    /// Other changes to `yafa.toml`, such as an install or a sync from another computer,
    /// therefore survive an edit that was made without knowing about them.
    pub fn apply_edit(&mut self, before: &Self, after: &Self) {
        // Listing every field makes the compiler point here when one is added.
        let Self {
            schema_version: _,
            preferences,
            favorites,
            active,
            collections,
            custom_tags,
        } = after;
        merge_set(&mut self.favorites, &before.favorites, favorites);
        // Merge per-file activations without clobbering concurrent additions/removals in `self`,
        // including transitions between absent (inactive) and `Files(...)`.
        let none = BTreeSet::new();
        for slug in before.active.keys().chain(active.keys()) {
            let old = before.active.get(slug);
            let new = active.get(slug);
            if old == new {
                continue;
            }
            match (self.active.get_mut(slug), old, new) {
                (
                    Some(ActiveSelection::Files(to_files)),
                    Some(ActiveSelection::Files(old_files)),
                    Some(ActiveSelection::Files(new_files)),
                ) => {
                    merge_set(to_files, old_files, new_files);
                    if to_files.is_empty() {
                        self.active.remove(slug);
                    }
                }
                (
                    Some(ActiveSelection::Files(to_files)),
                    None,
                    Some(ActiveSelection::Files(new_files)),
                ) => {
                    merge_set(to_files, &none, new_files);
                }
                (
                    Some(ActiveSelection::Files(to_files)),
                    Some(ActiveSelection::Files(old_files)),
                    None,
                ) => {
                    merge_set(to_files, old_files, &none);
                    if to_files.is_empty() {
                        self.active.remove(slug);
                    }
                }
                (_, _, Some(new_sel)) => {
                    self.active.insert(slug.clone(), new_sel.clone());
                }
                (_, _, None) => {
                    self.active.remove(slug);
                }
            }
        }
        merge_map(
            &mut self.collections,
            &before.collections,
            collections,
            |to, old, new| merge_set(to, old.unwrap_or(&none), new),
        );
        // A font without tags has no entry, so a missing entry means "no tags".
        for slug in before.custom_tags.keys().chain(custom_tags.keys()) {
            let old = before.custom_tags.get(slug).unwrap_or(&none);
            let new = custom_tags.get(slug).unwrap_or(&none);
            let tags = self.custom_tags.entry(slug.clone()).or_default();
            merge_set(tags, old, new);
            if tags.is_empty() {
                self.custom_tags.remove(slug);
            }
        }

        let UserPreferences {
            format_preference,
            commercial_safe_only,
            activate_on_install,
            check_font_updates,
            confirm_uninstall,
            convert_woff2_on_import,
            edit_previews,
            preview_alignment,
            preview_cache_max_mb,
            sample_text,
            preview_fg,
            preview_bg,
            disabled_providers,
            nerd_font_extras,
            shortcuts,
        } = preferences;
        let (to, from) = (&mut self.preferences, &before.preferences);
        merge_value(
            &mut to.format_preference,
            &from.format_preference,
            format_preference,
        );
        merge_value(
            &mut to.commercial_safe_only,
            &from.commercial_safe_only,
            commercial_safe_only,
        );
        merge_value(
            &mut to.activate_on_install,
            &from.activate_on_install,
            activate_on_install,
        );
        merge_value(
            &mut to.check_font_updates,
            &from.check_font_updates,
            check_font_updates,
        );
        merge_value(
            &mut to.confirm_uninstall,
            &from.confirm_uninstall,
            confirm_uninstall,
        );
        merge_value(
            &mut to.convert_woff2_on_import,
            &from.convert_woff2_on_import,
            convert_woff2_on_import,
        );
        merge_value(&mut to.edit_previews, &from.edit_previews, edit_previews);
        merge_value(
            &mut to.preview_alignment,
            &from.preview_alignment,
            preview_alignment,
        );
        merge_value(
            &mut to.preview_cache_max_mb,
            &from.preview_cache_max_mb,
            preview_cache_max_mb,
        );
        merge_value(&mut to.sample_text, &from.sample_text, sample_text);
        merge_value(&mut to.preview_fg, &from.preview_fg, preview_fg);
        merge_value(&mut to.preview_bg, &from.preview_bg, preview_bg);
        merge_set(
            &mut to.disabled_providers,
            &from.disabled_providers,
            disabled_providers,
        );
        merge_set(
            &mut to.nerd_font_extras,
            &from.nerd_font_extras,
            nerd_font_extras,
        );
        merge_map(
            &mut to.shortcuts,
            &from.shortcuts,
            shortcuts,
            |to, _, new| new.clone_into(to),
        );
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

    pub fn rename_collection(&mut self, old_name: &str, new_name: &str) -> bool {
        let new_name = new_name.trim();
        if new_name.is_empty()
            || old_name == new_name
            || !self.collections.contains_key(old_name)
            || self.collections.contains_key(new_name)
        {
            return false;
        }
        if let Some(members) = self.collections.remove(old_name) {
            self.collections.insert(new_name.to_string(), members);
            return true;
        }
        false
    }

    pub fn remove_family(&mut self, slug: &str) -> bool {
        let mut removed = false;
        removed |= self.active.remove(slug).is_some();
        removed |= self.favorites.remove(slug);
        removed |= self.custom_tags.remove(slug).is_some();
        for members in self.collections.values_mut() {
            removed |= members.remove(slug);
        }
        removed
    }

    pub fn set_collection_active(
        &mut self,
        collection: &str,
        local_slugs: &HashSet<String>,
        active: bool,
    ) -> usize {
        let Some(members) = self.collections.get(collection) else {
            return 0;
        };
        let mut changed = 0;
        for slug in members {
            if !local_slugs.contains(slug) {
                continue;
            }
            if active {
                if self.active.get(slug) != Some(&ActiveSelection::all()) {
                    self.active.insert(slug.clone(), ActiveSelection::all());
                    changed += 1;
                }
            } else if self.active.remove(slug).is_some() {
                changed += 1;
            }
        }
        changed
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

    /// Lists `active` entries whose family or file is currently not in `YafaFonts/library/`.
    ///
    /// The entries themselves stay untouched: a synced or removable library may simply be
    /// incomplete right now, and dropping them would spread to every other machine.
    /// `existing_rel_paths` must use forward slashes (`"<family-slug>/<filename>"`).
    pub fn missing_active_entries(
        &self,
        existing_rel_paths: &HashSet<String>,
        existing_families: &HashSet<String>,
    ) -> Vec<String> {
        let mut missing = Vec::new();
        for (slug, selection) in &self.active {
            if !existing_families.contains(slug) {
                missing.push(slug.clone());
            } else if let ActiveSelection::Files(files) = selection {
                missing.extend(
                    files
                        .iter()
                        .map(|filename| format!("{slug}/{filename}"))
                        .filter(|rel| !existing_rel_paths.contains(rel)),
                );
            }
        }
        missing
    }

    /// Removes the given `active` entries, as returned by [`Self::missing_active_entries`].
    pub fn forget_active_entries(&mut self, entries: &[String]) {
        for entry in entries {
            match entry.split_once('/') {
                Some((slug, filename)) => self.set_file_active(slug, filename, false),
                None => self.set_family_active(entry, false),
            }
        }
    }
}

fn merge_value<T: PartialEq + Clone>(target: &mut T, before: &T, after: &T) {
    if before != after {
        *target = after.clone();
    }
}

fn merge_set<T: Ord + Clone>(target: &mut BTreeSet<T>, before: &BTreeSet<T>, after: &BTreeSet<T>) {
    for removed in before.difference(after) {
        target.remove(removed);
    }
    target.extend(after.difference(before).cloned());
}

/// `merge` combines an entry that already exists in `target` with its old and new version.
fn merge_map<V: PartialEq + Clone>(
    target: &mut BTreeMap<String, V>,
    before: &BTreeMap<String, V>,
    after: &BTreeMap<String, V>,
    merge: impl Fn(&mut V, Option<&V>, &V),
) {
    for key in before.keys().filter(|key| !after.contains_key(*key)) {
        target.remove(key);
    }
    for (key, new) in after {
        let old = before.get(key);
        if old == Some(new) {
            continue;
        }
        match target.get_mut(key) {
            Some(existing) => merge(existing, old, new),
            None => {
                target.insert(key.clone(), new.clone());
            }
        }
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
    /// The slug that `source` has the font under, if that isn't `slug`. The user has linked the
    /// two, and downloads can hold more fonts than this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_font: Option<String>,
    /// What `source` called the version of the files when they were downloaded. Only comparable
    /// with what the same source says later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_version: Option<String>,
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
    /// What the user wants to remember about the font.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// The user has decided on the details. What is empty was left empty on purpose.
    #[serde(default, skip_serializing_if = "is_false")]
    pub details_edited: bool,
    #[serde(default)]
    pub tags: BTreeSet<String>,
}

fn is_false(value: &bool) -> bool {
    !value
}

/// The part of a [`FamilyManifest`] that the user can edit in yafa.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FamilyDetails {
    pub designer: Option<String>,
    pub foundry: Option<String>,
    pub license: LicenseKind,
    pub source_url: Option<String>,
    pub notes: Option<String>,
}

fn is_blank(text: &Option<String>) -> bool {
    text.as_deref().is_none_or(|text| text.trim().is_empty())
}

impl FamilyDetails {
    /// What nobody knows about the font yet, as words for the user. A link to the text of a
    /// license doesn't count as the website of a font.
    pub fn missing(&self) -> Vec<&'static str> {
        let no_website =
            is_blank(&self.source_url) || self.source_url.as_deref().is_some_and(is_license_page);
        [
            ("designer", is_blank(&self.designer)),
            ("foundry", is_blank(&self.foundry)),
            ("license", self.license == LicenseKind::Unknown),
            ("website", no_website),
        ]
        .into_iter()
        .filter_map(|(what, is_missing)| is_missing.then_some(what))
        .collect()
    }

    /// Takes over what is [`missing`](Self::missing) from `found`, and returns what that was.
    pub fn fill_missing(&mut self, found: &FamilyDetails) -> Vec<&'static str> {
        let unknown_in_both = found.missing();
        let mut filled = self.missing();
        filled.retain(|what| !unknown_in_both.contains(what));
        for what in &filled {
            match *what {
                "designer" => self.designer = found.designer.clone(),
                "foundry" => self.foundry = found.foundry.clone(),
                "license" => self.license = found.license,
                _ => self.source_url = found.source_url.clone(),
            }
        }
        filled
    }
}

impl From<&FamilySummary> for FamilyDetails {
    fn from(family: &FamilySummary) -> Self {
        Self {
            designer: family.designer.clone(),
            foundry: family.foundry.clone(),
            license: family.license,
            source_url: family.source_url.clone(),
            notes: family.notes.clone(),
        }
    }
}

impl From<&ParsedFontMetadata> for FamilyDetails {
    fn from(font: &ParsedFontMetadata) -> Self {
        let license = font.license.as_deref().map(LicenseKind::infer_from_text);
        Self {
            designer: font.designer.clone(),
            foundry: font.manufacturer.clone(),
            license: license.unwrap_or_default(),
            source_url: font.license_url.clone(),
            notes: None,
        }
    }
}

impl FamilyManifest {
    pub fn load(path: &Path) -> Result<Self> {
        read_toml(path)
    }

    pub fn load_optional(path: &Path) -> Result<Option<Self>> {
        match Self::load(path) {
            // A link whose target is gone counts as unreadable. The target may come back.
            Err(err) if err.is_not_found() && fs::symlink_metadata(path).is_err() => Ok(None),
            other => other.map(Some),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_toml_atomic(path, self)
    }

    pub fn details(&self) -> FamilyDetails {
        FamilyDetails {
            designer: self.designer.clone(),
            foundry: self.foundry.clone(),
            license: self.license,
            source_url: self.source_url.clone(),
            notes: self.notes.clone(),
        }
    }

    /// Takes over details that were missing, and returns which. What the user has entered stays,
    /// even if it is just a link to a license.
    pub fn fill_missing(&mut self, found: &FamilyDetails) -> Vec<&'static str> {
        let mut details = self.details();
        let mut filled = details.fill_missing(found);
        if self.details_edited && !is_blank(&self.source_url) {
            details.source_url = self.source_url.clone();
            filled.retain(|what| *what != "website");
        }
        self.designer = details.designer;
        self.foundry = details.foundry;
        self.license = details.license;
        self.source_url = details.source_url;
        filled
    }

    /// Takes over what the user entered.
    pub fn set_details(&mut self, details: FamilyDetails) {
        let FamilyDetails {
            designer,
            foundry,
            license,
            source_url,
            notes,
        } = details;
        self.designer = designer;
        self.foundry = foundry;
        self.license = license;
        self.source_url = source_url;
        self.notes = notes;
        self.details_edited = true;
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
            source_font: None,
            source_version: None,
            source_url: meta.license_url.clone(),
            designer: meta.designer.clone(),
            foundry: meta.manufacturer.clone(),
            license,
            license_text_file,
            notes: None,
            details_edited: false,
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
        if self.license_text_file.is_none()
            && let Some(lic_file) = license_text_file
        {
            self.license_text_file = Some(lic_file.to_string());
            changed = true;
        }
        if self.details_edited {
            return changed;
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
    write_atomic(path, toml::to_string_pretty(value)?.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LICENSE_PAGE: &str = "https://openfontlicense.org";

    fn manifest(details_edited: bool) -> FamilyManifest {
        FamilyManifest {
            schema_version: CURRENT_SCHEMA_VERSION,
            slug: "lato".into(),
            name: "Lato".into(),
            source: Some("google_fonts".into()),
            source_font: None,
            source_version: None,
            source_url: Some(LICENSE_PAGE.into()),
            designer: Some("Me".into()),
            foundry: Some("  ".into()),
            license: LicenseKind::Unknown,
            license_text_file: None,
            notes: Some("Mine".into()),
            details_edited,
            tags: BTreeSet::new(),
        }
    }

    #[test]
    fn only_missing_details_are_filled_in() {
        let found = FamilyDetails {
            designer: Some("Someone else".into()),
            foundry: Some("tyPoland".into()),
            license: LicenseKind::Ofl,
            source_url: Some("https://www.latofonts.com".into()),
            notes: None,
        };
        let mut lato = manifest(false);
        assert_eq!(lato.details().missing(), ["foundry", "license", "website"]);
        assert_eq!(lato.fill_missing(&found), ["foundry", "license", "website"]);
        let expected = FamilyDetails {
            designer: Some("Me".into()),
            notes: Some("Mine".into()),
            ..found.clone()
        };
        assert_eq!(lato.details(), expected);
        assert!(!lato.details_edited);
        assert!(lato.fill_missing(&found).is_empty());

        // A user who has entered a link wants exactly that one.
        let mut lato = manifest(true);
        assert_eq!(lato.fill_missing(&found), ["foundry", "license"]);
        assert_eq!(lato.source_url.as_deref(), Some(LICENSE_PAGE));
        assert!(lato.details_edited);

        // Another link to a license is no news.
        let mut lato = manifest(false);
        let found = FamilyDetails {
            source_url: Some("https://scripts.sil.org/OFL".into()),
            ..FamilyDetails::default()
        };
        assert!(lato.fill_missing(&found).is_empty());
        assert_eq!(lato, manifest(false));
    }
}

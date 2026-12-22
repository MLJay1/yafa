use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use yafa_core::{AxisInfo, FontFormat, FontStyle, LicenseKind};

/// Source identifier for an online font catalog provider.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    IndieFoundries,
    GoogleFonts,
    Fontshare,
    FontSquirrel,
    Other(String),
}

impl ProviderKind {
    pub fn as_str(&self) -> &str {
        match self {
            Self::IndieFoundries => "indie_foundries",
            Self::GoogleFonts => "google_fonts",
            Self::Fontshare => "fontshare",
            Self::FontSquirrel => "font_squirrel",
            Self::Other(s) => s.as_str(),
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "indie_foundries" => Self::IndieFoundries,
            "google_fonts" => Self::GoogleFonts,
            "fontshare" => Self::Fontshare,
            "font_squirrel" => Self::FontSquirrel,
            other => Self::Other(other.to_string()),
        }
    }
}

/// Priority order for cross-source deduplication (lower wins):
/// `Original Foundry > Google Fonts (Variable TTF) > Fontshare > Google Fonts (Static) > Font Squirrel > Secondary`
pub fn source_priority(provider: &ProviderKind, is_variable: bool) -> u8 {
    match (provider, is_variable) {
        (ProviderKind::IndieFoundries, _) => 0,
        (ProviderKind::GoogleFonts, true) => 1,
        (ProviderKind::Fontshare, _) => 2,
        (ProviderKind::GoogleFonts, false) => 3,
        (ProviderKind::FontSquirrel, _) => 4,
        (ProviderKind::Other(_), _) => 5,
    }
}

/// A single style/weight offered by an online font source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogStyle {
    pub name: String,
    pub weight: u16,
    pub style: FontStyle,
    pub format: FontFormat,
    pub is_variable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download_url: Option<String>,
}

/// Normalized catalog entry emitted by a `FontProvider` before cross-source merging.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub provider: ProviderKind,
    pub provider_font_id: String,
    pub slug: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub designer: Option<String>,
    #[serde(default)]
    pub license: LicenseKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage_url: Option<String>,
    #[serde(default)]
    pub is_variable: bool,
    #[serde(default)]
    pub axes: Vec<AxisInfo>,
    #[serde(default)]
    pub styles: Vec<CatalogStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_font_url: Option<String>,
    #[serde(default)]
    pub tags: BTreeSet<String>,
    #[serde(default)]
    pub tag_weights: BTreeMap<String, f32>,
}

/// Downloadable source offer attached to a merged catalog family.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FontSourceOffer {
    pub provider: ProviderKind,
    pub provider_font_id: String,
    pub license: LicenseKind,
    pub license_url: Option<String>,
    pub homepage_url: Option<String>,
    pub is_variable: bool,
    pub download_url: Option<String>,
    pub preview_font_url: Option<String>,
    pub styles: Vec<CatalogStyle>,
}

impl From<&CatalogEntry> for FontSourceOffer {
    fn from(entry: &CatalogEntry) -> Self {
        Self {
            provider: entry.provider.clone(),
            provider_font_id: entry.provider_font_id.clone(),
            license: entry.license,
            license_url: entry.license_url.clone(),
            homepage_url: entry.homepage_url.clone(),
            is_variable: entry.is_variable,
            download_url: entry.download_url.clone(),
            preview_font_url: entry.preview_font_url.clone(),
            styles: entry.styles.clone(),
        }
    }
}

/// Local installation/activation badge cross-referenced against the user's library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalStatus {
    NotInstalled,
    InLibrary,
    Active,
}

/// Deduplicated online catalog family with ranked source offers and local status.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MergedCatalogFamily {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub designer: Option<String>,
    pub license: LicenseKind,
    pub is_variable: bool,
    pub axes: Vec<AxisInfo>,
    pub tags: BTreeSet<String>,
    pub tag_weights: BTreeMap<String, f32>,
    pub primary_source: FontSourceOffer,
    pub alternative_sources: Vec<FontSourceOffer>,
    pub local_status: LocalStatus,
}

/// Filter parameters for browsing merged online catalog families.
#[derive(Debug, Clone)]
pub struct CatalogFilter {
    pub text: Option<String>,
    pub tags: Vec<String>,
    pub variable_only: bool,
    pub commercial_safe_only: bool,
    pub provider: Option<ProviderKind>,
    pub local_status: Option<LocalStatus>,
}

impl Default for CatalogFilter {
    fn default() -> Self {
        Self {
            text: None,
            tags: Vec::new(),
            variable_only: false,
            commercial_safe_only: true,
            provider: None,
            local_status: None,
        }
    }
}

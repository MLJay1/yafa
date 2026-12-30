use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use yafa_core::{AxisInfo, FontFormat, FontStyle, LicenseKind, normalize_tag, slugify_family};

use crate::providers::google_fonts::encode_query_component;

/// Source identifier for an online font catalog provider.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    IndieFoundries,
    GoogleFonts,
    Fontshare,
    Fontsource,
    NerdFonts,
    FontSquirrel,
    FontLibrary,
    Other(String),
}

impl ProviderKind {
    pub fn as_str(&self) -> &str {
        match self {
            Self::IndieFoundries => "indie_foundries",
            Self::GoogleFonts => "google_fonts",
            Self::Fontshare => "fontshare",
            Self::Fontsource => "fontsource",
            Self::NerdFonts => "nerd_fonts",
            Self::FontSquirrel => "font_squirrel",
            Self::FontLibrary => "font_library",
            Self::Other(s) => s.as_str(),
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "indie_foundries" => Self::IndieFoundries,
            "google_fonts" => Self::GoogleFonts,
            "fontshare" => Self::Fontshare,
            "fontsource" => Self::Fontsource,
            "nerd_fonts" => Self::NerdFonts,
            "font_squirrel" => Self::FontSquirrel,
            "font_library" => Self::FontLibrary,
            other => Self::Other(other.to_string()),
        }
    }

    pub fn display_name(&self) -> &str {
        match self {
            Self::IndieFoundries => "Indie Open Foundries",
            Self::GoogleFonts => "Google Fonts",
            Self::Fontshare => "Fontshare",
            Self::Fontsource => "Fontsource Open",
            Self::NerdFonts => "Nerd Fonts",
            Self::FontSquirrel => "Font Squirrel",
            Self::FontLibrary => "Font Library",
            Self::Other(s) => s.as_str(),
        }
    }

    /// Where the website of the provider shows what it has called `font_name`.
    pub fn search_url(&self, font_name: &str) -> Option<String> {
        let name = encode_query_component(font_name.trim());
        if name.is_empty() {
            return None;
        }
        match self {
            Self::GoogleFonts => Some(format!("https://fonts.google.com/?query={name}")),
            // Its search can't be linked to, but the pages of its fonts are named after them.
            Self::Fontshare => Some(format!(
                "https://www.fontshare.com/fonts/{}",
                slugify_family(font_name)
            )),
            Self::Fontsource => Some(format!("https://fontsource.org/?query={name}")),
            Self::FontSquirrel => Some(format!(
                "https://www.fontsquirrel.com/fonts/list/find_fonts?q%5Bterm%5D={name}"
            )),
            Self::FontLibrary => Some(format!("https://fontlibrary.org/catalogue/?q={name}")),
            // All its fonts are on a single page.
            Self::NerdFonts => Some("https://www.nerdfonts.com/font-downloads".to_string()),
            Self::IndieFoundries | Self::Other(_) => None,
        }
    }
}

/// Level of tag quality a provider supplies to `yafa`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderTagSupport {
    /// Categories + rich mood/personality/style tags.
    Full,
    /// Curated category & vibe tags.
    Curated,
    /// Basic classification category only — no mood/vibe tags.
    CategoryOnly,
}

/// Static metadata shown in Settings and the Font Overview modal for each provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProviderInfo {
    pub id: &'static str,
    pub display_name: &'static str,
    /// Missing if the fonts come from many websites.
    pub website_url: Option<&'static str>,
    pub tag_support: ProviderTagSupport,
    pub tag_support_note: &'static str,
}

pub const ALL_PROVIDERS: &[ProviderInfo] = &[
    ProviderInfo {
        id: "google_fonts",
        display_name: "Google Fonts",
        website_url: Some("https://fonts.google.com"),
        tag_support: ProviderTagSupport::Full,
        tag_support_note: "Full tags: categories, stroke, and 35k+ weighted expressive mood/theme tags.",
    },
    ProviderInfo {
        id: "fontshare",
        display_name: "Fontshare",
        website_url: Some("https://www.fontshare.com"),
        tag_support: ProviderTagSupport::Full,
        tag_support_note: "Full tags: categories, variable status, and Fontshare editorial/use-case tags.",
    },
    ProviderInfo {
        id: "fontsource",
        display_name: "Fontsource Open",
        website_url: Some("https://fontsource.org"),
        tag_support: ProviderTagSupport::Curated,
        tag_support_note: "Curated non-Google open-source catalog (800+ fonts) with category & style tags.",
    },
    ProviderInfo {
        id: "nerd_fonts",
        display_name: "Nerd Fonts",
        website_url: Some("https://www.nerdfonts.com"),
        tag_support: ProviderTagSupport::Curated,
        tag_support_note: "Curated icon-patched coding & terminal fonts with coding/monospace/style tags.",
    },
    ProviderInfo {
        id: "indie_foundries",
        display_name: "Indie Open Foundries",
        website_url: None,
        tag_support: ProviderTagSupport::Curated,
        tag_support_note: "Hand-picked fonts of Velvetyne, Collletttivo, The League, and more, each with vibe tags.",
    },
    ProviderInfo {
        id: "font_squirrel",
        display_name: "Font Squirrel",
        website_url: Some("https://www.fontsquirrel.com"),
        tag_support: ProviderTagSupport::CategoryOnly,
        tag_support_note: "Category only: its API has no mood or style tags.",
    },
    ProviderInfo {
        id: "font_library",
        display_name: "Font Library",
        website_url: Some("https://fontlibrary.org"),
        tag_support: ProviderTagSupport::CategoryOnly,
        tag_support_note: "Category only: 1,400+ free fonts, published by their designers.",
    },
];

pub fn provider_info(kind: &ProviderKind) -> Option<&'static ProviderInfo> {
    ALL_PROVIDERS.iter().find(|info| info.id == kind.as_str())
}

/// Maps provider-specific tags into `yafa`'s unified canonical taxonomy while
/// keeping the original normalized tags intact.
pub fn canonicalize_tags(tags: &mut BTreeSet<String>) {
    let mut additions = Vec::new();
    for raw in tags.iter() {
        let norm = normalize_tag(raw);
        let mapped: &[&str] = match norm.as_str() {
            "sans" | "grotesque" | "grotesk" | "humanist" | "geometric-sans" | "superellipse"
            | "glyphic" => &["sans-serif"],
            "neo-grotesque" => &["sans-serif", "modern"],
            "slab" | "slab-serif" | "old-style" | "old-style-garalde" | "transitional"
            | "didone" | "humanist-venetian" | "scotch" | "clarendon" => &["serif"],
            "mono" | "monospaced" | "typewriter" => &["monospace"],
            "programming" => &["coding", "monospace"],
            "code" | "coding" | "nerd-font" | "developer" => &["coding"],
            "posters" | "banners" | "decorative" | "novelty" | "headline" | "headlines"
            | "titling" | "condensed" | "blackletter" | "loud" | "fat-face" | "stencil"
            | "woodtype" | "distressed" | "blobby" | "wacky" | "inline" | "shaded" | "tuscan" => {
                &["display"]
            }
            "handwritten" | "handdrawn" | "script" | "calligraphic" | "calligraphy" | "brush"
            | "informal" | "upright-script" | "formal" => &["handwriting"],
            "futuristic" | "techno" | "technical" | "cyber" | "sci-fi" | "robotic" | "pixel" => {
                &["sci-fi"]
            }
            "playful" | "rounded" | "warm" | "quirky" | "friendly" | "cute" | "fun" | "happy"
            | "childlike" | "excited" | "comic" => &["friendly"],
            "minimal" | "clean" | "contemporary" | "geometric" | "sleek" | "ui" | "modern"
            | "innovative" | "calm" => &["modern"],
            "vintage" | "retro" | "medieval" | "art-deco" | "art-nouveau" => &["vintage"],
            "experimental" | "avant-garde" | "avantgarde" | "funky" | "artistic" => {
                &["display", "artistic"]
            }
            "magazines" | "books" | "article" | "body" | "reading" | "newspapers" | "business"
            | "competent" | "sincere" | "sophisticated" | "easy-reading" => &["editorial"],
            _ => &[],
        };
        for m in mapped {
            additions.push((*m).to_string());
        }
    }
    for add in additions {
        tags.insert(add);
    }
}

/// How good an offer is compared to others for the same font. The smallest one is the best.
///
/// What a user gets counts first: whether it can be downloaded at all, whether letters are
/// missing, whether it can be previewed, and whether it is variable. Only then follow the details
/// the source knows, and last how reliable the source is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct OfferRank {
    no_download: bool,
    letters_missing: bool,
    no_preview: bool,
    no_variable: bool,
    details_missing: u8,
    provider: u8,
}

impl OfferRank {
    pub fn of(entry: &CatalogEntry) -> Self {
        let is_blank = |text: &Option<String>| text.as_deref().is_none_or(|t| t.trim().is_empty());
        let details_missing = [
            entry.license == LicenseKind::Unknown,
            is_blank(&entry.designer) && is_blank(&entry.foundry),
            // One or two are just the category.
            entry.tags.len() < 3,
        ];
        Self {
            no_download: is_blank(&entry.download_url),
            letters_missing: !entry.missing_charsets.is_empty(),
            no_preview: is_blank(&entry.preview_font_url),
            no_variable: !entry.is_variable,
            details_missing: details_missing.into_iter().map(u8::from).sum(),
            provider: match entry.provider {
                ProviderKind::GoogleFonts => 0,
                ProviderKind::Fontshare => 1,
                ProviderKind::IndieFoundries => 2,
                ProviderKind::Fontsource => 3,
                ProviderKind::NerdFonts => 4,
                ProviderKind::FontSquirrel => 5,
                ProviderKind::FontLibrary => 6,
                ProviderKind::Other(_) => 7,
            },
        }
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub foundry: Option<String>,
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
    /// Only for providers that name it in their catalog.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_font_url: Option<String>,
    #[serde(default)]
    pub tags: BTreeSet<String>,
    #[serde(default)]
    pub tag_weights: BTreeMap<String, f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub popularity_score: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date_added: Option<String>,
    /// Character sets the provider lists but leaves out of its desktop files.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_charsets: Vec<String>,
    /// Ids of the writing systems its desktop files have letters for.
    #[serde(default)]
    pub scripts: BTreeSet<String>,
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
    /// See [`CatalogEntry::version`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub preview_font_url: Option<String>,
    pub styles: Vec<CatalogStyle>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_charsets: Vec<String>,
}

impl FontSourceOffer {
    /// Where the whole family can be downloaded, if that is the only way to see it.
    pub fn package_url(&self) -> Option<&str> {
        self.download_url
            .as_deref()
            .filter(|_| self.preview_font_url.is_none())
    }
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
            version: entry.version.clone(),
            preview_font_url: entry.preview_font_url.clone(),
            styles: entry.styles.clone(),
            missing_charsets: entry.missing_charsets.clone(),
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
    #[serde(default)]
    pub foundry: Option<String>,
    pub license: LicenseKind,
    pub is_variable: bool,
    pub axes: Vec<AxisInfo>,
    pub tags: BTreeSet<String>,
    pub tag_weights: BTreeMap<String, f32>,
    pub primary_source: FontSourceOffer,
    pub alternative_sources: Vec<FontSourceOffer>,
    pub local_status: LocalStatus,
    #[serde(default)]
    pub popularity_score: Option<f64>,
    #[serde(default)]
    pub date_added: Option<String>,
    /// See [`CatalogEntry::scripts`].
    #[serde(default)]
    pub scripts: BTreeSet<String>,
}

impl MergedCatalogFamily {
    pub fn offers_mut(&mut self) -> impl Iterator<Item = &mut FontSourceOffer> {
        std::iter::once(&mut self.primary_source).chain(&mut self.alternative_sources)
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_pages_get_the_name_of_the_font() {
        let search = |kind: ProviderKind, name| kind.search_url(name);
        let url = search(ProviderKind::GoogleFonts, " Font & Søn? ").unwrap();
        assert_eq!(url, "https://fonts.google.com/?query=Font+%26+S%C3%B8n%3F");
        let url = search(ProviderKind::Fontshare, "Cabinet Grotesk").unwrap();
        assert_eq!(url, "https://www.fontshare.com/fonts/cabinet-grotesk");
        assert_eq!(search(ProviderKind::Fontsource, "  "), None);
        assert_eq!(search(ProviderKind::Other("inbox".into()), "Lato"), None);
        // Whoever has no website to search has none to visit either.
        for info in ALL_PROVIDERS {
            let url = search(ProviderKind::from_id(info.id), "Lato");
            assert_eq!(url.is_some(), info.website_url.is_some(), "{}", info.id);
            for url in url.as_deref().into_iter().chain(info.website_url) {
                assert!(url.starts_with("https://"), "{url}");
            }
        }
    }
}

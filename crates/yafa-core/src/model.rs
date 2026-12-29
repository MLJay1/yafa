use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::fsutil::is_windows_reserved_name;

/// Supported desktop font container/outline formats stored in `library/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FontFormat {
    Ttf,
    Otf,
}

impl FontFormat {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Ttf => "ttf",
            Self::Otf => "otf",
        }
    }

    pub fn extension(&self) -> &'static str {
        self.as_str()
    }

    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.trim_start_matches('.').to_ascii_lowercase().as_str() {
            "ttf" => Some(Self::Ttf),
            "otf" => Some(Self::Otf),
            _ => None,
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "otf" => Self::Otf,
            _ => Self::Ttf,
        }
    }

    /// Returns `true` for desktop font extensions ingested by `yafa` (`.ttf`, `.otf`, `.ttc`).
    pub fn is_supported_font_extension(ext: &str) -> bool {
        matches!(
            ext.trim_start_matches('.').to_ascii_lowercase().as_str(),
            "ttf" | "otf" | "ttc"
        )
    }

    /// Returns `true` for webfont extensions ignored on import (`.woff`, `.woff2`).
    pub fn is_webfont_extension(ext: &str) -> bool {
        matches!(
            ext.trim_start_matches('.').to_ascii_lowercase().as_str(),
            "woff" | "woff2"
        )
    }
}

/// Font slant classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FontStyle {
    Normal,
    Italic,
    Oblique,
}

impl FontStyle {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Italic => "italic",
            Self::Oblique => "oblique",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "italic" => Self::Italic,
            "oblique" => Self::Oblique,
            _ => Self::Normal,
        }
    }
}

/// Normalized license category used for commercial-safety filtering and badges.
#[derive(
    Debug, Default, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum LicenseKind {
    Ofl,
    Apache,
    Mit,
    ItfFree,
    PublicDomain,
    /// Another open license that permits commercial use (BSD, UFL, Bitstream Vera, CC BY …).
    OpenSource,
    CommercialFree,
    PersonalOnly,
    #[default]
    Unknown,
}

impl LicenseKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Ofl => "ofl",
            Self::Apache => "apache",
            Self::Mit => "mit",
            Self::ItfFree => "itf_free",
            Self::PublicDomain => "public_domain",
            Self::OpenSource => "open_source",
            Self::CommercialFree => "commercial_free",
            Self::PersonalOnly => "personal_only",
            Self::Unknown => "unknown",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "ofl" => Self::Ofl,
            "apache" => Self::Apache,
            "mit" => Self::Mit,
            "itf_free" => Self::ItfFree,
            "public_domain" => Self::PublicDomain,
            "open_source" => Self::OpenSource,
            "commercial_free" => Self::CommercialFree,
            "personal_only" => Self::PersonalOnly,
            _ => Self::Unknown,
        }
    }

    /// Returns `true` when the license allows commercial use.
    pub fn is_commercial_safe(&self) -> bool {
        !matches!(self, Self::PersonalOnly | Self::Unknown)
    }
}

/// Where the sample text sits in a preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewAlignment {
    #[default]
    Left,
    Center,
    Right,
}

/// User preference when both variable and static builds of a family are available.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FormatPreference {
    #[default]
    VariablePreferred,
    StaticPreferred,
}

/// Optional Nerd Fonts builds. They hold the same letters as the standard build and differ only
/// in how wide the icons are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NerdFontVariant {
    /// Icons squeezed to one character cell, for strict terminals.
    Mono,
    /// Proportional icons, for text outside the terminal.
    Propo,
}

/// Variable font axis descriptor parsed from OpenType `fvar`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AxisInfo {
    pub tag: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub min_value: f32,
    pub default_value: f32,
    pub max_value: f32,
}

/// Metadata extracted from a single font face inside a `.ttf`, `.otf`, or `.ttc`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParsedFontMetadata {
    pub family_name: String,
    pub subfamily_name: String,
    pub full_name: Option<String>,
    pub postscript_name: Option<String>,
    pub designer: Option<String>,
    pub manufacturer: Option<String>,
    pub license: Option<String>,
    pub license_url: Option<String>,
    pub version: Option<String>,
    pub format: FontFormat,
    pub is_variable: bool,
    pub axes: Vec<AxisInfo>,
    pub weight: u16,
    pub width: f32,
    pub style: FontStyle,
    pub face_index: u32,
    /// Ids of the writing systems it has letters for.
    #[serde(default)]
    pub scripts: BTreeSet<String>,
}

/// Canonical style identity used for smart dual-format (`.otf` vs `.ttf`) deduplication.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StyleDedupeKey {
    pub family_slug: String,
    pub normalized_subfamily: String,
    pub weight: u16,
    pub style: FontStyle,
    pub is_variable: bool,
}

impl ParsedFontMetadata {
    pub fn family_slug(&self) -> String {
        slugify_family(&self.family_name)
    }

    pub fn style_dedupe_key(&self) -> StyleDedupeKey {
        StyleDedupeKey {
            family_slug: self.family_slug(),
            normalized_subfamily: normalize_tag(&self.subfamily_name),
            weight: self.weight,
            style: self.style,
            is_variable: self.is_variable,
        }
    }
}

/// Converts a family or style name to a lowercase ASCII kebab-case slug.
/// Falls back to `"unnamed-font"` when no alphanumeric characters remain.
pub fn slugify_family(name: &str) -> String {
    let mut slug = String::with_capacity(name.len());
    let mut prev_dash = false;

    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !slug.is_empty() && !prev_dash {
            slug.push('-');
            prev_dash = true;
        }
    }

    while slug.ends_with('-') {
        slug.pop();
    }

    if slug.is_empty() {
        "unnamed-font".to_string()
    } else if is_windows_reserved_name(&slug) {
        // It names a folder.
        format!("{slug}-font")
    } else {
        slug
    }
}

/// Normalizes a tag or style label: trimmed lowercase with whitespace collapsed to `-`.
pub fn normalize_tag(tag: &str) -> String {
    let mut out = String::with_capacity(tag.len());
    let mut prev_sep = false;

    for ch in tag.trim().chars() {
        if ch.is_whitespace() || ch == '-' || ch == '_' {
            if !out.is_empty() && !prev_sep {
                out.push('-');
                prev_sep = true;
            }
        } else {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            prev_sep = false;
        }
    }

    while out.ends_with('-') {
        out.pop();
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugify_normalizes_family_names() {
        assert_eq!(slugify_family("Clash Display"), "clash-display");
        assert_eq!(
            slugify_family("  Inter / Variable (2026)  "),
            "inter-variable-2026"
        );
        assert_eq!(slugify_family("IBM__Plex---Sans"), "ibm-plex-sans");
        assert_eq!(slugify_family("!!!"), "unnamed-font");
    }

    #[test]
    fn normalize_tag_trims_and_collapses_whitespace() {
        assert_eq!(normalize_tag("  Sci Fi  "), "sci-fi");
        assert_eq!(normalize_tag("Sans_Serif"), "sans-serif");
        assert_eq!(normalize_tag("MODERN"), "modern");
    }

    #[test]
    fn license_inference_and_commercial_safety() {
        let ofl = LicenseKind::infer_from_text(
            "This Font Software is licensed under the SIL Open Font License, Version 1.1.",
        );
        assert_eq!(ofl, LicenseKind::Ofl);
        assert!(ofl.is_commercial_safe());

        let personal = LicenseKind::infer_from_text("FREE FOR PERSONAL USE ONLY");
        assert_eq!(personal, LicenseKind::PersonalOnly);
        assert!(!personal.is_commercial_safe());

        let apache = LicenseKind::infer_from_text("Licensed under the Apache License, Version 2.0");
        assert_eq!(apache, LicenseKind::Apache);
        assert!(apache.is_commercial_safe());

        assert!(!LicenseKind::Unknown.is_commercial_safe());
    }
}

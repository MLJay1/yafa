use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use yafa_core::{AxisInfo, FontFormat, FontStyle, LicenseKind, normalize_tag, slugify_family};

use crate::error::Result;
use crate::http::{BoxFuture, HttpClient, HttpRequestHeaders};
use crate::model::{CatalogEntry, CatalogStyle, ProviderKind, canonicalize_tags};
use crate::provider::{FontProvider, ProviderFetchResult};
use crate::providers::parse_items;

/// Written by `examples/update_open_foundries.rs`.
const BUNDLED_CATALOG: &str = include_str!("../../data/open_foundries.json");

/// The same file in its latest version, so that new fonts don't need a new Yafa.
const LATEST_CATALOG_URL: &str = "https://raw.githubusercontent.com/MLJay1/yafa/main/crates/yafa-sources/data/open_foundries.json";

/// Hand-picked fonts of small foundries and open source projects, straight from their
/// repositories. Every address names a fixed revision, so a font never changes unnoticed.
#[derive(Debug, Clone)]
pub struct IndieFoundriesProvider {
    catalog_url: Option<String>,
}

impl Default for IndieFoundriesProvider {
    fn default() -> Self {
        Self::with_url(LATEST_CATALOG_URL)
    }
}

impl IndieFoundriesProvider {
    /// Loads the latest catalog, or uses the bundled one if that doesn't work.
    pub fn new() -> Self {
        Self::default()
    }

    /// Uses only the bundled catalog.
    pub fn bundled() -> Self {
        Self { catalog_url: None }
    }

    pub fn with_url(catalog_url: impl Into<String>) -> Self {
        Self {
            catalog_url: Some(catalog_url.into()),
        }
    }
}

impl FontProvider for IndieFoundriesProvider {
    fn id(&self) -> &'static str {
        "indie_foundries"
    }

    fn display_name(&self) -> &'static str {
        "Indie Open Foundries"
    }

    fn fetch_catalog<'a>(
        &'a self,
        http: &'a dyn HttpClient,
        headers: &'a HttpRequestHeaders,
    ) -> BoxFuture<'a, Result<ProviderFetchResult>> {
        Box::pin(async move {
            if let Some(url) = &self.catalog_url
                && let Ok(latest) = fetch_latest(url, http, headers).await
            {
                return Ok(latest);
            }
            Ok(ProviderFetchResult::Updated {
                entries: parse_open_foundries_json(BUNDLED_CATALOG)?,
                etag: None,
                last_modified: None,
            })
        })
    }
}

async fn fetch_latest(
    url: &str,
    http: &dyn HttpClient,
    headers: &HttpRequestHeaders,
) -> Result<ProviderFetchResult> {
    let resp = http.get(url, headers).await?;
    if resp.status == 304 {
        return Ok(ProviderFetchResult::NotModified);
    }
    let resp = resp.require_ok(url)?;
    Ok(ProviderFetchResult::Updated {
        entries: parse_open_foundries_json(&String::from_utf8_lossy(&resp.body))?,
        etag: resp.etag,
        last_modified: resp.last_modified,
    })
}

/// A font in `open_foundries.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenFoundryFont {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub designer: Option<String>,
    pub foundry: String,
    pub license: LicenseKind,
    pub homepage: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<String>,
    pub tags: Vec<String>,
    pub scripts: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub axes: Vec<AxisInfo>,
    /// Address all files are relative to. Ends with a slash.
    pub base: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license_file: Option<String>,
    /// Address of a better preview than the files themselves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    pub styles: Vec<OpenFoundryStyle>,
}

/// One font file of an [`OpenFoundryFont`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenFoundryStyle {
    pub name: String,
    pub weight: u16,
    pub style: FontStyle,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub variable: bool,
    pub file: String,
}

/// Parses `open_foundries.json`.
pub fn parse_open_foundries_json(raw: &str) -> Result<Vec<CatalogEntry>> {
    let fonts: Vec<OpenFoundryFont> = parse_items(serde_json::from_str(raw)?)?;
    Ok(fonts
        .into_iter()
        .filter(|font| font.base.starts_with("https://"))
        .map(catalog_entry)
        .collect())
}

fn catalog_entry(font: OpenFoundryFont) -> CatalogEntry {
    let slug = slugify_family(&font.name);
    let mut tags: BTreeSet<String> = font
        .tags
        .iter()
        .map(|t| normalize_tag(t))
        .filter(|t| !t.is_empty())
        .collect();
    canonicalize_tags(&mut tags);

    let styles: Vec<CatalogStyle> = font
        .styles
        .into_iter()
        .map(|style| CatalogStyle {
            format: if style.file.to_ascii_lowercase().ends_with(".otf") {
                FontFormat::Otf
            } else {
                FontFormat::Ttf
            },
            name: style.name,
            weight: style.weight,
            style: style.style,
            is_variable: style.variable,
            download_url: Some(format!("{}{}", font.base, style.file)),
        })
        .collect();
    let plainest = styles.iter().min_by_key(|s| {
        (
            s.style != FontStyle::Normal,
            s.is_variable,
            s.weight.abs_diff(400),
            // "Regular" rather than "Condensed Regular".
            s.name.len(),
        )
    });
    let preview_font_url = font
        .preview
        .or_else(|| plainest.and_then(|s| s.download_url.clone()));

    CatalogEntry {
        provider: ProviderKind::IndieFoundries,
        provider_font_id: slug.clone(),
        slug,
        name: font.name,
        designer: font.designer,
        foundry: Some(font.foundry),
        license: font.license,
        license_url: font.license_file.map(|file| format!("{}{file}", font.base)),
        homepage_url: Some(font.homepage),
        is_variable: styles.iter().any(|s| s.is_variable),
        axes: font.axes,
        styles,
        download_url: Some(font.base),
        version: None,
        preview_font_url,
        tags,
        tag_weights: BTreeMap::new(),
        popularity_score: None,
        missing_charsets: Vec::new(),
        scripts: font.scripts.into_iter().collect(),
        date_added: font.added,
    }
}

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use yafa_core::{AxisInfo, FontFormat, FontStyle, LicenseKind, normalize_tag, slugify_family};

use crate::error::{Result, SourceError};
use crate::http::{BoxFuture, HttpClient, HttpRequestHeaders};
use crate::model::{CatalogEntry, CatalogStyle, ProviderKind};
use crate::provider::{FontProvider, ProviderFetchResult};

pub const DEFAULT_FONTSHARE_API_URL: &str = "https://api.fontshare.com/v2/fonts?limit=200";

/// Client-side Fontshare public JSON API provider.
#[derive(Debug, Clone)]
pub struct FontshareProvider {
    api_url: String,
}

impl Default for FontshareProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl FontshareProvider {
    pub fn new() -> Self {
        Self {
            api_url: DEFAULT_FONTSHARE_API_URL.to_string(),
        }
    }

    pub fn with_url(api_url: impl Into<String>) -> Self {
        Self {
            api_url: api_url.into(),
        }
    }
}

impl FontProvider for FontshareProvider {
    fn id(&self) -> &'static str {
        "fontshare"
    }

    fn display_name(&self) -> &'static str {
        "Fontshare"
    }

    fn fetch_catalog<'a>(
        &'a self,
        http: &'a dyn HttpClient,
        headers: &'a HttpRequestHeaders,
    ) -> BoxFuture<'a, Result<ProviderFetchResult>> {
        Box::pin(async move {
            let resp = http.get(&self.api_url, headers).await?;
            if resp.status == 304 {
                return Ok(ProviderFetchResult::NotModified);
            }
            if resp.status != 200 {
                return Err(SourceError::Http(format!(
                    "Fontshare API returned HTTP {}",
                    resp.status
                )));
            }

            let raw = String::from_utf8_lossy(&resp.body);
            let entries = parse_fontshare_json(&raw)?;

            Ok(ProviderFetchResult::Updated {
                entries,
                etag: resp.etag,
                last_modified: resp.last_modified,
            })
        })
    }
}

#[derive(Debug, Deserialize)]
struct FsRoot {
    #[serde(default)]
    fonts: Vec<FsFont>,
}

#[derive(Debug, Deserialize)]
struct FsFont {
    slug: String,
    name: String,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    foundry: Option<FsFoundry>,
    #[serde(default)]
    designers: Vec<FsDesigner>,
    #[serde(default)]
    is_variable: bool,
    #[serde(default)]
    styles: Vec<FsStyle>,
    #[serde(default)]
    axes: Vec<FsAxis>,
}

#[derive(Debug, Deserialize)]
struct FsFoundry {
    name: String,
}

#[derive(Debug, Deserialize)]
struct FsDesigner {
    name: String,
}

#[derive(Debug, Deserialize)]
struct FsStyle {
    name: String,
    #[serde(default)]
    weight: Option<FsWeight>,
    #[serde(default)]
    is_italic: bool,
    #[serde(default)]
    is_variable: bool,
}

#[derive(Debug, Deserialize)]
struct FsWeight {
    #[serde(default)]
    weight: Option<u16>,
}

#[derive(Debug, Deserialize)]
struct FsAxis {
    tag: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    min: f32,
    #[serde(default)]
    default: f32,
    #[serde(default)]
    max: f32,
}

/// Parses the Fontshare `/v2/fonts` JSON payload.
pub fn parse_fontshare_json(raw: &str) -> Result<Vec<CatalogEntry>> {
    let parsed: FsRoot = serde_json::from_str(raw)?;
    let mut entries = Vec::with_capacity(parsed.fonts.len());

    for font in parsed.fonts {
        let slug = slugify_family(if font.slug.trim().is_empty() {
            &font.name
        } else {
            &font.slug
        });

        let designer = if !font.designers.is_empty() {
            Some(
                font.designers
                    .into_iter()
                    .map(|d| d.name)
                    .collect::<Vec<_>>()
                    .join(", "),
            )
        } else {
            font.foundry.map(|f| f.name)
        };

        let axes: Vec<AxisInfo> = font
            .axes
            .into_iter()
            .map(|a| AxisInfo {
                tag: a.tag,
                name: a.name,
                min_value: a.min,
                default_value: a.default,
                max_value: a.max,
            })
            .collect();

        let is_variable =
            font.is_variable || !axes.is_empty() || font.styles.iter().any(|s| s.is_variable);

        let styles: Vec<CatalogStyle> = font
            .styles
            .into_iter()
            .map(|s| CatalogStyle {
                name: s.name,
                weight: s.weight.and_then(|w| w.weight).unwrap_or(400),
                style: if s.is_italic {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                },
                format: if s.is_variable {
                    FontFormat::Ttf
                } else {
                    FontFormat::Otf
                },
                is_variable: s.is_variable,
                download_url: None,
            })
            .collect();

        let mut tags = BTreeSet::new();
        if let Some(cat) = font.category {
            let norm = normalize_tag(&cat);
            if !norm.is_empty() {
                tags.insert(norm);
            }
        }
        if is_variable {
            tags.insert("variable".to_string());
        }

        entries.push(CatalogEntry {
            provider: ProviderKind::Fontshare,
            provider_font_id: font.slug.clone(),
            slug,
            name: font.name,
            designer,
            license: LicenseKind::ItfFree,
            license_url: Some("https://www.fontshare.com/licenses/itf-ffl".to_string()),
            homepage_url: Some(format!("https://www.fontshare.com/fonts/{}", font.slug)),
            is_variable,
            axes,
            styles,
            download_url: Some(format!(
                "https://api.fontshare.com/v2/fonts/download/{}",
                font.slug
            )),
            preview_font_url: None,
            tags,
            tag_weights: BTreeMap::new(),
        });
    }

    Ok(entries)
}

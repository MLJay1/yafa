use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use yafa_core::{FontFormat, FontStyle, LicenseKind, normalize_tag, slugify_family};

use crate::error::Result;
use crate::http::{BoxFuture, HttpClient, HttpRequestHeaders};
use crate::model::{CatalogEntry, CatalogStyle, ProviderKind, canonicalize_tags};
use crate::provider::{FontProvider, ProviderFetchResult};
use crate::providers::parse_items;

pub const DEFAULT_FONT_SQUIRREL_API_URL: &str = "https://www.fontsquirrel.com/api/fontlist/all";

/// Client-side Font Squirrel public JSON API provider.
///
/// The website sorts fonts by mood as well, but the API doesn't say so (checked in December 2026):
/// lists and family details have only one of 17 categories, `/api/taglist` answers with nothing
/// but "test", and `/api/fontlist/<tag>` is empty for every tag.
#[derive(Debug, Clone)]
pub struct FontSquirrelProvider {
    api_url: String,
}

impl Default for FontSquirrelProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl FontSquirrelProvider {
    pub fn new() -> Self {
        Self {
            api_url: DEFAULT_FONT_SQUIRREL_API_URL.to_string(),
        }
    }

    pub fn with_url(api_url: impl Into<String>) -> Self {
        Self {
            api_url: api_url.into(),
        }
    }
}

impl FontProvider for FontSquirrelProvider {
    fn id(&self) -> &'static str {
        "font_squirrel"
    }

    fn display_name(&self) -> &'static str {
        "Font Squirrel"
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
            let resp = resp.require_ok(&self.api_url)?;

            let raw = String::from_utf8_lossy(&resp.body);
            let entries = parse_font_squirrel_json(&raw)?;

            Ok(ProviderFetchResult::Updated {
                entries,
                etag: resp.etag,
                last_modified: resp.last_modified,
            })
        })
    }
}

#[derive(Debug, Deserialize)]
struct SqFont {
    family_name: String,
    family_urlname: String,
    #[serde(default)]
    foundry_name: Option<String>,
    #[serde(default)]
    classification: Option<String>,
    #[serde(default)]
    family_count: Option<String>,
}

/// Parses the Font Squirrel `/api/fontlist/all` JSON array.
pub fn parse_font_squirrel_json(raw: &str) -> Result<Vec<CatalogEntry>> {
    let items: Vec<SqFont> = parse_items(serde_json::from_str(raw)?)?;
    let mut entries = Vec::with_capacity(items.len());

    for item in items {
        let slug = slugify_family(&item.family_name);
        let mut tags = BTreeSet::new();
        if let Some(class) = item.classification {
            let norm = normalize_tag(&class);
            if !norm.is_empty() {
                tags.insert(norm);
            }
        }
        canonicalize_tags(&mut tags);

        let foundry = item.foundry_name.filter(|s| !s.trim().is_empty());
        let style_count = item
            .family_count
            .as_deref()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(1)
            .clamp(1, 64);
        let styles: Vec<CatalogStyle> = (0..style_count)
            .map(|idx| CatalogStyle {
                name: format!("Style {}", idx + 1),
                weight: 400,
                style: FontStyle::Normal,
                format: FontFormat::Otf,
                is_variable: false,
                download_url: None,
            })
            .collect();

        let urlname = item.family_urlname.trim();
        entries.push(CatalogEntry {
            provider: ProviderKind::FontSquirrel,
            provider_font_id: if urlname.is_empty() {
                slug.clone()
            } else {
                urlname.to_string()
            },
            slug,
            name: item.family_name,
            designer: foundry.clone(),
            foundry,
            license: LicenseKind::CommercialFree,
            license_url: None,
            homepage_url: (!urlname.is_empty())
                .then(|| format!("https://www.fontsquirrel.com/fonts/{urlname}")),
            is_variable: false,
            axes: Vec::new(),
            styles,
            download_url: (!urlname.is_empty())
                .then(|| format!("https://www.fontsquirrel.com/fonts/download/{urlname}")),
            version: None,
            preview_font_url: None,
            tags,
            tag_weights: BTreeMap::new(),
            popularity_score: None,
            missing_charsets: Vec::new(),
            scripts: BTreeSet::from(["latin".to_string()]),
            date_added: None,
        });
    }

    Ok(entries)
}

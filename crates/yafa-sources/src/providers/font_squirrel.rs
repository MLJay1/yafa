use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use yafa_core::{LicenseKind, normalize_tag, slugify_family};

use crate::error::{Result, SourceError};
use crate::http::{BoxFuture, HttpClient, HttpRequestHeaders};
use crate::model::{CatalogEntry, ProviderKind};
use crate::provider::{FontProvider, ProviderFetchResult};

pub const DEFAULT_FONT_SQUIRREL_API_URL: &str = "https://www.fontsquirrel.com/api/fontlist/all";

/// Client-side Font Squirrel public JSON API provider.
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
            if resp.status != 200 {
                return Err(SourceError::Http(format!(
                    "Font Squirrel API returned HTTP {}",
                    resp.status
                )));
            }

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
}

/// Parses the Font Squirrel `/api/fontlist/all` JSON array.
pub fn parse_font_squirrel_json(raw: &str) -> Result<Vec<CatalogEntry>> {
    let items: Vec<SqFont> = serde_json::from_str(raw)?;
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

        entries.push(CatalogEntry {
            provider: ProviderKind::FontSquirrel,
            provider_font_id: item.family_urlname.clone(),
            slug,
            name: item.family_name,
            designer: item.foundry_name.filter(|s| !s.trim().is_empty()),
            license: LicenseKind::CommercialFree,
            license_url: None,
            homepage_url: Some(format!(
                "https://www.fontsquirrel.com/fonts/{}",
                item.family_urlname
            )),
            is_variable: false,
            axes: Vec::new(),
            styles: Vec::new(),
            download_url: Some(format!(
                "https://www.fontsquirrel.com/fonts/download/{}",
                item.family_urlname
            )),
            preview_font_url: None,
            tags,
            tag_weights: BTreeMap::new(),
        });
    }

    Ok(entries)
}

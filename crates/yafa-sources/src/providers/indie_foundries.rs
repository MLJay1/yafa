use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use yafa_core::{LicenseKind, normalize_tag, slugify_family};

use crate::error::Result;
use crate::http::{BoxFuture, HttpClient, HttpRequestHeaders};
use crate::model::{CatalogEntry, ProviderKind, canonicalize_tags};
use crate::provider::{FontProvider, ProviderFetchResult};
use crate::providers::parse_items;

const DEFAULT_INDIE_MANIFEST_JSON: &str = r#"[
  {
    "name": "League Spartan",
    "designer": "The League of Moveable Type",
    "license": "ofl",
    "is_variable": true,
    "homepage_url": "https://www.theleagueofmoveabletype.com/league-spartan",
    "download_url": "https://github.com/theleagueof/league-spartan/releases/download/2.220/LeagueSpartan-2.220.zip",
    "tags": ["sans-serif", "geometric", "display", "variable"],
    "date_added": "2020-01-15"
  },
  {
    "name": "League Gothic",
    "designer": "The League of Moveable Type",
    "license": "ofl",
    "is_variable": false,
    "homepage_url": "https://www.theleagueofmoveabletype.com/league-gothic",
    "download_url": "https://github.com/theleagueof/league-gothic/releases/download/1.601/LeagueGothic-1.601.zip",
    "tags": ["sans-serif", "condensed", "display"],
    "date_added": "2020-01-10"
  },
  {
    "name": "Avara",
    "designer": "Velvetyne Type Foundry",
    "license": "ofl",
    "is_variable": false,
    "homepage_url": "https://velvetyne.fr/fonts/avara/",
    "download_url": "https://gitlab.com/velvetyne/avara/-/archive/master/avara-master.zip",
    "tags": ["serif", "display", "editorial"],
    "date_added": "2019-06-01"
  },
  {
    "name": "Sporting Grotesque",
    "designer": "Velvetyne Type Foundry",
    "license": "ofl",
    "is_variable": false,
    "homepage_url": "https://velvetyne.fr/fonts/sporting-grotesque/",
    "download_url": "https://gitlab.com/velvetyne/Sporting-Grotesque/-/archive/main/Sporting-Grotesque-main.zip",
    "tags": ["sans-serif", "grotesque", "modern"],
    "date_added": "2019-04-01"
  },
  {
    "name": "Uncut Sans",
    "designer": "Uncut.wtf",
    "license": "ofl",
    "is_variable": true,
    "homepage_url": "https://uncut.wtf/sans-serif/uncut-sans/",
    "download_url": "https://github.com/kaspernordkvist/uncut_sans/archive/refs/heads/main.zip",
    "tags": ["sans-serif", "neo-grotesque", "variable", "modern"],
    "date_added": "2022-09-01"
  }
]"#;

/// Curated open-licensed indie foundries provider (Velvetyne, League of Moveable Type, Uncut.wtf).
#[derive(Debug, Clone, Default)]
pub struct IndieFoundriesProvider {
    manifest_url: Option<String>,
}

impl IndieFoundriesProvider {
    /// Serves the embedded curated indie foundry manifest offline.
    pub fn new() -> Self {
        Self { manifest_url: None }
    }

    /// Fetches a remote JSON manifest with conditional ETag/`304` support.
    pub fn with_url(manifest_url: impl Into<String>) -> Self {
        Self {
            manifest_url: Some(manifest_url.into()),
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
            let Some(url) = &self.manifest_url else {
                let entries = parse_indie_manifest_json(DEFAULT_INDIE_MANIFEST_JSON)?;
                return Ok(ProviderFetchResult::Updated {
                    entries,
                    etag: None,
                    last_modified: None,
                });
            };

            let resp = http.get(url, headers).await?;
            if resp.status == 304 {
                return Ok(ProviderFetchResult::NotModified);
            }
            let resp = resp.require_ok(url)?;

            let raw = String::from_utf8_lossy(&resp.body);
            let entries = parse_indie_manifest_json(&raw)?;
            Ok(ProviderFetchResult::Updated {
                entries,
                etag: resp.etag,
                last_modified: resp.last_modified,
            })
        })
    }
}

#[derive(Debug, Deserialize)]
struct IndieItem {
    name: String,
    #[serde(default)]
    designer: Option<String>,
    #[serde(default)]
    foundry: Option<String>,
    #[serde(default)]
    license: Option<String>,
    #[serde(default)]
    is_variable: bool,
    #[serde(default)]
    homepage_url: Option<String>,
    #[serde(default)]
    download_url: Option<String>,
    #[serde(default)]
    preview_font_url: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    date_added: Option<String>,
}

/// Parses an indie foundry manifest JSON array.
pub fn parse_indie_manifest_json(raw: &str) -> Result<Vec<CatalogEntry>> {
    let items: Vec<IndieItem> = parse_items(serde_json::from_str(raw)?)?;
    let mut entries = Vec::with_capacity(items.len());

    for item in items {
        let slug = slugify_family(&item.name);
        let mut tags: BTreeSet<String> = item
            .tags
            .into_iter()
            .map(|t| normalize_tag(&t))
            .filter(|t| !t.is_empty())
            .collect();
        canonicalize_tags(&mut tags);
        let license = item
            .license
            .as_deref()
            .map(LicenseKind::from_str_lossy)
            .unwrap_or_default();
        let foundry = item.foundry.or_else(|| item.designer.clone());

        entries.push(CatalogEntry {
            provider: ProviderKind::IndieFoundries,
            provider_font_id: slug.clone(),
            slug,
            name: item.name,
            designer: item.designer,
            foundry,
            license,
            license_url: None,
            homepage_url: item.homepage_url,
            is_variable: item.is_variable,
            axes: Vec::new(),
            styles: Vec::new(),
            download_url: item.download_url,
            preview_font_url: item
                .preview_font_url
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            tags,
            tag_weights: BTreeMap::new(),
            popularity_score: Some(500.0),
            missing_charsets: Vec::new(),
            scripts: BTreeSet::from(["latin".to_string()]),
            date_added: item.date_added,
        });
    }

    Ok(entries)
}

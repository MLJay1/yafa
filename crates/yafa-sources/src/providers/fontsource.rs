use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use yafa_core::{
    FontFormat, FontStyle, LicenseKind, normalize_tag, scripts_of_charsets, slugify_family,
};

use crate::error::Result;
use crate::http::{BoxFuture, HttpClient, HttpRequestHeaders};
use crate::install::fontsource_file_url;
use crate::model::{CatalogEntry, CatalogStyle, ProviderKind, canonicalize_tags};
use crate::provider::{FontProvider, ProviderFetchResult};
use crate::providers::parse_items;

pub const DEFAULT_FONTSOURCE_API_URL: &str = "https://api.fontsource.org/v1/fonts";

/// Client-side Fontsource Open catalog provider.
///
/// Ingests Fontsource's community / non-Google open-source font collection (`type == "other"`),
/// surfacing 800+ high-craft open fonts (e.g., 0xProto, Adwaita Sans/Mono, Geist, Maple Mono,
/// Monaspace, Commit Mono, Mona Sans, Departure Mono) with previews and downloads from
/// jsDelivr.
#[derive(Debug, Clone)]
pub struct FontsourceProvider {
    api_url: String,
}

impl Default for FontsourceProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl FontsourceProvider {
    pub fn new() -> Self {
        Self {
            api_url: DEFAULT_FONTSOURCE_API_URL.to_string(),
        }
    }

    pub fn with_url(api_url: impl Into<String>) -> Self {
        Self {
            api_url: api_url.into(),
        }
    }
}

impl FontProvider for FontsourceProvider {
    fn id(&self) -> &'static str {
        "fontsource"
    }

    fn display_name(&self) -> &'static str {
        "Fontsource Open"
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
            let entries = parse_fontsource_json(&raw)?;
            Ok(ProviderFetchResult::Updated {
                entries,
                etag: resp.etag,
                last_modified: resp.last_modified,
            })
        })
    }
}

#[derive(Debug, Deserialize)]
struct FontsourceItem {
    id: String,
    family: String,
    #[serde(default)]
    subsets: Vec<String>,
    #[serde(default)]
    weights: Vec<u16>,
    #[serde(default)]
    styles: Vec<String>,
    #[serde(rename = "defSubset", default)]
    def_subset: Option<String>,
    #[serde(rename = "lastModified", default)]
    last_modified: Option<String>,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    license: Option<String>,
    #[serde(rename = "type", default)]
    source_type: Option<String>,
}

/// Parses Fontsource `/v1/fonts` JSON, selecting community non-Google open-source fonts.
pub fn parse_fontsource_json(raw: &str) -> Result<Vec<CatalogEntry>> {
    let items: Vec<FontsourceItem> = parse_items(serde_json::from_str(raw)?)?;
    let mut entries = Vec::new();

    for item in items {
        // Google Fonts entries are already fetched with rich expressive tags by GoogleFontsProvider.
        if item
            .source_type
            .as_deref()
            .is_some_and(|t| t.eq_ignore_ascii_case("google"))
        {
            continue;
        }
        // Every file covers a single character set; previews and downloads use the main one.
        let def_subset = item
            .def_subset
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                item.subsets
                    .iter()
                    .map(String::as_str)
                    .map(str::trim)
                    .find(|s| !s.is_empty())
            })
            .unwrap_or("latin")
            .to_string();

        let missing_charsets = item
            .subsets
            .iter()
            .filter(|subset| **subset != def_subset)
            .map(|subset| match subset.as_str() {
                "extra" => "additional symbols".to_string(),
                "latin-ext" => "extended Latin".to_string(),
                other => other.replace('-', " "),
            })
            .collect();

        let slug = slugify_family(&item.family);
        let weights = if item.weights.is_empty() {
            vec![400]
        } else {
            item.weights.clone()
        };
        let style_names = if item.styles.is_empty() {
            vec!["normal".to_string()]
        } else {
            item.styles.clone()
        };

        let preview_weight = weights
            .iter()
            .copied()
            .min_by_key(|w| w.abs_diff(400))
            .unwrap_or(400);
        let preview_style = if style_names.iter().any(|s| s == "normal") {
            "normal"
        } else {
            style_names[0].as_str()
        };

        let mut styles = Vec::new();
        for &w in &weights {
            for st in &style_names {
                let is_italic = st.eq_ignore_ascii_case("italic");
                styles.push(CatalogStyle {
                    name: if is_italic {
                        format!("{w} Italic")
                    } else {
                        format!("{w}")
                    },
                    weight: w,
                    style: if is_italic {
                        FontStyle::Italic
                    } else {
                        FontStyle::Normal
                    },
                    format: FontFormat::Ttf,
                    // The files Fontsource offers have a fixed weight, even for variable fonts.
                    is_variable: false,
                    download_url: Some(fontsource_file_url(&item.id, &def_subset, w, st)),
                });
            }
        }

        let mut tags = BTreeSet::new();
        if let Some(cat) = &item.category {
            let norm = normalize_tag(cat);
            if !norm.is_empty() {
                tags.insert(norm);
            }
        }
        infer_tags_from_family_name(&item.family, &mut tags);
        canonicalize_tags(&mut tags);

        let license = item
            .license
            .as_deref()
            .map(LicenseKind::from_spdx)
            .unwrap_or_default();

        entries.push(CatalogEntry {
            provider: ProviderKind::Fontsource,
            provider_font_id: item.id.clone(),
            slug,
            name: item.family,
            designer: None,
            foundry: Some("Fontsource Open".to_string()),
            license,
            license_url: None,
            homepage_url: Some(format!("https://fontsource.org/fonts/{}", item.id)),
            is_variable: false,
            axes: Vec::new(),
            styles,
            download_url: Some(format!("https://api.fontsource.org/v1/fonts/{}", item.id)),
            version: None,
            preview_font_url: Some(fontsource_file_url(
                &item.id,
                &def_subset,
                preview_weight,
                preview_style,
            )),
            tags,
            tag_weights: BTreeMap::new(),
            popularity_score: None,
            missing_charsets,
            scripts: scripts_of_charsets([def_subset.as_str()]),
            date_added: item.last_modified.filter(|s| s.len() >= 10),
        });
    }

    Ok(entries)
}

fn infer_tags_from_family_name(name: &str, tags: &mut BTreeSet<String>) {
    let lower = name.to_ascii_lowercase();
    if lower.contains("mono") || lower.contains("code") || lower.contains("proto") {
        tags.insert("coding".to_string());
        tags.insert("monospace".to_string());
    }
    if lower.contains("pixel") || lower.contains("bitmap") || lower.contains("8bit") {
        tags.insert("pixel".to_string());
    }
    if lower.contains("grotesk") || lower.contains("grotesque") {
        tags.insert("grotesque".to_string());
    }
    if lower.contains("slab") {
        tags.insert("slab".to_string());
    }
    if lower.contains("round") {
        tags.insert("rounded".to_string());
    }
    if lower.contains("display") || lower.contains("poster") || lower.contains("title") {
        tags.insert("display".to_string());
    }
    if lower.contains("script") || lower.contains("hand") || lower.contains("brush") {
        tags.insert("handwriting".to_string());
    }
}

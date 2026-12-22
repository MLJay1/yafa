use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use yafa_core::{AxisInfo, FontFormat, FontStyle, LicenseKind, normalize_tag, slugify_family};

use crate::error::{Result, SourceError};
use crate::http::{BoxFuture, HttpClient, HttpRequestHeaders};
use crate::model::{CatalogEntry, CatalogStyle, ProviderKind};
use crate::provider::{FontProvider, ProviderFetchResult};

pub const DEFAULT_GOOGLE_METADATA_URL: &str = "https://fonts.google.com/metadata/fonts";
pub const DEFAULT_GOOGLE_TAGS_CSV_URL: &str =
    "https://raw.githubusercontent.com/google/fonts/main/tags/all/families.csv";

/// Client-side Google Fonts provider combining `metadata/fonts` and expressive tags CSV.
#[derive(Debug, Clone)]
pub struct GoogleFontsProvider {
    metadata_url: String,
    tags_csv_url: String,
}

impl Default for GoogleFontsProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl GoogleFontsProvider {
    pub fn new() -> Self {
        Self {
            metadata_url: DEFAULT_GOOGLE_METADATA_URL.to_string(),
            tags_csv_url: DEFAULT_GOOGLE_TAGS_CSV_URL.to_string(),
        }
    }

    pub fn with_urls(metadata_url: impl Into<String>, tags_csv_url: impl Into<String>) -> Self {
        Self {
            metadata_url: metadata_url.into(),
            tags_csv_url: tags_csv_url.into(),
        }
    }
}

impl FontProvider for GoogleFontsProvider {
    fn id(&self) -> &'static str {
        "google_fonts"
    }

    fn display_name(&self) -> &'static str {
        "Google Fonts"
    }

    fn fetch_catalog<'a>(
        &'a self,
        http: &'a dyn HttpClient,
        headers: &'a HttpRequestHeaders,
    ) -> BoxFuture<'a, Result<ProviderFetchResult>> {
        Box::pin(async move {
            let meta_resp = http.get(&self.metadata_url, headers).await?;
            if meta_resp.status == 304 {
                return Ok(ProviderFetchResult::NotModified);
            }
            if meta_resp.status != 200 {
                return Err(SourceError::Http(format!(
                    "Google Fonts metadata returned HTTP {}",
                    meta_resp.status
                )));
            }

            let raw_meta = String::from_utf8_lossy(&meta_resp.body);
            let mut entries = parse_metadata_json(&raw_meta)?;

            // Fetch expressive mood tags best-effort (do not fail catalog sync if CSV is unreachable).
            let empty_headers = HttpRequestHeaders::default();
            if let Ok(csv_resp) = http.get(&self.tags_csv_url, &empty_headers).await
                && csv_resp.status == 200
            {
                let csv_text = String::from_utf8_lossy(&csv_resp.body);
                let tag_map = parse_tags_csv(&csv_text);
                for entry in &mut entries {
                    if let Some(weighted_tags) = tag_map.get(&entry.slug) {
                        for (tag, weight) in weighted_tags {
                            entry.tags.insert(tag.clone());
                            entry
                                .tag_weights
                                .entry(tag.clone())
                                .and_modify(|existing| {
                                    if *weight > *existing {
                                        *existing = *weight;
                                    }
                                })
                                .or_insert(*weight);
                        }
                    }
                }
            }

            Ok(ProviderFetchResult::Updated {
                entries,
                etag: meta_resp.etag,
                last_modified: meta_resp.last_modified,
            })
        })
    }
}

#[derive(Debug, Deserialize)]
struct GfMetadataRoot {
    #[serde(rename = "familyMetadataList", default)]
    family_metadata_list: Vec<GfFamily>,
}

#[derive(Debug, Deserialize)]
struct GfFamily {
    family: String,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    designers: Vec<String>,
    #[serde(default)]
    axes: Vec<GfAxis>,
    #[serde(default)]
    fonts: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    license: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GfAxis {
    tag: String,
    #[serde(default)]
    min: f32,
    #[serde(default)]
    max: f32,
    #[serde(default, rename = "defaultValue")]
    default_value: Option<f32>,
}

/// Parses Google Fonts `metadata/fonts` JSON (stripping the leading `)]}'` XSSI prefix).
pub fn parse_metadata_json(raw: &str) -> Result<Vec<CatalogEntry>> {
    let trimmed = raw.trim_start();
    let json_body = trimmed
        .strip_prefix(")]}'")
        .map(str::trim_start)
        .unwrap_or(trimmed);
    let parsed: GfMetadataRoot = serde_json::from_str(json_body)?;

    let mut entries = Vec::with_capacity(parsed.family_metadata_list.len());
    for fam in parsed.family_metadata_list {
        let slug = slugify_family(&fam.family);
        let designer = if fam.designers.is_empty() {
            None
        } else {
            Some(fam.designers.join(", "))
        };

        let axes: Vec<AxisInfo> = fam
            .axes
            .into_iter()
            .map(|a| AxisInfo {
                tag: a.tag,
                name: None,
                min_value: a.min,
                default_value: a.default_value.unwrap_or({
                    if a.min <= 400.0 && a.max >= 400.0 {
                        400.0
                    } else {
                        a.min
                    }
                }),
                max_value: a.max,
            })
            .collect();
        let is_variable = !axes.is_empty();

        let mut tags = BTreeSet::new();
        if let Some(cat) = fam.category {
            let norm = normalize_tag(&cat);
            if !norm.is_empty() {
                tags.insert(norm);
            }
        }
        if is_variable {
            tags.insert("variable".to_string());
        }

        let styles: Vec<CatalogStyle> = fam
            .fonts
            .keys()
            .map(|key| {
                let is_italic = key.ends_with('i');
                let weight_str = key.trim_end_matches('i');
                let weight = weight_str.parse::<u16>().unwrap_or(400);
                CatalogStyle {
                    name: key.clone(),
                    weight,
                    style: if is_italic {
                        FontStyle::Italic
                    } else {
                        FontStyle::Normal
                    },
                    format: FontFormat::Ttf,
                    is_variable,
                    download_url: None,
                }
            })
            .collect();

        let license = fam
            .license
            .as_deref()
            .map(LicenseKind::infer_from_text)
            .unwrap_or(LicenseKind::Ofl);
        let license = if license == LicenseKind::Unknown {
            LicenseKind::Ofl
        } else {
            license
        };

        let encoded_family = encode_query_component(&fam.family);
        let download_url = Some(format!(
            "https://fonts.google.com/download?family={encoded_family}"
        ));
        let homepage_url = Some(format!(
            "https://fonts.google.com/specimen/{encoded_family}"
        ));

        entries.push(CatalogEntry {
            provider: ProviderKind::GoogleFonts,
            provider_font_id: slug.clone(),
            slug,
            name: fam.family,
            designer,
            license,
            license_url: None,
            homepage_url,
            is_variable,
            axes,
            styles,
            download_url,
            preview_font_url: None,
            tags,
            tag_weights: BTreeMap::new(),
        });
    }

    Ok(entries)
}

/// Parses Google Fonts `tags/all/families.csv` (`Family,Group/Tag,Weight`).
pub fn parse_tags_csv(csv: &str) -> BTreeMap<String, Vec<(String, f32)>> {
    let mut map: BTreeMap<String, Vec<(String, f32)>> = BTreeMap::new();

    for line in csv.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.splitn(3, ',');
        let Some(family) = parts.next().map(str::trim) else {
            continue;
        };
        let Some(raw_tag) = parts.next().map(str::trim) else {
            continue;
        };
        let weight = parts
            .next()
            .and_then(|w| w.trim().parse::<f32>().ok())
            .unwrap_or(50.0);

        if family.eq_ignore_ascii_case("family") || family.is_empty() || raw_tag.is_empty() {
            continue;
        }

        // Extract the leaf expressive tag after the last `/` (e.g. `/Expressive/Friendly` -> `friendly`).
        let leaf = raw_tag.rsplit('/').next().unwrap_or(raw_tag);
        let norm_tag = normalize_tag(leaf);
        if norm_tag.is_empty() {
            continue;
        }

        let slug = slugify_family(family);
        map.entry(slug).or_default().push((norm_tag, weight));
    }

    map
}

fn encode_query_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            b => {
                use std::fmt::Write;
                let _ = write!(&mut out, "%{b:02X}");
            }
        }
    }
    out
}

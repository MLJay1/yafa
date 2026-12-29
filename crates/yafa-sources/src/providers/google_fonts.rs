use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use yafa_core::{
    AxisInfo, FontFormat, FontStyle, LicenseKind, normalize_tag, scripts_of_charsets,
    slugify_family,
};

use crate::error::Result;
use crate::http::{BoxFuture, HttpClient, HttpRequestHeaders};
use crate::model::{CatalogEntry, CatalogStyle, ProviderKind, canonicalize_tags};
use crate::preview_cache::{VARIABLE_FRAGMENT, VARIABLE_ITALIC_FRAGMENT};
use crate::provider::{FontProvider, ProviderFetchResult};
use crate::providers::parse_items;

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
            let meta_resp = meta_resp.require_ok(&self.metadata_url)?;

            let raw_meta = String::from_utf8_lossy(&meta_resp.body);
            let mut entries = parse_metadata_json(&raw_meta)?;

            // Fetch expressive mood tags best-effort (do not fail catalog sync if CSV is unreachable).
            // Only cache ETag/Last-Modified when tags also succeeded so a transient CSV failure
            // doesn't leave all Google Fonts tagless until metadata/fonts changes.
            let empty_headers = HttpRequestHeaders::default();
            let mut tags_loaded = false;
            if let Ok(csv_resp) = http.get(&self.tags_csv_url, &empty_headers).await
                && csv_resp.status == 200
            {
                tags_loaded = true;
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
                        canonicalize_tags(&mut entry.tags);
                    }
                }
            }

            Ok(ProviderFetchResult::Updated {
                entries,
                etag: tags_loaded.then_some(meta_resp.etag).flatten(),
                last_modified: tags_loaded.then_some(meta_resp.last_modified).flatten(),
            })
        })
    }
}

#[derive(Debug, Deserialize)]
struct GfMetadataRoot {
    #[serde(rename = "familyMetadataList", default)]
    family_metadata_list: Vec<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct GfFamily {
    family: String,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    stroke: Option<String>,
    #[serde(default)]
    classifications: Vec<String>,
    #[serde(default)]
    subsets: Vec<String>,
    #[serde(default)]
    designers: Vec<String>,
    #[serde(default)]
    axes: Vec<GfAxis>,
    #[serde(default)]
    fonts: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    license: Option<String>,
    #[serde(rename = "isOpenSource", default)]
    is_open_source: bool,
    #[serde(default)]
    popularity: Option<u32>,
    #[serde(rename = "dateAdded", default)]
    date_added: Option<String>,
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
    for fam in parse_items::<GfFamily>(parsed.family_metadata_list)? {
        let slug = slugify_family(&fam.family);
        let designer = if fam.designers.is_empty() {
            None
        } else {
            Some(fam.designers.join(", "))
        };
        let foundry = fam.designers.first().cloned();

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
        if let Some(stroke) = fam.stroke {
            let norm = normalize_tag(&stroke);
            if !norm.is_empty() {
                tags.insert(norm);
            }
        }
        for class in fam.classifications {
            let norm = normalize_tag(&class);
            if !norm.is_empty() {
                tags.insert(norm);
            }
        }
        if is_variable {
            tags.insert("variable".to_string());
        }
        canonicalize_tags(&mut tags);

        let encoded_family = encode_query_component(&fam.family);

        let mut styles: Vec<CatalogStyle> = fam
            .fonts
            .keys()
            .map(|key| {
                let is_italic = key.ends_with('i');
                let weight_str = key.trim_end_matches('i');
                let weight = weight_str.parse::<u16>().unwrap_or(400);
                let style_preview_url = if is_italic {
                    format!(
                        "https://fonts.googleapis.com/css2?family={encoded_family}:ital,wght@1,{weight}"
                    )
                } else {
                    format!(
                        "https://fonts.googleapis.com/css2?family={encoded_family}:wght@{weight}"
                    )
                };
                CatalogStyle {
                    name: format_weight_label(weight, is_italic),
                    weight,
                    style: if is_italic {
                        FontStyle::Italic
                    } else {
                        FontStyle::Normal
                    },
                    format: FontFormat::Ttf,
                    // Google's stylesheets serve one fixed weight each.
                    is_variable: false,
                    download_url: Some(style_preview_url),
                }
            })
            .collect();

        let license = fam
            .license
            .as_deref()
            .map(LicenseKind::from_spdx)
            // The catalog no longer names the license, only that the family is open source.
            // The exact license is read from the bundled license file on install.
            .unwrap_or(if fam.is_open_source {
                LicenseKind::OpenSource
            } else {
                LicenseKind::Unknown
            });

        // The legacy `/download?family=` address returns HTML.
        let download_url =
            format!("https://fonts.google.com/download/list?family={encoded_family}");
        let homepage_url = Some(format!(
            "https://fonts.google.com/specimen/{encoded_family}"
        ));
        // The address without a weight only works for families that have a regular one.
        let preview_font_url = styles
            .iter()
            .min_by_key(|s| (s.style != FontStyle::Normal, s.weight.abs_diff(400)))
            .and_then(|s| s.download_url.clone());

        // Only the download list leads to the variable font itself.
        if is_variable {
            let mut variable_style = |name: &str, style, fragment| {
                styles.push(CatalogStyle {
                    name: name.to_string(),
                    weight: 400,
                    style,
                    format: FontFormat::Ttf,
                    is_variable: true,
                    download_url: Some(format!("{download_url}{fragment}")),
                });
            };
            let has = |italic| fam.fonts.keys().any(|key| key.ends_with('i') == italic);
            if has(false) {
                variable_style("Variable", FontStyle::Normal, VARIABLE_FRAGMENT);
            }
            if has(true) {
                variable_style(
                    "Variable Italic",
                    FontStyle::Italic,
                    VARIABLE_ITALIC_FRAGMENT,
                );
            }
        }
        let popularity_score = fam
            .popularity
            .map(|rank| 1_000_000.0 / (rank.max(1) as f64));

        entries.push(CatalogEntry {
            provider: ProviderKind::GoogleFonts,
            provider_font_id: slug.clone(),
            slug,
            name: fam.family,
            designer,
            foundry,
            license,
            license_url: None,
            homepage_url,
            is_variable,
            axes,
            styles,
            download_url: Some(download_url),
            version: None,
            preview_font_url,
            tags,
            tag_weights: BTreeMap::new(),
            popularity_score,
            missing_charsets: Vec::new(),
            scripts: scripts_of_charsets(fam.subsets.iter().map(String::as_str)),
            date_added: fam.date_added.filter(|s| !s.trim().is_empty()),
        });
    }

    Ok(entries)
}

/// Minimum Google Fonts tag score (0–100) required to attach an expressive tag.
const MIN_GOOGLE_TAG_WEIGHT: f32 = 50.0;

/// Parses Google Fonts `tags/all/families.csv`.
///
/// Supports both the live 4-column format (`Family,AxisCoord,Group/Tag,Weight`, where
/// `AxisCoord` may be empty or quoted like `"wdth,wght@100,400"`) and the legacy
/// 3-column format (`Family,Group/Tag,Weight`). Internal `/Quality/*` QA metrics and
/// weak weights `< 50` are filtered out so expressive mood tags stay high-signal.
pub fn parse_tags_csv(csv: &str) -> BTreeMap<String, Vec<(String, f32)>> {
    let mut map: BTreeMap<String, Vec<(String, f32)>> = BTreeMap::new();

    for line in csv.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let fields = split_csv_line(trimmed);
        let (family, raw_tag, weight_str) = match fields.as_slice() {
            [fam, _axis, tag, weight, ..] => (fam.as_str(), tag.as_str(), weight.as_str()),
            [fam, tag, weight] => (fam.as_str(), tag.as_str(), weight.as_str()),
            _ => continue,
        };

        let family = family.trim();
        let raw_tag = raw_tag.trim();
        if family.eq_ignore_ascii_case("family") || family.is_empty() || raw_tag.is_empty() {
            continue;
        }
        // Skip internal Google Fonts QA rubric scores (Concept, Drawing, Spacing, Wordspace).
        if raw_tag.starts_with("/Quality/") || raw_tag.starts_with("Quality/") {
            continue;
        }

        let weight = weight_str.trim().parse::<f32>().unwrap_or(50.0);
        if !weight.is_finite() || weight < MIN_GOOGLE_TAG_WEIGHT {
            continue;
        }

        // Extract the leaf expressive tag after the last `/` (e.g. `/Expressive/Playful` -> `playful`).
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

fn split_csv_line(line: &str) -> Vec<String> {
    let mut out = Vec::with_capacity(4);
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            '"' => {
                if in_quotes && chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = !in_quotes;
                }
            }
            ',' if !in_quotes => {
                out.push(std::mem::take(&mut cur));
            }
            other => cur.push(other),
        }
    }
    out.push(cur);
    out
}

fn format_weight_label(weight: u16, is_italic: bool) -> String {
    let base = match weight {
        ..=150 => "Thin",
        151..=250 => "ExtraLight",
        251..=350 => "Light",
        351..=450 => "Regular",
        451..=550 => "Medium",
        551..=650 => "SemiBold",
        651..=750 => "Bold",
        751..=850 => "ExtraBold",
        _ => "Black",
    };
    if is_italic {
        if base == "Regular" {
            "Italic".to_string()
        } else {
            format!("{base} Italic")
        }
    } else {
        base.to_string()
    }
}

pub(crate) fn encode_query_component(input: &str) -> String {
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

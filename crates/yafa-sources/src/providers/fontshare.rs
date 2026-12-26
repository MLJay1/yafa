use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use yafa_core::{AxisInfo, FontFormat, FontStyle, LicenseKind, normalize_tag, slugify_family};

use crate::error::Result;
use crate::http::{BoxFuture, HttpClient, HttpRequestHeaders};
use crate::model::{CatalogEntry, CatalogStyle, ProviderKind, canonicalize_tags};
use crate::provider::{FontProvider, ProviderFetchResult};
use crate::providers::parse_items;

pub const DEFAULT_FONTSHARE_API_URL: &str = "https://api.fontshare.com/v2/fonts?limit=100";
const MAX_FONTSHARE_PAGES: usize = 20;

/// Client-side Fontshare public JSON API provider with pagination and style tags.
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
            let mut all_entries = Vec::new();
            let mut etag = None;
            let mut last_modified = None;
            let mut offset = 0usize;

            for page in 0..MAX_FONTSHARE_PAGES {
                let page_url = if page == 0 {
                    self.api_url.clone()
                } else {
                    let sep = if self.api_url.contains('?') { '&' } else { '?' };
                    format!("{}{sep}offset={offset}", self.api_url)
                };
                let req_headers = if page == 0 {
                    headers.clone()
                } else {
                    HttpRequestHeaders::default()
                };

                let resp = http.get(&page_url, &req_headers).await?;
                if page == 0 && resp.status == 304 {
                    return Ok(ProviderFetchResult::NotModified);
                }
                // A partial list must not replace a complete one, so any missing page is an error.
                let resp = resp.require_ok(&page_url)?;

                if page == 0 {
                    etag = resp.etag;
                    last_modified = resp.last_modified;
                }

                let raw = String::from_utf8_lossy(&resp.body);
                let page = parse_fontshare_page(&raw)?;
                all_entries.extend(page.entries);
                if !page.has_more || page.listed == 0 {
                    break;
                }
                offset += page.listed;
            }

            Ok(ProviderFetchResult::Updated {
                entries: all_entries,
                etag,
                last_modified,
            })
        })
    }
}

#[derive(Debug, Deserialize)]
struct FsRoot {
    #[serde(default)]
    fonts: Vec<serde_json::Value>,
    #[serde(default)]
    has_more: bool,
}

#[derive(Debug, Deserialize)]
struct FsFont {
    slug: String,
    name: String,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    publisher: Option<FsFoundry>,
    #[serde(default)]
    foundry: Option<FsFoundry>,
    #[serde(default)]
    designers: Vec<FsDesigner>,
    #[serde(default)]
    font_tags: Vec<FsTag>,
    #[serde(default)]
    is_variable: bool,
    #[serde(default)]
    styles: Vec<FsStyle>,
    #[serde(default)]
    axes: Vec<FsAxis>,
    #[serde(default)]
    views: Option<u64>,
    #[serde(default)]
    inserted_at: Option<String>,
    #[serde(default)]
    license_type: Option<String>,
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
struct FsTag {
    name: String,
}

#[derive(Debug, Deserialize)]
struct FsStyle {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    default: bool,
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
    label: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    number: Option<u16>,
    #[serde(default)]
    weight: Option<u16>,
}

/// Fontshare renamed these fields once already, so both spellings are understood.
#[derive(Debug, Deserialize)]
struct FsAxis {
    #[serde(alias = "property")]
    tag: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(alias = "range_left")]
    min: f32,
    #[serde(alias = "range_default")]
    default: f32,
    #[serde(alias = "range_right")]
    max: f32,
}

struct FsPage {
    entries: Vec<CatalogEntry>,
    /// Fonts on the page, including unreadable ones.
    listed: usize,
    has_more: bool,
}

/// Parses the Fontshare `/v2/fonts` JSON payload into normalized catalog entries.
pub fn parse_fontshare_json(raw: &str) -> Result<Vec<CatalogEntry>> {
    Ok(parse_fontshare_page(raw)?.entries)
}

fn parse_fontshare_page(raw: &str) -> Result<FsPage> {
    let parsed: FsRoot = serde_json::from_str(raw)?;
    let listed = parsed.fonts.len();
    let mut entries = Vec::with_capacity(listed);

    for font in parse_items::<FsFont>(parsed.fonts)? {
        let slug = slugify_family(if font.slug.trim().is_empty() {
            &font.name
        } else {
            &font.slug
        });

        let foundry = font
            .publisher
            .map(|p| p.name)
            .or_else(|| font.foundry.map(|f| f.name));
        let designer = if !font.designers.is_empty() {
            Some(
                font.designers
                    .into_iter()
                    .map(|d| d.name)
                    .collect::<Vec<_>>()
                    .join(", "),
            )
        } else {
            foundry.clone()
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

        let format_style_file = |raw: &str| -> String {
            let with_scheme = if raw.starts_with("http://") || raw.starts_with("https://") {
                raw.to_string()
            } else if raw.starts_with("//") {
                format!("https:{raw}")
            } else {
                format!("https://{raw}")
            };
            if with_scheme.ends_with(".ttf") || with_scheme.ends_with(".otf") {
                with_scheme
            } else {
                format!("{with_scheme}.ttf")
            }
        };

        let preview_font_url = font
            .styles
            .iter()
            .find(|s| s.is_variable && !s.is_italic && s.file.is_some())
            .or_else(|| font.styles.iter().find(|s| s.default && s.file.is_some()))
            .or_else(|| font.styles.iter().find(|s| s.file.is_some()))
            .and_then(|s| s.file.as_deref())
            .map(format_style_file);

        let styles: Vec<CatalogStyle> = font
            .styles
            .into_iter()
            .map(|s| {
                let weight_num = s
                    .weight
                    .as_ref()
                    .and_then(|w| w.weight.or(w.number))
                    // Variable styles are listed with weight 0 or 1.
                    .filter(|weight| *weight >= 100)
                    .unwrap_or(400);
                let style_name = s
                    .name
                    .or_else(|| s.weight.as_ref().and_then(|w| w.label.clone()))
                    .or_else(|| s.weight.as_ref().and_then(|w| w.name.clone()))
                    .unwrap_or_else(|| {
                        if s.is_variable && s.is_italic {
                            "Variable Italic".to_string()
                        } else if s.is_variable {
                            "Variable".to_string()
                        } else if s.is_italic {
                            format!("{weight_num} Italic")
                        } else {
                            format!("{weight_num}")
                        }
                    });
                let style_preview_url = s.file.as_deref().map(format_style_file);
                CatalogStyle {
                    name: style_name,
                    weight: weight_num,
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
                    download_url: style_preview_url,
                }
            })
            .collect();

        let mut tags = BTreeSet::new();
        if let Some(cat) = font.category {
            let norm = normalize_tag(&cat);
            if !norm.is_empty() {
                tags.insert(norm);
            }
        }
        for ft in font.font_tags {
            let norm = normalize_tag(&ft.name);
            if !norm.is_empty() {
                tags.insert(norm);
            }
        }
        if is_variable {
            tags.insert("variable".to_string());
        }
        canonicalize_tags(&mut tags);

        let license = match font.license_type.as_deref() {
            Some("itf_ffl") | None => LicenseKind::ItfFree,
            Some("sil_ofl") => LicenseKind::Ofl,
            Some(_) => LicenseKind::Unknown,
        };

        let date_added = font
            .inserted_at
            .as_deref()
            .map(|s| s.chars().take(10).collect::<String>())
            .filter(|s| s.len() == 10);

        entries.push(CatalogEntry {
            provider: ProviderKind::Fontshare,
            provider_font_id: font.slug.clone(),
            slug,
            name: font.name,
            designer,
            foundry,
            license,
            license_url: (license == LicenseKind::ItfFree)
                .then(|| "https://www.fontshare.com/licenses/itf-ffl".to_string()),
            homepage_url: Some(format!("https://www.fontshare.com/fonts/{}", font.slug)),
            is_variable,
            axes,
            styles,
            download_url: Some(format!(
                "https://api.fontshare.com/v2/fonts/download/{}",
                font.slug
            )),
            preview_font_url,
            tags,
            tag_weights: BTreeMap::new(),
            popularity_score: font.views.map(|v| v as f64),
            missing_charsets: Vec::new(),
            date_added,
        });
    }

    Ok(FsPage {
        entries,
        listed,
        has_more: parsed.has_more,
    })
}

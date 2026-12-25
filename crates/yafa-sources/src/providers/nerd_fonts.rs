use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use yafa_core::{FontFormat, FontStyle, LicenseKind, slugify_family};

use crate::error::{Result, SourceError};
use crate::http::{BoxFuture, HttpClient, HttpRequestHeaders};
use crate::model::{CatalogEntry, CatalogStyle, ProviderKind, canonicalize_tags};
use crate::provider::{FontProvider, ProviderFetchResult};

pub const DEFAULT_NERD_FONTS_MANIFEST_URL: &str =
    "https://raw.githubusercontent.com/ryanoasis/nerd-fonts/master/bin/scripts/lib/fonts.json";

/// Client-side Nerd Fonts catalog provider (70+ icon-patched developer & terminal fonts).
#[derive(Debug, Clone)]
pub struct NerdFontsProvider {
    manifest_url: String,
}

impl Default for NerdFontsProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl NerdFontsProvider {
    pub fn new() -> Self {
        Self {
            manifest_url: DEFAULT_NERD_FONTS_MANIFEST_URL.to_string(),
        }
    }

    pub fn with_url(manifest_url: impl Into<String>) -> Self {
        Self {
            manifest_url: manifest_url.into(),
        }
    }
}

impl FontProvider for NerdFontsProvider {
    fn id(&self) -> &'static str {
        "nerd_fonts"
    }

    fn display_name(&self) -> &'static str {
        "Nerd Fonts"
    }

    fn fetch_catalog<'a>(
        &'a self,
        http: &'a dyn HttpClient,
        headers: &'a HttpRequestHeaders,
    ) -> BoxFuture<'a, Result<ProviderFetchResult>> {
        Box::pin(async move {
            let resp = http.get(&self.manifest_url, headers).await?;
            if resp.status == 304 {
                return Ok(ProviderFetchResult::NotModified);
            }
            if resp.status != 200 {
                return Err(SourceError::Http(format!(
                    "Nerd Fonts manifest returned HTTP {}",
                    resp.status
                )));
            }

            let raw = String::from_utf8_lossy(&resp.body);
            let entries = parse_nerd_fonts_json(&raw)?;
            Ok(ProviderFetchResult::Updated {
                entries,
                etag: resp.etag,
                last_modified: resp.last_modified,
            })
        })
    }
}

#[derive(Debug, Deserialize)]
struct NfRoot {
    #[serde(default)]
    fonts: Vec<NfFont>,
}

#[derive(Debug, Deserialize)]
struct NfFont {
    #[serde(rename = "patchedName", default)]
    patched_name: String,
    #[serde(rename = "unpatchedName", default)]
    unpatched_name: String,
    #[serde(rename = "folderName", default)]
    folder_name: String,
    #[serde(rename = "licenseId", default)]
    license_id: Option<String>,
    #[serde(rename = "imagePreviewFontSource", default)]
    image_preview_font_source: Option<String>,
    #[serde(rename = "isMonospaced", default)]
    is_monospaced: bool,
    #[serde(default)]
    description: Option<String>,
}

/// Parses the Nerd Fonts `fonts.json` catalog.
pub fn parse_nerd_fonts_json(raw: &str) -> Result<Vec<CatalogEntry>> {
    let parsed: NfRoot = serde_json::from_str(raw)?;
    let mut entries = Vec::with_capacity(parsed.fonts.len());

    for font in parsed.fonts {
        let base_name = if !font.patched_name.trim().is_empty() {
            font.patched_name.trim()
        } else if !font.unpatched_name.trim().is_empty() {
            font.unpatched_name.trim()
        } else {
            continue;
        };
        let display_name = format!("{base_name} Nerd Font");
        let slug = slugify_family(&display_name);
        let folder = if font.folder_name.trim().is_empty() {
            base_name.to_string()
        } else {
            font.folder_name.trim().to_string()
        };

        let mut tags = BTreeSet::new();
        tags.insert("coding".to_string());
        tags.insert("nerd-font".to_string());
        tags.insert("technical".to_string());
        if font.is_monospaced {
            tags.insert("monospace".to_string());
        }
        if let Some(desc) = &font.description {
            extract_description_tags(desc, &mut tags);
        }
        canonicalize_tags(&mut tags);

        let license = font
            .license_id
            .as_deref()
            .map(LicenseKind::infer_from_text)
            .filter(|l| *l != LicenseKind::Unknown)
            .unwrap_or(LicenseKind::Ofl);

        let preview_font_url = font
            .image_preview_font_source
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|rel| {
                let encoded = rel
                    .split('/')
                    .map(encode_path_segment)
                    .collect::<Vec<_>>()
                    .join("/");
                format!(
                    "https://raw.githubusercontent.com/ryanoasis/nerd-fonts/master/src/unpatched-fonts/{encoded}"
                )
            });

        let download_url = Some(format!(
            "https://github.com/ryanoasis/nerd-fonts/releases/latest/download/{}.zip",
            encode_path_segment(&folder)
        ));

        let styles = vec![CatalogStyle {
            name: "Regular".to_string(),
            weight: 400,
            style: FontStyle::Normal,
            format: FontFormat::Ttf,
            is_variable: false,
            download_url: None,
        }];

        entries.push(CatalogEntry {
            provider: ProviderKind::NerdFonts,
            provider_font_id: folder,
            slug,
            name: display_name,
            designer: Some(font.unpatched_name),
            foundry: Some("Nerd Fonts".to_string()),
            license,
            license_url: None,
            homepage_url: Some("https://www.nerdfonts.com/font-downloads".to_string()),
            is_variable: false,
            axes: Vec::new(),
            styles,
            download_url,
            preview_font_url,
            tags,
            tag_weights: BTreeMap::new(),
            popularity_score: Some(420.0),
            date_added: None,
        });
    }

    Ok(entries)
}

fn extract_description_tags(desc: &str, tags: &mut BTreeSet<String>) {
    let lower = desc.to_ascii_lowercase();
    for (needle, tag) in [
        ("retro", "vintage"),
        ("nostalgic", "vintage"),
        ("vintage", "vintage"),
        ("modern", "modern"),
        ("clean", "modern"),
        ("geometric", "geometric"),
        ("humanist", "humanist"),
        ("serif", "serif"),
        ("slab", "slab"),
        ("pixel", "pixel"),
        ("handwrit", "handwriting"),
        ("friendly", "friendly"),
        ("futurist", "sci-fi"),
    ] {
        if lower.contains(needle) {
            tags.insert(tag.to_string());
        }
    }
}

fn encode_path_segment(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for byte in seg.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b => {
                use std::fmt::Write;
                let _ = write!(&mut out, "%{b:02X}");
            }
        }
    }
    out
}

use std::collections::{BTreeMap, BTreeSet};

use futures_util::stream::{self, StreamExt, TryStreamExt};
use serde::Deserialize;
use serde_json::Value;
use yafa_core::{FontFormat, FontStyle, LicenseKind, normalize_tag, slugify_family};

use crate::error::{Result, SourceError};
use crate::http::{BoxFuture, HttpClient, HttpRequestHeaders};
use crate::model::{CatalogEntry, CatalogStyle, ProviderKind, canonicalize_tags};
use crate::provider::{FontProvider, ProviderFetchResult};
use crate::providers::parse_items;

const DEFAULT_SITE: &str = "https://fontlibrary.org";
/// The most it lists at once.
const PAGE_SIZE: usize = 60;
const PARALLEL_PAGES: usize = 4;
/// Far more than it has. Keeps a wrong total from causing endless requests.
const MAX_PAGES: usize = 200;

/// Font Library (`fontlibrary.org`), where designers publish free fonts themselves.
#[derive(Debug, Clone)]
pub struct FontLibraryProvider {
    site: String,
}

impl Default for FontLibraryProvider {
    fn default() -> Self {
        Self::with_url(DEFAULT_SITE)
    }
}

impl FontLibraryProvider {
    pub fn new() -> Self {
        Self::default()
    }

    /// Uses another site, without a slash at the end.
    pub fn with_url(site: impl Into<String>) -> Self {
        Self { site: site.into() }
    }

    async fn fetch_page(&self, http: &dyn HttpClient, page: usize) -> Result<Page> {
        let url = format!(
            "{}/api/catalogue?page={page}&limit={PAGE_SIZE}&order=name",
            self.site
        );
        let resp = http
            .get(&url, &HttpRequestHeaders::default())
            .await?
            .require_ok(&url)?;
        Ok(serde_json::from_slice(&resp.body)?)
    }
}

impl FontProvider for FontLibraryProvider {
    fn id(&self) -> &'static str {
        "font_library"
    }

    fn display_name(&self) -> &'static str {
        "Font Library"
    }

    fn fetch_catalog<'a>(
        &'a self,
        http: &'a dyn HttpClient,
        // Only single pages could be unchanged, so there is nothing to ask the server for.
        _headers: &'a HttpRequestHeaders,
    ) -> BoxFuture<'a, Result<ProviderFetchResult>> {
        Box::pin(async move {
            let first = self.fetch_page(http, 1).await?;
            let page_count = first.total.div_ceil(PAGE_SIZE);
            if page_count > MAX_PAGES {
                return Err(SourceError::Parse(format!(
                    "unexpected data format: {} fonts",
                    first.total
                )));
            }
            let more: Vec<Page> = stream::iter(2..=page_count)
                .map(|page| self.fetch_page(http, page))
                .buffered(PARALLEL_PAGES)
                .try_collect()
                .await?;
            let families = first
                .families
                .into_iter()
                .chain(more.into_iter().flat_map(|page| page.families))
                .collect();
            Ok(ProviderFetchResult::Updated {
                entries: catalog_entries(families, &self.site)?,
                etag: None,
                last_modified: None,
            })
        })
    }
}

#[derive(Debug, Deserialize)]
struct Page {
    total: usize,
    families: Vec<Value>,
}

#[derive(Debug, Deserialize)]
struct Family {
    family_name: String,
    /// Its name in web addresses.
    project_name: String,
    #[serde(default)]
    designer: Option<String>,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    license: Option<String>,
    #[serde(default)]
    license_url: Option<String>,
    #[serde(default)]
    font_count: Option<usize>,
    #[serde(default)]
    created_at: Option<String>,
}

fn catalog_entries(families: Vec<Value>, site: &str) -> Result<Vec<CatalogEntry>> {
    let families: Vec<Family> = parse_items(families)?;
    Ok(families
        .into_iter()
        .filter(|family| is_safe_id(&family.project_name))
        .map(|family| catalog_entry(family, site))
        .collect())
}

/// Whether it can be part of a web address as it is.
fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn catalog_entry(family: Family, site: &str) -> CatalogEntry {
    let id = family.project_name;
    let mut tags: BTreeSet<String> = family
        .category
        .map(|category| normalize_tag(&category))
        .filter(|tag| !tag.is_empty())
        .into_iter()
        .collect();
    let scripts = if tags.contains("dingbat") {
        BTreeSet::new()
    } else {
        BTreeSet::from(["latin".to_string()])
    };
    canonicalize_tags(&mut tags);

    // The list only says how many there are.
    let styles = (1..=family.font_count.unwrap_or(1).clamp(1, 64))
        .map(|number| CatalogStyle {
            name: format!("Style {number}"),
            weight: 400,
            style: FontStyle::Normal,
            format: FontFormat::Ttf,
            is_variable: false,
            download_url: None,
        })
        .collect();

    CatalogEntry {
        provider: ProviderKind::FontLibrary,
        slug: slugify_family(&family.family_name),
        name: family.family_name,
        designer: family.designer.as_deref().and_then(designer_name),
        foundry: None,
        license: family
            .license
            .map(|name| license_kind(&name))
            .unwrap_or_default(),
        license_url: family.license_url.filter(|url| !url.trim().is_empty()),
        homepage_url: Some(format!("{site}/font/{id}/")),
        is_variable: false,
        axes: Vec::new(),
        styles,
        download_url: Some(format!("{site}/api/catalogue/{id}/download")),
        version: None,
        preview_font_url: Some(format!("{site}/face/{id}")),
        tags,
        tag_weights: BTreeMap::new(),
        popularity_score: None,
        missing_charsets: Vec::new(),
        scripts,
        date_added: family
            .created_at
            .and_then(|date| date.get(..10).map(str::to_string)),
        provider_font_id: id,
    }
}

/// Anyone can add fonts, so everything without a known open license stays unknown. "Freeware"
/// says nothing about commercial use.
fn license_kind(name: &str) -> LicenseKind {
    match name.trim() {
        "OFL (SIL Open Font License)" => LicenseKind::Ofl,
        "MIT (X11) License" => LicenseKind::Mit,
        "Apache 2.0" => LicenseKind::Apache,
        "CC-0" | "Public Domain (not a license)" => LicenseKind::PublicDomain,
        "GNU General Public License"
        | "GNU Lesser General Public License"
        | "GPL with font exception"
        | "CC-BY"
        | "CC-BY-SA"
        | "Bitstream Vera License (and derivative projects)"
        | "Arphic Public License"
        | "M+ Fonts Project License"
        | "GUST Font License"
        | "IPA"
        | "Magenta Open License"
        | "ParaType Free Font Licensing Agreement"
        | "Ubuntu Font License"
        | "XFree86 License" => LicenseKind::OpenSource,
        _ => LicenseKind::Unknown,
    }
}

/// The names come from the font files and often have an e-mail address behind them.
fn designer_name(raw: &str) -> Option<String> {
    let name = raw.split(['<', '(', '\n']).next()?.trim();
    let is_name = !name.is_empty()
        && name.chars().count() <= 80
        && !name.contains(['@', '{'])
        && !name.contains("://");
    is_name.then(|| name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_open_licenses_count_as_free() {
        for safe in ["CC-0", "MIT (X11) License", "GNU General Public License"] {
            assert!(license_kind(safe).is_commercial_safe(), "{safe}");
        }
        for unclear in [
            "Freeware",
            "Unknown or Proprietary License",
            "Aladdin Free Public License",
            "CC-BY-NC",
            "",
        ] {
            assert_eq!(license_kind(unclear), LicenseKind::Unknown, "{unclear}");
        }
    }

    #[test]
    fn designers_are_shown_without_their_address() {
        let name = designer_name("Alexey Kryukov <someone@example.org>");
        assert_eq!(name.as_deref(), Some("Alexey Kryukov"));
        for junk in [
            "someone@example.org",
            "{Someone}",
            "https://example.org",
            " ",
        ] {
            assert_eq!(designer_name(junk), None, "{junk}");
        }
    }
}

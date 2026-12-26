use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use tempfile::TempDir;
use yafa_core::{
    CacheDb, CatalogCacheRow, CollisionPolicy, FontFormat, FormatPreference, IngestReport,
    ProviderSyncState, YafaPaths, YafaState, ingest_path_with_origin,
};

use crate::dedupe::merge_catalog_entries;
use crate::error::{Result, SourceError};
use crate::http::{HttpClient, HttpRequestHeaders};
use crate::model::{CatalogEntry, FontSourceOffer, MergedCatalogFamily};
use crate::provider::{FontProvider, ProviderFetchResult};

/// Default catalog refresh interval: 7 days.
pub const DEFAULT_CATALOG_TTL_SECS: i64 = 7 * 24 * 60 * 60;

/// Options controlling TTL and forced refresh during provider sync.
#[derive(Debug, Clone, Copy)]
pub struct SyncOptions {
    pub ttl_secs: i64,
    pub force_refresh: bool,
}

impl Default for SyncOptions {
    fn default() -> Self {
        Self {
            ttl_secs: DEFAULT_CATALOG_TTL_SECS,
            force_refresh: false,
        }
    }
}

/// Outcome of syncing a single online provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderSyncStatus {
    SkippedFresh,
    NotModified,
    Updated { count: usize },
    Failed { error: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderSyncOutcome {
    pub provider: String,
    pub status: ProviderSyncStatus,
}

/// In-memory downloaded font bundle ready to be ingested on a blocking worker thread.
#[derive(Debug, Clone)]
pub struct DownloadedBundle {
    pub files: Vec<(String, Vec<u8>)>,
    pub source_url: Option<String>,
}

/// Commits a [`ProviderFetchResult`] into `cache.db` (reused by concurrent GUI sync).
pub fn commit_provider_fetch_result(
    db: &mut CacheDb,
    provider_id: &str,
    headers: &HttpRequestHeaders,
    result: ProviderFetchResult,
    now: i64,
) -> Result<ProviderSyncOutcome> {
    match result {
        ProviderFetchResult::NotModified => {
            let updated_state = ProviderSyncState {
                provider: provider_id.to_string(),
                etag: headers.if_none_match.clone(),
                last_modified: headers.if_modified_since.clone(),
                last_synced_at: now,
            };
            db.upsert_provider_sync_state(&updated_state)?;
            Ok(ProviderSyncOutcome {
                provider: provider_id.to_string(),
                status: ProviderSyncStatus::NotModified,
            })
        }
        ProviderFetchResult::Updated {
            entries,
            etag,
            last_modified,
        } => {
            let count = entries.len();
            let rows: Vec<CatalogCacheRow> = entries
                .into_iter()
                .map(|entry| CatalogCacheRow {
                    id: format!("{}:{}", entry.provider.as_str(), entry.provider_font_id),
                    slug: entry.slug.clone(),
                    provider: entry.provider.as_str().to_string(),
                    name: entry.name.clone(),
                    designer: entry.designer.clone(),
                    license: entry.license,
                    is_variable: entry.is_variable,
                    tags: entry.tags.clone(),
                    metadata_json: serde_json::to_string(&entry).unwrap_or_else(|_| "{}".into()),
                    fetched_at: now,
                })
                .collect();

            db.replace_provider_catalog_entries(provider_id, &rows)?;
            db.upsert_provider_sync_state(&ProviderSyncState {
                provider: provider_id.to_string(),
                etag,
                last_modified,
                last_synced_at: now,
            })?;

            Ok(ProviderSyncOutcome {
                provider: provider_id.to_string(),
                status: ProviderSyncStatus::Updated { count },
            })
        }
    }
}

/// Syncs a single provider into `cache.db`, honoring TTL and HTTP conditional headers.
pub async fn sync_provider(
    provider: &dyn FontProvider,
    http: &dyn HttpClient,
    db: &mut CacheDb,
    options: SyncOptions,
) -> Result<ProviderSyncOutcome> {
    let provider_id = provider.id();
    let now = unix_now_secs();
    let existing = db.get_provider_sync_state(provider_id)?;

    if !options.force_refresh
        && let Some(state) = &existing
        && now.saturating_sub(state.last_synced_at) < options.ttl_secs
    {
        return Ok(ProviderSyncOutcome {
            provider: provider_id.to_string(),
            status: ProviderSyncStatus::SkippedFresh,
        });
    }

    let headers = HttpRequestHeaders {
        if_none_match: existing.as_ref().and_then(|s| s.etag.clone()),
        if_modified_since: existing.as_ref().and_then(|s| s.last_modified.clone()),
    };

    let fetch_result = provider.fetch_catalog(http, &headers).await?;
    commit_provider_fetch_result(db, provider_id, &headers, fetch_result, now)
}

/// Syncs all configured providers, capturing per-provider errors without aborting the batch.
pub async fn sync_all_providers(
    providers: &[&dyn FontProvider],
    http: &dyn HttpClient,
    db: &mut CacheDb,
    options: SyncOptions,
) -> Vec<ProviderSyncOutcome> {
    let mut outcomes = Vec::with_capacity(providers.len());
    for provider in providers {
        match sync_provider(*provider, http, db, options).await {
            Ok(outcome) => outcomes.push(outcome),
            Err(err) => outcomes.push(ProviderSyncOutcome {
                provider: provider.id().to_string(),
                status: ProviderSyncStatus::Failed {
                    error: err.to_string(),
                },
            }),
        }
    }
    outcomes
}

/// Loads all cached catalog rows from SQLite, cross-references local families/state,
/// and returns the deduplicated merged catalog view.
pub fn load_merged_catalog(db: &CacheDb, state: &YafaState) -> Result<Vec<MergedCatalogFamily>> {
    let rows = db.list_catalog_entries()?;
    let mut entries = Vec::with_capacity(rows.len());
    for row in rows {
        if let Ok(entry) = serde_json::from_str::<CatalogEntry>(&row.metadata_json) {
            entries.push(entry);
        }
    }
    let local_families = db.list_all_families()?;
    Ok(merge_catalog_entries(entries, &local_families, state))
}

#[derive(Debug, Deserialize)]
struct GfDownloadListRoot {
    manifest: GfDownloadManifest,
}

#[derive(Debug, Deserialize)]
struct GfDownloadManifest {
    #[serde(default)]
    files: Vec<GfInlineFile>,
    #[serde(rename = "fileRefs", default)]
    file_refs: Vec<GfFileRef>,
}

#[derive(Debug, Deserialize)]
struct GfInlineFile {
    filename: String,
    contents: String,
}

#[derive(Debug, Deserialize)]
struct GfFileRef {
    filename: String,
    url: String,
}

/// Downloads a `FontSourceOffer` into a `Send`-safe [`DownloadedBundle`].
///
/// Handles both:
/// - Google Fonts `/download/list` JSON manifests (downloading referenced `.ttf`/`.otf`
///   files and preserving inline license text files)
/// - Direct `.zip` / `.ttf` / `.otf` binary downloads
///
/// Rejects HTML error pages so installs never silently succeed with 0 files.
pub async fn download_offer_bundle(
    offer: &FontSourceOffer,
    http: &dyn HttpClient,
    format_preference: FormatPreference,
) -> Result<DownloadedBundle> {
    let url = offer
        .download_url
        .as_deref()
        .ok_or_else(|| SourceError::InvalidUrl("source offer has no download URL".into()))?;

    let resp = http.get(url, &HttpRequestHeaders::default()).await?;
    if resp.status != 200 {
        return Err(SourceError::Http(format!(
            "download from '{url}' returned HTTP {}",
            resp.status
        )));
    }

    if is_html_payload(&resp.body) {
        return Err(SourceError::Http(format!(
            "provider returned an HTML page instead of a font file from '{url}'"
        )));
    }

    if looks_like_gf_download_list(url, &resp.body) {
        return fetch_gf_manifest_bundle(&resp.body, offer, http, format_preference).await;
    }

    if looks_like_fontsource_detail(url, &resp.body) {
        return fetch_fontsource_detail_bundle(&resp.body, offer, http).await;
    }

    let ext = detect_download_extension(url, &resp.body);
    Ok(DownloadedBundle {
        files: vec![(format!("download.{ext}"), resp.body)],
        source_url: offer.homepage_url.clone(),
    })
}

#[derive(Debug, Deserialize)]
struct FontsourceDetailRoot {
    id: String,
    #[serde(rename = "defSubset", default)]
    def_subset: Option<String>,
    #[serde(default)]
    variants: std::collections::BTreeMap<
        String,
        std::collections::BTreeMap<
            String,
            std::collections::BTreeMap<String, FontsourceVariantEntry>,
        >,
    >,
}

#[derive(Debug, Deserialize)]
struct FontsourceVariantEntry {
    url: FontsourceVariantUrls,
}

#[derive(Debug, Deserialize)]
struct FontsourceVariantUrls {
    #[serde(default)]
    ttf: Option<String>,
}

async fn fetch_fontsource_detail_bundle(
    body: &[u8],
    offer: &FontSourceOffer,
    http: &dyn HttpClient,
) -> Result<DownloadedBundle> {
    let raw = String::from_utf8_lossy(body);
    let parsed: FontsourceDetailRoot = serde_json::from_str(&raw)?;
    let preferred_subset = parsed.def_subset.as_deref().unwrap_or("latin");

    let mut urls: Vec<(String, String)> = Vec::new();
    for (weight, styles) in &parsed.variants {
        for (style, subsets) in styles {
            let entry = subsets
                .get(preferred_subset)
                .or_else(|| subsets.get("latin"))
                .or_else(|| subsets.values().next());
            if let Some(ttf_url) = entry.and_then(|e| e.url.ttf.as_ref()) {
                let filename = format!("{}-{}-{}.ttf", parsed.id, weight, style);
                urls.push((filename, ttf_url.clone()));
            }
        }
    }

    if urls.is_empty() {
        return Err(SourceError::Parse(
            "Fontsource detail manifest contained no desktop TTF files".into(),
        ));
    }

    let empty_headers = HttpRequestHeaders::default();
    let mut files = Vec::with_capacity(urls.len());
    for (filename, ttf_url) in urls {
        let file_resp = http.get(&ttf_url, &empty_headers).await?;
        if file_resp.status != 200 || is_html_payload(&file_resp.body) {
            continue;
        }
        files.push((filename, file_resp.body));
    }

    if files.is_empty() {
        return Err(SourceError::Http(
            "Failed to download any desktop TTF files from Fontsource".into(),
        ));
    }

    Ok(DownloadedBundle {
        files,
        source_url: offer.homepage_url.clone(),
    })
}

fn looks_like_fontsource_detail(url: &str, body: &[u8]) -> bool {
    if url.contains("api.fontsource.org/v1/fonts/") {
        return true;
    }
    let prefix = body.iter().take(256).copied().collect::<Vec<_>>();
    let text = String::from_utf8_lossy(&prefix);
    text.trim_start().starts_with('{') && text.contains("\"variants\"")
}

async fn fetch_gf_manifest_bundle(
    body: &[u8],
    offer: &FontSourceOffer,
    http: &dyn HttpClient,
    format_preference: FormatPreference,
) -> Result<DownloadedBundle> {
    let raw = String::from_utf8_lossy(body);
    let trimmed = raw.trim_start();
    let json_body = trimmed
        .strip_prefix(")]}'")
        .map(str::trim_start)
        .unwrap_or(trimmed);
    let parsed: GfDownloadListRoot = serde_json::from_str(json_body)?;

    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for inline in parsed.manifest.files {
        let base_name = safe_leaf_filename(&inline.filename);
        if !base_name.is_empty() {
            files.push((base_name, inline.contents.into_bytes()));
        }
    }

    let font_refs: Vec<GfFileRef> = parsed
        .manifest
        .file_refs
        .into_iter()
        .filter(|r| {
            let ext = Path::new(&r.filename)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("");
            FontFormat::is_supported_font_extension(ext)
        })
        .collect();

    if font_refs.is_empty() {
        return Err(SourceError::Parse(
            "Google Fonts download manifest contained no desktop font files".into(),
        ));
    }

    // When variable + static/ builds both exist, download root variable TTFs under VariablePreferred.
    let has_root_fonts = font_refs
        .iter()
        .any(|r| !r.filename.contains('/') && !r.filename.contains('\\'));
    let has_static_subdir = font_refs
        .iter()
        .any(|r| r.filename.starts_with("static/") || r.filename.starts_with("static\\"));

    let selected_refs: Vec<GfFileRef> = if format_preference == FormatPreference::VariablePreferred
        && has_root_fonts
        && has_static_subdir
    {
        font_refs
            .into_iter()
            .filter(|r| !r.filename.starts_with("static/") && !r.filename.starts_with("static\\"))
            .collect()
    } else {
        font_refs
    };

    let empty_headers = HttpRequestHeaders::default();
    for fref in selected_refs {
        let file_resp = http.get(&fref.url, &empty_headers).await?;
        if file_resp.status != 200 {
            return Err(SourceError::Http(format!(
                "font file '{}' returned HTTP {}",
                fref.filename, file_resp.status
            )));
        }
        if is_html_payload(&file_resp.body) {
            return Err(SourceError::Http(format!(
                "font file '{}' returned HTML instead of binary font data",
                fref.filename
            )));
        }
        let leaf = safe_leaf_filename(&fref.filename);
        if !leaf.is_empty() {
            files.push((leaf, file_resp.body));
        }
    }

    Ok(DownloadedBundle {
        files,
        source_url: offer.homepage_url.clone(),
    })
}

/// Ingests a [`DownloadedBundle`] into `YafaFonts/library/` and records `source_url` in `family.toml`.
///
/// Fails explicitly if zero files were installed, deduplicated, or collided so empty downloads
/// can never appear as successful installs.
pub fn ingest_downloaded_bundle(
    bundle: &DownloadedBundle,
    offer: &FontSourceOffer,
    paths: &YafaPaths,
    db: &CacheDb,
    policy: CollisionPolicy,
) -> Result<IngestReport> {
    if bundle.files.is_empty() {
        return Err(SourceError::Parse(
            "downloaded bundle contained no files".into(),
        ));
    }

    let temp_dir = TempDir::new().map_err(|e| SourceError::io("tempdir", e))?;
    let ingest_target = if bundle.files.len() == 1 {
        let (name, bytes) = &bundle.files[0];
        let file_path = temp_dir.path().join(name);
        fs::write(&file_path, bytes).map_err(|e| SourceError::io(&file_path, e))?;
        file_path
    } else {
        for (name, bytes) in &bundle.files {
            let file_path = temp_dir.path().join(name);
            fs::write(&file_path, bytes).map_err(|e| SourceError::io(&file_path, e))?;
        }
        temp_dir.path().to_path_buf()
    };

    let known_fonts = db.known_font_paths(&paths.library)?;
    let report = ingest_path_with_origin(
        &ingest_target,
        paths,
        &known_fonts,
        policy,
        Some(offer.provider.as_str()),
        bundle.source_url.as_deref(),
    )?;

    if let Some(reason) = report.write_failure() {
        return Err(SourceError::Parse(format!(
            "could not save fonts to the library: {reason}"
        )));
    }

    if report.installed_files.is_empty()
        && report.duplicates_skipped == 0
        && report.collisions.is_empty()
    {
        return Err(SourceError::Parse(format!(
            "download from '{}' contained no valid desktop fonts",
            offer.provider.display_name()
        )));
    }

    Ok(report)
}

/// Ingests already-downloaded archive/font bytes for `offer` into `YafaFonts/library/`.
pub fn install_offer_bytes(
    offer: &FontSourceOffer,
    url: &str,
    bytes: &[u8],
    paths: &YafaPaths,
    db: &CacheDb,
    policy: CollisionPolicy,
) -> Result<IngestReport> {
    if is_html_payload(bytes) {
        return Err(SourceError::Http(format!(
            "provider returned an HTML page instead of a font file from '{url}'"
        )));
    }
    let ext = detect_download_extension(url, bytes);
    let bundle = DownloadedBundle {
        files: vec![(format!("download.{ext}"), bytes.to_vec())],
        source_url: offer.homepage_url.clone(),
    };
    ingest_downloaded_bundle(&bundle, offer, paths, db, policy)
}

/// Downloads a `FontSourceOffer` and ingests it into `YafaFonts/library/` via `yafa-core`.
pub async fn install_offer(
    offer: &FontSourceOffer,
    http: &dyn HttpClient,
    paths: &YafaPaths,
    db: &CacheDb,
    policy: CollisionPolicy,
) -> Result<IngestReport> {
    let bundle = download_offer_bundle(offer, http, FormatPreference::VariablePreferred).await?;
    ingest_downloaded_bundle(&bundle, offer, paths, db, policy)
}

fn looks_like_gf_download_list(url: &str, body: &[u8]) -> bool {
    if url.contains("fonts.google.com/download/list") {
        return true;
    }
    let prefix = body.iter().take(64).copied().collect::<Vec<_>>();
    let text = String::from_utf8_lossy(&prefix);
    let trimmed = text.trim_start();
    (trimmed.starts_with(")]}'") || trimmed.starts_with('{')) && text.contains("manifest")
}

fn is_html_payload(body: &[u8]) -> bool {
    let prefix = body.iter().take(128).copied().collect::<Vec<_>>();
    let text = String::from_utf8_lossy(&prefix);
    let lower = text.trim_start().to_ascii_lowercase();
    lower.starts_with("<!doctype html") || lower.starts_with("<html")
}

fn safe_leaf_filename(raw: &str) -> String {
    Path::new(&raw.replace('\\', "/"))
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn detect_download_extension(url: &str, bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06") {
        return "zip";
    }
    if bytes.starts_with(b"OTTO") {
        return "otf";
    }
    if bytes.starts_with(b"ttcf") {
        return "ttc";
    }
    if bytes.starts_with(&[0x00, 0x01, 0x00, 0x00]) {
        return "ttf";
    }

    let lower = url.to_ascii_lowercase();
    if lower.ends_with(".zip") {
        "zip"
    } else if lower.ends_with(".otf") {
        "otf"
    } else if lower.ends_with(".ttc") {
        "ttc"
    } else {
        "ttf"
    }
}

fn unix_now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

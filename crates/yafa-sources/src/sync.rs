use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use tempfile::TempDir;
use yafa_core::{
    CacheDb, CatalogCacheRow, CollisionPolicy, IngestReport, ProviderSyncState, YafaPaths,
    YafaState, ingest_path,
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

    match provider.fetch_catalog(http, &headers).await? {
        ProviderFetchResult::NotModified => {
            let updated_state = ProviderSyncState {
                provider: provider_id.to_string(),
                etag: headers.if_none_match,
                last_modified: headers.if_modified_since,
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

/// Downloads a `FontSourceOffer` and ingests it into `YafaFonts/library/` via `yafa-core`.
pub async fn install_offer(
    offer: &FontSourceOffer,
    http: &dyn HttpClient,
    paths: &YafaPaths,
    db: &CacheDb,
    policy: CollisionPolicy,
) -> Result<IngestReport> {
    let url = offer
        .download_url
        .as_deref()
        .ok_or_else(|| SourceError::InvalidUrl("source offer has no download URL".into()))?;

    let resp = http.get(url, &HttpRequestHeaders::default()).await?;
    if resp.status != 200 {
        return Err(SourceError::Http(format!(
            "download from '{}' returned HTTP {}",
            url, resp.status
        )));
    }

    let ext = detect_download_extension(url, &resp.body);
    let temp_dir = TempDir::new().map_err(|e| SourceError::io("tempdir", e))?;
    let temp_file = temp_dir.path().join(format!("download.{ext}"));
    fs::write(&temp_file, &resp.body).map_err(|e| SourceError::io(&temp_file, e))?;

    let known_hashes = db.all_known_sha256()?;
    let report = ingest_path(
        &temp_file,
        paths,
        &known_hashes,
        policy,
        Some(offer.provider.as_str()),
    )?;
    Ok(report)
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

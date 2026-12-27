use std::time::{SystemTime, UNIX_EPOCH};

use yafa_core::{CacheDb, CatalogCacheRow, ProviderSyncState, YafaState};

use crate::dedupe::merge_catalog_entries;
use crate::error::{Result, SourceError};
use crate::http::{HttpClient, HttpRequestHeaders};
use crate::model::{CatalogEntry, MergedCatalogFamily};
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
            // An empty list means the provider changed or is broken. Keep the last good catalog.
            if entries.is_empty() {
                return Err(SourceError::Parse("the font list was empty".into()));
            }
            let mut seen_ids = std::collections::HashSet::with_capacity(entries.len());
            let mut rows = Vec::with_capacity(entries.len());
            for entry in entries {
                let id = format!("{}:{}", entry.provider.as_str(), entry.provider_font_id);
                if !seen_ids.insert(id.clone()) {
                    continue;
                }
                rows.push(CatalogCacheRow {
                    id,
                    slug: entry.slug.clone(),
                    provider: entry.provider.as_str().to_string(),
                    name: entry.name.clone(),
                    designer: entry.designer.clone(),
                    license: entry.license,
                    is_variable: entry.is_variable,
                    tags: entry.tags.clone(),
                    metadata_json: serde_json::to_string(&entry).unwrap_or_else(|_| "{}".into()),
                    fetched_at: now,
                });
            }
            let count = rows.len();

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

fn unix_now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

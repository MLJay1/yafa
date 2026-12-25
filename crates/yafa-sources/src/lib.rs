//! Client-side online font catalog providers, cross-source deduplication,
//! preview subset LRU disk cache, and 1-click installer integration.

pub mod dedupe;
pub mod error;
pub mod http;
pub mod model;
pub mod preview_cache;
pub mod provider;
pub mod providers;
pub mod sync;

pub use dedupe::{designers_similar, filter_catalog, merge_catalog_entries};
pub use error::{Result, SourceError};
pub use http::{BoxFuture, HttpClient, HttpRequestHeaders, HttpResponse, ReqwestHttpClient};
pub use model::{
    ALL_PROVIDERS, CatalogEntry, CatalogFilter, CatalogStyle, FontSourceOffer, LocalStatus,
    MergedCatalogFamily, ProviderInfo, ProviderKind, ProviderTagSupport, canonicalize_tags,
    provider_info, source_priority,
};
pub use preview_cache::PreviewCache;
pub use provider::{FontProvider, ProviderFetchResult};
pub use providers::{
    FontSquirrelProvider, FontshareProvider, FontsourceProvider, GoogleFontsProvider,
    IndieFoundriesProvider, NerdFontsProvider,
};
pub use sync::{
    DEFAULT_CATALOG_TTL_SECS, DownloadedBundle, ProviderSyncOutcome, ProviderSyncStatus,
    SyncOptions, commit_provider_fetch_result, download_offer_bundle, ingest_downloaded_bundle,
    install_offer, install_offer_bytes, load_merged_catalog, sync_all_providers, sync_provider,
};

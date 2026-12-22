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
    CatalogEntry, CatalogFilter, CatalogStyle, FontSourceOffer, LocalStatus, MergedCatalogFamily,
    ProviderKind, source_priority,
};
pub use preview_cache::PreviewCache;
pub use provider::{FontProvider, ProviderFetchResult};
pub use providers::{
    FontSquirrelProvider, FontshareProvider, GoogleFontsProvider, IndieFoundriesProvider,
};
pub use sync::{
    DEFAULT_CATALOG_TTL_SECS, ProviderSyncOutcome, ProviderSyncStatus, SyncOptions, install_offer,
    load_merged_catalog, sync_all_providers, sync_provider,
};

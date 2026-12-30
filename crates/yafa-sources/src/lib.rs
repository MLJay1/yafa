//! Client-side online font catalog providers, cross-source deduplication,
//! preview subset LRU disk cache, and 1-click installer integration.

pub mod archive;
pub mod dedupe;
pub mod error;
pub mod http;
pub mod install;
pub mod links;
pub mod model;
pub mod preview_cache;
pub mod provider;
pub mod providers;
pub mod release;
pub mod sync;
pub mod updates;

pub use dedupe::{filter_catalog, merge_catalog_entries};
pub use error::{Result, SourceError};
pub use http::{
    BoxFuture, ByteProgress, FileInfo, HttpClient, HttpRequestHeaders, HttpResponse,
    ReqwestHttpClient,
};
pub use install::{
    DownloadProgress, DownloadedBundle, InstallRequest, download_offer_bundle,
    ingest_downloaded_bundle, install_offer,
};
pub use links::{LinkedFonts, download_linked, fonts_behind};
pub use model::{
    ALL_PROVIDERS, CatalogEntry, CatalogFilter, CatalogStyle, FontSourceOffer, LocalStatus,
    MergedCatalogFamily, ProviderInfo, ProviderKind, ProviderTagSupport, canonicalize_tags,
    provider_info,
};
pub use preview_cache::{CacheStats, PreviewCache};
pub use provider::{FontProvider, ProviderFetchResult};
pub use providers::{
    FontLibraryProvider, FontSquirrelProvider, FontshareProvider, FontsourceProvider,
    GoogleFontsProvider, IndieFoundriesProvider, NerdFontsProvider,
};
pub use release::{AppVersion, newest_release};
pub use sync::{
    DEFAULT_CATALOG_TTL_SECS, ProviderSyncOutcome, ProviderSyncStatus, SyncOptions,
    commit_provider_fetch_result, load_merged_catalog, sync_all_providers, sync_provider,
};
pub use updates::{
    InstalledVersion, UpdateStatus, UpstreamVersion, check_for_updates, upstream_version,
};

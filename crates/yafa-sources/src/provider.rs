use crate::error::Result;
use crate::http::{BoxFuture, HttpClient, HttpRequestHeaders};
use crate::model::CatalogEntry;

/// Result of querying an online font catalog provider.
#[derive(Debug, Clone, PartialEq)]
pub enum ProviderFetchResult {
    NotModified,
    Updated {
        entries: Vec<CatalogEntry>,
        etag: Option<String>,
        last_modified: Option<String>,
    },
}

/// Async client-side font catalog source.
pub trait FontProvider: Send + Sync {
    /// Stable machine identifier (e.g. `"google_fonts"`).
    fn id(&self) -> &'static str;

    /// Human-readable display name.
    fn display_name(&self) -> &'static str;

    /// Fetches the provider's catalog, respecting conditional HTTP headers when provided.
    fn fetch_catalog<'a>(
        &'a self,
        http: &'a dyn HttpClient,
        headers: &'a HttpRequestHeaders,
    ) -> BoxFuture<'a, Result<ProviderFetchResult>>;
}

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use reqwest::header::{ETAG, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED, USER_AGENT};

use crate::error::{Result, SourceError};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Conditional HTTP headers passed by catalog providers.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct HttpRequestHeaders {
    pub if_none_match: Option<String>,
    pub if_modified_since: Option<String>,
}

/// Minimal HTTP response abstraction enabling clean mock-based provider tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub body: Vec<u8>,
}

/// Async HTTP client trait used by all online font providers, preview fetcher, and installer.
pub trait HttpClient: Send + Sync {
    fn get<'a>(
        &'a self,
        url: &'a str,
        headers: &'a HttpRequestHeaders,
    ) -> BoxFuture<'a, Result<HttpResponse>>;
}

/// Default `reqwest`-backed HTTP client using OS native TLS.
#[derive(Debug, Clone)]
pub struct ReqwestHttpClient {
    client: reqwest::Client,
}

impl ReqwestHttpClient {
    pub fn new() -> Result<Self> {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .pool_max_idle_per_host(12)
            .build()
            .map_err(|e| SourceError::Http(e.to_string()))?;
        Ok(Self { client })
    }
}

impl HttpClient for ReqwestHttpClient {
    fn get<'a>(
        &'a self,
        url: &'a str,
        headers: &'a HttpRequestHeaders,
    ) -> BoxFuture<'a, Result<HttpResponse>> {
        Box::pin(async move {
            let mut req = self.client.get(url).header(USER_AGENT, "yafa/0.1");
            if let Some(etag) = &headers.if_none_match {
                req = req.header(IF_NONE_MATCH, etag);
            }
            if let Some(last_mod) = &headers.if_modified_since {
                req = req.header(IF_MODIFIED_SINCE, last_mod);
            }

            let resp = req
                .send()
                .await
                .map_err(|e| SourceError::Http(e.to_string()))?;
            let status = resp.status().as_u16();
            let etag = resp
                .headers()
                .get(ETAG)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            let last_modified = resp
                .headers()
                .get(LAST_MODIFIED)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            let body = if status == 304 {
                Vec::new()
            } else {
                resp.bytes()
                    .await
                    .map_err(|e| SourceError::Http(e.to_string()))?
                    .to_vec()
            };

            Ok(HttpResponse {
                status,
                etag,
                last_modified,
                body,
            })
        })
    }
}

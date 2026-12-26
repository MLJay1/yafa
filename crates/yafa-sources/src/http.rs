use std::fs::File;
use std::future::Future;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::pin::Pin;
use std::time::Duration;

use reqwest::header::{ETAG, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED, USER_AGENT};

use crate::error::{Result, SourceError};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Called during a download with the bytes received so far and, if known, the total size.
pub type ByteProgress<'a> = dyn Fn(u64, Option<u64>) + Send + Sync + 'a;

/// Largest response kept in memory (catalogs and previews).
const MAX_BODY_BYTES: u64 = 64 * 1024 * 1024;

/// Largest file saved to disk.
const MAX_DOWNLOAD_BYTES: u64 = 1024 * 1024 * 1024;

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

impl HttpResponse {
    /// Turns any answer other than `200 OK` into an error naming the server.
    pub fn require_ok(self, url: &str) -> Result<Self> {
        require_ok_status(self.status, url)?;
        Ok(self)
    }
}

fn require_ok_status(status: u16, url: &str) -> Result<()> {
    if status == 200 {
        Ok(())
    } else {
        Err(SourceError::Status {
            host: host_of(url),
            status,
        })
    }
}

/// Async HTTP client trait used by all online font providers, preview fetcher, and installer.
pub trait HttpClient: Send + Sync {
    fn get<'a>(
        &'a self,
        url: &'a str,
        headers: &'a HttpRequestHeaders,
    ) -> BoxFuture<'a, Result<HttpResponse>>;

    /// Saves `url` to `dest`. Fails for anything but a complete `200 OK` answer.
    fn download<'a>(
        &'a self,
        url: &'a str,
        dest: &'a Path,
        progress: &'a ByteProgress<'a>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let resp = self
                .get(url, &HttpRequestHeaders::default())
                .await?
                .require_ok(url)?;
            std::fs::write(dest, &resp.body).map_err(|e| SourceError::io(dest, e))?;
            let len = resp.body.len() as u64;
            progress(len, Some(len));
            Ok(())
        })
    }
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
            // Limits silence, not the total time: large fonts may take minutes to arrive.
            .read_timeout(Duration::from_secs(30))
            .pool_max_idle_per_host(12)
            .build()
            .map_err(|e| SourceError::Http(e.to_string()))?;
        Ok(Self { client })
    }
}

/// Server name for messages, e.g. `github.com`.
fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#'])
        .next()
        .unwrap_or(rest)
        .to_string()
}

fn request_error(url: &str, err: &reqwest::Error) -> SourceError {
    let host = host_of(url);
    if err.is_timeout() {
        SourceError::Timeout { host }
    } else if err.is_connect() {
        SourceError::Unreachable { host }
    } else {
        SourceError::Http(format!("the connection to {host} was interrupted"))
    }
}

/// Passes the response body to `sink` piece by piece, refusing more than `limit` bytes.
async fn read_body(
    url: &str,
    mut resp: reqwest::Response,
    limit: u64,
    mut sink: impl FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    let too_large =
        || SourceError::Http(format!("{} sent an unexpectedly large file", host_of(url)));
    if resp.content_length().is_some_and(|len| len > limit) {
        return Err(too_large());
    }
    let mut received = 0u64;
    while let Some(chunk) = resp.chunk().await.map_err(|e| request_error(url, &e))? {
        received += chunk.len() as u64;
        if received > limit {
            return Err(too_large());
        }
        sink(&chunk)?;
    }
    Ok(())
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

            let resp = req.send().await.map_err(|e| request_error(url, &e))?;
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
            let mut body = Vec::new();
            read_body(url, resp, MAX_BODY_BYTES, |chunk| {
                body.extend_from_slice(chunk);
                Ok(())
            })
            .await?;

            Ok(HttpResponse {
                status,
                etag,
                last_modified,
                body,
            })
        })
    }

    fn download<'a>(
        &'a self,
        url: &'a str,
        dest: &'a Path,
        progress: &'a ByteProgress<'a>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let resp = self
                .client
                .get(url)
                .header(USER_AGENT, "yafa/0.1")
                .send()
                .await
                .map_err(|e| request_error(url, &e))?;
            require_ok_status(resp.status().as_u16(), url)?;

            let total = resp.content_length();
            let mut file =
                BufWriter::new(File::create(dest).map_err(|e| SourceError::io(dest, e))?);
            let mut received = 0u64;
            progress(received, total);
            read_body(url, resp, MAX_DOWNLOAD_BYTES, |chunk| {
                file.write_all(chunk)
                    .map_err(|e| SourceError::io(dest, e))?;
                received += chunk.len() as u64;
                progress(received, total);
                Ok(())
            })
            .await?;
            file.flush().map_err(|e| SourceError::io(dest, e))
        })
    }
}

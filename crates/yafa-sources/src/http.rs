use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use reqwest::header::{
    CONTENT_LENGTH, ETAG, HeaderName, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED, USER_AGENT,
};
use tokio::io::AsyncWriteExt;

static PART_COUNTER: AtomicU64 = AtomicU64::new(0);

use crate::error::{Result, SourceError};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Called during a download with the bytes received so far and, if known, the total size.
pub type ByteProgress<'a> = dyn Fn(u64, Option<u64>) + Send + Sync + 'a;

/// How Yafa introduces itself to servers.
const PROGRAM: &str = concat!("yafa/", env!("CARGO_PKG_VERSION"));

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

/// What a server says about a file without sending it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FileInfo {
    /// The address the file really is at, after all redirects.
    pub url: String,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub size: Option<u64>,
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

    /// Asks about a file. Fails for anything but `200 OK`.
    fn file_info<'a>(&'a self, url: &'a str) -> BoxFuture<'a, Result<FileInfo>> {
        Box::pin(async move {
            let resp = self
                .get(url, &HttpRequestHeaders::default())
                .await?
                .require_ok(url)?;
            Ok(FileInfo {
                url: url.to_string(),
                etag: resp.etag,
                last_modified: resp.last_modified,
                size: Some(resp.body.len() as u64),
            })
        })
    }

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
    /// Only for encrypted connections, also after redirects. Addresses in catalogs are not to be
    /// trusted.
    pub fn new() -> Result<Self> {
        Self::build(true)
    }

    /// For tests with a server on this machine.
    #[doc(hidden)]
    pub fn without_encryption() -> Result<Self> {
        Self::build(false)
    }

    fn build(https_only: bool) -> Result<Self> {
        let client = reqwest::Client::builder()
            .https_only(https_only)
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
    if err.is_builder() || err.is_redirect() {
        SourceError::InvalidUrl(format!("{host} has no secure address for this"))
    } else if err.is_timeout() {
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

fn header(resp: &reqwest::Response, name: HeaderName) -> Option<String> {
    let value = resp.headers().get(name)?;
    value.to_str().ok().map(str::to_string)
}

impl HttpClient for ReqwestHttpClient {
    fn file_info<'a>(&'a self, url: &'a str) -> BoxFuture<'a, Result<FileInfo>> {
        Box::pin(async move {
            let request = self.client.head(url).header(USER_AGENT, PROGRAM);
            let resp = request.send().await.map_err(|e| request_error(url, &e))?;
            require_ok_status(resp.status().as_u16(), url)?;
            Ok(FileInfo {
                url: resp.url().to_string(),
                etag: header(&resp, ETAG),
                last_modified: header(&resp, LAST_MODIFIED),
                // The body of this answer is empty, so its own length says nothing.
                size: header(&resp, CONTENT_LENGTH).and_then(|size| size.parse().ok()),
            })
        })
    }

    fn get<'a>(
        &'a self,
        url: &'a str,
        headers: &'a HttpRequestHeaders,
    ) -> BoxFuture<'a, Result<HttpResponse>> {
        Box::pin(async move {
            let mut req = self.client.get(url).header(USER_AGENT, PROGRAM);
            if let Some(etag) = &headers.if_none_match {
                req = req.header(IF_NONE_MATCH, etag);
            }
            if let Some(last_mod) = &headers.if_modified_since {
                req = req.header(IF_MODIFIED_SINCE, last_mod);
            }

            let resp = req.send().await.map_err(|e| request_error(url, &e))?;
            let status = resp.status().as_u16();
            let etag = header(&resp, ETAG);
            let last_modified = header(&resp, LAST_MODIFIED);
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
            let mut resp = self
                .client
                .get(url)
                .header(USER_AGENT, PROGRAM)
                .send()
                .await
                .map_err(|e| request_error(url, &e))?;
            require_ok_status(resp.status().as_u16(), url)?;

            let too_large =
                || SourceError::Http(format!("{} sent an unexpectedly large file", host_of(url)));
            if resp
                .content_length()
                .is_some_and(|len| len > MAX_DOWNLOAD_BYTES)
            {
                return Err(too_large());
            }

            let total = resp.content_length();
            let part_path = sibling_part_path(dest);
            struct PartCleanup(Option<PathBuf>);
            impl Drop for PartCleanup {
                fn drop(&mut self) {
                    if let Some(path) = self.0.take() {
                        let _ = std::fs::remove_file(path);
                    }
                }
            }
            let mut cleanup = PartCleanup(Some(part_path.clone()));

            let raw_file = tokio::fs::File::create(&part_path)
                .await
                .map_err(|e| SourceError::io(&part_path, e))?;
            let mut file = tokio::io::BufWriter::new(raw_file);
            let mut received = 0u64;
            progress(received, total);
            while let Some(chunk) = resp.chunk().await.map_err(|e| request_error(url, &e))? {
                received += chunk.len() as u64;
                if received > MAX_DOWNLOAD_BYTES {
                    return Err(too_large());
                }
                file.write_all(&chunk)
                    .await
                    .map_err(|e| SourceError::io(&part_path, e))?;
                progress(received, total);
            }
            file.flush()
                .await
                .map_err(|e| SourceError::io(&part_path, e))?;
            drop(file);

            if let Err(first_err) = tokio::fs::rename(&part_path, dest).await {
                let _ = tokio::fs::remove_file(dest).await;
                tokio::fs::rename(&part_path, dest)
                    .await
                    .map_err(|_| SourceError::io(dest, first_err))?;
            }
            cleanup.0 = None;
            Ok(())
        })
    }
}

fn sibling_part_path(dest: &Path) -> PathBuf {
    let nonce = PART_COUNTER.fetch_add(1, Ordering::Relaxed);
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "download".into());
    dest.with_file_name(format!(".{name}.{}.{nonce}.part", std::process::id()))
}

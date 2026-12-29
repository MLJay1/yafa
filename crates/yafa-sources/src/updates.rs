//! Finds out whether installed fonts are the current ones, without downloading any font.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use futures_util::stream::{self, StreamExt};
use serde::Deserialize;
use tokio::sync::OnceCell;

use crate::error::{Result, SourceError};
use crate::http::{BoxFuture, HttpClient, HttpRequestHeaders};
use crate::install::{fetch_gf_download_list, is_gf_download_list};
use crate::model::{FontSourceOffer, ProviderKind};

/// Fonts asked about at the same time.
const PARALLEL_CHECKS: usize = 6;

/// After so many fonts in a row without an answer, there is no connection. The others are not
/// asked anymore, because that could take hours.
const MAX_UNANSWERED: usize = 18;

/// A source that needs longer than this is asked again next time.
const CHECK_TIMEOUT: Duration = Duration::from_secs(20);

const NERD_FONTS_LATEST: &str = "https://github.com/ryanoasis/nerd-fonts/releases/latest";

/// What a source offers right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpstreamVersion {
    /// Differs from that of any other version. It isn't always readable.
    pub id: String,
    /// When it was published, in seconds since 1970.
    pub published_at: Option<i64>,
}

/// An installed font, for [`check_for_updates`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledVersion {
    pub slug: String,
    pub offer: FontSourceOffer,
    /// [`UpstreamVersion::id`] at the time of the download. Unknown for fonts that were installed
    /// before Yafa remembered it.
    pub version: Option<String>,
    /// When its files were written, in seconds since 1970.
    pub installed_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStatus {
    /// There is a newer version with this id.
    Available(String),
    /// The installed files are of the version with this id.
    UpToDate(String),
    /// The source has the version with this id, but nobody knows if that is the installed one.
    CannotTell(String),
    /// The source could not be asked, or it doesn't say.
    Failed(String),
}

impl InstalledVersion {
    fn compare(&self, latest: UpstreamVersion) -> UpdateStatus {
        match (&self.version, self.installed_at, latest.published_at) {
            (Some(version), ..) if *version == latest.id => UpdateStatus::UpToDate(latest.id),
            (Some(_), ..) => UpdateStatus::Available(latest.id),
            (None, Some(installed), Some(published)) if published > installed => {
                UpdateStatus::Available(latest.id)
            }
            (None, Some(_), Some(_)) => UpdateStatus::UpToDate(latest.id),
            _ => UpdateStatus::CannotTell(latest.id),
        }
    }
}

/// Asks the sources of `fonts` for their current versions. The answers are in the same order.
pub async fn check_for_updates(
    fonts: &[InstalledVersion],
    http: &dyn HttpClient,
) -> Vec<UpdateStatus> {
    let asker = Asker {
        http,
        nerd_fonts_release: OnceCell::new(),
    };
    let asker = &asker;
    let unanswered = &AtomicUsize::new(0);
    let ask = |font| -> BoxFuture<'_, UpdateStatus> {
        Box::pin(async move {
            let font: &InstalledVersion = font;
            let needs_date = font.version.is_none();
            if unanswered.load(Ordering::Relaxed) >= MAX_UNANSWERED {
                return UpdateStatus::Failed("there is no connection".to_string());
            }
            let answer =
                tokio::time::timeout(CHECK_TIMEOUT, asker.ask(&font.offer, needs_date)).await;
            match &answer {
                Err(_) | Ok(Err(SourceError::Unreachable { .. } | SourceError::Timeout { .. })) => {
                    unanswered.fetch_add(1, Ordering::Relaxed);
                }
                Ok(_) => unanswered.store(0, Ordering::Relaxed),
            }
            match answer {
                Ok(Ok(latest)) => font.compare(latest),
                Ok(Err(err)) => UpdateStatus::Failed(err.to_string()),
                Err(_) => {
                    let source = font.offer.provider.display_name();
                    UpdateStatus::Failed(format!("{source} did not respond in time"))
                }
            }
        })
    };
    let questions: Vec<_> = fonts.iter().map(ask).collect();
    stream::iter(questions)
        .buffered(PARALLEL_CHECKS)
        .collect()
        .await
}

/// The version that a download of `offer` has right now.
pub async fn upstream_version(offer: &FontSourceOffer, http: &dyn HttpClient) -> Option<String> {
    let asker = Asker {
        http,
        nerd_fonts_release: OnceCell::new(),
    };
    let asked = tokio::time::timeout(CHECK_TIMEOUT, asker.ask(offer, false)).await;
    asked.ok()?.ok().map(|version| version.id)
}

#[derive(Debug, Deserialize)]
struct FontsourceVersion {
    #[serde(default)]
    version: Option<String>,
    #[serde(rename = "lastModified", default)]
    last_modified: Option<String>,
}

struct Asker<'a> {
    http: &'a dyn HttpClient,
    /// All Nerd Fonts are released together, so one answer is enough.
    nerd_fonts_release: OnceCell<String>,
}

impl Asker<'_> {
    /// `needs_date` allows another request just for the date.
    async fn ask(&self, offer: &FontSourceOffer, needs_date: bool) -> Result<UpstreamVersion> {
        let unknown = || {
            let source = offer.provider.display_name();
            SourceError::Parse(format!("{source} doesn't say which version it has"))
        };
        let url = offer.download_url.as_deref().ok_or_else(unknown)?;
        match offer.provider {
            ProviderKind::GoogleFonts if is_gf_download_list(url) => {
                let list = fetch_gf_download_list(url, self.http).await?;
                let (id, published_at) = list.version().ok_or_else(unknown)?;
                Ok(UpstreamVersion { id, published_at })
            }
            ProviderKind::Fontsource => {
                let headers = HttpRequestHeaders::default();
                let resp = self.http.get(url, &headers).await?.require_ok(url)?;
                let font: FontsourceVersion = serde_json::from_slice(&resp.body)?;
                let published_at = font.last_modified.as_deref().and_then(iso_date);
                let id = font.version.or(font.last_modified).ok_or_else(unknown)?;
                Ok(UpstreamVersion { id, published_at })
            }
            ProviderKind::NerdFonts => {
                let release = self.nerd_fonts_release.get_or_try_init(|| async {
                    let latest = self.http.file_info(NERD_FONTS_LATEST).await?;
                    let tag = latest.url.split_once("/releases/tag/");
                    tag.map(|(_, tag)| tag.to_string()).ok_or_else(unknown)
                });
                let id = release.await?.clone();
                let published_at = if needs_date {
                    let file = self.http.file_info(url).await?;
                    file.last_modified.as_deref().and_then(http_date)
                } else {
                    None
                };
                Ok(UpstreamVersion { id, published_at })
            }
            // The address names the exact revision.
            ProviderKind::IndieFoundries if url.ends_with('/') => Ok(UpstreamVersion {
                id: url.to_string(),
                published_at: None,
            }),
            _ if offer.version.is_some() => Ok(UpstreamVersion {
                id: offer.version.clone().unwrap_or_default(),
                published_at: None,
            }),
            // Its downloads are packed on demand and say nothing.
            ProviderKind::Fontshare => Err(unknown()),
            _ => {
                let file = self.http.file_info(url).await?;
                let published_at = file.last_modified.as_deref().and_then(http_date);
                let id = file
                    .etag
                    .map(|etag| etag.trim_start_matches("W/").trim_matches('"').to_string())
                    .or(file.last_modified)
                    .or(file.size.map(|size| format!("{size} bytes")))
                    .ok_or_else(unknown)?;
                Ok(UpstreamVersion { id, published_at })
            }
        }
    }
}

/// Seconds since 1970 at the start of a day.
fn day(year: i64, month: i64, day: i64) -> Option<i64> {
    if !(1970..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Years start in March here, so that a leap day is the last one.
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day - 1;
    Some((days - 719_468) * 86_400)
}

/// Reads the date of `2026-12-02` or `2026-12-02T10:00:00Z`.
fn iso_date(text: &str) -> Option<i64> {
    let mut parts = text.get(..10)?.split('-').map(|part| part.parse().ok());
    day(parts.next()??, parts.next()??, parts.next()??)
}

/// Reads `Mon, 07 Dec 2026 20:07:33 GMT`.
fn http_date(text: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut parts = text.split_once(", ")?.1.split(' ');
    let of_month = parts.next()?.parse().ok()?;
    let name = parts.next()?;
    let month = MONTHS.iter().position(|month| *month == name)? as i64 + 1;
    let year = parts.next()?.parse().ok()?;
    let mut seconds = 0;
    for part in parts.next()?.split(':') {
        seconds = seconds * 60 + part.parse::<i64>().ok()?;
    }
    Some(day(year, month, of_month)? + seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_read() {
        assert_eq!(iso_date("1970-01-01"), Some(0));
        assert_eq!(iso_date("2000-03-01T12:00:00Z"), Some(951_868_800));
        assert_eq!(iso_date("2026-13-01"), None);
        assert_eq!(iso_date("soon"), None);
        let date = http_date("Mon, 07 Dec 2026 20:07:33 GMT");
        assert_eq!(date, Some(iso_date("2026-12-07").unwrap() + 72_453));
        assert_eq!(http_date("yesterday"), None);
    }
}

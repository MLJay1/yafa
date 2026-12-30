//! Looks for a newer version of Yafa itself on GitHub.

use serde::Deserialize;

use crate::error::{Result, SourceError};
use crate::http::{HttpClient, HttpRequestHeaders};

/// The numbers of a version such as `0.1.0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct AppVersion(pub u32, pub u32, pub u32);

impl std::fmt::Display for AppVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

impl AppVersion {
    /// Reads `0.1.0`, and nothing else.
    pub fn parse(version: &str) -> Option<Self> {
        let mut numbers = version.split('.').map(|number| {
            let is_number = number.bytes().all(|byte| byte.is_ascii_digit());
            is_number.then(|| number.parse().ok()).flatten()
        });
        let version = Self(numbers.next()??, numbers.next()??, numbers.next()??);
        numbers.next().is_none().then_some(version)
    }
}

/// The newest finished release of `repository`, such as `https://github.com/MLJay1/yafa`.
pub async fn newest_release(repository: &str, http: &dyn HttpClient) -> Result<AppVersion> {
    #[derive(Deserialize)]
    struct Release {
        tag_name: String,
    }

    let project = repository
        .strip_prefix("https://github.com/")
        .ok_or_else(|| SourceError::InvalidUrl(repository.to_string()))?;
    let url = format!("https://api.github.com/repos/{project}/releases/latest");
    let answer = http.get(&url, &HttpRequestHeaders::default()).await?;
    let release: Release = serde_json::from_slice(&answer.require_ok(&url)?.body)?;
    // The address of the page is made from the version, so nothing else may be in it.
    release
        .tag_name
        .strip_prefix('v')
        .and_then(AppVersion::parse)
        .ok_or_else(|| SourceError::Parse("the newest release has no version".into()))
}

#[cfg(test)]
mod tests {
    use super::AppVersion;

    #[test]
    fn only_plain_versions_are_read_and_compared_by_their_numbers() {
        let parse = AppVersion::parse;
        assert!(parse("0.10.0") > parse("0.9.12"));
        assert_eq!(parse("1.2.3").unwrap().to_string(), "1.2.3");
        for text in [
            "",
            "1.2",
            "1.2.3.4",
            "1.2.x",
            "1.2.+3",
            "1.2.3/../..",
            "1..3",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }
}

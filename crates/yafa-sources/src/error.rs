use std::path::PathBuf;

/// Errors returned by online font catalog providers, caching, and installation.
///
/// The messages are shown to the user as they are.
#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    #[error("could not connect to {host}; check your internet connection")]
    Unreachable { host: String },

    #[error("{host} did not respond in time")]
    Timeout { host: String },

    #[error("{}", status_message(host, *status))]
    Status { host: String, status: u16 },

    #[error("{0}")]
    Http(String),

    #[error("{0}")]
    Core(#[source] Box<yafa_core::YafaError>),

    #[error("unexpected data format: {0}")]
    Json(#[from] serde_json::Error),

    #[error("file error{}: {source}", path.as_ref().map(|p| format!(" at '{}'", p.display())).unwrap_or_default())]
    Io {
        path: Option<PathBuf>,
        #[source]
        source: std::io::Error,
    },

    #[error("{0}")]
    Parse(String),

    #[error("invalid URL: {0}")]
    InvalidUrl(String),
}

impl SourceError {
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: Some(path.into()),
            source,
        }
    }
}

impl From<yafa_core::YafaError> for SourceError {
    fn from(err: yafa_core::YafaError) -> Self {
        Self::Core(Box::new(err))
    }
}

fn status_message(host: &str, status: u16) -> String {
    match status {
        429 => format!("{host} allows no more downloads right now; try again later"),
        // It answers so if somebody asks more than 60 times an hour.
        403 if host == "api.github.com" => {
            "GitHub allows no more questions right now; try again in an hour".to_string()
        }
        _ => format!("{host} answered with error {status}"),
    }
}

pub type Result<T> = std::result::Result<T, SourceError>;

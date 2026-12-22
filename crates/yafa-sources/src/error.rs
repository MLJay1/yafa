use std::path::PathBuf;

/// Errors returned by online font catalog providers, caching, and installation.
#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    #[error("HTTP error: {0}")]
    Http(String),

    #[error("core error: {0}")]
    Core(#[source] Box<yafa_core::YafaError>),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("I/O error{}: {source}", path.as_ref().map(|p| format!(" at '{}'", p.display())).unwrap_or_default())]
    Io {
        path: Option<PathBuf>,
        #[source]
        source: std::io::Error,
    },

    #[error("parse error: {0}")]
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

pub type Result<T> = std::result::Result<T, SourceError>;

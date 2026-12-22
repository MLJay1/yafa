use std::path::PathBuf;

/// Errors returned by `yafa-core` operations.
#[derive(Debug, thiserror::Error)]
pub enum YafaError {
    #[error("I/O error{}: {source}", path.as_ref().map(|p| format!(" at '{}'", p.display())).unwrap_or_default())]
    Io {
        path: Option<PathBuf>,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to parse TOML at '{path}': {source}")]
    TomlDeserialize {
        path: PathBuf,
        #[source]
        source: toml::de::Error,
    },

    #[error("failed to serialize TOML: {0}")]
    TomlSerialize(#[from] toml::ser::Error),

    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("ZIP archive error: {0}")]
    Zip(#[from] zip::result::ZipError),

    #[error("invalid font file: {reason}")]
    InvalidFont { reason: String },

    #[error("configuration error: {0}")]
    Config(String),
}

impl YafaError {
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: Some(path.into()),
            source,
        }
    }

    pub fn invalid_font(reason: impl Into<String>) -> Self {
        Self::InvalidFont {
            reason: reason.into(),
        }
    }
}

pub type Result<T> = std::result::Result<T, YafaError>;

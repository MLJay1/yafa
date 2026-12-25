use std::path::PathBuf;

/// Errors returned by `yafa-render`.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("I/O error at '{path}': {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("invalid font: {0}")]
    InvalidFont(String),

    #[error("shaping failed: {0}")]
    ShapeFailed(String),

    #[error("outline extraction failed: {0}")]
    OutlineFailed(String),
}

impl RenderError {
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

pub type Result<T> = std::result::Result<T, RenderError>;

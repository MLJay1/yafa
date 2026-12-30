use std::path::PathBuf;

/// Errors returned by OS font activation and discovery operations.
#[derive(Debug, thiserror::Error)]
pub enum OsError {
    #[error("I/O error{}: {source}", path.as_ref().map(|p| format!(" at '{}'", p.display())).unwrap_or_default())]
    Io {
        path: Option<PathBuf>,
        #[source]
        source: std::io::Error,
    },

    #[error("core error: {0}")]
    Core(#[source] Box<yafa_core::YafaError>),

    #[error("Win32 error during {operation}: code {code}")]
    Win32 { operation: &'static str, code: u32 },

    /// Usually solved by trying again later, or by closing that program.
    #[error("another program is using it")]
    InUse,

    /// The user has answered the question for administrator rights with no.
    #[error("administrator rights were not granted")]
    NotPermitted,

    #[error("command '{command}' failed: {message}")]
    Command { command: String, message: String },

    #[error("configuration error: {0}")]
    Config(String),
}

impl OsError {
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: Some(path.into()),
            source,
        }
    }
}

impl From<yafa_core::YafaError> for OsError {
    fn from(err: yafa_core::YafaError) -> Self {
        Self::Core(Box::new(err))
    }
}

pub type Result<T> = std::result::Result<T, OsError>;

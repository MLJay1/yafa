//! Core domain logic, TOML persistence, OpenType metadata parsing, SQLite FTS5 index,
//! archive ingestion, and startup reconciliation for `yafa`.

pub mod config;
pub mod db;
pub mod error;
pub mod ingest;
pub mod metadata;
pub mod model;
pub mod paths;
pub mod reconcile;

pub use config::{
    ActiveMode, ActiveSelection, AppConfig, FamilyManifest, UserPreferences, YafaState,
};
pub use db::{
    CacheDb, CatalogCacheRow, FamilyDetail, FamilyRecord, FamilySummary, FileFingerprint,
    IndexedFontFile, ProviderSyncState, SearchQuery,
};
pub use error::{Result, YafaError};
pub use ingest::{
    CollisionPolicy, FamilyCollision, IngestNotice, IngestReport, ingest_path,
    ingest_path_with_origin,
};
pub use metadata::{parse_font_bytes, parse_font_file};
pub use model::{
    AxisInfo, FontFormat, FontStyle, FormatPreference, LicenseKind, ParsedFontMetadata,
    StyleDedupeKey, normalize_tag, slugify_family,
};
pub use paths::{YafaPaths, default_cache_dir, default_config_file, default_library_root};
pub use reconcile::{ReconcileReport, reconcile_startup};

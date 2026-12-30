//! Core domain logic, TOML persistence, OpenType metadata parsing, SQLite FTS5 index,
//! archive ingestion, and startup reconciliation for `yafa`.

mod builds;
pub mod config;
pub mod db;
pub mod error;
pub mod export;
mod fsutil;
pub mod ingest;
mod license;
pub mod metadata;
pub mod model;
pub mod paths;
pub mod reconcile;
mod script;
pub mod state_guard;

pub use builds::FontBuild;
pub use config::{
    ActiveMode, ActiveSelection, AppConfig, AppIcon, AppPalette, AppUpdates, Appearance, Design,
    FamilyDetails, FamilyManifest, GridLayout, StartView, UserPreferences, ViewLayouts,
    WindowGeometry, YafaState, format_hex_color, parse_hex_color,
};
pub use db::{
    CacheDb, CatalogCacheRow, FamilyDetail, FamilyRecord, FamilySummary, FileFingerprint,
    FileStamp, FontUpdate, IndexedFontFile, ProviderSyncState, SearchQuery, SystemFontFile,
};
pub use error::{Result, YafaError};
pub use export::{ExportReport, export_collection_zip, export_families_zip};
pub use fsutil::is_windows_reserved_name;
pub use ingest::{
    CollisionPolicy, Discard, FamilyCollision, IngestNotice, IngestOptions, IngestReport,
    InstallFamily, KnownFonts, decode_text, has_fonts, ingest_path, ingest_with_options,
    is_license_filename, library_copy_of, sha256_hex,
};
pub use license::is_license_page;
pub use metadata::{parse_font_bytes, parse_font_file};
pub use model::{
    AxisInfo, FontFormat, FontStyle, FormatPreference, LicenseKind, NerdFontVariant,
    ParsedFontMetadata, PreviewAlignment, StyleDedupeKey, normalize_tag, slugify_family,
};
pub use paths::{
    YafaPaths, default_cache_dir, default_config_file, default_library_root, downloads_folder,
};
pub use reconcile::{
    IssueSeverity, LibraryIssue, ReconcileOptions, ReconcileReport, SKIPPED_DIR_NAME,
    ingest_and_settle_source, reconcile_library, reconcile_startup,
};
pub use script::{script_label, script_position, scripts_of_charsets};
pub use state_guard::{
    LibraryProblem, StateBackup, latest_state_backup, open_library_state, record_state_backup,
    replace_library_state,
};

//! Pure-Rust `iced` desktop application for `yafa`.

mod cards;
mod dialogs;
pub mod edits;
pub mod installs;
pub mod library;
pub mod runtime;
pub mod search;
pub mod state;
pub mod theme;
pub mod view;
pub mod watcher;

pub use installs::{InstallEnd, InstallJob, InstallOutcome, InstallStatus};
pub use library::{
    LoadOptions, Recovery, import_dropped_paths, load_library, read_library, recover_library,
    resolve_collision, save_edits, uninstall_family,
};
pub use runtime::YafaApp;
pub use search::score_card;
pub use state::{
    AppEffect, AppState, CanvasTheme, CardPreviewState, CardSpecimen, CatalogSyncResult,
    DrawerState, FontCardItem, LibrarySnapshot, LoadStatus, Message, NavView, PendingCollision,
    PreviewFont, PreviewStyleOption, ProviderFailure, SamplePreset, Screen, SortOrder,
    SpecimenBitmap, SyncScope, SystemOriginFilter, ToastNotice, UndoAction, apply_message,
};

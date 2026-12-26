//! Pure-Rust `iced` desktop application for `yafa`.

mod cards;
pub mod edits;
pub mod installs;
pub mod library;
pub mod runtime;
pub mod search;
pub mod state;
pub mod theme;
pub mod view;

pub use installs::{InstallEnd, InstallJob, InstallOutcome, InstallStatus};
pub use library::{LoadOptions, Recovery, load_library, read_library, recover_library, save_edits};
pub use runtime::YafaApp;
pub use search::score_card;
pub use state::{
    AppEffect, AppState, CanvasTheme, CardPreviewState, CardSpecimen, CatalogSyncResult,
    DrawerState, FontCardItem, LibrarySnapshot, LoadStatus, Message, NavView, PreviewFont,
    PreviewStyleOption, ProviderFailure, SamplePreset, Screen, SortOrder, SpecimenBitmap,
    SyncScope, SystemOriginFilter, apply_message,
};

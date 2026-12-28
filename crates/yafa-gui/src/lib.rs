//! Pure-Rust `iced` desktop application for `yafa`.

mod cards;
mod compare;
mod copy;
mod dialogs;
pub mod edits;
mod facets;
mod filter_panel;
mod grid;
pub mod installs;
pub mod library;
mod overview;
pub mod runtime;
pub mod search;
mod selection;
mod settings;
mod side_scroll;
mod specimen_input;
pub mod state;
pub mod theme;
pub mod view;
pub mod watcher;
mod widgets;

pub use copy::CopyKind;
pub use facets::{CardFilters, FilterOptions, InstallFilter};
pub use installs::{InstallEnd, InstallJob, InstallOutcome, InstallStatus};
pub use library::{
    LoadOptions, Recovery, UninstallReport, copy_system_family, import_dropped_paths, load_library,
    read_library, recover_library, resolve_collision, save_edits, uninstall_families,
};
pub use runtime::YafaApp;
pub use search::score_card;
pub use selection::{BatchAction, ConfirmAction};
pub use state::{
    AppEffect, AppState, CanvasTheme, CardPreviewState, CardSpecimen, CatalogSyncResult,
    CompareFontItem, DrawerState, FontCardItem, GlyphTile, LibrarySnapshot, LoadStatus, Message,
    NavView, OverviewMode, PendingCollision, PreviewFont, PreviewStyleOption, ProviderFailure,
    RenderedText, SamplePreset, Screen, SortOrder, SpecimenBitmap, SyncScope, SystemOriginFilter,
    ToastNotice, UndoAction, apply_message,
};
pub use widgets::{OverviewPictures, Picture};

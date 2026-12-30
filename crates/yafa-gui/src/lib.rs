//! Pure-Rust `iced` desktop application for `yafa`.

pub mod activity;
mod cards;
mod colors;
mod compare;
mod context_menu;
mod copy;
mod dashes;
mod design;
mod dialogs;
pub mod doubles;
pub mod downloads;
pub mod edits;
mod facets;
mod filter_panel;
mod grid;
mod icon;
pub mod installs;
pub mod lettering;
pub mod library;
pub mod link_import;
pub mod linking;
pub mod log_file;
mod middle_scroll;
mod overview;
pub mod runtime;
pub mod search;
mod selection;
mod settings;
mod shortcut_views;
pub mod shortcuts;
mod side_scroll;
mod specimen_input;
pub mod startup;
pub mod state;
pub mod theme;
mod tooltip;
pub mod view;
pub mod watcher;
mod widgets;

pub use activity::{ActivityLog, Entry, Outcome, RunningWork, Work};
pub use context_menu::MenuEntry;
pub use copy::CopyKind;
pub use doubles::{AllFonts, Double, DoubleKind, Doubles, Fix, find_doubles};
pub use facets::{CardFilters, FilterOptions, InstallFilter};
pub use icon::window_icon;
pub use installs::{InstallEnd, InstallJob, InstallOutcome, InstallStatus};
pub use library::{
    DetailsLookup, LoadOptions, MoveProgress, MoveReport, MoveStep, Rebuild, RebuildReport,
    Recovery, Rediscovery, SystemFamily, UninstallReport, UpdateCheck, copy_system_family,
    fill_missing_details, import_dropped_paths, import_linked_fonts, link_family, load_library,
    move_system_fonts, read_library, read_versions, rebuild_family, recover_library,
    rediscover_details, resolve_collision, save_edits, save_family_details, save_update_checks,
    uninstall_families,
};
pub use link_import::LinkImport;
pub use linking::{FontLink, LinkPicker};
pub use runtime::YafaApp;
pub use search::score_card;
pub use selection::{BatchAction, ConfirmAction};
pub use state::{
    AppEffect, AppState, CanvasTheme, CardPreviewState, CardSpecimen, CatalogSyncResult,
    CompareChange, CompareFontItem, DetailsEditor, DetailsField, DrawerState, FontCardItem,
    GlyphTile, LibrarySnapshot, LoadStatus, Message, NavView, OverviewMode, PendingCollision,
    PreviewFont, PreviewInk, PreviewStyleOption, ProviderFailure, RenderedText, SamplePreset,
    Screen, SettingsPage, SortOrder, SpecimenBitmap, SyncScope, SystemOriginFilter, ToastNotice,
    apply_message,
};
pub use widgets::{OverviewPictures, Picture};

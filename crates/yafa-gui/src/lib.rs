//! Pure-Rust `iced` desktop application for `yafa`.

pub mod runtime;
pub mod search;
pub mod state;
pub mod theme;
pub mod view;

pub use runtime::YafaApp;
pub use search::score_card;
pub use state::{
    AppEffect, AppState, CanvasTheme, CardPreviewState, CardSpecimen, CatalogSyncResult,
    DrawerState, FontCardItem, LibrarySnapshot, Message, NavView, PreviewStyleOption,
    SamplePreset, Screen, SortOrder, SpecimenBitmap, SystemOriginFilter, apply_message,
};

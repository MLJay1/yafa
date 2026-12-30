//! The state of the app, and everything that can change it.

mod cards;
mod compare;
mod filters;
mod library;
mod message;
mod model;
mod overview;
mod reducer;
mod render;
mod settings;
mod updates;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use iced::{Point, keyboard};
use yafa_core::{
    AppUpdates, Appearance, FamilySummary, GridLayout, IndexedFontFile, LibraryIssue,
    LibraryProblem, StartView, ViewLayouts, WindowGeometry, YafaPaths, YafaState, slugify_family,
};
use yafa_os::{SystemFontEntry, SystemFontOrigin};
use yafa_sources::{AppVersion, CacheStats, MergedCatalogFamily};

use crate::activity::ActivityLog;
use crate::cards::CardPool;
use crate::context_menu::CardMenu;
use crate::doubles::{Double, Doubles};
use crate::edits::{EditLog, UndoStack};
use crate::facets::{CardFilters, FilterOptions};
use crate::installs::InstallJob;
use crate::library::SystemFamily;
use crate::link_import::LinkImport;
use crate::linking::LinkPicker;
use crate::selection::{ConfirmAction, SelectionSummary};
use crate::shortcuts::{ShortcutEdit, ShortcutMap};
use model::{
    default_style_index, local_style_options, online_style_options, same_style_index, style_label,
    to_render_align,
};

pub use compare::CompareChange;
pub use message::{AppEffect, Message};
pub use model::{
    CanvasTheme, CardPreviewState, CardSpecimen, CatalogSyncResult, ColorPanel, CompareFontItem,
    DetailsEditor, DetailsField, DrawerState, FontCardItem, GLYPHS_PER_PAGE, GlyphTile,
    LibrarySnapshot, LoadStatus, NavView, OverviewMode, PendingCollision, PreviewFont, PreviewInk,
    PreviewStyleOption, ProviderFailure, RenderedText, SamplePreset, Screen, SettingsPage,
    SortOrder, SpecimenBitmap, SyncScope, SystemOriginFilter, ToastNotice, WATERFALL_SIZES_PX,
    WeightAxis, code_point, default_sort_for_view,
};
pub(crate) use overview::offers_of;
pub use reducer::apply_message;

pub const DEFAULT_HEADLINE_TEXT: &str = "The Quick Brown Fox";
pub const DEFAULT_PANGRAM_TEXT: &str = "Sphinx of black quartz, judge my vow";
pub const DEFAULT_PARAGRAPH_TEXT: &str = "Typography exists to honor content. Good letterforms balance proportion, rhythm, and contrast across sizes—from crisp interface labels to long editorial copy. 0123456789 · äöüß€";
pub const MIN_FONT_SIZE_PX: f32 = 14.0;
pub const MAX_FONT_SIZE_PX: f32 = 140.0;
pub const DEFAULT_FONT_SIZE_PX: f32 = 52.0;
/// Longer lists of installs are scrolled.
pub(crate) const MAX_INSTALL_LIST_HEIGHT: f32 = 124.0;

/// Maximum number of fonts pinned simultaneously in the side-by-side comparison modal.
pub const MAX_COMPARE_FONTS: usize = 3;

/// Shown until the library has been read.
const SWITCHING_LIBRARY: &str = "Switching library folder…";
const CHECKING_LIBRARY: &str = "Checking your library…";
const REFRESHING: &str = "Checking your library and system fonts…";

pub(crate) const SIDEBAR_WIDTH: f32 = 232.0;
/// Beside font cards that don't reach to the edges, in line with what is above them.
pub(crate) const GRID_MARGIN: f32 = 16.0;

/// The parts of a font card from top to bottom, in pixels. Card height and layout both use them.
pub(crate) const CARD_PADDING: f32 = 14.0;
pub(crate) const CARD_HEADER_HEIGHT: f32 = 22.0;
pub(crate) const CARD_FOOTER_HEIGHT: f32 = 24.0;
pub(crate) const CARD_SPACING: f32 = 6.0;

/// Text being typed into a card is rendered up to this width; the editor scrolls through it.
const MAX_EDITED_WIDTH_PX: u32 = 4000;

/// Beyond this, larger images cost memory without looking any better.
const MAX_SCALE_FACTOR: f32 = 3.0;

/// Maximum cached card specimen bitmaps retained in memory before LRU eviction.
pub const MAX_CACHED_CARD_SPECIMENS: usize = 256;
/// On sharp displays images are large, so fewer of them are kept.
const MAX_CARD_SPECIMEN_BYTES: usize = 96 * 1024 * 1024;
/// More than a window shows, so no visible card loses its image.
const MIN_CACHED_CARD_SPECIMENS: usize = 80;

/// Pure application state decoupled from windowing so state transitions are unit-testable.
#[derive(Debug, Clone)]
pub struct AppState {
    pub screen: Screen,
    pub paths: Option<YafaPaths>,
    pub yafa_state: YafaState,
    /// Edits of `yafa_state` on their way to `yafa.toml`.
    pub edits: EditLog,
    /// What Ctrl+Z takes back.
    pub undo_stack: UndoStack,
    /// What the message being handled does, if it can be taken back.
    pub(crate) undoable: Option<String>,
    pub active_view: NavView,
    pub system_origin_filter: SystemOriginFilter,
    /// What yafa opens with, see [`AppState::open_start_view`].
    pub start_view: StartView,
    /// The user has not picked a view yet, so an empty library may give way to online fonts.
    pub choose_start_view: bool,
    pub favorites_only: bool,
    pub selected_collection: Option<String>,
    pub search_query: String,
    pub search_exact: bool,
    pub filters: CardFilters,
    /// What the fonts of the current view can be filtered by.
    pub filter_options: FilterOptions,
    pub show_filters: bool,
    /// The tag being typed for all selected fonts, while that is open.
    pub batch_tag_input: Option<String>,
    pub commercial_safe_only: bool,
    pub sample_preset: SamplePreset,
    pub sample_text: String,
    pub font_size_px: f32,
    /// The look of the window on this computer.
    pub appearance: Appearance,
    pub canvas_theme: CanvasTheme,
    /// Open while the user chooses colors for previews.
    pub color_panel: Option<ColorPanel>,
    pub sort_order: SortOrder,
    /// Whether the user manually selected a sort order (otherwise local/system default to A–Z
    /// and Browse Online defaults to Popular).
    pub sort_order_custom: bool,
    pub random_seed: u64,
    /// How the fonts are arranged in each view, see [`AppState::layout`].
    pub layouts: ViewLayouts,
    /// The layout the images on display were rendered for.
    pub(crate) shown_layout: GridLayout,
    /// What the shortcut for the list goes back to.
    pub(crate) last_columns: Option<GridLayout>,
    pub show_settings: bool,
    pub settings_page: SettingsPage,
    /// The shortcuts in use. They follow the ones in `yafa_state`.
    pub shortcuts: ShortcutMap,
    /// Set while a shortcut is being changed in the settings.
    pub shortcut_edit: Option<ShortcutEdit>,
    /// Whether the overview of all shortcuts is open.
    pub show_shortcuts: bool,
    /// What is being done and has been done, and whether the list of it is open.
    pub activity: ActivityLog,
    pub show_activity: bool,
    /// Set while the list of fonts that exist more than once is open.
    pub doubles: Option<Doubles>,
    pub link_import: Option<LinkImport>,
    /// What the user has typed there last.
    pub(crate) last_link: String,
    /// The one whose font was opened from there.
    pub shown_double: Option<Double>,
    /// Set while the user links an installed font to an online one.
    pub linking: Option<LinkPicker>,
    /// The time in seconds since 1970, as of the message being handled.
    pub now: i64,
    pub hovered_card: Option<String>,
    /// Index of the keyboard-focused card in `cached_cards`.
    pub focused_card_idx: Option<usize>,
    /// Ids of the highlighted cards. All of them are in `cached_cards`.
    pub selected_cards: HashSet<String>,
    /// Cached counts for the current selection so `view()` doesn't scan `cached_cards` every frame.
    pub(crate) selection_summary_cached: SelectionSummary,
    /// The card a range selected with Shift starts from.
    pub(crate) selection_anchor: Option<String>,
    pub modifiers: keyboard::Modifiers,
    /// Where the right mouse button was pressed last.
    pub(crate) pointer: Point,
    /// Open after a right click on a font.
    pub(crate) context_menu: Option<CardMenu>,
    pub active_preview: Option<CardPreviewState>,
    /// Running and failed installs, oldest first.
    pub installs: Vec<InstallJob>,
    pub new_collection_input: String,
    /// Inline collection rename state `(old_name, draft_new_name)`.
    pub renaming_collection: Option<(String, String)>,
    pub status_banner: Option<String>,
    /// Why the active fonts don't match the library. Shown until that is over.
    pub(crate) activation_problem: Option<String>,
    /// Without a connection, once is enough to try to load the first online fonts.
    pub(crate) has_tried_catalogs: bool,
    /// Dismissible toast banner shown above the grid (supports optional Undo).
    pub toast: Option<ToastNotice>,
    pub(crate) next_toast_id: u64,
    /// Filename conflicts awaiting user resolution (Update / Keep both / Skip).
    pub pending_collisions: Vec<PendingCollision>,
    /// True while a user drags files over the app window.
    pub drag_hovered: bool,
    /// Dropped files that have not been imported yet. Several files arrive one by one.
    pub dropped_paths: Vec<PathBuf>,
    /// System fonts that are being copied to the library.
    pub copying_system_fonts: HashSet<String>,
    /// Fonts whose missing details have been looked up in the current online catalogs.
    pub(crate) looked_up_details: HashSet<String>,
    /// The font whose missing details the user has asked for.
    pub rediscovering: Option<String>,
    /// New versions of installed fonts by slug, as their sources call them.
    pub font_updates: HashMap<String, String>,
    /// The note about new versions has been closed.
    pub updates_dismissed: bool,
    pub(crate) has_checked_updates: bool,
    /// Whether to look for new versions of Yafa, and what the user knows already.
    pub app_updates: AppUpdates,
    /// Whether to offer the import of fonts that land in the downloads folder.
    pub watch_downloads: bool,
    /// Downloaded files with fonts that the user hasn't decided about.
    pub downloads: Vec<PathBuf>,
    /// Archives that Yafa has made itself. They aren't downloads.
    pub(crate) own_exports: HashSet<PathBuf>,
    /// A version that is newer than this one.
    pub new_app_version: Option<AppVersion>,
    /// The user has asked for a new version of Yafa.
    pub is_checking_app: bool,
    /// The font whose new version the user has asked about.
    pub checking_update: Option<String>,
    /// Files whose conflict the user wants to decide later.
    pub snoozed_collisions: HashSet<PathBuf>,
    /// Something that needs a second click before it happens.
    pub confirm: Option<ConfirmAction>,
    /// Whether Enter presses "Cancel" in that question, instead of the button that does it.
    pub is_cancel_chosen: bool,
    /// Fonts pinned for side-by-side or Heading/Body comparison (up to [`MAX_COMPARE_FONTS`]).
    pub compare_items: Vec<CompareFontItem>,
    pub show_compare: bool,
    pub compare_pairing_mode: bool,
    pub compare_heading_text: String,
    pub compare_body_text: String,
    /// Preview disk cache statistics shown in Settings.
    pub preview_cache_stats: Option<CacheStats>,
    /// Last successful sync UNIX timestamps per provider ID shown in Settings.
    pub provider_last_synced: HashMap<String, i64>,
    /// The size and position of the window right now.
    pub window_geometry: Option<WindowGeometry>,
    /// How the window is opened next time.
    pub remembered_window: Option<WindowGeometry>,
    /// Last observed window height, so horizontal-only resizes don't overwrite `viewport_height`.
    pub(crate) last_window_height: Option<u32>,
    /// Root of the library that is being opened instead of the current one.
    pub switching_to: Option<PathBuf>,
    /// The library has not been read yet, so `yafa_state` is a placeholder.
    pub library_loading: bool,
    pub library_problem: Option<LibraryProblem>,
    pub backup_age: Option<String>,
    pub confirm_start_fresh: bool,
    pub library_issues: Vec<LibraryIssue>,
    /// Fonts that were moved to the library, with their old files that another program has open.
    pub fonts_in_use: Vec<SystemFamily>,
    pub missing_active: Vec<String>,
    pub show_issue_details: bool,
    pub library_sequence: u64,
    pub catalog_status: LoadStatus,
    pub system_fonts_status: LoadStatus,
    pub is_syncing_catalog: bool,
    /// The user has asked to look for changes in the library, and in the system.
    pub(crate) is_checking_library: bool,
    pub(crate) is_checking_system: bool,
    pub provider_failures: Vec<ProviderFailure>,
    pub local_families: Vec<FamilySummary>,
    pub local_preview_files: HashMap<String, PathBuf>,
    pub local_files_by_family: HashMap<String, Vec<IndexedFontFile>>,
    pub online_families: Vec<MergedCatalogFamily>,
    pub system_fonts: Vec<SystemFontEntry>,
    pub(crate) system_counts: (usize, usize, usize),
    pub(crate) local_slugs_cached: HashSet<String>,
    pub(crate) active_local_count_cached: usize,
    pub(crate) enabled_online_count_cached: usize,
    pub(crate) provider_counts_cached: HashMap<String, usize>,
    pub(crate) card_pool: CardPool,
    /// The cards on display after search and tags, in order.
    pub cached_cards: Vec<Arc<FontCardItem>>,
    pub scroll_offset_y: f32,
    pub viewport_height: f32,
    pub overscan_rows: usize,
    pub specimens: HashMap<String, CardSpecimen>,
    pub specimen_lru_tick: u64,
    pub in_flight_renders: HashMap<String, u64>,
    /// Fonts that could not be shown. They are tried again after a refresh or a click.
    pub failed_previews: HashSet<PreviewFont>,
    /// Addresses of families that are being downloaded only to show them.
    pub loading_packages: HashSet<String>,
    pub render_epoch: u64,
    /// How many pixels the display shows per unit of length.
    pub scale_factor: f32,
    pub drawer: Option<DrawerState>,
}

impl AppState {
    pub fn onboarding(default_folder: String) -> Self {
        Self {
            screen: Screen::Onboarding {
                folder_input: default_folder,
                error: None,
            },
            paths: None,
            yafa_state: YafaState::default(),
            edits: EditLog::default(),
            undo_stack: UndoStack::default(),
            undoable: None,
            active_view: NavView::MyLibrary,
            system_origin_filter: SystemOriginFilter::All,
            start_view: StartView::default(),
            choose_start_view: true,
            favorites_only: false,
            selected_collection: None,
            search_query: String::new(),
            search_exact: false,
            filters: CardFilters::default(),
            filter_options: FilterOptions::default(),
            show_filters: false,
            batch_tag_input: None,
            commercial_safe_only: true,
            sample_preset: SamplePreset::Names,
            sample_text: String::new(),
            font_size_px: DEFAULT_FONT_SIZE_PX,
            appearance: Appearance::default(),
            canvas_theme: CanvasTheme::Dark,
            color_panel: None,
            sort_order: SortOrder::Alphabetical,
            sort_order_custom: false,
            random_seed: 0x9E37_79B9_7F4A_7C15,
            layouts: ViewLayouts::default(),
            shown_layout: GridLayout::default(),
            last_columns: None,
            show_settings: false,
            settings_page: SettingsPage::default(),
            shortcuts: ShortcutMap::default(),
            shortcut_edit: None,
            show_shortcuts: false,
            activity: ActivityLog::default(),
            show_activity: false,
            doubles: None,
            link_import: None,
            last_link: String::new(),
            shown_double: None,
            linking: None,
            now: 0,
            hovered_card: None,
            focused_card_idx: None,
            selected_cards: HashSet::new(),
            selection_summary_cached: SelectionSummary::default(),
            selection_anchor: None,
            modifiers: keyboard::Modifiers::empty(),
            pointer: Point::ORIGIN,
            context_menu: None,
            active_preview: None,
            installs: Vec::new(),
            new_collection_input: String::new(),
            renaming_collection: None,
            status_banner: None,
            activation_problem: None,
            has_tried_catalogs: false,
            toast: None,
            next_toast_id: 0,
            pending_collisions: Vec::new(),
            drag_hovered: false,
            dropped_paths: Vec::new(),
            copying_system_fonts: HashSet::new(),
            looked_up_details: HashSet::new(),
            rediscovering: None,
            font_updates: HashMap::new(),
            updates_dismissed: false,
            has_checked_updates: false,
            app_updates: AppUpdates::default(),
            watch_downloads: false,
            downloads: Vec::new(),
            own_exports: HashSet::new(),
            new_app_version: None,
            is_checking_app: false,
            checking_update: None,
            snoozed_collisions: HashSet::new(),
            confirm: None,
            is_cancel_chosen: false,
            compare_items: Vec::new(),
            show_compare: false,
            compare_pairing_mode: false,
            compare_heading_text: "Designing With Expressive Type".to_string(),
            compare_body_text: DEFAULT_PARAGRAPH_TEXT.to_string(),
            preview_cache_stats: None,
            provider_last_synced: HashMap::new(),
            window_geometry: None,
            remembered_window: None,
            last_window_height: None,
            switching_to: None,
            library_loading: false,
            library_problem: None,
            backup_age: None,
            confirm_start_fresh: false,
            library_issues: Vec::new(),
            fonts_in_use: Vec::new(),
            missing_active: Vec::new(),
            show_issue_details: false,
            library_sequence: 0,
            catalog_status: LoadStatus::NotStarted,
            system_fonts_status: LoadStatus::NotStarted,
            is_syncing_catalog: false,
            is_checking_library: false,
            is_checking_system: false,
            provider_failures: Vec::new(),
            local_families: Vec::new(),
            local_preview_files: HashMap::new(),
            local_files_by_family: HashMap::new(),
            online_families: Vec::new(),
            system_fonts: Vec::new(),
            system_counts: (0, 0, 0),
            local_slugs_cached: HashSet::new(),
            active_local_count_cached: 0,
            enabled_online_count_cached: 0,
            provider_counts_cached: HashMap::new(),
            card_pool: CardPool::default(),
            cached_cards: Vec::new(),
            scroll_offset_y: 0.0,
            viewport_height: 760.0,
            overscan_rows: 3,
            specimens: HashMap::new(),
            specimen_lru_tick: 0,
            in_flight_renders: HashMap::new(),
            failed_previews: HashSet::new(),
            loading_packages: HashSet::new(),
            render_epoch: 1,
            scale_factor: 1.0,
            drawer: None,
        }
    }

    pub fn workspace(paths: YafaPaths) -> Self {
        let mut s = Self::onboarding(paths.root.to_string_lossy().into_owned());
        s.screen = Screen::Workspace;
        s.paths = Some(paths);
        s
    }

    /// Why `yafa.toml` must not be written right now, if so.
    pub fn save_block_reason(&self) -> Option<&'static str> {
        if self.library_loading {
            Some("Your library is still loading. Try again in a moment.")
        } else if self.library_problem.is_some() {
            Some("Not changed: your library needs attention first (see above the font list).")
        } else {
            None
        }
    }

    /// Whether the commercial-safe filter applies to what is currently shown. It guards the
    /// choice of online fonts; fonts already on this machine are always listed.
    pub fn license_filter_applies(&self) -> bool {
        self.active_view == NavView::BrowseOnline
            || self.favorites_only
            || self.selected_collection.is_some()
    }

    pub fn is_preview_failed(&self, font: Option<&PreviewFont>) -> bool {
        font.is_some_and(|font| self.failed_previews.contains(font))
    }

    /// Provider failures worth showing: those of sources the user has turned on.
    pub fn visible_provider_failures(&self) -> impl Iterator<Item = &ProviderFailure> {
        self.provider_failures
            .iter()
            .filter(|failure| self.is_provider_enabled(&failure.provider_id))
    }

    pub(super) fn is_pending(&self, status: LoadStatus) -> bool {
        match status {
            LoadStatus::NotStarted => self.library_loading,
            LoadStatus::Loading => true,
            LoadStatus::Done => false,
        }
    }

    /// Whether `view` is missing fonts that are still being loaded.
    pub fn is_view_loading(&self, view: NavView) -> bool {
        match view {
            NavView::MyLibrary | NavView::Active => {
                self.library_loading && self.local_families.is_empty()
            }
            NavView::BrowseOnline => {
                self.online_families.is_empty()
                    && (self.is_pending(self.catalog_status) || self.is_syncing_catalog)
            }
            NavView::System => {
                self.system_fonts.is_empty() && self.is_pending(self.system_fonts_status)
            }
        }
    }

    /// What to say instead of "nothing here" while the fonts on display are being loaded.
    pub fn loading_label(&self) -> Option<&'static str> {
        if self.favorites_only || self.selected_collection.is_some() {
            return [NavView::MyLibrary, NavView::BrowseOnline, NavView::System]
                .into_iter()
                .any(|view| self.is_view_loading(view))
                .then_some("Loading your fonts…");
        }
        self.is_view_loading(self.active_view)
            .then_some(match self.active_view {
                NavView::MyLibrary | NavView::Active => "Loading your library…",
                NavView::BrowseOnline => "Loading online fonts…",
                NavView::System => "Loading system fonts…",
            })
    }

    /// Zero-copy slice of the currently filtered & sorted font cards.
    pub fn filtered_cards(&self) -> &[Arc<FontCardItem>] {
        &self.cached_cards
    }

    /// Count of fonts in a provider (used in the Settings modal).
    pub fn cached_count_for_provider(&self, provider_id: &str) -> usize {
        self.provider_counts_cached
            .get(provider_id)
            .copied()
            .unwrap_or(0)
    }

    /// Returns true if a provider is enabled in user preferences.
    pub fn is_provider_enabled(&self, provider_id: &str) -> bool {
        !self
            .yafa_state
            .preferences
            .disabled_providers
            .contains(provider_id)
    }

    /// Count of online families that have at least one enabled provider offer.
    pub fn enabled_online_count(&self) -> usize {
        self.enabled_online_count_cached
    }

    /// Count of local families currently active in the OS.
    pub fn active_local_count(&self) -> usize {
        self.active_local_count_cached
    }

    /// Recomputes cached O(1) sidebar, provider, and local-slug lookup counts.
    pub(crate) fn refresh_sidebar_counts(&mut self) {
        self.local_slugs_cached = self.local_families.iter().map(|f| f.slug.clone()).collect();
        self.active_local_count_cached = self
            .local_families
            .iter()
            .filter(|f| self.yafa_state.active.contains_key(&f.slug))
            .count();

        let disabled = &self.yafa_state.preferences.disabled_providers;
        let mut enabled_online = 0usize;
        let mut by_provider: HashMap<String, usize> = HashMap::new();
        for fam in &self.online_families {
            let mut has_enabled = false;
            let primary_id = fam.primary_source.provider.as_str();
            *by_provider.entry(primary_id.to_string()).or_insert(0) += 1;
            if !disabled.contains(primary_id) {
                has_enabled = true;
            }
            for alt in &fam.alternative_sources {
                let alt_id = alt.provider.as_str();
                if alt_id != primary_id {
                    *by_provider.entry(alt_id.to_string()).or_insert(0) += 1;
                }
                if !disabled.contains(alt_id) {
                    has_enabled = true;
                }
            }
            if has_enabled {
                enabled_online += 1;
            }
        }
        self.enabled_online_count_cached = enabled_online;
        self.provider_counts_cached = by_provider;
    }

    /// Returns `(total_members, installed_local_count, active_local_count)` for a collection.
    pub fn collection_local_stats(&self, collection: &str) -> (usize, usize, usize) {
        let Some(members) = self.yafa_state.collections.get(collection) else {
            return (0, 0, 0);
        };
        let mut local = 0;
        let mut active = 0;
        for slug in members {
            let is_local = if !self.local_slugs_cached.is_empty() || self.local_families.is_empty()
            {
                self.local_slugs_cached.contains(slug.as_str())
            } else {
                self.local_families.iter().any(|f| f.slug == *slug)
            };
            if is_local {
                local += 1;
                if self.yafa_state.active.contains_key(slug) {
                    active += 1;
                }
            }
        }
        (members.len(), local, active)
    }

    /// Whether something covers the fonts, so that the keyboard must not reach them.
    pub fn has_modal_open(&self) -> bool {
        self.color_panel.is_some() || self.has_dialog_open()
    }

    /// Whether one of the windows is open that can be in front of all other dialogs.
    pub(crate) fn has_window_open(&self) -> bool {
        self.show_activity
            || self.doubles.is_some()
            || self.linking.is_some()
            || self.link_import.is_some()
    }

    /// Whether a dialog is open. The colors for previews are only a panel.
    pub(crate) fn has_dialog_open(&self) -> bool {
        self.show_settings
            || self.show_shortcuts
            || self.has_window_open()
            || self.show_compare
            || self.drawer.is_some()
            || self.confirm.is_some()
            || !self.pending_collisions.is_empty()
    }

    /// `(total_families, user_installed_families, os_bundled_families)`, counted when the cards
    /// are built.
    pub fn system_family_counts(&self) -> (usize, usize, usize) {
        self.system_counts
    }

    pub(crate) fn count_system_families(&self) -> (usize, usize, usize) {
        let mut user_installed: HashMap<String, bool> = HashMap::new();
        for entry in &self.system_fonts {
            *user_installed
                .entry(slugify_family(&entry.family_name))
                .or_default() |= entry.origin == SystemFontOrigin::UserInstalled;
        }
        let total = user_installed.len();
        let by_user = user_installed.values().filter(|by_user| **by_user).count();
        (total, by_user, total - by_user)
    }

    /// Returns true when the user has narrowed the current view via search, tags, or origin filter.
    pub fn has_active_filters(&self) -> bool {
        !self.search_query.trim().is_empty()
            || self.effective_filters().count() > 0
            || (self.active_view == NavView::System
                && !self.favorites_only
                && self.selected_collection.is_none()
                && self.system_origin_filter != SystemOriginFilter::All)
    }

    /// Assigns a unique ID and shows a toast without changing `status_banner`.
    pub(crate) fn show_toast(&mut self, mut toast: ToastNotice) {
        self.next_toast_id = self.next_toast_id.wrapping_add(1).max(1);
        toast.id = self.next_toast_id;
        self.toast = Some(toast);
    }

    /// Says what was done and offers to take it back.
    pub(crate) fn notify_undoable(&mut self, message: String) {
        self.notify(ToastNotice::info(message.clone()));
        self.undoable = Some(message);
    }

    /// Shows a message in the sidebar and as a toast.
    pub(crate) fn notify(&mut self, toast: ToastNotice) {
        self.status_banner = Some(toast.message.clone());
        self.show_toast(toast);
    }
}

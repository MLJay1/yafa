use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use bytes::Bytes;
use iced::keyboard;
use yafa_core::{
    ActiveMode, ActiveSelection, AxisInfo, CollisionPolicy, ExportReport, FamilyCollision,
    FamilySummary, FormatPreference, IndexedFontFile, LibraryIssue, LibraryProblem, LicenseKind,
    NerdFontVariant, PreviewAlignment, WindowGeometry, YafaPaths, YafaState, normalize_tag,
    slugify_family,
};
use yafa_os::{SystemFontEntry, SystemFontOrigin};
use yafa_render::{FontInspection, TextCoverage};
use yafa_sources::{
    CacheStats, DownloadProgress, FontSourceOffer, LocalStatus, MergedCatalogFamily,
};

use crate::cards::CardPool;
use crate::edits::EditLog;
use crate::installs::{InstallEnd, InstallJob, InstallStatus, plural};
use crate::library::{Recovery, UninstallReport};
use crate::selection::{BatchAction, ConfirmAction};
use crate::watcher::is_managed_drop_source;

pub const DEFAULT_HEADLINE_TEXT: &str = "The Quick Brown Fox";
pub const DEFAULT_PANGRAM_TEXT: &str = "Sphinx of black quartz, judge my vow";
pub const DEFAULT_PARAGRAPH_TEXT: &str = "Typography exists to honor content. Good letterforms balance proportion, rhythm, and contrast across sizes—from crisp interface labels to long editorial copy. 0123456789 · äöüß€";
pub const MIN_FONT_SIZE_PX: f32 = 14.0;
pub const MAX_FONT_SIZE_PX: f32 = 140.0;
pub const DEFAULT_FONT_SIZE_PX: f32 = 52.0;

/// Maximum number of fonts pinned simultaneously in the side-by-side comparison modal.
pub const MAX_COMPARE_FONTS: usize = 3;

/// The parts of a font card from top to bottom, in pixels. Card height and layout both use them.
pub(crate) const CARD_PADDING: f32 = 14.0;
pub(crate) const CARD_HEADER_HEIGHT: f32 = 22.0;
pub(crate) const CARD_FOOTER_HEIGHT: f32 = 24.0;
pub(crate) const CARD_SPACING: f32 = 6.0;

/// Text being typed into a card is rendered up to this width; the editor scrolls through it.
const MAX_EDITED_WIDTH_PX: u32 = 4000;

/// Maximum cached card specimen bitmaps retained in memory before LRU eviction.
pub const MAX_CACHED_CARD_SPECIMENS: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    Onboarding {
        folder_input: String,
        error: Option<String>,
    },
    Workspace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavView {
    BrowseOnline,
    MyLibrary,
    Active,
    System,
}

/// Filter for distinguishing OS-bundled vs pre-existing user-installed fonts in System view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SystemOriginFilter {
    #[default]
    All,
    UserInstalled,
    OsBundled,
}

/// Result returned by a background online catalog sync.
#[derive(Debug, Clone)]
pub struct CatalogSyncResult {
    pub families: Vec<MergedCatalogFamily>,
    /// Providers that were asked for their font list; the others were still up to date.
    pub attempted: BTreeSet<String>,
    pub failures: Vec<ProviderFailure>,
}

/// An online source whose font list could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderFailure {
    pub provider_id: String,
    pub reason: String,
}

/// Which font lists to load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncScope {
    /// Missing or outdated ones.
    Outdated,
    All,
    Only(BTreeSet<String>),
}

/// The font file behind a preview.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PreviewFont {
    Local(PathBuf),
    Online(String),
}

impl PreviewFont {
    fn choose(local: Option<&PathBuf>, online: Option<&String>) -> Option<Self> {
        local
            .map(|path| Self::Local(path.clone()))
            .or_else(|| online.map(|url| Self::Online(url.clone())))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CanvasTheme {
    #[default]
    Dark,
    Light,
}

impl CanvasTheme {
    pub fn colors(self) -> ([u8; 4], [u8; 4]) {
        match self {
            Self::Dark => ([245, 244, 235, 255], [14, 14, 14, 255]),
            Self::Light => ([17, 17, 17, 255], [246, 244, 234, 255]),
        }
    }

    /// Like [`Self::colors`] for text on font cards, where the card shows through.
    pub fn card_colors(self) -> ([u8; 4], [u8; 4]) {
        let (foreground, [r, g, b, _]) = self.colors();
        (foreground, [r, g, b, 0])
    }

    pub fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }
}

/// Available ordering modes for the font catalog & local library grids.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortOrder {
    #[default]
    Popular,
    Recent,
    Oldest,
    Alphabetical,
    ReverseAlphabetical,
    MostStyles,
    Random,
}

impl SortOrder {
    pub const ALL: &[SortOrder] = &[
        Self::Popular,
        Self::Recent,
        Self::Oldest,
        Self::Alphabetical,
        Self::MostStyles,
        Self::Random,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Popular => "Popular",
            Self::Recent => "New",
            Self::Oldest => "Old",
            Self::Alphabetical => "A–Z",
            Self::ReverseAlphabetical => "Z–A",
            Self::MostStyles => "Styles",
            Self::Random => "Random",
        }
    }
}

/// Quick sample-text preset modes inspired by Fontshare.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SamplePreset {
    #[default]
    Names,
    Headline,
    Pangram,
    Custom,
}

/// Raw RGBA bitmap emitted by the off-thread renderer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecimenBitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Bytes,
}

/// Cached card specimen retained across resizes (stale-while-revalidate) to avoid flashing.
#[derive(Debug, Clone)]
pub struct CardSpecimen {
    pub epoch: u64,
    pub last_used: u64,
    pub bitmap: SpecimenBitmap,
}

/// A selectable style/weight entry usable for both inline card preview and overview modal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewStyleOption {
    pub label: String,
    pub weight: u16,
    pub is_italic: bool,
    pub is_variable: bool,
    pub local_path: Option<PathBuf>,
    pub online_preview_url: Option<String>,
}

impl PreviewStyleOption {
    fn font(&self) -> Option<PreviewFont> {
        PreviewFont::choose(self.local_path.as_ref(), self.online_preview_url.as_ref())
    }
}

/// The style shown first: the variable font, else the upright style closest to regular.
fn default_style_index(styles: &[PreviewStyleOption]) -> usize {
    styles
        .iter()
        .enumerate()
        .min_by_key(|(_, s)| (s.is_italic, !s.is_variable, s.weight.abs_diff(400)))
        .map_or(0, |(idx, _)| idx)
}

/// Styles of an installed family, one per file.
fn local_style_options(files: &[IndexedFontFile], paths: &YafaPaths) -> Vec<PreviewStyleOption> {
    files
        .iter()
        .map(|f| {
            // One download can hold several families, e.g. JetBrains Mono with and without
            // ligatures. Their style names repeat, so the full name has to tell them apart.
            let is_ambiguous = files.iter().any(|other| {
                other.filename != f.filename
                    && other.subfamily == f.subfamily
                    && other.is_variable == f.is_variable
            });
            let name = f
                .full_name
                .as_ref()
                .filter(|_| is_ambiguous)
                .unwrap_or(&f.subfamily);
            PreviewStyleOption {
                label: style_label(name, f.is_variable),
                weight: f.weight,
                is_italic: f.style == yafa_core::FontStyle::Italic,
                is_variable: f.is_variable,
                local_path: Some(paths.library.join(&f.rel_path)),
                online_preview_url: None,
            }
        })
        .collect()
}

/// Styles an online source has previews for.
fn online_style_options(offer: &FontSourceOffer) -> Vec<PreviewStyleOption> {
    offer
        .styles
        .iter()
        .filter(|s| s.download_url.is_some())
        .map(|s| PreviewStyleOption {
            label: s.name.clone(),
            weight: s.weight,
            is_italic: s.style == yafa_core::FontStyle::Italic,
            is_variable: s.is_variable,
            local_path: None,
            online_preview_url: s.download_url.clone(),
        })
        .collect()
}

/// Fontshare-style inline live preview state active on a single font card.
#[derive(Debug, Clone, PartialEq)]
pub struct CardPreviewState {
    pub card_id: String,
    pub slug: String,
    pub font_name: String,
    pub text: String,
    pub styles: Vec<PreviewStyleOption>,
    pub style_idx: usize,
    /// `(min, current, max)` for the primary `wght` variable axis when present.
    pub weight_axis: Option<(f32, f32, f32)>,
    pub weight_default: f32,
    pub default_local_path: Option<PathBuf>,
    pub default_online_url: Option<String>,
    pub rendered: Option<RenderedText>,
}

/// One line of text as an image, with the places a text cursor can go.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderedText {
    /// The text it was made for. If that is empty, the image shows a placeholder.
    pub text: String,
    pub bitmap: SpecimenBitmap,
    /// See [`yafa_render::RenderedSpecimen::caret_stops`].
    pub caret_stops: Vec<f32>,
}

impl CardPreviewState {
    pub fn active_style(&self) -> Option<&PreviewStyleOption> {
        self.styles.get(self.style_idx)
    }

    pub fn active_style_label(&self) -> &str {
        self.active_style()
            .map(|s| s.label.as_str())
            .unwrap_or("Regular")
    }

    pub fn font(&self) -> Option<PreviewFont> {
        self.active_style()
            .and_then(PreviewStyleOption::font)
            .or_else(|| {
                PreviewFont::choose(
                    self.default_local_path.as_ref(),
                    self.default_online_url.as_ref(),
                )
            })
    }

    /// `(min, current, max)` for the weight slider; only a variable font reacts to it.
    pub fn weight_slider(&self) -> Option<(f32, f32, f32)> {
        self.weight_axis
            .filter(|_| self.active_style().is_some_and(|s| s.is_variable))
    }

    pub fn variations(&self) -> Vec<(String, f32)> {
        if let Some((_, cur, _)) = self.weight_slider() {
            vec![("wght".to_string(), cur)]
        } else {
            Vec::new()
        }
    }
}

/// Unified font card view model rendered in the virtualized hairline grid.
#[derive(Debug, Clone, PartialEq)]
pub struct FontCardItem {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub designer: Option<String>,
    pub foundry: Option<String>,
    pub license: LicenseKind,
    pub is_variable: bool,
    pub axes: Vec<AxisInfo>,
    /// Zero if the source doesn't say.
    pub style_count: usize,
    pub tags: BTreeSet<String>,
    pub local_status: LocalStatus,
    pub is_favorite: bool,
    pub local_preview_path: Option<PathBuf>,
    pub online_preview_url: Option<String>,
    pub primary_offer: Option<FontSourceOffer>,
    pub alternative_sources: Vec<FontSourceOffer>,
    pub source_name: String,
    pub source_url: Option<String>,
    pub source_view: NavView,
    pub system_origin: Option<SystemFontOrigin>,
    pub popularity_score: Option<f64>,
    pub date_added: Option<String>,
    pub updated_at: i64,
}

impl FontCardItem {
    pub fn font(&self) -> Option<PreviewFont> {
        PreviewFont::choose(
            self.local_preview_path.as_ref(),
            self.online_preview_url.as_ref(),
        )
    }
}

/// A font pinned into the side-by-side / heading-body comparison tray.
#[derive(Debug, Clone, PartialEq)]
pub struct CompareFontItem {
    pub card_id: String,
    pub slug: String,
    pub name: String,
    pub source_name: String,
    pub font: PreviewFont,
    pub size_px: f32,
    pub letter_spacing_em: f32,
    pub line_height: f32,
    pub bitmap: Option<SpecimenBitmap>,
}

fn style_label(name: &str, is_variable: bool) -> String {
    if is_variable && !name.contains("Variable") {
        format!("{name} (Variable)")
    } else {
        name.to_string()
    }
}

impl CompareFontItem {
    /// `None` if there is nothing to preview the font with.
    pub(crate) fn of(card: &FontCardItem, size_px: f32) -> Option<Self> {
        card.font().map(|font| Self {
            card_id: card.id.clone(),
            slug: card.slug.clone(),
            name: card.name.clone(),
            source_name: card.source_name.clone(),
            font,
            size_px,
            letter_spacing_em: 0.0,
            line_height: 1.45,
            bitmap: None,
        })
    }

    /// Side by side, all fonts have the same size. As a pair, the first is for headings.
    pub(crate) fn initial_size(is_pair: bool, idx: usize) -> f32 {
        match (is_pair, idx) {
            (false, _) => 34.0,
            (true, 0) => 42.0,
            (true, _) => 18.0,
        }
    }
}

/// Floating Font Overview modal state.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawerState {
    pub slug: String,
    pub name: String,
    pub designer: Option<String>,
    pub foundry: Option<String>,
    pub source_name: String,
    pub source_url: Option<String>,
    pub source_view: NavView,
    pub system_origin: Option<SystemFontOrigin>,
    pub license: LicenseKind,
    pub is_installed: bool,
    pub modal_text: String,
    pub modal_size_px: f32,
    pub paragraph_mode: bool,
    pub letter_spacing_em: f32,
    pub line_height: f32,
    pub coverage_input: String,
    pub coverage_result: Option<TextCoverage>,
    pub axes: Vec<AxisInfo>,
    pub axis_values: BTreeMap<String, f32>,
    pub files: Vec<IndexedFontFile>,
    pub styles: Vec<PreviewStyleOption>,
    pub selected_style_idx: usize,
    pub local_preview_path: Option<PathBuf>,
    pub online_preview_url: Option<String>,
    pub selected_source_idx: usize,
    pub offers: Vec<FontSourceOffer>,
    pub license_text: Option<String>,
    pub custom_tag_input: String,
    pub inspection: Option<FontInspection>,
    pub feature_overrides: BTreeMap<String, bool>,
    pub selected_charset_idx: usize,
    pub specimen_bitmap: Option<SpecimenBitmap>,
    pub glyph_specimen_bitmap: Option<SpecimenBitmap>,
}

impl DrawerState {
    pub fn variations(&self) -> Vec<(String, f32)> {
        self.axis_values
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect()
    }

    pub fn features(&self) -> Vec<(String, bool)> {
        self.feature_overrides
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect()
    }

    pub fn font(&self) -> Option<PreviewFont> {
        self.styles
            .get(self.selected_style_idx)
            .and_then(PreviewStyleOption::font)
            .or_else(|| {
                PreviewFont::choose(
                    self.local_preview_path.as_ref(),
                    self.online_preview_url.as_ref(),
                )
            })
    }

    /// Path of the previewed font if it is on this computer.
    pub fn local_font_path(&self) -> Option<PathBuf> {
        match self.font()? {
            PreviewFont::Local(path) => Some(path),
            PreviewFont::Online(_) => None,
        }
    }

    pub fn selected_offer(&self) -> Option<&FontSourceOffer> {
        self.offers.get(self.selected_source_idx)
    }

    /// Forgets everything known about the previous font after switching to another one.
    /// Axes come back with the inspection if the new font has any.
    fn reset_for_new_font(&mut self) {
        self.inspection = None;
        self.glyph_specimen_bitmap = None;
        self.feature_overrides.clear();
        self.axes.clear();
        self.axis_values.clear();
    }
}

/// Progress of something that is loaded in the background after the start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LoadStatus {
    #[default]
    NotStarted,
    Loading,
    Done,
}

/// A filename collision waiting for the user to choose Update, Keep both, or Skip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingCollision {
    pub collision: FamilyCollision,
    /// `true` when `incoming_source` lives inside `inbox/` or directly in `library/` and
    /// should be settled after resolution; `false` for external drag-and-drop files.
    pub settle_in_place: bool,
}

/// Reversible action offered in a dismissible toast banner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UndoAction {
    RestoreCollection {
        name: String,
        members: BTreeSet<String>,
    },
}

/// Non-intrusive, dismissible notification bar shown above the grid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastNotice {
    pub message: String,
    pub is_warning: bool,
    pub undo: Option<UndoAction>,
}

impl ToastNotice {
    pub fn info(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            is_warning: false,
            undo: None,
        }
    }

    pub fn warning(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            is_warning: true,
            undo: None,
        }
    }

    pub fn with_undo(mut self, action: UndoAction) -> Self {
        self.undo = Some(action);
        self
    }
}

/// The library as read by a background task. Online and system fonts are loaded separately.
#[derive(Debug, Clone)]
pub struct LibrarySnapshot {
    pub paths: YafaPaths,
    pub state: YafaState,
    pub local_families: Vec<FamilySummary>,
    pub local_preview_files: HashMap<String, PathBuf>,
    pub local_files_by_family: HashMap<String, Vec<IndexedFontFile>>,
    pub license_texts: HashMap<String, String>,
    pub notice: Option<String>,
    /// Set when the library could not be opened normally. Nothing may be saved while it is.
    pub problem: Option<LibraryProblem>,
    /// Age of the newest `yafa.toml` backup, only filled in when there is a `problem`.
    pub backup_age: Option<String>,
    pub issues: Vec<LibraryIssue>,
    /// Filename collisions discovered during reconciliation or drag-and-drop import.
    pub collisions: Vec<FamilyCollision>,
    /// Active entries whose fonts are not in the library folder right now.
    pub missing_active: Vec<String>,
    /// Why some fonts could not be activated or deactivated.
    pub activation_problem: Option<String>,
    /// The last edit made in the app that `state` contains, see [`EditLog::rebase`].
    pub saved_revision: u64,
    /// Snapshots are numbered in the order they were taken.
    pub sequence: u64,
}

/// Pure application state decoupled from windowing so state transitions are unit-testable.
#[derive(Debug, Clone)]
pub struct AppState {
    pub screen: Screen,
    pub paths: Option<YafaPaths>,
    pub yafa_state: YafaState,
    /// Edits of `yafa_state` on their way to `yafa.toml`.
    pub edits: EditLog,
    pub active_view: NavView,
    pub system_origin_filter: SystemOriginFilter,
    /// The user has not picked a view yet, so an empty library may give way to online fonts.
    pub choose_start_view: bool,
    pub favorites_only: bool,
    pub selected_collection: Option<String>,
    pub search_query: String,
    pub search_exact: bool,
    pub selected_tags: BTreeSet<String>,
    pub available_tags: Vec<(String, usize)>,
    pub commercial_safe_only: bool,
    pub sample_preset: SamplePreset,
    pub sample_text: String,
    pub font_size_px: f32,
    pub canvas_theme: CanvasTheme,
    pub sort_order: SortOrder,
    /// Whether the user manually selected a sort order (otherwise local/system default to A–Z
    /// and Browse Online defaults to Popular).
    pub sort_order_custom: bool,
    pub random_seed: u64,
    pub grid_columns: u8,
    pub compact_list: bool,
    pub show_settings: bool,
    pub hovered_card: Option<String>,
    /// Index of the keyboard-focused card in `cached_cards`.
    pub focused_card_idx: Option<usize>,
    /// Ids of the highlighted cards. All of them are in `cached_cards`.
    pub selected_cards: HashSet<String>,
    /// The card a range selected with Shift starts from.
    pub(crate) selection_anchor: Option<String>,
    pub modifiers: keyboard::Modifiers,
    pub active_preview: Option<CardPreviewState>,
    /// Running and failed installs, oldest first.
    pub installs: Vec<InstallJob>,
    pub new_collection_input: String,
    /// Inline confirmation before deleting a collection in the sidebar.
    pub confirm_delete_collection: Option<String>,
    /// Inline collection rename state `(old_name, draft_new_name)`.
    pub renaming_collection: Option<(String, String)>,
    pub status_banner: Option<String>,
    /// Dismissible toast banner shown above the grid (supports optional Undo).
    pub toast: Option<ToastNotice>,
    /// Filename conflicts awaiting user resolution (Update / Keep both / Skip).
    pub pending_collisions: Vec<PendingCollision>,
    /// True while a user drags files over the app window.
    pub drag_hovered: bool,
    /// Dropped files that have not been imported yet. Several files arrive one by one.
    pub dropped_paths: Vec<PathBuf>,
    /// Files whose conflict the user wants to decide later.
    pub snoozed_collisions: HashSet<PathBuf>,
    /// Something that needs a second click before it happens.
    pub confirm: Option<ConfirmAction>,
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
    /// Latest remembered window size and position.
    pub window_geometry: Option<WindowGeometry>,
    /// Root of the library that is being opened instead of the current one.
    pub switching_to: Option<PathBuf>,
    /// The library has not been read yet, so `yafa_state` is a placeholder.
    pub library_loading: bool,
    pub library_problem: Option<LibraryProblem>,
    pub backup_age: Option<String>,
    pub confirm_start_fresh: bool,
    pub library_issues: Vec<LibraryIssue>,
    pub missing_active: Vec<String>,
    pub show_issue_details: bool,
    pub library_sequence: u64,
    pub catalog_status: LoadStatus,
    pub system_fonts_status: LoadStatus,
    pub is_syncing_catalog: bool,
    pub provider_failures: Vec<ProviderFailure>,
    pub local_families: Vec<FamilySummary>,
    pub local_preview_files: HashMap<String, PathBuf>,
    pub local_files_by_family: HashMap<String, Vec<IndexedFontFile>>,
    pub license_texts: HashMap<String, String>,
    pub online_families: Vec<MergedCatalogFamily>,
    pub system_fonts: Vec<SystemFontEntry>,
    pub(crate) system_counts: (usize, usize, usize),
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
    pub render_epoch: u64,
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
            active_view: NavView::MyLibrary,
            system_origin_filter: SystemOriginFilter::All,
            choose_start_view: true,
            favorites_only: false,
            selected_collection: None,
            search_query: String::new(),
            search_exact: false,
            selected_tags: BTreeSet::new(),
            available_tags: Vec::new(),
            commercial_safe_only: true,
            sample_preset: SamplePreset::Names,
            sample_text: String::new(),
            font_size_px: DEFAULT_FONT_SIZE_PX,
            canvas_theme: CanvasTheme::Dark,
            sort_order: SortOrder::Alphabetical,
            sort_order_custom: false,
            random_seed: 0x9E37_79B9_7F4A_7C15,
            grid_columns: 2,
            compact_list: false,
            show_settings: false,
            hovered_card: None,
            focused_card_idx: None,
            selected_cards: HashSet::new(),
            selection_anchor: None,
            modifiers: keyboard::Modifiers::empty(),
            active_preview: None,
            installs: Vec::new(),
            new_collection_input: String::new(),
            confirm_delete_collection: None,
            renaming_collection: None,
            status_banner: None,
            toast: None,
            pending_collisions: Vec::new(),
            drag_hovered: false,
            dropped_paths: Vec::new(),
            snoozed_collisions: HashSet::new(),
            confirm: None,
            compare_items: Vec::new(),
            show_compare: false,
            compare_pairing_mode: false,
            compare_heading_text: "Designing With Expressive Type".to_string(),
            compare_body_text: DEFAULT_PARAGRAPH_TEXT.to_string(),
            preview_cache_stats: None,
            provider_last_synced: HashMap::new(),
            window_geometry: None,
            switching_to: None,
            library_loading: false,
            library_problem: None,
            backup_age: None,
            confirm_start_fresh: false,
            library_issues: Vec::new(),
            missing_active: Vec::new(),
            show_issue_details: false,
            library_sequence: 0,
            catalog_status: LoadStatus::NotStarted,
            system_fonts_status: LoadStatus::NotStarted,
            is_syncing_catalog: false,
            provider_failures: Vec::new(),
            local_families: Vec::new(),
            local_preview_files: HashMap::new(),
            local_files_by_family: HashMap::new(),
            license_texts: HashMap::new(),
            online_families: Vec::new(),
            system_fonts: Vec::new(),
            system_counts: (0, 0, 0),
            card_pool: CardPool::default(),
            cached_cards: Vec::new(),
            scroll_offset_y: 0.0,
            viewport_height: 760.0,
            overscan_rows: 3,
            specimens: HashMap::new(),
            specimen_lru_tick: 0,
            in_flight_renders: HashMap::new(),
            failed_previews: HashSet::new(),
            render_epoch: 1,
            drawer: None,
        }
    }

    pub fn workspace(paths: YafaPaths) -> Self {
        let mut s = Self::onboarding(paths.root.to_string_lossy().into_owned());
        s.screen = Screen::Workspace;
        s.paths = Some(paths);
        s
    }

    /// Effective number of grid columns (`1` when Compact List mode is active).
    pub fn effective_columns(&self) -> usize {
        if self.compact_list {
            1
        } else {
            self.grid_columns.clamp(1, 3) as usize
        }
    }

    /// Effective specimen font size used for rendering cards (capped in Compact List mode
    /// so single-line rows stay dense and crisp).
    pub fn effective_render_font_size(&self) -> f32 {
        if self.compact_list {
            (self.font_size_px * 0.65).clamp(16.0, 34.0)
        } else {
            self.font_size_px
        }
    }

    /// Dynamically computes card height based on the active preview font size so
    /// small sizes pack more fonts on screen and large sizes give spacious showcases.
    pub fn card_height(&self) -> f32 {
        if self.compact_list {
            (self.effective_render_font_size() * 1.55).clamp(46.0, 64.0)
        } else {
            self.preview_area_height()
                + CARD_HEADER_HEIGHT
                + CARD_FOOTER_HEIGHT
                + 2.0 * (CARD_PADDING + CARD_SPACING)
        }
    }

    pub fn preview_area_height(&self) -> f32 {
        if self.compact_list {
            (self.card_height() - 12.0).max(28.0)
        } else {
            (self.font_size_px * 1.45).clamp(40.0, 210.0)
        }
    }

    pub fn max_render_width_px(&self) -> u32 {
        if self.compact_list {
            920
        } else {
            match self.grid_columns {
                1 => 1400,
                2 => 900,
                _ => 640,
            }
        }
    }

    /// Resolves the preview text displayed on a specific font card.
    pub fn display_text_for_card(&self, card_name: &str) -> String {
        match self.sample_preset {
            SamplePreset::Names => card_name.to_string(),
            SamplePreset::Headline => DEFAULT_HEADLINE_TEXT.to_string(),
            SamplePreset::Pangram => DEFAULT_PANGRAM_TEXT.to_string(),
            SamplePreset::Custom => {
                if self.sample_text.trim().is_empty() {
                    card_name.to_string()
                } else {
                    self.sample_text.clone()
                }
            }
        }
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

    pub fn install_job(&self, slug: &str) -> Option<&InstallJob> {
        self.installs.iter().find(|job| job.slug == slug)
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

    fn is_pending(&self, status: LoadStatus) -> bool {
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
        self.online_families
            .iter()
            .filter(|f| {
                f.primary_source.provider.as_str() == provider_id
                    || f.alternative_sources
                        .iter()
                        .any(|s| s.provider.as_str() == provider_id)
            })
            .count()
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
        let disabled = &self.yafa_state.preferences.disabled_providers;
        self.online_families
            .iter()
            .filter(|fam| {
                std::iter::once(&fam.primary_source)
                    .chain(fam.alternative_sources.iter())
                    .any(|o| !disabled.contains(o.provider.as_str()))
            })
            .count()
    }

    /// Count of local families currently active in the OS.
    pub fn active_local_count(&self) -> usize {
        self.local_families
            .iter()
            .filter(|f| self.yafa_state.active.contains_key(&f.slug))
            .count()
    }

    /// Returns `(total_members, installed_local_count, active_local_count)` for a collection.
    pub fn collection_local_stats(&self, collection: &str) -> (usize, usize, usize) {
        let Some(members) = self.yafa_state.collections.get(collection) else {
            return (0, 0, 0);
        };
        let local_slugs: HashSet<&str> = self
            .local_families
            .iter()
            .map(|f| f.slug.as_str())
            .collect();
        let mut local = 0;
        let mut active = 0;
        for slug in members {
            if local_slugs.contains(slug.as_str()) {
                local += 1;
                if self.yafa_state.active.contains_key(slug) {
                    active += 1;
                }
            }
        }
        (members.len(), local, active)
    }

    /// Whether a blocking overlay modal is open (used to guard keyboard grid navigation).
    pub fn has_modal_open(&self) -> bool {
        self.show_settings
            || self.show_compare
            || self.drawer.is_some()
            || self.confirm.is_some()
            || !self.pending_collisions.is_empty()
    }

    pub fn is_in_compare(&self, slug: &str) -> bool {
        self.compare_items.iter().any(|item| item.slug == slug)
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
            || !self.selected_tags.is_empty()
            || (self.active_view == NavView::System
                && !self.favorites_only
                && self.selected_collection.is_none()
                && self.system_origin_filter != SystemOriginFilter::All)
    }

    /// Computes the virtualized row range `[start_row..end_row)` for the current layout.
    pub fn visible_row_range(&self, total_cards: usize) -> Range<usize> {
        if total_cards == 0 {
            return 0..0;
        }
        let cols = self.effective_columns();
        let total_rows = total_cards.div_ceil(cols);
        let h = self.card_height().max(1.0);
        let first_visible = (self.scroll_offset_y.max(0.0) / h).floor() as usize;
        let visible_rows = (self.viewport_height.max(h) / h).ceil() as usize;

        let start = first_visible
            .saturating_sub(self.overscan_rows)
            .min(total_rows);
        let end = (first_visible + visible_rows + self.overscan_rows).min(total_rows);
        start..end
    }

    /// Schedules off-thread specimen renders for visible cards whose cached epoch is stale.
    pub fn schedule_visible_renders(&mut self) -> Vec<AppEffect> {
        if self.screen != Screen::Workspace {
            return Vec::new();
        }
        let cols = self.effective_columns();
        let total = self.cached_cards.len();
        let row_range = self.visible_row_range(total);
        let start_idx = (row_range.start * cols).min(total);
        let end_idx = (row_range.end * cols).min(total);

        let (fg, bg) = self.canvas_theme.card_colors();
        let max_width = self.max_render_width_px();
        let render_size_px = self.effective_render_font_size();
        let epoch = self.render_epoch;

        let mut effects = Vec::new();
        for card in &self.cached_cards[start_idx..end_idx] {
            let Some(font) = card.font() else {
                continue;
            };
            if self.failed_previews.contains(&font) {
                continue;
            }
            if let Some(existing) = self.specimens.get_mut(&card.id)
                && existing.epoch == epoch
            {
                self.specimen_lru_tick = self.specimen_lru_tick.wrapping_add(1);
                existing.last_used = self.specimen_lru_tick;
                continue;
            }
            if self.in_flight_renders.get(&card.id) == Some(&epoch) {
                continue;
            }
            self.in_flight_renders.insert(card.id.clone(), epoch);
            effects.push(AppEffect::RenderCardSpecimen {
                card_id: card.id.clone(),
                epoch,
                slug: card.slug.clone(),
                font,
                text: self.display_text_for_card(&card.name),
                font_size_px: render_size_px,
                max_width_px: max_width,
                foreground: fg,
                background: bg,
            });
        }
        effects
    }

    /// Evicts oldest card specimens beyond [`MAX_CACHED_CARD_SPECIMENS`], returning evicted IDs
    /// so the GUI shell can also release stale GPU image handles.
    pub fn prune_old_specimens(&mut self) -> Vec<String> {
        if self.specimens.len() <= MAX_CACHED_CARD_SPECIMENS {
            return Vec::new();
        }
        let over = self.specimens.len() - MAX_CACHED_CARD_SPECIMENS;
        let mut by_age: Vec<(String, u64)> = self
            .specimens
            .iter()
            .map(|(k, v)| (k.clone(), v.last_used))
            .collect();
        by_age.sort_by_key(|(_, tick)| *tick);

        let mut evicted = Vec::with_capacity(over);
        for (id, _) in by_age.into_iter().take(over) {
            self.specimens.remove(&id);
            evicted.push(id);
        }
        evicted
    }

    fn build_style_options(&self, card: &FontCardItem) -> Vec<PreviewStyleOption> {
        if card.source_view == NavView::System {
            let mut sys_entries: Vec<&SystemFontEntry> = self
                .system_fonts
                .iter()
                .filter(|e| slugify_family(&e.family_name) == card.slug)
                .collect();
            sys_entries.sort_by(|a, b| {
                a.weight
                    .cmp(&b.weight)
                    .then_with(|| a.style.cmp(&b.style))
                    .then_with(|| a.subfamily_name.cmp(&b.subfamily_name))
            });
            if !sys_entries.is_empty() {
                return sys_entries
                    .into_iter()
                    .map(|e| PreviewStyleOption {
                        label: style_label(&e.subfamily_name, e.is_variable),
                        weight: e.weight,
                        is_italic: e.style == yafa_core::FontStyle::Italic,
                        is_variable: e.is_variable,
                        local_path: Some(e.path.clone()),
                        online_preview_url: None,
                    })
                    .collect();
            }
        }

        if let Some(files) = self.local_files_by_family.get(&card.slug)
            && !files.is_empty()
            && let Some(paths) = &self.paths
        {
            return local_style_options(files, paths);
        }

        if let Some(offer) = &card.primary_offer {
            let styles = online_style_options(offer);
            if !styles.is_empty() {
                return styles;
            }
        }
        if card.font().is_none() {
            return Vec::new();
        }

        vec![PreviewStyleOption {
            label: if card.is_variable {
                "Variable".to_string()
            } else {
                "Regular".to_string()
            },
            weight: 400,
            is_italic: false,
            is_variable: card.is_variable,
            local_path: card.local_preview_path.clone(),
            online_preview_url: card.online_preview_url.clone(),
        }]
    }

    fn bump_render_epoch(&mut self) {
        self.render_epoch = self.render_epoch.wrapping_add(1);
        self.in_flight_renders.clear();
        // Intentionally retain `self.specimens` (stale-while-revalidate) to avoid blank flashes.
    }

    fn active_preview_render_effect(&self) -> Option<AppEffect> {
        let preview = self.active_preview.as_ref()?;
        let font = preview
            .font()
            .filter(|font| !self.failed_previews.contains(font))?;
        let (fg, bg) = self.canvas_theme.card_colors();
        Some(AppEffect::RenderCardPreviewSpecimen {
            card_id: preview.card_id.clone(),
            font,
            text: preview.text.clone(),
            placeholder: preview.font_name.clone(),
            font_size_px: self.effective_render_font_size(),
            max_width_px: MAX_EDITED_WIDTH_PX,
            variations: preview.variations(),
            foreground: fg,
            background: bg,
        })
    }

    fn drawer_render_effect(&self) -> Option<AppEffect> {
        let drawer = self.drawer.as_ref()?;
        let font = drawer
            .font()
            .filter(|font| !self.failed_previews.contains(font))?;
        let (fg, bg) = self.canvas_theme.colors();
        let text = if drawer.modal_text.trim().is_empty() {
            drawer.name.clone()
        } else {
            drawer.modal_text.clone()
        };
        Some(AppEffect::RenderDrawerSpecimen {
            slug: drawer.slug.clone(),
            font,
            text,
            font_size_px: drawer.modal_size_px.clamp(12.0, 120.0),
            letter_spacing_em: drawer.letter_spacing_em,
            line_height: drawer.line_height,
            wrap_width_px: drawer.paragraph_mode.then_some(760),
            variations: drawer.variations(),
            features: drawer.features(),
            foreground: fg,
            background: bg,
        })
    }

    fn drawer_coverage_effect(&self) -> Option<AppEffect> {
        let drawer = self.drawer.as_ref()?;
        if drawer.coverage_input.trim().is_empty() {
            return None;
        }
        let font = drawer
            .font()
            .filter(|font| !self.failed_previews.contains(font))?;
        Some(AppEffect::CheckTextCoverage {
            font,
            text: drawer.coverage_input.clone(),
        })
    }

    fn compare_render_effects(&self) -> Vec<AppEffect> {
        if !self.show_compare || self.compare_items.is_empty() {
            return Vec::new();
        }
        (0..self.compare_items.len())
            .filter_map(|idx| self.compare_render_effect(idx))
            .collect()
    }

    fn compare_render_effect(&self, idx: usize) -> Option<AppEffect> {
        if !self.show_compare {
            return None;
        }
        let (fg, bg) = self.canvas_theme.colors();
        let count = self.compare_items.len();
        self.compare_items
            .get(idx)
            .filter(|item| !self.failed_previews.contains(&item.font))
            .map(|item| {
                let (text, font_size_px, wrap_width_px, max_width_px) = if self.compare_pairing_mode
                {
                    if idx == 0 {
                        let txt = if self.compare_heading_text.trim().is_empty() {
                            item.name.clone()
                        } else {
                            self.compare_heading_text.clone()
                        };
                        (txt, item.size_px.clamp(14.0, 96.0), Some(820), 840)
                    } else {
                        let txt = if self.compare_body_text.trim().is_empty() {
                            DEFAULT_PARAGRAPH_TEXT.to_string()
                        } else {
                            self.compare_body_text.clone()
                        };
                        (txt, item.size_px.clamp(12.0, 48.0), Some(820), 840)
                    }
                } else {
                    let col_w = match count {
                        1 => 820,
                        2 => 410,
                        _ => 270,
                    };
                    let txt = if self.compare_heading_text.trim().is_empty() {
                        item.name.clone()
                    } else {
                        self.compare_heading_text.clone()
                    };
                    (txt, item.size_px.clamp(14.0, 96.0), Some(col_w), col_w + 20)
                };
                AppEffect::RenderCompareSpecimen {
                    card_id: item.card_id.clone(),
                    font: item.font.clone(),
                    text,
                    font_size_px,
                    letter_spacing_em: item.letter_spacing_em,
                    line_height: item.line_height,
                    wrap_width_px,
                    max_width_px,
                    foreground: fg,
                    background: bg,
                }
            })
    }

    /// Rebuilds the cards after something they show has changed.
    pub(crate) fn update_cards(&mut self, effects: &mut Vec<AppEffect>) {
        self.rebuild_filtered_cards();
        effects.extend(self.schedule_visible_renders());
    }

    /// Shows a message in the sidebar and as a toast.
    pub(crate) fn notify(&mut self, toast: ToastNotice) {
        self.status_banner = Some(toast.message.clone());
        self.toast = Some(toast);
    }

    /// Whether `snapshot` is of the library that is open or being opened.
    fn is_current_library(&self, snapshot: &LibrarySnapshot) -> bool {
        self.switching_to
            .as_ref()
            .or(self.paths.as_ref().map(|paths| &paths.root))
            .is_none_or(|root| *root == snapshot.paths.root)
    }

    /// Lets go of everything that belongs to the current library before another one is opened.
    fn leave_library(&mut self) {
        self.yafa_state = YafaState::default();
        self.edits.discard(&self.yafa_state);
        self.drawer = None;
        self.active_preview = None;
        self.compare_items.clear();
        self.show_compare = false;
        self.confirm = None;
        self.toast = None;
        self.selected_collection = None;
        self.renaming_collection = None;
        self.confirm_delete_collection = None;
        self.favorites_only = false;
        self.clear_selection();
        self.pending_collisions.clear();
        self.snoozed_collisions.clear();
        self.library_problem = None;
        self.library_issues.clear();
        self.missing_active.clear();
        self.local_families.clear();
        self.local_preview_files.clear();
        self.local_files_by_family.clear();
        self.license_texts.clear();
        self.library_loading = true;
        self.refresh_local_statuses();
        self.rebuild_filtered_cards();
    }

    fn drawer_glyph_render_effect(&self) -> Option<AppEffect> {
        let drawer = self.drawer.as_ref()?;
        let inspection = drawer.inspection.as_ref()?;
        let group = inspection.charset_groups.get(drawer.selected_charset_idx)?;
        let font = drawer
            .font()
            .filter(|font| !self.failed_previews.contains(font))?;
        let (fg, bg) = self.canvas_theme.colors();
        Some(AppEffect::RenderGlyphSpecimen {
            slug: drawer.slug.clone(),
            font,
            text: group.sample.clone(),
            font_size_px: 28.0,
            variations: drawer.variations(),
            features: drawer.features(),
            foreground: fg,
            background: bg,
        })
    }

    fn drawer_inspect_effect(&self) -> Option<AppEffect> {
        let drawer = self.drawer.as_ref()?;
        let font = drawer
            .font()
            .filter(|font| !self.failed_previews.contains(font))?;
        Some(AppEffect::InspectFont {
            slug: drawer.slug.clone(),
            font,
        })
    }

    /// Lists the install and starts it, unless it is running already.
    pub(crate) fn start_install(
        &mut self,
        slug: String,
        name: String,
        offer: FontSourceOffer,
    ) -> Option<AppEffect> {
        if self.install_job(&slug).is_some_and(InstallJob::is_running) {
            return None;
        }
        self.installs.retain(|job| job.slug != slug);
        self.installs.push(InstallJob {
            slug: slug.clone(),
            name: name.clone(),
            offer: offer.clone(),
            status: InstallStatus::Waiting,
        });
        Some(AppEffect::InstallOffer {
            slug,
            name,
            offer,
            activate_on_install: self.yafa_state.preferences.activate_on_install,
        })
    }

    /// Takes over a newly read library, keeping edits it doesn't contain yet.
    fn show_library(&mut self, snap: LibrarySnapshot, effects: &mut Vec<AppEffect>) {
        self.library_problem = snap.problem;
        self.backup_age = snap.backup_age;
        self.confirm_start_fresh = false;
        self.library_issues = snap.issues;
        for collision in snap.collisions {
            if self.snoozed_collisions.contains(&collision.incoming_source) {
                continue;
            }
            let already = self.pending_collisions.iter().any(|existing| {
                existing.collision.incoming_source == collision.incoming_source
                    && existing.collision.target_path == collision.target_path
            });
            if !already {
                let settle_in_place =
                    is_managed_drop_source(&collision.incoming_source, &snap.paths);
                self.pending_collisions.push(PendingCollision {
                    collision,
                    settle_in_place,
                });
            }
        }
        self.missing_active = snap.missing_active;
        self.switching_to = None;
        self.paths = Some(snap.paths);
        self.yafa_state = self
            .edits
            .rebase(snap.state, snap.saved_revision, &self.yafa_state);
        self.commercial_safe_only = self.yafa_state.preferences.commercial_safe_only;
        let mut needs_render = self.local_files_by_family != snap.local_files_by_family;
        if let Some(sample) = &self.yafa_state.preferences.sample_text {
            needs_render |= self.sample_text != *sample;
            self.sample_text = sample.clone();
            self.sample_preset = SamplePreset::Custom;
        }
        self.local_families = snap.local_families;
        self.local_preview_files = snap.local_preview_files;
        self.local_files_by_family = snap.local_files_by_family;
        self.license_texts = snap.license_texts;
        self.refresh_local_statuses();
        self.refresh_drawer_files(effects);
        if let Some(notice) = snap.notice {
            self.notify(ToastNotice::info(notice));
        }

        // With the library on screen, the rest can follow.
        if self.catalog_status == LoadStatus::NotStarted {
            self.catalog_status = LoadStatus::Loading;
            effects.push(AppEffect::LoadCatalog);
        }
        if self.system_fonts_status == LoadStatus::NotStarted {
            self.system_fonts_status = LoadStatus::Loading;
            effects.push(AppEffect::ScanSystemFonts);
        }
        self.pick_start_view();
        if needs_render {
            self.bump_render_epoch();
        }
        self.update_cards(effects);
    }

    /// Refreshes the overview of a font whose files were just installed or changed.
    fn refresh_drawer_files(&mut self, effects: &mut Vec<AppEffect>) {
        let Some(drawer) = &mut self.drawer else {
            return;
        };
        let Some(files) = self
            .local_files_by_family
            .get(&drawer.slug)
            .filter(|files| !files.is_empty())
        else {
            return;
        };
        drawer.is_installed = true;
        drawer.files = files.clone();
        drawer.license_text = self.license_texts.get(&drawer.slug).cloned();
        drawer.local_preview_path = self.local_preview_files.get(&drawer.slug).cloned();
        let Some(paths) = &self.paths else {
            return;
        };
        let previous = drawer.font();
        drawer.styles = local_style_options(files, paths);
        drawer.selected_style_idx = drawer
            .selected_style_idx
            .min(drawer.styles.len().saturating_sub(1));
        // The preview now comes from the installed file instead of the online one.
        if drawer.font() != previous {
            drawer.selected_style_idx = default_style_index(&drawer.styles);
            drawer.reset_for_new_font();
            effects.extend(self.drawer_render_effect());
            effects.extend(self.drawer_inspect_effect());
        }
    }

    /// Someone with an empty library starts with the online fonts, once there are any.
    fn pick_start_view(&mut self) {
        if !self.choose_start_view || self.library_loading {
            return;
        }
        if !self.local_families.is_empty() {
            self.choose_start_view = false;
        } else if !self.online_families.is_empty() {
            self.choose_start_view = false;
            self.active_view = NavView::BrowseOnline;
            if !self.sort_order_custom {
                self.sort_order = default_sort_for_view(NavView::BrowseOnline);
            }
        }
    }

    fn show_catalog(&mut self, families: Vec<MergedCatalogFamily>) {
        self.catalog_status = LoadStatus::Done;
        self.online_families = families;
        self.refresh_local_statuses();
        self.pick_start_view();
        self.rebuild_filtered_cards();
    }

    /// Font lists are renewed once per start if they are missing or older than a week.
    fn sync_outdated_catalogs(&mut self) -> Option<AppEffect> {
        if self.is_syncing_catalog {
            return None;
        }
        self.is_syncing_catalog = true;
        Some(AppEffect::SyncCatalog(SyncScope::Outdated))
    }

    pub(crate) fn refresh_local_statuses(&mut self) {
        let local_slugs: HashSet<&str> = self
            .local_families
            .iter()
            .map(|f| f.slug.as_str())
            .collect();
        for online in &mut self.online_families {
            online.local_status = if self.yafa_state.active.contains_key(&online.slug) {
                LocalStatus::Active
            } else if local_slugs.contains(online.slug.as_str()) {
                LocalStatus::InLibrary
            } else {
                LocalStatus::NotInstalled
            };
        }
    }
}

/// Messages processed by the pure `apply_message` reducer.
#[derive(Debug, Clone)]
pub enum Message {
    // Onboarding
    OnboardingPathChanged(String),
    PickFolderPressed,
    FolderPicked(Option<PathBuf>),
    ConfirmOnboarding,

    // Navigation & filters
    SelectView(NavView),
    SetSystemOriginFilter(SystemOriginFilter),
    ToggleFavoritesOnly,
    SelectCollection(Option<String>),
    NewCollectionInputChanged(String),
    CreateCollection,
    AskDeleteCollection(Option<String>),
    DeleteCollection(String),
    StartRenameCollection(String),
    RenameCollectionInputChanged(String),
    ConfirmRenameCollection,
    CancelRenameCollection,
    SetCollectionActive {
        collection: String,
        active: bool,
    },
    SearchChanged(String),
    ClearSearch,
    ToggleSearchExact,
    ToggleTag(String),
    ToggleCommercialSafe,
    SelectSamplePreset(SamplePreset),
    SampleTextChanged(String),
    ClearSampleText,
    FontSizeChanged(f32),
    ToggleCanvasTheme,
    SetSortOrder(SortOrder),
    SetGridColumns(u8),
    SetCompactList(bool),
    ResetFilters,
    ScrollToTop,
    ToggleSettings,
    ToggleActivateOnInstall,
    SetFormatPreference(FormatPreference),
    ToggleNerdFontExtra(NerdFontVariant),
    ToggleProvider(String),
    CardHoverEnter(String),
    CardHoverExit(String),
    EscapePressed,
    FocusSearchShortcut,
    FocusMove {
        dx: i32,
        dy: i32,
    },
    FocusOpenSelected,
    FocusToggleActive,
    DismissToast,
    ToastExpired(ToastNotice),
    TriggerUndo,

    // Selecting several fonts and doing something with all of them
    CardPressed(String),
    CardDoubleClicked(String),
    SelectAllCards,
    ClearSelection,
    ModifiersChanged(keyboard::Modifiers),
    Batch(BatchAction),
    DeletePressed,

    // Uninstall, drag-and-drop, live inbox watcher & collision resolution
    AskUninstallFamily {
        slug: String,
        name: String,
    },
    CancelConfirm,
    AcceptConfirm,
    FamiliesUninstalled(Result<(UninstallReport, Box<LibrarySnapshot>), String>),
    DragFileHovered(bool),
    FileDropped(PathBuf),
    /// All files dropped together have arrived.
    ImportDropped,
    LibraryFilesChanged,
    ResolveCollision {
        policy: CollisionPolicy,
        apply_to_all: bool,
    },
    DismissCollisions,
    WindowResized {
        width: u32,
        height: u32,
    },
    WindowMoved {
        x: i32,
        y: i32,
    },

    // Inline Fontshare-style card live preview
    ActivateCardPreview(String),
    CloseCardPreview,
    CardPreviewTextChanged(String),
    CardPreviewWeightChanged(f32),
    CardPreviewSelectStyle(usize),
    CardPreviewApplyToAll,
    CardPreviewReset,
    CardPreviewRendered {
        card_id: String,
        font: PreviewFont,
        rendered: RenderedText,
    },

    // Virtualization & render callbacks
    ViewportScrolled {
        offset_y: f32,
        viewport_height: f32,
    },
    SpecimenRendered {
        card_id: String,
        epoch: u64,
        bitmap: SpecimenBitmap,
    },
    SpecimenRenderFailed {
        card_id: String,
        epoch: u64,
        font: PreviewFont,
    },
    /// The render was no longer needed by the time its turn came.
    SpecimenRenderSkipped {
        card_id: String,
        epoch: u64,
    },
    PreviewFailed(PreviewFont),
    DrawerSpecimenRendered {
        font: PreviewFont,
        bitmap: SpecimenBitmap,
    },
    GlyphSpecimenRendered {
        font: PreviewFont,
        bitmap: SpecimenBitmap,
    },
    FontInspected {
        font: PreviewFont,
        inspection: FontInspection,
    },

    // Actions & async results
    ToggleFavorite(String),
    InstallOnlineFamily(String),
    InstallProgress {
        slug: String,
        progress: DownloadProgress,
    },
    InstallSaving(String),
    InstallFinished {
        slug: String,
        end: InstallEnd,
    },
    CancelInstall(String),
    CancelAllInstalls,
    RetryInstall(String),
    DismissInstall(String),
    ToggleFamilyActive(String),
    ToggleFileActive {
        slug: String,
        filename: String,
    },
    RefreshCatalogPressed,
    CatalogSynced(Result<CatalogSyncResult, String>),
    RetryFailedProviders,
    DismissProviderFailures,
    /// The library as it was indexed last time, shown while the folder is being checked.
    LibraryIndexRead(Box<LibrarySnapshot>),
    LibraryReloaded(Box<LibrarySnapshot>),
    CatalogLoaded(Result<Vec<MergedCatalogFamily>, String>),
    SystemFontsScanned(Vec<SystemFontEntry>),
    /// All edits up to `revision` are in `yafa.toml`.
    StateSaved {
        revision: u64,
        /// Why the OS fonts could not be updated, if so.
        problem: Option<String>,
    },
    SyncFailed(String),

    // Library problems & import notes
    CheckLibraryAgain,
    RestoreStateBackup,
    AskStartFresh(bool),
    StartFresh,
    AcceptEmptyLibrary,
    ToggleIssueDetails,
    DismissIssues,
    ForgetMissingFonts,

    // Floating Font Overview modal
    OpenDrawer(String),
    CloseDrawer,
    ModalTextChanged(String),
    ModalFontSizeChanged(f32),
    SetModalParagraphMode(bool),
    ModalLetterSpacingChanged(f32),
    ModalLineHeightChanged(f32),
    ModalCoverageInputChanged(String),
    TextCoverageChecked {
        font: PreviewFont,
        text: String,
        coverage: TextCoverage,
    },
    SelectModalStyle(usize),
    ToggleOpenTypeFeature(String),
    SelectCharsetGroup(usize),
    AxisChanged {
        tag: String,
        value: f32,
    },
    ResetAxes,
    ToggleCollectionMembership {
        collection: String,
        slug: String,
    },
    CustomTagInputChanged(String),
    AddCustomTag,
    RemoveCustomTag {
        slug: String,
        tag: String,
    },
    SelectSourceOffer(usize),
    RevealInFolder(String),
    RevealPath(PathBuf),
    OpenExternalUrl(String),

    // Phase 5: Side-by-side comparison / pairing, collection export & settings diagnostics
    ToggleCompareFont(String),
    OpenCompareModal,
    CloseCompareModal,
    ClearCompareFonts,
    SetComparePairingMode(bool),
    SwapCompareOrder,
    CompareHeadingTextChanged(String),
    CompareBodyTextChanged(String),
    CompareItemSizeChanged {
        card_id: String,
        size_px: f32,
    },
    CompareItemLineHeightChanged {
        card_id: String,
        line_height: f32,
    },
    CompareSpecimenRendered {
        card_id: String,
        font: PreviewFont,
        bitmap: SpecimenBitmap,
    },
    ExportCollection(String),
    FamiliesExported {
        title: String,
        path: PathBuf,
        result: Result<ExportReport, String>,
    },
    ToggleConvertWoff2,
    ToggleEditPreviews,
    SetPreviewAlignment(PreviewAlignment),
    SetPreviewCacheCapMb(u64),
    ClearPreviewCache,
    PreviewCacheCleared(Result<CacheStats, String>),
    DiagnosticsLoaded {
        cache_stats: CacheStats,
        provider_sync_times: HashMap<String, i64>,
    },
    PickNewLibraryFolder,
    NewLibraryFolderPicked(Option<PathBuf>),
    Noop,
}

impl Message {
    /// Messages whose only purpose is a change to `yafa.toml`, the library or OS fonts.
    fn changes_library(&self) -> bool {
        matches!(
            self,
            Self::CreateCollection
                | Self::DeleteCollection(_)
                | Self::ConfirmRenameCollection
                | Self::SetCollectionActive { .. }
                | Self::ToggleCollectionMembership { .. }
                | Self::ToggleFavorite(_)
                | Self::InstallOnlineFamily(_)
                | Self::RetryInstall(_)
                | Self::ToggleFamilyActive(_)
                | Self::ToggleFileActive { .. }
                | Self::FocusToggleActive
                | Self::DeletePressed
                | Self::AddCustomTag
                | Self::RemoveCustomTag { .. }
                | Self::ToggleActivateOnInstall
                | Self::SetFormatPreference(_)
                | Self::ToggleNerdFontExtra(_)
                | Self::ToggleProvider(_)
                | Self::ToggleConvertWoff2
                | Self::ToggleEditPreviews
                | Self::SetPreviewAlignment(_)
                | Self::SetPreviewCacheCapMb(_)
                | Self::ForgetMissingFonts
                | Self::AcceptConfirm
                | Self::FileDropped(_)
                | Self::ResolveCollision { .. }
                | Self::TriggerUndo
        ) || matches!(self, Self::Batch(action) if action.changes_library())
    }
}

/// Side effects emitted by [`apply_message`] and executed by the `iced` runtime shell.
#[derive(Debug, Clone, PartialEq)]
pub enum AppEffect {
    PickFolderDialog,
    BootstrapLibrary(PathBuf),
    ReloadLibrary,
    RecoverLibrary(Recovery),
    /// Read the online fonts known from last time.
    LoadCatalog,
    ScanSystemFonts,
    SyncCatalog(SyncScope),
    InstallOffer {
        slug: String,
        name: String,
        offer: FontSourceOffer,
        activate_on_install: bool,
    },
    CancelInstall(String),
    /// Save the unsaved [`AppState::edits`] and update the active OS fonts.
    SaveAndSyncActive,
    /// Save the unsaved [`AppState::edits`].
    SaveStateOnly,
    RenderCardSpecimen {
        card_id: String,
        epoch: u64,
        slug: String,
        font: PreviewFont,
        text: String,
        font_size_px: f32,
        max_width_px: u32,
        foreground: [u8; 4],
        background: [u8; 4],
    },
    RenderCardPreviewSpecimen {
        card_id: String,
        font: PreviewFont,
        text: String,
        /// Rendered instead of an empty text.
        placeholder: String,
        font_size_px: f32,
        max_width_px: u32,
        variations: Vec<(String, f32)>,
        foreground: [u8; 4],
        background: [u8; 4],
    },
    RenderDrawerSpecimen {
        slug: String,
        font: PreviewFont,
        text: String,
        font_size_px: f32,
        letter_spacing_em: f32,
        line_height: f32,
        wrap_width_px: Option<u32>,
        variations: Vec<(String, f32)>,
        features: Vec<(String, bool)>,
        foreground: [u8; 4],
        background: [u8; 4],
    },
    CheckTextCoverage {
        font: PreviewFont,
        text: String,
    },
    RenderCompareSpecimen {
        card_id: String,
        font: PreviewFont,
        text: String,
        font_size_px: f32,
        letter_spacing_em: f32,
        line_height: f32,
        wrap_width_px: Option<u32>,
        max_width_px: u32,
        foreground: [u8; 4],
        background: [u8; 4],
    },
    RenderGlyphSpecimen {
        slug: String,
        font: PreviewFont,
        text: String,
        font_size_px: f32,
        variations: Vec<(String, f32)>,
        features: Vec<(String, bool)>,
        foreground: [u8; 4],
        background: [u8; 4],
    },
    InspectFont {
        slug: String,
        font: PreviewFont,
    },
    RevealFolder(PathBuf),
    OpenExternalUrl(String),
    ExportFamiliesDialog {
        title: String,
        families: BTreeSet<String>,
        default_filename: String,
    },
    ClearPreviewCache,
    LoadDiagnostics,
    PickNewLibraryFolderDialog,
    UninstallFamilies(Vec<String>),
    /// Wait a moment for the other files that were dropped together with the first one.
    CollectDroppedFiles,
    ImportDroppedPaths(Vec<PathBuf>),
    ResolveCollisions {
        items: Vec<PendingCollision>,
        policy: CollisionPolicy,
    },
    SaveWindowGeometry(WindowGeometry),
    ScrollToTop,
    ScrollToY(f32),
    FocusSearchInput,
    FocusCardPreviewInput,
    FocusRenameInput,
}

pub fn default_sort_for_view(view: NavView) -> SortOrder {
    match view {
        NavView::BrowseOnline => SortOrder::Popular,
        NavView::MyLibrary | NavView::Active | NavView::System => SortOrder::Alphabetical,
    }
}

/// Pure reducer: mutates `state` and returns side effects to execute asynchronously.
///
/// While the library is loading or needs attention, `yafa_state` does not reflect the file on
/// disk. Nothing may be written then, or the user's favorites and activations would be lost.
pub fn apply_message(state: &mut AppState, message: Message) -> Vec<AppEffect> {
    if let Some(reason) = state.save_block_reason()
        && message.changes_library()
    {
        state.status_banner = Some(reason.to_string());
        return Vec::new();
    }
    let mut effects = reduce(state, message);
    if state.save_block_reason().is_some() {
        effects.retain(|effect| {
            !matches!(
                effect,
                AppEffect::SaveAndSyncActive
                    | AppEffect::SaveStateOnly
                    | AppEffect::InstallOffer { .. }
                    | AppEffect::UninstallFamilies(_)
                    | AppEffect::ImportDroppedPaths(_)
                    | AppEffect::ResolveCollisions { .. }
            )
        });
    }
    if effects.iter().any(|effect| {
        matches!(
            effect,
            AppEffect::SaveAndSyncActive | AppEffect::SaveStateOnly
        )
    }) {
        state.edits.record(&state.yafa_state);
    }
    effects
}

fn reduce(state: &mut AppState, message: Message) -> Vec<AppEffect> {
    let mut effects = Vec::new();

    match message {
        Message::OnboardingPathChanged(path) => {
            if let Screen::Onboarding {
                folder_input,
                error,
            } = &mut state.screen
            {
                *folder_input = path;
                *error = None;
            }
        }
        Message::PickFolderPressed => {
            effects.push(AppEffect::PickFolderDialog);
        }
        Message::FolderPicked(Some(folder)) => {
            if let Screen::Onboarding {
                folder_input,
                error,
            } = &mut state.screen
            {
                *folder_input = folder.to_string_lossy().into_owned();
                *error = None;
            }
        }
        Message::FolderPicked(None) => {}
        Message::ConfirmOnboarding => {
            if let Screen::Onboarding {
                folder_input,
                error,
            } = &mut state.screen
            {
                let trimmed = folder_input.trim();
                if trimmed.is_empty() {
                    *error = Some("Please choose a valid library folder.".to_string());
                } else {
                    let chosen = PathBuf::from(trimmed);
                    state.screen = Screen::Workspace;
                    state.library_loading = true;
                    effects.push(AppEffect::BootstrapLibrary(chosen));
                    effects.push(AppEffect::FocusSearchInput);
                }
            }
        }
        Message::SelectView(view) => {
            state.active_view = view;
            state.choose_start_view = false;
            if !state.sort_order_custom {
                state.sort_order = default_sort_for_view(view);
            }
            state.failed_previews.clear();
            state.favorites_only = false;
            state.selected_collection = None;
            state.renaming_collection = None;
            state.active_preview = None;
            state.clear_selection();
            state.scroll_offset_y = 0.0;
            state.rebuild_filtered_cards();
            effects.push(AppEffect::ScrollToTop);
            effects.extend(state.schedule_visible_renders());
        }
        Message::SetSystemOriginFilter(filter) => {
            state.system_origin_filter = filter;
            state.scroll_offset_y = 0.0;
            state.rebuild_filtered_cards();
            effects.push(AppEffect::ScrollToTop);
            effects.extend(state.schedule_visible_renders());
        }
        Message::ToggleFavoritesOnly => {
            state.favorites_only = !state.favorites_only;
            if state.favorites_only {
                state.selected_collection = None;
            }
            state.clear_selection();
            state.scroll_offset_y = 0.0;
            state.rebuild_filtered_cards();
            effects.push(AppEffect::ScrollToTop);
            effects.extend(state.schedule_visible_renders());
        }
        Message::SelectCollection(col) => {
            state.selected_collection = col;
            state.renaming_collection = None;
            state.confirm_delete_collection = None;
            if state.selected_collection.is_some() {
                state.favorites_only = false;
            }
            state.clear_selection();
            state.scroll_offset_y = 0.0;
            state.rebuild_filtered_cards();
            effects.push(AppEffect::ScrollToTop);
            effects.extend(state.schedule_visible_renders());
        }
        Message::NewCollectionInputChanged(val) => {
            state.new_collection_input = val;
        }
        Message::CreateCollection => {
            let name = state.new_collection_input.trim().to_string();
            if !name.is_empty() {
                let already_exists = state.yafa_state.collections.contains_key(&name);
                state
                    .yafa_state
                    .collections
                    .entry(name.clone())
                    .or_default();
                state.new_collection_input.clear();
                let msg = if already_exists {
                    format!("Collection '{name}' already exists.")
                } else {
                    format!("Created collection '{name}'.")
                };
                state.notify(ToastNotice::info(msg));
                effects.push(AppEffect::SaveStateOnly);
            }
        }
        Message::AskDeleteCollection(target) => {
            state.confirm_delete_collection = target;
        }
        Message::DeleteCollection(name) => {
            if state.confirm_delete_collection.as_deref() == Some(name.as_str()) {
                state.confirm_delete_collection = None;
            }
            if let Some(members) = state.yafa_state.collections.remove(&name) {
                if state.selected_collection.as_deref() == Some(name.as_str()) {
                    state.selected_collection = None;
                }
                if state
                    .renaming_collection
                    .as_ref()
                    .is_some_and(|(old, _)| old == &name)
                {
                    state.renaming_collection = None;
                }
                let msg = format!("Deleted collection '{name}'.");
                state.notify(
                    ToastNotice::info(msg)
                        .with_undo(UndoAction::RestoreCollection { name, members }),
                );
                state.rebuild_filtered_cards();
                effects.push(AppEffect::SaveStateOnly);
                effects.extend(state.schedule_visible_renders());
            }
        }
        Message::StartRenameCollection(name) => {
            if state.yafa_state.collections.contains_key(&name) {
                state.renaming_collection = Some((name.clone(), name));
                effects.push(AppEffect::FocusRenameInput);
            }
        }
        Message::RenameCollectionInputChanged(val) => {
            if let Some((_, draft)) = &mut state.renaming_collection {
                *draft = val;
            }
        }
        Message::CancelRenameCollection => {
            state.renaming_collection = None;
        }
        Message::ConfirmRenameCollection => {
            if let Some((old_name, draft)) = state.renaming_collection.take() {
                let trimmed = draft.trim().to_string();
                if trimmed.is_empty() || trimmed == old_name {
                    return effects;
                }
                if state.yafa_state.rename_collection(&old_name, &trimmed) {
                    if state.selected_collection.as_deref() == Some(old_name.as_str()) {
                        state.selected_collection = Some(trimmed.clone());
                    }
                    let msg = format!("Renamed collection '{old_name}' to '{trimmed}'.");
                    state.notify(ToastNotice::info(msg));
                    effects.push(AppEffect::SaveStateOnly);
                } else {
                    let msg = format!("Collection '{trimmed}' already exists.");
                    state.notify(ToastNotice::warning(msg));
                }
            }
        }
        Message::SetCollectionActive { collection, active } => {
            let local_slugs: HashSet<String> = state
                .local_families
                .iter()
                .map(|f| f.slug.clone())
                .collect();
            let changed = state
                .yafa_state
                .set_collection_active(&collection, &local_slugs, active);
            if changed > 0 {
                state.refresh_local_statuses();
                state.update_cards(&mut effects);
                let verb = if active { "Activated" } else { "Deactivated" };
                let noun = if changed == 1 { "font" } else { "fonts" };
                let msg = format!("{verb} {changed} {noun} in '{collection}'.");
                state.notify(ToastNotice::info(msg));
                effects.push(AppEffect::SaveAndSyncActive);
            }
        }
        Message::SearchChanged(q) => {
            state.search_query = q;
            state.scroll_offset_y = 0.0;
            state.refilter_cards();
            effects.push(AppEffect::ScrollToTop);
            effects.extend(state.schedule_visible_renders());
        }
        Message::ClearSearch => {
            if !state.search_query.is_empty() {
                state.search_query.clear();
                state.scroll_offset_y = 0.0;
                state.refilter_cards();
                effects.push(AppEffect::ScrollToTop);
                effects.extend(state.schedule_visible_renders());
            }
        }
        Message::ToggleSearchExact => {
            state.search_exact = !state.search_exact;
            state.scroll_offset_y = 0.0;
            state.refilter_cards();
            effects.push(AppEffect::ScrollToTop);
            effects.extend(state.schedule_visible_renders());
        }
        Message::ToggleTag(tag) => {
            let norm = normalize_tag(&tag);
            if !norm.is_empty() {
                if !state.selected_tags.remove(&norm) {
                    state.selected_tags.insert(norm);
                }
                state.scroll_offset_y = 0.0;
                state.refilter_cards();
                effects.push(AppEffect::ScrollToTop);
                effects.extend(state.schedule_visible_renders());
            }
        }
        Message::ToggleCommercialSafe => {
            state.commercial_safe_only = !state.commercial_safe_only;
            state.yafa_state.preferences.commercial_safe_only = state.commercial_safe_only;
            state.scroll_offset_y = 0.0;
            state.rebuild_filtered_cards();
            effects.push(AppEffect::SaveStateOnly);
            effects.extend(state.schedule_visible_renders());
        }
        Message::SelectSamplePreset(preset) => {
            state.sample_preset = preset;
            if preset != SamplePreset::Custom {
                state.sample_text.clear();
                state.yafa_state.preferences.sample_text = None;
                effects.push(AppEffect::SaveStateOnly);
            }
            state.bump_render_epoch();
            effects.extend(state.schedule_visible_renders());
        }
        Message::SampleTextChanged(text) => {
            state.sample_preset = if text.trim().is_empty() {
                SamplePreset::Names
            } else {
                SamplePreset::Custom
            };
            state.sample_text = text.clone();
            state.yafa_state.preferences.sample_text = if text.trim().is_empty() {
                None
            } else {
                Some(text)
            };
            state.bump_render_epoch();
            effects.extend(state.schedule_visible_renders());
        }
        Message::ClearSampleText => {
            if !state.sample_text.is_empty() || state.sample_preset == SamplePreset::Custom {
                state.sample_text.clear();
                state.sample_preset = SamplePreset::Names;
                state.yafa_state.preferences.sample_text = None;
                state.bump_render_epoch();
                effects.push(AppEffect::SaveStateOnly);
                effects.extend(state.schedule_visible_renders());
            }
        }
        Message::FontSizeChanged(size) => {
            state.font_size_px = size.clamp(MIN_FONT_SIZE_PX, MAX_FONT_SIZE_PX);
            state.bump_render_epoch();
            effects.extend(state.schedule_visible_renders());
            effects.extend(state.active_preview_render_effect());
            effects.extend(state.drawer_render_effect());
        }
        Message::ToggleCanvasTheme => {
            state.canvas_theme = state.canvas_theme.toggled();
            state.bump_render_epoch();
            effects.extend(state.schedule_visible_renders());
            effects.extend(state.active_preview_render_effect());
            effects.extend(state.drawer_render_effect());
            effects.extend(state.drawer_glyph_render_effect());
            effects.extend(state.compare_render_effects());
        }
        Message::SetSortOrder(order) => {
            let effective = if order == SortOrder::Alphabetical
                && state.sort_order == SortOrder::Alphabetical
            {
                SortOrder::ReverseAlphabetical
            } else {
                order
            };
            if effective == SortOrder::Random {
                state.random_seed = state
                    .random_seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
            }
            state.sort_order = effective;
            state.sort_order_custom = true;
            state.scroll_offset_y = 0.0;
            state.refilter_cards();
            effects.push(AppEffect::ScrollToTop);
            effects.extend(state.schedule_visible_renders());
        }
        Message::SetGridColumns(cols) => {
            state.compact_list = false;
            state.grid_columns = cols.clamp(1, 3);
            state.bump_render_epoch();
            effects.extend(state.schedule_visible_renders());
            effects.extend(state.active_preview_render_effect());
        }
        Message::SetCompactList(enabled) => {
            if state.compact_list != enabled {
                state.compact_list = enabled;
                state.scroll_offset_y = 0.0;
                state.bump_render_epoch();
                effects.push(AppEffect::ScrollToTop);
                effects.extend(state.schedule_visible_renders());
                effects.extend(state.active_preview_render_effect());
            }
        }
        Message::ResetFilters => {
            let sample_was_saved = state.yafa_state.preferences.sample_text.is_some();
            state.search_query.clear();
            state.search_exact = false;
            state.selected_tags.clear();
            state.favorites_only = false;
            state.selected_collection = None;
            state.system_origin_filter = SystemOriginFilter::All;
            state.sample_preset = SamplePreset::Names;
            state.sample_text.clear();
            state.yafa_state.preferences.sample_text = None;
            state.font_size_px = DEFAULT_FONT_SIZE_PX;
            state.sort_order_custom = false;
            state.sort_order = default_sort_for_view(state.active_view);
            state.active_preview = None;
            state.clear_selection();
            state.scroll_offset_y = 0.0;
            state.rebuild_filtered_cards();
            state.bump_render_epoch();
            if sample_was_saved {
                effects.push(AppEffect::SaveStateOnly);
            }
            effects.push(AppEffect::ScrollToTop);
            effects.extend(state.schedule_visible_renders());
        }
        Message::ScrollToTop => {
            state.scroll_offset_y = 0.0;
            effects.push(AppEffect::ScrollToTop);
            effects.extend(state.schedule_visible_renders());
        }
        Message::ToggleSettings => {
            state.show_settings = !state.show_settings;
            if state.show_settings {
                effects.push(AppEffect::LoadDiagnostics);
            }
        }
        Message::ToggleActivateOnInstall => {
            state.yafa_state.preferences.activate_on_install =
                !state.yafa_state.preferences.activate_on_install;
            effects.push(AppEffect::SaveStateOnly);
        }
        Message::SetFormatPreference(pref) => {
            if state.yafa_state.preferences.format_preference != pref {
                state.yafa_state.preferences.format_preference = pref;
                effects.push(AppEffect::SaveStateOnly);
            }
        }
        Message::ToggleNerdFontExtra(variant) => {
            let extras = &mut state.yafa_state.preferences.nerd_font_extras;
            if !extras.remove(&variant) {
                extras.insert(variant);
            }
            effects.push(AppEffect::SaveStateOnly);
        }
        Message::ToggleProvider(provider_id) => {
            let was_disabled = state
                .yafa_state
                .preferences
                .disabled_providers
                .remove(&provider_id);
            if !was_disabled {
                state
                    .yafa_state
                    .preferences
                    .disabled_providers
                    .insert(provider_id.clone());
            }
            state.rebuild_filtered_cards();
            effects.push(AppEffect::SaveStateOnly);
            // If the user just enabled a provider with zero cached entries, trigger a sync so
            // its catalog populates automatically without needing a manual Refresh click.
            if was_disabled
                && state.catalog_status != LoadStatus::Loading
                && state.cached_count_for_provider(&provider_id) == 0
                && !state.is_syncing_catalog
            {
                state.is_syncing_catalog = true;
                state.status_banner = Some("Syncing newly enabled provider…".to_string());
                effects.push(AppEffect::SyncCatalog(SyncScope::Outdated));
            }
            effects.extend(state.schedule_visible_renders());
        }
        Message::CardHoverEnter(id) => {
            state.hovered_card = Some(id);
        }
        Message::CardHoverExit(id) => {
            if state.hovered_card.as_deref() == Some(id.as_str()) {
                state.hovered_card = None;
            }
        }
        Message::EscapePressed => {
            if state.confirm.is_some() {
                state.confirm = None;
            } else if state.renaming_collection.is_some() {
                state.renaming_collection = None;
            } else if state.confirm_delete_collection.is_some() {
                state.confirm_delete_collection = None;
            } else if state.show_settings {
                state.show_settings = false;
            } else if state.show_compare {
                state.show_compare = false;
            } else if state.drawer.is_some() {
                state.drawer = None;
            } else if state.active_preview.is_some() {
                state.active_preview = None;
            } else {
                state.clear_selection();
            }
        }
        Message::FocusSearchShortcut => {
            if state.screen == Screen::Workspace && !state.has_modal_open() {
                effects.push(AppEffect::FocusSearchInput);
            }
        }
        Message::FocusMove { dx, dy } => {
            if state.screen != Screen::Workspace
                || state.has_modal_open()
                || state.active_preview.is_some()
                || state.cached_cards.is_empty()
            {
                return effects;
            }
            let len = state.cached_cards.len();
            let cols = state.effective_columns();
            let card_h = state.card_height().max(1.0);
            let next = match state.focused_card_idx {
                Some(cur) => {
                    let delta = dx + dy * (cols as i32);
                    (cur as i32 + delta).clamp(0, len as i32 - 1) as usize
                }
                None => {
                    let first_row = (state.scroll_offset_y.max(0.0) / card_h).floor() as usize;
                    (first_row * cols).min(len - 1)
                }
            };
            state.focus_card(next);
            let row_top = (next / cols) as f32 * card_h;
            let row_bottom = row_top + card_h;
            if row_top < state.scroll_offset_y {
                state.scroll_offset_y = row_top;
                effects.push(AppEffect::ScrollToY(row_top));
                effects.extend(state.schedule_visible_renders());
            } else if row_bottom > state.scroll_offset_y + state.viewport_height {
                let target_y = (row_bottom - state.viewport_height).max(0.0);
                state.scroll_offset_y = target_y;
                effects.push(AppEffect::ScrollToY(target_y));
                effects.extend(state.schedule_visible_renders());
            }
        }
        Message::FocusOpenSelected => {
            if state.screen == Screen::Workspace
                && !state.has_modal_open()
                && state.active_preview.is_none()
                && let Some(card_id) = state
                    .focused_card_idx
                    .and_then(|idx| state.cached_cards.get(idx))
                    .map(|c| c.id.clone())
            {
                effects.extend(reduce(state, Message::OpenDrawer(card_id)));
            }
        }
        Message::FocusToggleActive => {
            if state.screen == Screen::Workspace
                && !state.has_modal_open()
                && state.active_preview.is_none()
                && state.selected_cards.len() > 1
            {
                let action = if state.selection_summary().inactive > 0 {
                    BatchAction::Activate
                } else {
                    BatchAction::Deactivate
                };
                effects.extend(state.run_batch(action));
            } else if state.screen == Screen::Workspace
                && !state.has_modal_open()
                && state.active_preview.is_none()
                && let Some(card) = state
                    .focused_card_idx
                    .and_then(|idx| state.cached_cards.get(idx))
                    .cloned()
                && card.source_view != NavView::System
                && card.local_status != LocalStatus::NotInstalled
            {
                effects.extend(reduce(
                    state,
                    Message::ToggleFamilyActive(card.slug.clone()),
                ));
            }
        }
        Message::DismissToast => {
            state.toast = None;
        }
        Message::ToastExpired(toast) => {
            if state.toast.as_ref() == Some(&toast) {
                state.toast = None;
            }
        }

        // --- Selecting several fonts ---
        Message::CardPressed(id) => state.press_card(&id),
        Message::CardDoubleClicked(id) => {
            // With Ctrl or Shift, two quick clicks are still two separate choices.
            if state.modifiers.is_empty() {
                effects.extend(reduce(state, Message::OpenDrawer(id)));
            }
        }
        Message::SelectAllCards => {
            if state.screen == Screen::Workspace && !state.has_modal_open() {
                state.select_all_cards();
            }
        }
        Message::ClearSelection => {
            state.active_preview = None;
            state.clear_selection();
        }
        Message::ModifiersChanged(modifiers) => state.modifiers = modifiers,
        Message::Batch(action) => effects.extend(state.run_batch(action)),
        Message::DeletePressed => {
            if state.screen == Screen::Workspace
                && !state.has_modal_open()
                && state.active_preview.is_none()
            {
                effects.extend(state.run_batch(BatchAction::Uninstall));
            }
        }
        Message::TriggerUndo => {
            if let Some(toast) = state.toast.take()
                && let Some(UndoAction::RestoreCollection { name, members }) = toast.undo
            {
                state
                    .yafa_state
                    .collections
                    .entry(name.clone())
                    .or_default()
                    .extend(members);
                let msg = format!("Restored collection '{name}'.");
                state.notify(ToastNotice::info(msg));
                state.rebuild_filtered_cards();
                effects.push(AppEffect::SaveStateOnly);
                effects.extend(state.schedule_visible_renders());
            }
        }

        // --- Uninstall, drag-and-drop, live watcher & collision dialog ---
        Message::AskUninstallFamily { slug, name } => {
            state.confirm = Some(ConfirmAction::Uninstall(vec![(slug, name)]));
        }
        Message::CancelConfirm => {
            state.confirm = None;
        }
        Message::AcceptConfirm => match state.confirm.take() {
            Some(ConfirmAction::Uninstall(families)) => {
                state.status_banner = Some(match &families[..] {
                    [(_, name)] => format!("Moving '{name}' to Recycle Bin…"),
                    _ => format!("Moving {} fonts to Recycle Bin…", families.len()),
                });
                let slugs = families.into_iter().map(|(slug, _)| slug).collect();
                effects.push(AppEffect::UninstallFamilies(slugs));
            }
            Some(ConfirmAction::Install(fonts)) => {
                for (slug, name, offer) in fonts {
                    effects.extend(state.start_install(slug, name, offer));
                }
            }
            None => {}
        },
        Message::FamiliesUninstalled(Ok((report, snapshot))) => {
            if !state.is_current_library(&snapshot) {
                return effects;
            }
            let is_gone = |slug: &str| report.removed.contains_key(slug);
            if state.drawer.as_ref().is_some_and(|d| is_gone(&d.slug)) {
                state.drawer = None;
            }
            if state
                .active_preview
                .as_ref()
                .is_some_and(|p| is_gone(&p.slug))
            {
                state.active_preview = None;
            }
            state.library_sequence = state.library_sequence.max(snapshot.sequence);
            state.library_loading = false;
            state.show_library(*snapshot, &mut effects);
            state.notify(report.toast());
        }
        Message::FamiliesUninstalled(Err(err)) => state.notify(ToastNotice::warning(err)),
        Message::DragFileHovered(hovered) => {
            if state.screen == Screen::Workspace {
                state.drag_hovered = hovered;
            }
        }
        Message::FileDropped(path) => {
            state.drag_hovered = false;
            if state.screen == Screen::Workspace {
                state.status_banner = Some("Importing dropped font files…".to_string());
                if state.dropped_paths.is_empty() {
                    effects.push(AppEffect::CollectDroppedFiles);
                }
                state.dropped_paths.push(path);
            }
        }
        Message::ImportDropped => {
            let paths = std::mem::take(&mut state.dropped_paths);
            if !paths.is_empty() {
                effects.push(AppEffect::ImportDroppedPaths(paths));
            }
        }
        Message::LibraryFilesChanged => {
            if state.screen == Screen::Workspace
                && !state.library_loading
                && state.library_problem.is_none()
            {
                effects.push(AppEffect::ReloadLibrary);
            }
        }
        Message::ResolveCollision {
            policy,
            apply_to_all,
        } => {
            if state.pending_collisions.is_empty() {
                return effects;
            }
            let items = if apply_to_all {
                std::mem::take(&mut state.pending_collisions)
            } else {
                let first = state.pending_collisions.remove(0);
                // Re-ingesting a source archive/file resolves every entry from the same source.
                let src = first.collision.incoming_source.clone();
                state
                    .pending_collisions
                    .retain(|other| other.collision.incoming_source != src);
                vec![first]
            };
            effects.push(AppEffect::ResolveCollisions { items, policy });
        }
        Message::DismissCollisions => {
            // Files in the inbox would be found again at once.
            state.snoozed_collisions.extend(
                state
                    .pending_collisions
                    .drain(..)
                    .filter(|pending| pending.settle_in_place)
                    .map(|pending| pending.collision.incoming_source),
            );
        }
        Message::WindowResized { width, height } => {
            if width >= 640 && height >= 480 {
                let mut geom = state.window_geometry.unwrap_or(WindowGeometry {
                    width,
                    height,
                    x: None,
                    y: None,
                });
                geom.width = width;
                geom.height = height;
                state.window_geometry = Some(geom);
                effects.push(AppEffect::SaveWindowGeometry(geom));
            }
        }
        // Windows reports a far away position while the window is minimized.
        Message::WindowMoved { x, y } if x < -10_000 || y < -10_000 => {}
        Message::WindowMoved { x, y } => {
            if let Some(mut geom) = state.window_geometry {
                geom.x = Some(x);
                geom.y = Some(y);
                state.window_geometry = Some(geom);
                effects.push(AppEffect::SaveWindowGeometry(geom));
            } else {
                let geom = WindowGeometry {
                    width: 1320,
                    height: 860,
                    x: Some(x),
                    y: Some(y),
                };
                state.window_geometry = Some(geom);
                effects.push(AppEffect::SaveWindowGeometry(geom));
            }
        }

        // --- Fontshare-style inline live preview on card ---
        Message::ActivateCardPreview(card_id) => {
            let is_selecting = state.modifiers.command() || state.modifiers.shift();
            if is_selecting || !state.yafa_state.preferences.edit_previews {
                state.press_card(&card_id);
                return effects;
            }
            if state
                .active_preview
                .as_ref()
                .is_some_and(|p| p.card_id == card_id)
            {
                effects.push(AppEffect::FocusCardPreviewInput);
                return effects;
            }
            state.press_card(&card_id);
            if let Some(card) = state.cached_cards.iter().find(|c| c.id == card_id) {
                let card = FontCardItem::clone(card);
                let styles = state.build_style_options(&card);
                let default_idx = default_style_index(&styles);
                let wght_axis = card.axes.iter().find(|a| a.tag == "wght");
                let (weight_axis, weight_default) = if let Some(ax) = wght_axis {
                    let max = if ax.max_value <= ax.min_value {
                        ax.min_value + 1.0
                    } else {
                        ax.max_value
                    };
                    (
                        Some((ax.min_value, ax.default_value, max)),
                        ax.default_value,
                    )
                } else {
                    (None, 400.0)
                };
                let text = state.display_text_for_card(&card.name);
                // The image at hand is shown until there is one with cursor positions.
                let rendered = state.specimens.get(&card.id).map(|specimen| RenderedText {
                    text: text.clone(),
                    bitmap: specimen.bitmap.clone(),
                    caret_stops: Vec::new(),
                });

                state.active_preview = Some(CardPreviewState {
                    card_id: card.id,
                    slug: card.slug,
                    font_name: card.name,
                    text,
                    styles,
                    style_idx: default_idx,
                    weight_axis,
                    weight_default,
                    default_local_path: card.local_preview_path,
                    default_online_url: card.online_preview_url,
                    rendered,
                });
                // A click is also a request to try again.
                if let Some(font) = state.active_preview.as_ref().and_then(|p| p.font()) {
                    state.failed_previews.remove(&font);
                }

                effects.push(AppEffect::FocusCardPreviewInput);
                effects.extend(state.active_preview_render_effect());
            }
        }
        Message::CloseCardPreview => {
            state.active_preview = None;
        }
        Message::CardPreviewTextChanged(text) => {
            if let Some(preview) = &mut state.active_preview {
                preview.text = text;
            }
            effects.extend(state.active_preview_render_effect());
        }
        Message::CardPreviewWeightChanged(val) => {
            if let Some(preview) = &mut state.active_preview
                && let Some((min, cur, max)) = &mut preview.weight_axis
            {
                *cur = val.clamp(*min, *max);
            }
            effects.extend(state.active_preview_render_effect());
        }
        Message::CardPreviewSelectStyle(idx) => {
            if let Some(preview) = &mut state.active_preview
                && idx < preview.styles.len()
            {
                preview.style_idx = idx;
                if let Some(font) = preview.font() {
                    state.failed_previews.remove(&font);
                }
            }
            effects.extend(state.active_preview_render_effect());
        }
        Message::CardPreviewApplyToAll => {
            if let Some(preview) = &state.active_preview {
                let text = preview.text.clone();
                if text.trim().is_empty() {
                    state.sample_preset = SamplePreset::Names;
                    state.sample_text.clear();
                    state.yafa_state.preferences.sample_text = None;
                } else {
                    state.sample_preset = SamplePreset::Custom;
                    state.sample_text = text.clone();
                    state.yafa_state.preferences.sample_text = Some(text);
                }
                state.bump_render_epoch();
                effects.push(AppEffect::SaveStateOnly);
                effects.extend(state.schedule_visible_renders());
            }
        }
        Message::CardPreviewReset => {
            if let Some(preview) = &mut state.active_preview {
                let default_text = preview.font_name.clone();
                preview.text = default_text;
                preview.style_idx = default_style_index(&preview.styles);
                if let Some((_, cur, _)) = &mut preview.weight_axis {
                    *cur = preview.weight_default;
                }
            }
            effects.extend(state.active_preview_render_effect());
        }
        Message::CardPreviewRendered {
            card_id,
            font,
            rendered,
        } => {
            if let Some(preview) = &mut state.active_preview
                && preview.card_id == card_id
                && preview.font() == Some(font)
            {
                preview.rendered = Some(rendered);
            }
        }

        // --- Virtualization & render callbacks ---
        Message::ViewportScrolled {
            offset_y,
            viewport_height,
        } => {
            state.scroll_offset_y = offset_y.max(0.0);
            if viewport_height > 0.0 {
                state.viewport_height = viewport_height;
            }
            effects.extend(state.schedule_visible_renders());
        }
        Message::SpecimenRendered {
            card_id,
            epoch,
            bitmap,
        } => {
            if state.in_flight_renders.get(&card_id) == Some(&epoch) {
                state.in_flight_renders.remove(&card_id);
            }
            let should_insert = state
                .specimens
                .get(&card_id)
                .is_none_or(|existing| epoch >= existing.epoch);
            if should_insert {
                state.specimen_lru_tick = state.specimen_lru_tick.wrapping_add(1);
                let tick = state.specimen_lru_tick;
                state.specimens.insert(
                    card_id,
                    CardSpecimen {
                        epoch,
                        last_used: tick,
                        bitmap,
                    },
                );
            }
        }
        Message::SpecimenRenderFailed {
            card_id,
            epoch,
            font,
        } => {
            if state.in_flight_renders.get(&card_id) == Some(&epoch) {
                state.in_flight_renders.remove(&card_id);
            }
            state.failed_previews.insert(font);
        }
        Message::SpecimenRenderSkipped { card_id, epoch } => {
            if state.in_flight_renders.get(&card_id) == Some(&epoch) {
                state.in_flight_renders.remove(&card_id);
            }
        }
        Message::PreviewFailed(font) => {
            state.failed_previews.insert(font);
        }
        Message::DrawerSpecimenRendered { font, bitmap } => {
            if let Some(drawer) = &mut state.drawer
                && drawer.font() == Some(font)
            {
                drawer.specimen_bitmap = Some(bitmap);
            }
        }
        Message::GlyphSpecimenRendered { font, bitmap } => {
            if let Some(drawer) = &mut state.drawer
                && drawer.font() == Some(font)
            {
                drawer.glyph_specimen_bitmap = Some(bitmap);
            }
        }
        Message::FontInspected { font, inspection } => {
            if let Some(drawer) = &mut state.drawer
                && drawer.font() == Some(font)
            {
                // Augment axes if the catalog JSON didn't include them (e.g., Fontsource or local).
                if drawer.axes.is_empty() && !inspection.axes.is_empty() {
                    drawer.axes = inspection
                        .axes
                        .iter()
                        .map(|a| AxisInfo {
                            tag: a.tag.clone(),
                            name: a.name.clone(),
                            min_value: a.min_value,
                            default_value: a.default_value,
                            max_value: a.max_value,
                        })
                        .collect();
                    for ax in &drawer.axes {
                        drawer
                            .axis_values
                            .entry(ax.tag.clone())
                            .or_insert(ax.default_value);
                    }
                }
                for feat in &inspection.features {
                    drawer
                        .feature_overrides
                        .entry(feat.tag.clone())
                        .or_insert(feat.default_enabled);
                }
                drawer.selected_charset_idx = 0;
                drawer.inspection = Some(inspection);
            }
            effects.extend(state.drawer_glyph_render_effect());
        }

        // --- Library & catalog actions ---
        Message::ToggleFavorite(slug) => {
            let currently_fav = state.yafa_state.favorites.contains(&slug);
            state.yafa_state.set_favorite(&slug, !currently_fav);
            state.update_cards(&mut effects);
            effects.push(AppEffect::SaveStateOnly);
        }
        Message::InstallOnlineFamily(slug) => {
            let chosen = if let Some(drawer) = &state.drawer
                && drawer.slug == slug
                && let Some(offer) = drawer.selected_offer()
            {
                Some((drawer.name.clone(), offer.clone()))
            } else {
                state
                    .cached_cards
                    .iter()
                    .find(|c| c.slug == slug)
                    .and_then(|c| c.primary_offer.clone().map(|offer| (c.name.clone(), offer)))
            };
            if let Some((name, offer)) = chosen {
                effects.extend(state.start_install(slug, name, offer));
            }
        }
        Message::RetryInstall(slug) => {
            if let Some(job) = state.install_job(&slug).cloned() {
                effects.extend(state.start_install(slug, job.name, job.offer));
            }
        }
        Message::InstallProgress { slug, progress } => {
            // A late report must not undo a newer status.
            if let Some(job) = state.installs.iter_mut().find(|job| job.slug == slug)
                && job.can_cancel()
            {
                job.status = InstallStatus::Downloading(progress);
            }
        }
        Message::InstallSaving(slug) => {
            if let Some(job) = state.installs.iter_mut().find(|job| job.slug == slug) {
                job.status = InstallStatus::Saving;
            }
        }
        Message::CancelInstall(slug) => {
            if state.install_job(&slug).is_some_and(InstallJob::can_cancel) {
                effects.push(AppEffect::CancelInstall(slug));
            }
        }
        Message::CancelAllInstalls => {
            let running = state.installs.iter().filter(|job| job.can_cancel());
            effects.extend(running.map(|job| AppEffect::CancelInstall(job.slug.clone())));
        }
        Message::DismissInstall(slug) => {
            state
                .installs
                .retain(|job| job.slug != slug || job.is_running());
        }
        Message::InstallFinished { slug, end } => match end {
            // The library with the new font arrived just before this message.
            InstallEnd::Done(outcome) => {
                let name = state
                    .install_job(&slug)
                    .map_or_else(|| slug.clone(), |job| job.name.clone());
                state.installs.retain(|job| job.slug != slug);
                state.status_banner = Some(outcome.summary(&name, &slug, |family| {
                    state
                        .local_families
                        .iter()
                        .find(|f| f.slug == family)
                        .map_or_else(|| family.to_string(), |f| f.name.clone())
                }));
            }
            InstallEnd::Cancelled => state.installs.retain(|job| job.slug != slug),
            InstallEnd::Failed(reason) => {
                if let Some(job) = state.installs.iter_mut().find(|job| job.slug == slug) {
                    job.status = InstallStatus::Failed(reason);
                }
            }
        },
        Message::ToggleFamilyActive(slug) => {
            let is_active = state.yafa_state.active.contains_key(&slug);
            state.yafa_state.set_family_active(&slug, !is_active);
            state.refresh_local_statuses();
            state.update_cards(&mut effects);
            effects.push(AppEffect::SaveAndSyncActive);
        }
        Message::ToggleFileActive { slug, filename } => {
            let is_currently_active = match state.yafa_state.active.get(&slug) {
                Some(ActiveSelection::Mode(ActiveMode::All)) => true,
                Some(ActiveSelection::Files(set)) => set.contains(&filename),
                None => false,
            };

            if matches!(
                state.yafa_state.active.get(&slug),
                Some(ActiveSelection::Mode(ActiveMode::All))
            ) {
                let all_files: BTreeSet<String> = state
                    .local_files_by_family
                    .get(&slug)
                    .map(|list| list.iter().map(|f| f.filename.clone()).collect())
                    .unwrap_or_default();
                state
                    .yafa_state
                    .active
                    .insert(slug.clone(), ActiveSelection::Files(all_files));
            }

            state
                .yafa_state
                .set_file_active(&slug, &filename, !is_currently_active);
            state.refresh_local_statuses();
            state.update_cards(&mut effects);
            effects.push(AppEffect::SaveAndSyncActive);
        }
        Message::RefreshCatalogPressed => {
            if state.is_syncing_catalog {
                return effects;
            }
            state.is_syncing_catalog = true;
            state.failed_previews.clear();
            state.snoozed_collisions.clear();
            state.status_banner = Some("Refreshing library, system fonts & catalogs…".to_string());
            effects.push(AppEffect::ReloadLibrary);
            effects.push(AppEffect::ScanSystemFonts);
            effects.push(AppEffect::SyncCatalog(SyncScope::All));
        }
        Message::CatalogSynced(result) => {
            state.is_syncing_catalog = false;
            match result {
                Ok(outcome) => {
                    state
                        .provider_failures
                        .retain(|failure| !outcome.attempted.contains(&failure.provider_id));
                    state.provider_failures.extend(outcome.failures);
                    if outcome.attempted.is_empty() {
                        return effects;
                    }
                    let count = outcome.families.len();
                    state.failed_previews.clear();
                    state.show_catalog(outcome.families);
                    let failed = state.visible_provider_failures().count();
                    state.status_banner = Some(match failed {
                        0 => format!("{count} online font families available."),
                        1 => "One online source could not be refreshed.".to_string(),
                        _ => format!("{failed} online sources could not be refreshed."),
                    });
                    effects.extend(state.schedule_visible_renders());
                    effects.push(AppEffect::LoadDiagnostics);
                }
                Err(err) => {
                    state.status_banner = Some(format!("Catalog refresh failed: {err}"));
                }
            }
        }
        Message::RetryFailedProviders => {
            let failed: BTreeSet<String> = state
                .visible_provider_failures()
                .map(|failure| failure.provider_id.clone())
                .collect();
            if !failed.is_empty() && !state.is_syncing_catalog {
                state.is_syncing_catalog = true;
                effects.push(AppEffect::SyncCatalog(SyncScope::Only(failed)));
            }
        }
        Message::DismissProviderFailures => state.provider_failures.clear(),
        Message::StateSaved { revision, problem } => {
            state.edits.saved(revision);
            if problem.is_some() {
                state.status_banner = problem;
            }
        }
        Message::SyncFailed(err) => {
            state.notify(ToastNotice::warning(err));
        }
        Message::CatalogLoaded(result) => {
            // A refresh may have been faster.
            if state.catalog_status == LoadStatus::Loading {
                // If this fails, the refresh below fails as well and says why.
                state.show_catalog(result.unwrap_or_default());
                effects.extend(state.schedule_visible_renders());
                effects.extend(state.sync_outdated_catalogs());
            }
        }
        Message::SystemFontsScanned(fonts) => {
            state.system_fonts_status = LoadStatus::Done;
            state.system_fonts = fonts;
            state.rebuild_filtered_cards();
            effects.extend(state.schedule_visible_renders());
        }
        Message::LibraryIndexRead(snapshot) => {
            // Nothing can be saved before the library has been checked as well.
            if state.library_loading && state.is_current_library(&snapshot) {
                state.show_library(*snapshot, &mut effects);
            }
        }
        Message::LibraryReloaded(snapshot) => {
            // Tasks deliver their snapshots separately, so an old one can arrive last.
            if snapshot.sequence < state.library_sequence || !state.is_current_library(&snapshot) {
                return effects;
            }
            state.library_sequence = snapshot.sequence;
            state.library_loading = false;
            state.show_library(*snapshot, &mut effects);
            if state.catalog_status == LoadStatus::Done && state.online_families.is_empty() {
                effects.extend(state.sync_outdated_catalogs());
            }
            if state.edits.has_unsaved(&state.yafa_state) {
                effects.push(AppEffect::SaveAndSyncActive);
            }
        }

        // --- Library problems & import notes ---
        Message::CheckLibraryAgain => {
            state.status_banner = Some("Checking your library…".to_string());
            effects.push(AppEffect::ReloadLibrary);
        }
        Message::RestoreStateBackup => {
            state.edits.discard(&state.yafa_state);
            effects.push(AppEffect::RecoverLibrary(Recovery::RestoreBackup));
        }
        Message::AskStartFresh(ask) => state.confirm_start_fresh = ask,
        Message::StartFresh => {
            state.edits.discard(&state.yafa_state);
            effects.push(AppEffect::RecoverLibrary(Recovery::StartFresh));
        }
        Message::AcceptEmptyLibrary => {
            effects.push(AppEffect::RecoverLibrary(Recovery::AcceptEmptyLibrary));
        }
        Message::ToggleIssueDetails => state.show_issue_details = !state.show_issue_details,
        Message::DismissIssues => {
            state.library_issues.clear();
            state.missing_active.clear();
            state.show_issue_details = false;
        }
        Message::ForgetMissingFonts => {
            let entries = std::mem::take(&mut state.missing_active);
            state.yafa_state.forget_active_entries(&entries);
            state.update_cards(&mut effects);
            effects.push(AppEffect::SaveAndSyncActive);
        }

        // --- Floating Font Overview Modal ---
        Message::OpenDrawer(id_or_slug) => {
            let found = state
                .cached_cards
                .iter()
                .find(|c| c.id == id_or_slug)
                .or_else(|| state.cached_cards.iter().find(|c| c.slug == id_or_slug))
                .map(|card| FontCardItem::clone(card));
            if let Some(card) = found {
                state.show_settings = false;
                let mut axis_values = BTreeMap::new();
                for axis in &card.axes {
                    axis_values.insert(axis.tag.clone(), axis.default_value);
                }
                let mut offers = Vec::new();
                if let Some(primary) = card.primary_offer.clone() {
                    offers.push(primary);
                }
                offers.extend(card.alternative_sources.clone());

                let files = if card.source_view == NavView::System {
                    Vec::new()
                } else {
                    state
                        .local_files_by_family
                        .get(&card.slug)
                        .cloned()
                        .unwrap_or_default()
                };
                let is_installed = !files.is_empty();
                let license_text = if card.source_view == NavView::System {
                    None
                } else {
                    state.license_texts.get(&card.slug).cloned()
                };
                let styles = state.build_style_options(&card);
                let default_style_idx = default_style_index(&styles);
                let shows_variable_font = styles
                    .get(default_style_idx)
                    .is_some_and(|style| style.is_variable);

                // Inherit inline preview text if opening from an active inline preview!
                let modal_text = state
                    .active_preview
                    .as_ref()
                    .filter(|p| p.slug == card.slug && !p.text.trim().is_empty())
                    .map(|p| p.text.clone())
                    .unwrap_or_else(|| state.display_text_for_card(&card.name));

                let initial_bmp = state.specimens.get(&card.id).map(|s| s.bitmap.clone());

                state.drawer = Some(DrawerState {
                    slug: card.slug,
                    name: card.name,
                    designer: card.designer,
                    foundry: card.foundry,
                    source_name: card.source_name,
                    source_url: card.source_url,
                    source_view: card.source_view,
                    system_origin: card.system_origin,
                    license: card.license,
                    is_installed,
                    modal_text,
                    modal_size_px: (state.font_size_px + 12.0).clamp(28.0, 96.0),
                    paragraph_mode: false,
                    letter_spacing_em: 0.0,
                    line_height: 1.4,
                    coverage_input: String::new(),
                    coverage_result: None,
                    axes: card.axes,
                    axis_values,
                    files,
                    styles,
                    selected_style_idx: default_style_idx,
                    local_preview_path: card.local_preview_path,
                    online_preview_url: card.online_preview_url,
                    selected_source_idx: 0,
                    offers,
                    license_text,
                    custom_tag_input: String::new(),
                    inspection: None,
                    feature_overrides: BTreeMap::new(),
                    selected_charset_idx: 0,
                    specimen_bitmap: initial_bmp,
                    glyph_specimen_bitmap: None,
                });
                if let Some(drawer) = &mut state.drawer {
                    if !shows_variable_font {
                        drawer.axes.clear();
                        drawer.axis_values.clear();
                    }
                    if let Some(font) = drawer.font() {
                        state.failed_previews.remove(&font);
                    }
                }

                effects.extend(state.drawer_render_effect());
                effects.extend(state.drawer_inspect_effect());
            }
        }
        Message::CloseDrawer => {
            state.drawer = None;
        }
        Message::ModalTextChanged(text) => {
            if let Some(drawer) = &mut state.drawer {
                drawer.modal_text = text;
            }
            effects.extend(state.drawer_render_effect());
        }
        Message::ModalFontSizeChanged(size) => {
            if let Some(drawer) = &mut state.drawer {
                drawer.modal_size_px = size.clamp(12.0, 120.0);
            }
            effects.extend(state.drawer_render_effect());
        }
        Message::SetModalParagraphMode(enabled) => {
            if let Some(drawer) = &mut state.drawer
                && drawer.paragraph_mode != enabled
            {
                drawer.paragraph_mode = enabled;
                if enabled {
                    if drawer.modal_text.trim().is_empty()
                        || drawer.modal_text == drawer.name
                        || drawer.modal_text == DEFAULT_HEADLINE_TEXT
                    {
                        drawer.modal_text = DEFAULT_PARAGRAPH_TEXT.to_string();
                    }
                    if drawer.modal_size_px > 32.0 {
                        drawer.modal_size_px = 20.0;
                    }
                } else {
                    if drawer.modal_text == DEFAULT_PARAGRAPH_TEXT {
                        drawer.modal_text = drawer.name.clone();
                    }
                    if drawer.modal_size_px < 28.0 {
                        drawer.modal_size_px = 56.0;
                    }
                }
            }
            effects.extend(state.drawer_render_effect());
        }
        Message::ModalLetterSpacingChanged(em) => {
            if let Some(drawer) = &mut state.drawer {
                drawer.letter_spacing_em = em.clamp(-0.08, 0.25);
            }
            effects.extend(state.drawer_render_effect());
        }
        Message::ModalLineHeightChanged(lh) => {
            if let Some(drawer) = &mut state.drawer {
                drawer.line_height = lh.clamp(1.0, 2.2);
            }
            effects.extend(state.drawer_render_effect());
        }
        Message::ModalCoverageInputChanged(val) => {
            if let Some(drawer) = &mut state.drawer {
                drawer.coverage_input = val;
                if drawer.coverage_input.trim().is_empty() {
                    drawer.coverage_result = None;
                }
            }
            effects.extend(state.drawer_coverage_effect());
        }
        Message::TextCoverageChecked {
            font,
            text,
            coverage,
        } => {
            if let Some(drawer) = &mut state.drawer
                && drawer.font().as_ref() == Some(&font)
                && drawer.coverage_input == text
            {
                drawer.coverage_result = Some(coverage);
            }
        }
        Message::SelectModalStyle(idx) => {
            if let Some(drawer) = &mut state.drawer
                && idx < drawer.styles.len()
            {
                drawer.selected_style_idx = idx;
                drawer.reset_for_new_font();
                if let Some(font) = drawer.font() {
                    state.failed_previews.remove(&font);
                }
            }
            effects.extend(state.drawer_render_effect());
            effects.extend(state.drawer_inspect_effect());
            effects.extend(state.drawer_coverage_effect());
        }
        Message::ToggleOpenTypeFeature(tag) => {
            if let Some(drawer) = &mut state.drawer {
                let current = drawer.feature_overrides.get(&tag).copied().unwrap_or(false);
                drawer.feature_overrides.insert(tag, !current);
            }
            effects.extend(state.drawer_render_effect());
            effects.extend(state.drawer_glyph_render_effect());
        }
        Message::SelectCharsetGroup(idx) => {
            if let Some(drawer) = &mut state.drawer {
                drawer.selected_charset_idx = idx;
            }
            effects.extend(state.drawer_glyph_render_effect());
        }
        Message::AxisChanged { tag, value } => {
            if let Some(drawer) = &mut state.drawer {
                drawer.axis_values.insert(tag, value);
            }
            effects.extend(state.drawer_render_effect());
            effects.extend(state.drawer_glyph_render_effect());
        }
        Message::ResetAxes => {
            if let Some(drawer) = &mut state.drawer {
                for axis in &drawer.axes {
                    drawer
                        .axis_values
                        .insert(axis.tag.clone(), axis.default_value);
                }
            }
            effects.extend(state.drawer_render_effect());
            effects.extend(state.drawer_glyph_render_effect());
        }
        Message::ToggleCollectionMembership { collection, slug } => {
            let set = state.yafa_state.collections.entry(collection).or_default();
            if !set.remove(&slug) {
                set.insert(slug);
            }
            state.update_cards(&mut effects);
            effects.push(AppEffect::SaveStateOnly);
        }
        Message::CustomTagInputChanged(val) => {
            if let Some(drawer) = &mut state.drawer {
                drawer.custom_tag_input = val;
            }
        }
        Message::AddCustomTag => {
            if let Some(drawer) = &mut state.drawer {
                let raw = drawer.custom_tag_input.trim().to_string();
                if !raw.is_empty() {
                    state.yafa_state.add_custom_tag(&drawer.slug, &raw);
                    drawer.custom_tag_input.clear();
                    state.update_cards(&mut effects);
                    effects.push(AppEffect::SaveStateOnly);
                }
            }
        }
        Message::RemoveCustomTag { slug, tag } => {
            state.yafa_state.remove_custom_tag(&slug, &tag);
            state.update_cards(&mut effects);
            effects.push(AppEffect::SaveStateOnly);
        }
        Message::SelectSourceOffer(idx) => {
            if let Some(drawer) = &mut state.drawer
                && let Some(offer) = drawer.offers.get(idx).cloned()
            {
                drawer.selected_source_idx = idx;
                drawer.source_name = offer.provider.display_name().to_string();
                drawer.source_url = offer.homepage_url.clone();
                drawer.online_preview_url = offer.preview_font_url.clone();
                if !drawer.is_installed {
                    drawer.license = offer.license;
                    drawer.styles = online_style_options(&offer);
                    drawer.selected_style_idx = default_style_index(&drawer.styles);
                    drawer.reset_for_new_font();
                }
            }
            effects.extend(state.drawer_render_effect());
            effects.extend(state.drawer_inspect_effect());
        }
        Message::RevealInFolder(slug) => {
            // Select the active/preview font file inside the family folder when available.
            let file_target = state
                .drawer
                .as_ref()
                .filter(|d| d.slug == slug)
                .and_then(DrawerState::local_font_path)
                .or_else(|| state.local_preview_files.get(&slug).cloned())
                .filter(|p| p.exists());
            if let Some(file_path) = file_target {
                effects.push(AppEffect::RevealFolder(file_path));
            } else if let Some(paths) = &state.paths {
                let fam_dir = paths.family_dir(&slug);
                if fam_dir.exists() {
                    effects.push(AppEffect::RevealFolder(fam_dir));
                }
            }
        }
        Message::RevealPath(path) => {
            if path.exists() {
                effects.push(AppEffect::RevealFolder(path));
            }
        }
        Message::OpenExternalUrl(url) => {
            if url.starts_with("http://") || url.starts_with("https://") {
                effects.push(AppEffect::OpenExternalUrl(url));
            }
        }

        // --- Phase 5: Side-by-side comparison / pairing ---
        Message::ToggleCompareFont(id_or_slug) => {
            if let Some(pos) = state
                .compare_items
                .iter()
                .position(|item| item.card_id == id_or_slug || item.slug == id_or_slug)
            {
                state.compare_items.remove(pos);
                if state.compare_items.is_empty() {
                    state.show_compare = false;
                } else {
                    effects.extend(state.compare_render_effects());
                }
            } else {
                let size_px = CompareFontItem::initial_size(
                    state.compare_pairing_mode,
                    state.compare_items.len(),
                );
                let found = state
                    .cached_cards
                    .iter()
                    .find(|c| c.id == id_or_slug || c.slug == id_or_slug);
                let item = if let Some(card) = found {
                    CompareFontItem::of(card, size_px)
                } else if let Some(drawer) = &state.drawer
                    && drawer.slug == id_or_slug
                {
                    drawer.font().map(|font| CompareFontItem {
                        card_id: format!("drawer:{}", drawer.slug),
                        slug: drawer.slug.clone(),
                        name: drawer.name.clone(),
                        source_name: drawer.source_name.clone(),
                        font,
                        size_px,
                        letter_spacing_em: 0.0,
                        line_height: 1.45,
                        bitmap: None,
                    })
                } else {
                    None
                };

                if let Some(item) = item {
                    if state.compare_items.len() >= MAX_COMPARE_FONTS {
                        state.toast = Some(ToastNotice::warning(format!(
                            "You can compare up to {MAX_COMPARE_FONTS} fonts at once. Remove one first."
                        )));
                    } else {
                        let name = item.name.clone();
                        state.compare_items.push(item);
                        let count = state.compare_items.len();
                        state.toast = Some(ToastNotice::info(format!(
                            "Added '{name}' to Compare ({count}/{MAX_COMPARE_FONTS})."
                        )));
                        effects.extend(state.compare_render_effects());
                    }
                }
            }
        }
        Message::OpenCompareModal => {
            if !state.compare_items.is_empty() {
                state.show_settings = false;
                state.drawer = None;
                state.show_compare = true;
                effects.extend(state.compare_render_effects());
            }
        }
        Message::CloseCompareModal => {
            state.show_compare = false;
        }
        Message::ClearCompareFonts => {
            state.compare_items.clear();
            state.show_compare = false;
        }
        Message::SetComparePairingMode(pairing) => {
            if state.compare_pairing_mode != pairing {
                state.compare_pairing_mode = pairing;
                for (idx, item) in state.compare_items.iter_mut().enumerate() {
                    item.size_px = CompareFontItem::initial_size(pairing, idx);
                }
                effects.extend(state.compare_render_effects());
            }
        }
        Message::SwapCompareOrder => {
            if state.compare_items.len() >= 2 {
                state.compare_items.swap(0, 1);
                if state.compare_pairing_mode {
                    let s0 = state.compare_items[0].size_px;
                    let s1 = state.compare_items[1].size_px;
                    state.compare_items[0].size_px = s1;
                    state.compare_items[1].size_px = s0;
                }
                effects.extend(state.compare_render_effects());
            }
        }
        Message::CompareHeadingTextChanged(text) => {
            state.compare_heading_text = text;
            effects.extend(state.compare_render_effects());
        }
        Message::CompareBodyTextChanged(text) => {
            state.compare_body_text = text;
            effects.extend(state.compare_render_effects());
        }
        Message::CompareItemSizeChanged { card_id, size_px } => {
            if let Some(idx) = state
                .compare_items
                .iter()
                .position(|item| item.card_id == card_id)
            {
                state.compare_items[idx].size_px = size_px.clamp(12.0, 96.0);
                effects.extend(state.compare_render_effect(idx));
            }
        }
        Message::CompareItemLineHeightChanged {
            card_id,
            line_height,
        } => {
            if let Some(idx) = state
                .compare_items
                .iter()
                .position(|item| item.card_id == card_id)
            {
                state.compare_items[idx].line_height = line_height.clamp(1.0, 2.2);
                effects.extend(state.compare_render_effect(idx));
            }
        }
        Message::CompareSpecimenRendered {
            card_id,
            font,
            bitmap,
        } => {
            if let Some(item) = state
                .compare_items
                .iter_mut()
                .find(|item| item.card_id == card_id && item.font == font)
            {
                item.bitmap = Some(bitmap);
            }
        }

        // --- Phase 5: Collection export, WOFF2 toggle, cache management & folder switching ---
        Message::ExportCollection(collection) => {
            if let Some(families) = state.yafa_state.collections.get(&collection) {
                effects.push(AppEffect::ExportFamiliesDialog {
                    default_filename: format!("{}-fonts.zip", slugify_family(&collection)),
                    families: families.clone(),
                    title: collection,
                });
            }
        }
        Message::FamiliesExported {
            title,
            path,
            result,
        } => match result {
            Ok(report) => {
                let file_name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string());
                let mut msg = format!(
                    "Exported '{title}' ({} {}, {}) to {file_name}.",
                    report.families_exported,
                    if report.families_exported == 1 {
                        "family"
                    } else {
                        "families"
                    },
                    plural(report.files_exported, "file"),
                );
                if !report.missing_families.is_empty() {
                    msg.push_str(&format!(
                        " Skipped {} not installed locally.",
                        report.missing_families.len()
                    ));
                }
                state.notify(ToastNotice::info(msg));
            }
            Err(err) => {
                let msg = format!("Could not export '{title}': {err}");
                state.notify(ToastNotice::warning(msg));
            }
        },
        Message::ToggleEditPreviews => {
            let edit = &mut state.yafa_state.preferences.edit_previews;
            *edit = !*edit;
            if !*edit {
                state.active_preview = None;
            }
            effects.push(AppEffect::SaveStateOnly);
        }
        Message::SetPreviewAlignment(alignment) => {
            if state.yafa_state.preferences.preview_alignment != alignment {
                state.yafa_state.preferences.preview_alignment = alignment;
                effects.push(AppEffect::SaveStateOnly);
            }
        }
        Message::ToggleConvertWoff2 => {
            state.yafa_state.preferences.convert_woff2_on_import =
                !state.yafa_state.preferences.convert_woff2_on_import;
            effects.push(AppEffect::SaveStateOnly);
        }
        Message::SetPreviewCacheCapMb(cap_mb) => {
            let clamped = cap_mb.clamp(50, 2048);
            if state.yafa_state.preferences.preview_cache_max_mb != clamped {
                state.yafa_state.preferences.preview_cache_max_mb = clamped;
                effects.push(AppEffect::SaveStateOnly);
            }
        }
        Message::ClearPreviewCache => {
            effects.push(AppEffect::ClearPreviewCache);
        }
        Message::PreviewCacheCleared(result) => match result {
            Ok(freed) => {
                state.preview_cache_stats = Some(CacheStats::default());
                let mb = freed.total_bytes as f64 / (1024.0 * 1024.0);
                let msg = if freed.file_count == 0 {
                    "Preview cache is already empty.".to_string()
                } else {
                    format!(
                        "Cleared {mb:.1} MB ({} cached preview{}) from disk.",
                        freed.file_count,
                        if freed.file_count == 1 { "" } else { "s" }
                    )
                };
                state.notify(ToastNotice::info(msg));
            }
            Err(err) => {
                let msg = format!("Could not clear preview cache: {err}");
                state.notify(ToastNotice::warning(msg));
            }
        },
        Message::DiagnosticsLoaded {
            cache_stats,
            provider_sync_times,
        } => {
            state.preview_cache_stats = Some(cache_stats);
            state.provider_last_synced = provider_sync_times;
        }
        Message::PickNewLibraryFolder => {
            effects.push(AppEffect::PickNewLibraryFolderDialog);
        }
        Message::NewLibraryFolderPicked(Some(new_root)) => {
            if state
                .paths
                .as_ref()
                .is_some_and(|current| current.root == new_root)
            {
                return effects;
            }
            if state.installs.iter().any(InstallJob::is_running) {
                state.notify(ToastNotice::warning(
                    "Fonts are still being installed. Wait for them or cancel them first.",
                ));
                return effects;
            }
            state.show_settings = false;
            state.installs.clear();
            state.leave_library();
            state.switching_to = Some(new_root.clone());
            state.status_banner = Some("Switching library folder…".to_string());
            effects.push(AppEffect::BootstrapLibrary(new_root));
        }
        Message::NewLibraryFolderPicked(None) => {}
        Message::Noop => {}
    }

    effects
}

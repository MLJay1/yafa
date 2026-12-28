//! The things the interface shows and works with.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

use bytes::Bytes;
use iced::Size;
use yafa_core::{
    AppTheme, AxisInfo, FamilyCollision, FamilySummary, IndexedFontFile, LibraryIssue,
    LibraryProblem, LicenseKind, PreviewAlignment, YafaPaths, YafaState,
};
use yafa_os::SystemFontOrigin;
use yafa_render::{CharsetGroup, FontInspection, NamedInstanceInfo, TextAlign, TextCoverage};
use yafa_sources::{FontSourceOffer, LocalStatus, MergedCatalogFamily};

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
    Local { path: PathBuf, face_index: u32 },
    Online(String),
}

impl PreviewFont {
    pub fn local(path: PathBuf) -> Self {
        Self::Local {
            path,
            face_index: 0,
        }
    }

    pub fn local_face(path: PathBuf, face_index: u32) -> Self {
        Self::Local { path, face_index }
    }

    pub fn face_index(&self) -> u32 {
        match self {
            Self::Local { face_index, .. } => *face_index,
            Self::Online(_) => 0,
        }
    }

    pub(super) fn choose(
        local: Option<&PathBuf>,
        face_index: u32,
        online: Option<&String>,
    ) -> Option<Self> {
        local
            .map(|path| Self::Local {
                path: path.clone(),
                face_index,
            })
            .or_else(|| online.map(|url| Self::Online(url.clone())))
    }
}

pub(crate) fn to_render_align(alignment: PreviewAlignment) -> TextAlign {
    match alignment {
        PreviewAlignment::Left => TextAlign::Left,
        PreviewAlignment::Center => TextAlign::Center,
        PreviewAlignment::Right => TextAlign::Right,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CanvasTheme {
    #[default]
    Dark,
    Light,
}

impl CanvasTheme {
    /// The canvas that looks like the rest of the window.
    pub fn matching(theme: AppTheme) -> Self {
        if theme.is_light() {
            Self::Light
        } else {
            Self::Dark
        }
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
#[derive(Debug, Clone, PartialEq)]
pub struct SpecimenBitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Bytes,
    /// Pixels per unit of length in the interface, like the display it was made for.
    pub scale: f32,
}

impl SpecimenBitmap {
    /// How large the image is in the interface.
    pub fn display_size(&self) -> Size {
        Size::new(self.width as f32, self.height as f32) * self.scale.recip()
    }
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
    pub face_index: u32,
    pub online_preview_url: Option<String>,
}

impl PreviewStyleOption {
    pub(super) fn font(&self) -> Option<PreviewFont> {
        PreviewFont::choose(
            self.local_path.as_ref(),
            self.face_index,
            self.online_preview_url.as_ref(),
        )
    }
}

/// The style shown first: the variable font, else the upright style closest to regular.
pub(super) fn default_style_index(styles: &[PreviewStyleOption]) -> usize {
    styles
        .iter()
        .enumerate()
        .min_by_key(|(_, s)| (s.is_italic, !s.is_variable, s.weight.abs_diff(400)))
        .map_or(0, |(idx, _)| idx)
}

/// Styles of an installed family, one per file.
pub(super) fn local_style_options(
    files: &[IndexedFontFile],
    paths: &YafaPaths,
) -> Vec<PreviewStyleOption> {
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
                face_index: 0,
                online_preview_url: None,
            }
        })
        .collect()
}

/// Styles an online source has previews for.
pub(super) fn online_style_options(offer: &FontSourceOffer) -> Vec<PreviewStyleOption> {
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
            face_index: 0,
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
    pub default_local_face_index: u32,
    pub default_online_url: Option<String>,
    pub rendered: Option<RenderedText>,
}

/// One line of text as an image, with the places a text cursor can go.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderedText {
    /// The text it was made for. If that is empty, the image shows a placeholder.
    pub text: String,
    pub bitmap: SpecimenBitmap,
    /// See [`yafa_render::RenderedSpecimen::caret_stops`], in units of the interface.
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
                    self.default_local_face_index,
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
    /// Ids of the writing systems it can be used for.
    pub scripts: BTreeSet<String>,
    pub local_status: LocalStatus,
    pub is_favorite: bool,
    pub local_preview_path: Option<PathBuf>,
    pub local_face_index: u32,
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
            self.local_face_index,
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

pub(super) fn style_label(name: &str, is_variable: bool) -> String {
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

/// How the overview shows its sample text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverviewMode {
    #[default]
    Headline,
    Paragraph,
    /// One line in each of [`WATERFALL_SIZES_PX`].
    Waterfall,
}

impl OverviewMode {
    pub const ALL: [Self; 3] = [Self::Headline, Self::Paragraph, Self::Waterfall];

    pub fn label(self) -> &'static str {
        match self {
            Self::Headline => "Headline",
            Self::Paragraph => "Paragraph",
            Self::Waterfall => "Waterfall",
        }
    }
}

pub const WATERFALL_SIZES_PX: [f32; 7] = [12.0, 14.0, 18.0, 24.0, 32.0, 44.0, 60.0];

/// Such as `U+00E9`.
pub fn code_point(character: char) -> String {
    format!("U+{:04X}", character as u32)
}

/// The glyph browser shows fonts with thousands of characters in parts of this size.
pub const GLYPHS_PER_PAGE: usize = 72;

/// A rendered character in the glyph browser.
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphTile {
    pub character: char,
    pub glyph_id: Option<u32>,
    pub bitmap: SpecimenBitmap,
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
    pub tags: BTreeSet<String>,
    pub is_installed: bool,
    pub modal_text: String,
    pub modal_size_px: f32,
    /// The size headlines are shown in at first.
    pub headline_size_px: f32,
    pub mode: OverviewMode,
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
    pub local_face_index: u32,
    pub online_preview_url: Option<String>,
    pub selected_source_idx: usize,
    pub offers: Vec<FontSourceOffer>,
    pub license_text: Option<String>,
    pub custom_tag_input: String,
    pub inspection: Option<FontInspection>,
    pub feature_overrides: BTreeMap<String, bool>,
    pub selected_charset_idx: usize,
    pub glyph_page: usize,
    /// The character last pointed at in the glyph browser.
    pub pointed_glyph: Option<char>,
    pub specimen_bitmap: Option<SpecimenBitmap>,
    /// One image for each of [`WATERFALL_SIZES_PX`], or none.
    pub waterfall: Vec<SpecimenBitmap>,
    /// One for each of [`Self::glyphs_on_page`], or none.
    pub glyph_tiles: Vec<GlyphTile>,
}

impl DrawerState {
    pub const DEFAULT_LETTER_SPACING_EM: f32 = 0.0;
    pub const DEFAULT_LINE_HEIGHT: f32 = 1.4;
    const PARAGRAPH_SIZE_PX: f32 = 20.0;

    /// The size a reset goes back to.
    pub fn default_size_px(&self) -> f32 {
        if self.mode == OverviewMode::Paragraph {
            Self::PARAGRAPH_SIZE_PX
        } else {
            self.headline_size_px
        }
    }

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
                    self.local_face_index,
                    self.online_preview_url.as_ref(),
                )
            })
    }

    /// Path of the previewed font if it is on this computer.
    pub fn local_font_path(&self) -> Option<PathBuf> {
        match self.font()? {
            PreviewFont::Local { path, .. } => Some(path),
            PreviewFont::Online(_) => None,
        }
    }

    pub fn selected_offer(&self) -> Option<&FontSourceOffer> {
        self.offers.get(self.selected_source_idx)
    }

    /// Turns to a page of a group of characters. The old images don't belong to it.
    pub(super) fn show_glyphs(&mut self, group: usize, page: usize) {
        self.selected_charset_idx = group;
        self.glyph_page = page;
        self.glyph_tiles.clear();
        self.pointed_glyph = None;
    }

    /// How many characters the chosen group has.
    pub fn glyph_count(&self) -> usize {
        self.charset_group()
            .map_or(0, |group| group.sample.chars().count())
    }

    pub fn glyphs_on_page(&self) -> Vec<char> {
        let all = self
            .charset_group()
            .map_or("", |group| group.sample.as_str());
        all.chars()
            .skip(self.glyph_page * GLYPHS_PER_PAGE)
            .take(GLYPHS_PER_PAGE)
            .collect()
    }

    fn charset_group(&self) -> Option<&CharsetGroup> {
        let groups = &self.inspection.as_ref()?.charset_groups;
        groups.get(self.selected_charset_idx)
    }

    /// Whether the axes are where a named instance puts them.
    pub fn is_at_instance(&self, instance: &NamedInstanceInfo) -> bool {
        instance.coordinates.iter().all(|(tag, wanted)| {
            self.axis_values
                .get(tag)
                .is_some_and(|value| (value - wanted).abs() < 0.01)
        })
    }

    /// Forgets everything known about the previous font after switching to another one.
    /// Axes come back with the inspection if the new font has any.
    pub(super) fn reset_for_new_font(&mut self) {
        self.inspection = None;
        self.waterfall.clear();
        self.show_glyphs(0, 0);
        self.coverage_result = None;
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
    pub id: u64,
    pub message: String,
    pub is_warning: bool,
    pub undo: Option<UndoAction>,
}

impl ToastNotice {
    pub fn info(message: impl Into<String>) -> Self {
        Self {
            id: 0,
            message: message.into(),
            is_warning: false,
            undo: None,
        }
    }

    pub fn warning(message: impl Into<String>) -> Self {
        Self {
            id: 0,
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

pub fn default_sort_for_view(view: NavView) -> SortOrder {
    match view {
        NavView::BrowseOnline => SortOrder::Popular,
        NavView::MyLibrary | NavView::Active | NavView::System => SortOrder::Alphabetical,
    }
}

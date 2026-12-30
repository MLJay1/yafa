//! What can happen, and what the app is asked to do about it.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use iced::widget::text_editor;
use iced::{Point, keyboard, window};
use yafa_core::{
    AppIcon, AppPalette, AppUpdates, Appearance, CollisionPolicy, Design, ExportReport,
    FamilyDetails, FormatPreference, GridLayout, LicenseKind, NerdFontVariant, PreviewAlignment,
    StartView, ViewLayouts, WindowGeometry,
};
use yafa_os::SystemFontEntry;
use yafa_render::{FontInspection, TextAlign, TextCoverage};
use yafa_sources::{
    AppVersion, CacheStats, DownloadProgress, DownloadedBundle, FontSourceOffer, InstalledVersion,
    LinkedFonts, MergedCatalogFamily,
};

use super::{
    CatalogSyncResult, CompareChange, DetailsField, GlyphTile, LibrarySnapshot, NavView,
    OverviewMode, PendingCollision, PreviewFont, PreviewInk, RenderedText, SamplePreset,
    SettingsPage, SortOrder, SpecimenBitmap, SyncScope, SystemOriginFilter, ToastNotice,
};
use crate::copy::CopyKind;
use crate::doubles::{AllFonts, Double};
use crate::facets::InstallFilter;
use crate::installs::InstallEnd;
use crate::library::{
    DetailsLookup, MoveProgress, MoveReport, Rebuild, Recovery, Rediscovery, SystemFamily,
    UninstallReport, UpdateCheck,
};
use crate::linking::FontLink;
use crate::selection::BatchAction;
use crate::shortcuts::{KeyCombo, KeyPress, ShortcutAction};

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
    AskDeleteCollection(String),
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
    /// See [`yafa_core::LicenseKind::as_str`].
    ToggleLicense(String),
    ToggleScript(String),
    ToggleSource(String),
    SetInstallFilter(InstallFilter),
    /// Whether one of the chosen tags is enough.
    SetMatchAny(bool),
    ClearTags,
    ClearFilters,
    ToggleFilterPanel,
    /// Opens or closes the field for tagging all selected fonts.
    ToggleBatchTags,
    BatchTagInputChanged(String),
    ToggleCommercialSafe,
    SelectSamplePreset(SamplePreset),
    SampleTextChanged(String),
    ClearSampleText,
    FontSizeChanged(f32),
    ToggleCanvasTheme,
    ToggleColorPanel,
    /// Text and background of all previews, or `None` for the colors of the palette.
    ChoosePreviewColors(Option<([u8; 4], [u8; 4])>),
    PreviewColorTyped(PreviewInk, String),
    PreviewColorEntered(PreviewInk),
    SetDesign(Design),
    SetPalette(AppPalette),
    SetContrast(u8),
    SetIcon(AppIcon),
    SetSortOrder(SortOrder),
    /// How the fonts of the current view are arranged.
    SetLayout(GridLayout),
    ToggleList,
    /// For views in which no other layout was chosen.
    SetDefaultLayout(GridLayout),
    /// Forget the layouts chosen in single views.
    UseDefaultLayoutEverywhere,
    /// For the next start.
    SetStartView(StartView),
    ResetFilters,
    ScrollToTop,
    ToggleSettings,
    ShowSettingsPage(SettingsPage),
    /// The overview of all shortcuts.
    ToggleShortcuts,
    /// Opens the page of the settings where they can be changed.
    EditShortcuts,
    /// Waits for the new keys.
    EditShortcut(ShortcutAction),
    /// `None` for a key that can't be a shortcut.
    ShortcutTyped(Option<KeyCombo>),
    CancelShortcutEdit,
    ResolveShortcutConflict {
        /// Whether the other action gets the old shortcut instead of none.
        swap: bool,
    },
    ResetShortcut(ShortcutAction),
    ResetAllShortcuts,
    ToggleActivateOnInstall,
    SetFormatPreference(FormatPreference),
    ToggleNerdFontExtra(NerdFontVariant),
    ToggleProvider(String),
    CardHoverEnter(String),
    CardHoverExit(String),
    /// A key that no text field has used, or Escape. What it does is up to the shortcuts.
    KeyPressed(KeyPress),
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
    /// The button in the toast.
    TriggerUndo,
    /// The shortcut for undo, which belongs to a text field if one is being used.
    UndoPressed,
    /// Take back what was done last.
    UndoLast,

    // Selecting several fonts and doing something with all of them
    CardPressed(String),
    CardDoubleClicked(String),
    /// Anywhere in the window. Comes before `CardRightPressed`.
    RightPressed(Point),
    CardRightPressed(String),
    ShowMenuCollections,
    CloseContextMenu,
    /// An entry of the open menu.
    MenuChosen(Box<Message>),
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
    /// Asks first if it is about more than one font.
    AskDeactivateAll,
    CancelConfirm,
    AcceptConfirm,
    /// Choose the other button of the question.
    SwitchConfirmButton,
    ToggleConfirmUninstall,
    FamiliesUninstalled(Result<(UninstallReport, Box<LibrarySnapshot>), String>),
    DragFileHovered(bool),
    FileDropped(PathBuf),
    /// Choose fonts to import. A system dialog shows either files or folders.
    ImportFilesPressed,
    ImportFolderPressed,
    OpenLinkImport,
    CloseLinkImport,
    LinkTyped(String),
    FindLinkedFonts,
    LinkedFontsFound {
        link: String,
        result: Result<Vec<LinkedFonts>, String>,
    },
    DownloadLinked(Box<LinkedFonts>),
    LinkedProgress {
        /// See [`LinkedFonts::id`].
        id: String,
        progress: DownloadProgress,
    },
    CancelLinked(String),
    LinkedDownloaded {
        fonts: Box<LinkedFonts>,
        result: Result<Arc<DownloadedBundle>, String>,
    },
    ImportPathsPicked(Vec<PathBuf>),
    /// Add a system font to the library.
    CopySystemFontToLibrary(String),
    SystemFontCopied {
        slug: String,
        result: Result<Box<LibrarySnapshot>, String>,
    },
    SystemFontsMoved {
        slugs: Vec<String>,
        result: Result<(MoveReport, Box<LibrarySnapshot>), String>,
    },
    /// Fonts were installed or removed by someone else.
    SystemFontsChanged,
    /// The button in the toast about new system fonts.
    MoveFoundFonts,
    /// How far a move is.
    SystemFontsMoving {
        slugs: Vec<String>,
        progress: MoveProgress,
    },
    FontsImported(Result<Box<LibrarySnapshot>, String>),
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
    /// Whether the window is maximized after it was moved or resized.
    WindowPlaced {
        maximized: bool,
    },
    WindowOpened(window::Id),
    /// Only sent until the window is shown.
    FrameDrawn,
    /// The window should have been shown by now.
    WindowIsLate,
    /// How many pixels the display shows per unit of length.
    ScaleFactorChanged(f32),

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
    /// Download the family at this address, only to show it.
    ShowPackage(String),
    PackageLoaded {
        url: String,
        result: Result<(), String>,
    },
    DrawerSpecimenRendered {
        font: PreviewFont,
        bitmap: SpecimenBitmap,
    },
    WaterfallRendered {
        font: PreviewFont,
        lines: Vec<SpecimenBitmap>,
    },
    GlyphTilesRendered {
        font: PreviewFont,
        tiles: Vec<GlyphTile>,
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
    SystemFontsScanFailed,
    /// The license text in the folder of an installed font.
    LicenseRead {
        slug: String,
        text: Option<String>,
    },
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
    /// To the clipboard, as well as the other two below.
    CopyIssues,
    CopyToast,
    CopyActivity(u64),
    /// The list of what Yafa is doing and has done.
    ToggleActivity,
    ToggleActivityDetails(u64),
    ClearActivity,
    DismissIssues,
    /// Try again to remove the old files of [`crate::AppState::fonts_in_use`].
    RetryMove,
    ForgetMissingFonts,

    // Floating Font Overview modal
    OpenDrawer(String),
    CloseDrawer,
    /// The details of the installed font in the overview.
    EditDetails,
    DetailsTyped(DetailsField, String),
    NotesEdited(text_editor::Action),
    SetDetailsLicense(LicenseKind),
    CancelDetails,
    SaveDetails,
    DetailsSaved {
        slug: String,
        result: Result<Box<LibrarySnapshot>, String>,
    },
    /// Looks for what is missing about the installed font in the overview.
    RediscoverDetails,
    DetailsRediscovered {
        slug: String,
        result: Result<Rediscovery, String>,
    },
    /// Lets the user choose the online font that the one in the overview is the same as.
    OpenLinkPicker,
    CloseLinkPicker,
    LinkQueryTyped(String),
    /// Or forgets the one it was linked to.
    LinkFont(Option<Box<FontLink>>),
    FontLinked {
        slug: String,
        /// The name of the source, unless the link was removed.
        source: Option<String>,
        result: Result<Box<LibrarySnapshot>, String>,
    },
    /// Shows which fonts exist more than once.
    FindDoubles,
    DoublesFound(Vec<Double>),
    CloseDoubles,
    /// Opens the font.
    ShowDouble(Box<Double>),
    /// Asks before only one of them is kept.
    ResolveDouble(Box<Double>),
    /// Asks the source of the font in the overview for a new version.
    CheckForUpdate,
    UpdateChecked {
        slug: String,
        result: Result<UpdateCheck, String>,
    },
    UpdateFont(String),
    UpdateAllFonts,
    DismissUpdates,
    ToggleUpdateChecks,
    /// New versions of Yafa itself.
    CheckAppVersion,
    AppVersionChecked {
        /// Whether the user wants to know the result in any case.
        is_asked: bool,
        result: Result<AppVersion, String>,
    },
    DismissAppUpdate,
    ToggleAppUpdateChecks,
    /// The version and the system, for bug reports.
    CopyAppDetails,
    ToggleWatchDownloads,
    /// New files with fonts are in the downloads folder.
    FontsDownloaded(Vec<PathBuf>),
    ImportDownloads,
    DismissDownloads,
    /// Asks before the font in the overview gets other files.
    AskRebuild(Rebuild),
    ModalTextChanged(String),
    ModalFontSizeChanged(f32),
    SetModalMode(OverviewMode),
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
    SetGlyphPage(usize),
    GlyphPointedAt(char),
    CopyGlyph(char),
    AxisChanged {
        tag: String,
        value: f32,
    },
    ResetAxes,
    SelectNamedInstance(usize),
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
    CopyFontInfo(CopyKind),
    RevealInFolder(String),
    RevealPath(PathBuf),
    OpenExternalUrl(String),

    // Side-by-side comparison / pairing, collection export & settings diagnostics
    ToggleCompareFont(String),
    OpenCompareModal,
    CloseCompareModal,
    ClearCompareFonts,
    SetComparePairingMode(bool),
    SwapCompareOrder,
    CompareHeadingTextChanged(String),
    CompareBodyTextChanged(String),
    ChangeCompared {
        card_id: String,
        change: CompareChange,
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
    pub(super) fn changes_library(&self) -> bool {
        matches!(
            self,
            Self::CreateCollection
                | Self::AskDeleteCollection(_)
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
                | Self::ToggleConfirmUninstall
                | Self::ToggleEditPreviews
                | Self::SetPreviewAlignment(_)
                | Self::ChoosePreviewColors(_)
                | Self::PreviewColorTyped(..)
                | Self::PreviewColorEntered(_)
                | Self::EditDetails
                | Self::SaveDetails
                | Self::RediscoverDetails
                | Self::LinkFont(_)
                | Self::ResolveDouble(_)
                | Self::CheckForUpdate
                | Self::UpdateFont(_)
                | Self::UpdateAllFonts
                | Self::ToggleUpdateChecks
                | Self::AskRebuild(_)
                | Self::SetPreviewCacheCapMb(_)
                | Self::ShortcutTyped(Some(_))
                | Self::ResolveShortcutConflict { .. }
                | Self::ResetShortcut(_)
                | Self::ResetAllShortcuts
                | Self::ForgetMissingFonts
                | Self::RetryMove
                | Self::MoveFoundFonts
                | Self::AcceptConfirm
                | Self::FileDropped(_)
                | Self::ImportFilesPressed
                | Self::ImportFolderPressed
                | Self::OpenLinkImport
                | Self::DownloadLinked(_)
                | Self::ImportPathsPicked(_)
                | Self::ImportDownloads
                | Self::CopySystemFontToLibrary(_)
                | Self::ResolveCollision { .. }
                | Self::TriggerUndo
                | Self::UndoLast
                | Self::AskDeactivateAll
                | Self::AskUninstallFamily { .. }
        ) || match self {
            Self::Batch(action) => action.changes_library(),
            Self::MenuChosen(chosen) => chosen.changes_library(),
            _ => false,
        }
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
        /// Set if the font is installed already and gets other files.
        rebuild: Option<Rebuild>,
        activate_on_install: bool,
    },
    CancelInstall(String),
    /// Save the unsaved [`AppState::edits`] and update the active OS fonts.
    SaveAndSyncActive,
    /// Save the unsaved [`AppState::edits`].
    SaveStateOnly,
    /// Send [`Message::UndoLast`], unless the keyboard belongs to a text field.
    UndoUnlessTyping,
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
        align: TextAlign,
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
        variations: Vec<(String, f32)>,
        wrap_width_px: Option<u32>,
        align: TextAlign,
        max_width_px: u32,
        foreground: [u8; 4],
        background: [u8; 4],
    },
    /// The same line of text in several sizes.
    RenderWaterfall {
        font: PreviewFont,
        text: String,
        sizes_px: Vec<f32>,
        max_width_px: u32,
        letter_spacing_em: f32,
        variations: Vec<(String, f32)>,
        features: Vec<(String, bool)>,
        foreground: [u8; 4],
        background: [u8; 4],
    },
    RenderGlyphTiles {
        font: PreviewFont,
        characters: Vec<char>,
        font_size_px: f32,
        variations: Vec<(String, f32)>,
        features: Vec<(String, bool)>,
        foreground: [u8; 4],
        background: [u8; 4],
    },
    ReadLicense {
        slug: String,
        file: PathBuf,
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
    PickImportFilesDialog {
        allow_woff2: bool,
    },
    PickImportFolderDialog,
    LoadPackage(String),
    /// Ask what can be downloaded behind a link.
    FindLinkedFonts(String),
    DownloadLinked(Box<LinkedFonts>),
    CancelLinked(String),
    ImportLinked {
        bundle: Arc<DownloadedBundle>,
        page: String,
    },
    FocusLinkInput,
    CopySystemFamily {
        slug: String,
        name: String,
        files: Vec<PathBuf>,
    },
    MoveSystemFonts(Vec<SystemFamily>),
    SaveFamilyDetails {
        slug: String,
        details: FamilyDetails,
    },
    /// Without asking, so nothing is said about it either.
    FillMissingDetails(Vec<DetailsLookup>),
    RediscoverDetails(DetailsLookup),
    LinkFont {
        slug: String,
        link: Option<Box<FontLink>>,
    },
    FindDoubles(Box<AllFonts>),
    /// Unless that was done today.
    CheckAllForUpdates(Vec<InstalledVersion>),
    CheckForUpdate(InstalledVersion),
    /// Look for a new version of Yafa. Unless the user has asked, once a day is enough.
    CheckAppVersion {
        is_asked: bool,
    },
    SaveAppUpdates(AppUpdates),
    SaveWatchDownloads(bool),
    CopyToClipboard(String),
    ResolveCollisions {
        items: Vec<PendingCollision>,
        policy: CollisionPolicy,
    },
    SaveWindowGeometry(WindowGeometry),
    /// Send [`Message::WindowPlaced`].
    CheckMaximized,
    SaveAppearance(Appearance),
    SaveLayouts(ViewLayouts),
    SaveStartView(StartView),
    /// In the title bar and the taskbar.
    ShowIcon(AppIcon),
    ScrollToTop,
    ScrollToY(f32),
    /// Takes the keyboard from a text field that is now behind a dialog.
    Unfocus,
    FocusSearchInput,
    FocusCardPreviewInput,
    FocusRenameInput,
    FocusBatchTagInput,
}

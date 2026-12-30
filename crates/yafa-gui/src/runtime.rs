use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use iced::advanced::widget::operate;
use iced::advanced::widget::operation::focusable;
use iced::futures::{SinkExt, Stream};
use iced::widget::scrollable::AbsoluteOffset;
use iced::widget::{Id, operation};
use iced::{Element, Event, Subscription, Task, Theme, event, keyboard, task, window};
use tokio::sync::{Notify, Semaphore, mpsc, watch};
use yafa_core::{
    AppConfig, AppIcon, AppUpdates, Appearance, CacheDb, FormatPreference, InstallFamily,
    NerdFontVariant, ProviderSyncState, StartView, ViewLayouts, WindowGeometry, YafaPaths,
    YafaState, decode_text, default_config_file, default_library_root, downloads_folder,
    export_families_zip, open_library_state,
};
use yafa_os::{
    OsFontManager, PlatformFontManager, move_to_trash, open_web_url, reveal_in_file_manager,
    scan_system_fonts, sync_active_fonts,
};
use yafa_render::{FontRenderer, RenderRequest, RenderedSpecimen};
use yafa_sources::{
    ALL_PROVIDERS, AppVersion, DEFAULT_CATALOG_TTL_SECS, DownloadProgress, DownloadedBundle,
    FontLibraryProvider, FontProvider, FontSourceOffer, FontSquirrelProvider, FontshareProvider,
    FontsourceProvider, GoogleFontsProvider, HttpRequestHeaders, IndieFoundriesProvider,
    InstallRequest, InstalledVersion, LinkedFonts, MergedCatalogFamily, NerdFontsProvider,
    PreviewCache, ReqwestHttpClient, UpdateStatus, check_for_updates, commit_provider_fetch_result,
    download_linked, download_offer_bundle, fonts_behind, ingest_downloaded_bundle,
    load_merged_catalog, newest_release, upstream_version,
};

use crate::dialogs::RENAME_INPUT_ID;
use crate::doubles::find_doubles;
use crate::downloads::Downloads;
use crate::edits::StateEdit;
use crate::icon::{window_icon, window_pixels};
use crate::installs::{InstallEnd, InstallOutcome};
use crate::library::{
    LoadOptions, MoveProgress, Rebuild, UpdateCheck, copy_system_family, describe_problem,
    fill_missing_details, import_dropped_paths, import_linked_fonts, link_family, load_library,
    move_system_fonts, read_library, read_versions, rebuild_family, recover_library,
    rediscover_details, resolve_collisions, save_changes, save_edits, save_family_details,
    save_update_checks, set_family_source, set_family_version, uninstall_families,
};
use crate::link_import::LINK_INPUT_ID;
use crate::log_file;
use crate::selection::BATCH_TAG_INPUT_ID;
use crate::shortcuts::{KeyPress, is_tab_switch};
use crate::startup::{Curtain, with_handle};
use crate::state::{
    AppEffect, AppState, CanvasTheme, CatalogSyncResult, GlyphTile, LibrarySnapshot, LoadStatus,
    Message, PreviewFont, ProviderFailure, RenderedText, Screen, SpecimenBitmap, SyncScope,
    apply_message,
};
use crate::theme::app_theme;
use crate::view;
use crate::watcher::{DebouncedWatcher, WatchFingerprint};
use crate::widgets::OverviewPictures;
use crate::widgets::Picture;

/// Maximum concurrent background preview downloads / specimen renders.
const MAX_CONCURRENT_PREVIEWS: usize = 12;

/// Fonts downloaded at the same time; further installs wait.
const MAX_CONCURRENT_INSTALLS: usize = 3;

/// How often the library is checked for new files.
const WATCH_INTERVAL: Duration = Duration::from_millis(900);

/// How often the system is checked for new fonts, which takes about a millisecond.
const SYSTEM_WATCH_INTERVAL: Duration = Duration::from_secs(2);

/// How often the downloads folder is checked for new fonts.
const DOWNLOADS_WATCH_INTERVAL: Duration = Duration::from_secs(2);

/// Files dropped together arrive one by one, but within this time.
const DROP_INTERVAL: Duration = Duration::from_millis(200);

const TOAST_DURATION: Duration = Duration::from_secs(6);
/// For toasts that offer to do something.
const UNDO_DURATION: Duration = Duration::from_secs(12);

/// How often the progress of a download is redrawn.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

pub struct YafaApp {
    state: AppState,
    window: Option<window::Id>,
    curtain: Curtain,
    renderer: Arc<FontRenderer>,
    http: Arc<ReqwestHttpClient>,
    preview_semaphore: Arc<Semaphore>,
    /// Apart from the others, so that a slow connection doesn't hold up installed fonts.
    online_preview_semaphore: Arc<Semaphore>,
    install_semaphore: Arc<Semaphore>,
    /// Cancels the download of a running install, keyed by slug.
    install_cancels: HashMap<String, Arc<Notify>>,
    library: Arc<LibraryAccess>,
    watch: Arc<Mutex<WatchState>>,
    window_save_seq: Arc<AtomicU64>,
    appearance_save_seq: Arc<AtomicU64>,
    layouts_save_seq: Arc<AtomicU64>,
    start_view_save_seq: Arc<AtomicU64>,
    app_updates_save_seq: Arc<AtomicU64>,
    watch_downloads_save_seq: Arc<AtomicU64>,
    /// Running downloads from links, by their address.
    link_downloads: HashMap<String, task::Handle>,
    system_scan_slot: RenderSlot,
    doubles_slot: RenderSlot,
    card_preview_slot: RenderSlot,
    drawer_slot: RenderSlot,
    glyph_slot: RenderSlot,
    inspect_slot: RenderSlot,
    coverage_slot: RenderSlot,
    compare_slots: HashMap<String, RenderSlot>,
    latest_render_epoch: Arc<AtomicU64>,
    visible_card_ids: Arc<RwLock<HashSet<String>>>,
    search_input_id: Id,
    card_preview_input_id: Id,
    scrollable_id: Id,
    /// Cached GPU texture handles keyed by `card.id` — bounded via LRU pruning so
    /// scrolling across 3,000+ fonts never leaks unbounded RGBA bitmaps.
    card_handles: HashMap<String, Picture>,
    card_preview: ShownBitmap,
    drawer_specimen: ShownBitmap,
    waterfall: Vec<ShownBitmap>,
    glyph_tiles: Vec<ShownBitmap>,
    compare_handles: HashMap<String, ShownBitmap>,
}

impl YafaApp {
    pub fn boot() -> (Self, Task<Message>) {
        let renderer = Arc::new(FontRenderer::default());
        let http = Arc::new(ReqwestHttpClient::new().expect("create HTTP client"));
        let preview_semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_PREVIEWS));
        let search_input_id = Id::unique();
        let card_preview_input_id = Id::unique();
        let scrollable_id = Id::unique();

        let cfg_path = default_config_file().ok();
        let (loaded_cfg, cfg_error) = match cfg_path.as_deref().map(AppConfig::load) {
            Some(Ok(cfg)) => (Some(cfg), None),
            Some(Err(err)) if !err.is_not_found() => (None, Some(err)),
            _ => (None, None),
        };

        let (state, init_effects) = if let Some(cfg) = loaded_cfg {
            let paths = resolve_paths(&cfg);
            let mut state = AppState::workspace(paths.clone());
            let window = cfg.window.map(WindowGeometry::repaired);
            state.window_geometry = window;
            state.remembered_window = window;
            state.appearance = cfg.appearance;
            state.app_updates = cfg.app_updates;
            state.watch_downloads = cfg.watch_downloads;
            state.layouts = cfg.layouts;
            state.open_start_view(cfg.start_view);
            state.canvas_theme = CanvasTheme::matching(cfg.appearance.palette);
            if let Some(geom) = window {
                state.viewport_height = (geom.height as f32 - 140.0).max(320.0);
            }
            state.library_loading = true;
            (
                state,
                vec![
                    AppEffect::BootstrapLibrary(paths.root),
                    AppEffect::FocusSearchInput,
                ],
            )
        } else {
            let default_dir = default_library_root()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| "YafaFonts".to_string());
            let mut state = AppState::onboarding(default_dir);
            if let (Some(_), Screen::Onboarding { error, .. }) = (cfg_error, &mut state.screen) {
                *error = Some(
                    "Your settings file can't be read. If you already have a library, choose its \
                     folder to keep using it."
                        .to_string(),
                );
            }
            (state, Vec::new())
        };

        let latest_render_epoch = Arc::new(AtomicU64::new(state.render_epoch));

        let mut app = Self {
            state,
            window: None,
            curtain: Curtain::default(),
            renderer,
            http,
            preview_semaphore,
            online_preview_semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_PREVIEWS)),
            install_semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_INSTALLS)),
            install_cancels: HashMap::new(),
            library: Arc::default(),
            watch: Arc::default(),
            window_save_seq: Arc::new(AtomicU64::new(0)),
            appearance_save_seq: Arc::new(AtomicU64::new(0)),
            layouts_save_seq: Arc::new(AtomicU64::new(0)),
            start_view_save_seq: Arc::new(AtomicU64::new(0)),
            app_updates_save_seq: Arc::new(AtomicU64::new(0)),
            watch_downloads_save_seq: Arc::new(AtomicU64::new(0)),
            link_downloads: HashMap::new(),
            system_scan_slot: RenderSlot::default(),
            doubles_slot: RenderSlot::default(),
            card_preview_slot: RenderSlot::default(),
            drawer_slot: RenderSlot::default(),
            glyph_slot: RenderSlot::default(),
            inspect_slot: RenderSlot::default(),
            coverage_slot: RenderSlot::default(),
            compare_slots: HashMap::new(),
            latest_render_epoch,
            visible_card_ids: Arc::new(RwLock::new(HashSet::new())),
            search_input_id,
            card_preview_input_id,
            scrollable_id,
            card_handles: HashMap::new(),
            card_preview: ShownBitmap::default(),
            drawer_specimen: ShownBitmap::default(),
            waterfall: Vec::new(),
            glyph_tiles: Vec::new(),
            compare_handles: HashMap::new(),
        };
        let task = app.dispatch_effects(init_effects);
        (app, task)
    }

    pub fn title(&self) -> String {
        "Yafa — Font Manager".to_string()
    }

    pub fn theme(&self) -> Theme {
        app_theme(self.state.appearance.palette)
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let events = event::listen_with(|evt, status, window_id| match evt {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                Some(Message::ModifiersChanged(modifiers))
            }
            // Released keys are not reported to a window in the background.
            Event::Window(window::Event::Unfocused) => {
                Some(Message::ModifiersChanged(keyboard::Modifiers::empty()))
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                modified_key,
                physical_key,
                modifiers,
                ..
            }) => {
                // What a text field has used is none of our business. Escape also closes things
                // around it, and Ctrl+Tab leaves it.
                let is_for_us = key == keyboard::Key::Named(keyboard::key::Named::Escape)
                    || is_tab_switch(&key, modifiers);
                (status == event::Status::Ignored || is_for_us).then(|| {
                    Message::KeyPressed(KeyPress {
                        key,
                        modified_key,
                        physical_key,
                        modifiers,
                    })
                })
            }
            Event::Window(window::Event::Opened { .. }) => Some(Message::WindowOpened(window_id)),
            Event::Window(window::Event::Rescaled(scale)) => {
                Some(Message::ScaleFactorChanged(scale))
            }
            Event::Window(window::Event::FileHovered(_)) => Some(Message::DragFileHovered(true)),
            Event::Window(window::Event::FilesHoveredLeft) => Some(Message::DragFileHovered(false)),
            Event::Window(window::Event::FileDropped(path)) => Some(Message::FileDropped(path)),
            Event::Window(window::Event::Resized(size)) => Some(Message::WindowResized {
                width: size.width.round().max(1.0) as u32,
                height: size.height.round().max(1.0) as u32,
            }),
            Event::Window(window::Event::Moved(point)) => Some(Message::WindowMoved {
                x: point.x.round() as i32,
                y: point.y.round() as i32,
            }),
            _ => None,
        });

        let mut subscriptions = vec![events];
        if self.curtain.is_drawing() {
            subscriptions.push(window::frames().map(|_| Message::FrameDrawn));
        }
        if self.state.screen == Screen::Workspace
            && self.state.library_problem.is_none()
            && !self.state.library_loading
        {
            let watch = LibraryWatch {
                root: self.state.paths.as_ref().map(|paths| paths.root.clone()),
                state: Arc::clone(&self.watch),
                library: Arc::clone(&self.library),
            };
            subscriptions.push(Subscription::run_with(watch, LibraryWatch::changes));
        }
        // The first list is being made by then, so nothing is missed.
        if self.state.screen == Screen::Workspace
            && self.state.system_fonts_status != LoadStatus::NotStarted
        {
            let watch = SystemFontsWatch(Arc::clone(&self.library));
            subscriptions.push(Subscription::run_with(watch, SystemFontsWatch::changes));
        }
        if self.state.screen == Screen::Workspace && self.state.watch_downloads {
            subscriptions.push(Subscription::run(new_downloads));
        }
        Subscription::batch(subscriptions)
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        let rendered_card = match &message {
            Message::SpecimenRendered { card_id, .. } => {
                let prev = self.state.specimens.get(card_id).map(BitmapStamp::of);
                Some((card_id.clone(), prev))
            }
            _ => None,
        };
        if let Message::InstallFinished { slug, .. } = &message {
            self.install_cancels.remove(slug);
        }
        let is_own_change = matches!(
            &message,
            Message::LibraryReloaded(_)
                | Message::FamiliesUninstalled(Ok(_))
                | Message::SystemFontsMoved { result: Ok(_), .. }
                | Message::SystemFontCopied { result: Ok(_), .. }
                | Message::FontsImported(Ok(_))
                | Message::DetailsSaved { result: Ok(_), .. }
                | Message::DetailsRediscovered { result: Ok(_), .. }
                | Message::FontLinked { result: Ok(_), .. }
                | Message::UpdateChecked { result: Ok(_), .. }
        );
        let is_state_saved = matches!(&message, Message::StateSaved { .. });
        let opened_window = match &message {
            Message::WindowOpened(id) => Some(*id),
            _ => None,
        };
        let curtain = match (&message, self.window) {
            (Message::FrameDrawn, Some(id)) => self.curtain.frame_drawn(id),
            (Message::WindowIsLate, Some(id)) => self.curtain.open(id),
            _ => Task::none(),
        };
        let previous_toast = self.state.toast.clone();

        log_file::log(&message);
        self.state.now = unix_now_secs();
        let effects = apply_message(&mut self.state, message);

        // Keep atomic render epoch and visible-card set synced so queued stale or off-screen
        // tasks bail out before doing HTTP downloads or rasterization.
        self.latest_render_epoch
            .store(self.state.render_epoch, Ordering::Relaxed);
        self.sync_visible_card_ids();
        self.show_bitmaps(rendered_card);
        self.update_watch();

        let mut tasks = vec![curtain, self.dispatch_effects(effects)];
        if let Some(id) = opened_window {
            self.window = Some(id);
            let is_maximized = self
                .state
                .window_geometry
                .is_some_and(|geom| geom.maximized);
            tasks.push(self.curtain.window_opened(id, is_maximized));
            tasks.push(window::scale_factor(id).map(Message::ScaleFactorChanged));
            tasks.push(show_icon(id, self.state.appearance.icon));
        }
        if is_own_change {
            tasks.push(self.accept_own_changes(|watch| {
                WatchState::scan(watch, DebouncedWatcher::accept);
            }));
        }
        if is_state_saved {
            tasks.push(self.accept_own_changes(WatchState::accept_state_file));
        }
        if self.state.toast != previous_toast
            && let Some(toast) = &self.state.toast
            && !toast.is_warning
        {
            let toast = toast.clone();
            let duration = if toast.undo.is_some() || !toast.movable.is_empty() {
                UNDO_DURATION
            } else {
                TOAST_DURATION
            };
            tasks.push(Task::future(async move {
                tokio::time::sleep(duration).await;
                Message::ToastExpired(toast)
            }));
        }
        Task::batch(tasks)
    }

    fn sync_visible_card_ids(&self) {
        let cols = self.state.effective_columns();
        let total = self.state.cached_cards.len();
        let row_range = self.state.visible_row_range(total);
        let start_idx = (row_range.start * cols).min(total);
        let end_idx = (row_range.end * cols).min(total);
        let mut visible = self
            .visible_card_ids
            .write()
            .unwrap_or_else(|e| e.into_inner());
        visible.clear();
        visible.extend(
            self.state.cached_cards[start_idx..end_idx]
                .iter()
                .map(|c| c.id.clone()),
        );
    }

    /// Prepares the images in the state for display, and lets go of those that are gone.
    fn show_bitmaps(&mut self, rendered_card: Option<(String, Option<BitmapStamp>)>) {
        let state = &mut self.state;
        if let Some((card_id, prev)) = rendered_card
            && let Some(specimen) = state.specimens.get(&card_id)
        {
            let cur = BitmapStamp::of(specimen);
            if prev != Some(cur) || !self.card_handles.contains_key(&card_id) {
                self.card_handles
                    .insert(card_id, Picture::new(&specimen.bitmap));
            }
        }
        // Bound in-memory specimens and GPU handles via LRU eviction, and drop handles for any
        // specimens cleared outright (e.g. when switching libraries).
        for evicted_id in state.prune_old_specimens() {
            self.card_handles.remove(&evicted_id);
        }
        self.card_handles
            .retain(|id, _| state.specimens.contains_key(id));

        let edited = state.active_preview.as_ref();
        self.card_preview
            .show(edited.and_then(|p| Some(&p.rendered.as_ref()?.bitmap)));
        let drawer = state.drawer.as_ref();
        self.drawer_specimen
            .show(drawer.and_then(|d| d.specimen_bitmap.as_ref()));
        show_all(
            &mut self.waterfall,
            drawer.map_or(&[][..], |d| &d.waterfall).iter(),
        );
        let tiles = drawer.map_or(&[][..], |d| &d.glyph_tiles);
        show_all(&mut self.glyph_tiles, tiles.iter().map(|tile| &tile.bitmap));

        let items = &state.compare_items;
        self.compare_slots
            .retain(|id, _| items.iter().any(|item| item.card_id == *id));
        self.compare_handles
            .retain(|id, _| items.iter().any(|item| item.card_id == *id));
        for item in items {
            self.compare_handles
                .entry(item.card_id.clone())
                .or_default()
                .show(item.bitmap.as_ref());
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        view::view(
            &self.state,
            &self.search_input_id,
            &self.card_preview_input_id,
            &self.scrollable_id,
            &self.card_handles,
            self.card_preview.picture(),
            OverviewPictures {
                specimen: self.drawer_specimen.picture(),
                waterfall: pictures(&self.waterfall),
                glyphs: pictures(&self.glyph_tiles),
            },
            |card_id| self.compare_handles.get(card_id)?.picture(),
        )
    }

    fn preview_loader(&self) -> PreviewLoader {
        PreviewLoader {
            renderer: Arc::clone(&self.renderer),
            http: Arc::clone(&self.http),
            cache: self.state.paths.as_ref().map(|paths| {
                PreviewCache::from_mb(
                    paths.preview_cache_dir.clone(),
                    self.state.yafa_state.preferences.preview_cache_max_mb,
                )
            }),
        }
    }

    fn dispatch_effects(&mut self, effects: Vec<AppEffect>) -> Task<Message> {
        let mut tasks = Vec::new();
        for effect in effects {
            tasks.push(self.run_effect(effect));
        }
        Task::batch(tasks)
    }

    fn run_effect(&mut self, effect: AppEffect) -> Task<Message> {
        let scale = self.state.scale_factor;
        match effect {
            AppEffect::PickFolderDialog => Task::perform(
                async {
                    rfd::AsyncFileDialog::new()
                        .pick_folder()
                        .await
                        .map(|h| h.path().to_path_buf())
                },
                Message::FolderPicked,
            ),
            AppEffect::BootstrapLibrary(root) => {
                let library = Arc::clone(&self.library);
                library.open(&root);
                streaming_task(move |messages| async move {
                    let progress = messages.clone();
                    let opened = library
                        .run(move |access| {
                            let index_read = |snap| {
                                let _ = progress.send(Message::LibraryIndexRead(Box::new(snap)));
                            };
                            access.number(open_library(root, index_read))
                        })
                        .await;
                    let _ = messages.send(library_message(opened));
                })
            }
            AppEffect::ReloadLibrary => self.library_task(|paths, os| {
                let snap = load_library(paths, os, LoadOptions::again());
                if snap.problem.is_none() {
                    persist_library_root_if_changed(&snap.paths.root);
                }
                snap
            }),
            AppEffect::RecoverLibrary(recovery) => self.library_task(move |paths, os| {
                let snap = recover_library(paths, os, recovery);
                if snap.problem.is_none() {
                    persist_library_root_if_changed(&snap.paths.root);
                }
                snap
            }),
            AppEffect::LoadCatalog => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let load = move || {
                    let db = CacheDb::open(&paths.cache_db).map_err(|e| e.to_string())?;
                    // What is installed is filled in when the catalog is shown.
                    load_catalog(&db, &paths, &YafaState::default())
                };
                Task::future(async move {
                    let loaded = tokio::task::spawn_blocking(load).await;
                    Message::CatalogLoaded(loaded.unwrap_or_else(|e| Err(e.to_string())))
                })
            }
            AppEffect::ScanSystemFonts => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let ticket = self.system_scan_slot.next();
                let scan = move || {
                    let manager = PlatformFontManager::new().ok()?;
                    let mut cache = CacheDb::open(&paths.cache_db).ok();
                    scan_system_fonts(&manager, cache.as_mut()).ok()
                };
                Task::future(async move {
                    let fonts = tokio::task::spawn_blocking(scan).await.ok().flatten();
                    // A newer scan knows about changes that this one may have missed.
                    if !ticket.is_current() {
                        return Message::Noop;
                    }
                    fonts.map_or(Message::SystemFontsScanFailed, Message::SystemFontsScanned)
                })
            }
            AppEffect::SyncCatalog(scope) => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let disabled = &self.state.yafa_state.preferences.disabled_providers;
                let providers = all_providers()
                    .into_iter()
                    .filter(|p| !disabled.contains(p.id()))
                    .filter(|p| match &scope {
                        SyncScope::Only(ids) => ids.contains(p.id()),
                        SyncScope::Outdated | SyncScope::All => true,
                    })
                    .collect();
                Task::perform(
                    sync_catalog(
                        providers,
                        scope == SyncScope::Outdated,
                        paths,
                        self.state.yafa_state.clone(),
                        Arc::clone(&self.http),
                    ),
                    Message::CatalogSynced,
                )
            }
            AppEffect::InstallOffer {
                slug,
                name,
                offer,
                rebuild,
                activate_on_install,
            } => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let preferences = &self.state.yafa_state.preferences;
                let cancel = Arc::new(Notify::new());
                self.install_cancels
                    .insert(slug.clone(), Arc::clone(&cancel));
                let job = InstallTask {
                    slug,
                    name,
                    offer,
                    rebuild,
                    // A font that is installed already stays as active as it is.
                    activate: activate_on_install && rebuild.is_none(),
                    format_preference: rebuild
                        .map_or(preferences.format_preference, Rebuild::format),
                    nerd_font_extras: preferences.nerd_font_extras.clone(),
                    paths,
                    http: Arc::clone(&self.http),
                    turn: Arc::clone(&self.install_semaphore),
                    library: Arc::clone(&self.library),
                    touch_os_fonts: true,
                    cancel,
                };
                streaming_task(|messages| job.run(messages))
            }
            AppEffect::CancelInstall(slug) => {
                if let Some(cancel) = self.install_cancels.get(&slug) {
                    // Remembered even if the download isn't listening yet.
                    cancel.notify_one();
                }
                Task::none()
            }
            AppEffect::SaveAndSyncActive => self.save_task(true),
            AppEffect::SaveStateOnly => self.save_task(false),
            AppEffect::RenderCardSpecimen {
                card_id,
                epoch,
                slug: _,
                font,
                text,
                font_size_px,
                max_width_px,
                foreground,
                background,
            } => {
                let loader = self.preview_loader();
                let turn = Arc::clone(match &font {
                    PreviewFont::Local { .. } => &self.preview_semaphore,
                    PreviewFont::Online(_) => &self.online_preview_semaphore,
                });
                let latest_epoch = Arc::clone(&self.latest_render_epoch);
                let visible_cards = Arc::clone(&self.visible_card_ids);
                Task::future(async move {
                    let should_skip = || {
                        epoch < latest_epoch.load(Ordering::Relaxed)
                            || !visible_cards
                                .read()
                                .unwrap_or_else(|e| e.into_inner())
                                .contains(&card_id)
                    };
                    if should_skip() {
                        return Message::SpecimenRenderSkipped { card_id, epoch };
                    }
                    let _permit = turn.acquire_owned().await;
                    if should_skip() {
                        return Message::SpecimenRenderSkipped { card_id, epoch };
                    }
                    let Some(path) = loader.font_path(&font).await else {
                        return Message::SpecimenRenderFailed {
                            card_id,
                            epoch,
                            font,
                        };
                    };
                    if should_skip() {
                        return Message::SpecimenRenderSkipped { card_id, epoch };
                    }
                    let font_for_req = font.clone();
                    let request = move |path: &Path| {
                        render_request(&font_for_req, path, text, font_size_px)
                            .with_max_width(Some(max_width_px))
                            .with_colors(foreground, background)
                            .with_padding(6)
                            .scaled(scale)
                    };
                    match loader.render(&font, path, request).await {
                        Some(specimen) => Message::SpecimenRendered {
                            card_id,
                            epoch,
                            bitmap: bitmap(&specimen, scale),
                        },
                        None => Message::SpecimenRenderFailed {
                            card_id,
                            epoch,
                            font,
                        },
                    }
                })
            }
            AppEffect::RenderCardPreviewSpecimen {
                card_id,
                font,
                text,
                placeholder,
                font_size_px,
                max_width_px,
                variations,
                foreground,
                background,
            } => {
                let shown = if text.is_empty() {
                    placeholder
                } else {
                    text.clone()
                };
                let font_for_req = font.clone();
                self.render_task(
                    self.card_preview_slot.next(),
                    font,
                    move |path| {
                        render_request(&font_for_req, path, shown, font_size_px)
                            .with_variations(variations)
                            .with_max_width(Some(max_width_px))
                            .with_colors(foreground, background)
                            .with_padding(6)
                            .scaled(scale)
                    },
                    move |font, specimen| Message::CardPreviewRendered {
                        card_id,
                        font,
                        rendered: RenderedText {
                            text,
                            bitmap: bitmap(&specimen, scale),
                            caret_stops: specimen
                                .caret_stops
                                .iter()
                                .map(|stop| stop / scale)
                                .collect(),
                        },
                    },
                )
            }
            AppEffect::RenderDrawerSpecimen {
                slug: _,
                font,
                text,
                font_size_px,
                letter_spacing_em,
                line_height,
                wrap_width_px,
                align,
                variations,
                features,
                foreground,
                background,
            } => {
                let font_for_req = font.clone();
                self.render_task(
                    self.drawer_slot.next(),
                    font,
                    move |path| {
                        render_request(&font_for_req, path, text, font_size_px)
                            .with_letter_spacing(letter_spacing_em)
                            .with_line_height(line_height)
                            .with_wrap_width(wrap_width_px)
                            .with_align(align)
                            .with_variations(variations)
                            .with_features(features)
                            .with_max_width(Some(1200))
                            .with_colors(foreground, background)
                            .with_padding(12)
                            .scaled(scale)
                    },
                    move |font, specimen| Message::DrawerSpecimenRendered {
                        font,
                        bitmap: bitmap(&specimen, scale),
                    },
                )
            }
            AppEffect::CheckTextCoverage { font, text } => {
                let loader = self.preview_loader();
                let ticket = self.coverage_slot.next();
                Task::future(async move {
                    if !ticket.is_current() {
                        return None;
                    }
                    let path = loader.font_path(&font).await?;
                    let turn = ticket.wait().await?;
                    let check_text = text.clone();
                    let font_for_key = font.clone();
                    let checked = tokio::task::spawn_blocking(move || {
                        let key = font_key_for(&font_for_key, &path);
                        loader
                            .renderer
                            .check_coverage_from_path(
                                &key,
                                &path,
                                font_for_key.face_index(),
                                &check_text,
                            )
                            .ok()
                    })
                    .await
                    .ok()
                    .flatten()?;
                    turn.is_current().then_some(Message::TextCoverageChecked {
                        font,
                        text,
                        coverage: checked,
                    })
                })
                .then(|msg| msg.map_or_else(Task::none, Task::done))
            }
            AppEffect::RenderCompareSpecimen {
                card_id,
                font,
                text,
                font_size_px,
                letter_spacing_em,
                line_height,
                variations,
                wrap_width_px,
                align,
                max_width_px,
                foreground,
                background,
            } => {
                let slot = self.compare_slots.entry(card_id.clone()).or_default();
                let ticket = slot.next();
                let font_for_req = font.clone();
                self.render_task(
                    ticket,
                    font,
                    move |path| {
                        render_request(&font_for_req, path, text, font_size_px)
                            .with_letter_spacing(letter_spacing_em)
                            .with_line_height(line_height)
                            .with_wrap_width(wrap_width_px)
                            .with_align(align)
                            .with_variations(variations)
                            .with_max_width(Some(max_width_px))
                            .with_colors(foreground, background)
                            .with_padding(10)
                            .scaled(scale)
                    },
                    move |font, specimen| Message::CompareSpecimenRendered {
                        card_id,
                        font,
                        bitmap: bitmap(&specimen, scale),
                    },
                )
            }
            AppEffect::RenderWaterfall {
                font,
                text,
                sizes_px,
                max_width_px,
                letter_spacing_em,
                variations,
                features,
                foreground,
                background,
            } => {
                let font_for_req = font.clone();
                self.render_all_task(
                    self.drawer_slot.next(),
                    font,
                    move |path| {
                        let line = render_request(&font_for_req, path, text, 0.0)
                            .with_letter_spacing(letter_spacing_em)
                            .with_variations(variations)
                            .with_features(features)
                            .with_max_width(Some(max_width_px))
                            .with_colors(foreground, background)
                            .with_padding(2);
                        let in_size = |size| {
                            let mut line = line.clone();
                            line.font_size_px = size;
                            line.scaled(scale)
                        };
                        sizes_px.into_iter().map(in_size).collect()
                    },
                    move |font, specimens| Message::WaterfallRendered {
                        font,
                        lines: specimens.iter().map(|s| bitmap(s, scale)).collect(),
                    },
                )
            }
            AppEffect::RenderGlyphTiles {
                font,
                characters,
                font_size_px,
                variations,
                features,
                foreground,
                background,
            } => {
                let font_for_req = font.clone();
                let requested = characters.clone();
                self.render_all_task(
                    self.glyph_slot.next(),
                    font,
                    move |path| {
                        let tile = render_request(&font_for_req, path, String::new(), font_size_px)
                            .with_variations(variations)
                            .with_features(features)
                            .with_colors(foreground, background)
                            .with_padding(2)
                            .scaled(scale);
                        let with_character = |character: char| {
                            let mut tile = tile.clone();
                            tile.text = character.to_string();
                            tile
                        };
                        requested.into_iter().map(with_character).collect()
                    },
                    move |font, specimens| Message::GlyphTilesRendered {
                        font,
                        tiles: characters
                            .into_iter()
                            .zip(&specimens)
                            .map(|(character, specimen)| GlyphTile {
                                character,
                                glyph_id: specimen.glyph_ids.first().copied(),
                                bitmap: bitmap(specimen, scale),
                            })
                            .collect(),
                    },
                )
            }
            AppEffect::ReadLicense { slug, file } => Task::future(async move {
                let text = tokio::fs::read(file).await.ok();
                let text = text.map(|bytes| decode_text(&bytes));
                Message::LicenseRead { slug, text }
            }),
            AppEffect::InspectFont { slug: _, font } => {
                let loader = self.preview_loader();
                let ticket = self.inspect_slot.next();
                Task::future(async move {
                    if !ticket.is_current() {
                        return None;
                    }
                    let Some(path) = loader.font_path(&font).await else {
                        return ticket.is_current().then_some(Message::PreviewFailed(font));
                    };
                    let turn = ticket.wait().await?;
                    let font_for_key = font.clone();
                    let inspected = tokio::task::spawn_blocking(move || {
                        let key = font_key_for(&font_for_key, &path);
                        loader
                            .renderer
                            .inspect_from_path(&key, &path, font_for_key.face_index())
                            .ok()
                    })
                    .await
                    .ok()
                    .flatten()?;
                    turn.is_current().then_some(Message::FontInspected {
                        font,
                        inspection: inspected,
                    })
                })
                .then(|msg| msg.map_or_else(Task::none, Task::done))
            }
            AppEffect::RevealFolder(path) => Task::future(async move {
                let result = tokio::task::spawn_blocking(move || {
                    let target = if path.exists() {
                        path
                    } else if let Some(parent) = path.parent()
                        && parent.exists()
                    {
                        parent.to_path_buf()
                    } else {
                        return Err("path does not exist".to_string());
                    };
                    reveal_in_file_manager(&target).map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
                result
                    .err()
                    .map(|err| Message::SyncFailed(format!("Could not open folder: {err}")))
            })
            .then(|msg| msg.map_or_else(Task::none, Task::done)),
            AppEffect::OpenExternalUrl(url) => Task::future(async move {
                let result = tokio::task::spawn_blocking(move || {
                    open_web_url(&url).map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
                result
                    .err()
                    .map(|err| Message::SyncFailed(format!("Opening the link failed: {err}")))
            })
            .then(|msg| msg.map_or_else(Task::none, Task::done)),
            AppEffect::ExportFamiliesDialog {
                title,
                families,
                default_filename,
            } => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                Task::future(async move {
                    let Some(handle) = rfd::AsyncFileDialog::new()
                        .set_file_name(&default_filename)
                        .add_filter("ZIP archive", &["zip"])
                        .save_file()
                        .await
                    else {
                        return Message::Noop;
                    };
                    let out_path = handle.path().to_path_buf();
                    let out_for_run = out_path.clone();
                    let title_for_run = title.clone();
                    let result = tokio::task::spawn_blocking(move || {
                        export_families_zip(&title_for_run, &families, &paths, &out_for_run)
                            .map_err(|e| e.to_string())
                    })
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()));
                    Message::FamiliesExported {
                        title,
                        path: out_path,
                        result,
                    }
                })
            }
            AppEffect::ClearPreviewCache => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let max_mb = self.state.yafa_state.preferences.preview_cache_max_mb;
                Task::future(async move {
                    let result = tokio::task::spawn_blocking(move || {
                        PreviewCache::from_mb(paths.preview_cache_dir, max_mb)
                            .clear()
                            .map_err(|e| e.to_string())
                    })
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()));
                    Message::PreviewCacheCleared(result)
                })
            }
            AppEffect::LoadDiagnostics => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let max_mb = self.state.yafa_state.preferences.preview_cache_max_mb;
                Task::future(async move {
                    let (cache_stats, provider_sync_times) =
                        tokio::task::spawn_blocking(move || {
                            let stats =
                                PreviewCache::from_mb(paths.preview_cache_dir, max_mb).stats();
                            let mut sync_times = HashMap::new();
                            if let Ok(db) = CacheDb::open(&paths.cache_db) {
                                for info in ALL_PROVIDERS {
                                    if let Ok(Some(state)) = db.get_provider_sync_state(info.id) {
                                        sync_times
                                            .insert(info.id.to_string(), state.last_synced_at);
                                    }
                                }
                            }
                            (stats, sync_times)
                        })
                        .await
                        .unwrap_or_default();
                    Message::DiagnosticsLoaded {
                        cache_stats,
                        provider_sync_times,
                    }
                })
            }
            AppEffect::PickNewLibraryFolderDialog => Task::perform(
                async {
                    rfd::AsyncFileDialog::new()
                        .pick_folder()
                        .await
                        .map(|h| h.path().to_path_buf())
                },
                Message::NewLibraryFolderPicked,
            ),
            AppEffect::UninstallFamilies(slugs) => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let library = Arc::clone(&self.library);
                Task::future(async move {
                    let result = library
                        .run(move |access| {
                            let manager = PlatformFontManager::new().ok();
                            let os = manager.as_ref().map(|m| m as &dyn OsFontManager);
                            let (report, snap) = uninstall_families(paths, os, &slugs, |dir| {
                                move_to_trash(dir).map_err(|e| e.to_string())
                            })?;
                            Ok((report, Box::new(access.number(snap))))
                        })
                        .await
                        .and_then(|inner| inner);
                    Message::FamiliesUninstalled(result)
                })
            }
            AppEffect::CollectDroppedFiles => Task::future(async {
                tokio::time::sleep(DROP_INTERVAL).await;
                Message::ImportDropped
            }),
            AppEffect::ImportDroppedPaths(dropped) => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let library = Arc::clone(&self.library);
                Task::future(async move {
                    let imported = library
                        .run(move |access| {
                            let manager = PlatformFontManager::new().ok();
                            let os = manager.as_ref().map(|m| m as &dyn OsFontManager);
                            let snap = import_dropped_paths(paths, os, &dropped)?;
                            Ok(Box::new(access.number(snap)))
                        })
                        .await
                        .and_then(|inner| inner);
                    Message::FontsImported(imported)
                })
            }
            AppEffect::LoadPackage(url) => {
                let loader = self.preview_loader();
                Task::future(async move {
                    let result = match &loader.cache {
                        Some(cache) => cache
                            .get_or_fetch_preview(&url, loader.http.as_ref())
                            .await
                            .map(|_| ())
                            .map_err(|err| err.to_string()),
                        None => Err("there is no folder for previews".to_string()),
                    };
                    Message::PackageLoaded { url, result }
                })
            }
            AppEffect::FindLinkedFonts(link) => {
                let http = Arc::clone(&self.http);
                Task::future(async move {
                    let result = fonts_behind(&link, http.as_ref()).await;
                    let result = result.map_err(|err| err.to_string());
                    Message::LinkedFontsFound { link, result }
                })
            }
            AppEffect::DownloadLinked(fonts) => {
                let http = Arc::clone(&self.http);
                let id = fonts.id().to_string();
                let download = |messages| download_link(*fonts, http, messages);
                let (task, handle) = streaming_task(download).abortable();
                self.link_downloads.insert(id, handle);
                task
            }
            AppEffect::CancelLinked(id) => {
                if let Some(download) = self.link_downloads.remove(&id) {
                    download.abort();
                }
                Task::none()
            }
            AppEffect::ImportLinked { bundle, page } => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let extras = self.state.yafa_state.preferences.nerd_font_extras.clone();
                let library = Arc::clone(&self.library);
                Task::future(async move {
                    let imported = library
                        .run(move |access| {
                            let manager = PlatformFontManager::new().ok();
                            let os = manager.as_ref().map(|m| m as &dyn OsFontManager);
                            let files = bundle.unpacked(&extras).map_err(|e| e.to_string())?;
                            let snap = import_linked_fonts(paths, os, &files, &page)?;
                            Ok(Box::new(access.number(snap)))
                        })
                        .await
                        .and_then(|inner| inner);
                    Message::FontsImported(imported)
                })
            }
            AppEffect::PickImportFilesDialog { allow_woff2 } => Task::future(async move {
                let mut extensions = vec!["ttf", "otf", "ttc", "zip"];
                if allow_woff2 {
                    extensions.push("woff2");
                }
                rfd::AsyncFileDialog::new()
                    .set_title("Import fonts")
                    .add_filter("Fonts and ZIP archives", &extensions)
                    .pick_files()
                    .await
                    .map_or(Message::Noop, |files| {
                        let paths = files.iter().map(|file| file.path().to_path_buf());
                        Message::ImportPathsPicked(paths.collect())
                    })
            }),
            AppEffect::PickImportFolderDialog => Task::future(async {
                rfd::AsyncFileDialog::new()
                    .set_title("Import a folder with fonts")
                    .pick_folder()
                    .await
                    .map_or(Message::Noop, |folder| {
                        Message::ImportPathsPicked(vec![folder.path().to_path_buf()])
                    })
            }),
            AppEffect::CopySystemFamily { slug, name, files } => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let library = Arc::clone(&self.library);
                Task::future(async move {
                    let family = slug.clone();
                    let result = library
                        .run(move |access| {
                            let manager = PlatformFontManager::new().ok();
                            let os = manager.as_ref().map(|m| m as &dyn OsFontManager);
                            let family = InstallFamily {
                                slug: &family,
                                name: &name,
                            };
                            let snap = copy_system_family(paths, os, family, &files)?;
                            Ok(Box::new(access.number(snap)))
                        })
                        .await
                        .and_then(|inner| inner);
                    Message::SystemFontCopied { slug, result }
                })
            }
            AppEffect::MoveSystemFonts(families) => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let library = Arc::clone(&self.library);
                streaming_task(move |messages| async move {
                    let slugs: Vec<String> =
                        families.iter().map(|family| family.slug.clone()).collect();
                    let (moving, inbox) = (slugs.clone(), messages.clone());
                    let mut last = None;
                    let report = move |progress: MoveProgress| {
                        // Small files are faster than the eye.
                        let step = Some(progress.step);
                        let is_due = last.is_none_or(|(at, of): (Instant, _)| {
                            of != step || at.elapsed() >= PROGRESS_INTERVAL
                        });
                        if is_due {
                            last = Some((Instant::now(), step));
                            let slugs = moving.clone();
                            let _ = inbox.send(Message::SystemFontsMoving { slugs, progress });
                        }
                    };
                    let result = library
                        .run(move |access| {
                            let os = PlatformFontManager::new().map_err(|e| e.to_string())?;
                            let (report, snap) = move_system_fonts(
                                paths,
                                &os,
                                &families,
                                move_to_trash,
                                std::thread::sleep,
                                report,
                            )?;
                            Ok((report, Box::new(access.number(snap))))
                        })
                        .await
                        .and_then(|inner| inner);
                    let _ = messages.send(Message::SystemFontsMoved { slugs, result });
                })
            }
            AppEffect::SaveFamilyDetails { slug, details } => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let library = Arc::clone(&self.library);
                Task::future(async move {
                    let family = slug.clone();
                    let result = library
                        .run(move |access| {
                            let manager = PlatformFontManager::new().ok();
                            let os = manager.as_ref().map(|m| m as &dyn OsFontManager);
                            let snap = save_family_details(paths, os, &family, details)?;
                            Ok(Box::new(access.number(snap)))
                        })
                        .await
                        .and_then(|inner| inner);
                    Message::DetailsSaved { slug, result }
                })
            }
            AppEffect::FillMissingDetails(lookups) => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let library = Arc::clone(&self.library);
                Task::future(async move {
                    let result = library
                        .run(move |access| {
                            let manager = PlatformFontManager::new().ok();
                            let os = manager.as_ref().map(|m| m as &dyn OsFontManager);
                            fill_missing_details(paths, os, &lookups)
                                .map(|snap| Box::new(access.number(snap)))
                        })
                        .await;
                    match result {
                        Ok(Some(snap)) => Message::LibraryReloaded(snap),
                        _ => Message::Noop,
                    }
                })
            }
            AppEffect::RediscoverDetails(lookup) => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let library = Arc::clone(&self.library);
                Task::future(async move {
                    let slug = lookup.slug.clone();
                    let result = library
                        .run(move |access| {
                            let manager = PlatformFontManager::new().ok();
                            let os = manager.as_ref().map(|m| m as &dyn OsFontManager);
                            let mut found = rediscover_details(paths, os, &lookup)?;
                            found.snapshot =
                                found.snapshot.map(|snap| Box::new(access.number(*snap)));
                            Ok(found)
                        })
                        .await
                        .and_then(|inner| inner);
                    Message::DetailsRediscovered { slug, result }
                })
            }
            AppEffect::LinkFont { slug, link } => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let library = Arc::clone(&self.library);
                Task::future(async move {
                    let source = link
                        .as_ref()
                        .map(|link| link.offer.provider.display_name().to_string());
                    let family = slug.clone();
                    let result = library
                        .run(move |access| {
                            let manager = PlatformFontManager::new().ok();
                            let os = manager.as_ref().map(|m| m as &dyn OsFontManager);
                            let snap = link_family(paths, os, &family, link.as_deref())?;
                            Ok(Box::new(access.number(snap)))
                        })
                        .await
                        .and_then(|inner| inner);
                    Message::FontLinked {
                        slug,
                        source,
                        result,
                    }
                })
            }
            AppEffect::FindDoubles(fonts) => {
                let ticket = self.doubles_slot.next();
                Task::future(async move {
                    let search = move || find_doubles(&fonts);
                    let found = tokio::task::spawn_blocking(search).await;
                    if !ticket.is_current() {
                        return Message::Noop;
                    }
                    Message::DoublesFound(found.unwrap_or_default())
                })
            }
            AppEffect::CheckAllForUpdates(fonts) => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let http = Arc::clone(&self.http);
                let library = Arc::clone(&self.library);
                Task::future(async move {
                    // Problems with this can wait until the next start.
                    match check_all_fonts(paths, fonts, &http, library).await {
                        Ok(Some(snap)) => Message::LibraryReloaded(Box::new(snap)),
                        _ => Message::Noop,
                    }
                })
            }
            AppEffect::CheckForUpdate(font) => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let http = Arc::clone(&self.http);
                let library = Arc::clone(&self.library);
                Task::future(async move {
                    let slug = font.slug.clone();
                    let result = check_fonts(paths, vec![font], &http, library).await;
                    let result = result.and_then(|(snapshot, answers)| {
                        let status = answers.into_iter().next();
                        Ok(UpdateCheck {
                            snapshot: snapshot.map(Box::new),
                            status: status.ok_or("it comes from another source now")?,
                        })
                    });
                    Message::UpdateChecked { slug, result }
                })
            }
            AppEffect::CheckAppVersion { is_asked } => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let http = Arc::clone(&self.http);
                Task::future(async move {
                    let result = check_app_version(paths.cache_db, is_asked, &http).await;
                    Message::AppVersionChecked { is_asked, result }
                })
            }
            AppEffect::CopyToClipboard(text) => iced::clipboard::write(text),
            AppEffect::ResolveCollisions { items, policy } => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let library = Arc::clone(&self.library);
                let batch: Vec<(PathBuf, bool)> = items
                    .into_iter()
                    .map(|item| (item.collision.incoming_source, item.settle_in_place))
                    .collect();
                Task::future(async move {
                    let loaded = library
                        .run(move |access| {
                            let manager = PlatformFontManager::new().ok();
                            let os = manager.as_ref().map(|m| m as &dyn OsFontManager);
                            let snap = resolve_collisions(paths, os, &batch, policy, &|file| {
                                move_to_trash(file).map_err(|err| err.to_string())
                            })?;
                            Ok(access.number(snap))
                        })
                        .await
                        .and_then(|inner| inner);
                    library_message(loaded)
                })
            }
            AppEffect::SaveWindowGeometry(geom) => {
                save_config_soon(&self.window_save_seq, move |cfg| cfg.window = Some(geom))
            }
            AppEffect::CheckMaximized => match self.window {
                Some(id) => {
                    window::is_maximized(id).map(|maximized| Message::WindowPlaced { maximized })
                }
                None => Task::none(),
            },
            AppEffect::SaveAppearance(appearance) => {
                save_config_soon(&self.appearance_save_seq, move |cfg| {
                    cfg.appearance = appearance;
                })
            }
            AppEffect::SaveLayouts(layouts) => {
                save_config_soon(&self.layouts_save_seq, move |cfg| cfg.layouts = layouts)
            }
            AppEffect::SaveStartView(view) => {
                save_config_soon(&self.start_view_save_seq, move |cfg| cfg.start_view = view)
            }
            AppEffect::SaveAppUpdates(updates) => {
                save_config_soon(&self.app_updates_save_seq, move |cfg| {
                    cfg.app_updates = updates;
                })
            }
            AppEffect::SaveWatchDownloads(is_on) => {
                save_config_soon(&self.watch_downloads_save_seq, move |cfg| {
                    cfg.watch_downloads = is_on;
                })
            }
            AppEffect::ShowIcon(icon) => match self.window {
                Some(id) => show_icon(id, icon),
                None => Task::none(),
            },
            AppEffect::ScrollToTop => operation::scroll_to(
                self.scrollable_id.clone(),
                AbsoluteOffset {
                    x: Some(0.0),
                    y: Some(0.0),
                },
            ),
            AppEffect::ScrollToY(y) => operation::scroll_to(
                self.scrollable_id.clone(),
                AbsoluteOffset {
                    x: Some(0.0),
                    y: Some(y.max(0.0)),
                },
            ),
            AppEffect::UndoUnlessTyping => {
                operate(focusable::count()).map(|fields| match fields.focused {
                    Some(_) => Message::Noop,
                    None => Message::UndoLast,
                })
            }
            AppEffect::Unfocus => operate(focusable::unfocus::<()>()).discard(),
            AppEffect::FocusSearchInput => operation::focus(self.search_input_id.clone()),
            AppEffect::FocusCardPreviewInput => focus_and_select(&self.card_preview_input_id),
            AppEffect::FocusLinkInput => focus_and_select(&LINK_INPUT_ID),
            AppEffect::FocusRenameInput => focus_and_select(&RENAME_INPUT_ID),
            AppEffect::FocusBatchTagInput => focus_and_select(&BATCH_TAG_INPUT_ID),
        }
    }
}

impl YafaApp {
    /// Tells the watcher where to look, and which files the user already knows about.
    fn update_watch(&self) {
        let mut watch = WatchState::lock(&self.watch);
        if watch.paths != self.state.paths {
            watch.paths = self.state.paths.clone();
            watch.watcher = DebouncedWatcher::default();
            watch.generation = watch.generation.wrapping_add(1);
        }
        let pending = self.state.pending_collisions.iter();
        let undecided = pending.map(|c| &c.collision.incoming_source);
        let new_ignored: HashSet<PathBuf> = undecided
            .chain(&self.state.snoozed_collisions)
            .cloned()
            .collect();
        if watch.ignored != new_ignored {
            watch.ignored = new_ignored;
            watch.generation = watch.generation.wrapping_add(1);
        }
    }

    /// What yafa changed itself is no news to it.
    fn accept_own_changes(&self, accept: fn(&Mutex<WatchState>)) -> Task<Message> {
        let watch = Arc::clone(&self.watch);
        Task::future(async move {
            let _ = tokio::task::spawn_blocking(move || accept(&watch)).await;
        })
        .discard()
    }

    /// Opens the library again in the background and shows the result.
    fn library_task(
        &self,
        load: impl FnOnce(YafaPaths, Option<&dyn OsFontManager>) -> LibrarySnapshot + Send + 'static,
    ) -> Task<Message> {
        let Some(paths) = self.state.paths.clone() else {
            return Task::none();
        };
        let library = Arc::clone(&self.library);
        Task::future(async move {
            let loaded = library.run(move |access| {
                let manager = PlatformFontManager::new().ok();
                let os = manager.as_ref().map(|m| m as &dyn OsFontManager);
                access.number(load(paths, os))
            });
            library_message(loaded.await)
        })
    }

    fn save_task(&self, sync_fonts: bool) -> Task<Message> {
        let Some(paths) = self.state.paths.clone() else {
            return Task::none();
        };
        let edits = self.state.edits.unsaved().to_vec();
        let sync_number = sync_fonts.then(|| self.library.next_sync());
        let library = Arc::clone(&self.library);
        Task::future(async move {
            library
                .run(move |access| access.save(&paths, &edits, sync_number))
                .await
                .unwrap_or_else(Message::SyncFailed)
        })
    }

    /// Renders `font` in the background, for the place that `ticket` belongs to. A failure is
    /// reported once for the font itself, so every place that shows it can say so.
    fn render_task(
        &self,
        ticket: RenderTicket,
        font: PreviewFont,
        request: impl FnOnce(&Path) -> RenderRequest + Send + 'static,
        rendered: impl FnOnce(PreviewFont, Arc<RenderedSpecimen>) -> Message + Send + 'static,
    ) -> Task<Message> {
        self.render_all_task(
            ticket,
            font,
            |path| vec![request(path)],
            |font, mut specimens| rendered(font, specimens.remove(0)),
        )
    }

    /// Like [`Self::render_task`] for several images that belong together.
    fn render_all_task(
        &self,
        ticket: RenderTicket,
        font: PreviewFont,
        requests: impl FnOnce(&Path) -> Vec<RenderRequest> + Send + 'static,
        rendered: impl FnOnce(PreviewFont, Vec<Arc<RenderedSpecimen>>) -> Message + Send + 'static,
    ) -> Task<Message> {
        let loader = self.preview_loader();
        Task::future(async move {
            if !ticket.is_current() {
                return None;
            }
            let Some(path) = loader.font_path(&font).await else {
                return ticket.is_current().then_some(Message::PreviewFailed(font));
            };
            let turn = ticket.wait().await?;
            let result = loader.render_all(&font, path, requests).await;
            if !turn.is_current() {
                return None;
            }
            Some(match result {
                Some(specimens) => rendered(font, specimens),
                None => Message::PreviewFailed(font),
            })
        })
        .then(|msg| msg.map_or_else(Task::none, Task::done))
    }
}

/// Changes the icon in the title bar and the taskbar.
fn show_icon(id: window::Id, icon: AppIcon) -> Task<Message> {
    let Some(small) = window_icon(icon) else {
        return Task::none();
    };
    // iced leaves out the icon that Windows shows in the taskbar.
    let taskbar = with_handle(id, move |handle| {
        if let Some(pixels) = window_pixels(icon) {
            // SAFETY: iced lends the window for the time of this call.
            unsafe {
                yafa_os::set_taskbar_icon(handle, &pixels.rgba, pixels.width, pixels.height);
            }
        }
    });
    window::set_icon(id, small).chain(taskbar)
}

/// Runs `work` in the background. Messages arrive in the order it sends them.
fn streaming_task<F>(work: impl FnOnce(mpsc::UnboundedSender<Message>) -> F) -> Task<Message>
where
    F: Future<Output = ()> + Send + 'static,
{
    let (messages, mut inbox) = mpsc::unbounded_channel();
    Task::batch([
        Task::future(work(messages)).discard(),
        Task::stream(iced::futures::stream::poll_fn(move |cx| {
            inbox.poll_recv(cx)
        })),
    ])
}

/// Downloads fonts from a link and tells how far it is. Stops when it is dropped.
async fn download_link(
    fonts: LinkedFonts,
    http: Arc<ReqwestHttpClient>,
    messages: mpsc::UnboundedSender<Message>,
) {
    let (progress, mut latest) = watch::channel(DownloadProgress::default());
    let report = async {
        // Ends with the download, which owns the sender.
        while latest.changed().await.is_ok() {
            let _ = messages.send(Message::LinkedProgress {
                id: fonts.id().to_string(),
                progress: *latest.borrow_and_update(),
            });
            tokio::time::sleep(PROGRESS_INTERVAL).await;
        }
        std::future::pending::<()>().await;
    };
    let on_progress = move |now: DownloadProgress| {
        let _ = progress.send(now);
    };
    let result = tokio::select! {
        result = download_linked(&fonts, http.as_ref(), &on_progress) => result,
        () = report => unreachable!("progress reports never finish first"),
    };
    let result = result.map(Arc::new).map_err(|err| err.to_string());
    let _ = messages.send(Message::LinkedDownloaded {
        fonts: Box::new(fonts),
        result,
    });
}

fn library_message(loaded: Result<LibrarySnapshot, String>) -> Message {
    match loaded {
        Ok(snapshot) => Message::LibraryReloaded(Box::new(snapshot)),
        Err(problem) => Message::SyncFailed(problem),
    }
}

/// Lets one task at a time work with `yafa.toml`, the library folder and the active OS fonts,
/// in the order they were started.
#[derive(Default)]
struct LibraryAccess {
    turn: Arc<tokio::sync::Mutex<()>>,
    /// Newest edit that is in `yafa.toml`.
    saved_revision: AtomicU64,
    snapshots: AtomicU64,
    syncs: AtomicU64,
    /// The library that is open, or is going to be.
    root: Mutex<Option<PathBuf>>,
}

impl LibraryAccess {
    fn open(&self, root: &Path) {
        *self.root.lock().unwrap_or_else(|e| e.into_inner()) = Some(root.to_path_buf());
    }

    fn is_open(&self, root: &Path) -> bool {
        let open = self.root.lock().unwrap_or_else(|e| e.into_inner());
        open.as_deref().is_none_or(|open| open == root)
    }

    async fn run<T: Send + 'static>(
        self: Arc<Self>,
        work: impl FnOnce(&Self) -> T + Send + 'static,
    ) -> Result<T, String> {
        let turn = Arc::clone(&self.turn).lock_owned().await;
        tokio::task::spawn_blocking(move || {
            let _turn = turn;
            work(&self)
        })
        .await
        .map_err(|_| "Yafa ran into an internal error. Restart it to be safe.".to_string())
    }

    /// Marks what `snapshot` contains, so the app can tell what is newer.
    fn number(&self, mut snapshot: LibrarySnapshot) -> LibrarySnapshot {
        snapshot.saved_revision = self.saved_revision.load(Ordering::Relaxed);
        snapshot.sequence = self.snapshots.fetch_add(1, Ordering::Relaxed) + 1;
        snapshot
    }

    fn next_sync(&self) -> u64 {
        self.syncs.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Saves `edits`, then updates the OS fonts unless a newer request is going to do that.
    fn save(&self, paths: &YafaPaths, edits: &[StateEdit], sync_number: Option<u64>) -> Message {
        let mut revision = self.saved_revision.load(Ordering::Relaxed);
        let state = match save_edits(paths, edits, revision) {
            Ok(state) => state,
            Err(problem) => return Message::SyncFailed(problem),
        };
        if let Some(newest) = edits.last() {
            revision = revision.max(newest.revision);
            self.saved_revision.store(revision, Ordering::Relaxed);
        }
        let is_newest = |number| number == self.syncs.load(Ordering::Relaxed);
        let problem = sync_number
            .filter(|number| is_newest(*number))
            .and_then(|_| update_os_fonts(paths, &state).err());
        Message::StateSaved { revision, problem }
    }
}

fn update_os_fonts(paths: &YafaPaths, state: &YafaState) -> Result<(), String> {
    let db = CacheDb::open(&paths.cache_db).map_err(|e| format!("Failed to open cache DB: {e}"))?;
    let manager = PlatformFontManager::new().map_err(|e| format!("OS font manager error: {e}"))?;
    let report = sync_active_fonts(&manager, paths, &db, state)
        .map_err(|e| format!("OS font sync failed: {e}"))?;
    match report.failure_summary() {
        Some(problem) => Err(format!("Activation failed for {problem}")),
        None => Ok(()),
    }
}

/// A place that shows one rendered text at a time, such as the overview. While a slider moves,
/// requests come faster than they can be rendered: only the newest one waiting is rendered,
/// and an older image never replaces a newer one.
#[derive(Default)]
struct RenderSlot {
    newest: Arc<AtomicU64>,
    turn: Arc<tokio::sync::Mutex<()>>,
}

struct RenderTicket {
    number: u64,
    newest: Arc<AtomicU64>,
    turn: Arc<tokio::sync::Mutex<()>>,
}

impl RenderSlot {
    fn next(&self) -> RenderTicket {
        RenderTicket {
            number: self.newest.fetch_add(1, Ordering::Relaxed) + 1,
            newest: Arc::clone(&self.newest),
            turn: Arc::clone(&self.turn),
        }
    }
}

struct RenderTurn {
    number: u64,
    newest: Arc<AtomicU64>,
    _guard: tokio::sync::OwnedMutexGuard<()>,
}

impl RenderTurn {
    fn is_current(&self) -> bool {
        self.number == self.newest.load(Ordering::Relaxed)
    }
}

impl RenderTicket {
    fn is_current(&self) -> bool {
        self.number == self.newest.load(Ordering::Relaxed)
    }

    /// Waits until the slot is free. Returns `None` if there is a newer request by then.
    async fn wait(self) -> Option<RenderTurn> {
        let guard = self.turn.lock_owned().await;
        (self.number == self.newest.load(Ordering::Relaxed)).then_some(RenderTurn {
            number: self.number,
            newest: self.newest,
            _guard: guard,
        })
    }
}

/// Identifies a font file in the renderer's caches.
///
/// Local files include their modification time so replacing a file in-place invalidates cached
/// renders. Online preview cache files are content-addressed by URL and have their mtime touched
/// for LRU, so omitting mtime prevents spurious 100% cache misses in `FontRenderer`.
fn font_key_for(font: &PreviewFont, path: &Path) -> String {
    match font {
        PreviewFont::Online(_) => {
            let size = std::fs::metadata(path).ok().map_or(0, |m| m.len());
            format!("online:{}|{size}", path.to_string_lossy())
        }
        PreviewFont::Local { .. } => {
            let version = std::fs::metadata(path).ok().map(|meta| {
                let modified = meta.modified().ok();
                let modified = modified.and_then(|at| at.duration_since(UNIX_EPOCH).ok());
                (meta.len(), modified.unwrap_or_default().as_nanos())
            });
            let (size, modified) = version.unwrap_or_default();
            format!("{}|{size}|{modified}", path.to_string_lossy())
        }
    }
}

/// Reads the file's details, so it belongs on a background thread.
fn render_request(
    font: &PreviewFont,
    path: &Path,
    text: String,
    font_size_px: f32,
) -> RenderRequest {
    RenderRequest::new(font_key_for(font, path), text, font_size_px)
        .with_face_index(font.face_index())
}

fn bitmap(specimen: &RenderedSpecimen, scale: f32) -> SpecimenBitmap {
    SpecimenBitmap {
        width: specimen.width,
        height: specimen.height,
        rgba: specimen.rgba.clone(),
        scale,
    }
}

/// Identity stamp of a cached card specimen so `show_bitmaps` skips rebuilding GPU handles
/// when an incoming stale render was rejected.
#[derive(Clone, Copy, PartialEq, Eq)]
struct BitmapStamp {
    ptr: *const u8,
    len: usize,
    epoch: u64,
}

impl BitmapStamp {
    fn of(specimen: &crate::state::CardSpecimen) -> Self {
        Self {
            ptr: specimen.bitmap.rgba.as_ptr(),
            len: specimen.bitmap.rgba.len(),
            epoch: specimen.epoch,
        }
    }
}

/// The image of a bitmap in the state. It is only made anew when the bitmap is another one,
/// because every image is uploaded to the graphics card.
#[derive(Default)]
struct ShownBitmap(Option<(SpecimenBitmap, Picture)>);

impl ShownBitmap {
    fn show(&mut self, bitmap: Option<&SpecimenBitmap>) {
        // As long as the old pixels are kept, nothing else can be stored in their place.
        let is_same = match (&self.0, bitmap) {
            (Some((old, _)), Some(new)) => {
                old.rgba.as_ptr() == new.rgba.as_ptr()
                    && old.rgba.len() == new.rgba.len()
                    && old.width == new.width
                    && old.height == new.height
                    && old.scale.to_bits() == new.scale.to_bits()
            }
            (None, None) => true,
            _ => false,
        };
        if !is_same {
            self.0 = bitmap.map(|bitmap| (bitmap.clone(), Picture::new(bitmap)));
        }
    }

    fn picture(&self) -> Option<&Picture> {
        self.0.as_ref().map(|(_, picture)| picture)
    }
}

fn show_all<'a>(
    shown: &mut Vec<ShownBitmap>,
    bitmaps: impl ExactSizeIterator<Item = &'a SpecimenBitmap>,
) {
    shown.resize_with(bitmaps.len(), ShownBitmap::default);
    for (shown, bitmap) in shown.iter_mut().zip(bitmaps) {
        shown.show(Some(bitmap));
    }
}

fn pictures(shown: &[ShownBitmap]) -> Vec<&Picture> {
    shown.iter().filter_map(ShownBitmap::picture).collect()
}

fn focus_and_select(input: &Id) -> Task<Message> {
    operation::focus(input.clone()).chain(operation::select_all(input.clone()))
}

/// What the watcher looks at. The app keeps it up to date.
#[derive(Default)]
struct WatchState {
    paths: Option<YafaPaths>,
    /// Files the user already has been asked about.
    ignored: HashSet<PathBuf>,
    watcher: DebouncedWatcher,
    /// Bumped whenever paths change or an authoritative `accept` lands so older in-flight
    /// scans never overwrite a newer baseline.
    generation: u64,
}

impl WatchState {
    fn lock(watch: &Mutex<Self>) -> std::sync::MutexGuard<'_, Self> {
        watch.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn accept_state_file(watch: &Mutex<Self>) {
        let paths = { Self::lock(watch).paths.clone() };
        let Some(paths) = paths else {
            return;
        };
        let stamp = crate::watcher::state_file_stamp(&paths);
        let mut watch = Self::lock(watch);
        if watch.paths.as_ref() == Some(&paths) {
            watch.watcher.accept_state_stamp(stamp);
        }
    }

    /// Whether something has changed since the last time.
    fn poll(watch: &Mutex<Self>) -> bool {
        let look = Self::lock(watch).watcher.next_scan();
        Self::scan_with(watch, look, false, DebouncedWatcher::poll).unwrap_or(false)
    }

    fn scan<T>(
        watch: &Mutex<Self>,
        found: impl FnOnce(&mut DebouncedWatcher, WatchFingerprint) -> T,
    ) -> Option<T> {
        Self::scan_with(watch, WatchFingerprint::scan, true, found)
    }

    /// Looks at the library and hands the result to the watcher. The interface needs the lock
    /// too, so it is not held while waiting for the disk.
    fn scan_with<T>(
        watch: &Mutex<Self>,
        look: impl FnOnce(&YafaPaths, &HashSet<PathBuf>) -> WatchFingerprint,
        bump_generation: bool,
        found: impl FnOnce(&mut DebouncedWatcher, WatchFingerprint) -> T,
    ) -> Option<T> {
        let (paths, ignored, start_gen) = {
            let watch = Self::lock(watch);
            (
                watch.paths.clone()?,
                watch.ignored.clone(),
                watch.generation,
            )
        };
        let now = look(&paths, &ignored);
        let mut watch = Self::lock(watch);
        // Reject scans started before a library switch, ignored-set update, or newer accept.
        let is_current = watch.paths.as_ref() == Some(&paths)
            && watch.ignored == ignored
            && watch.generation == start_gen;
        if !is_current {
            return None;
        }
        if bump_generation {
            watch.generation = watch.generation.wrapping_add(1);
        }
        Some(found(&mut watch.watcher, now))
    }
}

/// Reports when someone else has changed the library.
struct LibraryWatch {
    root: Option<PathBuf>,
    state: Arc<Mutex<WatchState>>,
    library: Arc<LibraryAccess>,
}

impl Hash for LibraryWatch {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.root.hash(state);
    }
}

impl LibraryWatch {
    fn changes(&self) -> impl Stream<Item = Message> + use<> {
        let (watch, library) = (Arc::clone(&self.state), Arc::clone(&self.library));
        iced::stream::channel(1, async move |mut messages| {
            loop {
                tokio::time::sleep(WATCH_INTERVAL).await;
                // While yafa works on the library itself, everything is in motion.
                let Ok(turn) = Arc::clone(&library.turn).try_lock_owned() else {
                    continue;
                };
                let watch = Arc::clone(&watch);
                let poll = move || {
                    let _turn = turn;
                    WatchState::poll(&watch)
                };
                if tokio::task::spawn_blocking(poll).await.unwrap_or(false) {
                    let _ = messages.send(Message::LibraryFilesChanged).await;
                }
            }
        })
    }
}

/// Reports when fonts were installed or removed without yafa.
struct SystemFontsWatch(Arc<LibraryAccess>);

impl Hash for SystemFontsWatch {
    /// There is only one.
    fn hash<H: Hasher>(&self, _state: &mut H) {}
}

impl SystemFontsWatch {
    fn changes(&self) -> impl Stream<Item = Message> + use<> {
        let library = Arc::clone(&self.0);
        let look = || PlatformFontManager::new().ok()?.system_fonts_stamp();
        iced::stream::channel(1, async move |mut messages| {
            let look = async || tokio::task::spawn_blocking(look).await.ok().flatten();
            let mut known = look().await;
            let mut last = known;
            loop {
                tokio::time::sleep(SYSTEM_WATCH_INTERVAL).await;
                // Moving fonts to the library changes the system as well.
                if library.turn.try_lock().is_err() {
                    continue;
                }
                let now = look().await;
                // An installer adds its fonts one by one, so it is done once nothing changes.
                let is_settled = now == last;
                last = now;
                if is_settled && now.is_some() && now != known {
                    known = now;
                    let _ = messages.send(Message::SystemFontsChanged).await;
                }
            }
        })
    }
}

/// Reports fonts that land in the downloads folder from now on.
fn new_downloads() -> impl Stream<Item = Message> {
    iced::stream::channel(1, async move |mut messages| {
        let mut downloads = Downloads::default();
        loop {
            let look = move || {
                let folder = downloads_folder();
                let found = folder.map(|folder| downloads.look(&folder));
                (downloads, found.unwrap_or_default())
            };
            let Ok((looked, found)) = tokio::task::spawn_blocking(look).await else {
                return;
            };
            downloads = looked;
            if !found.is_empty() {
                let _ = messages.send(Message::FontsDownloaded(found)).await;
            }
            tokio::time::sleep(DOWNLOADS_WATCH_INTERVAL).await;
        }
    })
}

/// Finds, downloads and renders preview fonts off the UI thread.
#[derive(Clone)]
struct PreviewLoader {
    renderer: Arc<FontRenderer>,
    http: Arc<ReqwestHttpClient>,
    cache: Option<PreviewCache>,
}

impl PreviewLoader {
    async fn font_path(&self, font: &PreviewFont) -> Option<PathBuf> {
        match font {
            PreviewFont::Local { path, .. } => Some(path.clone()),
            PreviewFont::Online(url) => self
                .cache
                .as_ref()?
                .get_or_fetch_preview(url, self.http.as_ref())
                .await
                .ok(),
        }
    }

    async fn render(
        &self,
        font: &PreviewFont,
        path: PathBuf,
        request: impl FnOnce(&Path) -> RenderRequest + Send + 'static,
    ) -> Option<Arc<RenderedSpecimen>> {
        let mut specimens = self
            .render_all(font, path, |path| vec![request(path)])
            .await?;
        Some(specimens.remove(0))
    }

    /// An image for each request, or nothing if the font can't be rendered.
    async fn render_all(
        &self,
        font: &PreviewFont,
        path: PathBuf,
        requests: impl FnOnce(&Path) -> Vec<RenderRequest> + Send + 'static,
    ) -> Option<Vec<Arc<RenderedSpecimen>>> {
        let loader = self.clone();
        let font = font.clone();
        tokio::task::spawn_blocking(move || {
            let render =
                |request: RenderRequest| match loader.renderer.render_from_path(&path, &request) {
                    Ok(specimen) => Some(specimen),
                    Err(_) => {
                        // A damaged download must not stay in the cache.
                        if let (PreviewFont::Online(url), Some(cache)) = (&font, &loader.cache) {
                            cache.forget_preview(url);
                            loader.renderer.evict_font(&request.font_key);
                        }
                        None
                    }
                };
            requests(&path).into_iter().map(render).collect()
        })
        .await
        .ok()
        .flatten()
    }
}

fn all_providers() -> Vec<Arc<dyn FontProvider>> {
    vec![
        Arc::new(GoogleFontsProvider::new()),
        Arc::new(FontshareProvider::new()),
        Arc::new(FontsourceProvider::new()),
        Arc::new(NerdFontsProvider::new()),
        Arc::new(FontSquirrelProvider::new()),
        Arc::new(FontLibraryProvider::new()),
        Arc::new(IndieFoundriesProvider::new()),
    ]
}

/// Loads the font lists of `providers` at the same time and returns the merged catalog.
async fn sync_catalog(
    providers: Vec<Arc<dyn FontProvider>>,
    only_outdated: bool,
    paths: YafaPaths,
    yafa_state: YafaState,
    http: Arc<ReqwestHttpClient>,
) -> Result<CatalogSyncResult, String> {
    // The database is not kept open while waiting for the network.
    let cache_db = paths.cache_db.clone();
    let ids: Vec<&'static str> = providers.iter().map(|p| p.id()).collect();
    let mut last_syncs = tokio::task::spawn_blocking(move || {
        let db = CacheDb::open(&cache_db).map_err(|e| e.to_string())?;
        let states = ids
            .into_iter()
            .filter_map(|id| Some((id, db.get_provider_sync_state(id).ok()??)));
        Ok::<_, String>(states.collect::<HashMap<_, _>>())
    })
    .await
    .map_err(|e| e.to_string())??;

    let now = unix_now_secs();
    let mut requests = tokio::task::JoinSet::new();
    let mut attempted = BTreeSet::new();
    for provider in providers {
        let id = provider.id();
        let last_sync = last_syncs.remove(id);
        if only_outdated
            && last_sync.as_ref().is_some_and(|sync| {
                now.saturating_sub(sync.last_synced_at) < DEFAULT_CATALOG_TTL_SECS
            })
        {
            continue;
        }
        attempted.insert(id.to_string());
        let (if_none_match, if_modified_since) = last_sync
            .map(|sync| (sync.etag, sync.last_modified))
            .unwrap_or_default();
        let headers = HttpRequestHeaders {
            if_none_match,
            if_modified_since,
        };
        let http = Arc::clone(&http);
        requests.spawn(async move {
            let result = provider.fetch_catalog(http.as_ref(), &headers).await;
            (id, headers, result)
        });
    }
    if attempted.is_empty() {
        return Ok(CatalogSyncResult {
            families: Vec::new(),
            attempted,
            failures: Vec::new(),
        });
    }
    let fetched = requests.join_all().await;

    tokio::task::spawn_blocking(move || {
        let mut db = CacheDb::open(&paths.cache_db).map_err(|e| e.to_string())?;
        let mut failures = Vec::new();
        for (id, headers, result) in fetched {
            let saved = result
                .and_then(|new| commit_provider_fetch_result(&mut db, id, &headers, new, now));
            if let Err(err) = saved {
                failures.push(ProviderFailure {
                    provider_id: id.to_string(),
                    reason: err.to_string(),
                });
            }
        }
        Ok(CatalogSyncResult {
            families: load_catalog(&db, &paths, &yafa_state)?,
            attempted,
            failures,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

fn load_catalog(
    db: &CacheDb,
    paths: &YafaPaths,
    state: &YafaState,
) -> Result<Vec<MergedCatalogFamily>, String> {
    let mut families = load_merged_catalog(db, state).map_err(|e| e.to_string())?;
    // Only looks for files, so the size limit doesn't matter.
    PreviewCache::new(paths.preview_cache_dir.clone(), u64::MAX).add_known_previews(&mut families);
    Ok(families)
}

/// The time of the last [`check_all_fonts`] is kept among those of the catalogs.
const UPDATE_CHECK_ID: &str = "font_updates";
const UPDATE_CHECK_INTERVAL_SECS: i64 = 24 * 60 * 60;

fn unix_now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Asks the sources of `fonts` for new versions. Returns their answers, and the library if they
/// have changed anything.
async fn check_fonts(
    paths: YafaPaths,
    fonts: Vec<InstalledVersion>,
    http: &ReqwestHttpClient,
    library: Arc<LibraryAccess>,
) -> Result<(Option<LibrarySnapshot>, Vec<UpdateStatus>), String> {
    let at = paths.clone();
    let fonts = tokio::task::spawn_blocking(move || read_versions(&at, fonts))
        .await
        .map_err(|e| e.to_string())?;
    let answers = check_for_updates(&fonts, http).await;
    let work = move |access: &LibraryAccess| {
        // Another library may have been opened while the sources were asked.
        if !access.is_open(&paths.root) {
            return Err("This library is not open anymore.".to_string());
        }
        let manager = PlatformFontManager::new().ok();
        let os = manager.as_ref().map(|m| m as &dyn OsFontManager);
        let snap = save_update_checks(paths, os, &fonts, &answers)?;
        Ok((snap.map(|snap| access.number(snap)), answers))
    };
    library.run(work).await.and_then(|result| result)
}

/// Like [`check_fonts`], unless that was done today already.
async fn check_all_fonts(
    paths: YafaPaths,
    fonts: Vec<InstalledVersion>,
    http: &ReqwestHttpClient,
    library: Arc<LibraryAccess>,
) -> Result<Option<LibrarySnapshot>, String> {
    let cache_db = paths.cache_db.clone();
    let last = tokio::task::spawn_blocking(move || {
        let db = CacheDb::open(&cache_db).map_err(|e| e.to_string())?;
        let last = db.get_provider_sync_state(UPDATE_CHECK_ID);
        last.map_err(|e| e.to_string())
    });
    let last = last.await.map_err(|e| e.to_string())??;
    let now = unix_now_secs();
    if last
        .is_some_and(|last| (0..UPDATE_CHECK_INTERVAL_SECS).contains(&(now - last.last_synced_at)))
    {
        return Ok(None);
    }
    let cache_db = paths.cache_db.clone();
    let (snapshot, answers) = check_fonts(paths, fonts, http, library).await?;
    // Without a connection, the next start tries again.
    let is_offline = answers
        .iter()
        .all(|answer| matches!(answer, UpdateStatus::Failed(_)));
    if !is_offline {
        let saved = tokio::task::spawn_blocking(move || {
            let mut db = CacheDb::open(&cache_db).ok()?;
            let time = ProviderSyncState {
                provider: UPDATE_CHECK_ID.to_string(),
                etag: None,
                last_modified: None,
                last_synced_at: now,
            };
            db.upsert_provider_sync_state(&time).ok()
        });
        // Otherwise the sources are just asked more often.
        let _ = saved.await;
    }
    Ok(snapshot)
}

/// The version found last is kept among the times of the catalogs, in place of the `etag`.
const APP_VERSION_ID: &str = "yafa_release";

/// Asks GitHub for the newest version of Yafa, unless that was done today and nobody `is_asked`.
async fn check_app_version(
    cache_db: PathBuf,
    is_asked: bool,
    http: &ReqwestHttpClient,
) -> Result<AppVersion, String> {
    let at = cache_db.clone();
    let last = tokio::task::spawn_blocking(move || {
        let db = CacheDb::open(&at).ok()?;
        db.get_provider_sync_state(APP_VERSION_ID).ok()?
    });
    let last = last.await.ok().flatten();
    let now = unix_now_secs();
    if let Some(last) = last
        && !is_asked
        && (0..UPDATE_CHECK_INTERVAL_SECS).contains(&(now - last.last_synced_at))
        && let Some(version) = last.etag.as_deref().and_then(AppVersion::parse)
    {
        return Ok(version);
    }
    let version = newest_release(env!("CARGO_PKG_REPOSITORY"), http)
        .await
        .map_err(|e| e.to_string())?;
    let _ = tokio::task::spawn_blocking(move || {
        let found = ProviderSyncState {
            provider: APP_VERSION_ID.to_string(),
            etag: Some(version.to_string()),
            last_modified: None,
            last_synced_at: now,
        };
        let mut db = CacheDb::open(&cache_db).ok()?;
        db.upsert_provider_sync_state(&found).ok()
    })
    .await;
    Ok(version)
}

/// Everything one install needs, so it can run on its own.
struct InstallTask {
    slug: String,
    name: String,
    offer: FontSourceOffer,
    rebuild: Option<Rebuild>,
    activate: bool,
    format_preference: FormatPreference,
    nerd_font_extras: BTreeSet<NerdFontVariant>,
    paths: YafaPaths,
    http: Arc<ReqwestHttpClient>,
    /// Limits how many downloads run at once.
    turn: Arc<Semaphore>,
    library: Arc<LibraryAccess>,
    /// Off in tests, which must not change the fonts or the recycle bin of the machine they
    /// run on.
    touch_os_fonts: bool,
    cancel: Arc<Notify>,
}

impl InstallTask {
    fn request(&self) -> InstallRequest<'_> {
        InstallRequest {
            offer: &self.offer,
            family: InstallFamily {
                slug: &self.slug,
                name: &self.name,
            },
            format_preference: self.format_preference,
            nerd_font_extras: &self.nerd_font_extras,
        }
    }

    async fn run(self, messages: mpsc::UnboundedSender<Message>) {
        let slug = self.slug.clone();
        // Only the download can be cancelled. Dropping it removes its temporary files.
        let downloaded = tokio::select! {
            biased;
            () = self.cancel.notified() => None,
            result = self.download(&messages) => Some(result),
        };
        let end = match downloaded {
            None => InstallEnd::Cancelled,
            Some(Err(reason)) => InstallEnd::Failed(reason),
            Some(Ok((bundle, version))) => {
                let _ = messages.send(Message::InstallSaving(slug.clone()));
                let library = Arc::clone(&self.library);
                let saved = library.run(move |access| {
                    let (outcome, snapshot) = self.save(&bundle, version.as_deref())?;
                    Ok((outcome, access.number(snapshot)))
                });
                match saved.await.and_then(|result| result) {
                    Ok((outcome, snapshot)) => {
                        let _ = messages.send(Message::LibraryReloaded(Box::new(snapshot)));
                        InstallEnd::Done(outcome)
                    }
                    Err(reason) => InstallEnd::Failed(reason),
                }
            }
        };
        let _ = messages.send(Message::InstallFinished { slug, end });
    }

    async fn download(
        &self,
        messages: &mpsc::UnboundedSender<Message>,
    ) -> Result<(DownloadedBundle, Option<String>), String> {
        let _permit = self.turn.acquire().await;
        let (progress, mut latest) = watch::channel(DownloadProgress::default());
        let report = async {
            // Ends with the download, which owns the sender.
            while latest.changed().await.is_ok() {
                let _ = messages.send(Message::InstallProgress {
                    slug: self.slug.clone(),
                    progress: *latest.borrow_and_update(),
                });
                tokio::time::sleep(PROGRESS_INTERVAL).await;
            }
            std::future::pending::<()>().await;
        };
        let request = self.request();
        let on_progress = move |now: DownloadProgress| {
            let _ = progress.send(now);
        };
        let bundle = tokio::select! {
            result = download_offer_bundle(&request, self.http.as_ref(), &on_progress) => {
                result.map_err(|e| e.to_string())?
            }
            () = report => unreachable!("progress reports never finish first"),
        };
        let version = upstream_version(&self.offer, self.http.as_ref()).await;
        Ok((bundle, version))
    }

    /// Adds the files to the library, activates them if wanted and reads the library again.
    fn save(
        &self,
        bundle: &DownloadedBundle,
        version: Option<&str>,
    ) -> Result<(InstallOutcome, LibrarySnapshot), String> {
        let paths = &self.paths;
        if let Some(rebuild) = self.rebuild {
            return self.replace_files(rebuild, bundle, version);
        }
        // Never install on top of a state that can't be read and saved.
        let mut state =
            open_library_state(paths, true).map_err(|p| describe_problem(&p).0.to_string())?;
        let before = state.clone();
        let report = {
            let db = CacheDb::open(&paths.cache_db).map_err(|e| e.to_string())?;
            let report = ingest_downloaded_bundle(bundle, &self.request(), paths, &db, None)
                .map_err(|e| e.to_string())?;
            if !report.installed_files.is_empty() && report.collisions.is_empty() {
                let source = self.offer.provider.as_str();
                for slug in &report.touched_families {
                    set_family_version(paths, &db, slug, source, version);
                }
            }
            report
        };

        let mut outcome = InstallOutcome {
            installed_files: report.installed_files.len(),
            conflicts: report.collisions.len(),
            ..Default::default()
        };
        outcome.families = if report.touched_families.is_empty() {
            report.duplicate_families
        } else {
            report.touched_families
        };
        outcome
            .families
            .retain(|slug| paths.family_dir(slug).is_dir());

        if self.activate && !outcome.families.is_empty() {
            for slug in &outcome.families {
                // Keep a choice of single files if nothing new was added.
                if outcome.installed_files > 0 || !state.active.contains_key(slug) {
                    state.set_family_active(slug, true);
                }
            }
            match save_changes(paths, &before, &state) {
                Ok(()) => outcome.activated = true,
                Err(problem) => outcome.activation_problem = Some(problem),
            }
        }

        let manager = self
            .touch_os_fonts
            .then(|| PlatformFontManager::new().ok())
            .flatten();
        let snapshot = load_library(
            paths.clone(),
            manager.as_ref().map(|m| m as &dyn OsFontManager),
            LoadOptions::again(),
        );
        if outcome.activated {
            outcome.activation_problem = snapshot.activation_problem.clone();
        }
        Ok((outcome, snapshot))
    }

    /// Puts the files in the place of those the installed font has.
    fn replace_files(
        &self,
        rebuild: Rebuild,
        bundle: &DownloadedBundle,
        version: Option<&str>,
    ) -> Result<(InstallOutcome, LibrarySnapshot), String> {
        let paths = &self.paths;
        let manager = self
            .touch_os_fonts
            .then(|| PlatformFontManager::new().ok())
            .flatten();
        let trash = |file: &Path| {
            if self.touch_os_fonts {
                move_to_trash(file).map_err(|e| e.to_string())
            } else {
                std::fs::remove_file(file).map_err(|e| e.to_string())
            }
        };
        let add = |db: &CacheDb| {
            let request = self.request();
            let report = ingest_downloaded_bundle(bundle, &request, paths, db, Some(&trash))
                .map_err(|e| e.to_string())?;
            if !report.installed_files.is_empty() {
                set_family_source(paths, &self.slug, &self.offer);
            }
            let source = self.offer.provider.as_str();
            set_family_version(paths, db, &self.slug, source, version);
            Ok(report)
        };
        let (report, snapshot) = rebuild_family(
            paths.clone(),
            manager.as_ref().map(|m| m as &dyn OsFontManager),
            &self.slug,
            rebuild,
            add,
            trash,
        )?;
        let outcome = InstallOutcome {
            installed_files: report.written,
            families: BTreeSet::from([self.slug.clone()]),
            activation_problem: snapshot.activation_problem.clone(),
            rebuilt: Some((rebuild, report)),
            ..Default::default()
        };
        Ok((outcome, snapshot))
    }
}

/// Opens the library at `root` with the real OS layer. `index_read` receives what is known
/// from last time, before the folder is checked for changes.
fn open_library(root: PathBuf, index_read: impl FnOnce(LibrarySnapshot)) -> LibrarySnapshot {
    let cfg_path = default_config_file().ok();
    let existing_cfg = cfg_path.as_deref().and_then(|p| AppConfig::load(p).ok());
    let previously_used = existing_cfg
        .as_ref()
        .is_some_and(|known| known.library_path == root);
    let cfg = AppConfig {
        library_path: root,
        window: None,
        appearance: Appearance::default(),
        layouts: ViewLayouts::default(),
        start_view: StartView::default(),
        app_updates: AppUpdates::default(),
        watch_downloads: false,
    };

    let paths = resolve_paths(&cfg);
    if previously_used && let Some(snapshot) = read_library(paths.clone()) {
        index_read(snapshot);
    }

    let manager = PlatformFontManager::new().ok();
    let snapshot = load_library(
        paths,
        manager.as_ref().map(|m| m as &dyn OsFontManager),
        LoadOptions {
            previously_used,
            // The index may still list the fonts of another library.
            allow_empty_library: !previously_used,
        },
    );
    // Remember a newly chosen folder only once it has been opened successfully.
    if !previously_used && snapshot.problem.is_none() {
        persist_library_root_if_changed(&cfg.library_path);
    }
    snapshot
}

fn persist_library_root_if_changed(root: &Path) {
    let Ok(cfg_path) = default_config_file() else {
        return;
    };
    let _guard = CONFIG_FILE.lock().unwrap_or_else(|e| e.into_inner());
    let cfg = match AppConfig::load(&cfg_path) {
        Ok(existing) if existing.library_path == root => return,
        Ok(existing) => AppConfig {
            library_path: root.to_path_buf(),
            ..existing
        },
        Err(_) => AppConfig {
            library_path: root.to_path_buf(),
            window: None,
            appearance: Appearance::default(),
            layouts: ViewLayouts::default(),
            start_view: StartView::default(),
            app_updates: AppUpdates::default(),
            watch_downloads: false,
        },
    };
    let _ = cfg.save(&cfg_path);
}

/// Held while the settings of this computer are read and written again, so that two changes at
/// the same time are both kept.
static CONFIG_FILE: Mutex<()> = Mutex::new(());

/// Changes the settings of this computer once `latest` has not been used again for a moment.
fn save_config_soon(
    latest: &Arc<AtomicU64>,
    change: impl FnOnce(&mut AppConfig) + Send + 'static,
) -> Task<Message> {
    let number = latest.fetch_add(1, Ordering::Relaxed) + 1;
    let latest = Arc::clone(latest);
    Task::future(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if latest.load(Ordering::Relaxed) == number {
            let _ = tokio::task::spawn_blocking(move || change_config(change)).await;
        }
    })
    .discard()
}

fn change_config(change: impl FnOnce(&mut AppConfig)) {
    let Ok(cfg_path) = default_config_file() else {
        return;
    };
    let _guard = CONFIG_FILE.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(old) = AppConfig::load(&cfg_path) else {
        return;
    };
    let mut cfg = old.clone();
    change(&mut cfg);
    if cfg != old {
        let _ = cfg.save(&cfg_path);
    }
}

fn resolve_paths(cfg: &AppConfig) -> YafaPaths {
    YafaPaths::from_app_config(cfg).unwrap_or_else(|_| {
        YafaPaths::from_roots(cfg.library_path.clone(), PathBuf::from(".yafa-cache"))
    })
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use yafa_core::LicenseKind;
    use yafa_sources::ProviderKind;

    use super::*;

    /// Serves one font in small pieces. With `stall`, only the first half ever arrives.
    fn serve_font(stall: bool) -> String {
        let font = std::fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/fixtures/JetBrainsMono-Regular.ttf"),
        )
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/Test.ttf", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 4096]);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                font.len()
            );
            stream.write_all(head.as_bytes()).unwrap();
            let size = font.len() / 8 + 1;
            for (i, piece) in font.chunks(size).enumerate() {
                if stall && i == 4 {
                    // Returns once the client hangs up.
                    let _ = stream.read(&mut [0; 16]);
                    return;
                }
                if stream.write_all(piece).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(60));
            }
        });
        url
    }

    fn task(root: &Path, url: String) -> InstallTask {
        let paths = YafaPaths::from_roots(root.join("library"), root.join("cache"));
        paths.ensure_dirs().unwrap();
        InstallTask {
            slug: "test-font".into(),
            name: "Test Font".into(),
            offer: FontSourceOffer {
                provider: ProviderKind::IndieFoundries,
                provider_font_id: "test-font".into(),
                license: LicenseKind::Ofl,
                license_url: None,
                homepage_url: None,
                is_variable: false,
                download_url: Some(url),
                version: None,
                preview_font_url: None,
                styles: Vec::new(),
                missing_charsets: Vec::new(),
            },
            rebuild: None,
            // Must stay off: activating changes the fonts of the machine running the test.
            activate: false,
            format_preference: FormatPreference::default(),
            nerd_font_extras: BTreeSet::new(),
            paths,
            http: Arc::new(ReqwestHttpClient::without_encryption().unwrap()),
            turn: Arc::new(Semaphore::new(1)),
            library: Arc::default(),
            touch_os_fonts: false,
            cancel: Arc::new(Notify::new()),
        }
    }

    #[tokio::test]
    async fn install_reports_progress_and_adds_the_font() {
        let root = tempfile::tempdir().unwrap();
        let (messages, mut inbox) = mpsc::unbounded_channel();
        task(root.path(), serve_font(false)).run(messages).await;

        let mut received = Vec::new();
        let mut rest = Vec::new();
        while let Some(message) = inbox.recv().await {
            match message {
                Message::InstallProgress { progress, .. } => {
                    assert!(progress.total.is_some() && rest.is_empty());
                    received.push(progress.received);
                }
                other => rest.push(other),
            }
        }
        assert!(received.len() >= 2 && received.is_sorted(), "{received:?}");

        // The library is on display before the install is reported as finished.
        let [
            Message::InstallSaving(_),
            Message::LibraryReloaded(snapshot),
            Message::InstallFinished {
                end: InstallEnd::Done(outcome),
                ..
            },
        ] = &rest[..]
        else {
            panic!("{rest:?}");
        };
        assert_eq!(snapshot.local_families[0].slug, "test-font");
        assert_eq!((snapshot.sequence, snapshot.saved_revision), (1, 0));
        assert_eq!(outcome.installed_files, 1);
        assert_eq!(outcome.families, BTreeSet::from(["test-font".to_string()]));
        assert!(!outcome.activated);
    }

    #[tokio::test]
    async fn an_installed_font_is_downloaded_again() {
        let root = tempfile::tempdir().unwrap();
        let run = async |rebuild| {
            let mut task = task(root.path(), serve_font(false));
            task.rebuild = rebuild;
            let (messages, mut inbox) = mpsc::unbounded_channel();
            task.run(messages).await;
            let mut last = None;
            while let Some(message) = inbox.recv().await {
                last = Some(message);
            }
            let Some(Message::InstallFinished {
                end: InstallEnd::Done(outcome),
                ..
            }) = last
            else {
                panic!("{last:?}");
            };
            outcome.summary("Test Font", "test-font", str::to_string)
        };
        run(None).await;
        let paths = task(root.path(), String::new()).paths;
        let fonts = || {
            let folder = std::fs::read_dir(paths.family_dir("test-font")).unwrap();
            let files = folder.map(|entry| entry.unwrap().path());
            let fonts = files.filter(|path| path.extension().is_some_and(|ext| ext == "ttf"));
            fonts.collect::<Vec<_>>()
        };
        let installed = fonts();
        assert_eq!(installed.len(), 1);

        let again = Rebuild::Again(FormatPreference::StaticPreferred);
        let summary = run(Some(again)).await;
        assert_eq!(summary, "Test Font was up to date already.");
        // The file of an older version is replaced.
        let current = std::fs::read(&installed[0]).unwrap();
        std::fs::write(&installed[0], b"damaged").unwrap();
        let summary = run(Some(again)).await;
        assert_eq!(summary, "Downloaded Test Font again (1 file).");
        assert_eq!(fonts(), installed);
        assert_eq!(std::fs::read(&installed[0]).unwrap(), current);

        let switch = Rebuild::Switch(FormatPreference::VariablePreferred);
        let summary = run(Some(switch)).await;
        let expected = "This source does not offer Test Font as a variable font.";
        assert_eq!(summary, expected);
        assert_eq!(fonts(), installed, "nothing is lost");
    }

    #[tokio::test]
    async fn edits_made_during_an_install_survive_it() {
        let root = tempfile::tempdir().unwrap();
        let mut task = task(root.path(), serve_font(false));
        task.activate = true;
        let paths = task.paths.clone();
        YafaState::default().save(&paths.state_file).unwrap();
        let library = Arc::clone(&task.library);
        let mut app = AppState::workspace(paths.clone());

        // Clicked while the download runs, saved only after the install.
        apply_message(&mut app, Message::ToggleFavorite("inter".into()));
        let edits = app.edits.unsaved().to_vec();
        let (messages, mut inbox) = mpsc::unbounded_channel();
        task.run(messages).await;
        while let Some(message) = inbox.recv().await {
            apply_message(&mut app, message);
        }
        assert!(app.yafa_state.favorites.contains("inter"));
        assert!(app.yafa_state.active.contains_key("test-font"));

        let save_to = paths.clone();
        let saved = library
            .run(move |access| access.save(&save_to, &edits, None))
            .await
            .unwrap();
        assert!(matches!(
            saved,
            Message::StateSaved {
                revision: 1,
                problem: None
            }
        ));
        apply_message(&mut app, saved);
        assert!(app.edits.unsaved().is_empty());
        assert_eq!(YafaState::load(&paths.state_file).unwrap(), app.yafa_state);
    }

    #[tokio::test]
    async fn only_the_newest_waiting_render_gets_its_turn() {
        let slot = RenderSlot::default();
        let running = slot.next().wait().await.unwrap();
        let waiting: Vec<_> = (0..3).map(|_| tokio::spawn(slot.next().wait())).collect();
        drop(running);
        let mut rendered = Vec::new();
        for ticket in waiting {
            rendered.push(ticket.await.unwrap().is_some());
        }
        assert_eq!(rendered, [false, false, true]);
    }

    #[tokio::test]
    async fn cancelling_stops_the_download_and_adds_nothing() {
        let root = tempfile::tempdir().unwrap();
        let task = task(root.path(), serve_font(true));
        let (cancel, turn) = (Arc::clone(&task.cancel), Arc::clone(&task.turn));
        let library = task.paths.library.clone();
        let (messages, mut inbox) = mpsc::unbounded_channel();
        let running = tokio::spawn(task.run(messages));

        // Cancel only once data has arrived.
        assert!(matches!(
            inbox.recv().await,
            Some(Message::InstallProgress { .. })
        ));
        cancel.notify_one();
        tokio::time::timeout(Duration::from_secs(5), running)
            .await
            .expect("cancelling takes effect at once")
            .unwrap();
        let mut last = None;
        while let Some(message) = inbox.recv().await {
            last = Some(message);
        }
        assert!(matches!(
            last,
            Some(Message::InstallFinished {
                end: InstallEnd::Cancelled,
                ..
            })
        ));
        assert_eq!(turn.available_permits(), 1, "the next install can start");
        assert_eq!(std::fs::read_dir(library).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn new_files_are_reported_unless_yafa_is_at_work() {
        use iced::futures::StreamExt;

        let tmp = tempfile::TempDir::new().unwrap();
        let paths = YafaPaths::from_roots(tmp.path().join("library"), tmp.path().join("cache"));
        paths.ensure_dirs().unwrap();
        let watch = LibraryWatch {
            root: Some(paths.root.clone()),
            state: Arc::new(Mutex::new(WatchState {
                paths: Some(paths.clone()),
                ..WatchState::default()
            })),
            library: Arc::default(),
        };
        let mut changes = Box::pin(watch.changes());
        let quiet = WATCH_INTERVAL * 2 + Duration::from_millis(300);
        let first = tokio::time::timeout(quiet, changes.next()).await;
        assert!(first.is_err(), "nothing has changed yet");

        let turn = Arc::clone(&watch.library.turn).lock_owned().await;
        std::fs::write(paths.inbox.join("New.ttf"), "font").unwrap();
        let busy = tokio::time::timeout(quiet, changes.next()).await;
        assert!(busy.is_err(), "the library is being changed by yafa");
        drop(turn);
        let change = tokio::time::timeout(quiet * 2, changes.next()).await;
        assert!(matches!(change, Ok(Some(Message::LibraryFilesChanged))));

        // What yafa did itself is no news.
        std::fs::create_dir(paths.library.join("new-font")).unwrap();
        WatchState::scan(&watch.state, DebouncedWatcher::accept);
        let own = tokio::time::timeout(quiet, changes.next()).await;
        assert!(own.is_err());
    }
}

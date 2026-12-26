use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use iced::keyboard;
use iced::widget::scrollable::AbsoluteOffset;
use iced::widget::{Id, image, operation};
use iced::{Element, Subscription, Task, Theme};
use tokio::sync::{Notify, Semaphore, mpsc, watch};
use yafa_core::{
    AppConfig, CacheDb, CollisionPolicy, FormatPreference, InstallFamily, NerdFontVariant,
    YafaPaths, default_config_file, default_library_root, open_library_state, reconcile_startup,
};
use yafa_os::{OsFontManager, PlatformFontManager, open_web_url, sync_active_fonts};
use yafa_render::{FontRenderer, RenderRequest};
use yafa_sources::{
    DEFAULT_CATALOG_TTL_SECS, DownloadProgress, DownloadedBundle, FontProvider, FontSourceOffer,
    FontSquirrelProvider, FontshareProvider, FontsourceProvider, GoogleFontsProvider,
    HttpRequestHeaders, IndieFoundriesProvider, InstallRequest, NerdFontsProvider, PreviewCache,
    ReqwestHttpClient, commit_provider_fetch_result, download_offer_bundle,
    ingest_downloaded_bundle, load_merged_catalog,
};

use crate::installs::{InstallEnd, InstallOutcome};
use crate::library::{LoadOptions, describe_problem, load_library, recover_library};
use crate::state::{
    AppEffect, AppState, CatalogSyncResult, LibrarySnapshot, Message, PreviewFont, ProviderFailure,
    Screen, SpecimenBitmap, SyncScope, apply_message,
};
use crate::theme::app_theme;
use crate::view;

/// Maximum concurrent background preview downloads / specimen renders.
const MAX_CONCURRENT_PREVIEWS: usize = 12;

/// Fonts downloaded at the same time; further installs wait.
const MAX_CONCURRENT_INSTALLS: usize = 3;

/// How often the progress of a download is redrawn.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

pub struct YafaApp {
    state: AppState,
    renderer: Arc<FontRenderer>,
    http: Arc<ReqwestHttpClient>,
    preview_semaphore: Arc<Semaphore>,
    install_semaphore: Arc<Semaphore>,
    /// Cancels the download of a running install, keyed by slug.
    install_cancels: HashMap<String, Arc<Notify>>,
    /// Serializes `yafa.toml` writes, `cache.db` reconciliation, and OS font activation
    /// so rapid toggles and installs never race or overwrite newer state.
    state_sync_lock: Arc<tokio::sync::Mutex<()>>,
    latest_render_epoch: Arc<AtomicU64>,
    search_input_id: Id,
    card_preview_input_id: Id,
    scrollable_id: Id,
    /// Cached GPU texture handles keyed by `card.id` — bounded via LRU pruning so
    /// scrolling across 3,000+ fonts never leaks unbounded RGBA bitmaps.
    card_handles: HashMap<String, image::Handle>,
    card_preview_handle: Option<image::Handle>,
    drawer_handle: Option<image::Handle>,
    glyph_handle: Option<image::Handle>,
}

impl YafaApp {
    pub fn boot() -> (Self, Task<Message>) {
        let renderer = Arc::new(FontRenderer::default());
        let http = Arc::new(ReqwestHttpClient::new().expect("create HTTP client"));
        let preview_semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_PREVIEWS));
        let state_sync_lock = Arc::new(tokio::sync::Mutex::new(()));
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
            renderer,
            http,
            preview_semaphore,
            install_semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_INSTALLS)),
            install_cancels: HashMap::new(),
            state_sync_lock,
            latest_render_epoch,
            search_input_id,
            card_preview_input_id,
            scrollable_id,
            card_handles: HashMap::new(),
            card_preview_handle: None,
            drawer_handle: None,
            glyph_handle: None,
        };
        let task = app.dispatch_effects(init_effects);
        (app, task)
    }

    pub fn title(&self) -> String {
        "yafa — Font Manager".to_string()
    }

    pub fn theme(&self) -> Theme {
        app_theme()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        keyboard::listen().filter_map(|event| match event {
            keyboard::Event::KeyPressed { key, modifiers, .. } => match key.as_ref() {
                keyboard::Key::Named(keyboard::key::Named::Escape) => Some(Message::EscapePressed),
                keyboard::Key::Character("f" | "F") if modifiers.command() => {
                    Some(Message::FocusSearchShortcut)
                }
                _ => None,
            },
            _ => None,
        })
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match &message {
            Message::SpecimenRendered {
                card_id,
                epoch,
                bitmap,
            } => {
                let is_newer = self
                    .state
                    .specimens
                    .get(card_id)
                    .is_none_or(|existing| *epoch >= existing.epoch);
                if is_newer {
                    self.card_handles.insert(
                        card_id.clone(),
                        image::Handle::from_rgba(bitmap.width, bitmap.height, bitmap.rgba.clone()),
                    );
                }
            }
            Message::ActivateCardPreview(card_id) => {
                self.card_preview_handle = self.card_handles.get(card_id).cloned();
            }
            Message::CloseCardPreview => {
                self.card_preview_handle = None;
            }
            Message::CardPreviewRendered {
                card_id,
                font,
                bitmap,
            } => {
                if self
                    .state
                    .active_preview
                    .as_ref()
                    .is_some_and(|p| p.card_id == *card_id && p.font().as_ref() == Some(font))
                {
                    self.card_preview_handle = Some(image::Handle::from_rgba(
                        bitmap.width,
                        bitmap.height,
                        bitmap.rgba.clone(),
                    ));
                }
            }
            Message::DrawerSpecimenRendered { font, bitmap } => {
                if self.shows_in_drawer(font) {
                    self.drawer_handle = Some(image::Handle::from_rgba(
                        bitmap.width,
                        bitmap.height,
                        bitmap.rgba.clone(),
                    ));
                }
            }
            Message::GlyphSpecimenRendered { font, bitmap } => {
                if self.shows_in_drawer(font) {
                    self.glyph_handle = Some(image::Handle::from_rgba(
                        bitmap.width,
                        bitmap.height,
                        bitmap.rgba.clone(),
                    ));
                }
            }
            Message::OpenDrawer(id_or_slug) => {
                self.drawer_handle = self
                    .state
                    .cached_cards
                    .iter()
                    .find(|c| c.id == *id_or_slug)
                    .or_else(|| {
                        self.state
                            .cached_cards
                            .iter()
                            .find(|c| c.slug == *id_or_slug)
                    })
                    .and_then(|c| self.card_handles.get(&c.id).cloned());
                self.glyph_handle = None;
            }
            Message::SelectModalStyle(_) | Message::SelectSourceOffer(_) => {
                self.glyph_handle = None;
            }
            Message::CloseDrawer => {
                self.drawer_handle = None;
                self.glyph_handle = None;
            }
            Message::InstallFinished { slug, .. } => {
                self.install_cancels.remove(slug);
            }
            _ => {}
        }

        let effects = apply_message(&mut self.state, message);

        // Keep atomic render epoch synced so queued stale tasks can bail out before HTTP/raster.
        self.latest_render_epoch
            .store(self.state.render_epoch, Ordering::Relaxed);

        // Clean up GPU handles if active preview or modal closed via Esc/Reset/Filter.
        if self.state.active_preview.is_none() {
            self.card_preview_handle = None;
        }
        if self.state.drawer.is_none() {
            self.drawer_handle = None;
            self.glyph_handle = None;
        }

        // Bound in-memory specimens and GPU handles via LRU eviction.
        for evicted_id in self.state.prune_old_specimens() {
            self.card_handles.remove(&evicted_id);
        }

        self.dispatch_effects(effects)
    }

    pub fn view(&self) -> Element<'_, Message> {
        view::view(
            &self.state,
            &self.search_input_id,
            &self.card_preview_input_id,
            &self.scrollable_id,
            &self.card_handles,
            self.card_preview_handle.as_ref(),
            self.drawer_handle.as_ref(),
            self.glyph_handle.as_ref(),
        )
    }

    fn shows_in_drawer(&self, font: &PreviewFont) -> bool {
        self.state
            .drawer
            .as_ref()
            .is_some_and(|d| d.font().as_ref() == Some(font))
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
                let lock = Arc::clone(&self.state_sync_lock);
                Task::perform(
                    async move {
                        let _guard = lock.lock().await;
                        tokio::task::spawn_blocking(move || open_library(root))
                            .await
                            .expect("bootstrap task panicked")
                    },
                    |snap| Message::LibraryReloaded(Box::new(snap)),
                )
            }
            AppEffect::ReloadLibrary => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let lock = Arc::clone(&self.state_sync_lock);
                Task::perform(
                    async move {
                        let _guard = lock.lock().await;
                        tokio::task::spawn_blocking(move || {
                            let manager = PlatformFontManager::new().ok();
                            load_library(
                                paths,
                                manager.as_ref().map(|m| m as &dyn OsFontManager),
                                LoadOptions {
                                    previously_used: true,
                                    allow_empty_library: false,
                                },
                            )
                        })
                        .await
                        .expect("reload task panicked")
                    },
                    |snap| Message::LibraryReloaded(Box::new(snap)),
                )
            }
            AppEffect::RecoverLibrary(recovery) => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let lock = Arc::clone(&self.state_sync_lock);
                Task::perform(
                    async move {
                        let _guard = lock.lock().await;
                        tokio::task::spawn_blocking(move || {
                            let manager = PlatformFontManager::new().ok();
                            recover_library(
                                paths,
                                manager.as_ref().map(|m| m as &dyn OsFontManager),
                                recovery,
                            )
                        })
                        .await
                        .expect("recovery task panicked")
                    },
                    |snap| Message::LibraryReloaded(Box::new(snap)),
                )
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
                    activate: activate_on_install,
                    format_preference: preferences.format_preference,
                    nerd_font_extras: preferences.nerd_font_extras.clone(),
                    paths,
                    http: Arc::clone(&self.http),
                    turn: Arc::clone(&self.install_semaphore),
                    state_sync_lock: Arc::clone(&self.state_sync_lock),
                    cancel,
                };
                let (messages, mut inbox) = mpsc::unbounded_channel();
                Task::batch([
                    Task::future(job.run(messages)),
                    Task::stream(iced::futures::stream::poll_fn(move |cx| {
                        inbox.poll_recv(cx)
                    })),
                ])
            }
            AppEffect::CancelInstall(slug) => {
                if let Some(cancel) = self.install_cancels.get(&slug) {
                    // Remembered even if the download isn't listening yet.
                    cancel.notify_one();
                }
                Task::none()
            }
            AppEffect::SaveAndSyncActive => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let yafa_state = self.state.yafa_state.clone();
                let lock = Arc::clone(&self.state_sync_lock);
                Task::perform(
                    async move {
                        let _guard = lock.lock().await;
                        tokio::task::spawn_blocking(move || {
                            yafa_state
                                .save(&paths.state_file)
                                .map_err(|e| format!("Failed to save state: {e}"))?;
                            let db = CacheDb::open(&paths.cache_db)
                                .map_err(|e| format!("Failed to open cache DB: {e}"))?;
                            let manager = PlatformFontManager::new()
                                .map_err(|e| format!("OS font manager error: {e}"))?;
                            let report = sync_active_fonts(&manager, &paths, &db, &yafa_state)
                                .map_err(|e| format!("OS font sync failed: {e}"))?;
                            match report.failure_summary() {
                                Some(problem) => Err(format!("Activation failed for {problem}")),
                                None => Ok(()),
                            }
                        })
                        .await
                        .map_err(|e| format!("Sync task failed: {e}"))?
                    },
                    |res| match res {
                        Ok(()) => Message::Noop,
                        Err(err) => Message::SyncFailed(err),
                    },
                )
            }
            AppEffect::SaveStateOnly => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let yafa_state = self.state.yafa_state.clone();
                let lock = Arc::clone(&self.state_sync_lock);
                Task::perform(
                    async move {
                        let _guard = lock.lock().await;
                        tokio::task::spawn_blocking(move || {
                            yafa_state
                                .save(&paths.state_file)
                                .map_err(|e| format!("Failed to save settings: {e}"))
                        })
                        .await
                        .map_err(|e| format!("Save task failed: {e}"))?
                    },
                    |res| match res {
                        Ok(()) => Message::Noop,
                        Err(err) => Message::SyncFailed(err),
                    },
                )
            }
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
                let turn = Arc::clone(&self.preview_semaphore);
                let latest_epoch = Arc::clone(&self.latest_render_epoch);
                Task::future(async move {
                    let _permit = turn.acquire_owned().await;
                    let is_outdated = || epoch < latest_epoch.load(Ordering::Relaxed);
                    if is_outdated() {
                        return Message::SpecimenRenderSkipped { card_id, epoch };
                    }
                    let Some(path) = loader.font_path(&font).await else {
                        return Message::SpecimenRenderFailed {
                            card_id,
                            epoch,
                            font,
                        };
                    };
                    if is_outdated() {
                        return Message::SpecimenRenderSkipped { card_id, epoch };
                    }
                    let request = render_request(&path, text, font_size_px)
                        .with_max_width(Some(max_width_px))
                        .with_colors(foreground, background)
                        .with_padding(6);
                    match loader.render(&font, path, request).await {
                        Some(bitmap) => Message::SpecimenRendered {
                            card_id,
                            epoch,
                            bitmap,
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
                font_size_px,
                max_width_px,
                variations,
                foreground,
                background,
            } => self.render_task(
                font,
                move |path| {
                    render_request(path, text, font_size_px)
                        .with_variations(variations)
                        .with_max_width(Some(max_width_px))
                        .with_colors(foreground, background)
                        .with_padding(6)
                },
                move |font, bitmap| Message::CardPreviewRendered {
                    card_id,
                    font,
                    bitmap,
                },
            ),
            AppEffect::RenderDrawerSpecimen {
                slug: _,
                font,
                text,
                font_size_px,
                variations,
                features,
                foreground,
                background,
            } => self.render_task(
                font,
                move |path| {
                    render_request(path, text, font_size_px)
                        .with_variations(variations)
                        .with_features(features)
                        .with_max_width(Some(1200))
                        .with_colors(foreground, background)
                        .with_padding(12)
                },
                |font, bitmap| Message::DrawerSpecimenRendered { font, bitmap },
            ),
            AppEffect::RenderGlyphSpecimen {
                slug: _,
                font,
                text,
                font_size_px,
                variations,
                features,
                foreground,
                background,
            } => self.render_task(
                font,
                move |path| {
                    render_request(path, text, font_size_px)
                        .with_variations(variations)
                        .with_features(features)
                        .with_max_width(Some(1400))
                        .with_colors(foreground, background)
                        .with_padding(10)
                },
                |font, bitmap| Message::GlyphSpecimenRendered { font, bitmap },
            ),
            AppEffect::InspectFont { slug: _, font } => {
                let loader = self.preview_loader();
                Task::future(async move {
                    let Some(path) = loader.font_path(&font).await else {
                        return Message::PreviewFailed(font);
                    };
                    let inspected = tokio::task::spawn_blocking(move || {
                        let key = path.to_string_lossy().into_owned();
                        loader.renderer.inspect_from_path(&key, &path, 0).ok()
                    });
                    match inspected.await.ok().flatten() {
                        Some(inspection) => Message::FontInspected { font, inspection },
                        None => Message::Noop,
                    }
                })
            }
            AppEffect::RevealFolder(path) => {
                let _ = open_in_file_manager(&path);
                Task::none()
            }
            AppEffect::OpenExternalUrl(url) => match open_web_url(&url) {
                Ok(()) => Task::none(),
                Err(err) => Task::done(Message::SyncFailed(format!(
                    "Opening the link failed: {err}"
                ))),
            },
            AppEffect::ScrollToTop => operation::scroll_to(
                self.scrollable_id.clone(),
                AbsoluteOffset {
                    x: Some(0.0),
                    y: Some(0.0),
                },
            ),
            AppEffect::FocusSearchInput => operation::focus(self.search_input_id.clone()),
            AppEffect::FocusCardPreviewInput => {
                operation::focus(self.card_preview_input_id.clone())
            }
        }
    }
}

impl YafaApp {
    /// Renders `font` in the background. A failure is reported once for the font itself, so
    /// every place that shows it can say so.
    fn render_task(
        &self,
        font: PreviewFont,
        request: impl FnOnce(&Path) -> RenderRequest + Send + 'static,
        rendered: impl FnOnce(PreviewFont, SpecimenBitmap) -> Message + Send + 'static,
    ) -> Task<Message> {
        let loader = self.preview_loader();
        Task::future(async move {
            let Some(path) = loader.font_path(&font).await else {
                return Message::PreviewFailed(font);
            };
            let request = request(&path);
            match loader.render(&font, path, request).await {
                Some(bitmap) => rendered(font, bitmap),
                None => Message::PreviewFailed(font),
            }
        })
    }
}

fn render_request(path: &Path, text: String, font_size_px: f32) -> RenderRequest {
    RenderRequest::new(path.to_string_lossy().into_owned(), text, font_size_px)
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
            PreviewFont::Local(path) => Some(path.clone()),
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
        request: RenderRequest,
    ) -> Option<SpecimenBitmap> {
        let loader = self.clone();
        let font = font.clone();
        tokio::task::spawn_blocking(move || {
            match loader.renderer.render_from_path(&path, &request) {
                Ok(spec) => Some(SpecimenBitmap {
                    width: spec.width,
                    height: spec.height,
                    rgba: spec.rgba.clone(),
                }),
                Err(_) => {
                    // A damaged download must not stay in the cache.
                    if let (PreviewFont::Online(url), Some(cache)) = (&font, &loader.cache) {
                        cache.forget_preview(url);
                        loader.renderer.evict_font(&request.font_key);
                    }
                    None
                }
            }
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
        Arc::new(IndieFoundriesProvider::new()),
    ]
}

/// Loads the font lists of `providers` at the same time and returns the merged catalog.
async fn sync_catalog(
    providers: Vec<Arc<dyn FontProvider>>,
    only_outdated: bool,
    paths: YafaPaths,
    yafa_state: yafa_core::YafaState,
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

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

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
            families: load_merged_catalog(&db, &yafa_state).map_err(|e| e.to_string())?,
            attempted,
            failures,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Everything one install needs, so it can run on its own.
struct InstallTask {
    slug: String,
    name: String,
    offer: FontSourceOffer,
    activate: bool,
    format_preference: FormatPreference,
    nerd_font_extras: BTreeSet<NerdFontVariant>,
    paths: YafaPaths,
    http: Arc<ReqwestHttpClient>,
    /// Limits how many downloads run at once.
    turn: Arc<Semaphore>,
    state_sync_lock: Arc<tokio::sync::Mutex<()>>,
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

    async fn run(self, messages: mpsc::UnboundedSender<Message>) -> Message {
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
            Some(Ok(bundle)) => {
                let _ = messages.send(Message::InstallSaving(slug.clone()));
                match self.save(bundle).await {
                    Ok(outcome) => InstallEnd::Done(outcome),
                    Err(reason) => InstallEnd::Failed(reason),
                }
            }
        };
        Message::InstallFinished { slug, end }
    }

    async fn download(
        &self,
        messages: &mpsc::UnboundedSender<Message>,
    ) -> Result<DownloadedBundle, String> {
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
        tokio::select! {
            result = download_offer_bundle(&request, self.http.as_ref(), &on_progress) => {
                result.map_err(|e| e.to_string())
            }
            () = report => unreachable!("progress reports never finish first"),
        }
    }

    async fn save(self, bundle: DownloadedBundle) -> Result<InstallOutcome, String> {
        let guard = Arc::clone(&self.state_sync_lock).lock_owned().await;
        tokio::task::spawn_blocking(move || {
            let _guard = guard;
            self.save_blocking(&bundle)
        })
        .await
        .map_err(|e| e.to_string())?
    }

    fn save_blocking(&self, bundle: &DownloadedBundle) -> Result<InstallOutcome, String> {
        let paths = &self.paths;
        let policy = CollisionPolicy::Prompt;
        // Never install on top of a state that can't be read and saved.
        let mut state =
            open_library_state(paths, true).map_err(|p| describe_problem(&p).0.to_string())?;
        let mut db = CacheDb::open(&paths.cache_db).map_err(|e| e.to_string())?;
        let report = ingest_downloaded_bundle(bundle, &self.request(), paths, &db, policy)
            .map_err(|e| e.to_string())?;

        // Index the new files before activating them.
        let reconciled =
            reconcile_startup(paths, &mut db, &mut state, policy).map_err(|e| e.to_string())?;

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
        outcome.families.retain(|slug| {
            db.get_family_detail(slug)
                .is_ok_and(|family| family.is_some())
        });

        let activate = self.activate && !outcome.families.is_empty();
        if activate {
            for slug in &outcome.families {
                // Keep a choice of single files if nothing new was added.
                if outcome.installed_files > 0 || !state.active.contains_key(slug) {
                    state.set_family_active(slug, true);
                }
            }
        }
        if activate || reconciled.state_modified {
            state.save(&paths.state_file).map_err(|e| e.to_string())?;
        }
        if activate {
            let manager = PlatformFontManager::new().map_err(|e| e.to_string())?;
            let synced =
                sync_active_fonts(&manager, paths, &db, &state).map_err(|e| e.to_string())?;
            outcome.activation_problem = synced.failure_summary();
            outcome.activated = true;
        }
        Ok(outcome)
    }
}

/// Opens the library at `root` with the real OS layer.
fn open_library(root: PathBuf) -> LibrarySnapshot {
    let cfg = AppConfig { library_path: root };
    let cfg_path = default_config_file().ok();
    let previously_used = cfg_path
        .as_deref()
        .and_then(|p| AppConfig::load(p).ok())
        .is_some_and(|known| known == cfg);

    let manager = PlatformFontManager::new().ok();
    let snapshot = load_library(
        resolve_paths(&cfg),
        manager.as_ref().map(|m| m as &dyn OsFontManager),
        LoadOptions {
            previously_used,
            allow_empty_library: false,
        },
    );
    // Remember a newly chosen folder only once it has been opened successfully.
    if !previously_used
        && snapshot.problem.is_none()
        && let Some(path) = cfg_path
    {
        let _ = cfg.save(&path);
    }
    snapshot
}

fn resolve_paths(cfg: &AppConfig) -> YafaPaths {
    YafaPaths::from_app_config(cfg).unwrap_or_else(|_| {
        YafaPaths::from_roots(cfg.library_path.clone(), PathBuf::from(".yafa-cache"))
    })
}

fn open_in_file_manager(path: &PathBuf) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer.exe")
            .arg(path)
            .spawn()?;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open").arg(path).spawn()?;
        Ok(())
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = path;
        Ok(())
    }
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
                preview_font_url: None,
                styles: Vec::new(),
                missing_charsets: Vec::new(),
            },
            // Must stay off: activating changes the fonts of the machine running the test.
            activate: false,
            format_preference: FormatPreference::default(),
            nerd_font_extras: BTreeSet::new(),
            paths,
            http: Arc::new(ReqwestHttpClient::new().unwrap()),
            turn: Arc::new(Semaphore::new(1)),
            state_sync_lock: Arc::default(),
            cancel: Arc::new(Notify::new()),
        }
    }

    #[tokio::test]
    async fn install_reports_progress_and_adds_the_font() {
        let root = tempfile::tempdir().unwrap();
        let (messages, mut inbox) = mpsc::unbounded_channel();
        let end = task(root.path(), serve_font(false)).run(messages).await;

        let Message::InstallFinished {
            end: InstallEnd::Done(outcome),
            ..
        } = end
        else {
            panic!("{end:?}");
        };
        assert_eq!(outcome.installed_files, 1);
        assert_eq!(outcome.families, BTreeSet::from(["test-font".to_string()]));
        assert!(!outcome.activated);

        let mut received = Vec::new();
        let mut last = None;
        while let Some(message) = inbox.recv().await {
            if let Message::InstallProgress { progress, .. } = &message {
                assert!(progress.total.is_some());
                received.push(progress.received);
            }
            last = Some(message);
        }
        assert!(received.len() >= 2 && received.is_sorted(), "{received:?}");
        assert!(matches!(last, Some(Message::InstallSaving(_))));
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
        let end = tokio::time::timeout(Duration::from_secs(5), running)
            .await
            .expect("cancelling takes effect at once")
            .unwrap();
        assert!(matches!(
            end,
            Message::InstallFinished {
                end: InstallEnd::Cancelled,
                ..
            }
        ));
        assert_eq!(turn.available_permits(), 1, "the next install can start");
        assert_eq!(std::fs::read_dir(library).unwrap().count(), 0);
    }
}

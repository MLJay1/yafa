use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use std::time::{SystemTime, UNIX_EPOCH};

use iced::keyboard;
use iced::widget::scrollable::AbsoluteOffset;
use iced::widget::{Id, image, operation};
use iced::{Element, Subscription, Task, Theme};
use tokio::sync::Semaphore;
use yafa_core::{
    AppConfig, CacheDb, CollisionPolicy, YafaPaths, default_config_file, default_library_root,
    open_library_state, reconcile_startup,
};
use yafa_os::{OsFontManager, PlatformFontManager, open_web_url, sync_active_fonts};
use yafa_render::{FontRenderer, RenderRequest};
use yafa_sources::{
    DEFAULT_CATALOG_TTL_SECS, FontProvider, FontSquirrelProvider, FontshareProvider,
    FontsourceProvider, GoogleFontsProvider, HttpRequestHeaders, IndieFoundriesProvider,
    NerdFontsProvider, PreviewCache, ReqwestHttpClient, commit_provider_fetch_result,
    download_offer_bundle, ingest_downloaded_bundle, load_merged_catalog,
};

use crate::library::{LoadOptions, describe_problem, load_library, recover_library};
use crate::state::{
    AppEffect, AppState, CatalogSyncResult, LibrarySnapshot, Message, Screen, SpecimenBitmap,
    apply_message,
};
use crate::theme::app_theme;
use crate::view;

/// Maximum concurrent background preview downloads / specimen renders.
const MAX_CONCURRENT_PREVIEWS: usize = 12;

pub struct YafaApp {
    state: AppState,
    renderer: Arc<FontRenderer>,
    http: Arc<ReqwestHttpClient>,
    preview_semaphore: Arc<Semaphore>,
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
            Message::CardPreviewRendered { card_id, bitmap } => {
                if self
                    .state
                    .active_preview
                    .as_ref()
                    .is_some_and(|p| p.card_id == *card_id)
                {
                    self.card_preview_handle = Some(image::Handle::from_rgba(
                        bitmap.width,
                        bitmap.height,
                        bitmap.rgba.clone(),
                    ));
                }
            }
            Message::DrawerSpecimenRendered { slug, bitmap } => {
                if self.state.drawer.as_ref().is_some_and(|d| d.slug == *slug) {
                    self.drawer_handle = Some(image::Handle::from_rgba(
                        bitmap.width,
                        bitmap.height,
                        bitmap.rgba.clone(),
                    ));
                }
            }
            Message::GlyphSpecimenRendered { slug, bitmap } => {
                if self.state.drawer.as_ref().is_some_and(|d| d.slug == *slug) {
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

    fn dispatch_effects(&mut self, effects: Vec<AppEffect>) -> Task<Message> {
        let mut tasks = Vec::new();
        for effect in effects {
            tasks.push(self.run_effect(effect));
        }
        Task::batch(tasks)
    }

    fn run_effect(&self, effect: AppEffect) -> Task<Message> {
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
            AppEffect::SyncCatalog { force } => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let yafa_state = self.state.yafa_state.clone();
                let http = Arc::clone(&self.http);
                let disabled = yafa_state.preferences.disabled_providers.clone();
                Task::perform(
                    async move {
                        let providers: Vec<Arc<dyn FontProvider>> = vec![
                            Arc::new(GoogleFontsProvider::new()),
                            Arc::new(FontshareProvider::new()),
                            Arc::new(FontsourceProvider::new()),
                            Arc::new(NerdFontsProvider::new()),
                            Arc::new(FontSquirrelProvider::new()),
                            Arc::new(IndieFoundriesProvider::new()),
                        ];
                        let enabled_providers: Vec<Arc<dyn FontProvider>> = providers
                            .into_iter()
                            .filter(|p| !disabled.contains(p.id()))
                            .collect();

                        // 1. Read existing sync headers quickly on a blocking thread (no SQLite lock held across HTTP!).
                        let cache_db_path = paths.cache_db.clone();
                        let provider_ids: Vec<&'static str> =
                            enabled_providers.iter().map(|p| p.id()).collect();
                        let existing_states = tokio::task::spawn_blocking(move || {
                            let db = CacheDb::open(&cache_db_path).map_err(|e| e.to_string())?;
                            let mut map = HashMap::new();
                            for pid in provider_ids {
                                if let Ok(Some(st)) = db.get_provider_sync_state(pid) {
                                    map.insert(pid.to_string(), st);
                                }
                            }
                            Ok::<_, String>(map)
                        })
                        .await
                        .map_err(|e| e.to_string())??;

                        let now = SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .map(|d| d.as_secs() as i64)
                            .unwrap_or(0);

                        // 2. Fetch all enabled providers concurrently instead of serially!
                        let mut join_set = tokio::task::JoinSet::new();
                        let mut attempted_count = 0usize;
                        for provider in enabled_providers {
                            let pid = provider.id();
                            let pname = provider.display_name().to_string();
                            let existing = existing_states.get(pid).cloned();
                            if !force
                                && let Some(st) = &existing
                                && now.saturating_sub(st.last_synced_at) < DEFAULT_CATALOG_TTL_SECS
                            {
                                continue;
                            }
                            attempted_count += 1;
                            let headers = HttpRequestHeaders {
                                if_none_match: existing.as_ref().and_then(|s| s.etag.clone()),
                                if_modified_since: existing
                                    .as_ref()
                                    .and_then(|s| s.last_modified.clone()),
                            };
                            let http_clone = Arc::clone(&http);
                            join_set.spawn(async move {
                                let res =
                                    provider.fetch_catalog(http_clone.as_ref(), &headers).await;
                                (pid.to_string(), pname, headers, res)
                            });
                        }

                        let mut fetched = Vec::new();
                        while let Some(joined) = join_set.join_next().await {
                            if let Ok(item) = joined {
                                fetched.push(item);
                            }
                        }

                        // 3. Commit updated catalogs in a single blocking SQLite session and reload merged view.
                        tokio::task::spawn_blocking(move || {
                            let mut db =
                                CacheDb::open(&paths.cache_db).map_err(|e| e.to_string())?;
                            let mut failed_providers = Vec::new();
                            let mut first_err: Option<String> = None;
                            for (pid, pname, headers, res) in fetched {
                                match res {
                                    Ok(fetch_result) => {
                                        if let Err(err) = commit_provider_fetch_result(
                                            &mut db,
                                            &pid,
                                            &headers,
                                            fetch_result,
                                            now,
                                        ) {
                                            failed_providers.push(pname);
                                            if first_err.is_none() {
                                                first_err = Some(err.to_string());
                                            }
                                        }
                                    }
                                    Err(err) => {
                                        failed_providers.push(pname);
                                        if first_err.is_none() {
                                            first_err = Some(err.to_string());
                                        }
                                    }
                                }
                            }
                            let families =
                                load_merged_catalog(&db, &yafa_state).map_err(|e| e.to_string())?;
                            if attempted_count > 0
                                && failed_providers.len() == attempted_count
                                && families.is_empty()
                            {
                                return Err(first_err.unwrap_or_else(|| {
                                    "all catalog providers failed to sync".to_string()
                                }));
                            }
                            Ok(CatalogSyncResult {
                                families,
                                failed_providers,
                            })
                        })
                        .await
                        .map_err(|e| e.to_string())?
                    },
                    Message::CatalogSynced,
                )
            }
            AppEffect::InstallOffer {
                slug,
                offer,
                activate_on_install,
            } => {
                let Some(paths) = self.state.paths.clone() else {
                    return Task::none();
                };
                let http = Arc::clone(&self.http);
                let lock = Arc::clone(&self.state_sync_lock);
                let pref = self.state.yafa_state.preferences.format_preference;
                let slug_inner = slug.clone();
                Task::perform(
                    async move {
                        let bundle = download_offer_bundle(&offer, http.as_ref(), pref)
                            .await
                            .map_err(|e| e.to_string())?;
                        let _guard = lock.lock().await;
                        tokio::task::spawn_blocking(move || {
                            // Never install on top of a state that can't be read and saved.
                            let mut yafa_state = open_library_state(&paths, true)
                                .map_err(|p| describe_problem(&p).0.to_string())?;
                            let mut db =
                                CacheDb::open(&paths.cache_db).map_err(|e| e.to_string())?;
                            let report = ingest_downloaded_bundle(
                                &bundle,
                                &offer,
                                &paths,
                                &db,
                                CollisionPolicy::Prompt,
                            )
                            .map_err(|e| e.to_string())?;

                            // Index newly written font files immediately in cache.db before OS sync.
                            let reconcile = reconcile_startup(
                                &paths,
                                &mut db,
                                &mut yafa_state,
                                CollisionPolicy::Prompt,
                            )
                            .map_err(|e| e.to_string())?;

                            let mut state_dirty = reconcile.state_modified;
                            let mut activated_count = 0usize;
                            let mut activation_problem = None;
                            if activate_on_install {
                                if !report.touched_families.is_empty() {
                                    for fam_slug in &report.touched_families {
                                        yafa_state.set_family_active(fam_slug, true);
                                        state_dirty = true;
                                    }
                                } else if db.get_family_detail(&slug_inner).ok().flatten().is_some()
                                {
                                    yafa_state.set_family_active(&slug_inner, true);
                                    state_dirty = true;
                                }
                            }

                            if state_dirty {
                                yafa_state
                                    .save(&paths.state_file)
                                    .map_err(|e| e.to_string())?;
                            }

                            if activate_on_install {
                                let manager =
                                    PlatformFontManager::new().map_err(|e| e.to_string())?;
                                let sync_rep =
                                    sync_active_fonts(&manager, &paths, &db, &yafa_state)
                                        .map_err(|e| e.to_string())?;
                                activated_count = sync_rep.activated;
                                activation_problem = sync_rep.failure_summary();
                            }

                            let count = report.installed_files.len();
                            if let Some(problem) = activation_problem {
                                Ok(format!(
                                    "Installed {count} file(s). Activation failed for {problem}"
                                ))
                            } else if activate_on_install {
                                if activated_count > 0 {
                                    Ok(format!(
                                        "Installed & activated {count} file(s) for '{slug_inner}'."
                                    ))
                                } else {
                                    Ok(format!(
                                        "Installed {count} file(s) for '{slug_inner}' (active)."
                                    ))
                                }
                            } else {
                                Ok(format!(
                                    "Installed {count} file(s) for '{slug_inner}' (inactive)."
                                ))
                            }
                        })
                        .await
                        .map_err(|e| e.to_string())?
                    },
                    move |result| Message::InstallFinished {
                        slug: slug.clone(),
                        result,
                    },
                )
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
                slug,
                local_path,
                online_preview_url,
                text,
                font_size_px,
                max_width_px,
                foreground,
                background,
            } => {
                let renderer = Arc::clone(&self.renderer);
                let http = Arc::clone(&self.http);
                let sem = Arc::clone(&self.preview_semaphore);
                let latest_epoch = Arc::clone(&self.latest_render_epoch);
                let preview_dir = self
                    .state
                    .paths
                    .as_ref()
                    .map(|p| p.preview_cache_dir.clone());
                let max_mb = self.state.yafa_state.preferences.preview_cache_max_mb;

                Task::perform(
                    async move {
                        let Ok(_permit) = sem.acquire_owned().await else {
                            return (card_id, epoch, None);
                        };
                        // Bail out early if a newer render epoch has already superseded this task.
                        if epoch < latest_epoch.load(Ordering::Relaxed) {
                            return (card_id, epoch, None);
                        }

                        let cache_key = format!("v2:{slug}");
                        let Some((font_path, is_cached_online)) = resolve_font_path(
                            local_path,
                            online_preview_url,
                            preview_dir.clone(),
                            max_mb,
                            &cache_key,
                            http.as_ref(),
                        )
                        .await
                        else {
                            return (card_id, epoch, None);
                        };

                        if epoch < latest_epoch.load(Ordering::Relaxed) {
                            return (card_id, epoch, None);
                        }

                        let req = RenderRequest::new(
                            font_path.to_string_lossy().into_owned(),
                            text,
                            font_size_px,
                        )
                        .with_max_width(Some(max_width_px))
                        .with_colors(foreground, background)
                        .with_padding(6);

                        let result = render_with_self_heal(
                            renderer,
                            font_path,
                            req,
                            is_cached_online,
                            preview_dir,
                            max_mb,
                            cache_key,
                        )
                        .await;

                        (card_id, epoch, result)
                    },
                    |(card_id, epoch, opt)| match opt {
                        Some(bitmap) => Message::SpecimenRendered {
                            card_id,
                            epoch,
                            bitmap,
                        },
                        None => Message::SpecimenRenderFailed { card_id, epoch },
                    },
                )
            }
            AppEffect::RenderCardPreviewSpecimen {
                card_id,
                cache_slug,
                local_path,
                online_preview_url,
                text,
                font_size_px,
                max_width_px,
                variations,
                foreground,
                background,
            } => {
                let renderer = Arc::clone(&self.renderer);
                let http = Arc::clone(&self.http);
                let preview_dir = self
                    .state
                    .paths
                    .as_ref()
                    .map(|p| p.preview_cache_dir.clone());
                let max_mb = self.state.yafa_state.preferences.preview_cache_max_mb;

                Task::perform(
                    async move {
                        let cache_key = format!("v2:{cache_slug}");
                        let Some((font_path, is_cached_online)) = resolve_font_path(
                            local_path,
                            online_preview_url,
                            preview_dir.clone(),
                            max_mb,
                            &cache_key,
                            http.as_ref(),
                        )
                        .await
                        else {
                            return (card_id, None);
                        };

                        let req = RenderRequest::new(
                            font_path.to_string_lossy().into_owned(),
                            text,
                            font_size_px,
                        )
                        .with_variations(variations)
                        .with_max_width(Some(max_width_px))
                        .with_colors(foreground, background)
                        .with_padding(6);

                        let result = render_with_self_heal(
                            renderer,
                            font_path,
                            req,
                            is_cached_online,
                            preview_dir,
                            max_mb,
                            cache_key,
                        )
                        .await;
                        (card_id, result)
                    },
                    |(card_id, opt)| match opt {
                        Some(bitmap) => Message::CardPreviewRendered { card_id, bitmap },
                        None => Message::Noop,
                    },
                )
            }
            AppEffect::RenderDrawerSpecimen {
                slug,
                cache_slug,
                local_path,
                online_preview_url,
                text,
                font_size_px,
                variations,
                features,
                foreground,
                background,
            } => {
                let renderer = Arc::clone(&self.renderer);
                let http = Arc::clone(&self.http);
                let preview_dir = self
                    .state
                    .paths
                    .as_ref()
                    .map(|p| p.preview_cache_dir.clone());
                let max_mb = self.state.yafa_state.preferences.preview_cache_max_mb;

                Task::perform(
                    async move {
                        let cache_key = format!("v2:{cache_slug}");
                        let Some((font_path, is_cached_online)) = resolve_font_path(
                            local_path,
                            online_preview_url,
                            preview_dir.clone(),
                            max_mb,
                            &cache_key,
                            http.as_ref(),
                        )
                        .await
                        else {
                            return (slug, None);
                        };

                        let req = RenderRequest::new(
                            font_path.to_string_lossy().into_owned(),
                            text,
                            font_size_px,
                        )
                        .with_variations(variations)
                        .with_features(features)
                        .with_max_width(Some(1200))
                        .with_colors(foreground, background)
                        .with_padding(12);

                        let result = render_with_self_heal(
                            renderer,
                            font_path,
                            req,
                            is_cached_online,
                            preview_dir,
                            max_mb,
                            cache_key,
                        )
                        .await;

                        (slug, result)
                    },
                    |(slug, opt)| match opt {
                        Some(bitmap) => Message::DrawerSpecimenRendered { slug, bitmap },
                        None => Message::Noop,
                    },
                )
            }
            AppEffect::RenderGlyphSpecimen {
                slug,
                cache_slug,
                local_path,
                online_preview_url,
                text,
                font_size_px,
                variations,
                features,
                foreground,
                background,
            } => {
                let renderer = Arc::clone(&self.renderer);
                let http = Arc::clone(&self.http);
                let preview_dir = self
                    .state
                    .paths
                    .as_ref()
                    .map(|p| p.preview_cache_dir.clone());
                let max_mb = self.state.yafa_state.preferences.preview_cache_max_mb;

                Task::perform(
                    async move {
                        let cache_key = format!("v2:{cache_slug}");
                        let Some((font_path, is_cached_online)) = resolve_font_path(
                            local_path,
                            online_preview_url,
                            preview_dir.clone(),
                            max_mb,
                            &cache_key,
                            http.as_ref(),
                        )
                        .await
                        else {
                            return (slug, None);
                        };

                        let req = RenderRequest::new(
                            font_path.to_string_lossy().into_owned(),
                            text,
                            font_size_px,
                        )
                        .with_variations(variations)
                        .with_features(features)
                        .with_max_width(Some(1400))
                        .with_colors(foreground, background)
                        .with_padding(10);

                        let result = render_with_self_heal(
                            renderer,
                            font_path,
                            req,
                            is_cached_online,
                            preview_dir,
                            max_mb,
                            cache_key,
                        )
                        .await;

                        (slug, result)
                    },
                    |(slug, opt)| match opt {
                        Some(bitmap) => Message::GlyphSpecimenRendered { slug, bitmap },
                        None => Message::Noop,
                    },
                )
            }
            AppEffect::InspectFont {
                slug,
                cache_slug,
                local_path,
                online_preview_url,
            } => {
                let renderer = Arc::clone(&self.renderer);
                let http = Arc::clone(&self.http);
                let preview_dir = self
                    .state
                    .paths
                    .as_ref()
                    .map(|p| p.preview_cache_dir.clone());
                let max_mb = self.state.yafa_state.preferences.preview_cache_max_mb;

                Task::perform(
                    async move {
                        let cache_key = format!("v2:{cache_slug}");
                        let Some((font_path, _)) = resolve_font_path(
                            local_path,
                            online_preview_url,
                            preview_dir,
                            max_mb,
                            &cache_key,
                            http.as_ref(),
                        )
                        .await
                        else {
                            return (slug, None);
                        };

                        let font_key = font_path.to_string_lossy().into_owned();
                        let inspected = tokio::task::spawn_blocking(move || {
                            renderer.inspect_from_path(&font_key, &font_path, 0).ok()
                        })
                        .await
                        .ok()
                        .flatten();

                        (slug, inspected)
                    },
                    |(slug, opt)| match opt {
                        Some(inspection) => Message::FontInspected { slug, inspection },
                        None => Message::Noop,
                    },
                )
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

async fn resolve_font_path(
    local_path: Option<PathBuf>,
    online_preview_url: Option<String>,
    preview_dir: Option<PathBuf>,
    max_mb: u64,
    cache_key: &str,
    http: &ReqwestHttpClient,
) -> Option<(PathBuf, bool)> {
    if let Some(p) = local_path {
        return Some((p, false));
    }
    let (url, dir) = (online_preview_url?, preview_dir?);
    let cache = PreviewCache::from_mb(dir, max_mb);
    let p = cache
        .get_or_fetch_preview(cache_key, &url, None, http)
        .await
        .ok()?;
    Some((p, true))
}

async fn render_with_self_heal(
    renderer: Arc<FontRenderer>,
    font_path: PathBuf,
    req: RenderRequest,
    is_cached_online: bool,
    preview_dir: Option<PathBuf>,
    max_mb: u64,
    cache_key: String,
) -> Option<SpecimenBitmap> {
    tokio::task::spawn_blocking(move || {
        match renderer.render_from_path(&font_path, &req) {
            Ok(spec) => Some(SpecimenBitmap {
                width: spec.width,
                height: spec.height,
                rgba: spec.rgba.clone(),
            }),
            Err(_) => {
                // Auto-evict corrupted cached online preview files so they never stay permanently broken.
                if is_cached_online && let Some(dir) = preview_dir {
                    let cache = PreviewCache::from_mb(dir, max_mb);
                    cache.remove(&cache_key);
                    renderer.evict_font(&req.font_key);
                }
                None
            }
        }
    })
    .await
    .ok()
    .flatten()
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

//! Preferences and the window.

use std::collections::BTreeSet;
use std::path::PathBuf;

use yafa_core::{Appearance, NerdFontVariant, WindowGeometry};
use yafa_sources::CacheStats;

use super::{
    AppEffect, AppState, CanvasTheme, LoadStatus, MAX_SCALE_FACTOR, SyncScope, ToastNotice,
};
use crate::installs::InstallJob;
use crate::theme::Palette;

impl AppState {
    /// Changes the look of the window. Previews follow a theme that is dark or light, but can be
    /// switched on their own afterwards.
    pub(crate) fn set_appearance(&mut self, appearance: Appearance, effects: &mut Vec<AppEffect>) {
        if self.appearance == appearance {
            return;
        }
        let colors = self.canvas_colors();
        if self.appearance.theme != appearance.theme {
            self.canvas_theme = CanvasTheme::matching(appearance.theme);
        }
        self.appearance = appearance;
        effects.push(AppEffect::SaveAppearance(appearance));
        if self.canvas_colors() != colors {
            effects.extend(self.render_everything_again());
        }
    }

    /// The colors around previews.
    pub fn canvas_palette(&self) -> Palette {
        Palette::of_canvas(self.appearance, self.canvas_theme)
    }

    /// Text and background of rendered previews. The contrast is left out, or every movement of
    /// its slider would render all of them again.
    pub fn canvas_colors(&self) -> ([u8; 4], [u8; 4]) {
        let appearance = Appearance {
            contrast: 0,
            ..self.appearance
        };
        let colors = Palette::of_canvas(appearance, self.canvas_theme);
        (
            colors.text_primary.into_rgba8(),
            colors.bg_base.into_rgba8(),
        )
    }

    /// Like [`Self::canvas_colors`] for text on font cards, where the card shows through.
    pub fn card_colors(&self) -> ([u8; 4], [u8; 4]) {
        let (foreground, [r, g, b, _]) = self.canvas_colors();
        (foreground, [r, g, b, 0])
    }

    pub(super) fn toggle_nerd_font_extra(
        &mut self,
        variant: NerdFontVariant,
        effects: &mut Vec<AppEffect>,
    ) {
        let extras = &mut self.yafa_state.preferences.nerd_font_extras;
        if !extras.remove(&variant) {
            extras.insert(variant);
        }
        effects.push(AppEffect::SaveStateOnly);
    }

    pub(super) fn toggle_provider(&mut self, provider_id: String, effects: &mut Vec<AppEffect>) {
        let was_disabled = self
            .yafa_state
            .preferences
            .disabled_providers
            .remove(&provider_id);
        if !was_disabled {
            self.yafa_state
                .preferences
                .disabled_providers
                .insert(provider_id.clone());
        }
        self.rebuild_filtered_cards();
        effects.push(AppEffect::SaveStateOnly);
        // If the user just enabled a provider with zero cached entries, trigger a sync so
        // its catalog populates automatically without needing a manual Refresh click.
        if was_disabled
            && self.catalog_status != LoadStatus::Loading
            && self.cached_count_for_provider(&provider_id) == 0
            && !self.is_syncing_catalog
        {
            self.is_syncing_catalog = true;
            self.status_banner = Some("Syncing newly enabled provider…".to_string());
            effects.push(AppEffect::SyncCatalog(SyncScope::Only(BTreeSet::from([
                provider_id,
            ]))));
        }
        effects.extend(self.schedule_visible_renders());
    }

    pub(super) fn window_resized(&mut self, width: u32, height: u32, effects: &mut Vec<AppEffect>) {
        if width >= 640 && height >= 480 {
            let prev_height = self.last_window_height.replace(height);
            let next_viewport = match prev_height {
                Some(old_h) if old_h == height => self.viewport_height,
                Some(old_h) => (self.viewport_height + (height as f32 - old_h as f32)).max(320.0),
                None => (height as f32 - 140.0).max(320.0),
            };
            let grew = next_viewport > self.viewport_height;
            self.viewport_height = next_viewport;
            if grew {
                effects.extend(self.schedule_visible_renders());
            }

            let mut geom = self.window_geometry.unwrap_or(WindowGeometry {
                width,
                height,
                x: None,
                y: None,
            });
            geom.width = width;
            geom.height = height;
            if self.window_geometry != Some(geom) {
                self.window_geometry = Some(geom);
                effects.push(AppEffect::SaveWindowGeometry(geom));
            }
        }
    }

    pub(super) fn scale_factor_changed(&mut self, scale: f32, effects: &mut Vec<AppEffect>) {
        let scale = scale.clamp(1.0, MAX_SCALE_FACTOR);
        if scale != self.scale_factor {
            self.scale_factor = scale;
            effects.extend(self.render_everything_again());
        }
    }

    pub(super) fn window_moved(&mut self, x: i32, y: i32, effects: &mut Vec<AppEffect>) {
        let mut geom = self.window_geometry.unwrap_or(WindowGeometry {
            width: 1320,
            height: 860,
            x: None,
            y: None,
        });
        geom.x = Some(x);
        geom.y = Some(y);
        if self.window_geometry != Some(geom) {
            self.window_geometry = Some(geom);
            effects.push(AppEffect::SaveWindowGeometry(geom));
        }
    }

    pub(super) fn toggle_edit_previews(&mut self, effects: &mut Vec<AppEffect>) {
        let edit = &mut self.yafa_state.preferences.edit_previews;
        *edit = !*edit;
        if !*edit {
            self.active_preview = None;
        }
        effects.push(AppEffect::SaveStateOnly);
    }

    pub(super) fn set_preview_cache_cap_mb(&mut self, cap_mb: u64, effects: &mut Vec<AppEffect>) {
        let clamped = cap_mb.clamp(50, 2048);
        if self.yafa_state.preferences.preview_cache_max_mb != clamped {
            self.yafa_state.preferences.preview_cache_max_mb = clamped;
            effects.push(AppEffect::SaveStateOnly);
        }
    }

    pub(super) fn preview_cache_cleared(&mut self, result: Result<CacheStats, String>) {
        match result {
            Ok(freed) => {
                self.preview_cache_stats = Some(CacheStats::default());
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
                self.notify(ToastNotice::info(msg));
            }
            Err(err) => {
                let msg = format!("Could not clear preview cache: {err}");
                self.notify(ToastNotice::warning(msg));
            }
        }
    }

    pub(super) fn new_library_folder_picked(
        &mut self,
        new_root: PathBuf,
        effects: &mut Vec<AppEffect>,
    ) {
        if self
            .paths
            .as_ref()
            .is_some_and(|current| current.root == new_root)
        {
            return;
        }
        if self.installs.iter().any(InstallJob::is_running) {
            self.notify(ToastNotice::warning(
                "Fonts are still being installed. Wait for them or cancel them first.",
            ));
            return;
        }
        self.show_settings = false;
        self.installs.clear();
        self.leave_library();
        self.switching_to = Some(new_root.clone());
        self.status_banner = Some("Switching library folder…".to_string());
        effects.push(AppEffect::BootstrapLibrary(new_root));
    }
}

//! Preferences and the window.

use std::collections::BTreeSet;
use std::path::PathBuf;

use iced::Color;
use yafa_core::{Appearance, NerdFontVariant, WindowGeometry, format_hex_color, parse_hex_color};
use yafa_sources::CacheStats;

use super::{
    AppEffect, AppState, CanvasTheme, ColorPanel, LoadStatus, MAX_SCALE_FACTOR, PreviewInk,
    SWITCHING_LIBRARY, SyncScope, ToastNotice,
};
use crate::installs::InstallJob;
use crate::theme::Palette;

impl AppState {
    /// Changes the look of the window. Previews follow a palette that is dark or light, but can be
    /// switched on their own afterwards.
    pub(crate) fn set_appearance(&mut self, appearance: Appearance, effects: &mut Vec<AppEffect>) {
        if self.appearance == appearance {
            return;
        }
        let colors = self.canvas_colors();
        let is_new_design = self.appearance.design != appearance.design;
        if self.appearance.palette != appearance.palette {
            self.canvas_theme = CanvasTheme::matching(appearance.palette);
        }
        if self.appearance.icon != appearance.icon {
            effects.push(AppEffect::ShowIcon(appearance.icon));
        }
        self.appearance = appearance;
        effects.push(AppEffect::SaveAppearance(appearance));
        if self.canvas_colors() != colors {
            effects.extend(self.render_everything_again());
        } else if is_new_design {
            // Cards can have another height.
            effects.extend(self.schedule_visible_renders());
        }
    }

    /// The colors around previews: those of the palette, or what the user has chosen instead.
    pub fn canvas_palette(&self) -> Palette {
        self.canvas_palette_with(self.appearance)
    }

    fn canvas_palette_with(&self, appearance: Appearance) -> Palette {
        let theme = Palette::of_canvas(appearance, self.canvas_theme);
        let preferences = &self.yafa_state.preferences;
        match (preferences.preview_fg, preferences.preview_bg) {
            (None, None) => theme,
            (text, background) => {
                let color = |[r, g, b, _]: [u8; 4]| Color::from_rgb8(r, g, b);
                Palette::of_two(
                    text.map_or(theme.text_primary, color),
                    background.map_or(theme.bg_base, color),
                    appearance.contrast_amount(),
                )
            }
        }
    }

    pub fn has_preview_colors(&self) -> bool {
        let preferences = &self.yafa_state.preferences;
        preferences.preview_fg.is_some() || preferences.preview_bg.is_some()
    }

    /// Text and background of previews as the user has chosen them, `None` for the palette's.
    pub(super) fn set_preview_colors(
        &mut self,
        text: Option<[u8; 4]>,
        background: Option<[u8; 4]>,
        effects: &mut Vec<AppEffect>,
    ) {
        let preferences = &mut self.yafa_state.preferences;
        if (preferences.preview_fg, preferences.preview_bg) != (text, background) {
            preferences.preview_fg = text;
            preferences.preview_bg = background;
            effects.push(AppEffect::SaveStateOnly);
            effects.extend(self.render_everything_again());
        }
    }

    pub(super) fn toggle_color_panel(&mut self) {
        self.color_panel = match self.color_panel {
            Some(_) => None,
            None => Some(self.colors_as_text()),
        };
    }

    fn colors_as_text(&self) -> ColorPanel {
        let (text, background) = self.canvas_colors();
        ColorPanel {
            text: format_hex_color(text),
            background: format_hex_color(background),
        }
    }

    /// After a choice in the panel, its text fields say which colors these are.
    pub(super) fn choose_preview_colors(
        &mut self,
        colors: Option<([u8; 4], [u8; 4])>,
        effects: &mut Vec<AppEffect>,
    ) {
        let (text, background) = colors.unzip();
        self.set_preview_colors(text, background, effects);
        if self.color_panel.is_some() {
            self.color_panel = Some(self.colors_as_text());
        }
    }

    pub(super) fn preview_color_typed(
        &mut self,
        ink: PreviewInk,
        input: String,
        effects: &mut Vec<AppEffect>,
    ) {
        let Some(panel) = &mut self.color_panel else {
            return;
        };
        // On the way to six digits there are three of them, which would be a color as well.
        let digits = input.trim().trim_start_matches('#').len();
        let color = parse_hex_color(&input).filter(|_| digits == 6);
        match ink {
            PreviewInk::Text => panel.text = input,
            PreviewInk::Background => panel.background = input,
        }
        if let Some(color) = color {
            self.set_preview_color(ink, color, effects);
        }
    }

    /// Enter in one of the text fields, where `#RGB` is enough.
    pub(super) fn preview_color_entered(&mut self, ink: PreviewInk, effects: &mut Vec<AppEffect>) {
        let Some(panel) = &self.color_panel else {
            return;
        };
        let input = match ink {
            PreviewInk::Text => &panel.text,
            PreviewInk::Background => &panel.background,
        };
        if let Some(color) = parse_hex_color(input) {
            self.set_preview_color(ink, color, effects);
            self.color_panel = Some(self.colors_as_text());
        }
    }

    fn set_preview_color(&mut self, ink: PreviewInk, color: [u8; 4], effects: &mut Vec<AppEffect>) {
        let preferences = &self.yafa_state.preferences;
        let (text, background) = (preferences.preview_fg, preferences.preview_bg);
        match ink {
            PreviewInk::Text => self.set_preview_colors(Some(color), background, effects),
            PreviewInk::Background => self.set_preview_colors(text, Some(color), effects),
        }
    }

    /// Dark previews instead of light ones or the other way round. The user's own colors are
    /// swapped for that.
    pub(super) fn toggle_canvas_theme(&mut self, effects: &mut Vec<AppEffect>) {
        if self.has_preview_colors() {
            let (text, background) = self.canvas_colors();
            self.choose_preview_colors(Some((background, text)), effects);
        } else {
            self.canvas_theme = self.canvas_theme.toggled();
            effects.extend(self.render_everything_again());
        }
    }

    /// Text and background of rendered previews. The contrast is left out, or every movement of
    /// its slider would render all of them again.
    pub fn canvas_colors(&self) -> ([u8; 4], [u8; 4]) {
        let appearance = Appearance {
            contrast: 0,
            ..self.appearance
        };
        let colors = self.canvas_palette_with(appearance);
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
        self.context_menu = None;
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

            let compare_width = self.compare_text_width();
            let geometry = WindowGeometry {
                width,
                height,
                ..self.window_geometry.unwrap_or(WindowGeometry::DEFAULT)
            };
            self.window_geometry = Some(geometry);
            effects.push(AppEffect::CheckMaximized);
            if self.compare_text_width() != compare_width {
                effects.extend(self.compare_render_effects());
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
        let geometry = WindowGeometry {
            x: Some(x),
            y: Some(y),
            ..self.window_geometry.unwrap_or(WindowGeometry::DEFAULT)
        };
        self.window_geometry = Some(geometry);
        effects.push(AppEffect::CheckMaximized);
    }

    /// After the window was moved or resized. A maximized window is a bit larger than the screen,
    /// so its own size and position are useless for the next start.
    pub(super) fn window_placed(&mut self, maximized: bool, effects: &mut Vec<AppEffect>) {
        let old = self.remembered_window;
        let geometry = if maximized {
            old.unwrap_or(WindowGeometry::DEFAULT)
        } else {
            self.window_geometry.unwrap_or(WindowGeometry::DEFAULT)
        };
        let geometry = WindowGeometry {
            maximized,
            ..geometry
        };
        if old != Some(geometry) {
            self.remembered_window = Some(geometry);
            effects.push(AppEffect::SaveWindowGeometry(geometry));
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
        if !self.copying_system_fonts.is_empty() {
            self.notify(ToastNotice::warning(
                "System fonts are still being copied. Try again in a moment.",
            ));
            return;
        }
        self.show_settings = false;
        self.installs.clear();
        self.leave_library();
        self.switching_to = Some(new_root.clone());
        self.status_banner = Some(SWITCHING_LIBRARY.to_string());
        effects.push(AppEffect::BootstrapLibrary(new_root));
    }
}

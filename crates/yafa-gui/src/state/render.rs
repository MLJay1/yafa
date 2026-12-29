//! How large the cards are, and which images have to be rendered.

use std::ops::Range;

use yafa_core::WindowGeometry;

use crate::design::Shape;

use super::{
    AppEffect, AppState, CARD_FOOTER_HEIGHT, CARD_HEADER_HEIGHT, CARD_PADDING, CARD_SPACING,
    CardSpecimen, DEFAULT_HEADLINE_TEXT, DEFAULT_PANGRAM_TEXT, GRID_MARGIN,
    MAX_CACHED_CARD_SPECIMENS, MAX_CARD_SPECIMEN_BYTES, MAX_EDITED_WIDTH_PX,
    MIN_CACHED_CARD_SPECIMENS, SIDEBAR_WIDTH, SamplePreset, Screen,
};

impl AppState {
    /// Effective number of grid columns (`1` for the list).
    pub fn effective_columns(&self) -> usize {
        self.layout().columns()
    }

    /// How wide a card is in the grid.
    pub fn card_width(&self) -> f32 {
        let window = self.window_geometry.unwrap_or(WindowGeometry::DEFAULT);
        let width = window.width as f32 - SIDEBAR_WIDTH - 2.0 * self.grid_inset();
        width / self.effective_columns() as f32 - self.card_gap()
    }

    /// The empty space between two cards. Half of it is around each of them.
    pub(crate) fn card_gap(&self) -> f32 {
        let shape = Shape::of(self.appearance.design);
        if self.layout().is_list() {
            shape.row_gap
        } else {
            shape.card_gap
        }
    }

    /// The space beside the grid.
    pub(crate) fn grid_inset(&self) -> f32 {
        match self.card_gap() {
            0.0 => 0.0,
            gap => GRID_MARGIN - gap / 2.0,
        }
    }

    /// Effective specimen font size used for rendering cards (capped in Compact List mode
    /// so single-line rows stay dense and crisp).
    pub fn effective_render_font_size(&self) -> f32 {
        if self.layout().is_list() {
            (self.font_size_px * 0.65).clamp(16.0, 34.0)
        } else {
            self.font_size_px
        }
    }

    /// Dynamically computes card height based on the active preview font size so
    /// small sizes pack more fonts on screen and large sizes give spacious showcases.
    /// Includes [`Self::card_gap`].
    pub fn card_height(&self) -> f32 {
        if self.layout().is_list() {
            self.card_gap() + (self.effective_render_font_size() * 1.55).clamp(46.0, 64.0)
        } else {
            self.card_gap()
                + self.preview_area_height()
                + CARD_HEADER_HEIGHT
                + CARD_FOOTER_HEIGHT
                + 2.0 * (CARD_PADDING + CARD_SPACING)
        }
    }

    pub fn preview_area_height(&self) -> f32 {
        if self.layout().is_list() {
            (self.card_height() - self.card_gap() - 12.0).max(28.0)
        } else {
            (self.font_size_px * 1.45).clamp(40.0, 210.0)
        }
    }

    pub fn max_render_width_px(&self) -> u32 {
        if self.layout().is_list() {
            920
        } else {
            match self.effective_columns() {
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

    /// Computes the virtualized row range `[start_row..end_row)` for the current layout.
    pub fn visible_row_range(&self, total_cards: usize) -> Range<usize> {
        if total_cards == 0 {
            return 0..0;
        }
        let cols = self.effective_columns();
        let total_rows = total_cards.div_ceil(cols);
        let h = self.card_height().max(1.0);
        let max_scroll = (total_rows as f32 * h - self.viewport_height).max(0.0);
        let effective_scroll = self.scroll_offset_y.clamp(0.0, max_scroll);
        let first_visible = (effective_scroll / h).floor() as usize;
        let visible_rows = (self.viewport_height.max(h) / h).ceil() as usize;

        let start = first_visible
            .saturating_sub(self.overscan_rows)
            .min(total_rows);
        let end = (first_visible + visible_rows + self.overscan_rows).min(total_rows);
        start..end
    }

    /// Another view can have another layout, for which all images have to be rendered again.
    fn follow_layout(&mut self) -> Vec<AppEffect> {
        let layout = self.layout();
        if !layout.is_list() {
            self.last_columns = Some(layout);
        }
        let old = std::mem::replace(&mut self.shown_layout, layout);
        if old == layout {
            return Vec::new();
        }
        self.bump_render_epoch();
        let mut effects = Vec::from_iter(self.active_preview_render_effect());
        if old.is_list() != layout.is_list() {
            self.scroll_offset_y = 0.0;
            effects.push(AppEffect::ScrollToTop);
        }
        effects
    }

    /// Schedules off-thread specimen renders for visible cards whose cached epoch is stale.
    pub fn schedule_visible_renders(&mut self) -> Vec<AppEffect> {
        if self.screen != Screen::Workspace {
            return Vec::new();
        }
        let mut effects = self.follow_layout();
        let cols = self.effective_columns();
        let total = self.cached_cards.len();
        let row_range = self.visible_row_range(total);
        let start_idx = (row_range.start * cols).min(total);
        let end_idx = (row_range.end * cols).min(total);

        let (fg, bg) = self.card_colors();
        let max_width = self.max_render_width_px();
        let render_size_px = self.effective_render_font_size();
        let epoch = self.render_epoch;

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
        let size = |specimen: &CardSpecimen| specimen.bitmap.rgba.len();
        let mut count = self.specimens.len();
        let mut bytes: usize = self.specimens.values().map(size).sum();
        let is_too_much = |count, bytes| {
            count > MAX_CACHED_CARD_SPECIMENS
                || bytes > MAX_CARD_SPECIMEN_BYTES && count > MIN_CACHED_CARD_SPECIMENS
        };
        if !is_too_much(count, bytes) {
            return Vec::new();
        }
        let mut by_age: Vec<(u64, usize, String)> = self
            .specimens
            .iter()
            .map(|(id, specimen)| (specimen.last_used, size(specimen), id.clone()))
            .collect();
        by_age.sort_unstable();

        let mut evicted = Vec::new();
        for (_, size, id) in by_age {
            if !is_too_much(count, bytes) {
                break;
            }
            self.specimens.remove(&id);
            count -= 1;
            bytes -= size;
            evicted.push(id);
        }
        evicted
    }

    pub(super) fn bump_render_epoch(&mut self) {
        self.render_epoch = self.render_epoch.wrapping_add(1);
        self.in_flight_renders.clear();
        // Intentionally retain `self.specimens` (stale-while-revalidate) to avoid blank flashes.
    }

    /// Everything on screen, after something changed that affects all images.
    pub(super) fn render_everything_again(&mut self) -> Vec<AppEffect> {
        self.bump_render_epoch();
        let mut effects = self.schedule_visible_renders();
        effects.extend(self.active_preview_render_effect());
        effects.extend(self.drawer_render_effect());
        effects.extend(self.drawer_glyph_render_effect());
        effects.extend(self.compare_render_effects());
        effects
    }

    pub(super) fn active_preview_render_effect(&self) -> Option<AppEffect> {
        let preview = self.active_preview.as_ref()?;
        let font = preview
            .font()
            .filter(|font| !self.failed_previews.contains(font))?;
        let (fg, bg) = self.card_colors();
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

    /// Rebuilds the cards after something they show has changed.
    pub(crate) fn update_cards(&mut self, effects: &mut Vec<AppEffect>) {
        self.rebuild_filtered_cards();
        effects.extend(self.schedule_visible_renders());
    }
}

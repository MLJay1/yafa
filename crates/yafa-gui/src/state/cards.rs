//! What happens on the cards: moving between them, and editing text in a preview.

use std::collections::HashSet;

use yafa_core::slugify_family;
use yafa_os::SystemFontEntry;
use yafa_sources::{FontSourceOffer, LocalStatus};

use super::{
    AppEffect, AppState, CardPreviewState, CardSpecimen, FontCardItem, MAX_INSTALL_LIST_HEIGHT,
    NavView, PreviewFont, PreviewStyleOption, RenderedText, SamplePreset, Screen, SpecimenBitmap,
    WeightAxis, default_style_index, local_style_options, online_style_options, same_style_index,
    style_label,
};
use crate::selection::{BatchAction, shows_selection_bar};

impl AppState {
    pub(crate) fn build_style_options(&self, card: &FontCardItem) -> Vec<PreviewStyleOption> {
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
                        face_index: e.face_index,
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
        for alt in &card.alternative_sources {
            let styles = online_style_options(alt);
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
            face_index: card.local_face_index,
            online_preview_url: card.online_preview_url.clone(),
        }]
    }

    pub(super) fn escape_pressed(&mut self) {
        // Strictly match the top-to-bottom visual modal z-order in `view_workspace`.
        if self.context_menu.take().is_some() {
        } else if self.confirm.is_some() {
            self.confirm = None;
        } else if !self.pending_collisions.is_empty() {
            // Blocking collision modal requires an explicit decision; do not leak Escape behind it.
        } else if self.show_shortcuts {
            self.show_shortcuts = false;
        } else if self.show_activity {
            self.show_activity = false;
        } else if self.link_import.is_some() {
            self.link_import = None;
        } else if self.linking.is_some() {
            self.linking = None;
        } else if self.doubles.is_some() {
            self.doubles = None;
        } else if self.color_panel.is_some() {
            self.color_panel = None;
        } else if self.show_settings {
            // First only what is being changed there.
            if self.shortcut_edit.take().is_none() {
                self.show_settings = false;
            }
        } else if self.show_compare {
            self.show_compare = false;
        } else if let Some(drawer) = &mut self.drawer
            && let Some(editor) = &drawer.editor
            && !editor.is_changed()
        {
            drawer.editor = None;
        } else if self.drawer.is_some() {
            self.close_drawer();
        } else if self.renaming_collection.is_some() {
            self.renaming_collection = None;
        } else if self.show_filters {
            self.show_filters = false;
        } else if self.active_preview.is_some() {
            self.active_preview = None;
        } else if self.batch_tag_input.is_some() {
            self.batch_tag_input = None;
        } else {
            self.clear_selection();
        }
    }

    /// About how much of the grid's lower edge lies behind the installs and the selection bar.
    pub(crate) fn covered_height(&self) -> f32 {
        const GAP: f32 = 10.0;
        const MARGIN: f32 = 24.0;
        let mut height = 0.0;
        if shows_selection_bar(self) {
            height += 50.0 + GAP;
            if self.batch_tag_input.is_some() {
                height += 38.0;
            }
        }
        if self.install_lines() > 0 {
            let lines = self.install_lines() as f32 * 42.0;
            height += lines.min(MAX_INSTALL_LIST_HEIGHT) + 20.0 + GAP;
        }
        if height > 0.0 { height + MARGIN } else { 0.0 }
    }

    pub(super) fn focus_move(&mut self, dx: i32, dy: i32, effects: &mut Vec<AppEffect>) {
        if self.screen != Screen::Workspace
            || self.has_modal_open()
            || self.active_preview.is_some()
            || self.cached_cards.is_empty()
        {
            return;
        }
        let len = self.cached_cards.len();
        let cols = self.effective_columns();
        let card_h = self.card_height().max(1.0);
        let next = match self.focused_card_idx {
            Some(cur) => {
                let delta = dx + dy * (cols as i32);
                (cur as i32 + delta).clamp(0, len as i32 - 1) as usize
            }
            None => {
                let first_row = (self.scroll_offset_y.max(0.0) / card_h).floor() as usize;
                (first_row * cols).min(len - 1)
            }
        };
        self.focus_card(next);
        let row_top = (next / cols) as f32 * card_h;
        let row_bottom = row_top + card_h;
        let visible_height = (self.viewport_height - self.covered_height()).max(card_h);
        if row_top < self.scroll_offset_y {
            self.scroll_offset_y = row_top;
            effects.push(AppEffect::ScrollToY(row_top));
            effects.extend(self.schedule_visible_renders());
        } else if row_bottom > self.scroll_offset_y + visible_height {
            let target_y = (row_bottom - visible_height).max(0.0);
            self.scroll_offset_y = target_y;
            effects.push(AppEffect::ScrollToY(target_y));
            effects.extend(self.schedule_visible_renders());
        }
    }

    pub(super) fn focus_open_selected(&mut self, effects: &mut Vec<AppEffect>) {
        if self.screen == Screen::Workspace
            && !self.has_modal_open()
            && self.active_preview.is_none()
            && let Some(card_id) = self
                .focused_card_idx
                .and_then(|idx| self.cached_cards.get(idx))
                .map(|c| c.id.clone())
        {
            self.open_drawer(card_id, effects);
        }
    }

    pub(super) fn focus_toggle_active(&mut self, effects: &mut Vec<AppEffect>) {
        if self.screen == Screen::Workspace
            && !self.has_modal_open()
            && self.active_preview.is_none()
            && self.selected_cards.len() > 1
        {
            let action = if self.selection_summary().inactive > 0 {
                BatchAction::Activate
            } else {
                BatchAction::Deactivate
            };
            effects.extend(self.run_batch(action));
        } else if self.screen == Screen::Workspace
            && !self.has_modal_open()
            && self.active_preview.is_none()
            && let Some(card) = self
                .focused_card_idx
                .and_then(|idx| self.cached_cards.get(idx))
                .cloned()
            && card.source_view != NavView::System
            && card.local_status != LocalStatus::NotInstalled
        {
            self.toggle_family_active(card.slug.clone(), effects);
        }
    }

    pub(super) fn delete_pressed(&mut self, effects: &mut Vec<AppEffect>) {
        if self.screen == Screen::Workspace
            && !self.has_modal_open()
            && self.active_preview.is_none()
        {
            effects.extend(self.run_batch(BatchAction::Uninstall));
        }
    }

    pub(super) fn activate_card_preview(&mut self, card_id: String, effects: &mut Vec<AppEffect>) {
        let is_selecting = self.modifiers.command() || self.modifiers.shift();
        if is_selecting || !self.yafa_state.preferences.edit_previews {
            self.press_card(&card_id);
            return;
        }
        if self
            .active_preview
            .as_ref()
            .is_some_and(|p| p.card_id == card_id)
        {
            effects.push(AppEffect::FocusCardPreviewInput);
            return;
        }
        self.press_card(&card_id);
        if let Some(card) = self.cached_cards.iter().find(|c| c.id == card_id) {
            let card = FontCardItem::clone(card);
            let styles = self.build_style_options(&card);
            let default_idx = default_style_index(&styles);
            let text = self.display_text_for_card(&card.name);
            // The image at hand is shown until there is one with cursor positions.
            let rendered = self.specimens.get(&card.id).map(|specimen| RenderedText {
                text: text.clone(),
                bitmap: specimen.bitmap.clone(),
                caret_stops: Vec::new(),
            });

            self.active_preview = Some(CardPreviewState {
                card_id: card.id,
                slug: card.slug,
                font_name: card.name,
                text,
                styles,
                style_idx: default_idx,
                weight_axis: WeightAxis::of(&card.axes),
                default_local_path: card.local_preview_path,
                default_local_face_index: card.local_face_index,
                default_online_url: card.online_preview_url,
                rendered,
            });
            // A click is also a request to try again.
            if let Some(font) = self.active_preview.as_ref().and_then(|p| p.font()) {
                self.failed_previews.remove(&font);
            }

            effects.push(AppEffect::FocusCardPreviewInput);
            effects.extend(self.active_preview_render_effect());
        }
    }

    /// Shows a font wherever its preview was missing until now.
    pub(super) fn package_loaded(
        &mut self,
        url: String,
        result: Result<(), String>,
        effects: &mut Vec<AppEffect>,
    ) {
        if !self.loading_packages.remove(&url) {
            return;
        }
        let is_it = |offer: &FontSourceOffer| offer.package_url() == Some(&url);
        let mut name = None;
        for family in &mut self.online_families {
            let mut is_found = false;
            for offer in family.offers_mut().filter(|offer| is_it(offer)) {
                is_found = true;
                if result.is_ok() {
                    offer.preview_font_url = Some(url.clone());
                }
            }
            if is_found {
                name = Some(family.name.clone());
            }
        }
        if let Err(problem) = result {
            let font = name.as_deref().unwrap_or("the font");
            self.report_failure(format!("No preview of {font}: {problem}"));
            return;
        }
        if let Some(preview) = &mut self.active_preview
            && preview.font().is_none()
            && self
                .cached_cards
                .iter()
                .any(|card| card.id == preview.card_id && card.package_url() == Some(&url))
        {
            preview.default_online_url = Some(url.clone());
            effects.extend(self.active_preview_render_effect());
        }
        if let Some(drawer) = &mut self.drawer
            && drawer.package_url() == Some(&url)
        {
            for offer in drawer.offers.iter_mut().filter(|offer| is_it(offer)) {
                offer.preview_font_url = Some(url.clone());
            }
            drawer.online_preview_url = Some(url.clone());
            effects.extend(self.drawer_render_effect());
            effects.extend(self.drawer_inspect_effect());
            effects.extend(self.drawer_coverage_effect());
        }
        self.rebuild_filtered_cards();
        effects.extend(self.schedule_visible_renders());
    }

    /// Shows the new files of the font whose preview is being edited.
    pub(super) fn refresh_edited_preview(
        &mut self,
        changed: &HashSet<String>,
        effects: &mut Vec<AppEffect>,
    ) {
        let (Some(preview), Some(paths)) = (&mut self.active_preview, &self.paths) else {
            return;
        };
        if preview.card_id.starts_with("system:") || !changed.contains(&preview.slug) {
            return;
        }
        if let Some(files) = self.local_files_by_family.get(&preview.slug) {
            let styles = local_style_options(files, paths);
            preview.style_idx = same_style_index(preview.active_style(), &styles);
            preview.styles = styles;
            preview.default_local_path = self.local_preview_files.get(&preview.slug).cloned();
            effects.extend(self.active_preview_render_effect());
        }
    }

    pub(super) fn card_preview_weight_changed(&mut self, val: f32, effects: &mut Vec<AppEffect>) {
        if let Some(preview) = &mut self.active_preview
            && let Some(axis) = &mut preview.weight_axis
        {
            axis.set(val);
        }
        effects.extend(self.active_preview_render_effect());
    }

    pub(super) fn card_preview_select_style(&mut self, idx: usize, effects: &mut Vec<AppEffect>) {
        if let Some(preview) = &mut self.active_preview
            && idx < preview.styles.len()
        {
            preview.style_idx = idx;
            if let Some(font) = preview.font() {
                self.failed_previews.remove(&font);
            }
        }
        effects.extend(self.active_preview_render_effect());
    }

    pub(super) fn card_preview_apply_to_all(&mut self, effects: &mut Vec<AppEffect>) {
        if let Some(preview) = &self.active_preview {
            let text = preview.text.clone();
            if text.trim().is_empty() {
                self.sample_preset = SamplePreset::Names;
                self.sample_text.clear();
                self.yafa_state.preferences.sample_text = None;
            } else {
                self.sample_preset = SamplePreset::Custom;
                self.sample_text = text.clone();
                self.yafa_state.preferences.sample_text = Some(text);
            }
            self.bump_render_epoch();
            effects.push(AppEffect::SaveStateOnly);
            effects.extend(self.schedule_visible_renders());
        }
    }

    pub(super) fn card_preview_reset(&mut self, effects: &mut Vec<AppEffect>) {
        if let Some(preview) = &mut self.active_preview {
            let default_text = preview.font_name.clone();
            preview.text = default_text;
            preview.style_idx = default_style_index(&preview.styles);
            if let Some(axis) = &mut preview.weight_axis {
                axis.value = axis.initial;
            }
        }
        effects.extend(self.active_preview_render_effect());
    }

    pub(super) fn card_preview_rendered(
        &mut self,
        card_id: String,
        font: PreviewFont,
        rendered: RenderedText,
    ) {
        if let Some(preview) = &mut self.active_preview
            && preview.card_id == card_id
            && preview.font() == Some(font)
        {
            preview.rendered = Some(rendered);
        }
    }

    pub(super) fn viewport_scrolled(
        &mut self,
        offset_y: f32,
        viewport_height: f32,
        effects: &mut Vec<AppEffect>,
    ) {
        let offset_y = offset_y.max(0.0);
        if offset_y != self.scroll_offset_y {
            self.context_menu = None;
        }
        self.scroll_offset_y = offset_y;
        if viewport_height > 0.0 {
            self.viewport_height = viewport_height;
        }
        effects.extend(self.schedule_visible_renders());
    }

    pub(super) fn specimen_rendered(
        &mut self,
        card_id: String,
        epoch: u64,
        bitmap: SpecimenBitmap,
    ) {
        if self.in_flight_renders.get(&card_id) == Some(&epoch) {
            self.in_flight_renders.remove(&card_id);
        }
        let should_insert = self
            .specimens
            .get(&card_id)
            .is_none_or(|existing| epoch >= existing.epoch);
        if should_insert {
            self.specimen_lru_tick = self.specimen_lru_tick.wrapping_add(1);
            let tick = self.specimen_lru_tick;
            self.specimens.insert(
                card_id,
                CardSpecimen {
                    epoch,
                    last_used: tick,
                    bitmap,
                },
            );
        }
    }
}

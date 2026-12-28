//! Searching, filtering and sorting the cards, and collections.

use std::collections::HashSet;

use yafa_core::normalize_tag;

use super::{
    AppEffect, AppState, DEFAULT_FONT_SIZE_PX, MAX_FONT_SIZE_PX, MIN_FONT_SIZE_PX, NavView,
    SamplePreset, SortOrder, SystemOriginFilter, ToastNotice, UndoAction, default_sort_for_view,
};

impl AppState {
    pub(super) fn select_view(&mut self, view: NavView, effects: &mut Vec<AppEffect>) {
        self.active_view = view;
        self.choose_start_view = false;
        if !self.sort_order_custom {
            self.sort_order = default_sort_for_view(view);
        }
        self.failed_previews.clear();
        self.favorites_only = false;
        self.selected_collection = None;
        self.renaming_collection = None;
        self.active_preview = None;
        self.clear_selection();
        self.scroll_offset_y = 0.0;
        self.rebuild_filtered_cards();
        effects.push(AppEffect::ScrollToTop);
        effects.extend(self.schedule_visible_renders());
    }

    pub(super) fn set_system_origin_filter(
        &mut self,
        filter: SystemOriginFilter,
        effects: &mut Vec<AppEffect>,
    ) {
        self.system_origin_filter = filter;
        self.scroll_offset_y = 0.0;
        self.rebuild_filtered_cards();
        effects.push(AppEffect::ScrollToTop);
        effects.extend(self.schedule_visible_renders());
    }

    pub(super) fn toggle_favorites_only(&mut self, effects: &mut Vec<AppEffect>) {
        self.favorites_only = !self.favorites_only;
        if self.favorites_only {
            self.selected_collection = None;
        }
        self.clear_selection();
        self.scroll_offset_y = 0.0;
        self.rebuild_filtered_cards();
        effects.push(AppEffect::ScrollToTop);
        effects.extend(self.schedule_visible_renders());
    }

    pub(super) fn select_collection(&mut self, col: Option<String>, effects: &mut Vec<AppEffect>) {
        self.selected_collection = col;
        self.renaming_collection = None;
        self.confirm_delete_collection = None;
        if self.selected_collection.is_some() {
            self.favorites_only = false;
        }
        self.clear_selection();
        self.scroll_offset_y = 0.0;
        self.rebuild_filtered_cards();
        effects.push(AppEffect::ScrollToTop);
        effects.extend(self.schedule_visible_renders());
    }

    pub(super) fn create_collection(&mut self, effects: &mut Vec<AppEffect>) {
        let name = self.new_collection_input.trim().to_string();
        if !name.is_empty() {
            let already_exists = self.yafa_state.collections.contains_key(&name);
            self.yafa_state.collections.entry(name.clone()).or_default();
            self.new_collection_input.clear();
            let msg = if already_exists {
                format!("Collection '{name}' already exists.")
            } else {
                format!("Created collection '{name}'.")
            };
            self.notify(ToastNotice::info(msg));
            effects.push(AppEffect::SaveStateOnly);
        }
    }

    pub(super) fn delete_collection(&mut self, name: String, effects: &mut Vec<AppEffect>) {
        if self.confirm_delete_collection.as_deref() == Some(name.as_str()) {
            self.confirm_delete_collection = None;
        }
        if let Some(members) = self.yafa_state.collections.remove(&name) {
            if self.selected_collection.as_deref() == Some(name.as_str()) {
                self.selected_collection = None;
            }
            if self
                .renaming_collection
                .as_ref()
                .is_some_and(|(old, _)| old == &name)
            {
                self.renaming_collection = None;
            }
            let msg = format!("Deleted collection '{name}'.");
            self.notify(
                ToastNotice::info(msg).with_undo(UndoAction::RestoreCollection { name, members }),
            );
            self.rebuild_filtered_cards();
            effects.push(AppEffect::SaveStateOnly);
            effects.extend(self.schedule_visible_renders());
        }
    }

    pub(super) fn confirm_rename_collection(&mut self, effects: &mut Vec<AppEffect>) {
        if let Some((old_name, draft)) = self.renaming_collection.take() {
            let trimmed = draft.trim().to_string();
            if trimmed.is_empty() || trimmed == old_name {
                return;
            }
            if self.yafa_state.rename_collection(&old_name, &trimmed) {
                if self.selected_collection.as_deref() == Some(old_name.as_str()) {
                    self.selected_collection = Some(trimmed.clone());
                }
                let msg = format!("Renamed collection '{old_name}' to '{trimmed}'.");
                self.notify(ToastNotice::info(msg));
                effects.push(AppEffect::SaveStateOnly);
            } else {
                let msg = format!("Collection '{trimmed}' already exists.");
                self.notify(ToastNotice::warning(msg));
            }
        }
    }

    pub(super) fn set_collection_active(
        &mut self,
        collection: String,
        active: bool,
        effects: &mut Vec<AppEffect>,
    ) {
        let local_slugs: HashSet<String> =
            self.local_families.iter().map(|f| f.slug.clone()).collect();
        let changed = self
            .yafa_state
            .set_collection_active(&collection, &local_slugs, active);
        if changed > 0 {
            self.refresh_local_statuses();
            self.update_cards(effects);
            let verb = if active { "Activated" } else { "Deactivated" };
            let noun = if changed == 1 { "font" } else { "fonts" };
            let msg = format!("{verb} {changed} {noun} in '{collection}'.");
            self.notify(ToastNotice::info(msg));
            effects.push(AppEffect::SaveAndSyncActive);
        }
    }

    pub(super) fn search_changed(&mut self, q: String, effects: &mut Vec<AppEffect>) {
        self.search_query = q;
        self.scroll_offset_y = 0.0;
        self.refilter_cards();
        effects.push(AppEffect::ScrollToTop);
        effects.extend(self.schedule_visible_renders());
    }

    pub(super) fn clear_search(&mut self, effects: &mut Vec<AppEffect>) {
        if !self.search_query.is_empty() {
            self.search_query.clear();
            self.scroll_offset_y = 0.0;
            self.refilter_cards();
            effects.push(AppEffect::ScrollToTop);
            effects.extend(self.schedule_visible_renders());
        }
    }

    pub(super) fn toggle_search_exact(&mut self, effects: &mut Vec<AppEffect>) {
        self.search_exact = !self.search_exact;
        self.scroll_offset_y = 0.0;
        self.refilter_cards();
        effects.push(AppEffect::ScrollToTop);
        effects.extend(self.schedule_visible_renders());
    }

    pub(super) fn toggle_tag(&mut self, tag: String, effects: &mut Vec<AppEffect>) {
        let norm = normalize_tag(&tag);
        if !norm.is_empty() {
            if !self.selected_tags.remove(&norm) {
                self.selected_tags.insert(norm);
            }
            self.scroll_offset_y = 0.0;
            self.refilter_cards();
            effects.push(AppEffect::ScrollToTop);
            effects.extend(self.schedule_visible_renders());
        }
    }

    pub(super) fn toggle_commercial_safe(&mut self, effects: &mut Vec<AppEffect>) {
        self.commercial_safe_only = !self.commercial_safe_only;
        self.yafa_state.preferences.commercial_safe_only = self.commercial_safe_only;
        self.scroll_offset_y = 0.0;
        self.rebuild_filtered_cards();
        effects.push(AppEffect::ScrollToTop);
        effects.push(AppEffect::SaveStateOnly);
        effects.extend(self.schedule_visible_renders());
    }

    pub(super) fn select_sample_preset(
        &mut self,
        preset: SamplePreset,
        effects: &mut Vec<AppEffect>,
    ) {
        self.sample_preset = preset;
        if preset != SamplePreset::Custom {
            self.sample_text.clear();
            self.yafa_state.preferences.sample_text = None;
            effects.push(AppEffect::SaveStateOnly);
        }
        self.bump_render_epoch();
        effects.extend(self.schedule_visible_renders());
    }

    pub(super) fn sample_text_changed(&mut self, text: String, effects: &mut Vec<AppEffect>) {
        self.sample_preset = if text.trim().is_empty() {
            SamplePreset::Names
        } else {
            SamplePreset::Custom
        };
        self.sample_text = text.clone();
        self.yafa_state.preferences.sample_text = if text.trim().is_empty() {
            None
        } else {
            Some(text)
        };
        self.bump_render_epoch();
        effects.extend(self.schedule_visible_renders());
    }

    pub(super) fn clear_sample_text(&mut self, effects: &mut Vec<AppEffect>) {
        if !self.sample_text.is_empty() || self.sample_preset == SamplePreset::Custom {
            self.sample_text.clear();
            self.sample_preset = SamplePreset::Names;
            self.yafa_state.preferences.sample_text = None;
            self.bump_render_epoch();
            effects.push(AppEffect::SaveStateOnly);
            effects.extend(self.schedule_visible_renders());
        }
    }

    pub(super) fn font_size_changed(&mut self, size: f32, effects: &mut Vec<AppEffect>) {
        self.font_size_px = size.clamp(MIN_FONT_SIZE_PX, MAX_FONT_SIZE_PX);
        self.bump_render_epoch();
        effects.extend(self.schedule_visible_renders());
        effects.extend(self.active_preview_render_effect());
        effects.extend(self.drawer_render_effect());
    }

    pub(super) fn set_sort_order(&mut self, order: SortOrder, effects: &mut Vec<AppEffect>) {
        let effective =
            if order == SortOrder::Alphabetical && self.sort_order == SortOrder::Alphabetical {
                SortOrder::ReverseAlphabetical
            } else {
                order
            };
        if effective == SortOrder::Random {
            self.random_seed = self
                .random_seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
        }
        self.sort_order = effective;
        self.sort_order_custom = true;
        self.scroll_offset_y = 0.0;
        self.refilter_cards();
        effects.push(AppEffect::ScrollToTop);
        effects.extend(self.schedule_visible_renders());
    }

    pub(super) fn set_grid_columns(&mut self, cols: u8, effects: &mut Vec<AppEffect>) {
        self.compact_list = false;
        self.grid_columns = cols.clamp(1, 3);
        self.bump_render_epoch();
        effects.extend(self.schedule_visible_renders());
        effects.extend(self.active_preview_render_effect());
    }

    pub(super) fn set_compact_list(&mut self, enabled: bool, effects: &mut Vec<AppEffect>) {
        if self.compact_list != enabled {
            self.compact_list = enabled;
            self.scroll_offset_y = 0.0;
            self.bump_render_epoch();
            effects.push(AppEffect::ScrollToTop);
            effects.extend(self.schedule_visible_renders());
            effects.extend(self.active_preview_render_effect());
        }
    }

    pub(super) fn reset_filters(&mut self, effects: &mut Vec<AppEffect>) {
        let sample_was_saved = self.yafa_state.preferences.sample_text.is_some();
        self.search_query.clear();
        self.search_exact = false;
        self.selected_tags.clear();
        self.favorites_only = false;
        self.selected_collection = None;
        self.renaming_collection = None;
        self.confirm_delete_collection = None;
        self.system_origin_filter = SystemOriginFilter::All;
        self.sample_preset = SamplePreset::Names;
        self.sample_text.clear();
        self.yafa_state.preferences.sample_text = None;
        self.font_size_px = DEFAULT_FONT_SIZE_PX;
        self.sort_order_custom = false;
        self.sort_order = default_sort_for_view(self.active_view);
        self.active_preview = None;
        self.clear_selection();
        self.scroll_offset_y = 0.0;
        self.rebuild_filtered_cards();
        self.bump_render_epoch();
        if sample_was_saved {
            effects.push(AppEffect::SaveStateOnly);
        }
        effects.push(AppEffect::ScrollToTop);
        effects.extend(self.schedule_visible_renders());
    }
}

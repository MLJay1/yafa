//! Searching, filtering and sorting the cards, and collections.

use std::collections::HashSet;

use yafa_core::{GridLayout, StartView, ViewLayouts, normalize_tag};

use super::{
    AppEffect, AppState, DEFAULT_FONT_SIZE_PX, MAX_FONT_SIZE_PX, MIN_FONT_SIZE_PX, NavView,
    SamplePreset, SortOrder, SystemOriginFilter, ToastNotice, default_sort_for_view,
};

use crate::facets::{self, CardFilters};
use crate::installs::plural;

impl AppState {
    /// Before anything is loaded.
    pub fn open_start_view(&mut self, start: StartView) {
        self.start_view = start;
        self.choose_start_view = start == StartView::MyLibrary;
        self.favorites_only = start == StartView::Favorites;
        self.active_view = match start {
            StartView::MyLibrary | StartView::Favorites => NavView::MyLibrary,
            StartView::BrowseOnline => NavView::BrowseOnline,
            StartView::Active => NavView::Active,
            StartView::System => NavView::System,
        };
        self.sort_order = default_sort_for_view(self.active_view);
    }

    pub(super) fn select_view(&mut self, view: NavView, effects: &mut Vec<AppEffect>) {
        self.active_view = view;
        self.show_filters = false;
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
            if already_exists {
                let msg = format!("Collection '{name}' already exists.");
                self.notify(ToastNotice::info(msg));
            } else {
                self.notify_undoable(format!("Created collection '{name}'."));
            }
            effects.push(AppEffect::SaveStateOnly);
        }
    }

    pub(super) fn delete_collection(&mut self, name: String, effects: &mut Vec<AppEffect>) {
        if self.confirm_delete_collection.as_deref() == Some(name.as_str()) {
            self.confirm_delete_collection = None;
        }
        if self.yafa_state.collections.remove(&name).is_some() {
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
            self.notify_undoable(format!("Deleted collection '{name}'."));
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
                self.notify_undoable(msg);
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
            let fonts = plural(changed, "font");
            self.notify_undoable(format!("{verb} {fonts} in '{collection}'."));
            effects.push(AppEffect::SaveAndSyncActive);
        }
    }

    pub(super) fn search_changed(&mut self, q: String, effects: &mut Vec<AppEffect>) {
        self.search_query = q;
        self.filters_changed(effects);
    }

    pub(super) fn clear_search(&mut self, effects: &mut Vec<AppEffect>) {
        if !self.search_query.is_empty() {
            self.search_query.clear();
            self.filters_changed(effects);
        }
    }

    pub(super) fn toggle_search_exact(&mut self, effects: &mut Vec<AppEffect>) {
        self.search_exact = !self.search_exact;
        self.filters_changed(effects);
    }

    pub(super) fn toggle_tag(&mut self, tag: String, effects: &mut Vec<AppEffect>) {
        let norm = normalize_tag(&tag);
        if !norm.is_empty() {
            facets::toggle(&mut self.filters.tags, norm);
            self.filters_changed(effects);
        }
    }

    pub(super) fn filters_changed(&mut self, effects: &mut Vec<AppEffect>) {
        self.scroll_offset_y = 0.0;
        self.refilter_cards();
        effects.push(AppEffect::ScrollToTop);
        effects.extend(self.schedule_visible_renders());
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
        let effective = if order == self.sort_order {
            order.reversed()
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

    /// What the layout of the current view is stored as.
    fn layout_key(&self) -> &'static str {
        if self.selected_collection.is_some() {
            return "collections";
        }
        if self.favorites_only {
            return "favorites";
        }
        match self.active_view {
            NavView::BrowseOnline => "browse_online",
            NavView::MyLibrary => "my_library",
            NavView::Active => "active",
            NavView::System => "system",
        }
    }

    /// How the fonts of the current view are arranged. All collections have the same layout.
    pub fn layout(&self) -> GridLayout {
        self.layouts.of(self.layout_key())
    }

    pub(super) fn set_layout(&mut self, layout: GridLayout, effects: &mut Vec<AppEffect>) {
        let key = self.layout_key().to_string();
        let mut layouts = self.layouts.clone();
        layouts.views.insert(key, layout);
        self.set_layouts(layouts, effects);
    }

    /// Changes to the list, or back to the columns from before.
    pub(super) fn toggle_list(&mut self, effects: &mut Vec<AppEffect>) {
        let layout = if !self.layout().is_list() {
            GridLayout::List
        } else if let Some(columns) = self.last_columns {
            columns
        } else if self.layouts.default.is_list() {
            GridLayout::TwoColumns
        } else {
            self.layouts.default
        };
        self.set_layout(layout, effects);
    }

    pub(super) fn set_layouts(&mut self, layouts: ViewLayouts, effects: &mut Vec<AppEffect>) {
        if self.layouts != layouts {
            self.layouts = layouts;
            effects.push(AppEffect::SaveLayouts(self.layouts.clone()));
            effects.extend(self.schedule_visible_renders());
        }
    }

    pub(super) fn reset_filters(&mut self, effects: &mut Vec<AppEffect>) {
        let sample_was_saved = self.yafa_state.preferences.sample_text.is_some();
        self.search_query.clear();
        self.search_exact = false;
        self.filters = CardFilters::default();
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

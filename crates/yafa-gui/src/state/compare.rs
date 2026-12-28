//! Comparing fonts.

use super::{
    AppEffect, AppState, CompareFontItem, DEFAULT_PARAGRAPH_TEXT, MAX_COMPARE_FONTS, PreviewFont,
    SpecimenBitmap, ToastNotice, to_render_align,
};

impl AppState {
    pub fn is_in_compare(&self, slug: &str) -> bool {
        self.compare_items.iter().any(|item| item.slug == slug)
    }

    pub(super) fn compare_render_effects(&self) -> Vec<AppEffect> {
        if !self.show_compare || self.compare_items.is_empty() {
            return Vec::new();
        }
        let limit = if self.compare_pairing_mode {
            self.compare_items.len().min(2)
        } else {
            self.compare_items.len()
        };
        (0..limit)
            .filter_map(|idx| self.compare_render_effect(idx))
            .collect()
    }

    pub(super) fn compare_render_effect(&self, idx: usize) -> Option<AppEffect> {
        if !self.show_compare {
            return None;
        }
        let (fg, bg) = self.canvas_theme.colors();
        let count = self.compare_items.len();
        self.compare_items
            .get(idx)
            .filter(|item| !self.failed_previews.contains(&item.font))
            .map(|item| {
                let (text, font_size_px, wrap_width_px, max_width_px) = if self.compare_pairing_mode
                {
                    if idx == 0 {
                        let txt = if self.compare_heading_text.trim().is_empty() {
                            item.name.clone()
                        } else {
                            self.compare_heading_text.clone()
                        };
                        (txt, item.size_px.clamp(14.0, 96.0), Some(820), 840)
                    } else {
                        let txt = if self.compare_body_text.trim().is_empty() {
                            DEFAULT_PARAGRAPH_TEXT.to_string()
                        } else {
                            self.compare_body_text.clone()
                        };
                        (txt, item.size_px.clamp(12.0, 48.0), Some(820), 840)
                    }
                } else {
                    let col_w = match count {
                        1 => 820,
                        2 => 410,
                        _ => 270,
                    };
                    let txt = if self.compare_heading_text.trim().is_empty() {
                        item.name.clone()
                    } else {
                        self.compare_heading_text.clone()
                    };
                    (txt, item.size_px.clamp(14.0, 96.0), Some(col_w), col_w + 20)
                };
                AppEffect::RenderCompareSpecimen {
                    card_id: item.card_id.clone(),
                    font: item.font.clone(),
                    text,
                    font_size_px,
                    letter_spacing_em: item.letter_spacing_em,
                    line_height: item.line_height,
                    wrap_width_px,
                    align: to_render_align(self.yafa_state.preferences.preview_alignment),
                    max_width_px,
                    foreground: fg,
                    background: bg,
                }
            })
    }

    pub(super) fn toggle_compare_font(&mut self, id_or_slug: String, effects: &mut Vec<AppEffect>) {
        if let Some(pos) = self
            .compare_items
            .iter()
            .position(|item| item.card_id == id_or_slug || item.slug == id_or_slug)
        {
            self.compare_items.remove(pos);
            if self.compare_items.is_empty() {
                self.show_compare = false;
            } else {
                effects.extend(self.compare_render_effects());
            }
        } else {
            let size_px =
                CompareFontItem::initial_size(self.compare_pairing_mode, self.compare_items.len());
            let found = self
                .cached_cards
                .iter()
                .find(|c| c.id == id_or_slug || c.slug == id_or_slug);
            let item = if let Some(card) = found {
                CompareFontItem::of(card, size_px)
            } else if let Some(drawer) = &self.drawer
                && drawer.slug == id_or_slug
            {
                drawer.font().map(|font| CompareFontItem {
                    card_id: format!("drawer:{}", drawer.slug),
                    slug: drawer.slug.clone(),
                    name: drawer.name.clone(),
                    source_name: drawer.source_name.clone(),
                    font,
                    size_px,
                    letter_spacing_em: 0.0,
                    line_height: 1.45,
                    bitmap: None,
                })
            } else {
                None
            };

            if let Some(item) = item {
                if self.compare_items.len() >= MAX_COMPARE_FONTS {
                    self.show_toast(ToastNotice::warning(format!(
                        "You can compare up to {MAX_COMPARE_FONTS} fonts at once. Remove one first."
                    )));
                } else {
                    let name = item.name.clone();
                    self.compare_items.push(item);
                    let count = self.compare_items.len();
                    self.show_toast(ToastNotice::info(format!(
                        "Added '{name}' to Compare ({count}/{MAX_COMPARE_FONTS})."
                    )));
                    effects.extend(self.compare_render_effects());
                }
            }
        }
    }

    pub(crate) fn open_compare_modal(&mut self, effects: &mut Vec<AppEffect>) {
        if !self.compare_items.is_empty() {
            self.show_settings = false;
            self.drawer = None;
            self.show_compare = true;
            effects.extend(self.compare_render_effects());
        }
    }

    pub(super) fn set_compare_pairing_mode(&mut self, pairing: bool, effects: &mut Vec<AppEffect>) {
        if self.compare_pairing_mode != pairing {
            self.compare_pairing_mode = pairing;
            for (idx, item) in self.compare_items.iter_mut().enumerate() {
                item.size_px = CompareFontItem::initial_size(pairing, idx);
            }
            effects.extend(self.compare_render_effects());
        }
    }

    pub(super) fn swap_compare_order(&mut self, effects: &mut Vec<AppEffect>) {
        if self.compare_items.len() >= 2 {
            self.compare_items.swap(0, 1);
            if self.compare_pairing_mode {
                let s0 = self.compare_items[0].size_px;
                let s1 = self.compare_items[1].size_px;
                self.compare_items[0].size_px = s1;
                self.compare_items[1].size_px = s0;
            }
            effects.extend(self.compare_render_effects());
        }
    }

    pub(super) fn compare_item_size_changed(
        &mut self,
        card_id: String,
        size_px: f32,
        effects: &mut Vec<AppEffect>,
    ) {
        if let Some(idx) = self
            .compare_items
            .iter()
            .position(|item| item.card_id == card_id)
        {
            self.compare_items[idx].size_px = size_px.clamp(12.0, 96.0);
            effects.extend(self.compare_render_effect(idx));
        }
    }

    pub(super) fn compare_item_line_height_changed(
        &mut self,
        card_id: String,
        line_height: f32,
        effects: &mut Vec<AppEffect>,
    ) {
        if let Some(idx) = self
            .compare_items
            .iter()
            .position(|item| item.card_id == card_id)
        {
            self.compare_items[idx].line_height = line_height.clamp(1.0, 2.2);
            effects.extend(self.compare_render_effect(idx));
        }
    }

    pub(super) fn compare_specimen_rendered(
        &mut self,
        card_id: String,
        font: PreviewFont,
        bitmap: SpecimenBitmap,
    ) {
        if let Some(item) = self
            .compare_items
            .iter_mut()
            .find(|item| item.card_id == card_id && item.font == font)
        {
            item.bitmap = Some(bitmap);
        }
    }
}

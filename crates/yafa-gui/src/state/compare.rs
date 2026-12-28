//! Comparing fonts.

use std::collections::HashSet;

use super::{
    AppEffect, AppState, CompareFontItem, DEFAULT_PARAGRAPH_TEXT, MAX_COMPARE_FONTS, PreviewFont,
    SpecimenBitmap, ToastNotice, local_style_options, to_render_align,
};

/// What can be chosen for each of the compared fonts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CompareChange {
    /// By its place in [`CompareFontItem::styles`].
    Style(usize),
    Weight(f32),
    Size(f32),
    LetterSpacing(f32),
    LineHeight(f32),
}

impl AppState {
    pub fn is_in_compare(&self, slug: &str) -> bool {
        self.compare_items.iter().any(|item| item.slug == slug)
    }

    /// Three columns need more space than the rest.
    pub(crate) fn compare_panel_width(&self) -> u32 {
        if !self.compare_pairing_mode && self.compare_items.len() > 2 {
            1240
        } else {
            960
        }
    }

    /// How wide the text can be in each of the previews. Images that are wider would be made
    /// smaller, and the fonts would not have the size they are compared in.
    pub(super) fn compare_text_width(&self) -> u32 {
        /// Around the image of the text, see [`AppEffect::RenderCompareSpecimen`].
        const IMAGE_MARGINS: u32 = 20;
        let window = self.window_geometry.map_or(u32::MAX, |window| window.width);
        let panel = window
            .saturating_sub(48)
            .clamp(400, self.compare_panel_width());
        let inside = panel - 60;
        let preview = if self.compare_pairing_mode {
            inside - 56
        } else {
            let columns = self.compare_items.len().clamp(1, MAX_COMPARE_FONTS) as u32;
            (inside - 12 * (columns - 1)) / columns - 40
        };
        preview - IMAGE_MARGINS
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
        let (fg, bg) = self.canvas_colors();
        let width = self.compare_text_width();
        self.compare_items
            .get(idx)
            .filter(|item| !self.failed_previews.contains(&item.font))
            .map(|item| {
                let (text, font_size_px) = if self.compare_pairing_mode {
                    if idx == 0 {
                        let txt = if self.compare_heading_text.trim().is_empty() {
                            item.name.clone()
                        } else {
                            self.compare_heading_text.clone()
                        };
                        (txt, item.size_px.clamp(14.0, 96.0))
                    } else {
                        let txt = if self.compare_body_text.trim().is_empty() {
                            DEFAULT_PARAGRAPH_TEXT.to_string()
                        } else {
                            self.compare_body_text.clone()
                        };
                        (txt, item.size_px.clamp(12.0, 48.0))
                    }
                } else {
                    let txt = if self.compare_heading_text.trim().is_empty() {
                        item.name.clone()
                    } else {
                        self.compare_heading_text.clone()
                    };
                    (txt, item.size_px.clamp(14.0, 96.0))
                };
                AppEffect::RenderCompareSpecimen {
                    card_id: item.card_id.clone(),
                    font: item.font.clone(),
                    text,
                    font_size_px,
                    letter_spacing_em: item.letter_spacing_em,
                    line_height: item.line_height,
                    variations: item.variations(),
                    wrap_width_px: Some(width),
                    align: to_render_align(self.yafa_state.preferences.preview_alignment),
                    max_width_px: width + 20,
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
            let overview = self.drawer.as_ref().filter(|d| d.slug == id_or_slug);
            let item = if let Some(drawer) = overview {
                // In the style that is chosen there.
                CompareFontItem::of_overview(drawer, size_px).map(|mut item| {
                    if let Some(card) = found {
                        item.card_id = card.id.clone();
                    }
                    item
                })
            } else {
                found.and_then(|card| {
                    CompareFontItem::of(card, self.build_style_options(card), size_px)
                })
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
        } else {
            self.show_toast(ToastNotice::info(
                "Nothing to compare yet. Click ⇄ on up to 3 fonts first.",
            ));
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

    /// Changes one of the compared fonts and renders it again.
    pub(super) fn change_compared(
        &mut self,
        card_id: &str,
        change: CompareChange,
        effects: &mut Vec<AppEffect>,
    ) {
        let mut items = self.compare_items.iter_mut();
        let Some(idx) = items.position(|item| item.card_id == card_id) else {
            return;
        };
        let item = &mut self.compare_items[idx];
        match change {
            CompareChange::Style(style) => {
                item.select_style(style);
                // A click is also a request to try again.
                self.failed_previews.remove(&item.font);
            }
            CompareChange::Weight(weight) => {
                if let Some(axis) = &mut item.weight_axis {
                    axis.set(weight);
                }
            }
            CompareChange::Size(size) => item.size_px = size.clamp(12.0, 96.0),
            CompareChange::LetterSpacing(em) => item.letter_spacing_em = em.clamp(-0.08, 0.25),
            CompareChange::LineHeight(height) => item.line_height = height.clamp(1.0, 2.2),
        }
        effects.extend(self.compare_render_effect(idx));
    }

    pub(super) fn compare_heading_changed(&mut self, text: String, effects: &mut Vec<AppEffect>) {
        self.compare_heading_text = text;
        if self.compare_pairing_mode {
            effects.extend(self.compare_render_effect(0));
        } else {
            effects.extend(self.compare_render_effects());
        }
    }

    pub(super) fn compare_body_changed(&mut self, text: String, effects: &mut Vec<AppEffect>) {
        self.compare_body_text = text;
        if self.compare_pairing_mode {
            effects.extend(self.compare_render_effect(1));
        }
    }

    /// Shows the new files of compared fonts after the library has changed.
    pub(super) fn refresh_compared_files(
        &mut self,
        changed: &HashSet<String>,
        effects: &mut Vec<AppEffect>,
    ) {
        let files = &self.local_files_by_family;
        let count = self.compare_items.len();
        self.compare_items.retain(|item| {
            item.card_id.starts_with("system:")
                || matches!(item.font, PreviewFont::Online(_))
                || files.contains_key(&item.slug)
        });
        // The others get more space if one is gone.
        let mut needs_render = self.compare_items.len() != count;
        for item in &mut self.compare_items {
            let is_system = item.card_id.starts_with("system:");
            let Some(files) = files.get(&item.slug).filter(|_| !is_system) else {
                continue;
            };
            let was_online = matches!(item.font, PreviewFont::Online(_));
            if let Some(paths) = &self.paths
                && !files.is_empty()
                && (was_online || changed.contains(&item.slug))
            {
                let family = self.local_families.iter().find(|f| f.slug == item.slug);
                let axes = family.map_or(&[][..], |family| &family.axes);
                item.replace_styles(local_style_options(files, paths), axes);
                needs_render = true;
            }
        }
        if self.compare_items.is_empty() {
            self.show_compare = false;
        } else if needs_render {
            effects.extend(self.compare_render_effects());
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

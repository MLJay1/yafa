//! The overview of a single font.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use yafa_core::{AxisInfo, normalize_tag, slugify_family};
use yafa_render::{FontInspection, TextCoverage};
use yafa_sources::FontSourceOffer;

use super::{
    AppEffect, AppState, DEFAULT_HEADLINE_TEXT, DEFAULT_PARAGRAPH_TEXT, DrawerState, FontCardItem,
    GlyphTile, NavView, OverviewMode, PreviewFont, SpecimenBitmap, ToastNotice, WATERFALL_SIZES_PX,
    default_style_index, local_style_options, online_style_options, to_render_align,
};
use crate::copy::{self, CopyKind};
use crate::overview::known_license;

/// As much as fits beside the sizes in the smallest window. A wider image would be shrunk, and
/// then the sizes would be wrong.
const MAX_WATERFALL_WIDTH_PX: u32 = 672;

impl AppState {
    pub(super) fn drawer_render_effect(&self) -> Option<AppEffect> {
        let drawer = self.drawer.as_ref()?;
        let font = drawer
            .font()
            .filter(|font| !self.failed_previews.contains(font))?;
        let (fg, bg) = self.canvas_colors();
        let text = if drawer.modal_text.trim().is_empty() {
            drawer.name.clone()
        } else {
            drawer.modal_text.clone()
        };
        if drawer.mode == OverviewMode::Waterfall {
            return Some(AppEffect::RenderWaterfall {
                font,
                // Each size gets a single line.
                text: text.split_whitespace().collect::<Vec<_>>().join(" "),
                sizes_px: WATERFALL_SIZES_PX.to_vec(),
                max_width_px: MAX_WATERFALL_WIDTH_PX,
                letter_spacing_em: drawer.letter_spacing_em,
                variations: drawer.variations(),
                features: drawer.features(),
                foreground: fg,
                background: bg,
            });
        }
        Some(AppEffect::RenderDrawerSpecimen {
            slug: drawer.slug.clone(),
            font,
            text,
            font_size_px: drawer.modal_size_px.clamp(12.0, 120.0),
            letter_spacing_em: drawer.letter_spacing_em,
            line_height: drawer.line_height,
            wrap_width_px: (drawer.mode == OverviewMode::Paragraph).then_some(760),
            align: to_render_align(self.yafa_state.preferences.preview_alignment),
            variations: drawer.variations(),
            features: drawer.features(),
            foreground: fg,
            background: bg,
        })
    }

    pub(super) fn drawer_coverage_effect(&self) -> Option<AppEffect> {
        let drawer = self.drawer.as_ref()?;
        if drawer.coverage_input.trim().is_empty() {
            return None;
        }
        let font = drawer
            .font()
            .filter(|font| !self.failed_previews.contains(font))?;
        Some(AppEffect::CheckTextCoverage {
            font,
            text: drawer.coverage_input.clone(),
        })
    }

    pub(super) fn drawer_glyph_render_effect(&self) -> Option<AppEffect> {
        let drawer = self.drawer.as_ref()?;
        let characters = drawer.glyphs_on_page();
        if characters.is_empty() {
            return None;
        }
        let font = drawer
            .font()
            .filter(|font| !self.failed_previews.contains(font))?;
        // Without a background, so a tile can change its color when it is pointed at.
        let (fg, bg) = self.card_colors();
        Some(AppEffect::RenderGlyphTiles {
            font,
            characters,
            font_size_px: 28.0,
            variations: drawer.variations(),
            features: drawer.features(),
            foreground: fg,
            background: bg,
        })
    }

    pub(super) fn drawer_inspect_effect(&self) -> Option<AppEffect> {
        let drawer = self.drawer.as_ref()?;
        let font = drawer
            .font()
            .filter(|font| !self.failed_previews.contains(font))?;
        Some(AppEffect::InspectFont {
            slug: drawer.slug.clone(),
            font,
        })
    }

    /// Refreshes the overview of a font whose files were just installed, changed, or removed.
    pub(super) fn refresh_drawer_files(
        &mut self,
        files_changed: bool,
        effects: &mut Vec<AppEffect>,
    ) {
        let Some(drawer) = &mut self.drawer else {
            return;
        };
        // System fonts are managed by the OS, not the local library folder.
        if drawer.source_view == NavView::System {
            return;
        }
        let Some(files) = self
            .local_files_by_family
            .get(&drawer.slug)
            .filter(|files| !files.is_empty())
        else {
            if drawer.is_installed {
                drawer.is_installed = false;
                drawer.files.clear();
                drawer.local_preview_path = None;
                drawer.local_face_index = 0;
                drawer.license_text = None;
                if let Some(offer) = drawer.selected_offer().cloned() {
                    drawer.styles = online_style_options(&offer);
                    drawer.selected_style_idx = default_style_index(&drawer.styles);
                    drawer.reset_for_new_font();
                    effects.extend(self.drawer_render_effect());
                    effects.extend(self.drawer_inspect_effect());
                } else {
                    // Purely local font was removed externally.
                    self.drawer = None;
                }
            }
            return;
        };
        drawer.is_installed = true;
        drawer.files = files.clone();
        drawer.license_text = self.license_texts.get(&drawer.slug).cloned();
        drawer.local_preview_path = self.local_preview_files.get(&drawer.slug).cloned();
        drawer.local_face_index = 0;
        let Some(paths) = &self.paths else {
            return;
        };
        let previous = drawer.font();
        drawer.styles = local_style_options(files, paths);
        drawer.selected_style_idx = drawer
            .selected_style_idx
            .min(drawer.styles.len().saturating_sub(1));
        // Re-render/re-inspect if the preview switched from online to local or local files changed in-place.
        if drawer.font() != previous || files_changed {
            if drawer.font() != previous {
                drawer.selected_style_idx = default_style_index(&drawer.styles);
            }
            drawer.reset_for_new_font();
            effects.extend(self.drawer_render_effect());
            effects.extend(self.drawer_inspect_effect());
            effects.extend(self.drawer_coverage_effect());
        }
    }

    pub(super) fn drawer_specimen_rendered(&mut self, font: PreviewFont, bitmap: SpecimenBitmap) {
        if let Some(drawer) = &mut self.drawer
            && drawer.font() == Some(font)
        {
            drawer.specimen_bitmap = Some(bitmap);
        }
    }

    pub(super) fn waterfall_rendered(&mut self, font: PreviewFont, lines: Vec<SpecimenBitmap>) {
        if let Some(drawer) = &mut self.drawer
            && drawer.font() == Some(font)
        {
            drawer.waterfall = lines;
        }
    }

    pub(super) fn glyph_tiles_rendered(&mut self, font: PreviewFont, tiles: Vec<GlyphTile>) {
        if let Some(drawer) = &mut self.drawer
            && drawer.font() == Some(font)
            && drawer
                .glyphs_on_page()
                .into_iter()
                .eq(tiles.iter().map(|tile| tile.character))
        {
            drawer.glyph_tiles = tiles;
        }
    }

    pub(super) fn font_inspected(
        &mut self,
        font: PreviewFont,
        inspection: FontInspection,
        effects: &mut Vec<AppEffect>,
    ) {
        if let Some(drawer) = &mut self.drawer
            && drawer.font() == Some(font)
        {
            // Catalogs leave out some axes, or all of them.
            for axis in &inspection.axes {
                if !drawer.axes.iter().any(|known| known.tag == axis.tag) {
                    drawer.axes.push(AxisInfo {
                        tag: axis.tag.clone(),
                        name: axis.name.clone(),
                        min_value: axis.min_value,
                        default_value: axis.default_value,
                        max_value: axis.max_value,
                    });
                }
                drawer
                    .axis_values
                    .entry(axis.tag.clone())
                    .or_insert(axis.default_value);
            }
            for feat in &inspection.features {
                drawer
                    .feature_overrides
                    .entry(feat.tag.clone())
                    .or_insert(feat.default_enabled);
            }
            drawer.show_glyphs(0, 0);
            drawer.inspection = Some(inspection);
            effects.extend(self.drawer_glyph_render_effect());
        }
    }

    pub(super) fn open_drawer(&mut self, id_or_slug: String, effects: &mut Vec<AppEffect>) {
        let found = self
            .cached_cards
            .iter()
            .find(|c| c.id == id_or_slug)
            .or_else(|| self.cached_cards.iter().find(|c| c.slug == id_or_slug))
            .map(|card| FontCardItem::clone(card));
        if let Some(card) = found {
            self.show_settings = false;
            let mut axis_values = BTreeMap::new();
            for axis in &card.axes {
                axis_values.insert(axis.tag.clone(), axis.default_value);
            }
            let mut offers = Vec::new();
            if let Some(primary) = card.primary_offer.clone() {
                offers.push(primary);
            }
            offers.extend(card.alternative_sources.clone());

            let files = if card.source_view == NavView::System {
                Vec::new()
            } else {
                self.local_files_by_family
                    .get(&card.slug)
                    .cloned()
                    .unwrap_or_default()
            };
            let is_installed = !files.is_empty();
            let license_text = if card.source_view == NavView::System {
                None
            } else {
                self.license_texts.get(&card.slug).cloned()
            };
            let styles = self.build_style_options(&card);
            let default_style_idx = default_style_index(&styles);
            let shows_variable_font = styles
                .get(default_style_idx)
                .is_some_and(|style| style.is_variable);

            // Inherit inline preview text if opening from an active inline preview!
            let modal_text = self
                .active_preview
                .as_ref()
                .filter(|p| p.slug == card.slug && !p.text.trim().is_empty())
                .map(|p| p.text.clone())
                .unwrap_or_else(|| self.display_text_for_card(&card.name));

            let headline_size_px = (self.font_size_px + 12.0).clamp(28.0, 96.0);
            let initial_bmp = self.specimens.get(&card.id).map(|s| s.bitmap.clone());

            self.drawer = Some(DrawerState {
                slug: card.slug,
                name: card.name,
                designer: card.designer,
                foundry: card.foundry,
                source_name: card.source_name,
                source_url: card.source_url,
                source_view: card.source_view,
                system_origin: card.system_origin,
                license: card.license,
                tags: card.tags,
                is_installed,
                modal_text,
                modal_size_px: headline_size_px,
                headline_size_px,
                mode: OverviewMode::Headline,
                letter_spacing_em: DrawerState::DEFAULT_LETTER_SPACING_EM,
                line_height: DrawerState::DEFAULT_LINE_HEIGHT,
                coverage_input: String::new(),
                coverage_result: None,
                axes: card.axes,
                axis_values,
                files,
                styles,
                selected_style_idx: default_style_idx,
                local_preview_path: card.local_preview_path,
                local_face_index: card.local_face_index,
                online_preview_url: card.online_preview_url,
                selected_source_idx: 0,
                offers,
                license_text,
                custom_tag_input: String::new(),
                inspection: None,
                feature_overrides: BTreeMap::new(),
                selected_charset_idx: 0,
                glyph_page: 0,
                pointed_glyph: None,
                specimen_bitmap: initial_bmp,
                waterfall: Vec::new(),
                glyph_tiles: Vec::new(),
            });
            if let Some(drawer) = &mut self.drawer {
                if !shows_variable_font {
                    drawer.axes.clear();
                    drawer.axis_values.clear();
                }
                if let Some(font) = drawer.font() {
                    self.failed_previews.remove(&font);
                }
            }

            effects.extend(self.drawer_render_effect());
            effects.extend(self.drawer_inspect_effect());
        }
    }

    pub(super) fn copy_font_info(&mut self, kind: CopyKind, effects: &mut Vec<AppEffect>) {
        let Some(drawer) = &self.drawer else {
            return;
        };
        let name = &drawer.name;
        let (text, feedback) = match kind {
            CopyKind::Name => (name.clone(), format!("Copied \"{name}\".")),
            CopyKind::Css => (
                copy::css(name, &drawer.tags, self.embeddable_offer(drawer)),
                format!("Copied CSS for \"{name}\"."),
            ),
            CopyKind::License => match &drawer.license_text {
                Some(license) => (
                    license.clone(),
                    format!("Copied the license of \"{name}\"."),
                ),
                None => match copy::attribution(drawer, known_license(drawer.license)) {
                    Some(line) => (line, format!("Copied the credits of \"{name}\".")),
                    None => return,
                },
            },
        };
        effects.push(AppEffect::CopyToClipboard(text));
        self.notify(ToastNotice::info(feedback));
    }

    /// The offer in the overview. Installed fonts only remember which provider they came from.
    fn embeddable_offer<'a>(&'a self, drawer: &'a DrawerState) -> Option<&'a FontSourceOffer> {
        drawer.selected_offer().or_else(|| {
            let family = self
                .online_families
                .iter()
                .find(|family| family.slug == drawer.slug)?;
            std::iter::once(&family.primary_source)
                .chain(&family.alternative_sources)
                .find(|offer| offer.provider.display_name() == drawer.source_name)
        })
    }

    pub(super) fn copy_system_font_to_library(&mut self, effects: &mut Vec<AppEffect>) {
        let Some(drawer) = &self.drawer else {
            return;
        };
        if drawer.source_view != NavView::System || self.is_in_library(&drawer.slug) {
            return;
        }
        let files: BTreeSet<PathBuf> = self
            .system_fonts
            .iter()
            .filter(|entry| slugify_family(&entry.family_name) == drawer.slug)
            .map(|entry| entry.path.clone())
            .collect();
        let (slug, name) = (drawer.slug.clone(), drawer.name.clone());
        if !files.is_empty() && self.copying_system_fonts.insert(slug.clone()) {
            self.status_banner = Some(format!("Copying '{name}' to My Library…"));
            effects.push(AppEffect::CopySystemFamily {
                slug,
                name,
                files: files.into_iter().collect(),
            });
        }
    }

    pub(crate) fn is_in_library(&self, slug: &str) -> bool {
        self.local_families.iter().any(|family| family.slug == slug)
    }

    pub(super) fn set_modal_mode(&mut self, mode: OverviewMode, effects: &mut Vec<AppEffect>) {
        if let Some(drawer) = &mut self.drawer
            && drawer.mode != mode
        {
            drawer.mode = mode;
            if mode == OverviewMode::Paragraph {
                if drawer.modal_text.trim().is_empty()
                    || drawer.modal_text == drawer.name
                    || drawer.modal_text == DEFAULT_HEADLINE_TEXT
                {
                    drawer.modal_text = DEFAULT_PARAGRAPH_TEXT.to_string();
                }
                if drawer.modal_size_px > 32.0 {
                    drawer.modal_size_px = drawer.default_size_px();
                }
            } else {
                if drawer.modal_text == DEFAULT_PARAGRAPH_TEXT {
                    drawer.modal_text = drawer.name.clone();
                }
                if drawer.modal_size_px < 28.0 {
                    drawer.modal_size_px = drawer.default_size_px();
                }
            }
        }
        effects.extend(self.drawer_render_effect());
    }

    pub(super) fn modal_coverage_input_changed(
        &mut self,
        val: String,
        effects: &mut Vec<AppEffect>,
    ) {
        if let Some(drawer) = &mut self.drawer {
            drawer.coverage_input = val;
            if drawer.coverage_input.trim().is_empty() {
                drawer.coverage_result = None;
            }
        }
        effects.extend(self.drawer_coverage_effect());
    }

    pub(super) fn text_coverage_checked(
        &mut self,
        font: PreviewFont,
        text: String,
        coverage: TextCoverage,
    ) {
        if let Some(drawer) = &mut self.drawer
            && drawer.font().as_ref() == Some(&font)
            && drawer.coverage_input == text
        {
            drawer.coverage_result = Some(coverage);
        }
    }

    pub(super) fn select_modal_style(&mut self, idx: usize, effects: &mut Vec<AppEffect>) {
        if let Some(drawer) = &mut self.drawer
            && idx < drawer.styles.len()
        {
            drawer.selected_style_idx = idx;
            drawer.reset_for_new_font();
            if let Some(font) = drawer.font() {
                self.failed_previews.remove(&font);
            }
        }
        effects.extend(self.drawer_render_effect());
        effects.extend(self.drawer_inspect_effect());
        effects.extend(self.drawer_coverage_effect());
    }

    pub(super) fn toggle_open_type_feature(&mut self, tag: String, effects: &mut Vec<AppEffect>) {
        if let Some(drawer) = &mut self.drawer {
            let current = drawer.feature_overrides.get(&tag).copied().unwrap_or(false);
            drawer.feature_overrides.insert(tag, !current);
        }
        effects.extend(self.drawer_render_effect());
        effects.extend(self.drawer_glyph_render_effect());
    }

    pub(super) fn axis_changed(&mut self, tag: String, value: f32, effects: &mut Vec<AppEffect>) {
        if let Some(drawer) = &mut self.drawer {
            drawer.axis_values.insert(tag, value);
        }
        effects.extend(self.drawer_render_effect());
        effects.extend(self.drawer_glyph_render_effect());
    }

    pub(super) fn select_named_instance(&mut self, idx: usize, effects: &mut Vec<AppEffect>) {
        let Some(drawer) = &mut self.drawer else {
            return;
        };
        let instances = drawer.inspection.iter().flat_map(|i| &i.named_instances);
        if let Some(instance) = instances.into_iter().nth(idx) {
            drawer.axis_values.extend(instance.coordinates.clone());
            effects.extend(self.drawer_render_effect());
            effects.extend(self.drawer_glyph_render_effect());
        }
    }

    pub(super) fn reset_axes(&mut self, effects: &mut Vec<AppEffect>) {
        if let Some(drawer) = &mut self.drawer {
            for axis in &drawer.axes {
                drawer
                    .axis_values
                    .insert(axis.tag.clone(), axis.default_value);
            }
        }
        effects.extend(self.drawer_render_effect());
        effects.extend(self.drawer_glyph_render_effect());
    }

    pub(super) fn toggle_collection_membership(
        &mut self,
        collection: String,
        slug: String,
        effects: &mut Vec<AppEffect>,
    ) {
        let set = self.yafa_state.collections.entry(collection).or_default();
        if !set.remove(&slug) {
            set.insert(slug);
        }
        self.update_cards(effects);
        effects.push(AppEffect::SaveStateOnly);
    }

    pub(super) fn add_custom_tag(&mut self, effects: &mut Vec<AppEffect>) {
        if let Some(drawer) = &mut self.drawer {
            let raw = drawer.custom_tag_input.trim().to_string();
            if !raw.is_empty() {
                self.yafa_state.add_custom_tag(&drawer.slug, &raw);
                drawer.custom_tag_input.clear();
                self.update_cards(effects);
                effects.push(AppEffect::SaveStateOnly);
            }
        }
    }

    pub(crate) fn remove_custom_tag(&mut self, slug: &str, tag: &str) {
        let tag = normalize_tag(tag);
        self.yafa_state.remove_custom_tag(slug, &tag);
        // The index has it as well until the library is read again.
        for family in self.local_families.iter_mut().filter(|f| f.slug == slug) {
            family.tags.remove(&tag);
        }
    }

    pub(super) fn select_source_offer(&mut self, idx: usize, effects: &mut Vec<AppEffect>) {
        let new_font = if let Some(drawer) = &mut self.drawer
            && let Some(offer) = drawer.offers.get(idx).cloned()
        {
            drawer.selected_source_idx = idx;
            drawer.source_name = offer.provider.display_name().to_string();
            drawer.source_url = offer.homepage_url.clone();
            drawer.online_preview_url = offer.preview_font_url.clone();
            if !drawer.is_installed {
                drawer.license = offer.license;
                drawer.styles = online_style_options(&offer);
                drawer.selected_style_idx = default_style_index(&drawer.styles);
                drawer.reset_for_new_font();
            }
            drawer.font()
        } else {
            None
        };
        if let Some(font) = &new_font {
            self.failed_previews.remove(font);
        }
        effects.extend(self.drawer_render_effect());
        effects.extend(self.drawer_inspect_effect());
        effects.extend(self.drawer_coverage_effect());
    }

    pub(super) fn reveal_in_folder(&mut self, slug: String, effects: &mut Vec<AppEffect>) {
        // Pick the target purely from state; the background worker checks existence and falls
        // back to the parent folder without blocking the UI thread.
        let file_target = self
            .drawer
            .as_ref()
            .filter(|d| d.slug == slug)
            .and_then(DrawerState::local_font_path)
            .or_else(|| self.local_preview_files.get(&slug).cloned());
        if let Some(file_path) = file_target {
            effects.push(AppEffect::RevealFolder(file_path));
        } else if let Some(paths) = &self.paths {
            effects.push(AppEffect::RevealFolder(paths.family_dir(&slug)));
        }
    }
}

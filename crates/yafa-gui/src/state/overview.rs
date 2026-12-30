//! The overview of a single font.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use yafa_core::{
    AxisInfo, FamilyDetails, FamilySummary, FormatPreference, YafaPaths, is_license_filename,
    is_license_page, normalize_tag, slugify_family,
};
use yafa_render::{FontInspection, TextCoverage};
use yafa_sources::{ALL_PROVIDERS, FontSourceOffer, MergedCatalogFamily, ProviderKind};

use super::{
    AppEffect, AppState, DEFAULT_HEADLINE_TEXT, DEFAULT_PARAGRAPH_TEXT, DetailsEditor, DrawerState,
    FontCardItem, GlyphTile, LibrarySnapshot, LoadStatus, NavView, OverviewMode, PreviewFont,
    SpecimenBitmap, ToastNotice, WATERFALL_SIZES_PX, default_style_index, local_style_options,
    same_style_index, to_render_align,
};
use crate::activity::Work;
use crate::cards::source_name;
use crate::copy::{self, CopyKind};
use crate::installs::InstallJob;
use crate::library::{DetailsLookup, Rebuild, Rediscovery};
use crate::linking::online_slug;
use crate::overview::known_license;
use crate::selection::ConfirmAction;

/// As much as fits beside the sizes in the smallest window. A wider image would be shrunk, and
/// then the sizes would be wrong.
const MAX_WATERFALL_WIDTH_PX: u32 = 672;

fn is_from(offer: &FontSourceOffer, family: &FamilySummary) -> bool {
    family.source.as_deref() == Some(offer.provider.as_str())
}

pub(crate) fn offers_of(family: &MergedCatalogFamily) -> impl Iterator<Item = &FontSourceOffer> {
    std::iter::once(&family.primary_source).chain(&family.alternative_sources)
}

/// Some catalogs name the source itself where the maker of the font is unknown.
fn maker(name: &Option<String>) -> Option<String> {
    let is_source = |name: &str| ALL_PROVIDERS.iter().any(|info| info.display_name == name);
    name.clone().filter(|name| !is_source(name))
}

impl DrawerState {
    /// Shows what the library knows about the font. For fonts that are opened from an online
    /// catalog, that can be something else than what the catalog says.
    fn describe_installed(&mut self, family: &FamilySummary) {
        self.designer = family.designer.clone();
        self.foundry = family.foundry.clone();
        self.license = family.license;
        self.notes = family.notes.clone();
        if !self.has_chosen_source {
            let offer = self.selected_offer();
            if offer.is_none_or(|offer| is_from(offer, family)) {
                self.source_name = source_name(family);
            }
            let homepage = self.selected_offer().and_then(|o| o.homepage_url.clone());
            let known = family.source_url.clone();
            self.source_url = known
                .clone()
                .filter(|url| !is_license_page(url))
                .or(homepage)
                .or(known);
        }
    }
}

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
        if let Some(family) = self.local_families.iter().find(|f| f.slug == drawer.slug) {
            drawer.describe_installed(family);
        }
        let Some(files) = self
            .local_files_by_family
            .get(&drawer.slug)
            .filter(|files| !files.is_empty())
        else {
            if drawer.is_installed {
                drawer.is_installed = false;
                drawer.editor = None;
                drawer.notes = None;
                drawer.files.clear();
                drawer.local_preview_path = None;
                drawer.local_face_index = 0;
                drawer.license_text = None;
                if let Some(offer) = drawer.selected_offer().cloned() {
                    drawer.license = offer.license;
                    drawer.offer_styles(&offer);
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
        effects.extend(license_effect(
            self.paths.as_ref(),
            &self.local_families,
            &drawer.slug,
        ));
        drawer.local_preview_path = self.local_preview_files.get(&drawer.slug).cloned();
        drawer.local_face_index = 0;
        let Some(paths) = &self.paths else {
            return;
        };
        let previous = drawer.font();
        let chosen = drawer.styles.get(drawer.selected_style_idx).cloned();
        drawer.styles = local_style_options(files, paths);
        drawer.selected_style_idx = same_style_index(chosen.as_ref(), &drawer.styles);
        // Re-render/re-inspect if the preview switched from online to local or local files changed in-place.
        if drawer.font() != previous || files_changed {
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

    pub(crate) fn open_drawer(&mut self, id_or_slug: String, effects: &mut Vec<AppEffect>) {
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
            let family = self
                .local_families
                .iter()
                .find(|family| family.slug == card.slug && card.source_view != NavView::System);
            let installed_from =
                family.and_then(|family| offers.iter().position(|offer| is_from(offer, family)));

            let files = if card.source_view == NavView::System {
                Vec::new()
            } else {
                self.local_files_by_family
                    .get(&card.slug)
                    .cloned()
                    .unwrap_or_default()
            };
            let is_installed = !files.is_empty();
            if is_installed {
                effects.extend(license_effect(
                    self.paths.as_ref(),
                    &self.local_families,
                    &card.slug,
                ));
            }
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

            let mut drawer = DrawerState {
                slug: card.slug,
                name: card.name,
                designer: card.designer,
                foundry: card.foundry,
                source_name: card.source_name,
                source_url: card.source_url,
                source_view: card.source_view,
                system_origin: card.system_origin,
                license: card.license,
                notes: card.notes,
                tags: card.tags,
                is_installed,
                editor: None,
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
                selected_source_idx: installed_from.unwrap_or(0),
                has_chosen_source: false,
                offers,
                license_text: None,
                is_license_readme: false,
                custom_tag_input: String::new(),
                inspection: None,
                feature_overrides: BTreeMap::new(),
                selected_charset_idx: 0,
                glyph_page: 0,
                pointed_glyph: None,
                specimen_bitmap: initial_bmp,
                waterfall: Vec::new(),
                glyph_tiles: Vec::new(),
            };
            if !shows_variable_font {
                drawer.axes.clear();
                drawer.axis_values.clear();
            }
            if let Some(family) = family {
                drawer.describe_installed(family);
            }
            if let Some(font) = drawer.font() {
                self.failed_previews.remove(&font);
            }
            self.drawer = Some(drawer);

            effects.extend(self.drawer_render_effect());
            effects.extend(self.drawer_inspect_effect());
        }
    }

    /// Closes the overview, unless that would throw away what the user has typed.
    pub(crate) fn close_drawer(&mut self) {
        let editor = self.drawer.as_ref().and_then(|d| d.editor.as_ref());
        if editor.is_some_and(|editor| editor.is_changed() && !editor.is_saving) {
            self.notify(ToastNotice::warning(
                "Save or cancel your changes to the details first.",
            ));
        } else {
            self.drawer = None;
        }
    }

    pub(super) fn edit_details(&mut self) {
        if let Some(drawer) = &mut self.drawer
            && drawer.is_installed
            && let Some(family) = self.local_families.iter().find(|f| f.slug == drawer.slug)
        {
            drawer.editor = Some(DetailsEditor::new(FamilyDetails::from(family)));
        }
    }

    pub(super) fn details_editor(&mut self) -> Option<&mut DetailsEditor> {
        let editor = self.drawer.as_mut()?.editor.as_mut()?;
        (!editor.is_saving).then_some(editor)
    }

    pub(super) fn save_details(&mut self, effects: &mut Vec<AppEffect>) {
        let Some(drawer) = &mut self.drawer else {
            return;
        };
        let Some(editor) = drawer.editor.as_mut().filter(|editor| !editor.is_saving) else {
            return;
        };
        if editor.is_changed() {
            editor.is_saving = true;
            effects.push(AppEffect::SaveFamilyDetails {
                slug: drawer.slug.clone(),
                details: editor.details(),
            });
        } else {
            drawer.editor = None;
        }
    }

    pub(super) fn details_saved(
        &mut self,
        slug: &str,
        result: Result<Box<LibrarySnapshot>, String>,
        effects: &mut Vec<AppEffect>,
    ) {
        let drawer = self.drawer.as_mut().filter(|drawer| drawer.slug == slug);
        match result {
            Ok(snapshot) => {
                if let Some(drawer) = drawer {
                    drawer.editor = None;
                }
                self.library_reloaded(snapshot, effects);
            }
            Err(problem) => {
                // The text stays, so that the user can try again.
                if let Some(editor) = drawer.and_then(|drawer| drawer.editor.as_mut()) {
                    editor.is_saving = false;
                }
                self.notify(ToastNotice::warning(problem));
            }
        }
    }

    /// What the online catalogs know about an installed font, and the name of the source.
    ///
    /// Without `guess`, only the source of the font counts. Otherwise the font can also be from
    /// elsewhere, or have come in a download whose name is only the start of its own.
    fn online_details<'a>(
        &'a self,
        family: &FamilySummary,
        guess: bool,
        find: impl Fn(&str) -> Option<&'a MergedCatalogFamily>,
    ) -> Option<(String, FamilyDetails)> {
        let name = slugify_family(&family.name);
        let online = find(online_slug(family)).or_else(|| find(&name));
        let from_own_source = |online| offers_of(online).find(|offer| is_from(offer, family));
        let starts_name = |online: &&MergedCatalogFamily| {
            name.strip_prefix(&online.slug)
                .is_some_and(|rest| rest.starts_with('-'))
        };
        let own = |online| from_own_source(online).map(|offer| (online, offer));
        let (online, offer) = online
            .and_then(own)
            .or_else(|| {
                let online = online.filter(|_| guess)?;
                let is_enabled =
                    |offer: &&FontSourceOffer| self.is_provider_enabled(offer.provider.as_str());
                offers_of(online)
                    .find(is_enabled)
                    .map(|offer| (online, offer))
            })
            .or_else(|| {
                let families = self.online_families.iter().filter(|_| guess);
                families
                    .filter(starts_name)
                    .filter_map(own)
                    .max_by_key(|(online, _)| online.slug.len())
            })?;
        let details = FamilyDetails {
            designer: maker(&online.designer),
            foundry: maker(&online.foundry),
            license: offer.license,
            source_url: offer.homepage_url.clone(),
            notes: None,
        };
        Some((offer.provider.display_name().to_string(), details))
    }

    /// Completes the details of fonts from online sources, as soon as both are loaded.
    pub(super) fn fill_missing_details(&mut self, effects: &mut Vec<AppEffect>) {
        if self.library_loading
            || self.is_syncing_catalog
            || self.catalog_status != LoadStatus::Done
            || self.save_block_reason().is_some()
        {
            return;
        }
        // Both lists can have thousands of fonts.
        let online: HashMap<&str, &MergedCatalogFamily> = self
            .online_families
            .iter()
            .rev()
            .map(|family| (family.slug.as_str(), family))
            .collect();
        let find = |slug: &str| online.get(slug).copied();
        let edited = self
            .drawer
            .as_ref()
            .filter(|drawer| drawer.editor.is_some());
        let edited = edited.map(|drawer| drawer.slug.as_str());
        let mut looked_up = Vec::new();
        let mut lookups = Vec::new();
        for family in &self.local_families {
            let source = family.source.as_deref().unwrap_or_default();
            if self.looked_up_details.contains(&family.slug)
                || edited == Some(&family.slug)
                || matches!(ProviderKind::from_id(source), ProviderKind::Other(_))
            {
                continue;
            }
            let mut details = FamilyDetails::from(family);
            if details.missing().is_empty() {
                continue;
            }
            looked_up.push(family.slug.clone());
            if let Some((source, online)) = self.online_details(family, false, find)
                && !details.fill_missing(&online).is_empty()
            {
                lookups.push(DetailsLookup {
                    slug: family.slug.clone(),
                    online: Some((source, online)),
                });
            }
        }
        self.looked_up_details.extend(looked_up);
        if !lookups.is_empty() {
            effects.push(AppEffect::FillMissingDetails(lookups));
        }
    }

    pub(super) fn rediscover_details(&mut self, effects: &mut Vec<AppEffect>) {
        if self.rediscovering.is_none()
            && let Some(drawer) = &self.drawer
            && drawer.is_installed
            && drawer.editor.is_none()
            && let Some(family) = self.local_families.iter().find(|f| f.slug == drawer.slug)
        {
            let find = |slug: &str| self.online_families.iter().find(|f| f.slug == slug);
            effects.push(AppEffect::RediscoverDetails(DetailsLookup {
                slug: family.slug.clone(),
                online: self.online_details(family, true, find),
            }));
            self.rediscovering = Some(family.slug.clone());
        }
    }

    pub(super) fn details_rediscovered(
        &mut self,
        slug: &str,
        result: Result<Rediscovery, String>,
        effects: &mut Vec<AppEffect>,
    ) {
        // Otherwise another library has been opened since.
        if self.rediscovering.as_deref() != Some(slug) {
            return;
        }
        self.rediscovering = None;
        match result {
            Ok(found) => {
                if let Some(snapshot) = found.snapshot {
                    self.library_reloaded(snapshot, effects);
                }
                self.notify(ToastNotice::info(found.notice));
            }
            Err(problem) => self.notify(ToastNotice::warning(problem)),
        }
    }

    /// What is still unknown about the installed font in the overview.
    pub(crate) fn missing_details(&self) -> Vec<&'static str> {
        let drawer = self.drawer.as_ref().filter(|drawer| drawer.is_installed);
        drawer
            .and_then(|drawer| self.local_families.iter().find(|f| f.slug == drawer.slug))
            .map(|family| FamilyDetails::from(family).missing())
            .unwrap_or_default()
    }

    /// The source of the font in the overview and where to find the font there, unless its own
    /// website is known.
    pub fn provider_search(&self) -> Option<(String, String)> {
        let drawer = self.drawer.as_ref()?;
        if drawer.source_view == NavView::System
            || drawer
                .source_url
                .as_deref()
                .is_some_and(|url| !is_license_page(url))
        {
            return None;
        }
        let family = self.local_families.iter().find(|f| f.slug == drawer.slug);
        let provider = match family.filter(|_| drawer.is_installed && !drawer.has_chosen_source) {
            Some(family) => ProviderKind::from_id(family.source.as_deref()?),
            None => drawer.selected_offer()?.provider.clone(),
        };
        let url = provider.search_url(&drawer.name)?;
        Some((provider.display_name().to_string(), url))
    }

    /// What can be done with the files of the installed font in the overview: get them in the
    /// other format, or get them again. Each comes with the source that has them.
    pub fn rebuild_choices(&self) -> Vec<(Rebuild, &FontSourceOffer)> {
        let Some(drawer) = self.drawer.as_ref().filter(|drawer| drawer.is_installed) else {
            return Vec::new();
        };
        let installed = self.local_families.iter().find(|f| f.slug == drawer.slug);
        let online = installed.map_or(drawer.slug.as_str(), online_slug);
        let online = self.online_families.iter().find(|f| f.slug == online);
        let (Some(installed), Some(online)) = (installed, online) else {
            return Vec::new();
        };
        let mut offers: Vec<&FontSourceOffer> = offers_of(online)
            .filter(|offer| self.is_provider_enabled(offer.provider.as_str()))
            .collect();
        // First the source the user is looking at, or else the one the font comes from.
        let chosen = drawer.selected_offer().filter(|_| drawer.has_chosen_source);
        offers.sort_by_key(|offer| match chosen {
            Some(chosen) => offer.provider != chosen.provider,
            None => !is_from(offer, installed),
        });
        let find = |format| {
            offers.iter().copied().find(|offer| match format {
                FormatPreference::VariablePreferred => offer.is_variable,
                FormatPreference::StaticPreferred => true,
            })
        };
        let (now, other) = if drawer.files.iter().any(|file| file.is_variable) {
            (
                FormatPreference::VariablePreferred,
                FormatPreference::StaticPreferred,
            )
        } else {
            (
                FormatPreference::StaticPreferred,
                FormatPreference::VariablePreferred,
            )
        };
        let switch = find(other).map(|offer| (Rebuild::Switch(other), offer));
        let again = find(now).map(|offer| (Rebuild::Again(now), offer));
        switch.into_iter().chain(again).collect()
    }

    pub(super) fn ask_rebuild(&mut self, rebuild: Rebuild) {
        let choices = self.rebuild_choices();
        let choice = choices.iter().find(|(choice, _)| *choice == rebuild);
        if let Some((_, offer)) = choice
            && let Some(drawer) = &self.drawer
            && !self
                .install_job(&drawer.slug)
                .is_some_and(InstallJob::is_running)
        {
            self.confirm = Some(ConfirmAction::Rebuild {
                slug: drawer.slug.clone(),
                name: drawer.name.clone(),
                rebuild,
                offer: Box::new((*offer).clone()),
            });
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
                    match drawer.is_license_readme {
                        true => format!("Copied the readme of \"{name}\"."),
                        false => format!("Copied the license of \"{name}\"."),
                    },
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

    pub(super) fn copy_system_font_to_library(
        &mut self,
        slug: String,
        effects: &mut Vec<AppEffect>,
    ) {
        if self.is_in_library(&slug) {
            return;
        }
        let files: BTreeSet<PathBuf> = self
            .system_fonts
            .iter()
            .filter(|entry| slugify_family(&entry.family_name) == slug)
            .map(|entry| entry.path.clone())
            .collect();
        let name = self.family_name(&slug);
        if !files.is_empty() && self.copying_system_fonts.insert(slug.clone()) {
            let title = format!("Copying '{name}' to My Library");
            self.status_banner = Some(format!("{title}…"));
            self.activity.start(Work::Copy(slug.clone()), title);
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
        let name = self.family_name(&slug);
        let set = self
            .yafa_state
            .collections
            .entry(collection.clone())
            .or_default();
        self.undoable = Some(if set.remove(&slug) {
            format!("Removed {name} from '{collection}'.")
        } else {
            set.insert(slug);
            format!("Added {name} to '{collection}'.")
        });
        self.update_cards(effects);
        effects.push(AppEffect::SaveStateOnly);
    }

    pub(super) fn add_custom_tag(&mut self, effects: &mut Vec<AppEffect>) {
        if let Some(drawer) = &mut self.drawer {
            let raw = drawer.custom_tag_input.trim().to_string();
            if !raw.is_empty() {
                self.yafa_state.add_custom_tag(&drawer.slug, &raw);
                let tag = normalize_tag(&raw);
                self.undoable = Some(format!("Tagged {} with '{tag}'.", drawer.name));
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
            drawer.has_chosen_source = true;
            drawer.source_name = offer.provider.display_name().to_string();
            drawer.source_url = offer.homepage_url.clone();
            let preview_url = drawer.previewed_offer(&offer).preview_font_url.clone();
            drawer.online_preview_url = preview_url;
            if !drawer.is_installed {
                drawer.license = offer.license;
                drawer.offer_styles(&offer);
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

/// Whether the text that came with a font isn't a license.
pub(super) fn has_only_readme(families: &[FamilySummary], slug: &str) -> bool {
    let family = families.iter().find(|family| family.slug == slug);
    family
        .and_then(|family| family.license_text_file.as_deref())
        .is_some_and(|file| !is_license_filename(file))
}

/// Reads the license text of an installed font, if it came with one.
fn license_effect(
    paths: Option<&YafaPaths>,
    families: &[FamilySummary],
    slug: &str,
) -> Option<AppEffect> {
    let family = families.iter().find(|family| family.slug == slug)?;
    // It has to be in the folder of the font, whatever `family.toml` says.
    let name = Path::new(family.license_text_file.as_deref()?).file_name()?;
    Some(AppEffect::ReadLicense {
        slug: slug.to_string(),
        file: paths?.family_dir(slug).join(name),
    })
}

//! Builds the font cards of the current view and narrows them down by search and tags.
//!
//! The cards are built once whenever the fonts or the view change. A keystroke in the search
//! field only filters and sorts them.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use yafa_core::{FamilySummary, LicenseKind, slugify_family};
use yafa_os::{Removal, SystemFontEntry, SystemFontOrigin};
use yafa_sources::{FontSourceOffer, LocalStatus, MergedCatalogFamily, ProviderKind};

use crate::facets::ValueCounts;
use crate::search::{CompiledQuery, SearchTerms};
use crate::state::{AppState, FontCardItem, NavView, SortOrder, SystemOriginFilter};

/// Every card of the current view, before search and tags are applied.
#[derive(Debug, Clone, Default)]
pub(crate) struct CardPool {
    entries: Vec<PoolEntry>,
    counts: ValueCounts,
}

#[derive(Debug, Clone)]
struct PoolEntry {
    card: Arc<FontCardItem>,
    terms: SearchTerms,
}

impl CardPool {
    fn new(cards: impl Iterator<Item = FontCardItem>) -> Self {
        let entries: Vec<PoolEntry> = cards
            .map(|card| PoolEntry {
                terms: SearchTerms::of(&card),
                card: Arc::new(card),
            })
            .collect();
        let mut counts = ValueCounts::default();
        for entry in &entries {
            counts.add(&entry.card);
        }
        Self { entries, counts }
    }
}

/// Where an installed font comes from.
pub(crate) fn source_name(family: &FamilySummary) -> String {
    match family.source.as_deref() {
        Some("system") => "System Fonts".to_string(),
        Some("local-drop" | "inbox") => "Local Import".to_string(),
        Some("link") => "Imported from a Link".to_string(),
        Some(id) => ProviderKind::from_id(id).display_name().to_string(),
        None => "Local Library".to_string(),
    }
}

impl AppState {
    fn with_custom_tags(&self, slug: &str, tags: &BTreeSet<String>) -> BTreeSet<String> {
        let custom = self.yafa_state.custom_tags.get(slug);
        tags.iter()
            .chain(custom.into_iter().flatten())
            .cloned()
            .collect()
    }

    fn build_online_card(&self, fam: &MergedCatalogFamily) -> Option<FontCardItem> {
        let disabled = &self.yafa_state.preferences.disabled_providers;
        let mut all_offers =
            std::iter::once(&fam.primary_source).chain(fam.alternative_sources.iter());
        let active_offer = all_offers.find(|offer| !disabled.contains(offer.provider.as_str()))?;
        let alts: Vec<FontSourceOffer> = std::iter::once(&fam.primary_source)
            .chain(fam.alternative_sources.iter())
            .filter(|o| {
                !disabled.contains(o.provider.as_str()) && o.provider != active_offer.provider
            })
            .cloned()
            .collect();

        let local_preview_path = self.local_preview_files.get(&fam.slug).cloned();
        let online_preview_url = active_offer
            .preview_font_url
            .clone()
            .or_else(|| alts.iter().find_map(|o| o.preview_font_url.clone()));
        Some(FontCardItem {
            id: format!("online:{}", fam.id),
            slug: fam.slug.clone(),
            name: fam.name.clone(),
            designer: fam.designer.clone(),
            foundry: fam.foundry.clone().or_else(|| fam.designer.clone()),
            license: active_offer.license,
            is_variable: fam.is_variable,
            axes: fam.axes.clone(),
            style_count: match active_offer
                .styles
                .iter()
                .filter(|s| !s.is_variable)
                .count()
            {
                0 => active_offer.styles.len(),
                fixed_styles => fixed_styles,
            },
            tags: self.with_custom_tags(&fam.slug, &fam.tags),
            scripts: fam.scripts.clone(),
            local_status: fam.local_status,
            is_favorite: self.yafa_state.favorites.contains(&fam.slug),
            local_preview_path,
            local_face_index: 0,
            online_preview_url,
            source_name: active_offer.provider.display_name().to_string(),
            source_url: active_offer.homepage_url.clone(),
            notes: None,
            primary_offer: Some(active_offer.clone()),
            alternative_sources: alts,
            source_view: NavView::BrowseOnline,
            system_origin: None,
            is_movable: false,
            popularity_score: fam.popularity_score,
            date_added: fam.date_added.clone(),
            updated_at: 0,
        })
    }

    /// How popular the online fonts are, by slug. Installed ones are sorted by it as well.
    fn known_popularity(&self) -> HashMap<&str, f64> {
        let families = self.online_families.iter();
        families
            .filter_map(|fam| Some((fam.slug.as_str(), fam.popularity_score?)))
            .collect()
    }

    fn build_local_card(
        &self,
        fam: &FamilySummary,
        source_view: NavView,
        popularity: &HashMap<&str, f64>,
    ) -> FontCardItem {
        let is_active = self.yafa_state.active.contains_key(&fam.slug);
        FontCardItem {
            id: format!("local:{}", fam.slug),
            slug: fam.slug.clone(),
            name: fam.name.clone(),
            designer: fam.designer.clone(),
            foundry: fam.foundry.clone().or_else(|| fam.designer.clone()),
            license: fam.license,
            is_variable: fam.is_variable,
            axes: fam.axes.clone(),
            style_count: fam.style_count,
            tags: self.with_custom_tags(&fam.slug, &fam.tags),
            scripts: fam.scripts.clone(),
            local_status: if is_active {
                LocalStatus::Active
            } else {
                LocalStatus::InLibrary
            },
            is_favorite: self.yafa_state.favorites.contains(&fam.slug),
            local_preview_path: self.local_preview_files.get(&fam.slug).cloned(),
            local_face_index: 0,
            online_preview_url: None,
            primary_offer: None,
            alternative_sources: Vec::new(),
            source_name: source_name(fam),
            source_url: fam.source_url.clone(),
            notes: fam.notes.clone(),
            source_view,
            system_origin: None,
            is_movable: false,
            popularity_score: popularity.get(fam.slug.as_str()).copied(),
            // Here it matters when the font came into the library, not when it was published.
            date_added: None,
            updated_at: fam.updated_at,
        }
    }

    fn build_system_cards(&self) -> Vec<FontCardItem> {
        let mut grouped: BTreeMap<String, Vec<&SystemFontEntry>> = BTreeMap::new();
        for entry in &self.system_fonts {
            grouped
                .entry(slugify_family(&entry.family_name))
                .or_default()
                .push(entry);
        }
        grouped
            .into_iter()
            .map(|(slug, mut entries)| {
                entries.sort_by(|a, b| {
                    a.weight
                        .cmp(&b.weight)
                        .then_with(|| a.style.cmp(&b.style))
                        .then_with(|| a.subfamily_name.cmp(&b.subfamily_name))
                });
                let preview = entries
                    .iter()
                    .find(|e| e.is_variable && e.style == yafa_core::FontStyle::Normal)
                    .or_else(|| {
                        entries
                            .iter()
                            .find(|e| e.weight == 400 && e.style == yafa_core::FontStyle::Normal)
                    })
                    .copied()
                    .unwrap_or(entries[0]);
                let is_variable = entries.iter().any(|e| e.is_variable);
                let origin = if entries
                    .iter()
                    .any(|e| e.origin == SystemFontOrigin::UserInstalled)
                {
                    SystemFontOrigin::UserInstalled
                } else {
                    SystemFontOrigin::OsBundled
                };
                let designer = entries.iter().find_map(|e| e.designer.clone());
                let foundry = entries
                    .iter()
                    .find_map(|e| e.foundry.clone())
                    .or_else(|| designer.clone());
                let axes = entries
                    .iter()
                    .find(|e| !e.axes.is_empty())
                    .map(|e| e.axes.clone())
                    .unwrap_or_default();
                let mut tags = BTreeSet::new();
                if is_variable {
                    tags.insert("variable".to_string());
                }
                let tags = self.with_custom_tags(&slug, &tags);
                let scripts = entries.iter().flat_map(|e| e.scripts.clone()).collect();
                FontCardItem {
                    id: format!("system:{slug}"),
                    slug: slug.clone(),
                    name: preview.family_name.clone(),
                    designer,
                    foundry,
                    license: LicenseKind::Unknown,
                    is_variable,
                    axes,
                    style_count: entries.len(),
                    tags,
                    scripts,
                    local_status: LocalStatus::InLibrary,
                    is_favorite: self.yafa_state.favorites.contains(&slug),
                    local_preview_path: Some(preview.path.clone()),
                    local_face_index: preview.face_index,
                    online_preview_url: None,
                    primary_offer: None,
                    alternative_sources: Vec::new(),
                    source_name: origin.label().to_string(),
                    source_url: None,
                    notes: None,
                    source_view: NavView::System,
                    system_origin: Some(origin),
                    is_movable: entries.iter().any(|e| e.removal != Removal::Never),
                    popularity_score: None,
                    date_added: None,
                    updated_at: 0,
                }
            })
            .collect()
    }

    /// Builds the cards of the current view again and applies search, tags and sort order.
    /// Needed whenever fonts, favorites, collections or the view have changed.
    pub fn rebuild_filtered_cards(&mut self) {
        if self.system_counts == (0, 0, 0) && !self.system_fonts.is_empty() {
            self.system_counts = self.count_system_families();
        }
        self.refresh_sidebar_counts();
        self.card_pool = self.build_card_pool();
        self.refilter_cards();
    }

    fn build_card_pool(&self) -> CardPool {
        let is_cross_source_view = self.favorites_only || self.selected_collection.is_some();
        let members = self
            .selected_collection
            .as_ref()
            .map(|name| self.yafa_state.collections.get(name));
        let wants_slug = |slug: &str| {
            (!self.favorites_only || self.yafa_state.favorites.contains(slug))
                && members.is_none_or(|set| set.is_some_and(|set| set.contains(slug)))
        };

        let popularity = self.known_popularity();
        let raw: Vec<FontCardItem> = if is_cross_source_view {
            // Favorites and Collections span Local Library, Online Catalog, and System Fonts
            // (deduplicated by slug, preferring Local > Online > System) so starred or collected
            // fonts always show up regardless of which tab the user was previously viewing.
            // Pre-filter by slug membership before constructing cards to avoid cloning thousands
            // of non-matching online/system items.
            let mut seen_slugs: HashSet<String> = HashSet::new();
            let mut combined = Vec::new();
            for fam in &self.local_families {
                if wants_slug(&fam.slug) && seen_slugs.insert(fam.slug.clone()) {
                    combined.push(self.build_local_card(fam, NavView::MyLibrary, &popularity));
                }
            }
            for fam in &self.online_families {
                if wants_slug(&fam.slug)
                    && !seen_slugs.contains(&fam.slug)
                    && let Some(card) = self.build_online_card(fam)
                {
                    seen_slugs.insert(card.slug.clone());
                    combined.push(card);
                }
            }
            for card in self.build_system_cards() {
                if wants_slug(&card.slug) && seen_slugs.insert(card.slug.clone()) {
                    combined.push(card);
                }
            }
            combined
        } else {
            match self.active_view {
                NavView::BrowseOnline => self
                    .online_families
                    .iter()
                    .filter_map(|fam| self.build_online_card(fam))
                    .collect(),
                NavView::MyLibrary | NavView::Active => self
                    .local_families
                    .iter()
                    .filter(|fam| {
                        self.active_view != NavView::Active
                            || self.yafa_state.active.contains_key(&fam.slug)
                    })
                    .map(|fam| self.build_local_card(fam, self.active_view, &popularity))
                    .collect(),
                NavView::System => self
                    .build_system_cards()
                    .into_iter()
                    .filter(|card| match self.system_origin_filter {
                        SystemOriginFilter::All => true,
                        SystemOriginFilter::UserInstalled => {
                            card.system_origin == Some(SystemFontOrigin::UserInstalled)
                        }
                        SystemOriginFilter::OsBundled => {
                            card.system_origin == Some(SystemFontOrigin::OsBundled)
                        }
                    })
                    .collect(),
            }
        };

        // Leave out what this view never shows, so tag counts reflect what is really there.
        CardPool::new(raw.into_iter().filter(|card| {
            !(self.commercial_safe_only
                && card.source_view == NavView::BrowseOnline
                && !card.license.is_commercial_safe())
        }))
    }

    /// Applies search, tags and sort order to the cards of the current view.
    pub(crate) fn refilter_cards(&mut self) {
        let filters = self.effective_filters();
        self.filter_options = self.card_pool.counts.options(&filters, &self.yafa_state);

        let query = CompiledQuery::parse(&self.search_query, self.search_exact);
        let mut scored: Vec<(u32, &PoolEntry)> = self
            .card_pool
            .entries
            .iter()
            .filter(|entry| filters.accepts(&entry.card))
            .filter_map(|entry| Some((query.score(&entry.terms)?, entry)))
            .collect();
        // Without a query all scores are zero.
        scored.sort_by(|(score_a, a), (score_b, b)| {
            score_b
                .cmp(score_a)
                .then_with(|| compare(self.sort_order, self.random_seed, a, b))
        });
        let cards = scored
            .into_iter()
            .map(|(_, entry)| Arc::clone(&entry.card))
            .collect();
        self.show_cards(cards);

        // Dismiss inline preview if its card is no longer visible in the filtered list.
        if let Some(active) = &self.active_preview
            && !self.cached_cards.iter().any(|c| c.id == active.card_id)
        {
            self.active_preview = None;
        }
    }
}

fn compare(order: SortOrder, seed: u64, a: &PoolEntry, b: &PoolEntry) -> Ordering {
    let by_name = || a.terms.name().cmp(b.terms.name());
    let (a, b) = (&a.card, &b.card);
    match order {
        // Many sources don't say how popular a font is. These come last in both directions.
        SortOrder::Popular | SortOrder::LeastPopular => {
            match (a.popularity_score, b.popularity_score) {
                (Some(a), Some(b)) if order == SortOrder::Popular => b.total_cmp(&a),
                (Some(a), Some(b)) => a.total_cmp(&b),
                (a, b) => b.is_some().cmp(&a.is_some()),
            }
            .then_with(by_name)
        }
        SortOrder::Recent => b
            .date_added
            .cmp(&a.date_added)
            .then_with(|| b.updated_at.cmp(&a.updated_at))
            .then_with(by_name),
        SortOrder::Oldest => {
            // Fonts without a date come last.
            let a_key = (a.date_added.is_none(), a.date_added.as_deref());
            let b_key = (b.date_added.is_none(), b.date_added.as_deref());
            a_key
                .cmp(&b_key)
                .then_with(|| a.updated_at.cmp(&b.updated_at))
                .then_with(by_name)
        }
        SortOrder::Alphabetical => by_name(),
        SortOrder::ReverseAlphabetical => by_name().reverse(),
        SortOrder::MostStyles => b.style_count.cmp(&a.style_count).then_with(by_name),
        SortOrder::FewestStyles => {
            // Zero stands for an unknown number.
            let key = |card: &FontCardItem| (card.style_count == 0, card.style_count);
            key(a).cmp(&key(b)).then_with(by_name)
        }
        SortOrder::Random => shuffle_hash(&a.id, seed).cmp(&shuffle_hash(&b.id, seed)),
    }
}

fn shuffle_hash(id: &str, seed: u64) -> u64 {
    let mut h = seed ^ 0xcbf2_9ce4_8422_2325;
    for b in id.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h ^ (h >> 30)
}

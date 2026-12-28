//! Builds the font cards of the current view and narrows them down by search and tags.
//!
//! The cards are built once whenever the fonts or the view change. A keystroke in the search
//! field only filters and sorts them.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use yafa_core::{FamilySummary, LicenseKind, slugify_family};
use yafa_os::{SystemFontEntry, SystemFontOrigin};
use yafa_sources::{FontSourceOffer, LocalStatus, MergedCatalogFamily, ProviderKind};

use crate::search::{CompiledQuery, SearchTerms};
use crate::state::{AppState, FontCardItem, NavView, SortOrder, SystemOriginFilter};

/// Preferred ordering of high-signal tags shown in the dynamic tag filter bar
/// (only tags actually populated in the current view are displayed).
pub const PREFERRED_TAG_ORDER: &[&str] = &[
    "sans-serif",
    "serif",
    "display",
    "monospace",
    "handwriting",
    "variable",
    "modern",
    "editorial",
    "friendly",
    "vintage",
    "sci-fi",
    "coding",
    "artistic",
    "geometric",
    "grotesque",
    "slab",
];

/// Every card of the current view, before search and tags are applied.
#[derive(Debug, Clone, Default)]
pub(crate) struct CardPool {
    entries: Vec<PoolEntry>,
    tag_counts: HashMap<String, usize>,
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
        let mut tag_counts: HashMap<String, usize> = HashMap::new();
        for PoolEntry { card, .. } in &entries {
            for tag in &card.tags {
                match tag_counts.get_mut(tag) {
                    Some(count) => *count += 1,
                    None => {
                        tag_counts.insert(tag.clone(), 1);
                    }
                }
            }
            if card.is_variable && !card.tags.contains("variable") {
                *tag_counts.entry("variable".to_string()).or_insert(0) += 1;
            }
        }
        Self {
            entries,
            tag_counts,
        }
    }
}

impl AppState {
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
            tags: fam.tags.clone(),
            local_status: fam.local_status,
            is_favorite: self.yafa_state.favorites.contains(&fam.slug),
            local_preview_path,
            local_face_index: 0,
            online_preview_url,
            source_name: active_offer.provider.display_name().to_string(),
            source_url: active_offer.homepage_url.clone(),
            primary_offer: Some(active_offer.clone()),
            alternative_sources: alts,
            source_view: NavView::BrowseOnline,
            system_origin: None,
            popularity_score: fam.popularity_score,
            date_added: fam.date_added.clone(),
            updated_at: 0,
        })
    }

    fn build_local_card(&self, fam: &FamilySummary, source_view: NavView) -> FontCardItem {
        let is_active = self.yafa_state.active.contains_key(&fam.slug);
        let mut tags = fam.tags.clone();
        if let Some(custom) = self.yafa_state.custom_tags.get(&fam.slug) {
            tags.extend(custom.iter().cloned());
        }
        let src_name = fam
            .source
            .as_deref()
            .map(|id| match id {
                "system" => "System Fonts".to_string(),
                "local-drop" | "inbox" => "Local Import".to_string(),
                id => ProviderKind::from_id(id).display_name().to_string(),
            })
            .unwrap_or_else(|| "Local Library".to_string());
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
            tags,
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
            source_name: src_name,
            source_url: fam.source_url.clone(),
            source_view,
            system_origin: None,
            popularity_score: None,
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
                if let Some(custom) = self.yafa_state.custom_tags.get(&slug) {
                    tags.extend(custom.iter().cloned());
                }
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
                    local_status: LocalStatus::InLibrary,
                    is_favorite: self.yafa_state.favorites.contains(&slug),
                    local_preview_path: Some(preview.path.clone()),
                    local_face_index: preview.face_index,
                    online_preview_url: None,
                    primary_offer: None,
                    alternative_sources: Vec::new(),
                    source_name: origin.label().to_string(),
                    source_url: None,
                    source_view: NavView::System,
                    system_origin: Some(origin),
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
                    combined.push(self.build_local_card(fam, NavView::MyLibrary));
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
                    .map(|fam| self.build_local_card(fam, self.active_view))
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
        self.available_tags = self.tags_worth_showing();

        let query = CompiledQuery::parse(&self.search_query, self.search_exact);
        let mut scored: Vec<(u32, &PoolEntry)> = self
            .card_pool
            .entries
            .iter()
            .filter(|entry| {
                self.selected_tags.iter().all(|tag| {
                    entry.card.tags.contains(tag) || (tag == "variable" && entry.card.is_variable)
                })
            })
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

    fn tags_worth_showing(&self) -> Vec<(String, usize)> {
        // Minimum threshold avoids showing sparse 1-2 font tags on large catalogs while still
        // surfacing tags in small local libraries.
        let min_count = if self.card_pool.entries.len() >= 40 {
            5
        } else {
            1
        };
        let mut dynamic_tags: Vec<(String, usize)> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();

        for &pref in PREFERRED_TAG_ORDER {
            let cnt = self.card_pool.tag_counts.get(pref).copied().unwrap_or(0);
            if cnt >= min_count || self.selected_tags.contains(pref) {
                dynamic_tags.push((pref.to_string(), cnt));
                seen.insert(pref.to_string());
            }
        }
        // Always retain any manually selected tag so the user can toggle it off.
        for sel in &self.selected_tags {
            if !seen.contains(sel) {
                let cnt = self.card_pool.tag_counts.get(sel).copied().unwrap_or(0);
                dynamic_tags.push((sel.clone(), cnt));
                seen.insert(sel.clone());
            }
        }
        // Fill up to 12 tags with the most populated remaining tags if fewer than 10 preferred matched.
        if dynamic_tags.len() < 10 {
            let mut extras: Vec<(String, usize)> = self
                .card_pool
                .tag_counts
                .iter()
                .filter(|(t, c)| !seen.contains(*t) && **c >= min_count)
                .map(|(t, c)| (t.clone(), *c))
                .collect();
            extras.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            for pair in extras
                .into_iter()
                .take(12usize.saturating_sub(dynamic_tags.len()))
            {
                dynamic_tags.push(pair);
            }
        }
        dynamic_tags
    }
}

fn compare(order: SortOrder, seed: u64, a: &PoolEntry, b: &PoolEntry) -> Ordering {
    let by_name = || a.terms.name().cmp(b.terms.name());
    let (a, b) = (&a.card, &b.card);
    match order {
        SortOrder::Popular => {
            let popularity = |card: &FontCardItem| card.popularity_score.unwrap_or(0.0);
            popularity(b).total_cmp(&popularity(a)).then_with(by_name)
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

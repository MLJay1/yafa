//! What cards can be filtered by, sorted into categories.

use std::collections::{BTreeSet, HashMap};

use yafa_core::{YafaState, script_position};
use yafa_sources::LocalStatus;

use crate::state::{AppState, FontCardItem, NavView};

const CLASSIFICATIONS: &[&str] = &[
    "sans-serif",
    "serif",
    "slab",
    "display",
    "monospace",
    "handwriting",
    "variable",
];

/// Moods that are listed first. The others follow, the most frequent first.
const PREFERRED_MOODS: &[&str] = &[
    "modern",
    "editorial",
    "friendly",
    "vintage",
    "sci-fi",
    "coding",
    "artistic",
    "geometric",
    "grotesque",
];
/// The online sources use hundreds of tags.
const MAX_MOODS: usize = 36;

/// Whether fonts are listed that are or are not in the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InstallFilter {
    #[default]
    All,
    Installed,
    NotInstalled,
}

impl InstallFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Installed => "Installed",
            Self::NotInstalled => "Not installed",
        }
    }

    fn accepts(self, card: &FontCardItem) -> bool {
        match self {
            Self::All => true,
            Self::Installed => is_installed(card),
            Self::NotInstalled => !is_installed(card),
        }
    }
}

/// The filters the user has chosen.
///
/// Installed or not, source, license, scripts and tags narrow the fonts down one after the other.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CardFilters {
    pub install: InstallFilter,
    /// Names of sources. A font has to be offered by one of them.
    pub sources: BTreeSet<String>,
    /// See [`yafa_core::LicenseKind::as_str`]. A font has one license, so one of them is enough.
    pub licenses: BTreeSet<String>,
    pub scripts: BTreeSet<String>,
    pub tags: BTreeSet<String>,
    /// One of the chosen tags is enough, and one of the scripts. Otherwise a font needs all.
    pub match_any: bool,
}

impl CardFilters {
    /// Without what only the state knows, see [`AppState::effective_filters`].
    pub(crate) fn accepts(&self, card: &FontCardItem) -> bool {
        let matches = |chosen: &BTreeSet<String>, has: &dyn Fn(&str) -> bool| {
            if self.match_any && !chosen.is_empty() {
                chosen.iter().any(|value| has(value))
            } else {
                chosen.iter().all(|value| has(value))
            }
        };
        self.install.accepts(card)
            && (self.sources.is_empty() || sources(card).any(|name| self.sources.contains(name)))
            && (self.licenses.is_empty() || self.licenses.contains(card.license.as_str()))
            && matches(&self.scripts, &|script| card.scripts.contains(script))
            && matches(&self.tags, &|tag| has_tag(card, tag))
    }

    pub fn count(&self) -> usize {
        usize::from(self.install != InstallFilter::All)
            + self.sources.len()
            + self.licenses.len()
            + self.scripts.len()
            + self.tags.len()
    }

    /// How tags are matched stays: it is a preference more than a filter.
    pub(crate) fn clear(&mut self) {
        *self = Self {
            match_any: self.match_any,
            ..Self::default()
        };
    }
}

/// Adds the value to the set or takes it out.
pub(crate) fn toggle(set: &mut BTreeSet<String>, value: String) {
    if !set.remove(&value) {
        set.insert(value);
    }
}

fn is_installed(card: &FontCardItem) -> bool {
    card.local_status != LocalStatus::NotInstalled
}

fn has_tag(card: &FontCardItem, tag: &str) -> bool {
    card.tags.contains(tag) || (tag == "variable" && card.is_variable)
}

fn sources(card: &FontCardItem) -> impl Iterator<Item = &str> {
    let others = card.alternative_sources.iter();
    std::iter::once(card.source_name.as_str())
        .chain(others.map(|offer| offer.provider.display_name()))
}

/// A value to filter by, and how many fonts of the view have it.
pub type Choice = (String, usize);

/// Everything the current view can be filtered by.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FilterOptions {
    pub installed: usize,
    pub not_installed: usize,
    pub sources: Vec<Choice>,
    pub licenses: Vec<Choice>,
    pub classifications: Vec<Choice>,
    pub moods: Vec<Choice>,
    pub scripts: Vec<Choice>,
    pub custom_tags: Vec<Choice>,
}

/// How often each value occurs among the cards of a view.
#[derive(Debug, Clone, Default)]
pub(crate) struct ValueCounts {
    total: usize,
    installed: usize,
    sources: HashMap<String, usize>,
    licenses: HashMap<String, usize>,
    scripts: HashMap<String, usize>,
    tags: HashMap<String, usize>,
}

impl ValueCounts {
    pub(crate) fn add(&mut self, card: &FontCardItem) {
        fn count(counts: &mut HashMap<String, usize>, value: &str) {
            match counts.get_mut(value) {
                Some(count) => *count += 1,
                None => {
                    counts.insert(value.to_string(), 1);
                }
            }
        }
        self.total += 1;
        self.installed += usize::from(is_installed(card));
        for source in sources(card) {
            count(&mut self.sources, source);
        }
        count(&mut self.licenses, card.license.as_str());
        for script in &card.scripts {
            count(&mut self.scripts, script);
        }
        for tag in &card.tags {
            count(&mut self.tags, tag);
        }
        if card.is_variable && !card.tags.contains("variable") {
            count(&mut self.tags, "variable");
        }
    }

    /// Chosen values are always listed, so that they can be taken back.
    pub(crate) fn options(&self, chosen: &CardFilters, state: &YafaState) -> FilterOptions {
        let choice = |counts: &HashMap<String, usize>, value: &str| {
            let count = counts.get(value).copied().unwrap_or(0);
            (value.to_string(), count)
        };
        let all = |counts: &HashMap<String, usize>, chosen: &BTreeSet<String>| {
            let mut values: BTreeSet<&str> = counts.keys().map(String::as_str).collect();
            values.extend(chosen.iter().map(String::as_str));
            let choices: Vec<Choice> = values.into_iter().map(|v| choice(counts, v)).collect();
            choices
        };
        let by_count = |a: &Choice, b: &Choice| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0));

        let mut sources = all(&self.sources, &chosen.sources);
        sources.sort_by(by_count);
        let mut licenses = all(&self.licenses, &chosen.licenses);
        licenses.sort_by(by_count);
        let mut scripts = all(&self.scripts, &chosen.scripts);
        scripts.sort_by_key(|(script, _)| script_position(script));

        let listed = |tags: &[&str], min_count: usize| {
            let choices = tags.iter().map(|tag| choice(&self.tags, tag));
            let is_worth_it = |(tag, count): &Choice| *count >= min_count || is_chosen(chosen, tag);
            choices.filter(is_worth_it).collect::<Vec<_>>()
        };
        // A tag that hardly any font of a large catalog has only takes up space.
        let min_count = if self.total >= 40 { 5 } else { 1 };
        let is_known = |tag: &str| CLASSIFICATIONS.contains(&tag) || PREFERRED_MOODS.contains(&tag);
        let custom: BTreeSet<&str> = state
            .custom_tags
            .values()
            .flatten()
            .map(String::as_str)
            .filter(|tag| !is_known(tag))
            .collect();
        let mut others = all(&self.tags, &chosen.tags);
        others.retain(|(tag, count)| {
            !is_known(tag)
                && !custom.contains(tag.as_str())
                && (*count >= min_count || is_chosen(chosen, tag))
        });
        others.sort_by(|a, b| {
            let is_new = |choice: &Choice| !is_chosen(chosen, &choice.0);
            is_new(a).cmp(&is_new(b)).then_with(|| by_count(a, b))
        });
        let mut moods = listed(PREFERRED_MOODS, min_count);
        others.truncate(MAX_MOODS - moods.len());
        others.sort_by(by_count);
        moods.extend(others);

        FilterOptions {
            installed: self.installed,
            not_installed: self.total - self.installed,
            sources,
            licenses,
            classifications: listed(CLASSIFICATIONS, 1),
            moods,
            scripts,
            custom_tags: custom.iter().map(|tag| choice(&self.tags, tag)).collect(),
        }
    }
}

fn is_chosen(filters: &CardFilters, tag: &str) -> bool {
    filters.tags.contains(tag)
}

impl AppState {
    /// Lists that mix fonts in the library with others.
    pub(crate) fn shows_install_filter(&self) -> bool {
        self.active_view == NavView::BrowseOnline || self.shows_all_sources()
    }

    /// The fonts of the system have no source but the system.
    pub(crate) fn shows_source_filter(&self) -> bool {
        self.active_view != NavView::System || self.shows_all_sources()
    }

    /// Yafa doesn't read the licenses of system fonts.
    pub(crate) fn shows_license_filter(&self) -> bool {
        self.shows_source_filter()
    }

    fn shows_all_sources(&self) -> bool {
        self.favorites_only || self.selected_collection.is_some()
    }

    /// The chosen filters, without those that are not offered in the current view.
    pub fn effective_filters(&self) -> CardFilters {
        let mut filters = self.filters.clone();
        if !self.shows_install_filter() {
            filters.install = InstallFilter::All;
        }
        if !self.shows_source_filter() {
            filters.sources.clear();
        }
        if !self.shows_license_filter() {
            filters.licenses.clear();
        }
        filters
    }
}

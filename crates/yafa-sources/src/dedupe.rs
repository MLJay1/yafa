use std::collections::{BTreeMap, BTreeSet, HashSet};

use yafa_core::{FamilySummary, YafaState, normalize_tag};

use crate::model::{
    CatalogEntry, CatalogFilter, FontSourceOffer, LocalStatus, MergedCatalogFamily, source_priority,
};

/// Combines entries for the same font from different providers.
///
/// Fonts are matched by name alone: providers often credit the same font differently, one naming
/// the designer and another the foundry. Two fonts of one name at a single provider stay separate.
pub fn merge_catalog_entries(
    entries: Vec<CatalogEntry>,
    local_families: &[FamilySummary],
    state: &YafaState,
) -> Vec<MergedCatalogFamily> {
    let local_slugs: HashSet<&str> = local_families.iter().map(|f| f.slug.as_str()).collect();

    // Sort deterministically so cross-provider grouping and `-2` disambiguation never depend
    // on input row order.
    let mut entries = entries;
    rank_popularity(&mut entries);
    entries.sort_by(|a, b| {
        a.slug
            .cmp(&b.slug)
            .then_with(|| {
                source_priority(&a.provider, a.is_variable)
                    .cmp(&source_priority(&b.provider, b.is_variable))
            })
            .then_with(|| a.provider.as_str().cmp(b.provider.as_str()))
            .then_with(|| a.provider_font_id.cmp(&b.provider_font_id))
    });

    let mut buckets: BTreeMap<String, Vec<Vec<CatalogEntry>>> = BTreeMap::new();
    for entry in entries {
        let groups = buckets.entry(entry.slug.clone()).or_default();
        match groups
            .iter_mut()
            .find(|group| group.iter().all(|other| other.provider != entry.provider))
        {
            Some(group) => group.push(entry),
            None => groups.push(vec![entry]),
        }
    }

    // Reserve every primary base slug up front so `-2`/`-3` suffixes never collide with an
    // existing real family like `"Foo 2"`.
    let mut reserved_slugs: HashSet<String> = buckets.keys().cloned().collect();
    let mut merged = Vec::new();
    for (base_slug, groups) in buckets {
        for (index, mut group) in groups.into_iter().enumerate() {
            group.sort_by_key(|e| source_priority(&e.provider, e.is_variable));

            let primary = &group[0];
            // The slug names the library folder, so it has to differ as well.
            let slug = if index == 0 {
                base_slug.clone()
            } else {
                let mut suffix = index + 1;
                loop {
                    let candidate = format!("{base_slug}-{suffix}");
                    if reserved_slugs.insert(candidate.clone()) {
                        break candidate;
                    }
                    suffix += 1;
                }
            };

            let mut tags = BTreeSet::new();
            let mut scripts = BTreeSet::new();
            let mut tag_weights: BTreeMap<String, f32> = BTreeMap::new();
            let mut is_variable = false;
            let mut axes = Vec::new();
            let mut designer = None;
            let mut foundry = None;
            let mut popularity_score: Option<f64> = None;
            let mut date_added: Option<String> = None;

            for item in &group {
                tags.extend(item.tags.iter().cloned());
                scripts.extend(item.scripts.iter().cloned());
                for (tag, weight) in &item.tag_weights {
                    tag_weights
                        .entry(tag.clone())
                        .and_modify(|w| {
                            if *weight > *w {
                                *w = *weight;
                            }
                        })
                        .or_insert(*weight);
                }
                if item.is_variable {
                    is_variable = true;
                }
                if axes.is_empty() && !item.axes.is_empty() {
                    axes = item.axes.clone();
                }
                if designer.is_none() && item.designer.is_some() {
                    designer = item.designer.clone();
                }
                if foundry.is_none() && item.foundry.is_some() {
                    foundry = item.foundry.clone();
                }
                if let Some(score) = item.popularity_score {
                    popularity_score = Some(match popularity_score {
                        Some(existing) => existing.max(score),
                        None => score,
                    });
                }
                if let Some(date) = &item.date_added {
                    date_added = Some(match date_added {
                        Some(existing) if existing.as_str() >= date.as_str() => existing,
                        _ => date.clone(),
                    });
                }
            }

            let primary_source = FontSourceOffer::from(primary);
            let alternative_sources = group[1..].iter().map(FontSourceOffer::from).collect();

            let local_status = if !local_slugs.contains(slug.as_str()) {
                LocalStatus::NotInstalled
            } else if state.active.contains_key(&slug) {
                LocalStatus::Active
            } else {
                LocalStatus::InLibrary
            };

            merged.push(MergedCatalogFamily {
                id: slug.clone(),
                slug,
                name: primary.name.clone(),
                designer,
                foundry,
                license: primary.license,
                is_variable,
                axes,
                tags,
                tag_weights,
                primary_source,
                alternative_sources,
                local_status,
                popularity_score,
                date_added,
                scripts,
            });
        }
    }

    merged.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
    });
    merged
}

/// Every source counts popularity in its own way. This replaces the numbers with the share of the
/// source's other fonts that are less popular, from 0 to 1. If all fonts of a source have the same
/// number, it says nothing. Neither does zero: Fontshare has it for fonts it doesn't count.
fn rank_popularity(entries: &mut [CatalogEntry]) {
    let mut scores: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for entry in entries.iter_mut() {
        entry.popularity_score = entry.popularity_score.filter(|score| *score > 0.0);
        if let Some(score) = entry.popularity_score {
            let provider = entry.provider.as_str().to_string();
            scores.entry(provider).or_default().push(score);
        }
    }
    for scores in scores.values_mut() {
        scores.sort_by(f64::total_cmp);
    }
    for entry in entries {
        let all = scores.get(entry.provider.as_str());
        entry.popularity_score = entry.popularity_score.zip(all).and_then(|(score, all)| {
            let less = all.partition_point(|other| *other < score);
            let more = all.len() - all.partition_point(|other| *other <= score);
            (less + more > 0).then(|| less as f64 / (less + more) as f64)
        });
    }
}

/// Filters merged online catalog families according to user search/filter criteria.
pub fn filter_catalog(
    families: &[MergedCatalogFamily],
    filter: &CatalogFilter,
) -> Vec<MergedCatalogFamily> {
    let query = filter
        .text
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let required_tags: Vec<String> = filter
        .tags
        .iter()
        .map(|t| normalize_tag(t))
        .filter(|t| !t.is_empty())
        .collect();

    families
        .iter()
        .filter(|family| {
            if filter.commercial_safe_only && !family.license.is_commercial_safe() {
                return false;
            }
            if filter.variable_only && !family.is_variable {
                return false;
            }
            if let Some(status) = filter.local_status
                && family.local_status != status
            {
                return false;
            }
            if let Some(provider) = &filter.provider {
                let matches_primary = &family.primary_source.provider == provider;
                let matches_alt = family
                    .alternative_sources
                    .iter()
                    .any(|s| &s.provider == provider);
                if !matches_primary && !matches_alt {
                    return false;
                }
            }
            if !required_tags.is_empty() && !required_tags.iter().all(|t| family.tags.contains(t)) {
                return false;
            }
            if let Some(q) = &query {
                let in_name = family.name.to_ascii_lowercase().contains(q);
                let in_slug = family.slug.contains(q);
                let in_designer = family
                    .designer
                    .as_deref()
                    .is_some_and(|d| d.to_ascii_lowercase().contains(q));
                let in_tags = family.tags.iter().any(|t| t.contains(q));
                if !(in_name || in_slug || in_designer || in_tags) {
                    return false;
                }
            }
            true
        })
        .cloned()
        .collect()
}

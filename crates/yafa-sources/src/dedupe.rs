use std::collections::{BTreeMap, BTreeSet, HashSet};

use yafa_core::{FamilySummary, YafaState, normalize_tag, slugify_family};

use crate::model::{
    CatalogEntry, CatalogFilter, FontSourceOffer, LocalStatus, MergedCatalogFamily, source_priority,
};

const DESIGNER_STOP_WORDS: &[&str] = &[
    "foundry", "type", "studio", "the", "inc", "llc", "typeface", "design", "co", "ltd",
];

/// Determines whether two designer/foundry strings refer to the same creator.
///
/// Returns `true` when either side is absent/empty, exact/substring match, or
/// token Jaccard similarity is at least `0.4`.
pub fn designers_similar(a: Option<&str>, b: Option<&str>) -> bool {
    let Some(a_raw) = a.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    let Some(b_raw) = b.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };

    let a_lower = a_raw.to_ascii_lowercase();
    let b_lower = b_raw.to_ascii_lowercase();
    if a_lower == b_lower || a_lower.contains(&b_lower) || b_lower.contains(&a_lower) {
        return true;
    }

    let a_tokens = tokenize_designer(&a_lower);
    let b_tokens = tokenize_designer(&b_lower);
    if a_tokens.is_empty() || b_tokens.is_empty() {
        return true;
    }

    let intersection = a_tokens.intersection(&b_tokens).count() as f32;
    let union = a_tokens.union(&b_tokens).count() as f32;
    (intersection / union) >= 0.4
}

fn tokenize_designer(input: &str) -> HashSet<String> {
    input
        .split(|c: char| !c.is_alphanumeric())
        .filter(|tok| !tok.is_empty() && !DESIGNER_STOP_WORDS.contains(tok))
        .map(str::to_string)
        .collect()
}

/// Deduplicates catalog entries across providers while avoiding false merges of
/// unrelated fonts that share a generic name.
pub fn merge_catalog_entries(
    entries: Vec<CatalogEntry>,
    local_families: &[FamilySummary],
    state: &YafaState,
) -> Vec<MergedCatalogFamily> {
    let local_slugs: HashSet<&str> = local_families.iter().map(|f| f.slug.as_str()).collect();

    // Group entries by slug; split colliding slugs with dissimilar designers into separate buckets.
    let mut buckets: BTreeMap<String, Vec<Vec<CatalogEntry>>> = BTreeMap::new();
    for entry in entries {
        let groups = buckets.entry(entry.slug.clone()).or_default();
        if let Some(existing_group) = groups
            .iter_mut()
            .find(|g| designers_similar(g[0].designer.as_deref(), entry.designer.as_deref()))
        {
            existing_group.push(entry);
        } else {
            groups.push(vec![entry]);
        }
    }

    let mut merged = Vec::new();
    for (slug, groups) in buckets {
        let split_collision = groups.len() > 1;
        for mut group in groups {
            group.sort_by_key(|e| source_priority(&e.provider, e.is_variable));

            let primary = &group[0];
            let id = if split_collision {
                let d_slug = primary
                    .designer
                    .as_deref()
                    .map(slugify_family)
                    .unwrap_or_else(|| primary.provider.as_str().to_string());
                format!("{slug}--{d_slug}")
            } else {
                slug.clone()
            };

            let mut tags = BTreeSet::new();
            let mut tag_weights: BTreeMap<String, f32> = BTreeMap::new();
            let mut is_variable = false;
            let mut axes = Vec::new();
            let mut designer = None;
            let mut foundry = None;
            let mut popularity_score: Option<f64> = None;
            let mut date_added: Option<String> = None;

            for item in &group {
                tags.extend(item.tags.iter().cloned());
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

            let local_status = if state.active.contains_key(&slug) {
                LocalStatus::Active
            } else if local_slugs.contains(slug.as_str()) {
                LocalStatus::InLibrary
            } else {
                LocalStatus::NotInstalled
            };

            merged.push(MergedCatalogFamily {
                id,
                slug: slug.clone(),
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

use std::collections::{BTreeMap, BTreeSet};

use yafa_core::{FamilySummary, LicenseKind, YafaState};
use yafa_sources::{
    CatalogEntry, CatalogFilter, LocalStatus, ProviderKind, filter_catalog, merge_catalog_entries,
};

fn entry(
    provider: ProviderKind,
    name: &str,
    slug: &str,
    designer: Option<&str>,
    is_variable: bool,
    license: LicenseKind,
    tags: &[&str],
) -> CatalogEntry {
    CatalogEntry {
        provider,
        provider_font_id: slug.to_string(),
        slug: slug.to_string(),
        name: name.to_string(),
        designer: designer.map(str::to_string),
        foundry: designer.map(str::to_string),
        license,
        license_url: None,
        homepage_url: None,
        is_variable,
        axes: Vec::new(),
        styles: Vec::new(),
        download_url: Some(format!("https://example.com/{slug}.zip")),
        preview_font_url: None,
        tags: tags.iter().map(|s| s.to_string()).collect(),
        tag_weights: BTreeMap::new(),
        popularity_score: None,
        date_added: None,
        missing_charsets: Vec::new(),
        scripts: Default::default(),
    }
}

#[test]
fn merges_duplicates_by_priority_and_preserves_alternatives() {
    let entries = vec![
        entry(
            ProviderKind::FontSquirrel,
            "Sample Sans",
            "sample-sans",
            Some("Studio Alpha"),
            false,
            LicenseKind::CommercialFree,
            &["sans-serif"],
        ),
        entry(
            ProviderKind::GoogleFonts,
            "Sample Sans",
            "sample-sans",
            Some("Studio Alpha"),
            true,
            LicenseKind::Ofl,
            &["modern", "variable"],
        ),
        entry(
            ProviderKind::IndieFoundries,
            "Sample Sans",
            "sample-sans",
            Some("Studio Alpha"),
            false,
            LicenseKind::Ofl,
            &["editorial"],
        ),
    ];

    let merged = merge_catalog_entries(entries, &[], &YafaState::default());
    assert_eq!(merged.len(), 1);
    let fam = &merged[0];
    assert_eq!(fam.primary_source.provider, ProviderKind::IndieFoundries);
    assert_eq!(fam.alternative_sources.len(), 2);
    assert_eq!(
        fam.alternative_sources[0].provider,
        ProviderKind::GoogleFonts
    );
    assert_eq!(
        fam.alternative_sources[1].provider,
        ProviderKind::FontSquirrel
    );
    assert!(fam.is_variable);
    assert!(fam.tags.contains("modern"));
    assert!(fam.tags.contains("editorial"));
    assert!(fam.tags.contains("sans-serif"));
}

#[test]
fn popularity_is_comparable_between_sources() {
    let scored = |provider, slug, score| CatalogEntry {
        popularity_score: score,
        ..entry(provider, slug, slug, None, false, LicenseKind::Ofl, &[])
    };
    let merged = merge_catalog_entries(
        vec![
            scored(ProviderKind::GoogleFonts, "g-first", Some(1_000_000.0)),
            scored(ProviderKind::GoogleFonts, "g-middle", Some(500_000.0)),
            scored(ProviderKind::GoogleFonts, "g-last", Some(333_333.0)),
            scored(ProviderKind::Fontshare, "f-first", Some(900.0)),
            scored(ProviderKind::Fontshare, "f-last", Some(3.0)),
            scored(ProviderKind::Fontshare, "f-unknown", None),
            scored(ProviderKind::Fontshare, "f-zero", Some(0.0)),
            // In both. The higher place counts.
            scored(ProviderKind::Fontshare, "g-last", Some(40.0)),
            // The same number for every font, as in font lists from before.
            scored(ProviderKind::Fontsource, "s-one", Some(250.0)),
            scored(ProviderKind::Fontsource, "s-two", Some(250.0)),
        ],
        &[],
        &YafaState::default(),
    );
    let score = |slug: &str| {
        let family = merged.iter().find(|family| family.slug == slug);
        family.unwrap().popularity_score
    };
    assert_eq!(score("g-first"), Some(1.0));
    assert_eq!(score("g-middle"), Some(0.5));
    assert_eq!(score("g-last"), Some(0.5));
    assert_eq!(score("f-first"), Some(1.0));
    assert_eq!(score("f-last"), Some(0.0));
    for slug in ["f-unknown", "f-zero", "s-one", "s-two"] {
        assert_eq!(score(slug), None, "{slug}");
    }
}

#[test]
fn merges_across_providers_by_name_but_not_within_one_provider() {
    let font = |provider, designer| {
        entry(
            provider,
            "Aurora",
            "aurora",
            Some(designer),
            false,
            LicenseKind::Ofl,
            &["serif"],
        )
    };
    let merged = merge_catalog_entries(
        vec![
            font(ProviderKind::GoogleFonts, "Jane Designer"),
            // The same font, credited to its foundry instead of its designer.
            font(ProviderKind::FontSquirrel, "Pacific Letterpress"),
            // A second font of this name at the same provider is a different one.
            font(ProviderKind::FontSquirrel, "Someone Else"),
        ],
        &[],
        &YafaState::default(),
    );

    assert_eq!(merged.len(), 2);
    assert_eq!(merged[0].slug, "aurora");
    assert_eq!(merged[0].primary_source.provider, ProviderKind::GoogleFonts);
    assert_eq!(merged[0].alternative_sources.len(), 1);
    assert_eq!(merged[1].slug, "aurora-2");
    assert_eq!(merged[1].id, "aurora-2");
}

#[test]
fn sets_local_status_badges_and_filters_commercial_safe_by_default() {
    let entries = vec![
        entry(
            ProviderKind::GoogleFonts,
            "Active Font",
            "active-font",
            Some("A"),
            true,
            LicenseKind::Ofl,
            &["sans-serif"],
        ),
        entry(
            ProviderKind::Fontshare,
            "Library Font",
            "library-font",
            Some("B"),
            false,
            LicenseKind::ItfFree,
            &["display"],
        ),
        entry(
            ProviderKind::FontSquirrel,
            "Personal Font",
            "personal-font",
            Some("C"),
            false,
            LicenseKind::PersonalOnly,
            &["display"],
        ),
    ];

    let local_families = vec![
        FamilySummary {
            slug: "active-font".to_string(),
            name: "Active Font".to_string(),
            designer: None,
            foundry: None,
            source: None,
            source_url: None,
            license: LicenseKind::Ofl,
            license_text_file: None,
            is_variable: true,
            style_count: 1,
            tags: BTreeSet::new(),
            axes: Vec::new(),
            updated_at: 0,
            scripts: Default::default(),
            notes: None,
        },
        FamilySummary {
            slug: "library-font".to_string(),
            name: "Library Font".to_string(),
            designer: None,
            foundry: None,
            source: None,
            source_url: None,
            license: LicenseKind::ItfFree,
            license_text_file: None,
            is_variable: false,
            style_count: 1,
            tags: BTreeSet::new(),
            axes: Vec::new(),
            updated_at: 0,
            scripts: Default::default(),
            notes: None,
        },
    ];

    let mut state = YafaState::default();
    state.set_family_active("active-font", true);

    let merged = merge_catalog_entries(entries, &local_families, &state);
    assert_eq!(
        merged
            .iter()
            .find(|f| f.slug == "active-font")
            .unwrap()
            .local_status,
        LocalStatus::Active
    );
    assert_eq!(
        merged
            .iter()
            .find(|f| f.slug == "library-font")
            .unwrap()
            .local_status,
        LocalStatus::InLibrary
    );
    assert_eq!(
        merged
            .iter()
            .find(|f| f.slug == "personal-font")
            .unwrap()
            .local_status,
        LocalStatus::NotInstalled
    );

    // Default filter excludes PersonalOnly.
    let safe_only = filter_catalog(&merged, &CatalogFilter::default());
    assert_eq!(safe_only.len(), 2);

    // Opting in shows all 3.
    let include_personal = filter_catalog(
        &merged,
        &CatalogFilter {
            commercial_safe_only: false,
            ..Default::default()
        },
    );
    assert_eq!(include_personal.len(), 3);
}

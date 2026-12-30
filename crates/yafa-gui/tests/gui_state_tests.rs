use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use yafa_core::{
    ActiveMode, ActiveSelection, AxisInfo, FamilySummary, FontFormat, FontStyle, FormatPreference,
    GridLayout, IndexedFontFile, LicenseKind, StartView, WindowGeometry, YafaPaths,
};
use yafa_gui::{
    AppEffect, AppState, CanvasTheme, CardSpecimen, CatalogSyncResult, CopyKind, InstallEnd,
    InstallFilter, InstallOutcome, InstallStatus, Message, NavView, OverviewMode, PreviewFont,
    ProviderFailure, SamplePreset, Screen, SettingsPage, SortOrder, SpecimenBitmap, SyncScope,
    SystemOriginFilter, apply_message,
};
use yafa_os::{Removal, SystemFontEntry, SystemFontOrigin};
use yafa_sources::{
    CatalogStyle, DownloadProgress, FontSourceOffer, LocalStatus, MergedCatalogFamily, ProviderKind,
};

fn sample_workspace() -> AppState {
    let paths = YafaPaths::from_roots(PathBuf::from("/tmp/YafaFonts"), PathBuf::from("/tmp/cache"));
    let mut state = AppState::workspace(paths);

    state.local_families = vec![
        FamilySummary {
            slug: "inter".into(),
            name: "Inter".into(),
            designer: Some("Rasmus Andersson".into()),
            foundry: Some("Rsms".into()),
            source: Some("google_fonts".into()),
            source_font: None,
            source_url: Some("https://fonts.google.com/specimen/Inter".into()),
            license: LicenseKind::Ofl,
            license_text_file: None,
            is_variable: true,
            style_count: 2,
            tags: BTreeSet::from(["sans-serif".into(), "modern".into(), "variable".into()]),
            axes: vec![AxisInfo {
                tag: "wght".into(),
                name: Some("Weight".into()),
                min_value: 100.0,
                default_value: 400.0,
                max_value: 900.0,
            }],
            updated_at: 200,
            scripts: Default::default(),
            notes: None,
        },
        FamilySummary {
            slug: "demo-only".into(),
            name: "Demo Only".into(),
            designer: Some("Indie".into()),
            foundry: Some("Indie Press".into()),
            source: Some("local".into()),
            source_font: None,
            source_url: None,
            license: LicenseKind::PersonalOnly,
            license_text_file: None,
            is_variable: false,
            style_count: 1,
            tags: BTreeSet::from(["display".into()]),
            axes: Vec::new(),
            updated_at: 100,
            scripts: Default::default(),
            notes: None,
        },
    ];
    state.local_preview_files.insert(
        "inter".into(),
        PathBuf::from("/tmp/YafaFonts/library/inter/Inter-VF.ttf"),
    );
    state.local_files_by_family.insert(
        "inter".into(),
        vec![
            IndexedFontFile {
                rel_path: "inter/Inter-Regular.ttf".into(),
                family_slug: "inter".into(),
                filename: "Inter-Regular.ttf".into(),
                size: 100,
                mtime_secs: 0,
                mtime_nanos: 0,
                sha256: "a".into(),
                format: FontFormat::Ttf,
                subfamily: "Regular".into(),
                full_name: Some("Inter Regular".into()),
                postscript_name: None,
                weight: 400,
                width: 100.0,
                style: FontStyle::Normal,
                is_variable: true,
                axes: Vec::new(),
                scripts: Default::default(),
            },
            IndexedFontFile {
                rel_path: "inter/Inter-Bold.ttf".into(),
                family_slug: "inter".into(),
                filename: "Inter-Bold.ttf".into(),
                size: 100,
                mtime_secs: 0,
                mtime_nanos: 0,
                sha256: "b".into(),
                format: FontFormat::Ttf,
                subfamily: "Bold".into(),
                full_name: Some("Inter Bold".into()),
                postscript_name: None,
                weight: 700,
                width: 100.0,
                style: FontStyle::Normal,
                is_variable: false,
                axes: Vec::new(),
                scripts: Default::default(),
            },
        ],
    );

    state.online_families = vec![
        MergedCatalogFamily {
            id: "clash-display".into(),
            slug: "clash-display".into(),
            name: "Clash Display".into(),
            designer: Some("Indian Type Foundry".into()),
            foundry: Some("Indian Type Foundry".into()),
            license: LicenseKind::ItfFree,
            is_variable: true,
            axes: Vec::new(),
            tags: BTreeSet::from(["display".into(), "friendly".into(), "variable".into()]),
            tag_weights: BTreeMap::new(),
            primary_source: FontSourceOffer {
                provider: ProviderKind::Fontshare,
                provider_font_id: "clash-display".into(),
                license: LicenseKind::ItfFree,
                license_url: None,
                homepage_url: Some("https://www.fontshare.com/fonts/clash-display".into()),
                is_variable: true,
                download_url: Some(
                    "https://api.fontshare.com/v2/fonts/download/clash-display".into(),
                ),
                version: None,
                preview_font_url: Some("https://cdn.fontshare.com/wf/clash-display.ttf".into()),
                styles: Vec::new(),
                missing_charsets: Vec::new(),
            },
            alternative_sources: Vec::new(),
            local_status: LocalStatus::NotInstalled,
            popularity_score: Some(9000.0),
            date_added: Some("2021-04-01".into()),
            scripts: Default::default(),
        },
        MergedCatalogFamily {
            id: "bona-nova".into(),
            slug: "bona-nova".into(),
            name: "Bona Nova".into(),
            designer: Some("Andrzej Heidrich".into()),
            foundry: Some("Capitalics".into()),
            license: LicenseKind::Ofl,
            is_variable: false,
            axes: Vec::new(),
            tags: BTreeSet::from(["serif".into(), "editorial".into()]),
            tag_weights: BTreeMap::new(),
            primary_source: FontSourceOffer {
                provider: ProviderKind::GoogleFonts,
                provider_font_id: "bona-nova".into(),
                license: LicenseKind::Ofl,
                license_url: None,
                homepage_url: Some("https://fonts.google.com/specimen/Bona+Nova".into()),
                is_variable: false,
                download_url: Some(
                    "https://fonts.google.com/download/list?family=Bona+Nova".into(),
                ),
                version: None,
                preview_font_url: None,
                styles: Vec::new(),
                missing_charsets: Vec::new(),
            },
            alternative_sources: Vec::new(),
            local_status: LocalStatus::NotInstalled,
            popularity_score: Some(1500.0),
            date_added: Some("2023-09-15".into()),
            scripts: Default::default(),
        },
        MergedCatalogFamily {
            id: "nova-sans".into(),
            slug: "nova-sans".into(),
            name: "Nova Sans".into(),
            designer: Some("Test".into()),
            foundry: Some("Test".into()),
            license: LicenseKind::CommercialFree,
            is_variable: false,
            axes: Vec::new(),
            tags: BTreeSet::from(["sans-serif".into()]),
            tag_weights: BTreeMap::new(),
            primary_source: FontSourceOffer {
                provider: ProviderKind::FontSquirrel,
                provider_font_id: "nova-sans".into(),
                license: LicenseKind::CommercialFree,
                license_url: None,
                homepage_url: Some("https://www.fontsquirrel.com/fonts/nova-sans".into()),
                is_variable: false,
                download_url: Some("https://www.fontsquirrel.com/fonts/download/nova-sans".into()),
                version: None,
                preview_font_url: None,
                styles: Vec::new(),
                missing_charsets: Vec::new(),
            },
            alternative_sources: Vec::new(),
            local_status: LocalStatus::NotInstalled,
            popularity_score: Some(100.0),
            date_added: Some("2015-01-01".into()),
            scripts: Default::default(),
        },
    ];

    state.rebuild_filtered_cards();
    state
}

#[test]
fn onboarding_transitions_to_workspace_and_bootstraps() {
    let mut state = AppState::onboarding("".into());
    apply_message(&mut state, Message::ConfirmOnboarding);
    assert!(matches!(
        state.screen,
        Screen::Onboarding { error: Some(_), .. }
    ));

    apply_message(
        &mut state,
        Message::OnboardingPathChanged("C:\\Fonts\\YafaFonts".into()),
    );
    let effects = apply_message(&mut state, Message::ConfirmOnboarding);
    assert_eq!(state.screen, Screen::Workspace);
    assert!(effects.contains(&AppEffect::BootstrapLibrary(PathBuf::from(
        "C:\\Fonts\\YafaFonts"
    ))));
    assert!(effects.contains(&AppEffect::FocusSearchInput));
}

#[test]
fn every_sort_order_can_be_reversed_and_unknown_values_come_last() {
    let mut state = sample_workspace();
    let template = state.online_families[0].clone();
    let fonts = [
        ("a-unknown", None),
        ("b-rare", Some(0.0)),
        ("c-loved", Some(1.0)),
        ("d-unknown", None),
        ("e-rare", Some(0.0)),
    ];
    state.online_families = fonts
        .map(|(slug, popularity_score)| MergedCatalogFamily {
            id: slug.into(),
            slug: slug.into(),
            name: slug.into(),
            popularity_score,
            ..template.clone()
        })
        .into();
    apply_message(&mut state, Message::SelectView(NavView::BrowseOnline));
    let order = |state: &AppState| {
        let cards = state.filtered_cards().iter();
        cards.map(|c| c.slug.clone()).collect::<Vec<_>>()
    };
    apply_message(&mut state, Message::SetSortOrder(SortOrder::Alphabetical));
    apply_message(&mut state, Message::SetSortOrder(SortOrder::Popular));
    assert_eq!(
        order(&state),
        ["c-loved", "b-rare", "e-rare", "a-unknown", "d-unknown"]
    );
    apply_message(&mut state, Message::SetSortOrder(SortOrder::Popular));
    assert_eq!(
        order(&state),
        ["b-rare", "e-rare", "c-loved", "a-unknown", "d-unknown"]
    );

    // The same order again turns it around, and once more turns it back.
    for &first in SortOrder::ALL {
        apply_message(&mut state, Message::SetSortOrder(first));
        assert_eq!(state.sort_order, first);
        apply_message(&mut state, Message::SetSortOrder(first));
        let second = state.sort_order;
        assert_eq!(second == first, first == SortOrder::Random, "{first:?}");
        assert_eq!(first.icon().is_some(), second.icon().is_some());
        apply_message(&mut state, Message::SetSortOrder(second));
        assert_eq!(state.sort_order, first);
    }

    // Installed fonts are as popular as they are online.
    let installed = state.local_families[0].slug.clone();
    state.online_families[1].slug = installed.clone();
    state.sort_order = SortOrder::LeastPopular;
    apply_message(&mut state, Message::SelectView(NavView::MyLibrary));
    let cards = state.filtered_cards();
    let card = cards.iter().find(|card| card.slug == installed).unwrap();
    assert_eq!(card.popularity_score, Some(0.0));
}

#[test]
fn fuzzy_tag_search_sort_orders_and_provider_toggles() {
    let mut state = sample_workspace();
    apply_message(&mut state, Message::SelectView(NavView::BrowseOnline));

    // Popular sort puts Clash Display (9000) first.
    assert_eq!(state.filtered_cards()[0].slug, "clash-display");

    // A second click turns it around, like A–Z.
    apply_message(&mut state, Message::SetSortOrder(SortOrder::Popular));
    let order: Vec<_> = state.filtered_cards().iter().map(|c| &*c.slug).collect();
    assert_eq!(order[0], "nova-sans");
    assert_eq!(order.last(), Some(&"clash-display"));
    apply_message(&mut state, Message::SetSortOrder(SortOrder::Popular));
    assert_eq!(state.filtered_cards()[0].slug, "clash-display");

    // Recent sort puts Bona Nova (2023) first.
    apply_message(&mut state, Message::SetSortOrder(SortOrder::Recent));
    assert_eq!(state.filtered_cards()[0].slug, "bona-nova");

    // Oldest sort puts Nova Sans (2015) first.
    apply_message(&mut state, Message::SetSortOrder(SortOrder::Oldest));
    assert_eq!(state.filtered_cards()[0].slug, "nova-sans");

    // Alphabetical sort puts Bona Nova first.
    apply_message(&mut state, Message::SetSortOrder(SortOrder::Alphabetical));
    assert_eq!(state.filtered_cards()[0].slug, "bona-nova");

    // Multi-token name + tag search ("nova serif" and typo "nova seirf").
    apply_message(&mut state, Message::SearchChanged("nova serif".into()));
    assert_eq!(state.filtered_cards().len(), 1);
    assert_eq!(state.filtered_cards()[0].slug, "bona-nova");

    apply_message(&mut state, Message::SearchChanged("nova seirf".into()));
    assert_eq!(state.filtered_cards().len(), 1);
    assert_eq!(state.filtered_cards()[0].slug, "bona-nova");

    // Exact search mode disables fuzzy typo matching.
    apply_message(&mut state, Message::ToggleSearchExact);
    assert!(state.search_exact);
    assert!(state.filtered_cards().is_empty());

    // Exact mode still matches exact multi-token name + tag queries.
    apply_message(&mut state, Message::SearchChanged("nova serif".into()));
    assert_eq!(state.filtered_cards().len(), 1);
    assert_eq!(state.filtered_cards()[0].slug, "bona-nova");
    apply_message(&mut state, Message::ToggleSearchExact);
    assert!(!state.search_exact);

    // Quoted phrases force exact substring matching even in fuzzy mode.
    apply_message(&mut state, Message::SearchChanged("\"bona nova\"".into()));
    assert_eq!(state.filtered_cards().len(), 1);
    assert_eq!(state.filtered_cards()[0].slug, "bona-nova");

    apply_message(&mut state, Message::SearchChanged("\"bona noav\"".into()));
    assert!(state.filtered_cards().is_empty());
    apply_message(&mut state, Message::SearchChanged("".into()));

    // Disabling Fontshare hides Clash Display and persists preference.
    let eff = apply_message(&mut state, Message::ToggleProvider("fontshare".into()));
    assert!(eff.contains(&AppEffect::SaveStateOnly));
    assert!(
        state
            .filtered_cards()
            .iter()
            .all(|c| c.slug != "clash-display")
    );
}

#[test]
fn stale_while_revalidate_resize_and_dynamic_grid_virtualization() {
    let mut state = sample_workspace();
    let initial = apply_message(&mut state, Message::SelectView(NavView::MyLibrary));
    assert!(
        initial
            .iter()
            .any(|e| matches!(e, AppEffect::RenderCardSpecimen { slug, .. } if slug == "inter"))
    );

    // Seed rendered specimen for epoch 1.
    let card_id = "local:inter".to_string();
    let epoch1 = state.render_epoch;
    apply_message(
        &mut state,
        Message::SpecimenRendered {
            card_id: card_id.clone(),
            epoch: epoch1,
            bitmap: SpecimenBitmap {
                width: 40,
                height: 20,
                rgba: vec![255; 40 * 20 * 4].into(),
                scale: 1.0,
            },
        },
    );
    assert!(state.specimens.contains_key(&card_id));

    // Resize bumps epoch and reschedules render WITHOUT clearing cached specimen (no flash!).
    let small_h = state.card_height();
    let size_eff = apply_message(&mut state, Message::FontSizeChanged(120.0));
    assert!(state.render_epoch > epoch1);
    assert!(state.specimens.contains_key(&card_id));
    assert!(state.card_height() > small_h);
    assert!(size_eff.iter().any(|e| matches!(
        e,
        AppEffect::RenderCardSpecimen { font_size_px, .. } if (*font_size_px - 120.0).abs() < 0.01
    )));

    // Preset text modes and canvas theme toggle.
    apply_message(
        &mut state,
        Message::SelectSamplePreset(SamplePreset::Pangram),
    );
    assert_eq!(state.sample_preset, SamplePreset::Pangram);
    assert_eq!(state.canvas_theme, CanvasTheme::Dark);
    apply_message(&mut state, Message::ToggleCanvasTheme);
    assert_eq!(state.canvas_theme, CanvasTheme::Light);

    // 1–3 column layout and virtualized row clamping.
    apply_message(&mut state, Message::SetLayout(GridLayout::ThreeColumns));
    assert_eq!(state.layout(), GridLayout::ThreeColumns);
    assert_eq!(state.visible_row_range(0), 0..0);
    assert_eq!(state.visible_row_range(5), 0..2);

    // Dynamic card height scales down nicely at 14px so more cards fit on screen.
    apply_message(&mut state, Message::FontSizeChanged(14.0));
    assert!(state.card_height() < 130.0);

    // Compact list mode switches to 1-column dense rows with smaller height & capped render size.
    apply_message(&mut state, Message::FontSizeChanged(52.0));
    let grid_h = state.card_height();
    let compact_eff = apply_message(&mut state, Message::SetLayout(GridLayout::List));
    assert!(state.layout().is_list());
    assert_eq!(state.effective_columns(), 1);
    assert!(state.card_height() < grid_h * 0.5);
    assert!(compact_eff.contains(&AppEffect::ScrollToTop));

    // Selecting a column count exits compact list mode cleanly.
    apply_message(&mut state, Message::SetLayout(GridLayout::TwoColumns));
    assert!(!state.layout().is_list());
    assert_eq!(state.effective_columns(), 2);
}

#[test]
fn drawer_shows_foundry_source_link_axes_and_per_weight_toggles() {
    let mut state = sample_workspace();
    let open_eff = apply_message(&mut state, Message::OpenDrawer("inter".into()));
    let drawer = state.drawer.as_ref().expect("drawer open");
    assert_eq!(drawer.foundry.as_deref(), Some("Rsms"));
    assert_eq!(drawer.source_name, "Google Fonts");
    assert_eq!(
        drawer.source_url.as_deref(),
        Some("https://fonts.google.com/specimen/Inter")
    );
    assert!(
        open_eff
            .iter()
            .any(|e| matches!(e, AppEffect::RenderDrawerSpecimen { slug, .. } if slug == "inter"))
    );

    let url_eff = apply_message(
        &mut state,
        Message::OpenExternalUrl("https://fonts.google.com/specimen/Inter".into()),
    );
    assert!(url_eff.contains(&AppEffect::OpenExternalUrl(
        "https://fonts.google.com/specimen/Inter".into()
    )));

    // Variable axis slider emits drawer re-render with updated coordinate.
    let axis_eff = apply_message(
        &mut state,
        Message::AxisChanged {
            tag: "wght".into(),
            value: 800.0,
        },
    );
    assert!(axis_eff.iter().any(|e| matches!(
        e,
        AppEffect::RenderDrawerSpecimen { variations, .. }
            if variations == &vec![("wght".to_string(), 800.0)]
    )));

    // Reset restores axis default (400.0).
    let reset_eff = apply_message(&mut state, Message::ResetAxes);
    assert!(reset_eff.iter().any(|e| matches!(
        e,
        AppEffect::RenderDrawerSpecimen { variations, .. }
            if variations == &vec![("wght".to_string(), 400.0)]
    )));

    // Activate whole family, then toggle one weight off -> expands to explicit file set.
    apply_message(&mut state, Message::ToggleFamilyActive("inter".into()));
    assert_eq!(
        state.yafa_state.active.get("inter"),
        Some(&ActiveSelection::Mode(ActiveMode::All))
    );

    let toggle_eff = apply_message(
        &mut state,
        Message::ToggleFileActive {
            slug: "inter".into(),
            filename: "Inter-Bold.ttf".into(),
        },
    );
    assert!(toggle_eff.contains(&AppEffect::SaveAndSyncActive));
    assert_eq!(
        state.yafa_state.active.get("inter"),
        Some(&ActiveSelection::files(["Inter-Regular.ttf".to_string()]))
    );

    apply_message(
        &mut state,
        Message::CustomTagInputChanged("UI Clean".into()),
    );
    let tag_eff = apply_message(&mut state, Message::AddCustomTag);
    assert!(tag_eff.contains(&AppEffect::SaveStateOnly));
    assert!(state.yafa_state.custom_tags["inter"].contains("ui-clean"));

    // Floating settings modal opens on top without closing the font drawer.
    apply_message(&mut state, Message::ToggleSettings);
    assert!(state.show_settings);
    assert!(state.drawer.is_some());
    apply_message(&mut state, Message::ToggleSettings);
    assert!(!state.show_settings);
    assert!(state.drawer.is_some());

    apply_message(&mut state, Message::CloseDrawer);
    assert!(state.drawer.is_none());
}

#[test]
fn inline_card_live_preview_and_floating_overview_modal_behaviors() {
    use yafa_render::{CharsetGroup, FontInspection, OpenTypeFeatureInfo};

    let mut state = sample_workspace();

    // Local library view: activate inline preview on Inter card.
    let eff = apply_message(
        &mut state,
        Message::ActivateCardPreview("local:inter".into()),
    );
    assert!(eff.contains(&AppEffect::FocusCardPreviewInput));
    assert!(
        eff.iter()
            .any(|e| matches!(e, AppEffect::RenderCardPreviewSpecimen { card_id, .. } if card_id == "local:inter"))
    );

    // Edit per-card text and variable weight without mutating global sample_text.
    let txt_eff = apply_message(
        &mut state,
        Message::CardPreviewTextChanged("My own text".into()),
    );
    assert!(state.sample_text.is_empty());
    assert!(txt_eff.iter().any(
        |e| matches!(e, AppEffect::RenderCardPreviewSpecimen { text, .. } if text == "My own text")
    ));

    let wt_eff = apply_message(&mut state, Message::CardPreviewWeightChanged(750.0));
    assert!(wt_eff.iter().any(|e| matches!(
        e,
        AppEffect::RenderCardPreviewSpecimen { variations, .. }
            if variations == &vec![("wght".to_string(), 750.0)]
    )));

    // Apply to All pushes per-card text globally and re-renders cards.
    let apply_eff = apply_message(&mut state, Message::CardPreviewApplyToAll);
    assert_eq!(state.sample_text, "My own text");
    assert_eq!(state.sample_preset, SamplePreset::Custom);
    assert!(apply_eff.contains(&AppEffect::SaveStateOnly));

    // Reset restores card default text & weight.
    apply_message(&mut state, Message::CardPreviewReset);
    let preview = state.active_preview.as_ref().unwrap();
    assert_eq!(preview.text, "Inter");

    // Opening floating modal on an uninstalled online font sets `is_installed == false`
    // (so Reveal in Folder is hidden), while local font sets `is_installed == true`.
    apply_message(&mut state, Message::SelectView(NavView::BrowseOnline));
    let online_open = apply_message(&mut state, Message::OpenDrawer("clash-display".into()));
    let modal = state.drawer.as_ref().expect("online overview modal open");
    assert!(!modal.is_installed);
    assert!(
        online_open
            .iter()
            .any(|e| matches!(e, AppEffect::InspectFont { slug, .. } if slug == "clash-display"))
    );

    // Simulated font inspection populates OpenType features and charset groups.
    let insp_eff = apply_message(
        &mut state,
        Message::FontInspected {
            font: PreviewFont::Online("https://cdn.fontshare.com/wf/clash-display.ttf".into()),
            inspection: FontInspection {
                glyph_count: 410,
                axes: Vec::new(),
                named_instances: Vec::new(),
                features: vec![OpenTypeFeatureInfo {
                    tag: "smcp".into(),
                    label: "Small Caps".into(),
                    default_enabled: false,
                }],
                charset_groups: vec![CharsetGroup {
                    label: "Uppercase".into(),
                    sample: "ABC".into(),
                }],
            },
        },
    );
    assert!(insp_eff.iter().any(
        |e| matches!(e, AppEffect::RenderGlyphTiles { characters, .. } if characters == &['A', 'B', 'C'])
    ));

    // Toggling OpenType feature re-renders specimen with `("smcp", true)`.
    let feat_eff = apply_message(&mut state, Message::ToggleOpenTypeFeature("smcp".into()));
    assert!(feat_eff.iter().any(|e| matches!(
        e,
        AppEffect::RenderDrawerSpecimen { features, .. }
            if features == &vec![("smcp".to_string(), true)]
    )));

    // Escape closes Settings first, then Font Overview modal, then Inline Card Preview.
    apply_message(&mut state, Message::ToggleSettings);
    assert!(state.show_settings);
    apply_message(&mut state, Message::EscapePressed);
    assert!(!state.show_settings);
    assert!(state.drawer.is_some());
    apply_message(&mut state, Message::EscapePressed);
    assert!(state.drawer.is_none());

    // Only tags that occur in the current view are offered.
    let offered = &state.filter_options.classifications;
    assert!(offered.iter().all(|(_, count)| *count > 0));
    assert!(offered.iter().any(|(t, _)| t == "serif"));
}

#[test]
fn activate_on_install_setting_and_race_free_install_flow() {
    let mut state = sample_workspace();
    assert!(state.yafa_state.preferences.activate_on_install);

    apply_message(&mut state, Message::SelectView(NavView::BrowseOnline));

    // With activate_on_install enabled (default), InstallOffer carries activate_on_install = true.
    let eff = apply_message(
        &mut state,
        Message::InstallOnlineFamily("clash-display".into()),
    );
    assert!(eff.iter().any(|e| matches!(
        e,
        AppEffect::InstallOffer {
            slug,
            activate_on_install: true,
            ..
        } if slug == "clash-display"
    )));

    // The install itself saves, activates and delivers the library; nothing is left to do.
    let fin = apply_message(
        &mut state,
        Message::InstallFinished {
            slug: "clash-display".into(),
            end: InstallEnd::Done(InstallOutcome {
                installed_files: 2,
                families: BTreeSet::from(["clash-display".into()]),
                activated: true,
                ..Default::default()
            }),
        },
    );
    assert!(fin.is_empty(), "{fin:?}");
    assert_eq!(
        state.status_banner.as_deref(),
        Some("Installed and activated Clash Display (2 files).")
    );

    // Toggling setting off persists preference and skips auto-activation on next install.
    let tog = apply_message(&mut state, Message::ToggleActivateOnInstall);
    assert!(!state.yafa_state.preferences.activate_on_install);
    assert!(tog.contains(&AppEffect::SaveStateOnly));

    let eff2 = apply_message(&mut state, Message::InstallOnlineFamily("bona-nova".into()));
    assert!(eff2.iter().any(|e| matches!(
        e,
        AppEffect::InstallOffer {
            slug,
            activate_on_install: false,
            ..
        } if slug == "bona-nova"
    )));
    apply_message(
        &mut state,
        Message::InstallFinished {
            slug: "bona-nova".into(),
            end: InstallEnd::Done(InstallOutcome {
                installed_files: 1,
                families: BTreeSet::from(["bona-nova".into()]),
                ..Default::default()
            }),
        },
    );
    // Format preference toggle persists cleanly.
    let pref_eff = apply_message(
        &mut state,
        Message::SetFormatPreference(FormatPreference::StaticPreferred),
    );
    assert_eq!(
        state.yafa_state.preferences.format_preference,
        FormatPreference::StaticPreferred
    );
    assert!(pref_eff.contains(&AppEffect::SaveStateOnly));
}

#[test]
fn system_fonts_origin_filter_and_cross_source_favorites_and_collections() {
    let mut state = sample_workspace();
    state.system_fonts = vec![
        SystemFontEntry {
            family_name: "Segoe UI".into(),
            subfamily_name: "Regular".into(),
            designer: Some("Microsoft".into()),
            foundry: Some("Microsoft Corporation".into()),
            path: PathBuf::from(r"C:\Windows\Fonts\segoeui.ttf"),
            face_index: 0,
            format: FontFormat::Ttf,
            is_variable: false,
            axes: Vec::new(),
            weight: 400,
            style: FontStyle::Normal,
            origin: SystemFontOrigin::OsBundled,
            removal: Removal::Never,
            scripts: Default::default(),
        },
        SystemFontEntry {
            family_name: "Segoe UI".into(),
            subfamily_name: "Bold".into(),
            designer: Some("Microsoft".into()),
            foundry: Some("Microsoft Corporation".into()),
            path: PathBuf::from(r"C:\Windows\Fonts\segoeuib.ttf"),
            face_index: 0,
            format: FontFormat::Ttf,
            is_variable: false,
            axes: Vec::new(),
            weight: 700,
            style: FontStyle::Normal,
            origin: SystemFontOrigin::OsBundled,
            removal: Removal::Never,
            scripts: Default::default(),
        },
        SystemFontEntry {
            family_name: "Geoform".into(),
            subfamily_name: "Regular".into(),
            designer: Some("User Studio".into()),
            foundry: Some("User Studio".into()),
            path: PathBuf::from(r"C:\Users\Test\AppData\Local\Microsoft\Windows\Fonts\Geoform.otf"),
            face_index: 0,
            format: FontFormat::Otf,
            is_variable: false,
            axes: Vec::new(),
            weight: 400,
            style: FontStyle::Normal,
            origin: SystemFontOrigin::UserInstalled,
            removal: Removal::Never,
            scripts: Default::default(),
        },
    ];
    state.rebuild_filtered_cards();

    assert_eq!(state.system_family_counts(), (2, 1, 1));

    apply_message(&mut state, Message::SelectView(NavView::System));
    assert_eq!(state.filtered_cards().len(), 2);

    apply_message(
        &mut state,
        Message::SetSystemOriginFilter(SystemOriginFilter::UserInstalled),
    );
    assert_eq!(state.filtered_cards().len(), 1);
    assert_eq!(state.filtered_cards()[0].slug, "geoform");
    assert_eq!(
        state.filtered_cards()[0].system_origin,
        Some(SystemFontOrigin::UserInstalled)
    );

    apply_message(
        &mut state,
        Message::SetSystemOriginFilter(SystemOriginFilter::OsBundled),
    );
    assert_eq!(state.filtered_cards().len(), 1);
    assert_eq!(state.filtered_cards()[0].slug, "segoe-ui");

    // Opening a system font overview modal exposes all styles of that system family.
    apply_message(&mut state, Message::OpenDrawer("system:segoe-ui".into()));
    let drawer = state.drawer.as_ref().expect("system drawer open");
    assert_eq!(drawer.styles.len(), 2);
    assert_eq!(drawer.system_origin, Some(SystemFontOrigin::OsBundled));
    apply_message(&mut state, Message::CloseDrawer);

    // Favorites span Local + Online + System regardless of the previous active view.
    apply_message(&mut state, Message::ToggleFavorite("clash-display".into()));
    apply_message(&mut state, Message::ToggleFavorite("geoform".into()));
    apply_message(&mut state, Message::SelectView(NavView::MyLibrary));
    apply_message(&mut state, Message::ToggleFavoritesOnly);
    let fav_slugs: Vec<&str> = state
        .filtered_cards()
        .iter()
        .map(|c| c.slug.as_str())
        .collect();
    assert!(fav_slugs.contains(&"clash-display"));
    assert!(fav_slugs.contains(&"geoform"));

    // Creating a collection does NOT blank the current screen; deleting cleans up selection.
    apply_message(&mut state, Message::SelectView(NavView::BrowseOnline));
    apply_message(
        &mut state,
        Message::NewCollectionInputChanged("Brand".into()),
    );
    apply_message(&mut state, Message::CreateCollection);
    assert!(state.selected_collection.is_none());
    assert!(state.yafa_state.collections.contains_key("Brand"));
    assert!(!state.filtered_cards().is_empty());

    apply_message(
        &mut state,
        Message::ToggleCollectionMembership {
            collection: "Brand".into(),
            slug: "clash-display".into(),
        },
    );
    apply_message(&mut state, Message::SelectView(NavView::MyLibrary));
    apply_message(&mut state, Message::SelectCollection(Some("Brand".into())));
    assert_eq!(state.filtered_cards().len(), 1);
    assert_eq!(state.filtered_cards()[0].slug, "clash-display");

    apply_message(&mut state, Message::AskDeleteCollection("Brand".into()));
    assert!(state.yafa_state.collections.contains_key("Brand"));
    apply_message(&mut state, Message::AcceptConfirm);
    assert!(state.selected_collection.is_none());
    assert!(!state.yafa_state.collections.contains_key("Brand"));

    // Alphabetical sort toggles to ReverseAlphabetical on second click.
    apply_message(&mut state, Message::SelectView(NavView::BrowseOnline));
    apply_message(&mut state, Message::SetSortOrder(SortOrder::Alphabetical));
    assert_eq!(state.sort_order, SortOrder::Alphabetical);
    apply_message(&mut state, Message::SetSortOrder(SortOrder::Alphabetical));
    assert_eq!(state.sort_order, SortOrder::ReverseAlphabetical);

    // Refresh only asks the online sources where their fonts are shown.
    let local = [AppEffect::ReloadLibrary, AppEffect::ScanSystemFonts];
    let mut library = state.clone();
    apply_message(&mut library, Message::SelectView(NavView::MyLibrary));
    let effects = apply_message(&mut library, Message::RefreshCatalogPressed);
    assert_eq!(effects, local);
    let effects = apply_message(&mut state, Message::RefreshCatalogPressed);
    assert_eq!(effects[..2], local);
    assert_eq!(effects[2..], [AppEffect::SyncCatalog(SyncScope::All)]);
}

fn browse_online() -> AppState {
    let mut state = sample_workspace();
    apply_message(&mut state, Message::SelectView(NavView::BrowseOnline));
    state
}

fn status(state: &AppState, slug: &str) -> Option<InstallStatus> {
    state.install_job(slug).map(|job| job.status.clone())
}

#[test]
fn a_package_is_downloaded_for_a_preview_only_when_asked() {
    let mut state = sample_workspace();
    let mut families = state.online_families.iter_mut();
    let family = families.find(|f| f.slug == "clash-display").unwrap();
    let url = "https://example.com/clash-display".to_string();
    for offer in family.offers_mut() {
        offer.preview_font_url = None;
        offer.styles.iter_mut().for_each(|s| s.download_url = None);
        offer.download_url = Some(url.clone());
    }
    let loads = |effects: &[AppEffect]| {
        let load = |effect: &&AppEffect| matches!(effect, AppEffect::LoadPackage(_));
        effects.iter().filter(load).count()
    };
    let refreshed = apply_message(&mut state, Message::SelectView(NavView::BrowseOnline));
    assert_eq!(loads(&refreshed), 0);
    let opened = Message::OpenDrawer("online:clash-display".into());
    assert_eq!(loads(&apply_message(&mut state, opened)), 0);
    assert!(state.drawer.as_ref().unwrap().font().is_none());

    let show = || Message::ShowPackage(url.clone());
    let loaded = |result| Message::PackageLoaded {
        url: url.clone(),
        result,
    };
    assert_eq!(loads(&apply_message(&mut state, show())), 1);
    assert_eq!(loads(&apply_message(&mut state, show())), 0);
    apply_message(&mut state, loaded(Err("no connection".into())));
    assert!(
        state
            .toast
            .as_ref()
            .unwrap()
            .message
            .contains("no connection")
    );
    assert_eq!(loads(&apply_message(&mut state, show())), 1);

    let effects = apply_message(&mut state, loaded(Ok(())));
    let shown = Some(PreviewFont::Online(url.clone()));
    assert_eq!(state.drawer.as_ref().unwrap().font(), shown);
    let mut cards = state.filtered_cards().iter();
    let card = cards.find(|card| card.slug == "clash-display").unwrap();
    assert_eq!((card.font(), card.package_url()), (shown, None));
    let renders = |effect: &AppEffect| matches!(effect, AppEffect::RenderCardSpecimen { slug, .. } if slug == "clash-display");
    assert!(effects.iter().any(renders));
}

#[test]
fn an_install_shows_progress_and_can_be_cancelled_and_retried() {
    let mut state = browse_online();
    let slug = "clash-display".to_string();
    let starts = |effects: &[AppEffect]| {
        effects
            .iter()
            .filter(|e| matches!(e, AppEffect::InstallOffer { .. }))
            .count()
    };

    let first = apply_message(&mut state, Message::InstallOnlineFamily(slug.clone()));
    let second = apply_message(&mut state, Message::InstallOnlineFamily(slug.clone()));
    assert_eq!((starts(&first), starts(&second)), (1, 0));
    assert_eq!(status(&state, &slug), Some(InstallStatus::Waiting));

    let progress = |received| Message::InstallProgress {
        slug: slug.clone(),
        progress: DownloadProgress {
            received,
            total: Some(134_000_000),
            files_done: 0,
            files_total: 1,
        },
    };
    apply_message(&mut state, progress(67_000_000));
    let job = state.install_job(&slug).unwrap();
    assert_eq!(job.detail(), "67.0 of 134.0 MB");
    assert_eq!(job.button_label(), "50 %");

    // The download ends first; the job disappears once the task confirms it.
    let cancel = apply_message(&mut state, Message::CancelInstall(slug.clone()));
    assert_eq!(cancel, [AppEffect::CancelInstall(slug.clone())]);
    let finish = |end| Message::InstallFinished {
        slug: slug.clone(),
        end,
    };
    apply_message(&mut state, finish(InstallEnd::Cancelled));
    assert!(state.installs.is_empty());

    // Saving to the library can't be cancelled, and late progress doesn't bring it back.
    apply_message(&mut state, Message::InstallOnlineFamily(slug.clone()));
    apply_message(&mut state, Message::InstallSaving(slug.clone()));
    apply_message(&mut state, progress(1));
    assert_eq!(status(&state, &slug), Some(InstallStatus::Saving));
    assert!(apply_message(&mut state, Message::CancelInstall(slug.clone())).is_empty());

    apply_message(
        &mut state,
        finish(InstallEnd::Failed(
            "github.com did not respond in time".into(),
        )),
    );
    assert_eq!(
        state.install_job(&slug).unwrap().detail(),
        "github.com did not respond in time"
    );
    let retry = apply_message(&mut state, Message::RetryInstall(slug.clone()));
    assert_eq!(starts(&retry), 1);
    apply_message(&mut state, finish(InstallEnd::Failed("again".into())));
    apply_message(&mut state, Message::DismissInstall(slug.clone()));
    assert!(state.installs.is_empty());
}

#[test]
fn install_messages_say_what_really_happened() {
    let families = |slugs: &[&str]| slugs.iter().map(|s| s.to_string()).collect();
    let summary = |outcome: InstallOutcome| outcome.summary("Nova", "nova", |_| "Inter".into());

    assert_eq!(
        summary(InstallOutcome {
            installed_files: 2,
            families: families(&["nova"]),
            activated: true,
            ..Default::default()
        }),
        "Installed and activated Nova (2 files)."
    );
    assert_eq!(
        summary(InstallOutcome {
            families: families(&["inter"]),
            ..Default::default()
        }),
        "Nova is already in your library, as part of Inter."
    );
    assert_eq!(
        summary(InstallOutcome {
            conflicts: 1,
            ..Default::default()
        }),
        "Nova was not installed. Your library has other versions of 1 file, which were kept."
    );
}

#[test]
fn a_failed_preview_is_marked_and_only_retried_on_request() {
    let mut state = browse_online();
    let font = PreviewFont::Online("https://cdn.fontshare.com/wf/clash-display.ttf".into());
    let renders = |effects: &[AppEffect]| {
        effects.iter().any(
            |e| matches!(e, AppEffect::RenderCardSpecimen { slug, .. } if slug == "clash-display"),
        )
    };
    let epoch = state.render_epoch;
    apply_message(
        &mut state,
        Message::SpecimenRenderFailed {
            card_id: "online:clash-display".into(),
            epoch,
            font: font.clone(),
        },
    );
    assert!(state.is_preview_failed(Some(&font)));

    let scroll = Message::ViewportScrolled {
        offset_y: 0.0,
        viewport_height: 700.0,
    };
    assert!(!renders(&apply_message(&mut state, scroll.clone())));

    let open = apply_message(&mut state, Message::OpenDrawer("clash-display".into()));
    assert!(
        open.iter()
            .any(|e| matches!(e, AppEffect::RenderDrawerSpecimen { .. }))
    );
    apply_message(&mut state, Message::PreviewFailed(font));
    let back = apply_message(&mut state, Message::SelectView(NavView::BrowseOnline));
    assert!(renders(&back));

    // A render that was only overtaken by a newer one is not a failure.
    let epoch = state.render_epoch;
    apply_message(
        &mut state,
        Message::SpecimenRenderSkipped {
            card_id: "online:clash-display".into(),
            epoch,
        },
    );
    assert!(state.failed_previews.is_empty());
    assert!(renders(&apply_message(&mut state, scroll)));
}

#[test]
fn provider_failures_are_kept_until_that_provider_works_again() {
    let mut state = browse_online();
    let families = state.online_families.clone();
    let ids = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<BTreeSet<_>>();
    let synced = |attempted: &[&str], failed: &[&str]| {
        Message::CatalogSynced(Ok(CatalogSyncResult {
            families: families.clone(),
            attempted: ids(attempted),
            failures: failed
                .iter()
                .map(|id| ProviderFailure {
                    provider_id: id.to_string(),
                    reason: "it answered with error 503".into(),
                })
                .collect(),
        }))
    };

    apply_message(
        &mut state,
        synced(
            &["google_fonts", "fontshare", "nerd_fonts"],
            &["fontshare", "nerd_fonts"],
        ),
    );
    assert_eq!(state.visible_provider_failures().count(), 2);
    assert_eq!(
        state.status_banner.as_deref(),
        Some("2 online sources could not be refreshed.")
    );

    let retry = apply_message(&mut state, Message::RetryFailedProviders);
    assert_eq!(
        retry,
        [AppEffect::SyncCatalog(SyncScope::Only(ids(&[
            "fontshare",
            "nerd_fonts"
        ])))]
    );
    apply_message(
        &mut state,
        synced(&["fontshare", "nerd_fonts"], &["fontshare"]),
    );
    let left: Vec<_> = state
        .visible_provider_failures()
        .map(|f| f.provider_id.as_str())
        .collect();
    assert_eq!(left, ["fontshare"]);

    // Nothing to complain about for a source that is turned off.
    apply_message(&mut state, Message::ToggleProvider("fontshare".into()));
    assert_eq!(state.visible_provider_failures().count(), 0);

    // If everything was up to date, the current message stays.
    state.status_banner = Some("Installed Inter.".into());
    apply_message(&mut state, synced(&[], &[]));
    assert_eq!(state.status_banner.as_deref(), Some("Installed Inter."));
}

#[test]
fn only_the_variable_style_gets_sliders_and_counts_exclude_it() {
    let mut state = sample_workspace();
    let family = &mut state.online_families[0];
    let style = |name: &str, weight, is_variable| CatalogStyle {
        name: name.into(),
        weight,
        style: FontStyle::Normal,
        format: FontFormat::Ttf,
        is_variable,
        download_url: Some(format!("https://example.com/{name}.ttf")),
    };
    family.primary_source.styles = vec![
        style("Regular", 400, false),
        style("Bold", 700, false),
        style("Variable", 400, true),
    ];
    family.axes = vec![AxisInfo {
        tag: "wght".into(),
        name: None,
        min_value: 200.0,
        default_value: 400.0,
        max_value: 700.0,
    }];
    apply_message(&mut state, Message::SelectView(NavView::BrowseOnline));
    let card = &state.filtered_cards()[0];
    assert_eq!((card.slug.as_str(), card.style_count), ("clash-display", 2));

    apply_message(
        &mut state,
        Message::ActivateCardPreview("online:clash-display".into()),
    );
    let preview = state.active_preview.as_ref().unwrap();
    assert_eq!(preview.active_style_label(), "Variable");
    assert!(preview.weight_slider().is_some());
    apply_message(&mut state, Message::CardPreviewSelectStyle(0));
    let preview = state.active_preview.as_ref().unwrap();
    assert_eq!(preview.active_style_label(), "Regular");
    assert!(preview.weight_slider().is_none());
    assert!(preview.variations().is_empty());

    apply_message(&mut state, Message::OpenDrawer("clash-display".into()));
    assert_eq!(state.drawer.as_ref().unwrap().axes.len(), 1);
    apply_message(&mut state, Message::SelectModalStyle(1));
    let drawer = state.drawer.as_ref().unwrap();
    assert!(drawer.axes.is_empty() && drawer.variations().is_empty());

    // An answer for the previous style arrives late and is ignored.
    apply_message(
        &mut state,
        Message::DrawerSpecimenRendered {
            font: PreviewFont::Online("https://example.com/Variable.ttf".into()),
            bitmap: SpecimenBitmap {
                width: 1,
                height: 1,
                rgba: vec![9; 4].into(),
                scale: 1.0,
            },
        },
    );
    let shown = &state.drawer.as_ref().unwrap().specimen_bitmap;
    assert!(shown.as_ref().is_none_or(|b| b.rgba != vec![9; 4]));
}

#[test]
fn styles_of_a_mixed_family_are_told_apart_by_their_full_name() {
    let mut state = sample_workspace();
    let files = state.local_files_by_family.get_mut("inter").unwrap();
    files[1].subfamily = "Regular".into();
    files[1].full_name = Some("Inter Display Regular".into());
    files[0].is_variable = false;
    apply_message(&mut state, Message::OpenDrawer("inter".into()));
    let labels: Vec<_> = state
        .drawer
        .as_ref()
        .unwrap()
        .styles
        .iter()
        .map(|s| s.label.as_str())
        .collect();
    assert_eq!(labels, ["Inter Regular", "Inter Display Regular"]);
}

#[test]
fn search_and_tags_narrow_down_the_same_cards_as_a_full_rebuild() {
    let mut state = browse_online();
    let slugs = |state: &AppState| -> Vec<String> {
        state
            .filtered_cards()
            .iter()
            .map(|c| c.slug.clone())
            .collect()
    };
    let all = slugs(&state);
    for message in [
        Message::SearchChanged("nova".into()),
        Message::ToggleTag("serif".into()),
        Message::ToggleSearchExact,
        Message::SetSortOrder(SortOrder::Alphabetical),
        Message::ToggleTag("serif".into()),
        Message::ClearSearch,
    ] {
        apply_message(&mut state, message.clone());
        let mut rebuilt = state.clone();
        rebuilt.rebuild_filtered_cards();
        assert_eq!(slugs(&state), slugs(&rebuilt), "{message:?}");
        assert_eq!(state.filter_options, rebuilt.filter_options, "{message:?}");
        assert!(!state.filtered_cards().is_empty(), "{message:?}");
    }
    assert_eq!(slugs(&state).len(), all.len());
}

#[test]
fn collections_support_activation_rename_safe_delete_and_undo() {
    let mut state = sample_workspace();
    apply_message(
        &mut state,
        Message::NewCollectionInputChanged("Client Kit".into()),
    );
    apply_message(&mut state, Message::CreateCollection);
    apply_message(
        &mut state,
        Message::ToggleCollectionMembership {
            collection: "Client Kit".into(),
            slug: "inter".into(),
        },
    );
    apply_message(
        &mut state,
        Message::ToggleCollectionMembership {
            collection: "Client Kit".into(),
            slug: "clash-display".into(),
        },
    );
    assert_eq!(state.collection_local_stats("Client Kit"), (2, 1, 0));

    // 1-click collection activation activates only locally installed members.
    let act_eff = apply_message(
        &mut state,
        Message::SetCollectionActive {
            collection: "Client Kit".into(),
            active: true,
        },
    );
    assert!(act_eff.contains(&AppEffect::SaveAndSyncActive));
    assert!(state.yafa_state.active.contains_key("inter"));
    assert!(!state.yafa_state.active.contains_key("clash-display"));
    assert_eq!(state.collection_local_stats("Client Kit"), (2, 1, 1));

    // Rename collection keeps selection and members intact.
    apply_message(
        &mut state,
        Message::SelectCollection(Some("Client Kit".into())),
    );
    apply_message(
        &mut state,
        Message::StartRenameCollection("Client Kit".into()),
    );
    apply_message(
        &mut state,
        Message::RenameCollectionInputChanged("Brand System".into()),
    );
    let ren_eff = apply_message(&mut state, Message::ConfirmRenameCollection);
    assert!(ren_eff.contains(&AppEffect::SaveStateOnly));
    assert_eq!(state.selected_collection.as_deref(), Some("Brand System"));
    assert!(state.yafa_state.collections["Brand System"].contains("inter"));

    // Delete offers Undo toast and restores collection & members on TriggerUndo.
    apply_message(
        &mut state,
        Message::AskDeleteCollection("Brand System".into()),
    );
    apply_message(&mut state, Message::AcceptConfirm);
    assert!(!state.yafa_state.collections.contains_key("Brand System"));
    assert!(state.toast.as_ref().and_then(|t| t.undo.as_ref()).is_some());

    let undo_eff = apply_message(&mut state, Message::TriggerUndo);
    assert!(undo_eff.contains(&AppEffect::SaveStateOnly));
    assert!(state.yafa_state.collections.contains_key("Brand System"));
    assert!(state.yafa_state.collections["Brand System"].contains("inter"));
}

#[test]
fn default_sort_per_view_hover_race_keyboard_nav_and_uninstall_flow() {
    let mut state = sample_workspace();

    // Local & System views default to Alphabetical; Browse Online defaults to Popular.
    assert_eq!(state.sort_order, SortOrder::Alphabetical);
    apply_message(&mut state, Message::SelectView(NavView::BrowseOnline));
    assert_eq!(state.sort_order, SortOrder::Popular);
    apply_message(&mut state, Message::SelectView(NavView::MyLibrary));
    assert_eq!(state.sort_order, SortOrder::Alphabetical);

    // Manual sort sticks across views until ResetFilters.
    apply_message(&mut state, Message::SetSortOrder(SortOrder::Recent));
    apply_message(&mut state, Message::SelectView(NavView::BrowseOnline));
    assert_eq!(state.sort_order, SortOrder::Recent);
    apply_message(&mut state, Message::ResetFilters);
    assert_eq!(state.sort_order, SortOrder::Popular);

    // Out-of-order hover exit from a previous card never clears the newly hovered card.
    apply_message(&mut state, Message::CardHoverEnter("online:a".into()));
    apply_message(&mut state, Message::CardHoverEnter("online:b".into()));
    apply_message(&mut state, Message::CardHoverExit("online:a".into()));
    assert_eq!(state.hovered_card.as_deref(), Some("online:b"));
    apply_message(&mut state, Message::CardHoverExit("online:b".into()));
    assert_eq!(state.hovered_card, None);

    // Keyboard navigation moves across cards, opens drawer on Enter, toggles active on Space.
    apply_message(&mut state, Message::SelectView(NavView::MyLibrary));
    apply_message(&mut state, Message::FocusMove { dx: 0, dy: 0 });
    assert_eq!(state.focused_card_idx, Some(0));
    apply_message(&mut state, Message::FocusMove { dx: 1, dy: 0 });
    assert_eq!(state.focused_card_idx, Some(1));

    let focused_slug = state.filtered_cards()[1].slug.clone();
    let toggle_eff = apply_message(&mut state, Message::FocusToggleActive);
    assert!(toggle_eff.contains(&AppEffect::SaveAndSyncActive));
    assert!(state.yafa_state.active.contains_key(&focused_slug));

    apply_message(&mut state, Message::FocusOpenSelected);
    assert_eq!(
        state.drawer.as_ref().map(|d| d.slug.as_str()),
        Some(focused_slug.as_str())
    );

    // Uninstall asks for confirmation first.
    apply_message(
        &mut state,
        Message::AskUninstallFamily {
            slug: focused_slug.clone(),
            name: "Inter".into(),
        },
    );
    assert!(state.confirm.is_some());
    apply_message(&mut state, Message::EscapePressed);
    assert!(state.confirm.is_none());
    assert!(state.drawer.is_some(), "Esc closes confirm before drawer");

    apply_message(
        &mut state,
        Message::AskUninstallFamily {
            slug: focused_slug.clone(),
            name: "Inter".into(),
        },
    );
    let eff = apply_message(&mut state, Message::AcceptConfirm);
    assert_eq!(eff, [AppEffect::UninstallFamilies(vec![focused_slug])]);

    // Drag-and-drop and window geometry effects.
    apply_message(&mut state, Message::DragFileHovered(true));
    assert!(state.drag_hovered);
    // Files dropped together are reported one by one, but imported at once.
    let dropped = [r"C:\Temp\Demo.ttf", r"C:\Temp\Other.ttf"].map(PathBuf::from);
    let mut effects = Vec::new();
    for path in &dropped {
        effects.extend(apply_message(
            &mut state,
            Message::FileDropped(path.clone()),
        ));
    }
    assert!(!state.drag_hovered);
    assert_eq!(effects, [AppEffect::CollectDroppedFiles]);
    let effects = apply_message(&mut state, Message::ImportDropped);
    assert_eq!(effects, [AppEffect::ImportDroppedPaths(dropped.to_vec())]);
}

#[test]
fn a_maximized_window_is_remembered_with_its_normal_size() {
    let mut state = sample_workspace();
    let mut place = |x, y, width, height, maximized| {
        let mut effects = apply_message(&mut state, Message::WindowMoved { x, y });
        effects.extend(apply_message(
            &mut state,
            Message::WindowResized { width, height },
        ));
        assert!(effects.contains(&AppEffect::CheckMaximized));
        apply_message(&mut state, Message::WindowPlaced { maximized })
    };
    let normal = WindowGeometry {
        width: 1440,
        height: 820,
        x: Some(30),
        y: Some(20),
        maximized: false,
    };
    let maximized = WindowGeometry {
        maximized: true,
        ..normal
    };
    let saved = |geometry| [AppEffect::SaveWindowGeometry(geometry)];

    assert_eq!(place(30, 20, 1440, 820, false), saved(normal));
    // It is larger than the screen by its invisible border.
    assert_eq!(place(-7, -7, 1536, 889, true), saved(maximized));
    assert_eq!(place(-7, -7, 1536, 889, true), []);
    assert_eq!(place(30, 20, 1440, 820, false), saved(normal));
}

#[test]
fn yafa_opens_with_the_chosen_view() {
    let mut state = sample_workspace();
    let choose = Message::SetStartView(StartView::Active);
    let effects = apply_message(&mut state, choose.clone());
    assert_eq!(effects, [AppEffect::SaveStartView(StartView::Active)]);
    assert_eq!(state.active_view, NavView::MyLibrary, "only the next start");
    assert!(apply_message(&mut state, choose).is_empty());

    for (start, view, sort) in [
        (
            StartView::BrowseOnline,
            NavView::BrowseOnline,
            SortOrder::Popular,
        ),
        (
            StartView::MyLibrary,
            NavView::MyLibrary,
            SortOrder::Alphabetical,
        ),
        (StartView::Active, NavView::Active, SortOrder::Alphabetical),
        (StartView::System, NavView::System, SortOrder::Alphabetical),
        (
            StartView::Favorites,
            NavView::MyLibrary,
            SortOrder::Alphabetical,
        ),
    ] {
        let mut state = sample_workspace();
        let families = std::mem::take(&mut state.local_families);
        state.open_start_view(start);
        assert_eq!((state.active_view, state.sort_order), (view, sort));
        assert_eq!(state.favorites_only, start == StartView::Favorites);
        // Only the default gives way to the online fonts while the library is empty.
        let gives_way = start == StartView::MyLibrary;
        assert_eq!(state.choose_start_view, gives_way);
        assert!(!families.is_empty());
    }
}

#[test]
fn the_settings_stay_on_the_page_that_was_open_last() {
    let mut state = sample_workspace();
    apply_message(&mut state, Message::ToggleSettings);
    assert_eq!(state.settings_page, SettingsPage::Appearance);
    apply_message(&mut state, Message::ShowSettingsPage(SettingsPage::Sources));
    apply_message(&mut state, Message::EscapePressed);
    assert!(!state.show_settings);
    apply_message(&mut state, Message::ToggleSettings);
    assert_eq!(state.settings_page, SettingsPage::Sources);
}

#[test]
fn every_view_keeps_its_own_layout() {
    let mut state = sample_workspace();
    let go = |state: &mut AppState, message| apply_message(state, message);
    let brand = || Message::SelectCollection(Some("Brand".into()));
    state
        .yafa_state
        .collections
        .insert("Brand".into(), Default::default());
    go(&mut state, Message::SelectView(NavView::MyLibrary));
    let epoch = state.render_epoch;
    let effects = go(&mut state, Message::SetLayout(GridLayout::List));
    let is_saved = |effect: &AppEffect| matches!(effect, AppEffect::SaveLayouts(_));
    assert!(effects.iter().any(is_saved));
    assert!(state.render_epoch > epoch);

    // The images of the other view have another size.
    let epoch = state.render_epoch;
    let effects = go(&mut state, Message::SelectView(NavView::BrowseOnline));
    assert_eq!(state.layout(), GridLayout::TwoColumns);
    assert!(state.render_epoch > epoch);
    assert!(!effects.iter().any(is_saved));
    go(&mut state, Message::SetLayout(GridLayout::ThreeColumns));
    go(&mut state, Message::ToggleFavoritesOnly);
    go(&mut state, Message::SetLayout(GridLayout::OneColumn));
    go(&mut state, brand());
    assert_eq!(state.layout(), GridLayout::TwoColumns);

    go(&mut state, Message::SelectView(NavView::MyLibrary));
    assert_eq!(state.layout(), GridLayout::List);
    go(&mut state, Message::SelectView(NavView::BrowseOnline));
    assert_eq!(state.layout(), GridLayout::ThreeColumns);
    go(&mut state, Message::ToggleFavoritesOnly);
    assert_eq!(state.layout(), GridLayout::OneColumn);

    // The default is for all the others, until it is wanted everywhere.
    go(&mut state, Message::SetDefaultLayout(GridLayout::List));
    assert_eq!(state.layout(), GridLayout::OneColumn);
    go(&mut state, Message::SelectView(NavView::System));
    assert_eq!(state.layout(), GridLayout::List);
    go(&mut state, Message::SelectView(NavView::BrowseOnline));
    let effects = go(&mut state, Message::UseDefaultLayoutEverywhere);
    assert_eq!(state.layout(), GridLayout::List);
    assert!(effects.contains(&AppEffect::ScrollToTop));

    // The shortcut goes back to the columns from before.
    go(&mut state, Message::ToggleList);
    assert_eq!(state.layout(), GridLayout::ThreeColumns);
    go(&mut state, Message::ToggleList);
    assert_eq!(state.layout(), GridLayout::List);
}

#[test]
fn phase_5_paragraph_mode_compare_export_and_settings_diagnostics() {
    use yafa_core::ExportReport;
    use yafa_render::TextCoverage;
    use yafa_sources::CacheStats;

    let mut state = sample_workspace();

    // Paragraph preview mode, tracking, line-height, and character coverage check.
    apply_message(&mut state, Message::OpenDrawer("local:inter".into()));
    let para_eff = apply_message(&mut state, Message::SetModalMode(OverviewMode::Paragraph));
    assert_eq!(state.drawer.as_ref().unwrap().mode, OverviewMode::Paragraph);
    assert!(para_eff.iter().any(|e| matches!(
        e,
        AppEffect::RenderDrawerSpecimen {
            wrap_width_px: Some(760),
            ..
        }
    )));

    let track_eff = apply_message(&mut state, Message::ModalLetterSpacingChanged(0.05));
    assert!(track_eff.iter().any(|e| matches!(
        e,
        AppEffect::RenderDrawerSpecimen {
            letter_spacing_em,
            ..
        } if (*letter_spacing_em - 0.05).abs() < 0.001
    )));

    let cov_eff = apply_message(
        &mut state,
        Message::ModalCoverageInputChanged("äöüß€".into()),
    );
    assert!(cov_eff.iter().any(|e| matches!(
        e,
        AppEffect::CheckTextCoverage { text, .. } if text == "äöüß€"
    )));
    let font = state.drawer.as_ref().unwrap().font().unwrap();
    apply_message(
        &mut state,
        Message::TextCoverageChecked {
            font,
            text: "äöüß€".into(),
            coverage: TextCoverage {
                supported: vec!['ä', 'ö', 'ü', 'ß'],
                missing: vec!['€'],
            },
        },
    );
    assert_eq!(
        state
            .drawer
            .as_ref()
            .unwrap()
            .coverage_result
            .as_ref()
            .unwrap()
            .missing,
        vec!['€']
    );
    apply_message(&mut state, Message::CloseDrawer);

    // Side-by-side comparison & Heading+Body pairing modal.
    apply_message(&mut state, Message::ToggleCompareFont("local:inter".into()));
    assert_eq!(state.compare_items.len(), 1);
    let open_cmp = apply_message(&mut state, Message::OpenCompareModal);
    assert!(state.show_compare);
    assert!(open_cmp.iter().any(|e| matches!(
        e,
        AppEffect::RenderCompareSpecimen { card_id, .. } if card_id == "local:inter"
    )));
    apply_message(&mut state, Message::SetComparePairingMode(true));
    assert!(state.compare_pairing_mode);
    apply_message(&mut state, Message::EscapePressed);
    assert!(!state.show_compare);

    // Export collection zip triggers file dialog and reports summary toast.
    state.yafa_state.add_to_collection("Brand Kit", "inter");
    let exp_eff = apply_message(&mut state, Message::ExportCollection("Brand Kit".into()));
    assert!(exp_eff.contains(&AppEffect::ExportFamiliesDialog {
        title: "Brand Kit".into(),
        families: BTreeSet::from(["inter".into()]),
        default_filename: "brand-kit-fonts.zip".into(),
    }));
    apply_message(
        &mut state,
        Message::FamiliesExported {
            title: "Brand Kit".into(),
            path: PathBuf::from(r"C:\Temp\brand-kit-fonts.zip"),
            result: Ok(ExportReport {
                families_exported: 2,
                files_exported: 5,
                missing_families: vec!["clash-display".into()],
            }),
        },
    );
    assert!(
        state
            .toast
            .as_ref()
            .unwrap()
            .message
            .contains("Exported 'Brand Kit' (2 families, 5 files)")
    );

    // Settings: WOFF2 toggle, cache cap, clear cache, diagnostics, and change folder.
    let woff_eff = apply_message(&mut state, Message::ToggleConvertWoff2);
    assert!(state.yafa_state.preferences.convert_woff2_on_import);
    assert!(woff_eff.contains(&AppEffect::SaveStateOnly));

    let cap_eff = apply_message(&mut state, Message::SetPreviewCacheCapMb(500));
    assert_eq!(state.yafa_state.preferences.preview_cache_max_mb, 500);
    assert!(cap_eff.contains(&AppEffect::SaveStateOnly));

    let clear_eff = apply_message(&mut state, Message::ClearPreviewCache);
    assert!(clear_eff.contains(&AppEffect::ClearPreviewCache));
    apply_message(
        &mut state,
        Message::PreviewCacheCleared(Ok(CacheStats {
            file_count: 10,
            total_bytes: 10 * 1024 * 1024,
        })),
    );
    assert!(
        state
            .toast
            .as_ref()
            .unwrap()
            .message
            .contains("Cleared 10.0 MB")
    );

    let folder_eff = apply_message(
        &mut state,
        Message::NewLibraryFolderPicked(Some(PathBuf::from(r"D:\Fonts\YafaFonts"))),
    );
    assert!(
        folder_eff.contains(&AppEffect::BootstrapLibrary(PathBuf::from(
            r"D:\Fonts\YafaFonts"
        )))
    );
}

#[test]
fn another_display_scale_renders_everything_visible_again() {
    let mut state = sample_workspace();
    apply_message(&mut state, Message::SelectView(NavView::MyLibrary));
    let renders_cards = |effects: &[AppEffect]| {
        effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::RenderCardSpecimen { .. }))
    };

    let effects = apply_message(&mut state, Message::ScaleFactorChanged(1.5));
    assert!(renders_cards(&effects));
    assert_eq!(state.scale_factor, 1.5);
    let effects = apply_message(&mut state, Message::ScaleFactorChanged(1.5));
    assert!(effects.is_empty());

    // Smaller images would look worse, much larger ones only take memory.
    apply_message(&mut state, Message::ScaleFactorChanged(0.75));
    assert_eq!(state.scale_factor, 1.0);
    apply_message(&mut state, Message::ScaleFactorChanged(8.0));
    assert_eq!(state.scale_factor, 3.0);
}

#[test]
fn large_card_images_are_dropped_earlier_but_never_the_visible_ones() {
    let mut state = sample_workspace();
    let megabyte = bytes::Bytes::from(vec![0; 1024 * 1024]);
    let add = |state: &mut AppState, count: u64| {
        for n in 0..count {
            let bitmap = SpecimenBitmap {
                width: 512,
                height: 512,
                rgba: megabyte.clone(),
                scale: 2.0,
            };
            let specimen = CardSpecimen {
                epoch: 1,
                last_used: n,
                bitmap,
            };
            state.specimens.insert(format!("card-{n:03}"), specimen);
        }
    };
    add(&mut state, 90);
    assert!(state.prune_old_specimens().is_empty());

    add(&mut state, 200);
    let evicted = state.prune_old_specimens();
    assert_eq!((evicted.len(), state.specimens.len()), (104, 96));
    assert_eq!(evicted[0], "card-000");

    for specimen in state.specimens.values_mut() {
        specimen.bitmap.rgba = bytes::Bytes::from(vec![0; 2 * 1024 * 1024]);
    }
    state.prune_old_specimens();
    assert_eq!(state.specimens.len(), 80);
}

#[test]
fn picked_fonts_are_imported_like_dropped_ones() {
    let mut state = sample_workspace();
    assert_eq!(
        apply_message(&mut state, Message::ImportFilesPressed),
        [AppEffect::PickImportFilesDialog { allow_woff2: false }]
    );
    state.yafa_state.preferences.convert_woff2_on_import = true;
    assert_eq!(
        apply_message(&mut state, Message::ImportFilesPressed),
        [AppEffect::PickImportFilesDialog { allow_woff2: true }]
    );
    assert_eq!(
        apply_message(&mut state, Message::ImportFolderPressed),
        [AppEffect::PickImportFolderDialog]
    );
    let picked = vec![PathBuf::from("a.ttf"), PathBuf::from("b.zip")];
    assert_eq!(
        apply_message(&mut state, Message::ImportPathsPicked(picked.clone())),
        [AppEffect::ImportDroppedPaths(picked)]
    );
    assert!(apply_message(&mut state, Message::ImportPathsPicked(Vec::new())).is_empty());
}

#[test]
fn a_system_font_is_copied_once_with_all_its_files() {
    let mut state = sample_workspace();
    let entry = |family: &str, path: &str, face_index| SystemFontEntry {
        family_name: family.into(),
        subfamily_name: "Regular".into(),
        designer: None,
        foundry: None,
        path: path.into(),
        face_index,
        format: FontFormat::Ttf,
        is_variable: false,
        axes: Vec::new(),
        weight: 400,
        style: FontStyle::Normal,
        origin: SystemFontOrigin::UserInstalled,
        removal: Removal::Never,
        scripts: Default::default(),
    };
    let fonts = vec![
        entry("Own Sans", "C:/Fonts/own-bold.ttf", 0),
        entry("Own Sans", "C:/Fonts/own.ttc", 0),
        entry("Own Sans", "C:/Fonts/own.ttc", 1),
        entry("Other", "C:/Fonts/other.ttf", 0),
    ];
    apply_message(&mut state, Message::SystemFontsScanned(fonts));
    apply_message(&mut state, Message::SelectView(NavView::System));
    apply_message(&mut state, Message::OpenDrawer("system:own-sans".into()));

    let copies = |state: &mut AppState| {
        let copy = Message::CopySystemFontToLibrary("own-sans".into());
        apply_message(state, copy)
    };
    let copy = [AppEffect::CopySystemFamily {
        slug: "own-sans".into(),
        name: "Own Sans".into(),
        files: vec!["C:/Fonts/own-bold.ttf".into(), "C:/Fonts/own.ttc".into()],
    }];
    assert_eq!(copies(&mut state), copy);
    assert!(copies(&mut state).is_empty(), "it is being copied already");

    let failed = Message::SystemFontCopied {
        slug: "own-sans".into(),
        result: Err("The disk is full".into()),
    };
    apply_message(&mut state, failed);
    assert!(state.toast.as_ref().unwrap().is_warning);
    assert_eq!(copies(&mut state), copy, "it can be tried again");
    // The menu of a font does it without the overview.
    let done = Message::SystemFontCopied {
        slug: "own-sans".into(),
        result: Err("Cancelled".into()),
    };
    apply_message(&mut state, done);
    apply_message(&mut state, Message::CloseDrawer);
    assert_eq!(copies(&mut state), copy);
}

#[test]
fn the_overview_copies_name_css_and_credits() {
    let mut state = browse_online();
    let copied = |state: &mut AppState, kind| {
        let effects = apply_message(state, Message::CopyFontInfo(kind));
        match &effects[..] {
            [AppEffect::CopyToClipboard(text)] => Some(text.clone()),
            [] => None,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(copied(&mut state, CopyKind::Name), None);

    let card = state.filtered_cards()[0].clone();
    apply_message(&mut state, Message::OpenDrawer(card.id.clone()));
    assert_eq!(copied(&mut state, CopyKind::Name), Some(card.name.clone()));
    assert!(state.toast.as_ref().unwrap().message.contains(&card.name));
    let css = copied(&mut state, CopyKind::Css).unwrap();
    assert!(
        css.contains(&format!("font-family: '{}'", card.name)),
        "{css}"
    );
    let credits = copied(&mut state, CopyKind::License).unwrap();
    assert!(credits.starts_with(&card.name), "{credits}");

    state.drawer.as_mut().unwrap().license_text = Some("The whole license".into());
    assert_eq!(
        copied(&mut state, CopyKind::License).as_deref(),
        Some("The whole license")
    );
}

#[test]
fn filters_of_different_categories_narrow_the_fonts_down_together() {
    let mut state = browse_online();
    let font = |slug: &str, provider, scripts: &[&str], tags: &[&str], local_status| {
        let mut family = state.online_families[0].clone();
        family.id = slug.into();
        family.slug = slug.into();
        family.name = slug.into();
        family.is_variable = false;
        family.license = LicenseKind::Ofl;
        family.primary_source.license = LicenseKind::Ofl;
        family.primary_source.provider = provider;
        family.alternative_sources.clear();
        family.scripts = scripts.iter().map(|s| s.to_string()).collect();
        family.tags = tags.iter().map(|s| s.to_string()).collect();
        family.local_status = local_status;
        family
    };
    let (new, installed) = (LocalStatus::NotInstalled, LocalStatus::InLibrary);
    let google = ProviderKind::GoogleFonts;
    state.online_families = vec![
        font("a", google.clone(), &["latin", "greek"], &["serif"], new),
        font(
            "b",
            google.clone(),
            &["latin"],
            &["serif", "calm"],
            installed,
        ),
        font("c", ProviderKind::Fontshare, &["latin"], &["display"], new),
        font("d", google, &["latin", "cyrillic"], &["display"], new),
    ];
    state.yafa_state.custom_tags.clear();
    state.yafa_state.add_custom_tag("c", "Client A");
    state.yafa_state.add_custom_tag("elsewhere", "unused");
    state.rebuild_filtered_cards();

    let mut shown = |messages: Vec<Message>| -> String {
        apply_message(&mut state, Message::ClearFilters);
        for message in messages {
            apply_message(&mut state, message);
        }
        let mut slugs: Vec<_> = state.filtered_cards().iter().map(|c| &*c.slug).collect();
        slugs.sort();
        slugs.concat()
    };
    let tag = |tag: &str| Message::ToggleTag(tag.into());
    let script = |script: &str| Message::ToggleScript(script.into());
    let source = |source: &str| Message::ToggleSource(source.into());
    let status = Message::SetInstallFilter;

    assert_eq!(shown(vec![]), "abcd");
    assert_eq!(shown(vec![status(InstallFilter::Installed)]), "b");
    assert_eq!(shown(vec![source("Fontshare")]), "c");
    // A font hardly ever has two sources, so one of them is always enough.
    assert_eq!(
        shown(vec![source("Fontshare"), source("Google Fonts")]),
        "abcd"
    );
    assert_eq!(shown(vec![tag("client-a")]), "c");
    assert_eq!(shown(vec![tag("serif"), tag("display")]), "");
    assert_eq!(shown(vec![script("greek"), script("latin")]), "a");

    let any = || Message::SetMatchAny(true);
    assert_eq!(shown(vec![any(), tag("calm"), tag("client-a")]), "bc");
    assert_eq!(
        shown(vec![any(), script("greek"), script("cyrillic")]),
        "ad"
    );
    // The categories themselves still belong together.
    let all_kinds = vec![
        any(),
        tag("serif"),
        tag("display"),
        script("greek"),
        script("cyrillic"),
        source("Google Fonts"),
        status(InstallFilter::NotInstalled),
    ];
    assert_eq!(shown(all_kinds), "ad");
    assert!(state.filters.match_any);
    assert_eq!(state.filters.count(), 6);

    let custom = &state.filter_options.custom_tags;
    assert_eq!(custom[..], [("client-a".into(), 1), ("unused".into(), 0)]);
    let moods = &state.filter_options.moods;
    assert_eq!(moods[..], [("calm".into(), 1)]);
    let scripts = &state.filter_options.scripts;
    let scripts: Vec<_> = scripts.iter().map(|(script, _)| &**script).collect();
    assert_eq!(scripts, ["latin", "cyrillic", "greek"]);

    // Filters a view doesn't offer have no effect there.
    apply_message(&mut state, Message::ClearFilters);
    apply_message(&mut state, status(InstallFilter::NotInstalled));
    apply_message(&mut state, Message::SelectView(NavView::MyLibrary));
    assert!(!state.has_active_filters());
    assert_eq!(state.filtered_cards().len(), state.local_families.len());

    // Fonts without a known license can be found and switched off together.
    state.local_families[0].license = LicenseKind::Unknown;
    let slug = state.local_families[0].slug.clone();
    let others = state.local_families[1..].iter_mut();
    others.for_each(|family| family.license = LicenseKind::Ofl);
    state.rebuild_filtered_cards();
    apply_message(&mut state, Message::ToggleLicense("unknown".into()));
    apply_message(&mut state, Message::SelectAllCards);
    let shown = state.filtered_cards();
    assert_eq!((shown.len(), &shown[0].slug), (1, &slug));
    assert!(state.is_selected(&shown[0].id));

    apply_message(&mut state, Message::ResetFilters);
    assert_eq!(state.filters, Default::default());
}

#[test]
fn the_filter_panel_closes_with_escape_and_with_another_view() {
    let mut state = sample_workspace();
    apply_message(&mut state, Message::ToggleFilterPanel);
    apply_message(&mut state, Message::ToggleTag("serif".into()));
    assert!(state.show_filters);
    apply_message(&mut state, Message::EscapePressed);
    assert!(!state.show_filters);
    assert_eq!(state.filters.count(), 1);
    apply_message(&mut state, Message::ToggleFilterPanel);
    apply_message(&mut state, Message::SelectView(NavView::System));
    assert!(!state.show_filters);
}

/// The overview of Inter with what a look into its file finds.
fn state_with_inspected_font() -> AppState {
    use yafa_render::{CharsetGroup, FontInspection, InspectedAxis, NamedInstanceInfo};

    let mut state = sample_workspace();
    apply_message(&mut state, Message::OpenDrawer("local:inter".into()));
    let axis = |tag: &str, min_value, default_value, max_value| InspectedAxis {
        tag: tag.into(),
        name: None,
        min_value,
        default_value,
        max_value,
    };
    let instance = |name: &str, weight, width| NamedInstanceInfo {
        name: name.into(),
        coordinates: vec![("wght".into(), weight), ("wdth".into(), width)],
    };
    let all = (0x4E00..0x4E00 + 100).filter_map(char::from_u32).collect();
    let group = |label: &str, sample: String| CharsetGroup {
        label: label.into(),
        sample,
    };
    let font = state.drawer.as_ref().unwrap().font().unwrap();
    let inspection = FontInspection {
        glyph_count: 100,
        axes: vec![
            axis("wght", 100.0, 400.0, 900.0),
            axis("wdth", 75.0, 100.0, 100.0),
        ],
        named_instances: vec![
            instance("Regular", 400.0, 100.0),
            instance("Condensed Bold", 700.0, 75.0),
        ],
        features: Vec::new(),
        charset_groups: vec![group("Uppercase", "ABC".into()), group("All Mapped", all)],
    };
    apply_message(&mut state, Message::FontInspected { font, inspection });
    state
}

#[test]
fn a_named_instance_moves_all_axes_at_once() {
    let mut state = state_with_inspected_font();
    let current = |state: &AppState| {
        let drawer = state.drawer.as_ref().unwrap();
        let instances = &drawer.inspection.as_ref().unwrap().named_instances;
        instances.iter().position(|i| drawer.is_at_instance(i))
    };
    // The catalog only knew about the weight.
    assert_eq!(state.drawer.as_ref().unwrap().axes.len(), 2);
    assert_eq!(current(&state), Some(0));

    let effects = apply_message(&mut state, Message::SelectNamedInstance(1));
    let renders = |effect: &&AppEffect| {
        matches!(effect, AppEffect::RenderDrawerSpecimen { variations, .. }
            if variations == &[("wdth".to_string(), 75.0), ("wght".to_string(), 700.0)])
    };
    assert_eq!(effects.iter().filter(renders).count(), 1);
    assert_eq!(current(&state), Some(1));

    let (tag, value) = ("wght".to_string(), 650.0);
    apply_message(&mut state, Message::AxisChanged { tag, value });
    assert_eq!(current(&state), None);
    apply_message(&mut state, Message::ResetAxes);
    assert_eq!(current(&state), Some(0));
}

#[test]
fn the_waterfall_shows_one_line_in_every_size() {
    let mut state = state_with_inspected_font();
    apply_message(&mut state, Message::ModalLetterSpacingChanged(0.05));
    apply_message(&mut state, Message::ModalTextChanged("Two\nlines".into()));
    let mode = Message::SetModalMode(OverviewMode::Waterfall);
    let effects = apply_message(&mut state, mode);
    assert!(effects.iter().any(|effect| matches!(
        effect,
        AppEffect::RenderWaterfall { text, sizes_px, letter_spacing_em, .. }
            if text == "Two lines" && sizes_px.len() == 7 && *letter_spacing_em == 0.05
    )));
    // It keeps up with the controls.
    let effects = apply_message(&mut state, Message::SelectNamedInstance(1));
    assert!(effects.iter().any(|effect| matches!(
        effect,
        AppEffect::RenderWaterfall { variations, .. } if variations.len() == 2
    )));
}

#[test]
fn glyphs_are_browsed_in_pages_and_copied() {
    use yafa_gui::GlyphTile;

    let mut state = state_with_inspected_font();
    let requested = |effects: &[AppEffect]| {
        effects.iter().find_map(|effect| match effect {
            AppEffect::RenderGlyphTiles { characters, .. } => Some(characters.clone()),
            _ => None,
        })
    };
    let effects = apply_message(&mut state, Message::SelectCharsetGroup(1));
    let first_page = requested(&effects).unwrap();
    assert_eq!(first_page.len(), 72);
    let effects = apply_message(&mut state, Message::SetGlyphPage(1));
    assert_eq!(requested(&effects).unwrap().len(), 28);

    // Images of the page before arrive too late.
    let font = state.drawer.as_ref().unwrap().font().unwrap();
    let tile = |character| GlyphTile {
        character,
        glyph_id: Some(1),
        bitmap: SpecimenBitmap {
            width: 1,
            height: 1,
            rgba: vec![0; 4].into(),
            scale: 1.0,
        },
    };
    let tiles = first_page.into_iter().map(tile).collect();
    apply_message(&mut state, Message::GlyphTilesRendered { font, tiles });
    assert!(state.drawer.as_ref().unwrap().glyph_tiles.is_empty());

    // There is no third page.
    apply_message(&mut state, Message::SetGlyphPage(2));
    assert_eq!(state.drawer.as_ref().unwrap().glyph_page, 1);
    apply_message(&mut state, Message::SelectCharsetGroup(0));
    assert_eq!(state.drawer.as_ref().unwrap().glyph_page, 0);

    let effects = apply_message(&mut state, Message::CopyGlyph('ﬁ'));
    assert_eq!(effects, [AppEffect::CopyToClipboard("ﬁ".into())]);
    let toast = state.toast.as_ref().unwrap();
    assert_eq!(toast.message, "Copied \"ﬁ\" (U+FB01).");
}

#[test]
fn the_look_is_saved_and_previews_follow_the_palette() {
    use yafa_core::{AppIcon, AppPalette, Appearance, Design};

    let mut state = sample_workspace();
    // Contrast only concerns the window, so no preview is rendered again.
    let effects = apply_message(&mut state, Message::SetContrast(140));
    let mut appearance = Appearance {
        design: Design::Editorial,
        palette: AppPalette::Obsidian,
        contrast: 100,
        icon: AppIcon::Tile,
    };
    assert_eq!(effects, [AppEffect::SaveAppearance(appearance)]);

    let epoch = state.render_epoch;
    let effects = apply_message(&mut state, Message::SetPalette(AppPalette::Paper));
    appearance.palette = AppPalette::Paper;
    assert!(effects.contains(&AppEffect::SaveAppearance(appearance)));
    assert_eq!(state.canvas_theme, CanvasTheme::Light);
    assert!(state.render_epoch > epoch);
    assert!(apply_message(&mut state, Message::SetPalette(AppPalette::Paper)).is_empty());

    // Cards with a gap between them need more room. Their colors stay.
    let (epoch, height) = (state.render_epoch, state.card_height());
    let effects = apply_message(&mut state, Message::SetDesign(Design::Standard));
    appearance.design = Design::Standard;
    assert!(effects.contains(&AppEffect::SaveAppearance(appearance)));
    assert!(state.card_height() > height);
    assert_eq!(state.render_epoch, epoch);

    // The icon is saved and shown right away, and nothing has to be rendered again.
    let epoch = state.render_epoch;
    let effects = apply_message(&mut state, Message::SetIcon(AppIcon::DarkTile));
    appearance.icon = AppIcon::DarkTile;
    assert_eq!(
        effects,
        [
            AppEffect::ShowIcon(AppIcon::DarkTile),
            AppEffect::SaveAppearance(appearance)
        ]
    );
    assert_eq!(state.render_epoch, epoch);
    assert!(apply_message(&mut state, Message::SetIcon(AppIcon::DarkTile)).is_empty());

    // Previews can still be switched on their own. The library doesn't have to be available.
    apply_message(&mut state, Message::ToggleCanvasTheme);
    assert_eq!(state.canvas_theme, CanvasTheme::Dark);
    state.library_loading = true;
    apply_message(&mut state, Message::SetPalette(AppPalette::Midnight));
    assert_eq!(state.appearance.palette, AppPalette::Midnight);
    assert_eq!(state.canvas_theme, CanvasTheme::Dark);
}

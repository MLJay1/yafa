use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use yafa_core::{
    ActiveMode, ActiveSelection, AxisInfo, FamilySummary, FontFormat, FontStyle, FormatPreference,
    IndexedFontFile, LicenseKind, YafaPaths,
};
use yafa_gui::{
    AppEffect, AppState, CanvasTheme, Message, NavView, SamplePreset, Screen, SortOrder,
    SpecimenBitmap, SystemOriginFilter, apply_message,
};
use yafa_os::{SystemFontEntry, SystemFontOrigin};
use yafa_sources::{FontSourceOffer, LocalStatus, MergedCatalogFamily, ProviderKind};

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
        },
        FamilySummary {
            slug: "demo-only".into(),
            name: "Demo Only".into(),
            designer: Some("Indie".into()),
            foundry: Some("Indie Press".into()),
            source: Some("local".into()),
            source_url: None,
            license: LicenseKind::PersonalOnly,
            license_text_file: None,
            is_variable: false,
            style_count: 1,
            tags: BTreeSet::from(["display".into()]),
            axes: Vec::new(),
            updated_at: 100,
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
                preview_font_url: Some("https://cdn.fontshare.com/wf/clash-display.ttf".into()),
                styles: Vec::new(),
            },
            alternative_sources: Vec::new(),
            local_status: LocalStatus::NotInstalled,
            popularity_score: Some(9000.0),
            date_added: Some("2021-04-01".into()),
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
                preview_font_url: None,
                styles: Vec::new(),
            },
            alternative_sources: Vec::new(),
            local_status: LocalStatus::NotInstalled,
            popularity_score: Some(1500.0),
            date_added: Some("2023-09-15".into()),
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
                preview_font_url: None,
                styles: Vec::new(),
            },
            alternative_sources: Vec::new(),
            local_status: LocalStatus::NotInstalled,
            popularity_score: Some(100.0),
            date_added: Some("2015-01-01".into()),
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
fn fuzzy_tag_search_sort_orders_and_provider_toggles() {
    let mut state = sample_workspace();
    apply_message(&mut state, Message::SelectView(NavView::BrowseOnline));

    // Popular sort puts Clash Display (9000) first.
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
                rgba: vec![255; 40 * 20 * 4],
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
    apply_message(&mut state, Message::SetGridColumns(3));
    assert_eq!(state.grid_columns, 3);
    assert_eq!(state.visible_row_range(0), 0..0);
    assert_eq!(state.visible_row_range(5), 0..2);

    // Dynamic card height scales down nicely at 14px so more cards fit on screen.
    apply_message(&mut state, Message::FontSizeChanged(14.0));
    assert!(state.card_height() < 130.0);

    // Compact list mode switches to 1-column dense rows with smaller height & capped render size.
    apply_message(&mut state, Message::FontSizeChanged(52.0));
    let grid_h = state.card_height();
    let compact_eff = apply_message(&mut state, Message::SetCompactList(true));
    assert!(state.compact_list);
    assert_eq!(state.effective_columns(), 1);
    assert!(state.card_height() < grid_h * 0.5);
    assert!(compact_eff.contains(&AppEffect::ScrollToTop));

    // Selecting a column count exits compact list mode cleanly.
    apply_message(&mut state, Message::SetGridColumns(2));
    assert!(!state.compact_list);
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
            slug: "clash-display".into(),
            inspection: FontInspection {
                glyph_count: 410,
                axes: Vec::new(),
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
        |e| matches!(e, AppEffect::RenderGlyphSpecimen { slug, .. } if slug == "clash-display")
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

    // Data-driven available_tags only lists tags with >0 matches in current view.
    assert!(state.available_tags.iter().all(|(_, count)| *count > 0));
    assert!(state.available_tags.iter().any(|(t, _)| t == "serif"));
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

    // InstallFinished must NOT emit a racing SaveAndSyncActive alongside ReloadLibrary.
    let fin = apply_message(
        &mut state,
        Message::InstallFinished {
            slug: "clash-display".into(),
            result: Ok("Installed & activated 2 file(s).".into()),
        },
    );
    assert!(fin.contains(&AppEffect::ReloadLibrary));
    assert!(!fin.contains(&AppEffect::SaveAndSyncActive));
    assert!(state.yafa_state.active.contains_key("clash-display"));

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
            result: Ok("Installed 1 file(s) (inactive).".into()),
        },
    );
    assert!(!state.yafa_state.active.contains_key("bona-nova"));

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
            format: FontFormat::Ttf,
            is_variable: false,
            axes: Vec::new(),
            weight: 400,
            style: FontStyle::Normal,
            origin: SystemFontOrigin::OsBundled,
        },
        SystemFontEntry {
            family_name: "Segoe UI".into(),
            subfamily_name: "Bold".into(),
            designer: Some("Microsoft".into()),
            foundry: Some("Microsoft Corporation".into()),
            path: PathBuf::from(r"C:\Windows\Fonts\segoeuib.ttf"),
            format: FontFormat::Ttf,
            is_variable: false,
            axes: Vec::new(),
            weight: 700,
            style: FontStyle::Normal,
            origin: SystemFontOrigin::OsBundled,
        },
        SystemFontEntry {
            family_name: "Geoform".into(),
            subfamily_name: "Regular".into(),
            designer: Some("User Studio".into()),
            foundry: Some("User Studio".into()),
            path: PathBuf::from(r"C:\Users\Test\AppData\Local\Microsoft\Windows\Fonts\Geoform.otf"),
            format: FontFormat::Otf,
            is_variable: false,
            axes: Vec::new(),
            weight: 400,
            style: FontStyle::Normal,
            origin: SystemFontOrigin::UserInstalled,
        },
    ];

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

    apply_message(&mut state, Message::DeleteCollection("Brand".into()));
    assert!(state.selected_collection.is_none());
    assert!(!state.yafa_state.collections.contains_key("Brand"));

    // Alphabetical sort toggles to ReverseAlphabetical on second click.
    apply_message(&mut state, Message::SelectView(NavView::BrowseOnline));
    apply_message(&mut state, Message::SetSortOrder(SortOrder::Alphabetical));
    assert_eq!(state.sort_order, SortOrder::Alphabetical);
    apply_message(&mut state, Message::SetSortOrder(SortOrder::Alphabetical));
    assert_eq!(state.sort_order, SortOrder::ReverseAlphabetical);

    // Refresh reloads both local library/system fonts and online catalogs.
    let refresh_eff = apply_message(&mut state, Message::RefreshCatalogPressed);
    assert!(refresh_eff.contains(&AppEffect::ReloadLibrary));
    assert!(refresh_eff.contains(&AppEffect::SyncCatalog { force: true }));
}

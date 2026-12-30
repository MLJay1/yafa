//! Editing the details of a font, asking for its other format, comparing styles, and the colors
//! of previews.

use std::path::PathBuf;
use std::slice;
use std::sync::Arc;

use iced::widget::text_editor::{Action, Edit};
use yafa_core::{
    AxisInfo, FamilyDetails, FamilySummary, FontFormat, FontStyle, FormatPreference,
    IndexedFontFile, LicenseKind, YafaPaths, slugify_family,
};
use yafa_gui::{
    AppEffect, AppState, CatalogSyncResult, CompareChange, CompareFontItem, ConfirmAction,
    DetailsEditor, DetailsField, DetailsLookup, DrawerState, InstallEnd, InstallOutcome,
    LibrarySnapshot, LoadStatus, Message, PreviewFont, PreviewInk, Rebuild, RebuildReport,
    Rediscovery, UpdateCheck, apply_message,
};
use yafa_sources::{FontSourceOffer, LocalStatus, MergedCatalogFamily, ProviderKind, UpdateStatus};

const TO_VARIABLE: Rebuild = Rebuild::Switch(FormatPreference::VariablePreferred);
const TO_STATIC: Rebuild = Rebuild::Switch(FormatPreference::StaticPreferred);
const BLUE: [u8; 4] = [0, 0, 255, 255];
const YELLOW: [u8; 4] = [255, 255, 0, 255];

fn weight_axis() -> AxisInfo {
    AxisInfo {
        tag: "wght".into(),
        name: Some("Weight".into()),
        min_value: 100.0,
        default_value: 400.0,
        max_value: 900.0,
    }
}

fn family(slug: &str) -> FamilySummary {
    FamilySummary {
        slug: slug.into(),
        name: slug.to_uppercase(),
        designer: None,
        foundry: None,
        source: Some("google_fonts".into()),
        source_font: None,
        source_url: None,
        license: LicenseKind::Unknown,
        license_text_file: None,
        is_variable: false,
        style_count: 1,
        tags: Default::default(),
        axes: Vec::new(),
        updated_at: 0,
        scripts: Default::default(),
        notes: None,
    }
}

fn file(slug: &str, style: &str, weight: u16, is_variable: bool) -> IndexedFontFile {
    let filename = format!("{slug}-{style}.ttf");
    IndexedFontFile {
        rel_path: format!("{slug}/{filename}"),
        family_slug: slug.into(),
        filename,
        size: 1,
        mtime_secs: 0,
        mtime_nanos: 0,
        sha256: style.into(),
        format: FontFormat::Ttf,
        subfamily: style.into(),
        full_name: Some(format!("{slug} {style}")),
        postscript_name: None,
        weight,
        width: 100.0,
        style: FontStyle::Normal,
        is_variable,
        axes: Vec::new(),
        scripts: Default::default(),
    }
}

fn offer(provider: ProviderKind, is_variable: bool) -> FontSourceOffer {
    FontSourceOffer {
        provider,
        provider_font_id: "font".into(),
        license: LicenseKind::Ofl,
        license_url: None,
        homepage_url: Some("https://example.com/font".into()),
        is_variable,
        download_url: Some("https://example.com/font.zip".into()),
        version: None,
        preview_font_url: None,
        styles: Vec::new(),
        missing_charsets: Vec::new(),
    }
}

/// `fixed` comes as Regular and Bold, `fluid` as a variable font.
fn snapshot(state: &AppState) -> LibrarySnapshot {
    let mut snap = LibrarySnapshot::empty(state.paths.clone().unwrap());
    let mut fluid = family("fluid");
    fluid.is_variable = true;
    fluid.axes = vec![weight_axis()];
    snap.local_families = vec![family("fixed"), fluid];
    let files = [
        file("fixed", "Regular", 400, false),
        file("fixed", "Bold", 700, false),
    ];
    snap.local_files_by_family
        .insert("fixed".into(), files.to_vec());
    let files = vec![file("fluid", "Regular", 400, true)];
    snap.local_files_by_family.insert("fluid".into(), files);
    let previews = ["fixed", "fluid"].map(|slug| {
        let path = format!("/tmp/YafaFonts/library/{slug}/{slug}-Regular.ttf");
        (slug.to_string(), PathBuf::from(path))
    });
    snap.local_preview_files = previews.into_iter().collect();
    snap.state = state.yafa_state.clone();
    snap
}

fn reload(state: &mut AppState, mut snap: LibrarySnapshot) -> Vec<AppEffect> {
    snap.sequence = state.library_sequence + 1;
    apply_message(state, Message::LibraryReloaded(Box::new(snap)))
}

fn workspace() -> AppState {
    let paths = YafaPaths::from_roots(PathBuf::from("/tmp/YafaFonts"), PathBuf::from("/tmp/cache"));
    let mut state = AppState::workspace(paths);
    // Tests of updates switch it on.
    state.yafa_state.preferences.check_font_updates = false;
    let snap = snapshot(&state);
    reload(&mut state, snap);
    state.online_families = ["fixed", "fluid"]
        .map(|slug| MergedCatalogFamily {
            id: slug.into(),
            slug: slug.into(),
            name: slug.to_uppercase(),
            designer: None,
            foundry: None,
            license: LicenseKind::Ofl,
            is_variable: true,
            axes: Vec::new(),
            tags: Default::default(),
            tag_weights: Default::default(),
            primary_source: offer(ProviderKind::Fontshare, true),
            alternative_sources: vec![offer(ProviderKind::GoogleFonts, false)],
            local_status: LocalStatus::InLibrary,
            popularity_score: None,
            date_added: None,
            scripts: Default::default(),
        })
        .to_vec();
    state
}

fn overview(state: &AppState) -> &DrawerState {
    state.drawer.as_ref().unwrap()
}

fn editor(state: &AppState) -> &DetailsEditor {
    overview(state).editor.as_ref().unwrap()
}

fn type_details(state: &mut AppState) {
    apply_message(state, Message::OpenDrawer("local:fixed".into()));
    apply_message(state, Message::EditDetails);
    for (field, text) in [
        (DetailsField::Designer, " Ada "),
        (DetailsField::SourceUrl, "example.com/fixed"),
    ] {
        apply_message(state, Message::DetailsTyped(field, text.into()));
    }
    apply_message(state, Message::SetDetailsLicense(LicenseKind::Mit));
    let notes = Action::Edit(Edit::Paste(Arc::new("For the\r\nposter".into())));
    apply_message(state, Message::NotesEdited(notes));
}

#[test]
fn details_are_saved_and_shown_everywhere() {
    let mut state = workspace();
    type_details(&mut state);
    let effects = apply_message(&mut state, Message::SaveDetails);
    let [AppEffect::SaveFamilyDetails { slug, details }] = &effects[..] else {
        panic!("{effects:?}");
    };
    assert_eq!(slug, "fixed");
    assert_eq!(details.designer.as_deref(), Some("Ada"));
    assert_eq!(details.foundry, None);
    assert_eq!(details.license, LicenseKind::Mit);
    let url = details.source_url.as_deref();
    assert_eq!(url, Some("https://example.com/fixed"));
    assert_eq!(details.notes.as_deref(), Some("For the\nposter"));

    // While they are being saved, nothing changes and nothing is saved twice.
    let field = DetailsField::Designer;
    apply_message(&mut state, Message::DetailsTyped(field, "Eve".into()));
    assert_eq!(editor(&state).designer, " Ada ");
    assert_eq!(apply_message(&mut state, Message::SaveDetails), []);

    // If that fails, the text is still there.
    let failed = Message::DetailsSaved {
        slug: "fixed".into(),
        result: Err("The disk is full.".into()),
    };
    apply_message(&mut state, failed);
    assert_eq!(editor(&state).details(), *details);
    assert!(state.toast.as_ref().unwrap().is_warning);
    assert_eq!(apply_message(&mut state, Message::SaveDetails), effects);

    let mut snap = snapshot(&state);
    snap.sequence = state.library_sequence + 1;
    let saved = &mut snap.local_families[0];
    saved.designer = details.designer.clone();
    saved.license = details.license;
    saved.source_url = details.source_url.clone();
    saved.notes = details.notes.clone();
    let saved = Message::DetailsSaved {
        slug: "fixed".into(),
        result: Ok(Box::new(snap)),
    };
    apply_message(&mut state, saved);
    let shown = overview(&state);
    assert!(shown.editor.is_none());
    assert_eq!(shown.designer, details.designer);
    assert_eq!(shown.license, LicenseKind::Mit);
    assert_eq!(shown.notes, details.notes);
    assert_eq!(shown.source_url, details.source_url);
    let cards = state.filtered_cards();
    let card = cards.iter().find(|card| card.slug == "fixed").unwrap();
    assert_eq!(card.designer, details.designer);
    assert_eq!(card.license, LicenseKind::Mit);

    // Notes are found by the search.
    apply_message(&mut state, Message::SearchChanged("poster".into()));
    let found: Vec<_> = state.filtered_cards().iter().map(|c| &c.slug).collect();
    assert_eq!(found, ["fixed"]);
}

#[test]
fn a_draft_is_not_lost_by_accident() {
    let mut state = workspace();
    type_details(&mut state);
    for close in [Message::EscapePressed, Message::CloseDrawer] {
        apply_message(&mut state, close);
        assert!(editor(&state).is_changed());
        assert!(state.toast.take().unwrap().is_warning);
    }
    let snap = snapshot(&state);
    reload(&mut state, snap);
    assert_eq!(editor(&state).designer, " Ada ");

    apply_message(&mut state, Message::CancelDetails);
    assert!(overview(&state).editor.is_none());
    assert_eq!(overview(&state).designer, None);

    // Without a change there is nothing to ask or to save.
    apply_message(&mut state, Message::EditDetails);
    assert_eq!(apply_message(&mut state, Message::SaveDetails), []);
    assert!(overview(&state).editor.is_none());
    apply_message(&mut state, Message::EditDetails);
    apply_message(&mut state, Message::EscapePressed);
    assert!(overview(&state).editor.is_none());
    apply_message(&mut state, Message::EscapePressed);
    assert!(state.drawer.is_none());
}

#[test]
fn another_format_is_offered_confirmed_and_retried() {
    let mut state = workspace();
    let choices = |state: &AppState| -> Vec<_> {
        let choices = state.rebuild_choices().into_iter();
        choices
            .map(|(choice, offer)| (choice, offer.provider.clone()))
            .collect()
    };
    apply_message(&mut state, Message::OpenDrawer("local:fluid".into()));
    // Google Fonts, where the font comes from, only has static fonts.
    let again = Rebuild::Again(FormatPreference::VariablePreferred);
    let expected = [
        (TO_STATIC, ProviderKind::GoogleFonts),
        (again, ProviderKind::Fontshare),
    ];
    assert_eq!(choices(&state), expected);
    apply_message(&mut state, Message::OpenDrawer("local:fixed".into()));
    let again = Rebuild::Again(FormatPreference::StaticPreferred);
    let expected = [
        (TO_VARIABLE, ProviderKind::Fontshare),
        (again, ProviderKind::GoogleFonts),
    ];
    assert_eq!(choices(&state), expected);

    // Nothing is downloaded before the user agrees.
    assert_eq!(
        apply_message(&mut state, Message::AskRebuild(TO_VARIABLE)),
        [AppEffect::Unfocus]
    );
    assert!(matches!(
        &state.confirm,
        Some(ConfirmAction::Rebuild { rebuild: TO_VARIABLE, offer, .. })
            if offer.provider == ProviderKind::Fontshare
    ));
    apply_message(&mut state, Message::EscapePressed);
    assert!(state.confirm.is_none() && state.installs.is_empty());

    let starts = |effects: &[AppEffect]| {
        let is_start = |effect: &&AppEffect| {
            matches!(effect, AppEffect::InstallOffer { slug, rebuild: Some(TO_VARIABLE), .. }
                if slug == "fixed")
        };
        effects.iter().filter(is_start).count()
    };
    apply_message(&mut state, Message::AskRebuild(TO_VARIABLE));
    let effects = apply_message(&mut state, Message::AcceptConfirm);
    assert_eq!(starts(&effects), 1);
    // Once is enough.
    apply_message(&mut state, Message::AskRebuild(TO_VARIABLE));
    assert!(state.confirm.is_none());

    let finished = |end| Message::InstallFinished {
        slug: "fixed".into(),
        end,
    };
    apply_message(&mut state, finished(InstallEnd::Failed("offline".into())));
    let effects = apply_message(&mut state, Message::RetryInstall("fixed".into()));
    assert_eq!(starts(&effects), 1, "still a switch, not a new install");
    let outcome = InstallOutcome {
        installed_files: 1,
        rebuilt: Some((
            TO_VARIABLE,
            RebuildReport {
                written: 1,
                removed: 2,
                has_wanted_format: true,
                ..Default::default()
            },
        )),
        ..Default::default()
    };
    apply_message(&mut state, finished(InstallEnd::Done(outcome.clone())));
    let toast = state.toast.take().unwrap();
    assert_eq!(toast.message, "FIXED is installed as a variable font now.");
    assert!(!toast.is_warning);

    // What did not work is not hidden.
    let mut partly = outcome;
    let report = &mut partly.rebuilt.as_mut().unwrap().1;
    report.not_removed = Some(("fixed-Bold.ttf".into(), "file is in use".into()));
    assert!(partly.needs_attention());
    let summary = partly.summary("FIXED", "fixed", |_| String::new());
    assert!(summary.ends_with(
        "The old file fixed-Bold.ttf could not be moved to the Recycle Bin: file is in use"
    ));
}

#[test]
fn a_source_that_is_turned_off_offers_nothing() {
    let mut state = workspace();
    apply_message(&mut state, Message::OpenDrawer("local:fixed".into()));
    apply_message(&mut state, Message::ToggleProvider("fontshare".into()));
    let choices: Vec<_> = state.rebuild_choices().iter().map(|(c, _)| *c).collect();
    assert_eq!(choices, [Rebuild::Again(FormatPreference::StaticPreferred)]);
    state.online_families.clear();
    assert!(state.rebuild_choices().is_empty());
    assert_eq!(
        apply_message(&mut state, Message::AskRebuild(TO_VARIABLE)),
        []
    );
    assert!(state.confirm.is_none());
}

fn compared(state: &AppState, slug: &str) -> CompareFontItem {
    let mut items = state.compare_items.iter();
    items.find(|item| item.slug == slug).unwrap().clone()
}

fn change(state: &mut AppState, slug: &str, change: CompareChange) -> Vec<AppEffect> {
    let card_id = compared(state, slug).card_id;
    apply_message(state, Message::ChangeCompared { card_id, change })
}

fn file_name(font: &PreviewFont) -> String {
    match font {
        PreviewFont::Local { path, .. } => path.file_name().unwrap().to_str().unwrap().into(),
        PreviewFont::Online(url) => url.clone(),
    }
}

#[test]
fn compared_fonts_have_a_style_weight_and_tracking_of_their_own() {
    let mut state = workspace();
    for slug in ["fixed", "fluid"] {
        apply_message(
            &mut state,
            Message::ToggleCompareFont(format!("local:{slug}")),
        );
    }
    apply_message(&mut state, Message::OpenCompareModal);

    // Only the changed font is rendered again, with exactly what was chosen.
    let rendered = |effects: &[AppEffect]| {
        let [
            AppEffect::RenderCompareSpecimen {
                font,
                variations,
                letter_spacing_em,
                ..
            },
        ] = effects
        else {
            panic!("{effects:?}");
        };
        (file_name(font), variations.clone(), *letter_spacing_em)
    };
    let bold = compared(&state, "fixed")
        .styles
        .iter()
        .position(|s| s.weight == 700);
    let bold = CompareChange::Style(bold.unwrap());
    let effects = change(&mut state, "fixed", bold);
    assert_eq!(rendered(&effects), ("fixed-Bold.ttf".into(), vec![], 0.0));
    let effects = change(&mut state, "fixed", CompareChange::LetterSpacing(0.1));
    assert_eq!(rendered(&effects), ("fixed-Bold.ttf".into(), vec![], 0.1));
    let effects = change(&mut state, "fluid", CompareChange::Weight(5000.0));
    let heaviest = vec![("wght".to_string(), 900.0)];
    let expected = ("fluid-Regular.ttf".to_string(), heaviest, 0.0);
    assert_eq!(rendered(&effects), expected);
    // Only the variable font has a weight to choose.
    assert!(compared(&state, "fixed").weight_slider().is_none());

    // Everything stays in the other mode and when the library is reloaded.
    apply_message(&mut state, Message::SetComparePairingMode(true));
    let mut snap = snapshot(&state);
    for files in snap.local_files_by_family.values_mut() {
        files[0].size += 1;
    }
    reload(&mut state, snap);
    let fixed = compared(&state, "fixed");
    assert_eq!(file_name(&fixed.font), "fixed-Bold.ttf");
    assert_eq!(fixed.letter_spacing_em, 0.1);
    assert_eq!(
        compared(&state, "fluid").weight_slider().unwrap().value,
        900.0
    );

    // As a pair, each text belongs to one font.
    let effects = apply_message(&mut state, Message::CompareHeadingTextChanged("Hi".into()));
    assert_eq!(rendered(&effects).0, "fixed-Bold.ttf");
    let effects = apply_message(&mut state, Message::CompareBodyTextChanged("Ho".into()));
    assert_eq!(rendered(&effects).0, "fluid-Regular.ttf");
}

#[test]
fn compared_text_is_as_wide_as_there_is_space_for() {
    let mut state = workspace();
    let resize = |state: &mut AppState, width, height| {
        apply_message(state, Message::WindowResized { width, height })
    };
    let widths = |effects: &[AppEffect]| -> Vec<u32> {
        let width = |effect: &AppEffect| match effect {
            AppEffect::RenderCompareSpecimen { wrap_width_px, .. } => *wrap_width_px,
            _ => None,
        };
        effects.iter().filter_map(width).collect()
    };
    resize(&mut state, 1320, 860);
    apply_message(&mut state, Message::ToggleCompareFont("local:fixed".into()));
    let effects = apply_message(&mut state, Message::OpenCompareModal);
    assert_eq!(widths(&effects), [840]);
    let effects = apply_message(&mut state, Message::ToggleCompareFont("local:fluid".into()));
    assert_eq!(widths(&effects), [384, 384]);
    // Only a window that is smaller than the dialog changes that.
    assert!(widths(&resize(&mut state, 1100, 860)).is_empty());
    assert_eq!(widths(&resize(&mut state, 900, 860)), [330, 330]);
    assert!(widths(&resize(&mut state, 900, 600)).is_empty());

    // The font that is left gets the space of the other one.
    let mut snap = snapshot(&state);
    snap.local_families.remove(0);
    snap.local_files_by_family.remove("fixed");
    let effects = reload(&mut state, snap);
    assert_eq!(widths(&effects), [732]);
}

#[test]
fn a_font_is_compared_the_way_it_looks_in_the_overview() {
    let mut state = workspace();
    apply_message(&mut state, Message::OpenDrawer("local:fixed".into()));
    let bold = overview(&state).styles.iter().position(|s| s.weight == 700);
    apply_message(&mut state, Message::SelectModalStyle(bold.unwrap()));
    apply_message(&mut state, Message::ToggleCompareFont("fixed".into()));
    assert_eq!(file_name(&compared(&state, "fixed").font), "fixed-Bold.ttf");

    apply_message(&mut state, Message::OpenDrawer("local:fluid".into()));
    let (tag, value) = ("wght".to_string(), 650.0);
    apply_message(&mut state, Message::AxisChanged { tag, value });
    apply_message(&mut state, Message::ToggleCompareFont("fluid".into()));
    assert_eq!(
        compared(&state, "fluid").weight_slider().unwrap().value,
        650.0
    );
}

#[test]
fn the_weight_of_a_compared_font_survives_a_change_of_format() {
    let mut state = workspace();
    apply_message(&mut state, Message::ToggleCompareFont("local:fluid".into()));
    change(&mut state, "fluid", CompareChange::Weight(690.0));

    let mut snap = snapshot(&state);
    let files = [
        file("fluid", "Light", 300, false),
        file("fluid", "Bold", 700, false),
        file("fluid", "Black", 900, false),
    ];
    snap.local_files_by_family
        .insert("fluid".into(), files.to_vec());
    snap.local_families[1].axes.clear();
    reload(&mut state, snap);
    let item = compared(&state, "fluid");
    assert_eq!(file_name(&item.font), "fluid-Bold.ttf");
    assert!(item.weight_slider().is_none());

    let snap = snapshot(&state);
    reload(&mut state, snap);
    assert_eq!(
        compared(&state, "fluid").weight_slider().unwrap().value,
        700.0
    );
}

#[test]
fn own_preview_colors_are_typed_picked_swapped_and_reset() {
    let mut state = workspace();
    let theme = state.canvas_colors();
    let saves = |effects: &[AppEffect]| {
        let saves = effects.iter().filter(|e| **e == AppEffect::SaveStateOnly);
        saves.count()
    };
    let panel = |state: &AppState| {
        let panel = state.color_panel.clone().unwrap();
        (panel.text, panel.background)
    };
    apply_message(&mut state, Message::ToggleColorPanel);

    // While typing, a color counts from the sixth digit on.
    let typed = |text: &str| Message::PreviewColorTyped(PreviewInk::Text, text.into());
    for unfinished in ["#", "#00f", "#0000f", "#0000fg", "blue"] {
        assert_eq!(apply_message(&mut state, typed(unfinished)), []);
        assert_eq!(state.canvas_colors(), theme, "{unfinished}");
        assert_eq!(panel(&state).0, unfinished);
    }
    let epoch = state.render_epoch;
    let effects = apply_message(&mut state, typed("0000ff"));
    assert_eq!(saves(&effects), 1);
    assert!(state.render_epoch > epoch);
    assert_eq!(state.canvas_colors(), (BLUE, theme.1));
    // With Enter, the short form is enough.
    let typed = Message::PreviewColorTyped(PreviewInk::Background, "#ff0".into());
    apply_message(&mut state, typed);
    let entered = Message::PreviewColorEntered(PreviewInk::Background);
    apply_message(&mut state, entered);
    assert_eq!(state.canvas_colors(), (BLUE, YELLOW));
    assert_eq!(panel(&state), ("#0000FF".into(), "#FFFF00".into()));

    apply_message(&mut state, Message::ToggleCanvasTheme);
    assert_eq!(state.canvas_colors(), (YELLOW, BLUE));

    // All kinds of previews use them.
    let compare = Message::ToggleCompareFont("local:fixed".into());
    apply_message(&mut state, compare);
    let effects = apply_message(&mut state, Message::OpenCompareModal);
    assert!(effects.iter().any(|effect| matches!(
        effect,
        AppEffect::RenderCompareSpecimen {
            foreground: YELLOW,
            background: BLUE,
            ..
        }
    )));
    let effects = apply_message(&mut state, Message::OpenDrawer("local:fixed".into()));
    assert!(effects.iter().any(|effect| matches!(
        effect,
        AppEffect::RenderDrawerSpecimen {
            foreground: YELLOW,
            background: BLUE,
            ..
        }
    )));

    let effects = apply_message(&mut state, Message::ChoosePreviewColors(None));
    assert_eq!(saves(&effects), 1);
    assert_eq!(state.canvas_colors(), theme);
    assert!(!state.has_preview_colors());
    assert_eq!(
        apply_message(&mut state, Message::ChoosePreviewColors(None)),
        []
    );

    // Colors from another computer that shares the library
    let mut state = workspace();
    let mut snap = snapshot(&state);
    snap.state.preferences.preview_bg = Some(BLUE);
    let epoch = state.render_epoch;
    reload(&mut state, snap);
    assert_eq!(state.canvas_colors(), (theme.0, BLUE));
    assert!(state.render_epoch > epoch);
}

/// The catalogs are loaded, and all of them were up to date.
fn load_catalogs(state: &mut AppState, families: Vec<MergedCatalogFamily>) -> Vec<AppEffect> {
    apply_message(state, Message::CatalogLoaded(Ok(families)));
    let synced = CatalogSyncResult {
        families: Vec::new(),
        attempted: Default::default(),
        failures: Vec::new(),
    };
    apply_message(state, Message::CatalogSynced(Ok(synced)))
}

/// What the catalogs know about the fonts of [`workspace`].
fn known_online(state: &AppState) -> Vec<MergedCatalogFamily> {
    let mut online = state.online_families.clone();
    for family in &mut online {
        family.designer = Some("Ada".into());
        // Not the maker, but the source.
        family.foundry = Some("Google Fonts".into());
        family.alternative_sources[0].homepage_url = Some("https://example.com/google".into());
    }
    online
}

fn lookup(slug: &str) -> DetailsLookup {
    let details = FamilyDetails {
        designer: Some("Ada".into()),
        license: LicenseKind::Ofl,
        source_url: Some("https://example.com/google".into()),
        ..FamilyDetails::default()
    };
    DetailsLookup {
        slug: slug.into(),
        online: Some(("Google Fonts".into(), details)),
    }
}

#[test]
fn missing_details_are_looked_up_once_the_catalogs_are_there() {
    let mut state = workspace();
    let online = known_online(&state);
    let effects = load_catalogs(&mut state, online.clone());
    let expected = AppEffect::FillMissingDetails(vec![lookup("fixed"), lookup("fluid")]);
    assert_eq!(effects, slice::from_ref(&expected));
    // Fonts whose details the user has emptied stay incomplete. They are not tried forever.
    let snap = snapshot(&state);
    assert!(!reload(&mut state, snap).contains(&expected));

    // A font that is complete, one from nowhere, and one that is being edited.
    let mut state = workspace();
    apply_message(&mut state, Message::OpenDrawer("local:fluid".into()));
    apply_message(&mut state, Message::EditDetails);
    let mut snap = snapshot(&state);
    snap.local_families[0].source = Some("inbox".into());
    reload(&mut state, snap);
    assert_eq!(load_catalogs(&mut state, online), []);
    // It gets its turn afterwards.
    apply_message(&mut state, Message::CancelDetails);
    let snap = snapshot(&state);
    let effects = reload(&mut state, snap);
    let expected = AppEffect::FillMissingDetails(vec![lookup("fixed"), lookup("fluid")]);
    assert!(effects.contains(&expected), "{effects:?}");
}

#[test]
fn the_user_can_ask_for_missing_details() {
    let mut state = workspace();
    state.online_families = known_online(&state);
    // Imported fonts are only known by their name.
    state.local_families[0].source = Some("inbox".into());
    apply_message(&mut state, Message::OpenDrawer("local:fixed".into()));
    let effects = apply_message(&mut state, Message::RediscoverDetails);
    let [AppEffect::RediscoverDetails(asked)] = &effects[..] else {
        panic!("{effects:?}");
    };
    assert_eq!(asked.slug, "fixed");
    assert_eq!(asked.online.as_ref().unwrap().0, "Fontshare");
    assert_eq!(apply_message(&mut state, Message::RediscoverDetails), []);

    let answer = |result| Message::DetailsRediscovered {
        slug: "fixed".into(),
        result,
    };
    let mut snap = snapshot(&state);
    snap.sequence = state.library_sequence + 1;
    snap.local_families[0].designer = Some("Ada".into());
    let found = Rediscovery {
        snapshot: Some(Box::new(snap)),
        notice: "Added designer from Fontshare.".into(),
    };
    apply_message(&mut state, answer(Ok(found.clone())));
    assert_eq!(overview(&state).designer.as_deref(), Some("Ada"));
    let toast = state.toast.take().unwrap();
    assert_eq!(toast.message, "Added designer from Fontshare.");
    // An answer nobody waits for any more.
    apply_message(&mut state, answer(Ok(found)));
    assert!(state.toast.is_none());

    // It can be tried again after a problem.
    apply_message(&mut state, Message::RediscoverDetails);
    apply_message(&mut state, answer(Err("The disk is full.".into())));
    assert!(state.toast.take().unwrap().is_warning);
    assert_ne!(apply_message(&mut state, Message::RediscoverDetails), []);
}

#[test]
fn a_download_with_several_fonts_is_found_by_the_start_of_their_names() {
    let mut state = workspace();
    let mut online = known_online(&state);
    online.truncate(1);
    for name in ["FIXED 5 FREE", "FIXEDSYS"] {
        let mut snap = snapshot(&state);
        snap.local_families[0].slug = slugify_family(name);
        snap.local_families[0].name = name.into();
        let files = snap.local_files_by_family.remove("fixed").unwrap();
        let slug = slugify_family(name);
        snap.local_files_by_family.insert(slug.clone(), files);
        reload(&mut state, snap);
        // That is a guess, so it has to be asked for.
        assert_eq!(load_catalogs(&mut state, online.clone()), []);
        state.online_families = online.clone();
        apply_message(&mut state, Message::OpenDrawer(format!("local:{slug}")));
        let effects = apply_message(&mut state, Message::RediscoverDetails);
        let expected = DetailsLookup {
            online: lookup(&slug).online.filter(|_| name == "FIXED 5 FREE"),
            slug,
        };
        assert_eq!(effects, [AppEffect::RediscoverDetails(expected)]);
        state.rediscovering = None;
    }
}

#[test]
fn a_font_without_a_website_can_be_searched_at_its_source() {
    let mut state = workspace();
    let search = |state: &mut AppState, url: Option<&str>, source: &str| {
        state.online_families.clear();
        state.local_families[0].source_url = url.map(String::from);
        state.local_families[0].source = Some(source.into());
        apply_message(state, Message::OpenDrawer("local:fixed".into()));
        state.provider_search()
    };
    let google = (
        "Google Fonts".to_string(),
        "https://fonts.google.com/?query=FIXED".to_string(),
    );
    assert_eq!(
        search(&mut state, None, "google_fonts"),
        Some(google.clone())
    );
    let license = Some("https://scripts.sil.org/OFL");
    assert_eq!(search(&mut state, license, "google_fonts"), Some(google));
    let website = Some("https://example.com/fixed");
    assert_eq!(search(&mut state, website, "google_fonts"), None);
    assert_eq!(search(&mut state, None, "inbox"), None);
    // The license is better than nothing.
    assert_eq!(search(&mut state, license, "inbox"), None);
    assert_eq!(overview(&state).source_url.as_deref(), license);
}

#[test]
fn installed_fonts_are_checked_for_updates_once_after_the_start() {
    let mut state = workspace();
    let mut online = state.online_families.clone();
    // Google Fonts has no variable `fluid` here, so it can't update the one that is installed.
    online[0].primary_source.version = Some("3".into());
    load_catalogs(&mut state, online.clone());
    let effects = apply_message(&mut state, Message::ToggleUpdateChecks);
    let [
        AppEffect::SaveStateOnly,
        AppEffect::CheckAllForUpdates(fonts),
    ] = &effects[..]
    else {
        panic!("{effects:?}");
    };
    let slugs: Vec<_> = fonts.iter().map(|font| font.slug.as_str()).collect();
    assert_eq!(slugs, ["fixed"]);
    assert_eq!(fonts[0].offer.provider, ProviderKind::GoogleFonts);
    assert!(fonts[0].installed_at.is_some());
    let is_check = |effect: &AppEffect| matches!(effect, AppEffect::CheckAllForUpdates(_));
    let snap = snapshot(&state);
    assert!(!reload(&mut state, snap).iter().any(is_check));

    // Sources the user has switched off are left alone.
    let mut state = workspace();
    let google = Message::ToggleProvider("google_fonts".into());
    apply_message(&mut state, google);
    load_catalogs(&mut state, online);
    let effects = apply_message(&mut state, Message::ToggleUpdateChecks);
    assert!(!effects.iter().any(is_check));
}

fn with_updates(state: &AppState, slugs: &[&str]) -> LibrarySnapshot {
    let mut snap = snapshot(state);
    let updates = slugs.iter().map(|slug| (slug.to_string(), "v2".into()));
    snap.font_updates = updates.collect();
    snap
}

#[test]
fn new_versions_are_installed_in_place_of_the_old_ones() {
    let mut state = workspace();
    let mut online = state.online_families.clone();
    online[1].alternative_sources[0].is_variable = true;
    load_catalogs(&mut state, online);
    let outdated = |state: &AppState| {
        let fonts = state.outdated_fonts();
        fonts.iter().map(|f| f.slug.clone()).collect::<Vec<_>>()
    };
    assert!(outdated(&state).is_empty());
    let snap = with_updates(&state, &["fixed", "fluid"]);
    reload(&mut state, snap);
    assert_eq!(outdated(&state), ["fixed", "fluid"]);

    let effects = apply_message(&mut state, Message::UpdateAllFonts);
    let updates: Vec<_> = effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::InstallOffer {
                slug,
                offer,
                rebuild,
                ..
            } => Some((slug.as_str(), offer.provider.as_str(), rebuild.unwrap())),
            _ => None,
        })
        .collect();
    let update = |format| Rebuild::Update(format);
    let expected = [
        (
            "fixed",
            "google_fonts",
            update(FormatPreference::StaticPreferred),
        ),
        (
            "fluid",
            "google_fonts",
            update(FormatPreference::VariablePreferred),
        ),
    ];
    assert_eq!(updates, expected);
    // They are on their way, so nothing is offered twice.
    assert!(outdated(&state).is_empty());
    let snap = with_updates(&state, &["fluid"]);
    reload(&mut state, snap);
    let report = RebuildReport {
        written: 2,
        has_wanted_format: true,
        ..RebuildReport::default()
    };
    let outcome = InstallOutcome {
        installed_files: 2,
        rebuilt: Some((update(FormatPreference::StaticPreferred), report)),
        ..InstallOutcome::default()
    };
    let end = InstallEnd::Done(outcome);
    let slug = "fixed".to_string();
    apply_message(&mut state, Message::InstallFinished { slug, end });
    let toast = state.toast.take().unwrap();
    assert_eq!(toast.message, "Updated FIXED (2 files).");
    // A cancelled update is offered again.
    let slug = "fluid".to_string();
    let end = InstallEnd::Cancelled;
    apply_message(&mut state, Message::InstallFinished { slug, end });
    assert_eq!(outdated(&state), ["fluid"]);

    // The note stays closed until there is something new.
    apply_message(&mut state, Message::DismissUpdates);
    let snap = with_updates(&state, &["fluid"]);
    reload(&mut state, snap);
    assert!(state.updates_dismissed);
    let snap = with_updates(&state, &["fixed", "fluid"]);
    reload(&mut state, snap);
    assert!(!state.updates_dismissed);
}

#[test]
fn the_user_can_check_a_single_font() {
    let mut state = workspace();
    apply_message(&mut state, Message::OpenDrawer("local:fixed".into()));
    let ask = |state: &mut AppState| {
        let effects = apply_message(state, Message::CheckForUpdate);
        assert!(matches!(&effects[..], [AppEffect::CheckForUpdate(font)] if font.slug == "fixed"));
        assert_eq!(apply_message(state, Message::CheckForUpdate), []);
    };
    let mut answer = |status, words: &str, is_warning| {
        ask(&mut state);
        let found = matches!(status, UpdateStatus::Available(_));
        let snapshot = found.then(|| {
            let mut snap = with_updates(&state, &["fixed"]);
            snap.sequence = state.library_sequence + 1;
            Box::new(snap)
        });
        let result = Ok(UpdateCheck { snapshot, status });
        let slug = "fixed".to_string();
        apply_message(&mut state, Message::UpdateChecked { slug, result });
        let toast = state.toast.take().unwrap();
        assert!(toast.message.contains(words), "{}", toast.message);
        assert_eq!(toast.is_warning, is_warning);
    };
    let id = || "v2".to_string();
    answer(UpdateStatus::UpToDate(id()), "is up to date", false);
    answer(UpdateStatus::CannotTell(id()), "doesn't say", false);
    let offline = UpdateStatus::Failed("no connection".into());
    answer(offline, "no connection", true);
    answer(UpdateStatus::Available(id()), "new version", false);
    assert_eq!(state.font_updates["fixed"], "v2");
}

#[test]
fn a_linked_font_is_updated_from_the_font_it_is_linked_to() {
    let mut state = workspace();
    state.catalog_status = LoadStatus::Done;
    let mut snap = snapshot(&state);
    // An online font has the name of this one, but it is linked to another.
    snap.local_families[0].source = Some("fontshare".into());
    snap.local_families[0].source_font = Some("other".into());
    reload(&mut state, snap);
    let mut other = state.online_families[0].clone();
    other.slug = "other".into();
    other.primary_source.download_url = Some("https://example.com/other.zip".into());
    state.online_families.push(other);

    apply_message(&mut state, Message::OpenDrawer("local:fixed".into()));
    let effects = apply_message(&mut state, Message::CheckForUpdate);
    let [AppEffect::CheckForUpdate(font)] = &effects[..] else {
        panic!("{effects:?}");
    };
    assert_eq!(font.slug, "fixed");
    let url = font.offer.download_url.as_deref();
    assert_eq!(url, Some("https://example.com/other.zip"));
    let (_, offer) = state.rebuild_choices()[0];
    assert_eq!(offer.download_url.as_deref(), url);
}

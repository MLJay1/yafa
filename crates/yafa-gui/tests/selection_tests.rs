//! Selecting cards like files in a file manager, and what can be done to all of them at once.

use std::collections::BTreeSet;
use std::path::PathBuf;

use iced::Point;
use iced::keyboard::key::{Named, NativeCode, Physical};
use iced::keyboard::{Key, Modifiers};
use yafa_core::{
    ActiveSelection, FamilyCollision, FamilySummary, FontFormat, FontStyle, GridLayout,
    IndexedFontFile, LicenseKind, PreviewAlignment, YafaPaths,
};
use yafa_gui::shortcuts::KeyPress;
use yafa_gui::{
    AppEffect, AppState, BatchAction, ConfirmAction, Double, DoubleKind, Fix, MenuEntry, Message,
    NavView, PendingCollision, ToastNotice, apply_message,
};
use yafa_os::{Removal, SystemFontEntry, SystemFontOrigin};
use yafa_sources::{FontSourceOffer, LocalStatus, MergedCatalogFamily, ProviderKind};

fn local(slug: &str) -> FamilySummary {
    FamilySummary {
        slug: slug.into(),
        name: slug.to_uppercase(),
        designer: None,
        foundry: None,
        source: None,
        source_font: None,
        source_url: None,
        license: LicenseKind::Ofl,
        license_text_file: None,
        is_variable: false,
        style_count: 1,
        tags: BTreeSet::new(),
        axes: Vec::new(),
        updated_at: 0,
        scripts: Default::default(),
        notes: None,
    }
}

fn online(slug: &str) -> MergedCatalogFamily {
    MergedCatalogFamily {
        id: slug.into(),
        slug: slug.into(),
        name: slug.to_uppercase(),
        designer: None,
        foundry: None,
        license: LicenseKind::Ofl,
        is_variable: false,
        axes: Vec::new(),
        tags: BTreeSet::new(),
        tag_weights: Default::default(),
        primary_source: FontSourceOffer {
            provider: ProviderKind::Fontshare,
            provider_font_id: slug.into(),
            license: LicenseKind::Ofl,
            license_url: None,
            homepage_url: None,
            is_variable: false,
            download_url: Some(format!("https://example.com/{slug}.zip")),
            version: None,
            preview_font_url: None,
            styles: Vec::new(),
            missing_charsets: Vec::new(),
        },
        alternative_sources: Vec::new(),
        local_status: LocalStatus::NotInstalled,
        popularity_score: None,
        date_added: None,
        scripts: Default::default(),
    }
}

/// Installed: a, b, c, d and e, of which b is active. Online: the same and twenty more.
fn workspace() -> AppState {
    let paths = YafaPaths::from_roots(PathBuf::from("/tmp/YafaFonts"), PathBuf::from("/tmp/cache"));
    let mut state = AppState::workspace(paths);
    let installed = ["a", "b", "c", "d", "e"];
    state.local_families = installed.map(local).to_vec();
    for slug in installed {
        let file = PathBuf::from(format!("/tmp/YafaFonts/library/{slug}/{slug}.ttf"));
        state.local_preview_files.insert(slug.into(), file);
    }
    state.online_families = installed.map(online).to_vec();
    let more = (0..20).map(|n| online(&format!("online-{n:02}")));
    state.online_families.extend(more);
    apply_message(&mut state, Message::ToggleFamilyActive("b".into()));
    state.rebuild_filtered_cards();
    state
}

fn press(state: &mut AppState, slug: &str, modifiers: Modifiers) -> Vec<AppEffect> {
    apply_message(state, Message::ModifiersChanged(modifiers));
    apply_message(state, Message::CardPressed(id_of(state, slug)))
}

fn id_of(state: &AppState, slug: &str) -> String {
    let cards = state.filtered_cards();
    let card = cards.iter().find(|card| card.slug == slug);
    card.unwrap_or_else(|| panic!("{slug} is on display"))
        .id
        .clone()
}

fn selected(state: &AppState) -> Vec<String> {
    let cards = state.filtered_cards().iter();
    cards
        .filter(|card| state.is_selected(&card.id))
        .map(|card| card.slug.clone())
        .collect()
}

const NONE: Modifiers = Modifiers::empty();
const CTRL: Modifiers = Modifiers::COMMAND;
const SHIFT: Modifiers = Modifiers::SHIFT;

#[test]
fn clicks_select_like_in_a_file_manager() {
    let mut state = workspace();

    // A plain click highlights a card and does nothing else.
    assert_eq!(press(&mut state, "b", NONE), []);
    assert_eq!(selected(&state), ["b"]);
    assert!(state.drawer.is_none() && state.active_preview.is_none());
    press(&mut state, "b", NONE);
    assert_eq!(selected(&state), ["b"]);
    press(&mut state, "c", NONE);
    assert_eq!(selected(&state), ["c"]);

    // Ctrl adds and takes away.
    press(&mut state, "a", CTRL);
    press(&mut state, "e", CTRL);
    assert_eq!(selected(&state), ["a", "c", "e"]);
    press(&mut state, "c", CTRL);
    assert_eq!(selected(&state), ["a", "e"]);

    // Shift selects from the last card clicked without it, in both directions.
    press(&mut state, "d", NONE);
    press(&mut state, "b", SHIFT);
    assert_eq!(selected(&state), ["b", "c", "d"]);
    press(&mut state, "e", SHIFT);
    assert_eq!(selected(&state), ["d", "e"]);

    // Both together add a range.
    press(&mut state, "a", CTRL);
    press(&mut state, "b", SHIFT | CTRL);
    assert_eq!(selected(&state), ["a", "b", "d", "e"]);

    apply_message(&mut state, Message::ModifiersChanged(NONE));
    apply_message(&mut state, Message::EscapePressed);
    assert!(selected(&state).is_empty());
    apply_message(&mut state, Message::SelectAllCards);
    assert_eq!(selected(&state).len(), 5);
    apply_message(&mut state, Message::ClearSelection);
    assert!(selected(&state).is_empty());

    // Without a card to start from, Shift is a plain click.
    press(&mut state, "c", SHIFT);
    assert_eq!(selected(&state), ["c"]);
}

#[test]
fn arrow_keys_move_and_extend_the_selection() {
    let mut state = workspace();
    apply_message(&mut state, Message::SetLayout(GridLayout::List));
    press(&mut state, "b", NONE);
    apply_message(&mut state, Message::FocusMove { dx: 0, dy: 1 });
    assert_eq!(selected(&state), ["c"]);
    apply_message(&mut state, Message::ModifiersChanged(SHIFT));
    apply_message(&mut state, Message::FocusMove { dx: 0, dy: 1 });
    apply_message(&mut state, Message::FocusMove { dx: 0, dy: 1 });
    assert_eq!(selected(&state), ["c", "d", "e"]);
    apply_message(&mut state, Message::FocusMove { dx: 0, dy: -1 });
    assert_eq!(selected(&state), ["c", "d"]);
}

#[test]
fn a_double_click_opens_the_overview_unless_cards_are_being_picked() {
    let mut state = workspace();
    let id = id_of(&state, "a");
    apply_message(&mut state, Message::ModifiersChanged(CTRL));
    apply_message(&mut state, Message::CardDoubleClicked(id.clone()));
    assert!(state.drawer.is_none());
    apply_message(&mut state, Message::ModifiersChanged(NONE));
    apply_message(&mut state, Message::CardDoubleClicked(id));
    assert_eq!(state.drawer.unwrap().slug, "a");
}

#[test]
fn only_cards_on_display_stay_selected() {
    let mut state = workspace();
    apply_message(&mut state, Message::SelectAllCards);
    apply_message(&mut state, Message::SearchChanged("a".into()));
    let shown: Vec<_> = state
        .filtered_cards()
        .iter()
        .map(|c| c.slug.clone())
        .collect();
    assert!(shown.len() < 5);
    assert_eq!(selected(&state), shown);
    // What was hidden is not selected again, or an action would hit fonts unexpectedly.
    apply_message(&mut state, Message::ClearSearch);
    assert_eq!(selected(&state), shown);

    apply_message(&mut state, Message::SelectView(NavView::BrowseOnline));
    assert!(state.selected_cards.is_empty());
}

#[test]
fn batch_actions_change_all_selected_fonts_with_a_single_save() {
    let mut state = workspace();
    press(&mut state, "a", NONE);
    press(&mut state, "c", SHIFT);

    let effects = apply_message(&mut state, Message::Batch(BatchAction::Activate));
    let saves = effects
        .iter()
        .filter(|e| **e == AppEffect::SaveAndSyncActive);
    assert_eq!(saves.count(), 1);
    let active: Vec<_> = state.yafa_state.active.keys().collect();
    assert_eq!(active, ["a", "b", "c"]);
    assert_eq!(state.toast.as_ref().unwrap().message, "Activated 2 fonts.");
    assert_eq!(
        selected(&state),
        ["a", "b", "c"],
        "the next action can follow"
    );

    // Nothing left to do, nothing to save.
    assert_eq!(
        apply_message(&mut state, Message::Batch(BatchAction::Activate)),
        []
    );
    apply_message(&mut state, Message::Batch(BatchAction::Deactivate));
    assert!(state.yafa_state.active.is_empty());

    apply_message(&mut state, Message::Batch(BatchAction::SetFavorite(true)));
    assert_eq!(state.yafa_state.favorites.len(), 3);
    apply_message(&mut state, Message::Batch(BatchAction::SetFavorite(false)));
    assert!(state.yafa_state.favorites.is_empty());

    let add = BatchAction::AddToCollection("Work".into());
    let effects = apply_message(&mut state, Message::Batch(add));
    assert!(effects.contains(&AppEffect::SaveStateOnly));
    assert_eq!(state.yafa_state.collections["Work"].len(), 3);

    let effects = apply_message(&mut state, Message::Batch(BatchAction::Export));
    assert_eq!(
        effects,
        [AppEffect::ExportFamiliesDialog {
            title: "Selected fonts".into(),
            families: BTreeSet::from(["a".into(), "b".into(), "c".into()]),
            default_filename: "selected-fonts.zip".into(),
        }]
    );
}

#[test]
fn compared_fonts_start_at_the_same_size() {
    let mut state = workspace();
    press(&mut state, "a", NONE);
    press(&mut state, "c", SHIFT);
    apply_message(&mut state, Message::Batch(BatchAction::Compare));
    assert!(state.show_compare);
    let sizes = |state: &AppState| -> Vec<f32> {
        let items = state.compare_items.iter();
        items.map(|item| item.size_px).collect()
    };
    assert_eq!(sizes(&state), [34.0; 3]);
    apply_message(&mut state, Message::SetComparePairingMode(true));
    assert_eq!(sizes(&state), [42.0, 18.0, 18.0]);
}

#[test]
fn a_new_collection_opens_with_its_name_being_edited() {
    let mut state = workspace();
    state.yafa_state.add_to_collection("New collection", "e");
    press(&mut state, "a", NONE);
    press(&mut state, "b", CTRL);
    let effects = apply_message(&mut state, Message::Batch(BatchAction::AddToNewCollection));
    assert!(effects.contains(&AppEffect::FocusRenameInput));
    assert_eq!(state.yafa_state.collections["New collection"].len(), 1);
    assert_eq!(
        state.selected_collection.as_deref(),
        Some("New collection 2")
    );
    assert_eq!(state.filtered_cards().len(), 2);

    apply_message(
        &mut state,
        Message::RenameCollectionInputChanged("Mine".into()),
    );
    apply_message(&mut state, Message::ConfirmRenameCollection);
    assert_eq!(state.yafa_state.collections["Mine"].len(), 2);

    // Fonts taken out of the collection on display leave it, and the selection.
    press(&mut state, "a", NONE);
    let remove = BatchAction::RemoveFromCollection("Mine".into());
    apply_message(&mut state, Message::Batch(remove));
    assert_eq!(state.filtered_cards().len(), 1);
    assert!(state.selected_cards.is_empty());
}

#[test]
fn uninstalling_and_large_installs_have_to_be_confirmed() {
    let mut state = workspace();
    press(&mut state, "a", NONE);
    press(&mut state, "b", SHIFT);
    let effects = apply_message(&mut state, Message::DeletePressed);
    assert_eq!(effects, [AppEffect::Unfocus], "nothing is deleted yet");
    let families = ["a", "b"].map(|slug| (slug.to_string(), slug.to_uppercase()));
    assert_eq!(
        state.confirm,
        Some(ConfirmAction::Uninstall(families.to_vec()))
    );
    apply_message(&mut state, Message::EscapePressed);
    assert_eq!(state.confirm, None);
    assert_eq!(selected(&state), ["a", "b"]);

    apply_message(&mut state, Message::DeletePressed);
    let effects = apply_message(&mut state, Message::AcceptConfirm);
    assert_eq!(
        effects,
        [AppEffect::UninstallFamilies(vec!["a".into(), "b".into()])]
    );

    // Installed fonts are left out.
    apply_message(&mut state, Message::SelectView(NavView::BrowseOnline));
    apply_message(&mut state, Message::SelectAllCards);
    assert_eq!(selected(&state).len(), 25);
    let effects = apply_message(&mut state, Message::Batch(BatchAction::Install));
    assert_eq!(effects, [AppEffect::Unfocus]);
    assert!(state.installs.is_empty());
    let Some(ConfirmAction::Install(fonts)) = &state.confirm else {
        panic!("20 downloads are not started without asking");
    };
    assert_eq!(fonts.len(), 20);
    apply_message(&mut state, Message::AcceptConfirm);
    assert_eq!(state.installs.len(), 20);

    // A few fonts are installed right away, but none twice.
    let mut state = workspace();
    apply_message(&mut state, Message::SelectView(NavView::BrowseOnline));
    press(&mut state, "online-00", NONE);
    press(&mut state, "online-02", SHIFT);
    apply_message(&mut state, Message::Batch(BatchAction::Install));
    assert_eq!((state.installs.len(), state.confirm.is_none()), (3, true));
    let again = apply_message(&mut state, Message::Batch(BatchAction::Install));
    assert_eq!((again, state.installs.len()), (Vec::new(), 3));
}

#[test]
fn enter_presses_the_chosen_button_and_the_question_can_be_turned_off() {
    let mut state = workspace();
    press(&mut state, "a", NONE);
    let key = |state: &mut AppState, named| {
        let key = Key::Named(named);
        let press = KeyPress {
            modified_key: key.clone(),
            key,
            physical_key: Physical::Unidentified(NativeCode::Unidentified),
            modifiers: NONE,
        };
        apply_message(state, Message::KeyPressed(press))
    };
    let uninstalls_a = |effects: &[AppEffect]| {
        effects.contains(&AppEffect::UninstallFamilies(vec!["a".to_string()]))
    };
    // Enter after going to "Cancel" keeps the font. The next question starts anew.
    apply_message(&mut state, Message::DeletePressed);
    key(&mut state, Named::ArrowLeft);
    assert!(key(&mut state, Named::Enter).is_empty());
    assert_eq!(state.confirm, None);

    // Also over the overview, whose text fields must not keep the keyboard.
    let id = id_of(&state, "a");
    apply_message(&mut state, Message::OpenDrawer(id));
    let ask = Message::AskUninstallFamily {
        slug: "a".into(),
        name: "A".into(),
    };
    let effects = apply_message(&mut state, ask.clone());
    assert_eq!(effects, [AppEffect::Unfocus]);
    assert!(uninstalls_a(&key(&mut state, Named::Enter)));

    apply_message(&mut state, Message::ToggleConfirmUninstall);
    assert!(uninstalls_a(&apply_message(&mut state, ask)));
    assert_eq!(state.confirm, None);
}

#[test]
fn a_duplicate_is_resolved_after_asking_and_can_be_undone() {
    let mut state = workspace();
    state.yafa_state.set_family_active("a", true);
    let (kept, unneeded) = ("a.ttf".to_string(), "a-old.ttf".to_string());
    let files = [&kept, &unneeded].map(|name| IndexedFontFile {
        rel_path: format!("a/{name}"),
        family_slug: "a".into(),
        filename: name.clone(),
        size: 1,
        mtime_secs: 0,
        mtime_nanos: 0,
        sha256: name.clone(),
        format: FontFormat::Ttf,
        subfamily: "Regular".into(),
        full_name: None,
        postscript_name: None,
        weight: 400,
        width: 100.0,
        style: FontStyle::Normal,
        is_variable: false,
        axes: Vec::new(),
        scripts: Default::default(),
    });
    state.local_files_by_family.insert("a".into(), files.into());
    let double = Double {
        slug: "a".into(),
        name: "A".into(),
        kind: DoubleKind::TwiceInLibrary,
        styles: vec!["Regular".into()],
        fix: Fix::TurnOff(vec![unneeded]),
    };
    let before = state.yafa_state.active.clone();
    begin(&mut state);
    apply_message(&mut state, Message::FindDoubles);
    apply_message(&mut state, Message::DoublesFound(vec![double.clone()]));
    apply_message(&mut state, Message::ShowDouble(Box::new(double.clone())));
    assert_eq!(state.drawer.as_ref().unwrap().slug, "a");

    apply_message(&mut state, Message::ResolveDouble(Box::new(double)));
    assert_eq!(state.yafa_state.active, before);
    let effects = apply_message(&mut state, Message::AcceptConfirm);
    assert!(effects.contains(&AppEffect::SaveAndSyncActive));
    let only_kept = ActiveSelection::files([kept]);
    assert_eq!(state.yafa_state.active["a"], only_kept);
    assert_eq!(state.shown_double, None);
    apply_message(&mut state, Message::TriggerUndo);
    assert_eq!(state.yafa_state.active, before);
}

#[test]
fn nothing_can_be_changed_while_the_library_is_on_hold() {
    let mut state = workspace();
    apply_message(&mut state, Message::SelectAllCards);
    state.library_problem = Some(yafa_core::LibraryProblem::StateUnreadable {
        path: PathBuf::from("/tmp/YafaFonts/yafa.toml"),
        reason: "broken".into(),
    });
    let before = state.yafa_state.clone();
    for action in [
        BatchAction::Activate,
        BatchAction::SetFavorite(true),
        BatchAction::AddToNewCollection,
        BatchAction::Uninstall,
    ] {
        assert_eq!(apply_message(&mut state, Message::Batch(action)), []);
    }
    apply_message(&mut state, Message::DeletePressed);
    assert_eq!(state.yafa_state, before);
    assert_eq!(state.confirm, None);
}

#[test]
fn editing_in_previews_can_be_turned_off() {
    let mut state = workspace();
    assert!(state.yafa_state.preferences.edit_previews);
    let a = id_of(&state, "a");
    let effects = apply_message(&mut state, Message::ActivateCardPreview(a.clone()));
    assert!(effects.contains(&AppEffect::FocusCardPreviewInput));
    assert_eq!(state.active_preview.as_ref().unwrap().card_id, a);
    assert_eq!(selected(&state), ["a"]);

    // Selecting another card ends editing.
    press(&mut state, "b", NONE);
    assert!(state.active_preview.is_none());

    // A preview clicked with Ctrl or Shift is part of the selection.
    apply_message(&mut state, Message::ModifiersChanged(CTRL));
    apply_message(&mut state, Message::ActivateCardPreview(a.clone()));
    assert!(state.active_preview.is_none());
    assert_eq!(selected(&state), ["a", "b"]);
    apply_message(&mut state, Message::ModifiersChanged(NONE));

    apply_message(&mut state, Message::ActivateCardPreview(a.clone()));
    let effects = apply_message(&mut state, Message::ToggleEditPreviews);
    assert!(effects.contains(&AppEffect::SaveStateOnly));
    assert!(state.active_preview.is_none());
    apply_message(&mut state, Message::ActivateCardPreview(a));
    assert!(state.active_preview.is_none());
    assert_eq!(selected(&state), ["a"]);
}

#[test]
fn previews_are_left_aligned_until_changed() {
    let mut state = workspace();
    let alignment = |state: &AppState| state.yafa_state.preferences.preview_alignment;
    assert_eq!(alignment(&state), PreviewAlignment::Left);
    let center = Message::SetPreviewAlignment(PreviewAlignment::Center);
    assert_eq!(
        apply_message(&mut state, center.clone()),
        [AppEffect::SaveStateOnly]
    );
    assert_eq!(alignment(&state), PreviewAlignment::Center);
    assert_eq!(apply_message(&mut state, center), []);
}

#[test]
fn another_library_starts_without_anything_of_the_previous_one() {
    let mut state = workspace();
    state.yafa_state.favorites.insert("a".into());
    apply_message(&mut state, Message::SelectAllCards);
    let new_root = PathBuf::from("/tmp/Other");
    let pick = Message::NewLibraryFolderPicked(Some(new_root.clone()));
    let effects = apply_message(&mut state, pick);
    assert_eq!(effects, [AppEffect::BootstrapLibrary(new_root)]);
    assert!(state.yafa_state.favorites.is_empty());
    assert!(state.selected_cards.is_empty());
}

#[test]
fn a_library_is_not_left_while_fonts_are_being_installed() {
    let mut state = workspace();
    apply_message(&mut state, Message::SelectView(NavView::BrowseOnline));
    let install = Message::InstallOnlineFamily("online-00".into());
    apply_message(&mut state, install);
    let pick = Message::NewLibraryFolderPicked(Some(PathBuf::from("/tmp/Other")));
    assert_eq!(apply_message(&mut state, pick), []);
    assert!(state.toast.as_ref().unwrap().is_warning);
    assert_eq!(state.local_families.len(), 5);
}

#[test]
fn only_inbox_files_are_remembered_when_their_question_is_dismissed() {
    let mut state = workspace();
    let pending = |source: &str, settle_in_place| PendingCollision {
        collision: FamilyCollision {
            family_slug: "a".into(),
            incoming_source: PathBuf::from(source),
            target_path: PathBuf::from("/tmp/YafaFonts/library/a/a.ttf"),
            incoming_sha256: "1".into(),
            existing_sha256: "2".into(),
        },
        settle_in_place,
    };
    state.pending_collisions = vec![
        pending("/tmp/YafaFonts/inbox/a.ttf", true),
        pending("/tmp/Downloads/a.ttf", false),
    ];
    apply_message(&mut state, Message::DismissCollisions);
    assert!(state.pending_collisions.is_empty());
    let snoozed: Vec<_> = state.snoozed_collisions.iter().collect();
    assert_eq!(snoozed, [&PathBuf::from("/tmp/YafaFonts/inbox/a.ttf")]);
}

#[test]
fn a_toast_only_expires_if_it_is_still_the_same() {
    let mut state = workspace();
    let first = ToastNotice::info("first");
    state.toast = Some(ToastNotice::info("second"));
    apply_message(&mut state, Message::ToastExpired(first));
    assert!(state.toast.is_some());
    apply_message(
        &mut state,
        Message::ToastExpired(ToastNotice::info("second")),
    );
    assert!(state.toast.is_none());
}

#[test]
fn several_fonts_are_tagged_at_once() {
    let mut state = AppState::workspace(YafaPaths::from_roots("C:/lib".into(), "C:/c".into()));
    state.local_families = vec![local("a"), local("b"), local("c")];
    state.online_families = vec![online("d")];
    state.rebuild_filtered_cards();
    let batch = |state: &mut AppState, action| apply_message(state, Message::Batch(action));
    let tags = |state: &AppState, tag: &str| -> String {
        let tagged = state.yafa_state.custom_tags.iter();
        let tagged = tagged.filter(|(_, tags)| tags.contains(tag));
        tagged.map(|(slug, _)| slug.as_str()).collect()
    };

    apply_message(&mut state, Message::SelectAllCards);
    let opened = apply_message(&mut state, Message::ToggleBatchTags);
    assert_eq!(opened, [AppEffect::FocusBatchTagInput]);
    apply_message(&mut state, Message::BatchTagInputChanged("Client A".into()));
    let effects = batch(&mut state, BatchAction::AddTag("Client A".into()));
    assert!(effects.contains(&AppEffect::SaveStateOnly));
    assert_eq!(tags(&state, "client-a"), "abc");
    assert_eq!(state.batch_tag_input.as_deref(), Some(""));
    assert_eq!(state.filter_options.custom_tags, [("client-a".into(), 3)]);
    assert!(batch(&mut state, BatchAction::AddTag("  ".into())).is_empty());

    // The index knows the tag as well by now.
    for family in &mut state.local_families {
        family.tags.insert("client-a".into());
    }
    batch(&mut state, BatchAction::RemoveTag("client-a".into()));
    assert_eq!(tags(&state, "client-a"), "");
    assert!(state.filtered_cards().iter().all(|c| c.tags.is_empty()));

    // Fonts that are not installed can be tagged and found by it, too.
    apply_message(&mut state, Message::SelectView(NavView::BrowseOnline));
    assert_eq!(state.batch_tag_input, None);
    apply_message(&mut state, Message::SelectAllCards);
    batch(&mut state, BatchAction::AddTag("later".into()));
    apply_message(&mut state, Message::ToggleTag("later".into()));
    assert_eq!(state.filtered_cards().len(), 1);
}

/// Opens the menu with a right click.
fn right_click(state: &mut AppState, slug: &str) -> Vec<String> {
    let id = id_of(state, slug);
    apply_message(state, Message::RightPressed(Point::new(400.0, 300.0)));
    apply_message(state, Message::CardRightPressed(id));
    labels(state)
}

fn labels(state: &AppState) -> Vec<String> {
    let label = |entry| match entry {
        MenuEntry::Title(label) | MenuEntry::Action(label, _) | MenuEntry::Danger(label, _) => {
            label
        }
        MenuEntry::Note(note) => format!("({note})"),
        MenuEntry::Collections => "Collections".into(),
        MenuEntry::Line => "-".into(),
    };
    state
        .context_menu_entries()
        .into_iter()
        .map(label)
        .collect()
}

/// Chooses an entry of the open menu.
fn choose(state: &mut AppState, label: &str) -> Vec<AppEffect> {
    let message = state
        .context_menu_entries()
        .into_iter()
        .find_map(|entry| match entry {
            MenuEntry::Action(name, message) | MenuEntry::Danger(name, message) => {
                (name == label).then_some(message)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("{label} is in the menu"));
    let effects = apply_message(state, Message::MenuChosen(Box::new(message)));
    assert!(labels(state).is_empty(), "the menu closes");
    effects
}

#[test]
fn the_menu_fits_the_font_it_is_about() {
    let mut state = workspace();
    let menu = right_click(&mut state, "a");
    let rest = [
        "-",
        "Favorite",
        "Collections",
        "Add to Compare",
        "-",
        "Reveal in Folder",
        "Uninstall…",
    ];
    assert_eq!(menu[..2], ["View Family", "Activate"]);
    assert_eq!(menu[2..], rest);
    assert_eq!(selected(&state), ["a"]);
    assert_eq!(right_click(&mut state, "b")[1], "Deactivate");
    assert_eq!(selected(&state), ["b"], "it moves on to the other font");

    let effects = choose(&mut state, "Deactivate");
    assert!(effects.contains(&AppEffect::SaveAndSyncActive));
    right_click(&mut state, "b");
    choose(&mut state, "Uninstall…");
    assert!(matches!(&state.confirm, Some(ConfirmAction::Uninstall(fonts)) if fonts.len() == 1));
    apply_message(&mut state, Message::CancelConfirm);

    // Online fonts are installed, once.
    apply_message(&mut state, Message::SelectView(NavView::BrowseOnline));
    let menu = right_click(&mut state, "online-03");
    let expected = [
        "View Family",
        "Install",
        "-",
        "Favorite",
        "Collections",
        "Add to Compare",
    ];
    assert_eq!(menu, expected);
    let effects = choose(&mut state, "Install");
    assert!(matches!(&effects[..], [AppEffect::InstallOffer { slug, .. }] if slug == "online-03"));
    assert_eq!(right_click(&mut state, "online-03")[1], "(Installing…)");
    assert_eq!(right_click(&mut state, "a")[1], "Activate");

    // System fonts can be copied, unless they are in the library.
    let entry = |name: &str| system_font(name, &format!("C:/Fonts/{name}.ttf"), Removal::Never);
    let fonts = vec![entry("A"), entry("Other")];
    apply_message(&mut state, Message::SystemFontsScanned(fonts));
    apply_message(&mut state, Message::SelectView(NavView::System));
    assert_eq!(right_click(&mut state, "a")[1], "(In My Library)");
    let menu = right_click(&mut state, "other");
    assert_eq!(menu[1], "Copy to My Library");
    assert_eq!(menu.last().unwrap(), "Reveal in Folder");
    let effects = choose(&mut state, "Copy to My Library");
    assert!(
        matches!(&effects[..], [AppEffect::CopySystemFamily { name, .. }] if name == "Other"),
        "{effects:?}"
    );
    assert_eq!(right_click(&mut state, "other")[1], "(Copying…)");
    let effects = choose(&mut state, "Reveal in Folder");
    assert_eq!(
        effects,
        [AppEffect::RevealFolder("C:/Fonts/Other.ttf".into())]
    );
}

fn system_font(name: &str, path: &str, removal: Removal) -> SystemFontEntry {
    SystemFontEntry {
        family_name: name.into(),
        subfamily_name: "Regular".into(),
        designer: None,
        foundry: None,
        format: FontFormat::Ttf,
        path: path.into(),
        face_index: 0,
        is_variable: false,
        axes: Vec::new(),
        weight: 400,
        style: FontStyle::Normal,
        origin: SystemFontOrigin::UserInstalled,
        removal,
        scripts: Default::default(),
    }
}

#[test]
fn fonts_of_windows_are_not_moved_to_the_library() {
    let mut state = workspace();
    let fonts = vec![
        system_font("Mine", "C:/Users/me/Mine.ttf", Removal::Allowed),
        system_font("Mine", "C:/Windows/Fonts/Mine.ttf", Removal::Never),
        system_font("Theirs", "C:/Windows/Fonts/Theirs.ttf", Removal::Never),
    ];
    let known = fonts[2..].to_vec();
    apply_message(&mut state, Message::SystemFontsScanned(known));
    assert!(state.toast.is_none(), "the first list has no news");
    apply_message(&mut state, Message::SystemFontsScanned(fonts));
    let toast = state.toast.clone().unwrap();
    assert_eq!(toast.movable, [("mine".to_string(), "Mine".to_string())]);
    apply_message(&mut state, Message::SelectView(NavView::System));
    assert!(!right_click(&mut state, "theirs").contains(&"Move to My Library…".to_string()));
    apply_message(&mut state, Message::SelectAllCards);
    right_click(&mut state, "theirs");
    choose(&mut state, "Move 1 to My Library…");
    let effects = apply_message(&mut state, Message::AcceptConfirm);
    let [AppEffect::MoveSystemFonts(families)] = &effects[..] else {
        panic!("{effects:?}");
    };
    assert_eq!(families.len(), 1);
    assert_eq!(families[0].slug, "mine");
    assert_eq!(families[0].files, [PathBuf::from("C:/Users/me/Mine.ttf")]);
}

#[test]
fn the_menu_acts_on_the_whole_selection_from_inside_of_it() {
    let mut state = workspace();
    press(&mut state, "a", NONE);
    press(&mut state, "d", SHIFT);
    let menu = right_click(&mut state, "c");
    assert_eq!(
        menu[..3],
        ["4 Fonts Selected", "Activate 3", "Deactivate 1"]
    );
    assert_eq!(selected(&state).len(), 4);
    choose(&mut state, "Activate 3");
    assert_eq!(state.yafa_state.active.len(), 4);

    // Collections: those that have all of the fonts lose them.
    state.yafa_state.add_to_collection("Kit", "a");
    right_click(&mut state, "c");
    let toggle = |state: &mut AppState| {
        let (name, has_all, message) = state.context_menu_collections().remove(0);
        assert_eq!(name, "Kit");
        apply_message(state, Message::MenuChosen(Box::new(message)));
        (has_all, state.yafa_state.collections["Kit"].len())
    };
    assert_eq!(toggle(&mut state), (false, 4));
    right_click(&mut state, "c");
    assert_eq!(toggle(&mut state), (true, 0));

    // Outside of the selection it is about one font, even with Ctrl held.
    apply_message(&mut state, Message::ModifiersChanged(CTRL));
    assert_eq!(right_click(&mut state, "e")[0], "View Family");
    assert_eq!(selected(&state), ["e"]);
    right_click(&mut state, "e");
    toggle(&mut state);
    assert_eq!(
        state.toast.as_ref().unwrap().message,
        "Added E to 'Kit'.",
        "a single font is named"
    );
}

fn key_message(key: Key, modifiers: Modifiers) -> Message {
    Message::KeyPressed(KeyPress {
        modified_key: key.clone(),
        key,
        physical_key: Physical::Unidentified(NativeCode::Unidentified),
        modifiers,
    })
}

#[test]
fn the_menu_closes_when_it_should() {
    let mut state = workspace();
    let scrolled = |offset_y| Message::ViewportScrolled {
        offset_y,
        viewport_height: 600.0,
    };
    let resized = Message::WindowResized {
        width: 1000,
        height: 700,
    };
    for message in [
        Message::EscapePressed,
        Message::CloseContextMenu,
        scrolled(40.0),
        resized,
        Message::RightPressed(Point::ORIGIN),
        Message::SearchChanged("d".into()),
        // Keys must not do something to fonts behind the menu.
        key_message(Key::Named(Named::Delete), NONE),
        key_message(Key::Named(Named::Space), NONE),
        key_message(Key::Named(Named::ArrowDown), NONE),
    ] {
        apply_message(&mut state, Message::ClearSearch);
        assert!(!right_click(&mut state, "a").is_empty());
        apply_message(&mut state, message.clone());
        assert!(labels(&state).is_empty(), "{message:?}");
        assert!(state.confirm.is_none());
        assert_eq!(state.yafa_state.active.len(), 1);
    }
    // A library that is read again doesn't move the fonts.
    apply_message(&mut state, Message::ClearSearch);
    right_click(&mut state, "a");
    let offset = state.scroll_offset_y;
    apply_message(&mut state, scrolled(offset));
    assert!(!labels(&state).is_empty());

    // Nothing is changed while the library can't be saved.
    state.library_loading = true;
    let toggle = Message::ToggleFamilyActive("a".into());
    let effects = apply_message(&mut state, Message::MenuChosen(Box::new(toggle)));
    assert!(effects.is_empty() && state.yafa_state.active.len() == 1);
}

/// Takes what a test has written into the state for the beginning.
fn begin(state: &mut AppState) {
    state.edits.discard(&state.yafa_state);
    state.undo_stack.clear();
    state.rebuild_filtered_cards();
}

fn undo(state: &mut AppState) -> Vec<AppEffect> {
    assert_eq!(
        apply_message(state, Message::UndoPressed),
        [AppEffect::UndoUnlessTyping]
    );
    apply_message(state, Message::UndoLast)
}

#[test]
fn everything_done_to_the_library_can_be_undone_step_by_step() {
    let mut state = workspace();
    state.yafa_state.add_to_collection("Kit", "a");
    state.yafa_state.add_to_collection("Kit", "c");
    begin(&mut state);
    press(&mut state, "a", NONE);
    press(&mut state, "d", SHIFT);
    apply_message(&mut state, Message::ModifiersChanged(NONE));
    // The selection survives most of the steps.
    let batch = |action| vec![Message::Batch(action)];
    let steps = [
        vec![Message::ToggleFamilyActive("a".into())],
        batch(BatchAction::Activate),
        batch(BatchAction::Deactivate),
        vec![Message::SetCollectionActive {
            collection: "Kit".into(),
            active: true,
        }],
        vec![Message::AskDeactivateAll, Message::AcceptConfirm],
        vec![Message::ToggleFavorite("e".into())],
        batch(BatchAction::SetFavorite(true)),
        batch(BatchAction::AddTag("client".into())),
        batch(BatchAction::RemoveTag("client".into())),
        batch(BatchAction::AddToCollection("Kit".into())),
        batch(BatchAction::RemoveFromCollection("Kit".into())),
        vec![Message::ToggleCollectionMembership {
            collection: "Kit".into(),
            slug: "e".into(),
        }],
        vec![
            Message::SelectCollection(Some("Kit".into())),
            Message::StartRenameCollection("Kit".into()),
            Message::RenameCollectionInputChanged("Client".into()),
            Message::ConfirmRenameCollection,
        ],
        vec![
            Message::AskDeleteCollection("Client".into()),
            Message::AcceptConfirm,
        ],
        vec![
            Message::NewCollectionInputChanged("New".into()),
            Message::CreateCollection,
        ],
    ];

    let mut before = Vec::new();
    for messages in steps {
        before.push(state.yafa_state.clone());
        for message in messages {
            apply_message(&mut state, message);
        }
        let toast = state.toast.as_ref().map(|toast| toast.message.clone());
        assert_ne!(Some(&state.yafa_state), before.last(), "{toast:?}");
        assert_eq!(state.undo_stack.len(), before.len(), "{toast:?}");
    }
    while let Some(expected) = before.pop() {
        let current = state.yafa_state.clone();
        let effects = undo(&mut state);
        let message = &state.toast.as_ref().unwrap().message;
        assert!(message.starts_with("Undid: "), "{message}");
        assert_eq!(state.yafa_state, expected, "{message}");
        // Fonts are only registered again if that is necessary.
        let is_sync = effects.contains(&AppEffect::SaveAndSyncActive);
        assert_eq!(is_sync, current.active != expected.active, "{message}");
        assert!(is_sync || effects.contains(&AppEffect::SaveStateOnly));
    }
    let effects = undo(&mut state);
    assert!(effects.is_empty());
    let message = &state.toast.as_ref().unwrap().message;
    assert_eq!(message, "There is nothing to undo.");
}

#[test]
fn all_fonts_are_deactivated_after_asking_and_come_back() {
    let mut state = workspace();
    // One font is no reason to ask.
    apply_message(&mut state, Message::AskDeactivateAll);
    assert!(state.confirm.is_none() && state.yafa_state.active.is_empty());
    let toast = state.toast.as_ref().unwrap();
    assert_eq!(toast.message, "Deactivated B.");
    assert!(toast.undo.is_some());
    apply_message(&mut state, Message::TriggerUndo);
    assert_eq!(state.active_local_count(), 1);

    state.yafa_state.set_file_active("a", "a-bold.ttf", true);
    // Not in the library right now, so it is not up to this button.
    state.yafa_state.set_family_active("elsewhere", true);
    begin(&mut state);
    apply_message(&mut state, Message::SelectView(NavView::Active));
    let before = state.yafa_state.active.clone();
    let effects = apply_message(&mut state, Message::AskDeactivateAll);
    assert_eq!(effects, [AppEffect::Unfocus]);
    assert!(state.yafa_state.active == before);
    assert!(matches!(&state.confirm, Some(ConfirmAction::Deactivate(fonts)) if fonts.len() == 2));
    // Ctrl+Z belongs to the question now.
    assert!(apply_message(&mut state, Message::UndoPressed).is_empty());

    let effects = apply_message(&mut state, Message::AcceptConfirm);
    assert!(effects.contains(&AppEffect::SaveAndSyncActive));
    assert_eq!(state.active_local_count(), 0);
    assert_eq!(state.yafa_state.active.len(), 1);
    let effects = undo(&mut state);
    assert!(effects.contains(&AppEffect::SaveAndSyncActive));
    assert_eq!(state.yafa_state.active, before);
    assert_eq!(state.active_local_count(), 2);
}

#[test]
fn undo_remembers_twenty_steps_and_the_toast_its_own() {
    let mut state = workspace();
    for _ in 0..30 {
        apply_message(&mut state, Message::ToggleFavorite("a".into()));
    }
    assert_eq!(state.undo_stack.len(), 20);

    // The button takes back what the toast says, even if more has happened since.
    apply_message(&mut state, Message::AskDeactivateAll);
    apply_message(&mut state, Message::ToggleFavorite("c".into()));
    apply_message(&mut state, Message::TriggerUndo);
    assert!(state.yafa_state.active.contains_key("b"));
    assert!(state.yafa_state.favorites.contains("c"));
    // The button has done it, so Ctrl+Z goes on with the step after it.
    undo(&mut state);
    assert!(!state.yafa_state.favorites.contains("c"));

    // Another library has nothing to do with it.
    apply_message(
        &mut state,
        Message::NewLibraryFolderPicked(Some("/tmp/Other".into())),
    );
    assert!(state.undo_stack.is_empty());
}

#[test]
fn a_tag_that_is_undone_leaves_the_index_as_well() {
    let mut state = workspace();
    press(&mut state, "a", NONE);
    let tag = Message::Batch(BatchAction::AddTag("client".into()));
    apply_message(&mut state, tag);
    // The library has been read again since.
    state.local_families[0].tags.insert("client".into());
    undo(&mut state);
    assert!(state.local_families[0].tags.is_empty());
    assert!(state.filtered_cards()[0].tags.is_empty());
}

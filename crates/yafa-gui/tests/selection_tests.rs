//! Selecting cards like files in a file manager, and what can be done to all of them at once.

use std::collections::BTreeSet;
use std::path::PathBuf;

use iced::keyboard::Modifiers;
use yafa_core::{FamilyCollision, FamilySummary, LicenseKind, PreviewAlignment, YafaPaths};
use yafa_gui::{
    AppEffect, AppState, BatchAction, ConfirmAction, Message, NavView, PendingCollision,
    ToastNotice, apply_message,
};
use yafa_sources::{FontSourceOffer, LocalStatus, MergedCatalogFamily, ProviderKind};

fn local(slug: &str) -> FamilySummary {
    FamilySummary {
        slug: slug.into(),
        name: slug.to_uppercase(),
        designer: None,
        foundry: None,
        source: None,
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
    apply_message(&mut state, Message::SetCompactList(true));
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
    assert_eq!(apply_message(&mut state, Message::DeletePressed), []);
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
    assert_eq!(effects, []);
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

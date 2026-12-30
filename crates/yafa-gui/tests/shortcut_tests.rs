//! Shortcuts do what the user has chosen for them, but only where that makes sense.

use std::path::PathBuf;

use iced::keyboard::key::{Named, NativeCode, Physical};
use iced::keyboard::{Key, Modifiers};
use yafa_core::{FamilySummary, GridLayout, LicenseKind, YafaPaths};
use yafa_gui::shortcuts::{KeyPress, ShortcutAction, ShortcutEdit};
use yafa_gui::{AppEffect, AppState, Message, NavView, OverviewMode, SettingsPage, apply_message};

const NONE: Modifiers = Modifiers::empty();
const CTRL: Modifiers = Modifiers::COMMAND;

fn workspace() -> AppState {
    let paths = YafaPaths::from_roots(PathBuf::from("/tmp/YafaFonts"), PathBuf::from("/tmp/cache"));
    AppState::workspace(paths)
}

/// With the overview of an installed font.
fn overview() -> AppState {
    let mut state = workspace();
    state.local_families = vec![FamilySummary {
        slug: "lato".into(),
        name: "Lato".into(),
        designer: None,
        foundry: None,
        source: None,
        source_font: None,
        source_url: None,
        license: LicenseKind::Ofl,
        license_text_file: None,
        notes: None,
        is_variable: false,
        style_count: 1,
        tags: Default::default(),
        axes: Vec::new(),
        scripts: Default::default(),
        updated_at: 0,
    }];
    apply_message(&mut state, Message::SelectView(NavView::MyLibrary));
    apply_message(&mut state, Message::OpenDrawer("local:lato".into()));
    assert!(state.drawer.is_some());
    state
}

fn press(state: &mut AppState, key: Key, modifiers: Modifiers) -> Vec<AppEffect> {
    let press = KeyPress {
        modified_key: key.clone(),
        key,
        physical_key: Physical::Unidentified(NativeCode::Unidentified),
        modifiers,
    };
    apply_message(state, Message::KeyPressed(press))
}

fn letter(state: &mut AppState, letter: &str, modifiers: Modifiers) -> Vec<AppEffect> {
    press(state, Key::Character(letter.into()), modifiers)
}

/// The settings with the list of shortcuts.
fn settings() -> AppState {
    let mut state = workspace();
    apply_message(&mut state, Message::EditShortcuts);
    assert!(state.show_settings);
    assert_eq!(state.settings_page, SettingsPage::Shortcuts);
    state
}

fn keys(state: &AppState, action: ShortcutAction) -> String {
    state.shortcuts.describe(action)
}

fn custom(state: &AppState) -> Vec<(&str, &str)> {
    let custom = &state.yafa_state.preferences.shortcuts;
    custom
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect()
}

#[test]
fn a_new_shortcut_works_and_is_shown_and_saved_at_once() {
    let mut state = settings();
    let list = ShortcutAction::ToggleList;
    assert_eq!(state.shortcut(list).as_deref(), Some("Ctrl+Shift+C"));
    apply_message(&mut state, Message::EditShortcut(list));
    // While waiting for the keys, they do nothing else.
    let effects = letter(&mut state, "k", CTRL);
    assert_eq!(effects, [AppEffect::SaveStateOnly]);
    assert_eq!(state.shortcut_edit, None);
    assert_eq!(state.shortcut(list).as_deref(), Some("Ctrl+K"));
    assert_eq!(custom(&state), [("toggle_list", "Ctrl+K")]);

    apply_message(&mut state, Message::EscapePressed);
    letter(&mut state, "c", CTRL | Modifiers::SHIFT);
    assert_eq!(
        state.layout(),
        GridLayout::TwoColumns,
        "the old one is gone"
    );
    letter(&mut state, "k", CTRL);
    assert_eq!(state.layout(), GridLayout::List);

    // The next start, or another computer.
    let mut other = workspace();
    other.yafa_state = state.yafa_state.clone();
    apply_message(&mut other, Message::Noop);
    assert_eq!(keys(&other, list), "Ctrl+K");
}

#[test]
fn recording_can_be_cancelled_and_refuses_impossible_keys() {
    let mut state = settings();
    let undo = ShortcutAction::Undo;
    apply_message(&mut state, Message::EditShortcut(undo));
    press(&mut state, Key::Named(Named::Shift), Modifiers::SHIFT);
    let impossible = |state: &AppState| {
        matches!(
            state.shortcut_edit,
            Some(ShortcutEdit::Recording {
                is_impossible: true,
                ..
            })
        )
    };
    assert!(!impossible(&state), "Shift alone is the beginning of one");
    press(&mut state, Key::Named(Named::ArrowUp), CTRL);
    assert!(impossible(&state));

    // Escape first ends that, then closes the settings.
    press(&mut state, Key::Named(Named::Escape), NONE);
    assert_eq!(state.shortcut_edit, None);
    assert!(state.show_settings);
    press(&mut state, Key::Named(Named::Escape), NONE);
    assert!(!state.show_settings);
    assert!(custom(&state).is_empty());

    // Nothing waits for keys behind another page or a closed dialog.
    for leave in [
        Message::ToggleSettings,
        Message::ShowSettingsPage(SettingsPage::Appearance),
    ] {
        let mut state = settings();
        apply_message(&mut state, Message::EditShortcut(undo));
        apply_message(&mut state, leave.clone());
        assert_eq!(state.shortcut_edit, None, "{leave:?}");
    }
}

#[test]
fn a_shortcut_in_use_is_swapped_or_taken() {
    let (undo, search) = (ShortcutAction::Undo, ShortcutAction::FocusSearch);
    let conflict = || {
        let mut state = settings();
        apply_message(&mut state, Message::EditShortcut(undo));
        assert!(letter(&mut state, "f", CTRL).is_empty(), "it asks first");
        assert!(matches!(
            state.shortcut_edit,
            Some(ShortcutEdit::Conflict { other, .. }) if other == search
        ));
        assert_eq!(keys(&state, undo), "Ctrl+Z");
        state
    };
    let mut state = conflict();
    let swap = Message::ResolveShortcutConflict { swap: true };
    assert_eq!(apply_message(&mut state, swap), [AppEffect::SaveStateOnly]);
    assert_eq!(keys(&state, undo), "Ctrl+F");
    assert_eq!(keys(&state, search), "Ctrl+Z");

    // The default of one belongs to the other one now, so this asks as well.
    apply_message(&mut state, Message::ResetShortcut(undo));
    assert!(matches!(
        state.shortcut_edit,
        Some(ShortcutEdit::Conflict { .. })
    ));
    apply_message(&mut state, Message::ResolveShortcutConflict { swap: true });
    assert!(custom(&state).is_empty(), "both are back to normal");

    let mut state = conflict();
    apply_message(&mut state, Message::ResolveShortcutConflict { swap: false });
    assert_eq!(keys(&state, undo), "Ctrl+F");
    assert_eq!(state.shortcut(search), None);
    apply_message(&mut state, Message::EscapePressed);
    letter(&mut state, "z", CTRL);
    assert_eq!(keys(&state, search), "", "and it stays without one");

    let mut state = conflict();
    apply_message(&mut state, Message::CancelShortcutEdit);
    assert!(custom(&state).is_empty() && state.shortcut_edit.is_none());

    // The same keys again are no conflict.
    apply_message(&mut state, Message::EditShortcut(undo));
    letter(&mut state, "z", CTRL);
    assert!(custom(&state).is_empty() && state.shortcut_edit.is_none());
}

#[test]
fn shortcuts_go_back_to_their_defaults_one_by_one_or_all_at_once() {
    let mut state = settings();
    let refresh = ShortcutAction::RefreshCatalog;
    for (action, key) in [(refresh, "u"), (ShortcutAction::ImportFonts, "o")] {
        apply_message(&mut state, Message::EditShortcut(action));
        letter(&mut state, key, CTRL);
    }
    assert_eq!(keys(&state, refresh), "Ctrl+U");
    apply_message(&mut state, Message::ResetShortcut(refresh));
    assert_eq!(keys(&state, refresh), "Ctrl+R or F5");
    assert_eq!(custom(&state), [("import_fonts", "Ctrl+O")]);

    // Nothing brings the shortcuts back, so this asks first.
    assert!(apply_message(&mut state, Message::ResetAllShortcuts).is_empty());
    assert_eq!(state.shortcut_edit, Some(ShortcutEdit::ConfirmReset));
    assert_eq!(custom(&state).len(), 1);
    apply_message(&mut state, Message::EscapePressed);
    assert_eq!(state.shortcut_edit, None);
    apply_message(&mut state, Message::ResetAllShortcuts);
    let effects = apply_message(&mut state, Message::ResetAllShortcuts);
    assert_eq!(effects, [AppEffect::SaveStateOnly]);
    assert!(custom(&state).is_empty());
}

#[test]
fn shortcuts_dont_reach_what_is_behind_a_dialog() {
    let mut state = workspace();
    // Whatever had the focus must not swallow keys, or write into a field nobody sees.
    let effects = letter(&mut state, "?", NONE);
    assert_eq!(effects, [AppEffect::Unfocus]);
    assert!(state.show_shortcuts);
    for key in ["a", "f", "i", "r"] {
        assert!(letter(&mut state, key, CTRL).is_empty(), "{key}");
    }
    let layout = state.layout();
    letter(&mut state, "c", CTRL | Modifiers::SHIFT);
    letter(&mut state, ",", CTRL);
    assert_eq!(state.layout(), layout);
    assert!(!state.show_settings);
    letter(&mut state, "?", NONE);
    assert!(!state.show_shortcuts);

    // The same keys open and close the settings.
    letter(&mut state, ",", CTRL);
    assert!(state.show_settings);
    // Over the settings the overview only leads back to them.
    press(&mut state, Key::Named(Named::F1), NONE);
    assert!(state.show_shortcuts && state.show_settings);
    press(&mut state, Key::Named(Named::Escape), NONE);
    assert!(!state.show_shortcuts && state.show_settings);
    letter(&mut state, ",", CTRL);
    assert!(!state.show_settings);
}

#[test]
fn shortcuts_are_not_changed_while_the_library_cant_be_saved() {
    let mut state = settings();
    state.library_loading = true;
    apply_message(&mut state, Message::EditShortcut(ShortcutAction::Undo));
    assert!(letter(&mut state, "k", CTRL).is_empty());
    assert_eq!(keys(&state, ShortcutAction::Undo), "Ctrl+Z");
    assert!(state.status_banner.is_some());
}

#[test]
fn ctrl_tab_goes_through_the_tabs_of_what_is_in_front() {
    let back = CTRL | Modifiers::SHIFT;
    let tab = |state: &mut AppState, modifiers| press(state, Key::Named(Named::Tab), modifiers);
    let view = |state: &AppState| (!state.favorites_only).then_some(state.active_view);
    let views = [
        Some(NavView::BrowseOnline),
        Some(NavView::MyLibrary),
        Some(NavView::Active),
        Some(NavView::System),
        None,
    ];
    let mut state = workspace();
    apply_message(&mut state, Message::SelectView(NavView::BrowseOnline));
    for expected in views.iter().cycle().skip(1).take(5) {
        tab(&mut state, CTRL);
        assert_eq!(view(&state), *expected);
    }
    for expected in views.iter().rev() {
        tab(&mut state, back);
        assert_eq!(view(&state), *expected);
    }
    // Tab alone and with Alt belongs to others.
    for modifiers in [NONE, Modifiers::SHIFT, CTRL | Modifiers::ALT] {
        assert!(tab(&mut state, modifiers).is_empty());
        assert_eq!(view(&state), views[0]);
    }

    // The overview, but not while its details are edited or behind other dialogs.
    let mut state = overview();
    let mode = |state: &AppState| state.drawer.as_ref().unwrap().mode;
    tab(&mut state, CTRL);
    assert_eq!(mode(&state), OverviewMode::Paragraph);
    tab(&mut state, back);
    tab(&mut state, back);
    assert_eq!(mode(&state), OverviewMode::Waterfall);
    apply_message(&mut state, Message::ToggleShortcuts);
    tab(&mut state, CTRL);
    apply_message(&mut state, Message::ToggleShortcuts);
    // Only installed fonts have details to edit.
    state.drawer.as_mut().unwrap().is_installed = true;
    apply_message(&mut state, Message::EditDetails);
    assert!(state.drawer.as_ref().unwrap().editor.is_some());
    tab(&mut state, CTRL);
    assert_eq!(mode(&state), OverviewMode::Waterfall);

    // The settings, whatever is behind them.
    let mut state = settings();
    tab(&mut state, CTRL);
    tab(&mut state, CTRL);
    assert_eq!(state.settings_page, SettingsPage::Appearance);
    tab(&mut state, back);
    tab(&mut state, back);
    assert_eq!(state.settings_page, SettingsPage::Shortcuts);
    assert_eq!(view(&state), Some(workspace().active_view));
    // While a shortcut is recorded, it is a key like any other, and can't be one.
    apply_message(&mut state, Message::EditShortcut(ShortcutAction::Undo));
    tab(&mut state, CTRL);
    assert_eq!(state.settings_page, SettingsPage::Shortcuts);
    assert!(state.shortcut_edit.is_some());
}

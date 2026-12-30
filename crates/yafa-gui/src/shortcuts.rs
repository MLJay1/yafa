//! Which keys do what. The user can change all of them except for Escape, Ctrl+Tab and the arrow
//! keys.

use std::collections::BTreeMap;
use std::fmt;

use iced::keyboard::key::{Named, Physical};
use iced::keyboard::{Key, Modifiers};

use crate::state::{AppEffect, AppState, Message, NavView, OverviewMode, Screen, SettingsPage};

/// Something a shortcut does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutAction {
    FocusSearch,
    OpenOverview,
    SelectAll,
    ToggleActive,
    Uninstall,
    ToggleList,
    ToggleCanvasTheme,
    OpenCompare,
    ImportFonts,
    RefreshCatalog,
    OpenSettings,
    ShowShortcuts,
    Undo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShortcutGroup {
    Navigation,
    Selection,
    Tools,
    Editing,
}

impl ShortcutGroup {
    pub const ALL: [Self; 4] = [
        Self::Navigation,
        Self::Selection,
        Self::Tools,
        Self::Editing,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Navigation => "Navigation",
            Self::Selection => "Selection & grid",
            Self::Tools => "Views & tools",
            Self::Editing => "Editing",
        }
    }
}

impl ShortcutAction {
    pub const ALL: [Self; 13] = [
        Self::FocusSearch,
        Self::OpenOverview,
        Self::SelectAll,
        Self::ToggleActive,
        Self::Uninstall,
        Self::ToggleList,
        Self::ToggleCanvasTheme,
        Self::OpenCompare,
        Self::ImportFonts,
        Self::RefreshCatalog,
        Self::OpenSettings,
        Self::ShowShortcuts,
        Self::Undo,
    ];

    /// Its name in `yafa.toml`.
    pub fn id(self) -> &'static str {
        match self {
            Self::FocusSearch => "focus_search",
            Self::OpenOverview => "open_overview",
            Self::SelectAll => "select_all",
            Self::ToggleActive => "toggle_active",
            Self::Uninstall => "uninstall",
            Self::ToggleList => "toggle_list",
            Self::ToggleCanvasTheme => "toggle_canvas_theme",
            Self::OpenCompare => "open_compare",
            Self::ImportFonts => "import_fonts",
            Self::RefreshCatalog => "refresh_catalog",
            Self::OpenSettings => "open_settings",
            Self::ShowShortcuts => "show_shortcuts",
            Self::Undo => "undo",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::FocusSearch => "Search fonts",
            Self::OpenOverview => "Open the selected font",
            Self::SelectAll => "Select all fonts",
            Self::ToggleActive => "Activate or deactivate",
            Self::Uninstall => "Uninstall selected fonts",
            Self::ToggleList => "Switch between list and columns",
            Self::ToggleCanvasTheme => "Light or dark previews",
            Self::OpenCompare => "Open or close Compare",
            Self::ImportFonts => "Import fonts",
            Self::RefreshCatalog => "Look for new and changed fonts",
            Self::OpenSettings => "Open or close Settings",
            Self::ShowShortcuts => "Show this overview of shortcuts",
            Self::Undo => "Undo the last change",
        }
    }

    pub(crate) fn group(self) -> ShortcutGroup {
        match self {
            Self::FocusSearch | Self::OpenOverview => ShortcutGroup::Navigation,
            Self::SelectAll | Self::ToggleActive | Self::Uninstall => ShortcutGroup::Selection,
            Self::ToggleList
            | Self::ToggleCanvasTheme
            | Self::OpenCompare
            | Self::ImportFonts
            | Self::RefreshCatalog
            | Self::OpenSettings
            | Self::ShowShortcuts => ShortcutGroup::Tools,
            Self::Undo => ShortcutGroup::Editing,
        }
    }

    /// What it has as long as the user doesn't change it. The first one is shown in tooltips.
    fn defaults(self) -> Vec<KeyCombo> {
        let combos = match self {
            Self::FocusSearch => "Ctrl+F",
            Self::OpenOverview => "Enter",
            Self::SelectAll => "Ctrl+A",
            Self::ToggleActive => "Space",
            Self::Uninstall => "Delete",
            Self::ToggleList => "Ctrl+Shift+C",
            Self::ToggleCanvasTheme => "Ctrl+Shift+L",
            Self::OpenCompare => "Ctrl+Shift+M",
            Self::ImportFonts => "Ctrl+I",
            Self::RefreshCatalog => "Ctrl+R or F5",
            Self::OpenSettings => "Ctrl+,",
            Self::ShowShortcuts => "? or F1",
            Self::Undo => "Ctrl+Z",
        };
        parse_combos(combos).unwrap_or_default()
    }
}

/// A key that no text field has used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyPress {
    pub key: Key,
    /// The same with Shift and the like, such as `?` instead of `/`.
    pub modified_key: Key,
    pub physical_key: Physical,
    pub modifiers: Modifiers,
}

/// Keys without a character of their own that can be used for shortcuts.
const NAMED_KEYS: [(Named, &str); 21] = [
    (Named::Space, "Space"),
    (Named::Enter, "Enter"),
    (Named::Delete, "Delete"),
    (Named::Backspace, "Backspace"),
    (Named::Insert, "Insert"),
    (Named::Home, "Home"),
    (Named::End, "End"),
    (Named::PageUp, "PageUp"),
    (Named::PageDown, "PageDown"),
    (Named::F1, "F1"),
    (Named::F2, "F2"),
    (Named::F3, "F3"),
    (Named::F4, "F4"),
    (Named::F5, "F5"),
    (Named::F6, "F6"),
    (Named::F7, "F7"),
    (Named::F8, "F8"),
    (Named::F9, "F9"),
    (Named::F10, "F10"),
    (Named::F11, "F11"),
    (Named::F12, "F12"),
];

/// A key together with the ones held down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyCombo {
    ctrl: bool,
    alt: bool,
    shift: bool,
    /// One of [`NAMED_KEYS`] or an uppercase character.
    key: String,
}

impl KeyCombo {
    /// `None` for keys that can't be a shortcut.
    pub fn of(press: &KeyPress) -> Option<Self> {
        let modifiers = press.modifiers;
        // These belong to the system.
        let is_reserved = if cfg!(target_os = "macos") {
            modifiers.control()
        } else {
            modifiers.logo()
        };
        if is_reserved {
            return None;
        }
        let mut shift = modifiers.shift();
        let key = match &press.key {
            Key::Named(named) => {
                let mut keys = NAMED_KEYS.iter();
                keys.find(|(key, _)| key == named)?.1.to_string()
            }
            Key::Character(_) => match &press.modified_key {
                // Where a symbol is depends on the keyboard. For `?` it is Shift with `/` or `ß`.
                Key::Character(symbol) if shift && is_symbol(symbol) => {
                    shift = false;
                    symbol.to_string()
                }
                _ => uppercase(press.key.to_latin(press.physical_key)?),
            },
            Key::Unidentified => return None,
        };
        Some(Self {
            ctrl: modifiers.command(),
            alt: modifiers.alt(),
            shift,
            key,
        })
    }

    pub fn parse(text: &str) -> Option<Self> {
        let mut rest = text.trim();
        let (mut ctrl, mut alt, mut shift) = (false, false, false);
        while let Some((modifier, key)) = rest.split_once('+')
            && !key.is_empty()
        {
            match modifier.trim().to_ascii_lowercase().as_str() {
                "ctrl" => ctrl = true,
                "alt" => alt = true,
                "shift" => shift = true,
                // Such as the key `+` itself.
                _ => break,
            }
            rest = key.trim_start();
        }
        let mut characters = rest.chars();
        let key = match (characters.next(), characters.next()) {
            (Some(key), None) if !key.is_whitespace() && !key.is_control() => uppercase(key),
            _ => {
                let mut keys = NAMED_KEYS.iter();
                keys.find(|(_, name)| name.eq_ignore_ascii_case(rest))?
                    .1
                    .to_string()
            }
        };
        Some(Self {
            ctrl,
            alt,
            shift,
            key,
        })
    }
}

/// Ctrl+Tab, with or without Shift. Text fields have no use for it.
pub(crate) fn is_tab_switch(key: &Key, modifiers: Modifiers) -> bool {
    *key == Key::Named(Named::Tab) && modifiers.command() && !modifiers.alt()
}

/// The one after or before `current`. The first follows the last.
fn neighbor<T: Copy + PartialEq>(all: &[T], current: T, backwards: bool) -> T {
    let position = all.iter().position(|item| *item == current).unwrap_or(0);
    let step = if backwards { all.len() - 1 } else { 1 };
    all[(position + step) % all.len()]
}

fn is_modifier(key: &Key) -> bool {
    use Named::{Alt, AltGraph, CapsLock, Control, Hyper, Meta, Shift, Super};
    matches!(
        key,
        Key::Named(Shift | Control | Alt | AltGraph | Super | Meta | Hyper | CapsLock)
    )
}

fn is_symbol(text: &str) -> bool {
    let mut characters = text.chars();
    let first = characters.next();
    characters.next().is_none()
        && first.is_some_and(|c| !c.is_alphanumeric() && !c.is_whitespace() && !c.is_control())
}

/// Leaves characters alone that would become more than one, like `ß`.
fn uppercase(character: char) -> String {
    let mut upper = character.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(upper), None) => upper.to_string(),
        _ => character.to_string(),
    }
}

impl fmt::Display for KeyCombo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (is_held, name) in [
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
        ] {
            if is_held {
                f.write_str(name)?;
            }
        }
        f.write_str(&self.key)
    }
}

const SEPARATOR: &str = " or ";

/// Reads `Ctrl+R or F5`. An empty text stands for no shortcut at all.
fn parse_combos(text: &str) -> Option<Vec<KeyCombo>> {
    if text.trim().is_empty() {
        return Some(Vec::new());
    }
    text.split(SEPARATOR).map(KeyCombo::parse).collect()
}

fn write_combos(combos: &[KeyCombo]) -> String {
    let combos: Vec<_> = combos.iter().map(KeyCombo::to_string).collect();
    combos.join(SEPARATOR)
}

/// The shortcuts in use. No two actions have the same one.
#[derive(Debug, Clone, PartialEq)]
pub struct ShortcutMap {
    /// What it was made from.
    custom: BTreeMap<String, String>,
    /// In the order of [`ShortcutAction::ALL`].
    combos: Vec<Vec<KeyCombo>>,
}

impl Default for ShortcutMap {
    fn default() -> Self {
        Self::new(&BTreeMap::new())
    }
}

impl ShortcutMap {
    /// `custom` is what the user has changed. The file can also be edited by hand, so whatever
    /// makes no sense there is ignored, and the first of two actions with the same shortcut
    /// gets it.
    pub fn new(custom: &BTreeMap<String, String>) -> Self {
        let mut combos = vec![Vec::new(); ShortcutAction::ALL.len()];
        let mut taken: Vec<KeyCombo> = Vec::new();
        let chosen = |action: ShortcutAction| custom.get(action.id()).and_then(|t| parse_combos(t));
        for customized in [true, false] {
            for (action, combos) in ShortcutAction::ALL.into_iter().zip(&mut combos) {
                let wanted = match chosen(action) {
                    Some(wanted) if customized => wanted,
                    None if !customized => action.defaults(),
                    _ => continue,
                };
                for combo in wanted {
                    if !taken.contains(&combo) {
                        taken.push(combo.clone());
                        combos.push(combo);
                    }
                }
            }
        }
        Self {
            custom: custom.clone(),
            combos,
        }
    }

    pub fn combos(&self, action: ShortcutAction) -> &[KeyCombo] {
        &self.combos[action as usize]
    }

    pub fn action_for(&self, combo: &KeyCombo) -> Option<ShortcutAction> {
        ShortcutAction::ALL
            .into_iter()
            .find(|action| self.combos(*action).contains(combo))
    }

    /// Such as `Ctrl+R or F5`.
    pub fn describe(&self, action: ShortcutAction) -> String {
        write_combos(self.combos(action))
    }

    pub fn is_changed(&self, action: ShortcutAction) -> bool {
        self.combos(action) != action.defaults()
    }
}

/// What is going on in the list of shortcuts in the settings.
#[derive(Debug, Clone, PartialEq)]
pub enum ShortcutEdit {
    /// The next key becomes the shortcut.
    Recording {
        action: ShortcutAction,
        /// The last key can't be used.
        is_impossible: bool,
    },
    /// `other` already has one of the new shortcuts.
    Conflict {
        action: ShortcutAction,
        combos: Vec<KeyCombo>,
        other: ShortcutAction,
    },
    ConfirmReset,
}

impl AppState {
    /// The keys for an action, for its tooltip.
    pub fn shortcut(&self, action: ShortcutAction) -> Option<String> {
        self.shortcuts
            .combos(action)
            .first()
            .map(KeyCombo::to_string)
    }

    /// The library brings its own shortcuts, and they can be changed at any time.
    pub(crate) fn follow_shortcuts(&mut self) {
        let custom = &self.yafa_state.preferences.shortcuts;
        if self.shortcuts.custom != *custom {
            self.shortcuts = ShortcutMap::new(custom);
        }
    }

    /// What a key does right now.
    pub(crate) fn message_for_key(&mut self, press: &KeyPress) -> Option<Message> {
        let is_escape = press.key == Key::Named(Named::Escape);
        if let Some(ShortcutEdit::Recording { .. }) = self.shortcut_edit {
            // Shift and the like are only the beginning of a shortcut.
            return (!is_modifier(&press.key)).then(|| {
                if is_escape {
                    Message::CancelShortcutEdit
                } else {
                    Message::ShortcutTyped(KeyCombo::of(press))
                }
            });
        }
        if is_escape {
            return Some(Message::EscapePressed);
        }
        if self.confirm.is_some() {
            match press.key {
                Key::Named(Named::Enter) if press.modifiers.is_empty() => {
                    return Some(match self.is_cancel_chosen {
                        true => Message::CancelConfirm,
                        false => Message::AcceptConfirm,
                    });
                }
                Key::Named(Named::Tab | Named::ArrowLeft | Named::ArrowRight) => {
                    return Some(Message::SwitchConfirmButton);
                }
                _ => {}
            }
        }
        let step = match press.key {
            Key::Named(Named::ArrowLeft) => Some((-1, 0)),
            Key::Named(Named::ArrowRight) => Some((1, 0)),
            Key::Named(Named::ArrowUp) => Some((0, -1)),
            Key::Named(Named::ArrowDown) => Some((0, 1)),
            _ => None,
        };
        let message = match step {
            Some((dx, dy)) => Message::FocusMove { dx, dy },
            None if is_tab_switch(&press.key, press.modifiers) => {
                self.switch_tab(press.modifiers.shift())?
            }
            None => {
                let action = self.shortcuts.action_for(&KeyCombo::of(press)?)?;
                self.message_for_action(action)?
            }
        };
        // The keyboard doesn't reach what is behind an open menu.
        if self.context_menu.take().is_some() {
            return None;
        }
        Some(message)
    }

    /// Opens the next tab of what is in front: a page of the settings, a mode of the overview, or
    /// a view of the sidebar.
    fn switch_tab(&self, backwards: bool) -> Option<Message> {
        let is_blocked = self.screen != Screen::Workspace
            || self.confirm.is_some()
            || !self.pending_collisions.is_empty()
            || self.show_shortcuts
            || self.has_window_open()
            || self.color_panel.is_some();
        if is_blocked {
            return None;
        }
        if self.show_settings {
            let page = neighbor(&SettingsPage::ALL, self.settings_page, backwards);
            return Some(Message::ShowSettingsPage(page));
        }
        if self.show_compare {
            return None;
        }
        if let Some(drawer) = &self.drawer {
            let mode = neighbor(&OverviewMode::ALL, drawer.mode, backwards);
            return drawer
                .editor
                .is_none()
                .then_some(Message::SetModalMode(mode));
        }
        // Favorites are not a view of their own.
        let views = [
            Some(NavView::BrowseOnline),
            Some(NavView::MyLibrary),
            Some(NavView::Active),
            Some(NavView::System),
            None,
        ];
        let current = (!self.favorites_only).then_some(self.active_view);
        Some(match neighbor(&views, current, backwards) {
            Some(view) => Message::SelectView(view),
            None => Message::ToggleFavoritesOnly,
        })
    }

    /// `None` if a dialog is in the way.
    fn message_for_action(&self, action: ShortcutAction) -> Option<Message> {
        if self.screen != Screen::Workspace {
            return None;
        }
        let is_asking = self.confirm.is_some() || !self.pending_collisions.is_empty();
        let is_free = !self.has_modal_open();
        let is_covered =
            self.show_shortcuts || self.has_window_open() || self.color_panel.is_some();
        let when = |is_possible: bool, message| is_possible.then_some(message);
        match action {
            ShortcutAction::FocusSearch => when(is_free, Message::FocusSearchShortcut),
            ShortcutAction::OpenOverview => when(is_free, Message::FocusOpenSelected),
            ShortcutAction::SelectAll => when(is_free, Message::SelectAllCards),
            ShortcutAction::ToggleActive => when(is_free, Message::FocusToggleActive),
            ShortcutAction::Uninstall => when(is_free, Message::DeletePressed),
            ShortcutAction::ToggleList => when(is_free, Message::ToggleList),
            ShortcutAction::ImportFonts => when(is_free, Message::ImportFilesPressed),
            ShortcutAction::RefreshCatalog => when(is_free, Message::RefreshCatalogPressed),
            ShortcutAction::ToggleCanvasTheme => when(!is_asking, Message::ToggleCanvasTheme),
            ShortcutAction::ShowShortcuts => when(!is_asking, Message::ToggleShortcuts),
            ShortcutAction::OpenSettings => when(
                is_free || self.show_settings && !is_asking && !is_covered,
                Message::ToggleSettings,
            ),
            ShortcutAction::OpenCompare if self.show_compare => when(
                !is_asking && !self.show_settings && !is_covered,
                Message::CloseCompareModal,
            ),
            ShortcutAction::OpenCompare => when(is_free, Message::OpenCompareModal),
            // Whether that is possible is decided there.
            ShortcutAction::Undo => Some(Message::UndoPressed),
        }
    }

    /// Opens the settings where the shortcuts can be changed.
    pub(crate) fn edit_shortcuts(&mut self) {
        self.show_shortcuts = false;
        self.show_settings = true;
        self.settings_page = SettingsPage::Shortcuts;
    }

    /// Waits for the new keys, or stops waiting.
    pub(crate) fn edit_shortcut(&mut self, action: ShortcutAction) {
        let is_recording = matches!(
            self.shortcut_edit,
            Some(ShortcutEdit::Recording { action: now, .. }) if now == action
        );
        self.shortcut_edit = (!is_recording).then_some(ShortcutEdit::Recording {
            action,
            is_impossible: false,
        });
    }

    pub(crate) fn shortcut_typed(&mut self, combo: Option<KeyCombo>, effects: &mut Vec<AppEffect>) {
        let Some(ShortcutEdit::Recording {
            action,
            is_impossible,
        }) = &mut self.shortcut_edit
        else {
            return;
        };
        match combo {
            Some(combo) => {
                let action = *action;
                self.change_shortcut(action, vec![combo], effects);
            }
            None => *is_impossible = true,
        }
    }

    pub(crate) fn reset_shortcut(&mut self, action: ShortcutAction, effects: &mut Vec<AppEffect>) {
        self.change_shortcut(action, action.defaults(), effects);
    }

    /// Asks first if another action has one of the shortcuts.
    fn change_shortcut(
        &mut self,
        action: ShortcutAction,
        combos: Vec<KeyCombo>,
        effects: &mut Vec<AppEffect>,
    ) {
        let owners = combos.iter().filter_map(|c| self.shortcuts.action_for(c));
        self.shortcut_edit = owners
            .into_iter()
            .find(|owner| *owner != action)
            .map(|other| ShortcutEdit::Conflict {
                action,
                combos: combos.clone(),
                other,
            });
        if self.shortcut_edit.is_none() {
            self.store_shortcuts([(action, combos)], effects);
        }
    }

    /// Takes the shortcuts from the other action, which gets the old ones instead if `swap`.
    pub(crate) fn resolve_shortcut_conflict(&mut self, swap: bool, effects: &mut Vec<AppEffect>) {
        let Some(ShortcutEdit::Conflict {
            action,
            combos,
            other,
        }) = self.shortcut_edit.take()
        else {
            return;
        };
        let is_left = |combo: &&KeyCombo| !combos.contains(combo);
        let old = self.shortcuts.combos(action).iter().filter(is_left);
        let old: Vec<_> = old.cloned().collect();
        let mut changes = Vec::new();
        for loser in ShortcutAction::ALL {
            let before = self.shortcuts.combos(loser);
            let mut left: Vec<_> = before.iter().filter(is_left).cloned().collect();
            if loser == action || left.len() == before.len() {
                continue;
            }
            if swap && loser == other {
                left.splice(0..0, old.iter().cloned());
            }
            changes.push((loser, left));
        }
        changes.push((action, combos));
        self.store_shortcuts(changes, effects);
    }

    /// The first time this only asks.
    pub(crate) fn reset_all_shortcuts(&mut self, effects: &mut Vec<AppEffect>) {
        if self.shortcut_edit.take() == Some(ShortcutEdit::ConfirmReset) {
            let all = ShortcutAction::ALL.map(|action| (action, action.defaults()));
            self.store_shortcuts(all, effects);
        } else {
            self.shortcut_edit = Some(ShortcutEdit::ConfirmReset);
        }
    }

    fn store_shortcuts(
        &mut self,
        changes: impl IntoIterator<Item = (ShortcutAction, Vec<KeyCombo>)>,
        effects: &mut Vec<AppEffect>,
    ) {
        let custom = &mut self.yafa_state.preferences.shortcuts;
        for (action, combos) in changes {
            if combos == action.defaults() {
                custom.remove(action.id());
            } else {
                custom.insert(action.id().to_string(), write_combos(&combos));
            }
        }
        self.follow_shortcuts();
        effects.push(AppEffect::SaveStateOnly);
    }
}

#[cfg(test)]
mod tests {
    use iced::keyboard::key::{Code, NativeCode};

    use super::*;

    fn press(key: &str, modified: &str, modifiers: Modifiers) -> KeyPress {
        KeyPress {
            key: Key::Character(key.into()),
            modified_key: Key::Character(modified.into()),
            physical_key: Physical::Unidentified(NativeCode::Unidentified),
            modifiers,
        }
    }

    fn typed(key: &str, modified: &str, modifiers: Modifiers) -> String {
        KeyCombo::of(&press(key, modified, modifiers)).map_or_else(String::new, |c| c.to_string())
    }

    #[test]
    fn combos_can_be_written_and_read_again() {
        for text in [
            "Ctrl+K",
            "Alt+R",
            "Space",
            "?",
            "Ctrl+,",
            "Ctrl++",
            "+",
            "Ctrl+Alt+Shift+F12",
            "Shift+Delete",
            "Ctrl+Ä",
        ] {
            let combo = KeyCombo::parse(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(combo.to_string(), text);
        }
        let sloppy = KeyCombo::parse(" shift + ctrl+pageup ").unwrap();
        assert_eq!(sloppy.to_string(), "Ctrl+Shift+PageUp");
        for text in ["", "Ctrl+", "Ctrl+Banana", "Hyper+K", "Escape", "ArrowUp"] {
            assert_eq!(KeyCombo::parse(text), None, "{text}");
        }
    }

    #[test]
    fn keys_are_recognized_on_other_keyboards() {
        let (ctrl, shift) = (Modifiers::COMMAND, Modifiers::SHIFT);
        assert_eq!(typed("f", "f", ctrl), "Ctrl+F");
        assert_eq!(typed("l", "L", ctrl | shift), "Ctrl+Shift+L");
        // American and German.
        assert_eq!(typed("/", "?", shift), "?");
        assert_eq!(typed("ß", "?", shift), "?");
        assert_eq!(typed("ß", "ß", ctrl), "Ctrl+ß");
        let mut russian = press("а", "а", ctrl);
        russian.physical_key = Physical::Code(Code::KeyF);
        assert_eq!(KeyCombo::of(&russian), KeyCombo::parse("Ctrl+F"));

        let reserved = if cfg!(target_os = "macos") {
            Modifiers::CTRL
        } else {
            Modifiers::LOGO
        };
        assert_eq!(typed("e", "e", reserved), "");
    }

    #[test]
    fn every_action_has_a_shortcut_of_its_own() {
        let map = ShortcutMap::default();
        for (place, action) in ShortcutAction::ALL.into_iter().enumerate() {
            assert_eq!(action as usize, place);
            assert!(!action.defaults().is_empty(), "{action:?}");
            assert_eq!(map.combos(action), action.defaults(), "{action:?}");
            assert!(!map.is_changed(action));
        }
    }

    #[test]
    fn a_file_edited_by_hand_never_gives_two_actions_the_same_shortcut() {
        let custom = [
            ("undo", "Ctrl+F"),
            ("import_fonts", "Ctrl+F or Ctrl+J"),
            ("select_all", "Ctrl+Banana"),
            ("uninstall", ""),
            ("make_coffee", "F4"),
        ];
        let custom = custom.map(|(id, combo)| (id.to_string(), combo.to_string()));
        let map = ShortcutMap::new(&custom.into());
        let is = |action, text: &str| assert_eq!(map.describe(action), text, "{action:?}");
        is(ShortcutAction::ImportFonts, "Ctrl+F or Ctrl+J");
        is(ShortcutAction::Undo, "");
        is(ShortcutAction::FocusSearch, "");
        is(ShortcutAction::SelectAll, "Ctrl+A");
        is(ShortcutAction::Uninstall, "");
        assert_eq!(map.action_for(&KeyCombo::parse("F4").unwrap()), None);
    }
}

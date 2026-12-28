//! The overview of all shortcuts, and the page in the settings where they can be changed.

use iced::widget::text::Wrapping;
use iced::widget::{column, container, mouse_area, opaque, row, space, text};
use iced::{Alignment, Background, Color, Element, Length};

use crate::shortcuts::{KeyCombo, ShortcutAction, ShortcutEdit, ShortcutGroup};
use crate::state::{AppState, Message};
use crate::theme::{
    accent, bg_base, choice_btn_style, ghost_btn_style, hairline, hairline_border, on_accent,
    text_muted, text_primary, warn_amber,
};
use crate::tooltip::tip;
use crate::widgets::{label_btn, modal, modal_panel, section_divider, small_btn};

/// What can't be changed, with the group it belongs to.
const FIXED: [(ShortcutGroup, &str, &str); 8] = [
    (
        ShortcutGroup::Navigation,
        "Move between fonts",
        "Arrow keys",
    ),
    (ShortcutGroup::Navigation, "Next tab", "Ctrl+Tab"),
    (ShortcutGroup::Navigation, "Previous tab", "Ctrl+Shift+Tab"),
    (ShortcutGroup::Navigation, "Close or cancel", "Esc"),
    (ShortcutGroup::Selection, "Add one font", "Ctrl+Click"),
    (ShortcutGroup::Selection, "Select a range", "Shift+Click"),
    (ShortcutGroup::Selection, "Open a font", "Double-click"),
    (ShortcutGroup::Selection, "More actions", "Right-click"),
];

fn plain<'a>(content: impl text::IntoFragment<'a>, size: f32, color: Color) -> text::Text<'a> {
    text(content)
        .size(size)
        .color(color)
        .wrapping(Wrapping::None)
}

/// A shortcut as it is printed on the keys.
fn keys<'a>(label: String) -> Element<'a, Message> {
    container(plain(label, 11.0, accent()))
        .padding([2, 7])
        .style(|_| container::Style {
            background: Some(Background::Color(bg_base())),
            border: hairline_border(hairline()),
            ..Default::default()
        })
        .into()
}

fn line<'a>(label: &'a str, shortcuts: Vec<String>) -> Element<'a, Message> {
    let shortcuts: Element<'a, Message> = if shortcuts.is_empty() {
        plain("None", 11.0, text_muted()).into()
    } else {
        row(shortcuts.into_iter().map(keys)).spacing(4).into()
    };
    row![
        plain(label, 12.0, text_primary()),
        space::horizontal(),
        shortcuts
    ]
    .height(Length::Fixed(22.0))
    .align_y(Alignment::Center)
    .into()
}

/// All shortcuts at a glance.
pub(crate) fn view_shortcuts(state: &AppState) -> Element<'_, Message> {
    let group = |group: ShortcutGroup| {
        let actions = ShortcutAction::ALL
            .into_iter()
            .filter(|a| a.group() == group);
        let lines = actions.map(|action| {
            let combos = state.shortcuts.combos(action);
            line(
                action.label(),
                combos.iter().map(KeyCombo::to_string).collect(),
            )
        });
        let fixed = FIXED.iter().filter(|(of, ..)| *of == group);
        let fixed = fixed.map(|(_, label, keys)| line(label, vec![keys.to_string()]));
        column![plain(group.label(), 10.0, text_muted())]
            .extend(lines)
            .extend(fixed)
            .spacing(7)
    };
    let side = |groups: [ShortcutGroup; 2]| {
        column(groups.map(|of| group(of).into()))
            .spacing(22)
            .width(Length::Fill)
    };
    let [navigation, selection, tools, editing] = ShortcutGroup::ALL;
    let header = row![
        text("Keyboard Shortcuts").size(20).color(text_primary()),
        space::horizontal(),
        tip(
            label_btn("Edit Shortcuts", 11.0, text_primary(), 28.0)
                .on_press(Message::EditShortcuts)
                .style(ghost_btn_style(false)),
            "Choose other keys in the settings",
        ),
        label_btn("✕", 14.0, text_muted(), 28.0)
            .padding([0, 9])
            .on_press(Message::ToggleShortcuts)
            .style(ghost_btn_style(false)),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    let content = column![
        header,
        section_divider(),
        row![side([navigation, selection]), side([tools, editing])].spacing(36),
    ]
    .spacing(18);
    let card = modal_panel(container(content).padding(26))
        .width(Length::Fill)
        .max_width(780.0)
        .max_height(680.0);
    let card = opaque(mouse_area(card).on_press(Message::Noop));
    modal(card, Message::ToggleShortcuts)
}

/// The list in which every shortcut can be changed.
pub(crate) fn view_shortcut_settings(state: &AppState) -> Element<'_, Message> {
    let groups = ShortcutGroup::ALL.map(|group| {
        let actions = ShortcutAction::ALL
            .into_iter()
            .filter(|a| a.group() == group);
        column![plain(group.label(), 11.0, text_muted())]
            .extend(actions.map(|action| view_shortcut(state, action)))
            .spacing(6)
            .into()
    });
    let reset: Element<'_, Message> = if state.shortcut_edit == Some(ShortcutEdit::ConfirmReset) {
        row![
            plain("Give up all your own shortcuts?", 11.0, warn_amber()),
            small_btn("Reset All", Message::ResetAllShortcuts, true),
            small_btn("Cancel", Message::CancelShortcutEdit, false),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    } else {
        let is_changed = |action| state.shortcuts.is_changed(action);
        let can_reset = ShortcutAction::ALL.into_iter().any(is_changed);
        let color = if can_reset {
            text_primary()
        } else {
            text_muted()
        };
        label_btn("Reset All Shortcuts to Defaults", 11.0, color, 28.0)
            .on_press_maybe(can_reset.then_some(Message::ResetAllShortcuts))
            .style(ghost_btn_style(false))
            .into()
    };
    column![
        text("Click a shortcut and press the keys you want instead. Esc, Ctrl+Tab and the arrow keys always stay the same. Shortcuts belong to your library, so they follow it to other computers.")
            .size(12)
            .color(text_muted()),
    ]
    .extend(groups)
    .push(
        container(reset)
            .center_y(Length::Fixed(28.0))
            .width(Length::Fill),
    )
    .spacing(16)
    .into()
}

fn view_shortcut(state: &AppState, action: ShortcutAction) -> Element<'_, Message> {
    let edit = state.shortcut_edit.as_ref();
    let is_recording =
        matches!(edit, Some(ShortcutEdit::Recording { action: now, .. }) if *now == action);
    let label = if is_recording {
        "Press new shortcut… (Esc to cancel)".to_string()
    } else if state.shortcuts.combos(action).is_empty() {
        "None".to_string()
    } else {
        state.shortcuts.describe(action)
    };
    let color = if is_recording { on_accent() } else { accent() };
    let shortcut = label_btn(label, 11.0, color, 26.0)
        .on_press(Message::EditShortcut(action))
        .style(choice_btn_style(is_recording));
    let shortcut = tip(shortcut, "Click, then press the new keys");

    const RESET_SIZE: f32 = 24.0;
    let reset: Element<'_, Message> = if state.shortcuts.is_changed(action) {
        let reset = label_btn("↺", 14.0, text_primary(), RESET_SIZE)
            .padding([0, 5])
            .width(Length::Fixed(RESET_SIZE))
            .on_press(Message::ResetShortcut(action))
            .style(ghost_btn_style(false));
        tip(reset, "Back to the default shortcut")
    } else {
        // Nothing moves when the button appears.
        space::horizontal().width(RESET_SIZE).into()
    };
    let line = row![
        plain(action.label(), 13.0, text_primary()),
        space::horizontal(),
        shortcut,
        reset,
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let warning = |content: String| text(content).size(11).color(warn_amber());
    let below: Option<Element<'_, Message>> = match edit {
        Some(ShortcutEdit::Recording {
            is_impossible: true,
            ..
        }) if is_recording => {
            Some(warning("This key can't be a shortcut. Try another one.".to_string()).into())
        }
        Some(ShortcutEdit::Conflict {
            action: now,
            combos,
            other,
        }) if *now == action => {
            let taken = combos
                .iter()
                .find(|combo| state.shortcuts.combos(*other).contains(combo));
            let taken = taken.map_or_else(String::new, KeyCombo::to_string);
            let resolve = |swap| Message::ResolveShortcutConflict { swap };
            let old = state.shortcuts.describe(action);
            let swap = (!old.is_empty()).then(|| {
                tip(
                    small_btn("Swap", resolve(true), true),
                    format!("\"{}\" gets {old}", other.label()),
                )
            });
            Some(
                row![
                    warning(format!(
                        "{taken} is already used for \"{}\".",
                        other.label()
                    ))
                    .width(Length::Fill)
                ]
                .push(swap)
                .push(tip(
                    small_btn("Replace", resolve(false), false),
                    format!("\"{}\" loses this shortcut", other.label()),
                ))
                .push(small_btn("Cancel", Message::CancelShortcutEdit, false))
                .spacing(6)
                .align_y(Alignment::Center)
                .into(),
            )
        }
        _ => None,
    };
    let is_marked = below.is_some() || is_recording;
    container(column![line].push(below).spacing(8))
        .width(Length::Fill)
        .padding([5, 12])
        .style(move |_| container::Style {
            background: Some(Background::Color(bg_base())),
            border: hairline_border(if is_marked { accent() } else { hairline() }),
            ..Default::default()
        })
        .into()
}

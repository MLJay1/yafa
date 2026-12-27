//! Toasts, the bar of the open collection, dialogs for font conflicts and confirmations, and
//! what is shown while files are dragged over the window.

use iced::widget::text::Wrapping;
use iced::widget::{
    Id, button, column, container, mouse_area, opaque, row, space, text, text_input,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Shadow, Vector};
use yafa_core::CollisionPolicy;

use crate::selection::ConfirmAction;
use crate::state::{AppState, Message};
use crate::theme::{
    ACTIVE_GREEN, BG_BASE, BG_ELEVATED, BG_SURFACE, CREAM, DANGER_RED, HAIRLINE, HAIRLINE_HOVER,
    INK_DARK, TEXT_MUTED, TEXT_PRIMARY, WARN_AMBER, cream_btn_style, danger_btn_style,
    ghost_btn_style, hairline_border, minimal_input_style,
};
use crate::widgets::{label_btn, modal, small_btn};

/// A short message that disappears after a while, with an optional Undo button.
pub fn view_toast(state: &AppState) -> Option<Element<'_, Message>> {
    let toast = state.toast.as_ref()?;
    let accent = if toast.is_warning {
        WARN_AMBER
    } else {
        TEXT_MUTED
    };
    let message = text(&toast.message).size(12).color(if toast.is_warning {
        WARN_AMBER
    } else {
        TEXT_PRIMARY
    });
    // Long messages wrap instead of pushing the buttons out.
    let is_long = toast.message.chars().count() > 70;
    let mut content = row![message.width(if is_long {
        Length::Fill
    } else {
        Length::Shrink
    })]
    .spacing(12)
    .align_y(Alignment::Center);
    if toast.undo.is_some() {
        content = content.push(small_btn("Undo", Message::TriggerUndo, true));
    }
    content = content.push(small_btn("Dismiss", Message::DismissToast, false));

    Some(opaque(
        container(content)
            .max_width(640)
            .padding([8, 14])
            .style(move |_| container::Style {
                background: Some(Background::Color(BG_ELEVATED)),
                border: hairline_border(accent),
                shadow: Shadow {
                    color: Color::BLACK.scale_alpha(0.6),
                    offset: Vector::new(0.0, 4.0),
                    blur_radius: 18.0,
                },
                ..Default::default()
            }),
    ))
}

/// The field a collection is renamed in. It has the focus as soon as it appears.
pub(crate) const RENAME_INPUT_ID: Id = Id::new("rename-collection");

/// Collection action header shown when a collection is selected in the sidebar:
/// 1-click Activate/Deactivate All, Rename, and Safe Delete.
pub fn view_collection_bar(state: &AppState) -> Option<Element<'_, Message>> {
    let col_name = state.selected_collection.as_ref()?;
    let (total, local, active) = state.collection_local_stats(col_name);
    let all_local_active = local > 0 && active == local;

    let is_renaming = state
        .renaming_collection
        .as_ref()
        .is_some_and(|(old, _)| old == col_name);

    let left: Element<'_, Message> = if is_renaming {
        let draft = state
            .renaming_collection
            .as_ref()
            .map(|(_, d)| d.as_str())
            .unwrap_or(col_name.as_str());
        row![
            text_input("Collection name…", draft)
                .id(RENAME_INPUT_ID)
                .on_input(Message::RenameCollectionInputChanged)
                .on_submit(Message::ConfirmRenameCollection)
                .size(13)
                .padding([5, 10])
                .width(Length::Fixed(220.0))
                .style(minimal_input_style),
            button(
                container(
                    text("Save")
                        .size(11)
                        .color(INK_DARK)
                        .wrapping(Wrapping::None)
                )
                .center_y(Length::Fill)
            )
            .height(Length::Fixed(28.0))
            .padding([0, 12])
            .on_press(Message::ConfirmRenameCollection)
            .style(cream_btn_style()),
            button(
                container(
                    text("Cancel")
                        .size(11)
                        .color(TEXT_MUTED)
                        .wrapping(Wrapping::None)
                )
                .center_y(Length::Fill)
            )
            .height(Length::Fixed(28.0))
            .padding([0, 10])
            .on_press(Message::CancelRenameCollection)
            .style(ghost_btn_style(false)),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    } else {
        let stats = if local == 0 {
            format!(
                "{total} font{} (none installed locally)",
                if total == 1 { "" } else { "s" }
            )
        } else {
            format!("{total} total · {active} of {local} local active")
        };
        row![
            text(col_name)
                .size(14)
                .color(CREAM)
                .wrapping(Wrapping::None),
            text(stats)
                .size(11)
                .color(TEXT_MUTED)
                .wrapping(Wrapping::None),
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .into()
    };

    let action = |label: &'static str, color| {
        label_btn(label, 11.0, color, 28.0).style(ghost_btn_style(false))
    };
    let mut actions = row![].spacing(8).align_y(Alignment::Center);
    if local > 0 {
        let set_active = Message::SetCollectionActive {
            collection: col_name.clone(),
            active: !all_local_active,
        };
        actions = actions
            .push(if all_local_active {
                action("Deactivate All", ACTIVE_GREEN).on_press(set_active)
            } else {
                label_btn("Activate All", 11.0, INK_DARK, 28.0)
                    .on_press(set_active)
                    .style(cream_btn_style())
            })
            .push(
                action("Export .zip", TEXT_PRIMARY)
                    .on_press(Message::ExportCollection(col_name.clone())),
            );
    }
    if !is_renaming {
        actions = actions.push(
            action("Rename", TEXT_PRIMARY)
                .on_press(Message::StartRenameCollection(col_name.clone())),
        );
    }
    let is_confirming_delete =
        state.confirm_delete_collection.as_deref() == Some(col_name.as_str());
    actions = if is_confirming_delete {
        actions
            .push(
                action("Delete?", DANGER_RED)
                    .on_press(Message::DeleteCollection(col_name.clone()))
                    .style(danger_btn_style()),
            )
            .push(action("Cancel", TEXT_MUTED).on_press(Message::AskDeleteCollection(None)))
    } else {
        actions.push(
            action("Delete", TEXT_MUTED)
                .on_press(Message::AskDeleteCollection(Some(col_name.clone()))),
        )
    };

    Some(
        container(
            row![left, space::horizontal(), actions]
                .spacing(12)
                .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([8, 16])
        .style(|_| container::Style {
            background: Some(Background::Color(BG_SURFACE)),
            border: hairline_border(HAIRLINE),
            ..Default::default()
        })
        .into(),
    )
}

/// Interactive filename collision / font update dialog (Update, Keep both, Skip).
pub fn view_collision_modal(state: &AppState) -> Option<Element<'_, Message>> {
    let pending = state.pending_collisions.first()?;
    let col = &pending.collision;
    let total = state.pending_collisions.len();

    let target_name = col
        .target_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| col.target_path.display().to_string());
    let source_name = col
        .incoming_source
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| col.incoming_source.display().to_string());
    let short_hash = |h: &str| h.chars().take(10).collect::<String>();

    let origin_note = if pending.settle_in_place {
        "From inbox — Skip moves the incoming copy to inbox/_skipped/."
    } else {
        "Dropped from outside yafa — your original file will not be modified."
    };

    let header = row![
        text("Font Update / Conflict").size(20).color(WARN_AMBER),
        space::horizontal(),
        text(if total > 1 {
            format!("1 of {total}")
        } else {
            String::new()
        })
        .size(12)
        .color(TEXT_MUTED),
    ]
    .align_y(Alignment::Center);

    let details = container(
        column![
            row![
                text("FAMILY").size(10).color(TEXT_MUTED).width(84),
                text(&col.family_slug).size(12).color(TEXT_PRIMARY),
            ]
            .spacing(8),
            row![
                text("FILE").size(10).color(TEXT_MUTED).width(84),
                text(target_name).size(12).color(CREAM),
            ]
            .spacing(8),
            row![
                text("INCOMING").size(10).color(TEXT_MUTED).width(84),
                text(format!(
                    "{source_name}  ({})",
                    short_hash(&col.incoming_sha256)
                ))
                .size(12)
                .color(TEXT_PRIMARY),
            ]
            .spacing(8),
            row![
                text("EXISTING").size(10).color(TEXT_MUTED).width(84),
                text(format!(
                    "In library  ({})",
                    short_hash(&col.existing_sha256)
                ))
                .size(12)
                .color(TEXT_MUTED),
            ]
            .spacing(8),
        ]
        .spacing(6),
    )
    .width(Length::Fill)
    .padding(14)
    .style(|_| container::Style {
        background: Some(Background::Color(BG_BASE)),
        border: hairline_border(HAIRLINE),
        ..Default::default()
    });

    let primary_actions = row![
        button(
            container(
                text("Update (Replace)")
                    .size(12)
                    .color(INK_DARK)
                    .wrapping(Wrapping::None)
            )
            .center_y(Length::Fill)
        )
        .height(Length::Fixed(34.0))
        .padding([0, 16])
        .on_press(Message::ResolveCollision {
            policy: CollisionPolicy::Overwrite,
            apply_to_all: false,
        })
        .style(cream_btn_style()),
        button(
            container(
                text("Keep both")
                    .size(12)
                    .color(TEXT_PRIMARY)
                    .wrapping(Wrapping::None)
            )
            .center_y(Length::Fill)
        )
        .height(Length::Fixed(34.0))
        .padding([0, 14])
        .on_press(Message::ResolveCollision {
            policy: CollisionPolicy::KeepBoth,
            apply_to_all: false,
        })
        .style(ghost_btn_style(false)),
        button(
            container(
                text("Skip")
                    .size(12)
                    .color(TEXT_MUTED)
                    .wrapping(Wrapping::None)
            )
            .center_y(Length::Fill)
        )
        .height(Length::Fixed(34.0))
        .padding([0, 14])
        .on_press(Message::ResolveCollision {
            policy: CollisionPolicy::Skip,
            apply_to_all: false,
        })
        .style(ghost_btn_style(false)),
        space::horizontal(),
        button(
            container(
                text("Later")
                    .size(11)
                    .color(TEXT_MUTED)
                    .wrapping(Wrapping::None)
            )
            .center_y(Length::Fill)
        )
        .height(Length::Fixed(34.0))
        .padding([0, 12])
        .on_press(Message::DismissCollisions)
        .style(ghost_btn_style(false)),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut body = column![
        header,
        text("Your library already contains a file with the same name but different contents.")
            .size(13)
            .color(TEXT_PRIMARY),
        details,
        text(origin_note).size(11).color(TEXT_MUTED),
        primary_actions,
    ]
    .spacing(14);

    if total > 1 {
        body = body.push(
            row![
                text(format!("Apply to all {total}:"))
                    .size(11)
                    .color(TEXT_MUTED),
                button(
                    text("Update all")
                        .size(11)
                        .color(CREAM)
                        .wrapping(Wrapping::None),
                )
                .padding([4, 10])
                .on_press(Message::ResolveCollision {
                    policy: CollisionPolicy::Overwrite,
                    apply_to_all: true,
                })
                .style(ghost_btn_style(false)),
                button(
                    text("Keep all")
                        .size(11)
                        .color(TEXT_PRIMARY)
                        .wrapping(Wrapping::None),
                )
                .padding([4, 10])
                .on_press(Message::ResolveCollision {
                    policy: CollisionPolicy::KeepBoth,
                    apply_to_all: true,
                })
                .style(ghost_btn_style(false)),
                button(
                    text("Skip all")
                        .size(11)
                        .color(TEXT_MUTED)
                        .wrapping(Wrapping::None),
                )
                .padding([4, 10])
                .on_press(Message::ResolveCollision {
                    policy: CollisionPolicy::Skip,
                    apply_to_all: true,
                })
                .style(ghost_btn_style(false)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    }

    let card = opaque(
        mouse_area(
            container(body)
                .width(Length::Fixed(560.0))
                .padding(26)
                .style(|_| container::Style {
                    background: Some(Background::Color(BG_SURFACE)),
                    border: hairline_border(WARN_AMBER),
                    ..Default::default()
                }),
        )
        .on_press(Message::Noop),
    );

    Some(modal(card, Message::Noop))
}

/// Asks before fonts are uninstalled, or before a lot of them are installed.
pub fn view_confirm_modal(action: &ConfirmAction) -> Element<'_, Message> {
    let names: Vec<&str> = match action {
        ConfirmAction::Uninstall(fonts) => fonts.iter().map(|(_, name)| name.as_str()).collect(),
        ConfirmAction::Install(fonts) => fonts.iter().map(|(_, name, _)| name.as_str()).collect(),
    };
    let what = match &names[..] {
        [name] => name.to_string(),
        _ => format!("{} fonts", names.len()),
    };
    let (title, detail, button_label, accent) = match action {
        ConfirmAction::Uninstall(_) => (
            format!("Uninstall {what}?"),
            if names.len() == 1 {
                "This font family will be deactivated in your OS, removed from favorites and \
                 collections, and its folder will be moved to the Recycle Bin."
            } else {
                "These font families will be deactivated in your OS, removed from favorites and \
                 collections, and their folders will be moved to the Recycle Bin."
            },
            "Move to Recycle Bin",
            DANGER_RED,
        ),
        ConfirmAction::Install(_) => (
            format!("Install {what}?"),
            "They are downloaded one after another. You can go on working and cancel at any time.",
            "Install",
            HAIRLINE_HOVER,
        ),
    };

    const MAX_LISTED: usize = 8;
    let mut body = column![text(title).size(20).color(TEXT_PRIMARY)].spacing(16);
    if names.len() > 1 {
        let mut list = names[..names.len().min(MAX_LISTED)].join(", ");
        if names.len() > MAX_LISTED {
            list.push_str(&format!(" and {} more", names.len() - MAX_LISTED));
        }
        body = body.push(text(list).size(13).color(TEXT_PRIMARY));
    }
    let accept = button(
        container(
            text(button_label)
                .size(12)
                .color(match action {
                    ConfirmAction::Uninstall(_) => DANGER_RED,
                    ConfirmAction::Install(_) => INK_DARK,
                })
                .wrapping(Wrapping::None),
        )
        .center_y(Length::Fill),
    )
    .height(Length::Fixed(34.0))
    .padding([0, 16])
    .on_press(Message::AcceptConfirm);
    body = body.push(text(detail).size(13).color(TEXT_MUTED)).push(
        row![
            space::horizontal(),
            button(
                container(
                    text("Cancel")
                        .size(12)
                        .color(TEXT_PRIMARY)
                        .wrapping(Wrapping::None)
                )
                .center_y(Length::Fill)
            )
            .height(Length::Fixed(34.0))
            .padding([0, 16])
            .on_press(Message::CancelConfirm)
            .style(ghost_btn_style(false)),
            match action {
                ConfirmAction::Uninstall(_) => accept.style(danger_btn_style()),
                ConfirmAction::Install(_) => accept.style(cream_btn_style()),
            },
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    );

    let card = opaque(
        mouse_area(
            container(body)
                .width(Length::Fixed(480.0))
                .padding(26)
                .style(move |_| container::Style {
                    background: Some(Background::Color(BG_SURFACE)),
                    border: hairline_border(accent),
                    ..Default::default()
                }),
        )
        .on_press(Message::Noop),
    );

    modal(card, Message::CancelConfirm)
}

/// Full-window visual overlay displayed while dragging files over the yafa window.
pub fn view_drag_drop_overlay<'a>() -> Element<'a, Message> {
    let box_content = container(
        column![
            text("Drop fonts to import").size(26).color(CREAM),
            text("Accepts .ttf, .otf, .ttc, .zip archives, or folders.")
                .size(13)
                .color(TEXT_PRIMARY),
            text("Your original files stay untouched; copies are filed cleanly into library/.")
                .size(12)
                .color(TEXT_MUTED),
        ]
        .spacing(10)
        .align_x(Alignment::Center),
    )
    .padding([40, 56])
    .style(|_| container::Style {
        background: Some(Background::Color(BG_SURFACE)),
        border: Border {
            color: CREAM,
            width: 2.0,
            radius: 4.0.into(),
        },
        ..Default::default()
    });

    container(box_content)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(Color::from_rgba8(14, 14, 14, 0.82))),
            ..Default::default()
        })
        .into()
}

//! Phase 4 UI components: dismissible toasts, collection management bar, toggle switches,
//! font conflict resolution modal, uninstall confirmation modal, and drag-and-drop overlay.

use iced::widget::text::Wrapping;
use iced::widget::{button, column, container, mouse_area, opaque, row, space, text, text_input};
use iced::{Alignment, Background, Border, Color, Element, Length};
use yafa_core::CollisionPolicy;

use crate::state::{AppState, Message};
use crate::theme::{
    ACTIVE_GREEN, BG_BASE, BG_ELEVATED, BG_SURFACE, CREAM, DANGER_RED, HAIRLINE, HAIRLINE_HOVER,
    INK_DARK, TEXT_MUTED, TEXT_PRIMARY, WARN_AMBER, hairline_border, subtle_border,
};

/// Unambiguous sliding toggle switch with an explicit label, replacing state-ambiguous buttons.
pub fn view_toggle_switch<'a>(
    is_on: bool,
    on_label: &'static str,
    off_label: &'static str,
    accent: Color,
    message: Message,
) -> Element<'a, Message> {
    let track_bg = if is_on {
        accent.scale_alpha(0.24)
    } else {
        BG_BASE
    };
    let track_border = if is_on { accent } else { HAIRLINE };
    let knob_color = if is_on { accent } else { TEXT_MUTED };

    let knob = container(space::horizontal())
        .width(Length::Fixed(12.0))
        .height(Length::Fixed(12.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(knob_color)),
            border: Border {
                radius: 6.0.into(),
                ..Default::default()
            },
            ..Default::default()
        });

    let track_row = if is_on {
        row![space::horizontal(), knob]
    } else {
        row![knob, space::horizontal()]
    }
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .height(Length::Fill);

    let track = container(track_row)
        .width(Length::Fixed(30.0))
        .height(Length::Fixed(16.0))
        .padding([2, 2])
        .style(move |_| container::Style {
            background: Some(Background::Color(track_bg)),
            border: Border {
                color: track_border,
                width: 1.0,
                radius: 8.0.into(),
            },
            ..Default::default()
        });

    let label_text = if is_on { on_label } else { off_label };
    let label_color = if is_on { accent } else { TEXT_MUTED };
    let label_width = (on_label.len().max(off_label.len()) as f32 * 6.5).max(20.0);

    button(
        row![
            track,
            text(label_text)
                .size(11)
                .color(label_color)
                .wrapping(Wrapping::None)
                .width(Length::Fixed(label_width)),
        ]
        .spacing(7)
        .align_y(Alignment::Center),
    )
    .height(Length::Fixed(26.0))
    .padding([3, 8])
    .on_press(message)
    .style(move |_, status| button::Style {
        background: Some(Background::Color(
            if matches!(status, button::Status::Hovered) {
                BG_ELEVATED
            } else {
                Color::TRANSPARENT
            },
        )),
        text_color: label_color,
        border: Border {
            color: if matches!(status, button::Status::Hovered) {
                HAIRLINE
            } else {
                Color::TRANSPARENT
            },
            width: 1.0,
            radius: 4.0.into(),
        },
        ..Default::default()
    })
    .into()
}

/// Dismissible notification banner with optional Undo button shown above the grid.
pub fn view_toast_banner(state: &AppState) -> Option<Element<'_, Message>> {
    let toast = state.toast.as_ref()?;
    let accent = if toast.is_warning {
        WARN_AMBER
    } else {
        HAIRLINE_HOVER
    };
    let text_color = if toast.is_warning {
        WARN_AMBER
    } else {
        TEXT_PRIMARY
    };

    let mut content = row![
        text(&toast.message)
            .size(12)
            .color(text_color)
            .width(Length::Fill),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    if toast.undo.is_some() {
        content = content.push(
            button(
                text("Undo")
                    .size(12)
                    .color(INK_DARK)
                    .wrapping(Wrapping::None),
            )
            .padding([4, 12])
            .on_press(Message::TriggerUndo)
            .style(cream_btn_style()),
        );
    }

    content = content.push(
        button(
            text("Dismiss")
                .size(11)
                .color(TEXT_MUTED)
                .wrapping(Wrapping::None),
        )
        .padding([4, 10])
        .on_press(Message::DismissToast)
        .style(ghost_btn_style()),
    );

    Some(
        container(content)
            .width(Length::Fill)
            .padding([8, 16])
            .style(move |_| container::Style {
                background: Some(Background::Color(BG_SURFACE)),
                border: hairline_border(accent),
                ..Default::default()
            })
            .into(),
    )
}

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
                .on_input(Message::RenameCollectionInputChanged)
                .on_submit(Message::ConfirmRenameCollection)
                .size(13)
                .padding([5, 10])
                .width(Length::Fixed(220.0))
                .style(rename_input_style),
            button(
                text("Save")
                    .size(11)
                    .color(INK_DARK)
                    .wrapping(Wrapping::None),
            )
            .height(Length::Fixed(28.0))
            .padding([4, 12])
            .on_press(Message::ConfirmRenameCollection)
            .style(cream_btn_style()),
            button(
                text("Cancel")
                    .size(11)
                    .color(TEXT_MUTED)
                    .wrapping(Wrapping::None),
            )
            .height(Length::Fixed(28.0))
            .padding([4, 10])
            .on_press(Message::CancelRenameCollection)
            .style(ghost_btn_style()),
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

    let mut actions = row![].spacing(8).align_y(Alignment::Center);

    if local > 0 {
        let target_active = !all_local_active;
        let label = if all_local_active {
            "Deactivate All"
        } else {
            "Activate All"
        };
        actions = actions.push(
            button(
                text(label)
                    .size(11)
                    .color(if all_local_active {
                        ACTIVE_GREEN
                    } else {
                        INK_DARK
                    })
                    .wrapping(Wrapping::None),
            )
            .height(Length::Fixed(28.0))
            .padding([4, 12])
            .on_press(Message::SetCollectionActive {
                collection: col_name.clone(),
                active: target_active,
            })
            .style(move |_, status| button::Style {
                background: Some(Background::Color(if all_local_active {
                    if matches!(status, button::Status::Hovered) {
                        BG_ELEVATED
                    } else {
                        BG_BASE
                    }
                } else if matches!(status, button::Status::Hovered) {
                    TEXT_PRIMARY
                } else {
                    CREAM
                })),
                text_color: if all_local_active {
                    ACTIVE_GREEN
                } else {
                    INK_DARK
                },
                border: subtle_border(if all_local_active {
                    ACTIVE_GREEN
                } else {
                    CREAM
                }),
                ..Default::default()
            }),
        );
    }

    if !is_renaming {
        actions = actions.push(
            button(
                text("Rename")
                    .size(11)
                    .color(TEXT_PRIMARY)
                    .wrapping(Wrapping::None),
            )
            .height(Length::Fixed(28.0))
            .padding([4, 10])
            .on_press(Message::StartRenameCollection(col_name.clone()))
            .style(ghost_btn_style()),
        );
    }

    let is_confirming_delete =
        state.confirm_delete_collection.as_deref() == Some(col_name.as_str());
    if is_confirming_delete {
        actions = actions
            .push(
                button(
                    text("Delete?")
                        .size(11)
                        .color(DANGER_RED)
                        .wrapping(Wrapping::None),
                )
                .height(Length::Fixed(28.0))
                .padding([4, 10])
                .on_press(Message::DeleteCollection(col_name.clone()))
                .style(danger_btn_style()),
            )
            .push(
                button(
                    text("Cancel")
                        .size(11)
                        .color(TEXT_MUTED)
                        .wrapping(Wrapping::None),
                )
                .height(Length::Fixed(28.0))
                .padding([4, 10])
                .on_press(Message::AskDeleteCollection(None))
                .style(ghost_btn_style()),
            );
    } else {
        actions = actions.push(
            button(
                text("Delete")
                    .size(11)
                    .color(TEXT_MUTED)
                    .wrapping(Wrapping::None),
            )
            .height(Length::Fixed(28.0))
            .padding([4, 10])
            .on_press(Message::AskDeleteCollection(Some(col_name.clone())))
            .style(ghost_btn_style()),
        );
    }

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
            text("Update (Replace)")
                .size(12)
                .color(INK_DARK)
                .wrapping(Wrapping::None),
        )
        .height(Length::Fixed(34.0))
        .padding([8, 16])
        .on_press(Message::ResolveCollision {
            policy: CollisionPolicy::Overwrite,
            apply_to_all: false,
        })
        .style(cream_btn_style()),
        button(
            text("Keep both")
                .size(12)
                .color(TEXT_PRIMARY)
                .wrapping(Wrapping::None),
        )
        .height(Length::Fixed(34.0))
        .padding([8, 14])
        .on_press(Message::ResolveCollision {
            policy: CollisionPolicy::KeepBoth,
            apply_to_all: false,
        })
        .style(ghost_btn_style()),
        button(
            text("Skip")
                .size(12)
                .color(TEXT_MUTED)
                .wrapping(Wrapping::None),
        )
        .height(Length::Fixed(34.0))
        .padding([8, 14])
        .on_press(Message::ResolveCollision {
            policy: CollisionPolicy::Skip,
            apply_to_all: false,
        })
        .style(ghost_btn_style()),
        space::horizontal(),
        button(
            text("Later")
                .size(11)
                .color(TEXT_MUTED)
                .wrapping(Wrapping::None),
        )
        .height(Length::Fixed(34.0))
        .padding([8, 12])
        .on_press(Message::DismissCollisions)
        .style(ghost_btn_style()),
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
                .style(ghost_btn_style()),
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
                .style(ghost_btn_style()),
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
                .style(ghost_btn_style()),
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

    Some(opaque(
        mouse_area(
            container(card)
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .padding(24)
                .style(|_| container::Style {
                    background: Some(Background::Color(Color::from_rgba8(0, 0, 0, 0.78))),
                    ..Default::default()
                }),
        )
        .on_press(Message::Noop),
    ))
}

/// Confirmation dialog before moving a locally installed font family to the Recycle Bin.
pub fn view_uninstall_confirm_modal<'a>(name: &'a str) -> Element<'a, Message> {
    let body = column![
        text(format!("Uninstall {name}?"))
            .size(20)
            .color(TEXT_PRIMARY),
        text(
            "This font family will be deactivated in your OS, removed from favorites and \
             collections, and its folder will be moved to the Recycle Bin."
        )
        .size(13)
        .color(TEXT_MUTED),
        row![
            space::horizontal(),
            button(
                text("Cancel")
                    .size(12)
                    .color(TEXT_PRIMARY)
                    .wrapping(Wrapping::None),
            )
            .height(Length::Fixed(34.0))
            .padding([8, 16])
            .on_press(Message::CancelUninstallFamily)
            .style(ghost_btn_style()),
            button(
                text("Move to Recycle Bin")
                    .size(12)
                    .color(DANGER_RED)
                    .wrapping(Wrapping::None),
            )
            .height(Length::Fixed(34.0))
            .padding([8, 16])
            .on_press(Message::ConfirmUninstallFamily)
            .style(danger_btn_style()),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    ]
    .spacing(16);

    let card = opaque(
        mouse_area(
            container(body)
                .width(Length::Fixed(480.0))
                .padding(26)
                .style(|_| container::Style {
                    background: Some(Background::Color(BG_SURFACE)),
                    border: hairline_border(DANGER_RED),
                    ..Default::default()
                }),
        )
        .on_press(Message::Noop),
    );

    opaque(
        mouse_area(
            container(card)
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .padding(24)
                .style(|_| container::Style {
                    background: Some(Background::Color(Color::from_rgba8(0, 0, 0, 0.80))),
                    ..Default::default()
                }),
        )
        .on_press(Message::CancelUninstallFamily),
    )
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

fn cream_btn_style() -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    |_, status| button::Style {
        background: Some(Background::Color(
            if matches!(status, button::Status::Hovered) {
                TEXT_PRIMARY
            } else {
                CREAM
            },
        )),
        text_color: INK_DARK,
        border: hairline_border(CREAM),
        ..Default::default()
    }
}

fn ghost_btn_style() -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    |_, status| button::Style {
        background: Some(Background::Color(
            if matches!(status, button::Status::Hovered) {
                BG_ELEVATED
            } else {
                BG_BASE
            },
        )),
        text_color: TEXT_PRIMARY,
        border: hairline_border(HAIRLINE),
        ..Default::default()
    }
}

fn danger_btn_style() -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    |_, status| button::Style {
        background: Some(Background::Color(
            if matches!(status, button::Status::Hovered) {
                DANGER_RED.scale_alpha(0.22)
            } else {
                DANGER_RED.scale_alpha(0.10)
            },
        )),
        text_color: DANGER_RED,
        border: hairline_border(DANGER_RED),
        ..Default::default()
    }
}

fn rename_input_style(_: &iced::Theme, status: text_input::Status) -> text_input::Style {
    let border_color = match status {
        text_input::Status::Focused { .. } => CREAM,
        _ => HAIRLINE_HOVER,
    };
    text_input::Style {
        background: Background::Color(BG_BASE),
        border: hairline_border(border_color),
        icon: TEXT_MUTED,
        placeholder: TEXT_MUTED,
        value: TEXT_PRIMARY,
        selection: Color::from_rgba8(0xFA, 0xF8, 0xDF, 0.25),
    }
}

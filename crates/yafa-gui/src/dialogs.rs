//! Toasts, the bar of the open collection, dialogs for font conflicts and confirmations, and
//! what is shown while files are dragged over the window.

use iced::widget::text::Wrapping;
use iced::widget::{Id, button, column, container, mouse_area, opaque, row, space};
use iced::{Alignment, Background, Border, Element, Length};
use yafa_core::{CollisionPolicy, FormatPreference};

use crate::design::shape;
use crate::doubles::question;
use crate::installs::plural;
use crate::lettering::{label_font, text, text_input};
use crate::library::Rebuild;
use crate::selection::ConfirmAction;
use crate::shortcuts::ShortcutAction;
use crate::state::{AppState, Message, NavView};
use crate::theme::{
    accent, accent_btn_style, active_green, bg_base, bg_surface, danger_btn_style, danger_red,
    dialog_style, floating_style, ghost_btn_style, hairline, hairline_hover, minimal_input_style,
    on_accent, text_muted, text_primary, tile_style, warn_amber,
};
use crate::tooltip::{Side, tip, with_tooltip};
use crate::widgets::{caption, label_btn, modal, notice_bar, small_btn};

/// A short message that disappears after a while, with an optional Undo button.
pub fn view_toast(state: &AppState) -> Option<Element<'_, Message>> {
    let toast = state.toast.as_ref()?;
    let outline = toast.is_warning.then(warn_amber);
    let message = text(&toast.message).size(12).color(if toast.is_warning {
        warn_amber()
    } else {
        text_primary()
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
        content = content.push(with_tooltip(
            small_btn("Undo", Message::TriggerUndo, true),
            "Take this back",
            state.shortcut(ShortcutAction::Undo),
            Side::Below,
        ));
    }
    if !toast.movable.is_empty() {
        content = content.push(tip(
            small_btn("Move to My Library…", Message::MoveFoundFonts, true),
            "Let Yafa take care of them. Other apps keep them.",
        ));
    }
    if toast.is_warning {
        content = content.push(small_btn("Copy", Message::CopyToast, false));
    }
    content = content.push(small_btn("Dismiss", Message::DismissToast, false));

    Some(opaque(
        container(content)
            .max_width(640)
            .padding([8, 14])
            .style(move |_| floating_style(outline)),
    ))
}

/// Above the active fonts: how many there are, and a way to turn them all off.
pub fn view_active_bar(state: &AppState) -> Option<Element<'_, Message>> {
    let active = state.active_local_count();
    let is_shown = state.active_view == NavView::Active
        && !state.favorites_only
        && state.selected_collection.is_none();
    if !is_shown || active == 0 {
        return None;
    }
    let installed = state.local_families.len();
    let content = row![
        text("Active Fonts").size(14).color(accent()),
        text(format!("{active} of {installed} in your library"))
            .size(11)
            .color(text_muted()),
        space::horizontal(),
        tip(
            label_btn("Deactivate All", 11.0, text_primary(), 28.0)
                .on_press(Message::AskDeactivateAll)
                .style(ghost_btn_style(false)),
            "Remove all of them from other apps, for a fresh start. They stay in your library."
        ),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    Some(header_bar(content.into()))
}

/// Lies above the fonts and says what they have in common.
fn header_bar(content: Element<'_, Message>) -> Element<'_, Message> {
    notice_bar(content, 8.0, None)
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
                        .font(label_font(false))
                        .size(11)
                        .color(on_accent())
                        .wrapping(Wrapping::None)
                )
                .center_y(Length::Fill)
            )
            .height(Length::Fixed(28.0))
            .padding([0, 12])
            .on_press(Message::ConfirmRenameCollection)
            .style(accent_btn_style()),
            button(
                container(
                    text("Cancel")
                        .font(label_font(false))
                        .size(11)
                        .color(text_muted())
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
                .color(accent())
                .wrapping(Wrapping::None),
            text(stats)
                .size(11)
                .color(text_muted())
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
                tip(
                    action("Deactivate All", active_green()).on_press(set_active),
                    "Remove these fonts from other apps",
                )
            } else {
                tip(
                    label_btn("Activate All", 11.0, on_accent(), 28.0)
                        .on_press(set_active)
                        .style(accent_btn_style()),
                    "Make the installed ones available in other apps",
                )
            })
            .push(tip(
                action("Export .zip", text_primary())
                    .on_press(Message::ExportCollection(col_name.clone())),
                "Save the font files with their licenses, to share or archive them",
            ));
    }
    if !is_renaming {
        actions = actions.push(tip(
            action("Rename", text_primary())
                .on_press(Message::StartRenameCollection(col_name.clone())),
            "Give this collection another name",
        ));
    }
    actions = actions.push(tip(
        action("Delete", text_muted()).on_press(Message::AskDeleteCollection(col_name.clone())),
        "Delete this collection. The fonts stay.",
    ));

    let content = row![left, space::horizontal(), actions]
        .spacing(12)
        .align_y(Alignment::Center);
    Some(header_bar(content.into()))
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
        "Dropped from outside Yafa — your original file will not be modified."
    };

    let header = row![
        text("Font Update / Conflict").size(20).color(warn_amber()),
        space::horizontal(),
        text(if total > 1 {
            format!("1 of {total}")
        } else {
            String::new()
        })
        .size(12)
        .color(text_muted()),
    ]
    .align_y(Alignment::Center);

    let details = container(
        column![
            row![
                caption("Family", 10.0).width(84),
                text(&col.family_slug).size(12).color(text_primary()),
            ]
            .spacing(8),
            row![
                caption("File", 10.0).width(84),
                text(target_name).size(12).color(accent()),
            ]
            .spacing(8),
            row![
                caption("Incoming", 10.0).width(84),
                text(format!(
                    "{source_name}  ({})",
                    short_hash(&col.incoming_sha256)
                ))
                .size(12)
                .color(text_primary()),
            ]
            .spacing(8),
            row![
                caption("Existing", 10.0).width(84),
                text(format!(
                    "In library  ({})",
                    short_hash(&col.existing_sha256)
                ))
                .size(12)
                .color(text_muted()),
            ]
            .spacing(8),
        ]
        .spacing(6),
    )
    .width(Length::Fill)
    .padding(14)
    .style(|_| tile_style(bg_base(), hairline()));

    let primary_actions = row![
        button(
            container(
                text("Update (Replace)")
                    .font(label_font(false))
                    .size(12)
                    .color(on_accent())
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
        .style(accent_btn_style()),
        button(
            container(
                text("Keep both")
                    .font(label_font(false))
                    .size(12)
                    .color(text_primary())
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
                    .font(label_font(false))
                    .size(12)
                    .color(text_muted())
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
                    .font(label_font(false))
                    .size(11)
                    .color(text_muted())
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
            .color(text_primary()),
        details,
        text(origin_note).size(11).color(text_muted()),
        primary_actions,
    ]
    .spacing(14);

    if total > 1 {
        body = body.push(
            row![
                text(format!("Apply to all {total}:"))
                    .size(11)
                    .color(text_muted()),
                button(
                    text("Update all")
                        .font(label_font(false))
                        .size(11)
                        .color(accent())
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
                        .font(label_font(false))
                        .size(11)
                        .color(text_primary())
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
                        .font(label_font(false))
                        .size(11)
                        .color(text_muted())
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
                .style(|_| dialog_style(Some(warn_amber()))),
        )
        .on_press(Message::Noop),
    );

    Some(modal(card, Message::Noop))
}

/// Why there will be a question from Windows. `which` fonts are the reason: "it is".
fn permission_note(which: &str) -> String {
    format!(
        "\n\nWindows will ask for your permission, because {which} installed for everyone on this \
         computer. Other people who use it lose what you move. Programs that bring their own \
         fonts, such as LibreOffice, may install them again with an update."
    )
}

/// Asks before fonts are uninstalled or get other files, or before a lot of them are installed.
/// Enter presses the filled button.
pub fn view_confirm_modal(action: &ConfirmAction, is_cancel_chosen: bool) -> Element<'_, Message> {
    let names: Vec<&str> = match action {
        ConfirmAction::Uninstall(fonts) | ConfirmAction::Deactivate(fonts) => {
            fonts.iter().map(|(_, name)| name.as_str()).collect()
        }
        ConfirmAction::MoveToLibrary { fonts, .. } => {
            fonts.iter().map(|(_, name)| name.as_str()).collect()
        }
        ConfirmAction::Install(fonts) => fonts.iter().map(|(_, name, _)| name.as_str()).collect(),
        ConfirmAction::Rebuild { name, .. } => vec![name],
        ConfirmAction::Resolve { double, .. } => vec![&double.name],
        ConfirmAction::DeleteCollection(_) => Vec::new(),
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
                    .to_string()
            } else {
                "These font families will be deactivated in your OS, removed from favorites and \
                 collections, and their folders will be moved to the Recycle Bin."
                    .to_string()
            },
            "Move to Recycle Bin",
            danger_red(),
        ),
        ConfirmAction::DeleteCollection(name) => (
            format!("Delete the collection \u{201c}{name}\u{201d}?"),
            "Its fonts stay in your library. You can undo this with Ctrl+Z.".to_string(),
            "Delete",
            danger_red(),
        ),
        ConfirmAction::Resolve {
            double,
            needs_admin,
        } => {
            let (title, mut detail, label) = question(double);
            if *needs_admin {
                detail.push_str(&permission_note("it is"));
            }
            (title, detail, label, hairline_hover())
        }
        ConfirmAction::Deactivate(_) => (
            format!("Deactivate {what}?"),
            "Other programs can't use them until you activate them again. They stay in your \
             library, and you can undo this with Ctrl+Z."
                .to_string(),
            "Deactivate",
            hairline_hover(),
        ),
        ConfirmAction::MoveToLibrary {
            fonts,
            for_everyone,
            staying,
        } => {
            let mut detail = "Yafa copies the files into your library and activates them, so \
                              your other apps keep these fonts. The old files then go to the \
                              Recycle Bin."
                .to_string();
            if *for_everyone > 0 {
                let which = match (fonts.len(), *for_everyone) {
                    (1, _) => "it is".to_string(),
                    (all, count) if all == count => "they are".to_string(),
                    (_, 1) => "one of them is".to_string(),
                    (_, count) => format!("{count} of them are"),
                };
                detail.push_str(&permission_note(&which));
            }
            if *staying > 0 {
                let others = plural(*staying, "other selected font");
                let (verb, them) = if *staying == 1 {
                    ("stays", "it")
                } else {
                    ("stay", "them")
                };
                detail.push_str(&format!(
                    "\n\n{others} {verb} as before, because the system or another \
                     program needs {them} there."
                ));
            }
            (
                format!("Move {what} to My Library?"),
                detail,
                "Move",
                hairline_hover(),
            )
        }
        ConfirmAction::Install(_) => (
            format!("Install {what}?"),
            "They are downloaded one after another. You can go on working and cancel at any time."
                .to_string(),
            "Install",
            hairline_hover(),
        ),
        ConfirmAction::Rebuild { rebuild, offer, .. } => {
            let source = offer.provider.display_name();
            let kept = "Favorites, collections, tags and your notes stay as they are.";
            match rebuild {
                Rebuild::Switch(format) => {
                    let (title, files) = match format {
                        FormatPreference::VariablePreferred => (
                            format!("Switch {what} to a variable font?"),
                            "variable font",
                        ),
                        FormatPreference::StaticPreferred => {
                            (format!("Switch {what} to static fonts?"), "static fonts")
                        }
                    };
                    let detail = format!(
                        "The {files} will be downloaded from {source}. The files they replace \
                         go to the Recycle Bin. {kept}"
                    );
                    (title, detail, "Switch", hairline_hover())
                }
                Rebuild::Again(_) | Rebuild::Update(_) => (
                    format!("Download {what} again?"),
                    format!(
                        "The files of this font will be replaced by the current ones from \
                         {source}. {kept}"
                    ),
                    "Download",
                    hairline_hover(),
                ),
            }
        }
    };

    const MAX_LISTED: usize = 8;
    let mut body = column![text(title).size(20).color(text_primary())].spacing(16);
    if names.len() > 1 {
        let mut list = names[..names.len().min(MAX_LISTED)].join(", ");
        if names.len() > MAX_LISTED {
            list.push_str(&format!(" and {} more", names.len() - MAX_LISTED));
        }
        body = body.push(text(list).size(13).color(text_primary()));
    }
    let is_danger = matches!(
        action,
        ConfirmAction::Uninstall(_) | ConfirmAction::DeleteCollection(_)
    );
    let accept = button(
        container(
            text(button_label)
                .font(label_font(false))
                .size(12)
                .color(match (is_danger, is_cancel_chosen) {
                    (true, true) => danger_red(),
                    (true, false) => bg_base(),
                    (false, true) => text_primary(),
                    (false, false) => on_accent(),
                })
                .wrapping(Wrapping::None),
        )
        .center_y(Length::Fill),
    )
    .height(Length::Fixed(34.0))
    .padding([0, 16])
    .on_press(Message::AcceptConfirm);
    let accept = match (is_danger, is_cancel_chosen) {
        (true, _) => accept.style(danger_btn_style(!is_cancel_chosen)),
        (false, true) => accept.style(ghost_btn_style(false)),
        (false, false) => accept.style(accent_btn_style()),
    };
    let cancel = button(
        container(
            text("Cancel")
                .font(label_font(false))
                .size(12)
                .color(if is_cancel_chosen {
                    on_accent()
                } else {
                    text_primary()
                })
                .wrapping(Wrapping::None),
        )
        .center_y(Length::Fill),
    )
    .height(Length::Fixed(34.0))
    .padding([0, 16])
    .on_press(Message::CancelConfirm);
    let cancel = if is_cancel_chosen {
        cancel.style(accent_btn_style())
    } else {
        cancel.style(ghost_btn_style(false))
    };
    body = body.push(text(detail).size(13).color(text_muted())).push(
        row![space::horizontal(), cancel, accept]
            .spacing(10)
            .align_y(Alignment::Center),
    );

    let card = opaque(
        mouse_area(
            container(body)
                .width(Length::Fixed(480.0))
                .padding(26)
                .style(move |_| dialog_style(Some(accent))),
        )
        .on_press(Message::Noop),
    );

    modal(card, Message::CancelConfirm)
}

/// Full-window visual overlay displayed while dragging files over the yafa window.
pub fn view_drag_drop_overlay<'a>() -> Element<'a, Message> {
    let box_content = container(
        column![
            text("Drop fonts to import").size(26).color(accent()),
            text("Accepts .ttf, .otf, .ttc, .zip archives, or folders.")
                .size(13)
                .color(text_primary()),
            text("Your original files stay untouched; copies are filed cleanly into library/.")
                .size(12)
                .color(text_muted()),
        ]
        .spacing(10)
        .align_x(Alignment::Center),
    )
    .padding([40, 56])
    .style(|_| container::Style {
        background: Some(Background::Color(bg_surface())),
        border: Border {
            color: accent(),
            width: 2.0,
            radius: shape().panel.max(4.0).into(),
        },
        ..Default::default()
    });

    container(box_content)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(bg_base().scale_alpha(0.82))),
            ..Default::default()
        })
        .into()
}

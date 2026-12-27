//! The scrolling grid or list of font cards.

use std::collections::HashMap;
use std::fmt;

use iced::mouse::Interaction;
use iced::widget::text::Wrapping;
use iced::widget::{
    Id, button, column, container, image, mouse_area, pick_list, row, slider, space, text,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding};
use yafa_core::LicenseKind;
use yafa_os::SystemFontOrigin;
use yafa_sources::LocalStatus;

use crate::installs::{InstallJob, plural};
use crate::selection::shows_selection_bar;
use crate::specimen_input::SpecimenInput;
use crate::state::{
    AppState, CARD_FOOTER_HEIGHT, CARD_HEADER_HEIGHT, CARD_PADDING, CARD_SPACING, CanvasTheme,
    CardPreviewState, FontCardItem, Message, NavView, PreviewStyleOption, RenderedText,
};
use crate::theme::{
    ACTIVE_GREEN, ACTIVE_GREEN_INK, BG_BASE, CREAM, HAIRLINE, INK_DARK, PAPER_LIGHT, TEXT_MUTED,
    TEXT_PRIMARY, WARN_AMBER, WARN_AMBER_INK, card_action_btn_style, cream_btn_style,
    cream_slider_style, dropdown_style, menu_style, transparent_btn_style,
};
use crate::widgets::{
    horizontal, preview_note, slim_scrollable, specimen_image, truncate_label, view_toggle_switch,
};

pub(crate) fn view_grid<'a>(
    state: &'a AppState,
    scrollable_id: &Id,
    card_preview_input_id: &Id,
    card_handles: &'a HashMap<String, image::Handle>,
    card_preview_handle: Option<&'a image::Handle>,
) -> Element<'a, Message> {
    let cards = state.filtered_cards();
    if cards.is_empty()
        && let Some(label) = state.loading_label()
    {
        return container(text(label).size(18).color(TEXT_MUTED))
            .center(Length::Fill)
            .into();
    }
    if cards.is_empty() {
        let (title, subtitle, cta_label, cta_msg) = if state.has_active_filters() {
            (
                "No matching fonts".to_string(),
                "Try clearing filters, switching from Exact to Fuzzy search, or adjusting your query.".to_string(),
                "Reset All",
                Message::ResetFilters,
            )
        } else if state.favorites_only {
            (
                "No favorites yet".to_string(),
                "Click ☆ on any font card or overview to save your favorites here.".to_string(),
                "Browse Online",
                Message::SelectView(NavView::BrowseOnline),
            )
        } else if let Some(col) = &state.selected_collection {
            (
                format!("Collection '{col}' is empty"),
                "Open any font's overview modal to assign it to this collection.".to_string(),
                "All Fonts",
                Message::SelectCollection(None),
            )
        } else {
            match state.active_view {
                NavView::MyLibrary => (
                    "Your library is empty".to_string(),
                    "Install fonts from Browse Online or drop .ttf/.otf/.zip files into YafaFonts/inbox/.".to_string(),
                    "Browse Online",
                    Message::SelectView(NavView::BrowseOnline),
                ),
                NavView::Active => (
                    "No active fonts".to_string(),
                    "Activate fonts from My Library or install online fonts with Activate on Install enabled.".to_string(),
                    "My Library",
                    Message::SelectView(NavView::MyLibrary),
                ),
                NavView::System => (
                    "No system fonts found".to_string(),
                    "Click Refresh to rescan installed OS and user fonts.".to_string(),
                    "Refresh",
                    Message::RefreshCatalogPressed,
                ),
                NavView::BrowseOnline => (
                    "No online fonts loaded".to_string(),
                    "Enable providers in Settings or click Refresh to sync online catalogs.".to_string(),
                    "Refresh",
                    Message::RefreshCatalogPressed,
                ),
            }
        };

        return container(
            column![
                text(title).size(18).color(TEXT_PRIMARY),
                text(subtitle).size(12).color(TEXT_MUTED),
                button(
                    text(cta_label)
                        .size(12)
                        .color(INK_DARK)
                        .wrapping(Wrapping::None)
                )
                .padding([8, 18])
                .on_press(cta_msg)
                .style(cream_btn_style()),
            ]
            .spacing(10)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into();
    }

    let cols = state.effective_columns();
    let total_rows = cards.len().div_ceil(cols);
    let row_range = state.visible_row_range(cards.len());
    let card_h = state.card_height();
    let top_pad = row_range.start as f32 * card_h;
    let mut bottom_pad = total_rows.saturating_sub(row_range.end) as f32 * card_h;
    if shows_selection_bar(state) {
        // Room to scroll the last row out from under the bar.
        bottom_pad += 84.0;
    }

    let mut list_col = column![space::vertical().height(top_pad)]
        .spacing(0)
        .width(Length::Fill);

    for r in row_range {
        let start = r * cols;
        let end = (start + cols).min(cards.len());
        let mut grid_row = row![].spacing(0).width(Length::Fill);
        for (offset, card) in cards[start..end].iter().enumerate() {
            let look = CardLook::of(state, card, start + offset);
            let handle = card_handles.get(&card.id);
            let preview = state
                .active_preview
                .as_ref()
                .filter(|p| p.card_id == card.id);
            grid_row = grid_row.push(match (preview, state.compact_list) {
                (None, false) => view_card(state, card, handle, look),
                (None, true) => view_compact_row(state, card, handle, look),
                (Some(preview), is_compact) => {
                    let line = preview.rendered.as_ref().zip(card_preview_handle);
                    let editor = view_editor(state, preview, line, card_preview_input_id, look);
                    if is_compact {
                        view_active_compact_row(state, preview, editor, look)
                    } else {
                        view_active_card(state, preview, editor, look)
                    }
                }
            });
        }
        for _ in end..start + cols {
            grid_row = grid_row.push(space::horizontal().height(card_h));
        }
        list_col = list_col.push(grid_row);
    }

    list_col = list_col.push(space::vertical().height(bottom_pad));

    let grid = slim_scrollable(list_col)
        .id(scrollable_id.clone())
        .height(Length::Fill)
        .width(Length::Fill)
        .on_scroll(|viewport| Message::ViewportScrolled {
            offset_y: viewport.absolute_offset().y,
            viewport_height: viewport.bounds().height,
        });
    // Reached by clicks beside the cards.
    mouse_area(grid).on_press(Message::ClearSelection).into()
}

/// The previews have a small margin of their own. This one lines the text around them up.
const TEXT_INSET: f32 = 6.0;

/// Colors of a card in its current state.
#[derive(Clone, Copy)]
struct CardLook {
    background: Color,
    border: Border,
    /// For the most important text.
    ink: Color,
    /// For details, which stand out only while the card is used.
    detail: Color,
    active: Color,
    warning: Color,
    is_highlighted: bool,
}

impl CardLook {
    fn of(state: &AppState, card: &FontCardItem, idx: usize) -> Self {
        let is_selected = state.is_selected(&card.id);
        let is_focused = state.focused_card_idx == Some(idx);
        let is_hovered = state.hovered_card.as_deref() == Some(card.id.as_str());
        let (paper, ink, active, warning) = match state.canvas_theme {
            CanvasTheme::Dark => (BG_BASE, CREAM, ACTIVE_GREEN, WARN_AMBER),
            CanvasTheme::Light => (PAPER_LIGHT, INK_DARK, ACTIVE_GREEN_INK, WARN_AMBER_INK),
        };
        let tint = if is_selected { 0.09 } else { 0.0 };
        let mix = |from: f32, to: f32| from + (to - from) * tint;
        Self {
            background: Color::from_rgb(
                mix(paper.r, ink.r),
                mix(paper.g, ink.g),
                mix(paper.b, ink.b),
            ),
            border: Border {
                color: if is_selected || is_focused {
                    ink
                } else if is_hovered {
                    ink.scale_alpha(0.7)
                } else {
                    HAIRLINE
                },
                width: if is_selected || is_focused { 2.0 } else { 1.0 },
                radius: 0.0.into(),
            },
            ink,
            detail: if is_hovered || is_selected || is_focused {
                ink
            } else {
                TEXT_MUTED
            },
            active,
            warning,
            is_highlighted: is_hovered || is_selected,
        }
    }

    fn style(self) -> impl Fn(&iced::Theme) -> container::Style {
        move |_| container::Style {
            background: Some(Background::Color(self.background)),
            border: self.border,
            ..Default::default()
        }
    }
}

/// Makes a whole card react to the mouse. Buttons and the preview text come first.
fn card_area<'a>(card_id: &str, content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    mouse_area(content)
        .on_press(Message::CardPressed(card_id.to_string()))
        .on_double_click(Message::CardDoubleClicked(card_id.to_string()))
        .on_enter(Message::CardHoverEnter(card_id.to_string()))
        .on_exit(Message::CardHoverExit(card_id.to_string()))
        .into()
}

fn small_text<'a>(content: impl text::IntoFragment<'a>, color: Color) -> text::Text<'a> {
    text(content).size(11).color(color).wrapping(Wrapping::None)
}

/// A button on a card that looks like text.
fn text_btn<'a>(label: &'a str, color: Color, message: Message) -> Element<'a, Message> {
    button(container(small_text(label, color)).center_y(Length::Fill))
        .height(Length::Fixed(CARD_HEADER_HEIGHT))
        .padding([0, 6])
        .on_press(message)
        .style(card_action_btn_style(color))
        .into()
}

fn favorite_and_compare<'a>(
    state: &AppState,
    card: &FontCardItem,
    look: CardLook,
) -> Element<'a, Message> {
    let icon = |icon: &'static str, is_on: bool, message| {
        let color = if is_on { look.ink } else { look.detail };
        button(text(icon).size(12).color(color).wrapping(Wrapping::None))
            .padding([0, 4])
            .on_press(message)
            .style(transparent_btn_style())
    };
    row![
        icon(
            if card.is_favorite { "★" } else { "☆" },
            card.is_favorite,
            Message::ToggleFavorite(card.slug.clone()),
        ),
        icon(
            "⇄",
            state.is_in_compare(&card.slug),
            Message::ToggleCompareFont(card.id.clone()),
        ),
    ]
    .spacing(4)
    .into()
}

/// The sample text of a card that is not being edited.
fn view_specimen<'a>(
    state: &'a AppState,
    card: &'a FontCardItem,
    handle: Option<&'a image::Handle>,
    look: CardLook,
) -> Element<'a, Message> {
    let alignment = state.yafa_state.preferences.preview_alignment;
    let plain = |size: f32, color| {
        text(state.display_text_for_card(&card.name))
            .size(size)
            .color(color)
            .wrapping(Wrapping::None)
    };
    let size = state.effective_render_font_size();
    let content = if let Some(note) = preview_note(state, card.font().as_ref()) {
        let (name, note) = (
            plain((size * 0.64).clamp(14.0, 44.0), TEXT_MUTED),
            text(note)
                .size(10)
                .color(TEXT_MUTED)
                .wrapping(Wrapping::None),
        );
        let content: Element<'a, Message> = if state.compact_list {
            row![name, note]
                .spacing(10)
                .align_y(Alignment::Center)
                .into()
        } else {
            column![name, note].spacing(4).into()
        };
        container(content).padding(Padding::from([0.0, TEXT_INSET]))
    } else if let Some(handle) = handle {
        specimen_image(handle, alignment)
    } else {
        container(plain((size * 0.72).clamp(15.0, 56.0), look.ink))
            .padding(Padding::from([0.0, TEXT_INSET]))
    };
    let content = content
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .align_x(horizontal(alignment))
        .align_y(Alignment::Center);

    // Otherwise the click belongs to the card.
    if state.yafa_state.preferences.edit_previews {
        let is_selecting = state.modifiers.command() || state.modifiers.shift();
        mouse_area(content)
            .on_press(Message::ActivateCardPreview(card.id.clone()))
            .interaction(if is_selecting {
                Interaction::None
            } else {
                Interaction::Text
            })
            .into()
    } else {
        content.into()
    }
}

/// A font card: name and details on top, the font in the middle, actions at the bottom.
fn view_card<'a>(
    state: &'a AppState,
    card: &'a FontCardItem,
    handle: Option<&'a image::Handle>,
    look: CardLook,
) -> Element<'a, Message> {
    let (max_title_chars, max_foundry_chars, view_label) = match state.grid_columns {
        1 => (64, 60, "View Family"),
        2 => (32, 30, "View Family"),
        _ => (18, 18, "View"),
    };

    let mut details = row![].spacing(10).align_y(Alignment::Center);
    if card.style_count > 0 {
        details = details.push(small_text(plural(card.style_count, "style"), look.detail));
    }
    if card.is_variable {
        details = details.push(small_text("Variable", look.detail));
    }
    let header = row![
        text(truncate_label(&card.name, max_title_chars))
            .size(12)
            .color(look.detail)
            .wrapping(Wrapping::None),
        favorite_and_compare(state, card, look),
        space::horizontal(),
        details,
        text_btn(
            view_label,
            look.detail,
            Message::OpenDrawer(card.id.clone())
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let made_by = match card.foundry.as_deref().or(card.designer.as_deref()) {
        Some(name) if !name.trim().is_empty() => Some(name),
        _ if card.source_view == NavView::System => None,
        _ => Some(card.source_name.as_str()),
    };
    let footer = row![]
        .push(made_by.map(|name| {
            let name = truncate_label(name, max_foundry_chars);
            small_text(format!("By {name}"), look.detail)
        }))
        .push(space::horizontal())
        .push(license_warning(card, look))
        .push(build_card_action(state, card, look))
        .spacing(10)
        .align_y(Alignment::Center);

    let specimen = view_specimen(state, card, handle, look);
    card_area(&card.id, card_frame(state, header, specimen, footer, look))
}

/// Stacks the three parts of a card. Edited or not, they are always in the same place.
fn card_frame<'a>(
    state: &AppState,
    header: impl Into<Element<'a, Message>>,
    specimen: impl Into<Element<'a, Message>>,
    footer: impl Into<Element<'a, Message>>,
    look: CardLook,
) -> Element<'a, Message> {
    // There is no margin on the right, as the buttons there have one of their own.
    let bar = |content: Element<'a, Message>, height: f32| {
        container(content)
            .center_y(Length::Fixed(height))
            .width(Length::Fill)
            .padding(Padding::ZERO.left(TEXT_INSET))
    };
    container(
        column![
            bar(header.into(), CARD_HEADER_HEIGHT),
            container(specimen).height(Length::Fixed(state.preview_area_height())),
            bar(footer.into(), CARD_FOOTER_HEIGHT),
        ]
        .spacing(CARD_SPACING),
    )
    .width(Length::Fill)
    .height(Length::Fixed(state.card_height()))
    .padding(CARD_PADDING)
    .style(look.style())
    .into()
}

/// Marks fonts that may not be free for commercial work. OS fonts carry no license data.
fn license_warning<'a>(card: &FontCardItem, look: CardLook) -> Option<Element<'a, Message>> {
    let label = match card.license {
        _ if card.source_view == NavView::System => return None,
        LicenseKind::Unknown => "License unknown",
        LicenseKind::PersonalOnly => "Personal use only",
        _ => return None,
    };
    Some(small_text(label, look.warning).into())
}

/// Installs the font or switches it on and off, or says where it comes from.
fn build_card_action<'a>(
    state: &AppState,
    card: &FontCardItem,
    look: CardLook,
) -> Element<'a, Message> {
    let in_line = |content| {
        container(content)
            .center_y(Length::Fixed(CARD_FOOTER_HEIGHT))
            .padding([0, 8])
    };
    match (card.source_view, card.local_status) {
        (NavView::System, _) => in_line(match card.system_origin {
            Some(SystemFontOrigin::UserInstalled) => small_text("User Installed", look.ink),
            _ => small_text("OS System", look.detail),
        })
        .into(),
        (NavView::BrowseOnline, LocalStatus::NotInstalled) => {
            let install = state.install_job(&card.slug).filter(|job| job.is_running());
            let label = install.map_or_else(|| "Install".to_string(), InstallJob::button_label);
            let color = if install.is_some() || look.is_highlighted {
                look.ink
            } else {
                TEXT_MUTED
            };
            button(in_line(small_text(label, color)))
                .height(Length::Fixed(CARD_FOOTER_HEIGHT))
                .padding(0)
                .on_press_maybe(
                    install
                        .is_none()
                        .then(|| Message::InstallOnlineFamily(card.slug.clone())),
                )
                .style(card_action_btn_style(look.ink))
                .into()
        }
        (_, status) => view_toggle_switch(
            status == LocalStatus::Active,
            "Active",
            "Off",
            look.active,
            Message::ToggleFamilyActive(card.slug.clone()),
        ),
    }
}

/// Dense single-column compact list row displaying many fonts simultaneously:
/// `[ ★ Font Name ]  [ Live Specimen Strip ]  [ Styles · Var ]  [ Action / Origin ]`
fn view_compact_row<'a>(
    state: &'a AppState,
    card: &'a FontCardItem,
    handle: Option<&'a image::Handle>,
    look: CardLook,
) -> Element<'a, Message> {
    let name = row![
        favorite_and_compare(state, card, look),
        text(truncate_label(&card.name, 20))
            .size(12)
            .color(look.ink)
            .wrapping(Wrapping::None),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let styles = match (card.style_count, card.is_variable) {
        (0, true) => "Variable".to_string(),
        (0, false) => String::new(),
        (count, true) => format!("{count} · Var"),
        (count, false) => plural(count, "style"),
    };
    let row = row![
        container(name).width(Length::Fixed(COMPACT_NAME_WIDTH)),
        view_specimen(state, card, handle, look),
    ]
    .push(license_warning(card, look))
    .push(
        container(small_text(styles, look.detail))
            .width(Length::Fixed(62.0))
            .align_x(Alignment::End),
    )
    .push(text_btn(
        "View",
        look.detail,
        Message::OpenDrawer(card.id.clone()),
    ))
    .push(
        container(build_card_action(state, card, look))
            .width(Length::Fixed(98.0))
            .align_x(Alignment::End),
    );
    card_area(&card.id, compact_frame(state, row, look))
}

const COMPACT_NAME_WIDTH: f32 = 210.0;

fn compact_frame<'a>(
    state: &AppState,
    content: row::Row<'a, Message>,
    look: CardLook,
) -> Element<'a, Message> {
    container(content.spacing(12).align_y(Alignment::Center))
        .width(Length::Fill)
        .height(Length::Fixed(state.card_height()))
        .padding([6, 18])
        .style(look.style())
        .into()
}

/// The sample text of a card while it can be edited. It looks the same as before the click.
fn view_editor<'a>(
    state: &'a AppState,
    preview: &'a CardPreviewState,
    line: Option<(&'a RenderedText, &'a image::Handle)>,
    input_id: &Id,
    look: CardLook,
) -> Element<'a, Message> {
    if let Some(note) = preview_note(state, preview.font().as_ref()) {
        return container(text(note).size(12).color(TEXT_MUTED))
            .width(Length::Fill)
            .center_y(Length::Fill)
            .padding(Padding::from([0.0, TEXT_INSET]))
            .into();
    }
    SpecimenInput::new(input_id, &preview.text, line)
        .height(state.preview_area_height())
        .fit_width(state.max_render_width_px() as f32)
        .alignment(state.yafa_state.preferences.preview_alignment)
        .color(look.ink)
        .into()
}

/// A style in the dropdown. Two styles can have the same name.
#[derive(Clone, PartialEq)]
struct StyleChoice {
    idx: usize,
    label: String,
}

impl fmt::Display for StyleChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

/// Which style of the family is shown.
fn view_style_choice<'a>(
    preview: &'a CardPreviewState,
    width: f32,
    look: CardLook,
) -> Element<'a, Message> {
    let choice = |(idx, style): (usize, &PreviewStyleOption)| StyleChoice {
        idx,
        label: truncate_label(&style.label, (width / 6.5) as usize - 3),
    };
    let choices: Vec<_> = preview.styles.iter().enumerate().map(choice).collect();
    let chosen = choices.get(preview.style_idx).cloned();
    pick_list(choices, chosen, |choice| {
        Message::CardPreviewSelectStyle(choice.idx)
    })
    .text_size(11)
    .padding([3, 8])
    .width(Length::Fixed(width))
    .menu_height(Length::Fixed(
        (preview.styles.len() as f32 * 21.0).min(240.0),
    ))
    .style(dropdown_style(look.ink))
    .menu_style(menu_style)
    .into()
}

fn weight_slider<'a>(preview: &CardPreviewState, width: f32) -> Option<Element<'a, Message>> {
    let (min, current, max) = preview.weight_slider()?;
    Some(
        slider(min..=max, current, Message::CardPreviewWeightChanged)
            .step(1.0_f32)
            .width(width)
            .style(cream_slider_style)
            .into(),
    )
}

fn view_active_card<'a>(
    state: &'a AppState,
    preview: &'a CardPreviewState,
    editor: Element<'a, Message>,
    look: CardLook,
) -> Element<'a, Message> {
    let style_width = if state.grid_columns >= 3 {
        132.0
    } else {
        190.0
    };
    let mut header = row![].spacing(8).align_y(Alignment::Center);
    if preview.styles.len() > 1 {
        header = header.push(view_style_choice(preview, style_width, look));
    }
    // The text may say anything now, so this tells which font it is.
    let is_narrow = state.grid_columns >= 3 && preview.styles.len() > 1;
    if !is_narrow {
        let name = truncate_label(&preview.font_name, 24);
        header = header.push(small_text(name, look.ink));
    }
    header = header.push(space::horizontal());
    if let Some(slider) = weight_slider(preview, if state.grid_columns >= 3 { 72.0 } else { 120.0 })
    {
        header = header.push(small_text("Weight", look.ink)).push(slider);
    }
    header = header.push(text_btn("✕", look.ink, Message::CloseCardPreview));

    let footer = row![
        // Its own margin would add to the one of the card.
        container(text_btn(
            "Apply to All",
            look.ink,
            Message::CardPreviewApplyToAll
        ))
        .padding(Padding::ZERO.left(-TEXT_INSET)),
        text_btn("Reset", look.ink, Message::CardPreviewReset),
        space::horizontal(),
        text_btn(
            "View Family",
            look.ink,
            Message::OpenDrawer(preview.card_id.clone())
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    card_area(
        &preview.card_id,
        card_frame(state, header, editor, footer, look),
    )
}

/// The same in a compact list row.
fn view_active_compact_row<'a>(
    state: &'a AppState,
    preview: &'a CardPreviewState,
    editor: Element<'a, Message>,
    look: CardLook,
) -> Element<'a, Message> {
    let title = if preview.styles.len() > 1 {
        view_style_choice(preview, 190.0, look)
    } else {
        small_text(truncate_label(&preview.font_name, 28), look.ink).into()
    };
    let style = container(title).width(Length::Fixed(COMPACT_NAME_WIDTH));
    let row = row![style, editor].push(weight_slider(preview, 84.0)).push(
        row![
            text_btn("All", look.ink, Message::CardPreviewApplyToAll),
            text_btn("Reset", look.ink, Message::CardPreviewReset),
            text_btn(
                "View",
                look.ink,
                Message::OpenDrawer(preview.card_id.clone())
            ),
            text_btn("✕", look.ink, Message::CloseCardPreview),
        ]
        .spacing(2),
    );
    card_area(&preview.card_id, compact_frame(state, row, look))
}

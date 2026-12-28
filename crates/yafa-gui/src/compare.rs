//! Floating Side-by-Side Comparison and Heading/Body Pairing modal.

use std::ops::RangeInclusive;

use iced::widget::text::Wrapping;
use iced::widget::{
    button, column, container, mouse_area, opaque, row, scrollable, slider, space, text, text_input,
};
use iced::{Alignment, Background, Element, Length, Size};

use yafa_core::PreviewAlignment;

use crate::colors::wide_color_button;
use crate::shortcuts::ShortcutAction;
use crate::state::{AppState, CompareChange, CompareFontItem, Message};
use crate::theme::{
    Palette, accent, accent_slider_style, bg_base, bg_surface, choice_btn_style, ghost_btn_style,
    hairline, hairline_border, hairline_hover, minimal_input_style, on_accent,
    slim_scrollbar_style, text_muted, text_primary,
};
use crate::tooltip::{Side, tip, with_tooltip};
use crate::widgets::{
    Picture, horizontal, label_btn, modal, preview_note, slider_reset, specimen_image,
    style_dropdown, truncate_label,
};

pub fn view_compare_modal<'a>(
    state: &'a AppState,
    compare_handle: impl Fn(&str) -> Option<&'a Picture>,
) -> Option<Element<'a, Message>> {
    if !state.show_compare || state.compare_items.is_empty() {
        return None;
    }

    let pairing = state.compare_pairing_mode;
    let mode_btn = |label: &'static str, target: bool, hint: &'static str| {
        let active = pairing == target;
        let button = button(
            container(
                text(label)
                    .size(11)
                    .color(if active { on_accent() } else { text_muted() })
                    .wrapping(Wrapping::None),
            )
            .center_y(Length::Fill),
        )
        .height(Length::Fixed(28.0))
        .padding([0, 12])
        .on_press(Message::SetComparePairingMode(target))
        .style(choice_btn_style(active));
        tip(button, hint)
    };

    let mut header_actions = row![
        mode_btn("Side by Side", false, "The same text in every font"),
        mode_btn(
            "Heading + Body",
            true,
            "The first font as a heading above text in the second one"
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if state.compare_items.len() >= 2 {
        header_actions = header_actions.push(tip(
            label_btn("⇄ Swap", 11.0, accent(), 28.0)
                .padding([0, 10])
                .on_press(Message::SwapCompareOrder)
                .style(ghost_btn_style(false)),
            "Let the first two fonts trade places",
        ));
    }

    header_actions = header_actions
        .push(tip(
            label_btn("Clear All", 11.0, text_muted(), 28.0)
                .padding([0, 10])
                .on_press(Message::ClearCompareFonts)
                .style(ghost_btn_style(false)),
            "Remove all fonts from Compare",
        ))
        .push(with_tooltip(
            button(
                container(
                    text("✕")
                        .size(14)
                        .color(text_muted())
                        .wrapping(Wrapping::None),
                )
                .center(Length::Fill),
            )
            .width(Length::Fixed(32.0))
            .height(Length::Fixed(32.0))
            .padding(0)
            .on_press(Message::CloseCompareModal)
            .style(ghost_btn_style(false)),
            "Close. Your fonts stay in Compare.",
            state.shortcut(ShortcutAction::OpenCompare),
            Side::Below,
        ));

    let header = row![
        column![
            text("Compare & Pair Fonts").size(22).color(text_primary()),
            text(if pairing {
                "Evaluate heading and body copy rhythm together on one canvas."
            } else {
                "Inspect up to 3 typefaces side by side at matching or independent sizes."
            })
            .size(12)
            .color(text_muted()),
        ]
        .spacing(4),
        space::horizontal(),
        header_actions,
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    let canvas = state.canvas_palette();

    let content: Element<'a, Message> = if pairing {
        view_pairing_layout(state, compare_handle, canvas)
    } else {
        view_side_by_side_layout(state, compare_handle, canvas)
    };

    let body = column![header, content].spacing(18);

    let panel = container(
        scrollable(container(body).padding(28))
            .direction(scrollable::Direction::Vertical(
                scrollable::Scrollbar::new()
                    .width(5)
                    .scroller_width(5)
                    .margin(3),
            ))
            .style(slim_scrollbar_style),
    )
    .padding(2)
    .width(Length::Fill)
    .max_width(state.compare_panel_width() as f32)
    .max_height(740.0)
    .style(|_| container::Style {
        background: Some(Background::Color(bg_surface())),
        border: hairline_border(hairline_hover()),
        ..Default::default()
    });

    let modal_card = opaque(mouse_area(panel).on_press(Message::Noop));

    Some(modal(modal_card, Message::CloseCompareModal))
}

fn view_side_by_side_layout<'a>(
    state: &'a AppState,
    compare_handle: impl Fn(&str) -> Option<&'a Picture>,
    canvas: Palette,
) -> Element<'a, Message> {
    let text_row = text_input("Type comparison text…", &state.compare_heading_text)
        .on_input(Message::CompareHeadingTextChanged)
        .size(13)
        .padding([10, 14])
        .width(Length::Fill)
        .style(minimal_input_style);

    // Every preview has the height of the tallest one.
    let heights = state.compare_items.iter().filter_map(|item| {
        let picture = compare_handle(&item.card_id)?;
        Some(picture.size.height)
    });
    let height = heights.fold(248.0, f32::max);
    let mut columns = row![].spacing(12).width(Length::Fill);
    for item in &state.compare_items {
        columns = columns.push(view_compare_column(
            state,
            item,
            compare_handle(&item.card_id),
            state.yafa_state.preferences.preview_alignment,
            height,
            canvas,
        ));
    }

    let text_row = row![text_row, wide_color_button(state)]
        .spacing(10)
        .align_y(Alignment::Center);
    column![text_row, columns].spacing(16).into()
}

fn change(
    item: &CompareFontItem,
    change: fn(f32) -> CompareChange,
) -> impl Fn(f32) -> Message + Clone + use<> {
    let card_id = item.card_id.clone();
    move |value| Message::ChangeCompared {
        card_id: card_id.clone(),
        change: change(value),
    }
}

const ROW_HEIGHT: f32 = 22.0;

/// A slider with its value in front of it, and a button that brings back the initial one.
#[allow(clippy::too_many_arguments)]
fn view_slider<'a>(
    label: String,
    hint: &'static str,
    range: RangeInclusive<f32>,
    step: f32,
    value: f32,
    initial: f32,
    on_change: impl Fn(f32) -> Message + Clone + 'a,
) -> Element<'a, Message> {
    row![
        text(label)
            .size(11)
            .color(text_muted())
            .wrapping(Wrapping::None)
            .width(Length::Fixed(70.0)),
        tip(
            slider(range, value, on_change.clone())
                .step(step)
                .width(Length::Fill)
                .style(accent_slider_style),
            hint
        ),
        slider_reset(value, initial, on_change),
    ]
    .spacing(6)
    .height(Length::Fixed(ROW_HEIGHT))
    .align_y(Alignment::Center)
    .into()
}

fn view_size_slider<'a>(
    item: &CompareFontItem,
    range: RangeInclusive<f32>,
    initial: f32,
) -> Element<'a, Message> {
    let label = format!("Size {:.0}px", item.size_px);
    let on_change = change(item, CompareChange::Size);
    view_slider(
        label,
        "Size of the text",
        range,
        1.0,
        item.size_px,
        initial,
        on_change,
    )
}

fn view_spacing_slider<'a>(item: &CompareFontItem) -> Element<'a, Message> {
    let spacing = item.letter_spacing_em;
    let label = format!("Track {spacing:+.2}");
    let on_change = change(item, CompareChange::LetterSpacing);
    view_slider(
        label,
        "Tracking: the space between all letters",
        -0.08..=0.25,
        0.01,
        spacing,
        0.0,
        on_change,
    )
}

fn view_line_slider<'a>(item: &CompareFontItem) -> Element<'a, Message> {
    let label = format!("Line {:.2}×", item.line_height);
    let on_change = change(item, CompareChange::LineHeight);
    let initial = CompareFontItem::DEFAULT_LINE_HEIGHT;
    view_slider(
        label,
        "Line height, compared to the size of the text",
        1.0..=2.2,
        0.05,
        item.line_height,
        initial,
        on_change,
    )
}

/// Only variable fonts have a weight to choose. If another font beside it is one, this leaves
/// the same space.
fn view_weight_slider<'a>(
    item: &CompareFontItem,
    keep_space: bool,
) -> Option<Element<'a, Message>> {
    let Some(axis) = item.weight_slider() else {
        return keep_space.then(|| space().height(ROW_HEIGHT).into());
    };
    let label = format!("Weight {:.0}", axis.value);
    let on_change = change(item, CompareChange::Weight);
    let range = axis.min..=axis.max;
    Some(view_slider(
        label,
        "Weight of the variable font",
        range,
        1.0,
        axis.value,
        axis.initial,
        on_change,
    ))
}

fn view_style_choice<'a>(item: &CompareFontItem, width: f32) -> Element<'a, Message> {
    const HEIGHT: f32 = 24.0;
    match &item.styles[..] {
        [] => space().height(HEIGHT).into(),
        [only] => container(
            text(truncate_label(&only.label, 28))
                .size(11)
                .color(text_muted())
                .wrapping(Wrapping::None),
        )
        .center_y(Length::Fixed(HEIGHT))
        .into(),
        styles => {
            let card_id = item.card_id.clone();
            style_dropdown(
                styles,
                item.style_idx,
                Size::new(width, HEIGHT),
                text_primary(),
                move |idx| Message::ChangeCompared {
                    card_id: card_id.clone(),
                    change: CompareChange::Style(idx),
                },
            )
        }
    }
}

fn view_compare_column<'a>(
    state: &'a AppState,
    item: &'a CompareFontItem,
    handle: Option<&'a Picture>,
    alignment: PreviewAlignment,
    height: f32,
    canvas: Palette,
) -> Element<'a, Message> {
    let count = state.compare_items.len();
    let sample = &state.compare_heading_text;
    // Then the previews start at the same height in every column.
    let mut items = state.compare_items.iter();
    let has_weights = items.any(|item| item.weight_slider().is_some());
    let initial_size = CompareFontItem::initial_size(false, 0);
    let specimen: Element<'a, Message> = if let Some(note) = preview_note(state, Some(&item.font)) {
        text(note).size(12).color(canvas.text_muted).into()
    } else if let Some(h) = handle {
        specimen_image(h, alignment)
            .height(Length::Fixed(h.size.height))
            .into()
    } else {
        text(if sample.trim().is_empty() {
            &item.name
        } else {
            sample
        })
        .size(item.size_px.clamp(16.0, 48.0))
        .wrapping(Wrapping::WordOrGlyph)
        .color(canvas.text_primary)
        .into()
    };

    let col_header = row![
        column![
            text(truncate_label(&item.name, 24))
                .size(14)
                .color(accent())
                .wrapping(Wrapping::None),
            text(truncate_label(&item.source_name, 26))
                .size(10)
                .color(text_muted())
                .wrapping(Wrapping::None),
        ]
        .spacing(2),
        space::horizontal(),
        tip(
            button(
                text("×")
                    .size(12)
                    .color(text_muted())
                    .wrapping(Wrapping::None),
            )
            .padding([2, 7])
            .on_press(Message::ToggleCompareFont(item.card_id.clone()))
            .style(ghost_btn_style(false)),
            "Remove from Compare"
        ),
    ]
    .align_y(Alignment::Center);

    let controls = column![
        // As wide as the smallest window allows next to two others.
        view_style_choice(item, if count > 2 { 214.0 } else { 300.0 }),
        view_weight_slider(item, has_weights),
        view_size_slider(item, 14.0..=96.0, initial_size),
        view_spacing_slider(item),
    ]
    .spacing(6);

    container(
        column![
            col_header,
            controls,
            container(specimen)
                .width(Length::Fill)
                .height(Length::Fixed(height + 12.0))
                .padding(6)
                .align_x(horizontal(alignment))
                .align_y(Alignment::Center)
                .style(move |_| container::Style {
                    background: Some(Background::Color(canvas.bg_base)),
                    border: hairline_border(hairline()),
                    ..Default::default()
                }),
        ]
        .spacing(10),
    )
    .width(Length::Fill)
    .padding(14)
    .style(|_| container::Style {
        background: Some(Background::Color(bg_base())),
        border: hairline_border(hairline()),
        ..Default::default()
    })
    .into()
}

fn view_pairing_layout<'a>(
    state: &'a AppState,
    compare_handle: impl Fn(&str) -> Option<&'a Picture>,
    canvas: Palette,
) -> Element<'a, Message> {
    let alignment = state.yafa_state.preferences.preview_alignment;
    let heading_item = &state.compare_items[0];
    let Some(body_item) = state.compare_items.get(1) else {
        return container(
            column![
                text("Pin a second font to preview Heading + Body pairing")
                    .size(15)
                    .color(text_primary()),
                text(format!(
                    "Currently pinned: {}. Click the Compare button on one more font card to pair it here.",
                    heading_item.name
                ))
                .size(12)
                .color(text_muted()),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([56, 24])
        .center_x(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(bg_base())),
            border: hairline_border(hairline()),
            ..Default::default()
        })
        .into();
    };

    let inputs = row![
        text_input("Heading copy…", &state.compare_heading_text)
            .on_input(Message::CompareHeadingTextChanged)
            .size(12)
            .padding([8, 12])
            .width(Length::FillPortion(2))
            .style(minimal_input_style),
        text_input("Body paragraph…", &state.compare_body_text)
            .on_input(Message::CompareBodyTextChanged)
            .size(12)
            .padding([8, 12])
            .width(Length::FillPortion(3))
            .style(minimal_input_style),
        wide_color_button(state),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    let has_weights = heading_item.weight_slider().is_some() || body_item.weight_slider().is_some();
    let block = |role: &'static str, item: &'a CompareFontItem, idx: usize| {
        let sizes = if idx == 0 { 18.0..=96.0 } else { 12.0..=40.0 };
        let title = row![
            text(role)
                .size(10)
                .color(text_muted())
                .wrapping(Wrapping::None),
            text(truncate_label(&item.name, 20))
                .size(12)
                .color(accent())
                .wrapping(Wrapping::None),
            space::horizontal(),
            view_style_choice(item, 150.0),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        let sliders = row![
            column![
                view_size_slider(item, sizes, CompareFontItem::initial_size(true, idx)),
                view_weight_slider(item, has_weights),
            ]
            .spacing(4),
            column![view_spacing_slider(item), view_line_slider(item)].spacing(4),
        ]
        .spacing(14);
        container(column![title, sliders].spacing(8))
            .width(Length::Fill)
            .padding([10, 12])
            .style(|_| container::Style {
                background: Some(Background::Color(bg_base())),
                border: hairline_border(hairline()),
                ..Default::default()
            })
    };
    let controls = row![
        block("HEADING", heading_item, 0),
        block("BODY", body_item, 1),
    ]
    .spacing(12);

    let heading_preview: Element<'a, Message> =
        if let Some(note) = preview_note(state, Some(&heading_item.font)) {
            text(note).size(12).color(canvas.text_muted).into()
        } else if let Some(h) = compare_handle(&heading_item.card_id) {
            specimen_image(h, alignment)
                .height(Length::Fixed(h.size.height))
                .into()
        } else {
            text(&state.compare_heading_text)
                .size(heading_item.size_px.clamp(18.0, 56.0))
                .wrapping(Wrapping::WordOrGlyph)
                .color(canvas.text_primary)
                .into()
        };

    let body_preview: Element<'a, Message> =
        if let Some(note) = preview_note(state, Some(&body_item.font)) {
            text(note).size(12).color(canvas.text_muted).into()
        } else if let Some(h) = compare_handle(&body_item.card_id) {
            specimen_image(h, alignment)
                .height(Length::Fixed(h.size.height))
                .into()
        } else {
            text(&state.compare_body_text)
                .size(body_item.size_px.clamp(12.0, 28.0))
                .wrapping(Wrapping::WordOrGlyph)
                .color(canvas.text_primary)
                .into()
        };

    // It only grows for texts that need more space.
    let texts = [heading_item, body_item].map(|item| {
        let picture = compare_handle(&item.card_id);
        picture.map_or(0.0, |picture| picture.size.height)
    });
    let artboard = container(
        column![heading_preview, body_preview]
            .spacing(18)
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fixed(texts.iter().sum::<f32>().max(318.0) + 74.0))
    .padding(28)
    .style(move |_| container::Style {
        background: Some(Background::Color(canvas.bg_base)),
        border: hairline_border(hairline()),
        ..Default::default()
    });

    column![inputs, controls, artboard].spacing(14).into()
}

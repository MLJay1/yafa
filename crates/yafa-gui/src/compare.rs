//! Floating Side-by-Side Comparison and Heading/Body Pairing modal.

use iced::widget::text::Wrapping;
use iced::widget::{
    button, column, container, mouse_area, opaque, row, scrollable, slider, space, text, text_input,
};
use iced::{Alignment, Background, Color, Element, Length};

use yafa_core::PreviewAlignment;

use crate::state::{AppState, CanvasTheme, CompareFontItem, Message};
use crate::theme::{
    BG_BASE, BG_SURFACE, CREAM, HAIRLINE, HAIRLINE_HOVER, INK_DARK, PAPER_LIGHT, TEXT_MUTED,
    TEXT_PRIMARY, choice_btn_style, cream_slider_style, ghost_btn_style, hairline_border,
    minimal_input_style, slim_scrollbar_style,
};
use crate::widgets::{Picture, horizontal, modal, preview_note, specimen_image, truncate_label};

pub fn view_compare_modal<'a>(
    state: &'a AppState,
    compare_handle: impl Fn(&str) -> Option<&'a Picture>,
) -> Option<Element<'a, Message>> {
    if !state.show_compare || state.compare_items.is_empty() {
        return None;
    }

    let pairing = state.compare_pairing_mode;
    let mode_btn = |label: &'static str, target: bool| {
        let active = pairing == target;
        button(
            container(
                text(label)
                    .size(11)
                    .color(if active { INK_DARK } else { TEXT_MUTED })
                    .wrapping(Wrapping::None),
            )
            .center_y(Length::Fill),
        )
        .height(Length::Fixed(28.0))
        .padding([0, 12])
        .on_press(Message::SetComparePairingMode(target))
        .style(choice_btn_style(active))
    };

    let mut header_actions = row![
        mode_btn("Side by Side", false),
        mode_btn("Heading + Body", true),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if state.compare_items.len() >= 2 {
        header_actions = header_actions.push(
            button(
                container(
                    text("⇄ Swap")
                        .size(11)
                        .color(CREAM)
                        .wrapping(Wrapping::None),
                )
                .center_y(Length::Fill),
            )
            .height(Length::Fixed(28.0))
            .padding([0, 10])
            .on_press(Message::SwapCompareOrder)
            .style(ghost_btn_style(false)),
        );
    }

    header_actions = header_actions
        .push(
            button(
                container(
                    text("Clear All")
                        .size(11)
                        .color(TEXT_MUTED)
                        .wrapping(Wrapping::None),
                )
                .center_y(Length::Fill),
            )
            .height(Length::Fixed(28.0))
            .padding([0, 10])
            .on_press(Message::ClearCompareFonts)
            .style(ghost_btn_style(false)),
        )
        .push(
            button(
                container(
                    text("✕")
                        .size(14)
                        .color(TEXT_MUTED)
                        .wrapping(Wrapping::None),
                )
                .center(Length::Fill),
            )
            .width(Length::Fixed(32.0))
            .height(Length::Fixed(32.0))
            .padding(0)
            .on_press(Message::CloseCompareModal)
            .style(ghost_btn_style(false)),
        );

    let header = row![
        column![
            text("Compare & Pair Fonts").size(22).color(TEXT_PRIMARY),
            text(if pairing {
                "Evaluate heading and body copy rhythm together on one canvas."
            } else {
                "Inspect up to 3 typefaces side by side at matching or independent sizes."
            })
            .size(12)
            .color(TEXT_MUTED),
        ]
        .spacing(4),
        space::horizontal(),
        header_actions,
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    let canvas_bg = match state.canvas_theme {
        CanvasTheme::Dark => BG_BASE,
        CanvasTheme::Light => PAPER_LIGHT,
    };
    let canvas_fg = match state.canvas_theme {
        CanvasTheme::Dark => TEXT_PRIMARY,
        CanvasTheme::Light => INK_DARK,
    };

    let content: Element<'a, Message> = if pairing {
        view_pairing_layout(state, compare_handle, canvas_bg, canvas_fg)
    } else {
        view_side_by_side_layout(state, compare_handle, canvas_bg, canvas_fg)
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
    .max_width(960.0)
    .max_height(740.0)
    .style(|_| container::Style {
        background: Some(Background::Color(BG_SURFACE)),
        border: hairline_border(HAIRLINE_HOVER),
        ..Default::default()
    });

    let modal_card = opaque(mouse_area(panel).on_press(Message::Noop));

    Some(modal(modal_card, Message::CloseCompareModal))
}

fn view_side_by_side_layout<'a>(
    state: &'a AppState,
    compare_handle: impl Fn(&str) -> Option<&'a Picture>,
    canvas_bg: Color,
    canvas_fg: Color,
) -> Element<'a, Message> {
    let text_row = text_input("Type comparison text…", &state.compare_heading_text)
        .on_input(Message::CompareHeadingTextChanged)
        .size(13)
        .padding([10, 14])
        .width(Length::Fill)
        .style(minimal_input_style);

    let mut columns = row![].spacing(12).width(Length::Fill);
    for item in &state.compare_items {
        columns = columns.push(view_compare_column(
            state,
            item,
            compare_handle(&item.card_id),
            state.yafa_state.preferences.preview_alignment,
            &state.compare_heading_text,
            canvas_bg,
            canvas_fg,
        ));
    }

    column![text_row, columns].spacing(16).into()
}

fn view_compare_column<'a>(
    state: &'a AppState,
    item: &'a CompareFontItem,
    handle: Option<&'a Picture>,
    alignment: PreviewAlignment,
    sample: &'a str,
    canvas_bg: Color,
    canvas_fg: Color,
) -> Element<'a, Message> {
    let card_id = item.card_id.clone();
    let specimen: Element<'a, Message> = if let Some(note) = preview_note(state, Some(&item.font)) {
        text(note).size(12).color(TEXT_MUTED).into()
    } else if let Some(h) = handle {
        specimen_image(h, alignment)
            .height(Length::Fixed(240.0))
            .into()
    } else {
        text(if sample.trim().is_empty() {
            &item.name
        } else {
            sample
        })
        .size(item.size_px.clamp(16.0, 48.0))
        .wrapping(Wrapping::WordOrGlyph)
        .color(canvas_fg)
        .into()
    };

    let col_header = row![
        column![
            text(truncate_label(&item.name, 24))
                .size(14)
                .color(CREAM)
                .wrapping(Wrapping::None),
            text(truncate_label(&item.source_name, 26))
                .size(10)
                .color(TEXT_MUTED)
                .wrapping(Wrapping::None),
        ]
        .spacing(2),
        space::horizontal(),
        button(
            text("×")
                .size(12)
                .color(TEXT_MUTED)
                .wrapping(Wrapping::None),
        )
        .padding([2, 7])
        .on_press(Message::ToggleCompareFont(item.card_id.clone()))
        .style(ghost_btn_style(false)),
    ]
    .align_y(Alignment::Center);

    let size_row = row![
        text(format!("{:.0}px", item.size_px))
            .size(11)
            .color(TEXT_MUTED)
            .width(38),
        slider(14.0_f32..=96.0_f32, item.size_px, move |v| {
            Message::CompareItemSizeChanged {
                card_id: card_id.clone(),
                size_px: v,
            }
        })
        .step(1.0_f32)
        .width(Length::Fill)
        .style(cream_slider_style),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    container(
        column![
            col_header,
            size_row,
            container(specimen)
                .width(Length::Fill)
                .height(Length::Fixed(260.0))
                .padding(16)
                .align_x(horizontal(alignment))
                .align_y(Alignment::Center)
                .style(move |_| container::Style {
                    background: Some(Background::Color(canvas_bg)),
                    border: hairline_border(HAIRLINE),
                    ..Default::default()
                }),
        ]
        .spacing(10),
    )
    .width(Length::Fill)
    .padding(14)
    .style(|_| container::Style {
        background: Some(Background::Color(BG_BASE)),
        border: hairline_border(HAIRLINE),
        ..Default::default()
    })
    .into()
}

fn view_pairing_layout<'a>(
    state: &'a AppState,
    compare_handle: impl Fn(&str) -> Option<&'a Picture>,
    canvas_bg: Color,
    canvas_fg: Color,
) -> Element<'a, Message> {
    let alignment = state.yafa_state.preferences.preview_alignment;
    let heading_item = &state.compare_items[0];
    let Some(body_item) = state.compare_items.get(1) else {
        return container(
            column![
                text("Pin a second font to preview Heading + Body pairing")
                    .size(15)
                    .color(TEXT_PRIMARY),
                text(format!(
                    "Currently pinned: {}. Click the Compare button on one more font card to pair it here.",
                    heading_item.name
                ))
                .size(12)
                .color(TEXT_MUTED),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([56, 24])
        .center_x(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(BG_BASE)),
            border: hairline_border(HAIRLINE),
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
    ]
    .spacing(10);

    let h_id = heading_item.card_id.clone();
    let b_id_size = body_item.card_id.clone();
    let b_id_lh = body_item.card_id.clone();

    let controls = row![
        row![
            text(format!(
                "HEADING · {}",
                truncate_label(&heading_item.name, 18)
            ))
            .size(10)
            .color(CREAM)
            .wrapping(Wrapping::None),
            text(format!("{:.0}px", heading_item.size_px))
                .size(11)
                .color(TEXT_MUTED)
                .width(34),
            slider(18.0_f32..=96.0_f32, heading_item.size_px, move |v| {
                Message::CompareItemSizeChanged {
                    card_id: h_id.clone(),
                    size_px: v,
                }
            })
            .step(1.0_f32)
            .width(100)
            .style(cream_slider_style),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        space::horizontal(),
        row![
            text(format!("BODY · {}", truncate_label(&body_item.name, 18)))
                .size(10)
                .color(TEXT_PRIMARY)
                .wrapping(Wrapping::None),
            text(format!("{:.0}px", body_item.size_px))
                .size(11)
                .color(TEXT_MUTED)
                .width(34),
            slider(12.0_f32..=40.0_f32, body_item.size_px, move |v| {
                Message::CompareItemSizeChanged {
                    card_id: b_id_size.clone(),
                    size_px: v,
                }
            })
            .step(1.0_f32)
            .width(96)
            .style(cream_slider_style),
            text(format!("{:.2}×", body_item.line_height))
                .size(11)
                .color(TEXT_MUTED)
                .width(36),
            slider(1.0_f32..=2.2_f32, body_item.line_height, move |v| {
                Message::CompareItemLineHeightChanged {
                    card_id: b_id_lh.clone(),
                    line_height: v,
                }
            })
            .step(0.05_f32)
            .width(86)
            .style(cream_slider_style),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    let heading_preview: Element<'a, Message> =
        if let Some(note) = preview_note(state, Some(&heading_item.font)) {
            text(note).size(12).color(TEXT_MUTED).into()
        } else if let Some(h) = compare_handle(&heading_item.card_id) {
            specimen_image(h, alignment)
                .height(Length::Fixed(108.0))
                .into()
        } else {
            text(&state.compare_heading_text)
                .size(heading_item.size_px.clamp(18.0, 56.0))
                .wrapping(Wrapping::WordOrGlyph)
                .color(canvas_fg)
                .into()
        };

    let body_preview: Element<'a, Message> =
        if let Some(note) = preview_note(state, Some(&body_item.font)) {
            text(note).size(12).color(TEXT_MUTED).into()
        } else if let Some(h) = compare_handle(&body_item.card_id) {
            specimen_image(h, alignment)
                .height(Length::Fixed(210.0))
                .into()
        } else {
            text(&state.compare_body_text)
                .size(body_item.size_px.clamp(12.0, 28.0))
                .wrapping(Wrapping::WordOrGlyph)
                .color(canvas_fg)
                .into()
        };

    let artboard = container(
        column![heading_preview, body_preview]
            .spacing(18)
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding(28)
    .style(move |_| container::Style {
        background: Some(Background::Color(canvas_bg)),
        border: hairline_border(HAIRLINE),
        ..Default::default()
    });

    column![inputs, controls, artboard].spacing(14).into()
}

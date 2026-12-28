//! The panel for the colors of previews, and the buttons that open it.

use iced::widget::text::Wrapping;
use iced::widget::{button, column, container, mouse_area, opaque, row, space, text, text_input};
use iced::{Alignment, Background, Color, Element, Length, Padding};
use yafa_core::parse_hex_color;

use crate::state::{AppState, Message, PreviewInk};
use crate::theme::{
    accent, contrast_label, floating_style, ghost_btn_style, hairline, hairline_border,
    minimal_input_style, text_muted, text_primary, warn_amber,
};
use crate::tooltip::tip;
use crate::widgets::label_btn;

/// Pairs of text and background to start with.
const PAIRS: [(&str, u32, u32); 12] = [
    ("Ink", 0x0E0E0E, 0xFAF8DF),
    ("Cream", 0xFAF8DF, 0x0E0E0E),
    ("White", 0x000000, 0xFFFFFF),
    ("Black", 0xFFFFFF, 0x000000),
    ("Newsprint", 0x2B2A27, 0xE4DCC8),
    ("Blueprint", 0xE8F1FF, 0x1B458C),
    ("Forest", 0xF2EFE3, 0x1F3D2B),
    ("Burgundy", 0xF6E7D8, 0x5A1327),
    ("Coral", 0x2A1210, 0xFF8A73),
    ("Sunshine", 0x1C1A12, 0xFFD23F),
    ("Lilac", 0x2B1B4D, 0xD9CCFF),
    ("Slate", 0xD8E1EA, 0x26313D),
];
const PAIRS_IN_A_ROW: usize = 4;

fn rgba(hex: u32) -> [u8; 4] {
    let [_, r, g, b] = hex.to_be_bytes();
    [r, g, b, 255]
}

fn color([r, g, b, _]: [u8; 4]) -> Color {
    Color::from_rgb8(r, g, b)
}

/// A letter in the colors of the previews.
fn sample<'a>(size: f32, ink: Color, paper: Color) -> container::Container<'a, Message> {
    container(text("Aa").size(size).color(ink).wrapping(Wrapping::None)).style(move |_| {
        container::Style {
            background: Some(Background::Color(paper)),
            border: hairline_border(hairline()),
            ..Default::default()
        }
    })
}

const COLORS_HINT: &str = "Try fonts in the colors of your project";
const CONTRAST_HINT: &str = "Contrast of text and background by the web standard WCAG 2.1. Small text needs 4.5:1 for AA and 7:1 for AAA.";

/// Opens the panel, and shows which colors previews have.
pub(crate) fn color_button<'a>(state: &AppState) -> Element<'a, Message> {
    let (ink, paper) = state.canvas_colors();
    let sample = sample(12.0, color(ink), color(paper)).center(Length::Fill);
    let button = button(sample)
        .width(Length::Fixed(34.0))
        .height(Length::Fixed(28.0))
        .padding(3)
        .on_press(Message::ToggleColorPanel)
        .style(ghost_btn_style(state.color_panel.is_some()));
    tip(button, COLORS_HINT)
}

/// Like [`color_button`] for dialogs, where there is room for the contrast of chosen colors.
pub(crate) fn wide_color_button<'a>(state: &AppState) -> Element<'a, Message> {
    let (ink, paper) = state.canvas_colors();
    let (ink, paper) = (color(ink), color(paper));
    let contrast = state.has_preview_colors().then(|| {
        let (label, level) = contrast_label(ink, paper);
        let label = text(label)
            .size(11)
            .color(level.color())
            .wrapping(Wrapping::None);
        tip(label, CONTRAST_HINT)
    });
    let content = row![
        sample(10.0, ink, paper).padding([1, 5]),
        text("Colors")
            .size(11)
            .color(text_primary())
            .wrapping(Wrapping::None),
    ]
    .push(contrast)
    .spacing(8)
    .align_y(Alignment::Center);
    let button = button(container(content).center_y(Length::Fill))
        .height(Length::Fixed(28.0))
        .padding([0, 8])
        .on_press(Message::ToggleColorPanel)
        .style(ghost_btn_style(false));
    tip(button, COLORS_HINT)
}

/// Lies in front of everything at the right edge. A click beside it closes it.
pub(crate) fn view_color_panel(state: &AppState) -> Option<Element<'_, Message>> {
    let panel = state.color_panel.as_ref()?;
    let (ink, paper) = state.canvas_colors();
    let is_custom = state.has_preview_colors();

    let small_btn = |label: &'static str, message: Option<Message>| {
        let color = if message.is_some() {
            text_primary()
        } else {
            text_muted()
        };
        label_btn(label, 11.0, color, 26.0)
            .padding([0, 10])
            .on_press_maybe(message)
            .style(ghost_btn_style(false))
    };
    let header = row![
        text("Preview Colors").size(15).color(text_primary()),
        space::horizontal(),
        small_btn("✕", Some(Message::ToggleColorPanel)),
    ]
    .align_y(Alignment::Center);

    let field = |label: &'static str, input: &str, which: PreviewInk, now: [u8; 4]| {
        let is_valid = parse_hex_color(input).is_some();
        let swatch = container(space::horizontal())
            .width(Length::Fixed(30.0))
            .height(Length::Fixed(30.0))
            .style(move |_| container::Style {
                background: Some(Background::Color(color(now))),
                border: hairline_border(text_muted()),
                ..Default::default()
            });
        row![
            swatch,
            text(label)
                .size(12)
                .color(if is_valid {
                    text_primary()
                } else {
                    warn_amber()
                })
                .width(Length::Fixed(78.0)),
            text_input("#RRGGBB", input)
                .on_input(move |input| Message::PreviewColorTyped(which, input))
                .on_submit(Message::PreviewColorEntered(which))
                .size(12)
                .padding([7, 10])
                .width(Length::Fill)
                .style(minimal_input_style),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
    };
    let is_readable = |input: &str| parse_hex_color(input).is_some();
    let note = if is_readable(&panel.text) && is_readable(&panel.background) {
        let (label, level) = contrast_label(color(ink), color(paper));
        row![
            tip(
                text(label)
                    .size(13)
                    .color(level.color())
                    .wrapping(Wrapping::None),
                CONTRAST_HINT
            ),
            text(level.description()).size(11).color(text_muted()),
        ]
    } else {
        row![
            text("Enter a color like #1B2C3D.")
                .size(12)
                .color(warn_amber())
        ]
    };
    let note = container(note.spacing(10).align_y(Alignment::Center))
        .center_y(Length::Fixed(20.0))
        .width(Length::Fill);

    let pair = |&(name, text_color, background): &(&'static str, u32, u32)| {
        let colors = (rgba(text_color), rgba(background));
        let is_chosen = is_custom && colors == (ink, paper);
        let sample = sample(15.0, color(colors.0), color(colors.1))
            .center_x(Length::Fill)
            .center_y(Length::Fixed(32.0));
        let label = text(name)
            .size(10)
            .color(if is_chosen { accent() } else { text_muted() })
            .wrapping(Wrapping::None);
        button(column![sample, label].spacing(4).align_x(Alignment::Center))
            .width(Length::Fill)
            .padding(4)
            .on_press(Message::ChoosePreviewColors(Some(colors)))
            .style(ghost_btn_style(is_chosen))
            .into()
    };
    let pairs = PAIRS
        .chunks(PAIRS_IN_A_ROW)
        .map(|pairs| row(pairs.iter().map(pair)).spacing(4).into());

    let reset = is_custom.then_some(Message::ChoosePreviewColors(None));
    let swap = Message::ChoosePreviewColors(Some((paper, ink)));
    let content = column![
        header,
        field("Text", &panel.text, PreviewInk::Text, ink),
        field(
            "Background",
            &panel.background,
            PreviewInk::Background,
            paper
        ),
        note,
        column(pairs).spacing(4),
        row![
            tip(
                small_btn("Reset to Theme", reset),
                "Use the colors of the app again"
            ),
            tip(
                small_btn("⇄ Swap", Some(swap)),
                "Exchange text and background"
            ),
        ]
        .spacing(6),
    ]
    .spacing(12);
    let content = container(content)
        .width(Length::Fixed(340.0))
        .padding(16)
        .style(|_| floating_style(text_muted()));

    // Below the button in the bar above the fonts, but out of the way of the text in dialogs.
    let (place, padding) = if state.has_modal_open() {
        (Alignment::End, Padding::new(24.0))
    } else {
        (Alignment::Start, Padding::new(16.0).top(98.0))
    };
    let backdrop = container(opaque(content))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::End)
        .align_y(place)
        .padding(padding);
    Some(opaque(
        mouse_area(backdrop).on_press(Message::ToggleColorPanel),
    ))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn all_pairs_can_be_read_and_are_different() {
        let mut seen = HashSet::new();
        for (name, text, background) in PAIRS {
            let ratio = color(rgba(text)).relative_contrast(color(rgba(background)));
            assert!(ratio >= 7.0, "{name}: {ratio:.2}");
            assert!(seen.insert((text, background)), "{name}");
        }
    }
}

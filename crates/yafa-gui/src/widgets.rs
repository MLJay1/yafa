//! Small building blocks shared by all parts of the window.

use iced::alignment::Horizontal;
use iced::widget::text::Wrapping;
use iced::widget::{button, container, image, mouse_area, opaque, row, scrollable, space, text};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Length, Size};
use yafa_core::PreviewAlignment;

use crate::state::{AppState, Message, NavView, PreviewFont, SpecimenBitmap};
use crate::theme::{
    BG_SURFACE, HAIRLINE, HAIRLINE_HOVER, INK_DARK, TEXT_MUTED, TEXT_PRIMARY, cream_btn_style,
    ghost_btn_style, hairline_border, slim_scrollbar_style,
};

/// Height of a [`view_toggle_switch`].
pub(crate) const TOGGLE_HEIGHT: f32 = 24.0;

/// Unambiguous sliding toggle switch with an explicit label, replacing state-ambiguous buttons.
/// Its colors work on dark and light backgrounds.
pub fn view_toggle_switch<'a>(
    is_on: bool,
    on_label: &'static str,
    off_label: &'static str,
    accent: Color,
    message: Message,
) -> Element<'a, Message> {
    let color = if is_on { accent } else { TEXT_MUTED };
    let knob = container(space::horizontal())
        .width(Length::Fixed(12.0))
        .height(Length::Fixed(12.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(color)),
            border: iced::border::rounded(6),
            ..Default::default()
        });
    let track = container(knob)
        .width(Length::Fixed(32.0))
        .height(Length::Fixed(18.0))
        .padding([0, 3])
        .align_x(if is_on {
            Alignment::End
        } else {
            Alignment::Start
        })
        .align_y(Alignment::Center)
        .style(move |_| container::Style {
            background: Some(Background::Color(color.scale_alpha(if is_on {
                0.24
            } else {
                0.08
            }))),
            border: Border {
                color: color.scale_alpha(if is_on { 1.0 } else { 0.6 }),
                width: 1.0,
                radius: 9.0.into(),
            },
            ..Default::default()
        });

    // Wide enough for both labels, so that nothing moves when it is switched.
    let label_width = (on_label.len().max(off_label.len()) as f32 * 5.7).max(20.0);
    let content = row![
        track,
        text(if is_on { on_label } else { off_label })
            .size(11)
            .color(color)
            .wrapping(Wrapping::None)
            .width(Length::Fixed(label_width)),
    ]
    .spacing(7)
    .align_y(Alignment::Center);

    button(container(content).center_y(Length::Fill))
        .height(Length::Fixed(TOGGLE_HEIGHT))
        .padding([0, 6])
        .on_press(message)
        .style(move |_, status| button::Style {
            background: matches!(status, button::Status::Hovered)
                .then(|| Background::Color(TEXT_MUTED.scale_alpha(0.18))),
            text_color: color,
            border: iced::border::rounded(4),
            ..Default::default()
        })
        .into()
}

/// A button of a certain height with its label in the middle. The style is up to the caller.
pub(crate) fn label_btn<'a>(
    label: impl text::IntoFragment<'a>,
    size: f32,
    color: Color,
    height: f32,
) -> button::Button<'a, Message> {
    let label = text(label).size(size).color(color).wrapping(Wrapping::None);
    button(container(label).center_y(Length::Fill))
        .height(Length::Fixed(height))
        .padding([0, 12])
}

pub(crate) fn small_btn<'a>(
    label: impl text::IntoFragment<'a>,
    message: Message,
    primary: bool,
) -> Element<'a, Message> {
    let color = if primary { INK_DARK } else { TEXT_PRIMARY };
    let btn = button(text(label).size(12).color(color).wrapping(Wrapping::None))
        .padding([5, 12])
        .on_press(message);
    if primary {
        btn.style(cream_btn_style()).into()
    } else {
        btn.style(ghost_btn_style(false)).into()
    }
}

/// Scrolls vertically with a thin bar that only stands out while it is used.
pub(crate) fn slim_scrollable<'a>(
    content: impl Into<Element<'a, Message>>,
) -> scrollable::Scrollable<'a, Message> {
    scrollable(content)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new()
                .width(5)
                .scroller_width(5)
                .margin(3),
        ))
        .style(slim_scrollbar_style)
}

/// Outlined box for modals. Its content scrolls inside the outline and never covers it.
pub(crate) fn modal_panel<'a>(
    content: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
    container(slim_scrollable(content))
        .padding(2)
        .style(|_| container::Style {
            background: Some(Background::Color(BG_SURFACE)),
            border: hairline_border(HAIRLINE_HOVER),
            ..Default::default()
        })
}

pub(crate) fn section_divider<'a>() -> Element<'a, Message> {
    container(space::horizontal())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(|_| container::Style {
            background: Some(Background::Color(HAIRLINE)),
            ..Default::default()
        })
        .into()
}

pub(crate) fn truncate_label(input: &str, max_chars: usize) -> String {
    let mut chars = input.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}…", prefix.trim_end())
    } else {
        prefix
    }
}

/// Why there is no picture of a font, if that won't change by waiting.
pub(crate) fn preview_note(state: &AppState, font: Option<&PreviewFont>) -> Option<&'static str> {
    if font.is_none() {
        Some(if state.active_view == NavView::BrowseOnline {
            "No preview before installing"
        } else {
            "No preview available"
        })
    } else if state.is_preview_failed(font) {
        Some("Preview unavailable")
    } else {
        None
    }
}

/// Centers `card` over a dimmed backdrop that keeps the window behind it from reacting.
pub(crate) fn modal<'a>(
    card: impl Into<Element<'a, Message>>,
    on_backdrop: Message,
) -> Element<'a, Message> {
    opaque(
        mouse_area(
            container(card)
                .center(Length::Fill)
                .padding(24)
                .style(|_| container::Style {
                    background: Some(Background::Color(Color::from_rgba8(0, 0, 0, 0.76))),
                    ..Default::default()
                }),
        )
        .on_press(on_backdrop),
    )
}

/// An image of rendered text, ready to be shown.
#[derive(Debug, Clone)]
pub struct Picture {
    pub handle: image::Handle,
    /// Its size in the interface. On a sharp display the image has more pixels than that.
    pub size: Size,
}

impl Picture {
    pub fn new(bitmap: &SpecimenBitmap) -> Self {
        let pixels = bitmap.rgba.clone();
        Self {
            handle: image::Handle::from_rgba(bitmap.width, bitmap.height, pixels),
            size: bitmap.display_size(),
        }
    }
}

/// An image of rendered text, as large as fits, at the side chosen in the settings.
pub(crate) fn specimen_image<'a>(
    picture: &Picture,
    alignment: PreviewAlignment,
) -> container::Container<'a, Message> {
    let image = image(picture.handle.clone())
        .content_fit(ContentFit::Contain)
        .expand(true);
    let image = container(image)
        .max_width(picture.size.width)
        .max_height(picture.size.height);
    container(image)
        .width(Length::Fill)
        .align_x(horizontal(alignment))
        .align_y(Alignment::Center)
}

pub(crate) fn horizontal(alignment: PreviewAlignment) -> Horizontal {
    match alignment {
        PreviewAlignment::Left => Horizontal::Left,
        PreviewAlignment::Center => Horizontal::Center,
        PreviewAlignment::Right => Horizontal::Right,
    }
}

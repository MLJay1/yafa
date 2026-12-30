//! Small building blocks shared by all parts of the window.

use std::fmt;

use iced::alignment::Horizontal;
use iced::widget::text::Wrapping;
use iced::widget::{
    button, container, image, mouse_area, opaque, pick_list, row, scrollable, space,
};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Length, Padding, Size};
use yafa_core::{Design, PreviewAlignment};

use crate::dashes;
use crate::design::{design, shape};
use crate::lettering::{font, label_font, text};
use crate::state::{
    AppState, GRID_MARGIN, Message, NavView, PreviewFont, PreviewStyleOption, SpecimenBitmap,
};
use crate::theme::{
    accent, accent_btn_style, bg_base, bg_surface, dialog_style, dropdown_style, ghost_btn_style,
    hairline, menu_style, on_accent, shade, slim_scrollbar_style, text_muted, text_primary,
    tile_style,
};
use crate::tooltip::{Side, tip, with_tooltip};

/// Height of a [`view_toggle_switch`].
pub(crate) const TOGGLE_HEIGHT: f32 = 24.0;

/// Unambiguous sliding toggle switch with an explicit label, replacing state-ambiguous buttons.
pub fn view_toggle_switch<'a>(
    is_on: bool,
    on_label: &'static str,
    off_label: &'static str,
    on_color: Color,
    off_color: Color,
    message: Message,
) -> Element<'a, Message> {
    let color = if is_on { on_color } else { off_color };
    let knob_place = if is_on {
        Alignment::End
    } else {
        Alignment::Start
    };
    let track = toggle_track(knob_place, color);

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
                .then(|| Background::Color(off_color.scale_alpha(0.18))),
            text_color: color,
            border: iced::border::rounded(4),
            ..Default::default()
        })
        .into()
}

/// For a [`view_toggle_switch`] that activates fonts.
pub(crate) fn active_hint(is_active: bool) -> &'static str {
    if is_active {
        "Other apps can use it. Click to deactivate."
    } else {
        "Click to activate it for other apps"
    }
}

/// A colored circle.
pub(crate) fn dot<'a>(size: f32, color: Color) -> Element<'a, Message> {
    patch(size, color, size / 2.0)
}

fn patch<'a>(size: f32, color: Color, radius: f32) -> Element<'a, Message> {
    container(space::horizontal())
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_| container::Style {
            background: Some(Background::Color(color)),
            border: iced::border::rounded(radius),
            ..Default::default()
        })
        .into()
}

/// A sliding switch without its label. In the middle it is neither on nor off.
pub(crate) fn toggle_track<'a>(knob_place: Alignment, color: Color) -> Element<'a, Message> {
    let is_off = knob_place == Alignment::Start;
    let on_color = if color.relative_luminance() > 0.3 {
        Color::BLACK.scale_alpha(0.8)
    } else {
        Color::WHITE
    };
    let (knob, knob_color, fill, outline) = match (design(), is_off) {
        (Design::Editorial | Design::Swiss | Design::Terminal, true) => (12.0, color, 0.08, 0.6),
        (Design::Editorial | Design::Swiss | Design::Terminal, false) => (12.0, color, 0.24, 1.0),
        (Design::Standard | Design::Soft | Design::Cupertino, true) => (12.0, color, 0.25, 0.0),
        (Design::Fluent, true) => (10.0, color, 0.0, 0.9),
        (Design::Brutalist, true) => (10.0, color, 0.0, 1.0),
        (_, false) => (12.0, on_color, 1.0, 1.0),
    };
    let is_square = matches!(design(), Design::Terminal | Design::Brutalist);
    let radius: f32 = if is_square { 0.0 } else { 9.0 };
    container(patch(knob, knob_color, radius.min(knob / 2.0)))
        .width(Length::Fixed(32.0))
        .height(Length::Fixed(18.0))
        .padding([0, 3])
        .align_x(knob_place)
        .align_y(Alignment::Center)
        .style(move |_| container::Style {
            background: Some(Background::Color(color.scale_alpha(fill))),
            border: Border {
                color: color.scale_alpha(outline),
                width: shape().line,
                radius: radius.into(),
            },
            ..Default::default()
        })
        .into()
}

/// An entry of a sidebar. In Fluent, a colored mark at its left edge shows which one is open, and
/// in Terminal a prompt.
pub(crate) fn nav_btn<'a>(
    content: impl Into<Element<'a, Message>>,
    active: bool,
    height: f32,
    side_padding: f32,
) -> button::Button<'a, Message> {
    const MARK_WIDTH: f32 = 3.0;
    let has_mark = design() == Design::Fluent;
    let mark = has_mark.then(|| {
        container(space::horizontal())
            .width(Length::Fixed(MARK_WIDTH))
            .height(Length::Fixed(16.0))
            .style(move |_| container::Style {
                background: active.then(|| Background::Color(accent())),
                border: iced::border::rounded(MARK_WIDTH / 2.0),
                ..Default::default()
            })
    });
    let has_prompt = design() == Design::Terminal;
    let prompt = has_prompt.then(|| {
        text(if active { ">" } else { "" })
            .size(14)
            .color(accent())
            .width(Length::Fixed(MARK_WIDTH + 2.0))
    });
    let left = if has_mark || has_prompt {
        0.0
    } else {
        side_padding
    };
    let content = row![]
        .push(mark)
        .push(prompt)
        .push(content)
        .spacing(side_padding - MARK_WIDTH)
        .align_y(Alignment::Center);
    button(container(content).center_y(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fixed(height))
        .padding(Padding::from([0.0, side_padding]).left(left))
}

/// The title of a section or a field.
pub(crate) fn caption<'a>(title: &str, size: f32) -> text::Text<'a> {
    let (title, size) = match design() {
        Design::Editorial | Design::Brutalist => (title.to_uppercase(), size),
        Design::Swiss => (title.to_string(), size + 3.0),
        Design::Terminal => (format!("# {title}"), size + 2.0),
        _ => (title.to_string(), size + 1.0),
    };
    let is_strong = matches!(design(), Design::Swiss | Design::Brutalist);
    text(title)
        .size(size)
        .font(label_font(true))
        .color(if is_strong {
            text_primary()
        } else {
            text_muted()
        })
        .wrapping(Wrapping::None)
}

/// A bar between the controls and the fonts, as wide as the fonts.
pub(crate) fn notice_bar<'a>(
    content: Element<'a, Message>,
    padding: f32,
    outline: Option<Color>,
) -> Element<'a, Message> {
    let bar = container(content)
        .width(Length::Fill)
        .padding([padding, 16.0])
        .style(move |_| {
            let background = match design() {
                Design::Fluent => bg_base(),
                _ => bg_surface(),
            };
            tile_style(background, outline.unwrap_or_else(hairline))
        });
    let margin = match design() {
        Design::Editorial | Design::Swiss | Design::Terminal => Padding::ZERO,
        Design::Standard | Design::Cupertino | Design::Soft | Design::Brutalist => {
            Padding::from([0.0, GRID_MARGIN]).top(10.0)
        }
        Design::Fluent => Padding::from([0.0, GRID_MARGIN]).bottom(4.0),
    };
    container(bar).width(Length::Fill).padding(margin).into()
}

/// A button of a certain height with its label in the middle. The style is up to the caller.
pub(crate) fn label_btn<'a>(
    label: impl text::IntoFragment<'a>,
    size: f32,
    color: Color,
    height: f32,
) -> button::Button<'a, Message> {
    let label = text(label)
        .size(size)
        .font(label_font(false))
        .color(color)
        .wrapping(Wrapping::None);
    button(container(label).center_y(Length::Fill))
        .height(Length::Fixed(height))
        .padding([0, 12])
}

pub(crate) fn small_btn<'a>(
    label: impl text::IntoFragment<'a>,
    message: Message,
    primary: bool,
) -> Element<'a, Message> {
    let color = if primary { on_accent() } else { text_primary() };
    let label = text(label).size(12).font(label_font(false)).color(color);
    let btn = button(label.wrapping(Wrapping::None))
        .padding([5, 12])
        .on_press(message);
    if primary {
        btn.style(accent_btn_style()).into()
    } else {
        btn.style(ghost_btn_style(false)).into()
    }
}

/// Scrolls vertically with a thin bar that only stands out while it is used, and with the middle
/// mouse button.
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
        .auto_scroll(true)
        .style(slim_scrollbar_style)
}

/// Outlined box for modals. Its content scrolls inside the outline and never covers it.
pub(crate) fn modal_panel<'a>(
    content: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
    container(slim_scrollable(content))
        .padding(2)
        .style(|_| dialog_style(None))
}

pub(crate) fn section_divider<'a>() -> Element<'a, Message> {
    if design() == Design::Terminal {
        return dashes::horizontal(hairline()).into();
    }
    let width = if design() == Design::Swiss {
        2.0
    } else {
        shape().line
    };
    container(space::horizontal())
        .width(Length::Fill)
        .height(Length::Fixed(width))
        .style(|_| container::Style {
            background: Some(Background::Color(hairline())),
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

/// Stands where the picture of a font is missing, if that won't change by waiting. If its family
/// has to be downloaded for one, the user can ask for that. See [`FontSourceOffer::package_url`].
///
/// [`FontSourceOffer::package_url`]: yafa_sources::FontSourceOffer::package_url
pub(crate) fn missing_preview<'a>(
    state: &AppState,
    font: Option<&PreviewFont>,
    package_url: Option<&str>,
    size: f32,
    color: Color,
) -> Option<Element<'a, Message>> {
    let note = |note| text(note).size(size).color(color).wrapping(Wrapping::None);
    let Some(url) = package_url else {
        return Some(note(preview_note(state, font)?).into());
    };
    if state.loading_packages.contains(url) {
        return Some(note("Loading preview…").into());
    }
    let label = text("Show Preview")
        .size(size)
        .font(label_font(false))
        .color(text_primary())
        .wrapping(Wrapping::None);
    let show = button(label)
        .padding([3, 9])
        .on_press(Message::ShowPackage(url.to_string()))
        .style(ghost_btn_style(false));
    Some(with_tooltip(
        show,
        "This source has no previews. Downloads the font without installing it",
        None,
        Side::Below,
    ))
}

pub(crate) fn vertical_divider<'a>() -> Element<'a, Message> {
    if design() == Design::Terminal {
        return dashes::vertical(hairline()).into();
    }
    container(space::vertical())
        .width(Length::Fixed(shape().line))
        .height(Length::Fill)
        .style(|_| container::Style::from(hairline()))
        .into()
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
                    background: Some(Background::Color(shade(0.76))),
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

/// The images in the overview of a font. What isn't rendered yet is missing.
#[derive(Default)]
pub struct OverviewPictures<'a> {
    pub specimen: Option<&'a Picture>,
    /// See [`crate::state::DrawerState::waterfall`].
    pub waterfall: Vec<&'a Picture>,
    /// See [`crate::state::DrawerState::glyph_tiles`].
    pub glyphs: Vec<&'a Picture>,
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

/// An entry of a dropdown. Two of them can have the same name.
#[derive(Clone, PartialEq)]
struct Choice {
    idx: usize,
    label: String,
}

impl fmt::Display for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

/// Which style of a family is shown.
pub(crate) fn style_dropdown<'a>(
    styles: &[PreviewStyleOption],
    selected: usize,
    size: Size,
    ink: Color,
    on_select: impl Fn(usize) -> Message + 'a,
) -> Element<'a, Message> {
    let labels = styles.iter().map(|style| style.label.as_str());
    let dropdown = dropdown(labels, Some(selected), size, ink, on_select);
    tip(dropdown, "Weight and style of the preview")
}

/// Chooses one of `labels` by its place among them.
pub(crate) fn dropdown<'a, 'l>(
    labels: impl Iterator<Item = &'l str>,
    selected: Option<usize>,
    size: Size,
    ink: Color,
    on_select: impl Fn(usize) -> Message + 'a,
) -> Element<'a, Message> {
    let choice = |(idx, label)| Choice {
        idx,
        label: truncate_label(label, (size.width / 6.5) as usize - 3),
    };
    let choices: Vec<_> = labels.enumerate().map(choice).collect();
    let count = choices.len();
    let chosen = selected.and_then(|selected| choices.get(selected).cloned());
    const MAX_MENU_HEIGHT: f32 = 260.0;
    // The line of text is a bit higher than its letters. Entries of the menu are as high as the
    // closed dropdown.
    let line_height = 11.0 * 1.3;
    pick_list(choices, chosen, move |choice| on_select(choice.idx))
        .font(font())
        .placeholder("Custom")
        .text_size(11)
        .padding([(size.height - line_height) / 2.0, 8.0])
        .width(Length::Fixed(size.width))
        .menu_height(Length::Fixed(
            (count as f32 * size.height).min(MAX_MENU_HEIGHT),
        ))
        .style(dropdown_style(ink))
        .menu_style(menu_style)
        .into()
}

/// A small button beside a slider that brings back its first value. As long as the slider still
/// has that value there is only an empty space, so nothing moves when the button appears.
pub(crate) fn slider_reset<'a>(
    value: f32,
    initial: f32,
    on_reset: impl Fn(f32) -> Message,
) -> Element<'a, Message> {
    const SIZE: f32 = 22.0;
    if (value - initial).abs() < 0.001 {
        return space().width(SIZE).height(SIZE).into();
    }
    let reset = button(
        container(
            text("↺")
                .font(label_font(false))
                .size(14)
                .wrapping(Wrapping::None),
        )
        .center(Length::Fill),
    )
    .width(Length::Fixed(SIZE))
    .height(Length::Fixed(SIZE))
    .padding(0)
    .on_press(on_reset(initial))
    .style(ghost_btn_style(false));
    tip(reset, "Back to the default")
}

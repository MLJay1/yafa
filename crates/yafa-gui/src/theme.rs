use iced::overlay::menu;
use iced::widget::{button, container, pick_list, scrollable, slider, text_input};
use iced::{Background, Border, Color, Shadow, Theme, Vector, color};

// Fontshare-inspired matte obsidian editorial palette.
pub const BG_BASE: Color = color!(0x0E0E0E);
pub const BG_SURFACE: Color = color!(0x121212);
pub const BG_ELEVATED: Color = color!(0x1C1C1B);
pub const HAIRLINE: Color = color!(0x262626);
pub const HAIRLINE_HOVER: Color = color!(0xE8E6D5);

pub const CREAM: Color = color!(0xFAF8DF);
pub const PAPER_LIGHT: Color = color!(0xF6F4EA);
pub const INK_DARK: Color = color!(0x0E0E0E);

pub const TEXT_PRIMARY: Color = color!(0xF5F4EB);
pub const TEXT_MUTED: Color = color!(0x7E7E78);

pub const ACTIVE_GREEN: Color = color!(0x7FE3A2);
pub const WARN_AMBER: Color = color!(0xF4C97A);
pub const DANGER_RED: Color = color!(0xE07A72);

/// Darker variants for text on [`PAPER_LIGHT`].
pub const ACTIVE_GREEN_INK: Color = color!(0x1F7A43);
pub const WARN_AMBER_INK: Color = color!(0x8A5A00);

pub fn app_theme() -> Theme {
    Theme::Dark
}

/// What lies in front of the fonts, such as a message.
pub fn floating_style(accent: Color) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_ELEVATED)),
        border: hairline_border(accent),
        shadow: Shadow {
            color: Color::BLACK.scale_alpha(0.6),
            offset: Vector::new(0.0, 4.0),
            blur_radius: 18.0,
        },
        ..Default::default()
    }
}

pub fn hairline_border(color: Color) -> Border {
    Border {
        color,
        width: 1.0,
        radius: 0.0.into(),
    }
}

pub fn subtle_border(color: Color) -> Border {
    Border {
        color,
        width: 1.0,
        radius: 4.0.into(),
    }
}

/// A rounded thumb without a track. It gets brighter when pointed at or dragged.
pub fn slim_scrollbar_style(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let opacity = match status {
        scrollable::Status::Dragged { .. } => 0.55,
        scrollable::Status::Hovered {
            is_horizontal_scrollbar_hovered,
            is_vertical_scrollbar_hovered,
            ..
        } if is_horizontal_scrollbar_hovered || is_vertical_scrollbar_hovered => 0.4,
        _ => 0.2,
    };
    let rail = scrollable::Rail {
        background: None,
        border: Border::default(),
        scroller: scrollable::Scroller {
            background: CREAM.scale_alpha(opacity).into(),
            border: iced::border::rounded(3),
        },
    };
    scrollable::Style {
        vertical_rail: rail,
        horizontal_rail: rail,
        ..scrollable::default(theme, status)
    }
}

/// Editorial warm-cream slider matching the matte obsidian palette instead of iced's default blue.
pub fn cream_slider_style(_theme: &Theme, status: slider::Status) -> slider::Style {
    let (handle_bg, radius, filled) = match status {
        slider::Status::Dragged => (TEXT_PRIMARY, 7.0, CREAM),
        slider::Status::Hovered => (TEXT_PRIMARY, 6.5, CREAM),
        slider::Status::Active => (CREAM, 6.0, CREAM.scale_alpha(0.85)),
    };
    slider::Style {
        rail: slider::Rail {
            backgrounds: (Background::Color(filled), Background::Color(HAIRLINE)),
            width: 3.0,
            border: iced::border::rounded(2),
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius },
            background: Background::Color(handle_bg),
            border_width: 1.5,
            border_color: BG_BASE,
        },
    }
}

pub fn cream_btn_style() -> impl Fn(&Theme, button::Status) -> button::Style {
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

pub fn ghost_btn_style(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: Some(Background::Color(
            if active || matches!(status, button::Status::Hovered) {
                BG_ELEVATED
            } else {
                BG_BASE
            },
        )),
        text_color: if active { CREAM } else { TEXT_PRIMARY },
        border: hairline_border(HAIRLINE),
        ..Default::default()
    }
}

pub fn transparent_btn_style() -> impl Fn(&Theme, button::Status) -> button::Style {
    |_, _| button::Style {
        background: None,
        text_color: TEXT_PRIMARY,
        ..Default::default()
    }
}

pub fn card_action_btn_style(
    hover_border: Color,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        if matches!(status, button::Status::Hovered | button::Status::Pressed) {
            button::Style {
                background: Some(Background::Color(hover_border.scale_alpha(0.12))),
                text_color: hover_border,
                border: subtle_border(hover_border),
                ..Default::default()
            }
        } else {
            button::Style {
                background: None,
                text_color: TEXT_PRIMARY,
                ..Default::default()
            }
        }
    }
}

pub fn minimal_input_style(_: &Theme, status: text_input::Status) -> text_input::Style {
    let border_color = match status {
        text_input::Status::Focused { .. } => HAIRLINE_HOVER,
        text_input::Status::Hovered => Color::from_rgb8(0x4A, 0x4A, 0x46),
        _ => Color::TRANSPARENT,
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

pub fn danger_btn_style() -> impl Fn(&Theme, button::Status) -> button::Style {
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

/// One of several choices, filled while it is the chosen one.
pub fn choice_btn_style(chosen: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: Some(Background::Color(if chosen {
            CREAM
        } else if matches!(status, button::Status::Hovered) {
            BG_ELEVATED
        } else {
            BG_BASE
        })),
        text_color: if chosen { INK_DARK } else { TEXT_MUTED },
        border: subtle_border(if chosen { CREAM } else { HAIRLINE }),
        ..Default::default()
    }
}

/// A dropdown that looks like plain text until it is pointed at. `ink` suits what is behind it.
pub fn dropdown_style(ink: Color) -> impl Fn(&Theme, pick_list::Status) -> pick_list::Style {
    move |_, status| {
        let is_used = !matches!(status, pick_list::Status::Active);
        pick_list::Style {
            text_color: ink,
            placeholder_color: ink,
            handle_color: ink.scale_alpha(if is_used { 1.0 } else { 0.6 }),
            background: Background::Color(ink.scale_alpha(if is_used { 0.12 } else { 0.05 })),
            border: hairline_border(ink.scale_alpha(if is_used { 0.6 } else { 0.25 })),
        }
    }
}

pub fn menu_style(_: &Theme) -> menu::Style {
    menu::Style {
        background: Background::Color(BG_ELEVATED),
        border: hairline_border(TEXT_MUTED),
        text_color: TEXT_PRIMARY,
        selected_text_color: INK_DARK,
        selected_background: Background::Color(CREAM),
        shadow: Shadow {
            color: Color::BLACK.scale_alpha(0.5),
            offset: Vector::new(0.0, 4.0),
            blur_radius: 12.0,
        },
    }
}

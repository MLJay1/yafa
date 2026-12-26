use iced::widget::scrollable;
use iced::{Border, Color, Theme, color};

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

pub fn app_theme() -> Theme {
    Theme::Dark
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

//! The colors of the interface.
//!
//! Every theme is a [`Palette`]. [`use_appearance`] chooses the one that the functions named
//! after the colors, such as [`text_primary`], answer with. The view does that before it builds
//! anything, on the thread that also draws the widgets.

use std::cell::Cell;

use iced::overlay::menu;
use iced::widget::{button, container, pick_list, scrollable, slider, text_editor, text_input};
use iced::{Background, Border, Color, Shadow, Theme, Vector, color};
use yafa_core::{AppTheme, Appearance};

use crate::state::CanvasTheme;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub bg_base: Color,
    pub bg_surface: Color,
    pub bg_elevated: Color,
    pub hairline: Color,
    pub hairline_hover: Color,
    /// Fills what is chosen, and colors the most important text.
    pub accent: Color,
    pub on_accent: Color,
    pub text_primary: Color,
    pub text_muted: Color,
    pub active_green: Color,
    pub warn_amber: Color,
    pub danger_red: Color,
}

/// Fontshare-inspired matte black with warm white.
const OBSIDIAN: Palette = Palette {
    bg_base: color!(0x0E0E0E),
    bg_surface: color!(0x121212),
    bg_elevated: color!(0x1C1C1B),
    hairline: color!(0x262626),
    hairline_hover: color!(0xE8E6D5),
    accent: color!(0xFAF8DF),
    on_accent: color!(0x0E0E0E),
    text_primary: color!(0xF5F4EB),
    text_muted: color!(0x7E7E78),
    active_green: color!(0x7FE3A2),
    warn_amber: color!(0xF4C97A),
    danger_red: color!(0xE07A72),
};

/// Dark gray instead of black, which is softer on the eyes.
const GRAPHITE: Palette = Palette {
    bg_base: color!(0x1E1F21),
    bg_surface: color!(0x242528),
    bg_elevated: color!(0x303236),
    hairline: color!(0x3B3D42),
    hairline_hover: color!(0xD5D7DC),
    accent: color!(0xECEDEF),
    on_accent: color!(0x1A1B1D),
    text_primary: color!(0xF0F1F3),
    text_muted: color!(0x989BA2),
    active_green: color!(0x86E0A6),
    warn_amber: color!(0xF2CA80),
    danger_red: color!(0xEE8A82),
};

const MIDNIGHT: Palette = Palette {
    bg_base: color!(0x0B1120),
    bg_surface: color!(0x101829),
    bg_elevated: color!(0x1B2540),
    hairline: color!(0x26324F),
    hairline_hover: color!(0xC4D4F5),
    accent: color!(0xB4CCFF),
    on_accent: color!(0x0B1120),
    text_primary: color!(0xE9EFFB),
    text_muted: color!(0x7F8EAD),
    active_green: color!(0x79E2B0),
    warn_amber: color!(0xF5CC83),
    danger_red: color!(0xF08A8A),
};

const ESPRESSO: Palette = Palette {
    bg_base: color!(0x17110D),
    bg_surface: color!(0x1D1611),
    bg_elevated: color!(0x2B211A),
    hairline: color!(0x3A2D23),
    hairline_hover: color!(0xEAD5BF),
    accent: color!(0xF0C79A),
    on_accent: color!(0x1C130C),
    text_primary: color!(0xF7EBDD),
    text_muted: color!(0x9C8875),
    active_green: color!(0x9FD98C),
    warn_amber: color!(0xF4CF72),
    danger_red: color!(0xEB8372),
};

const PAPER: Palette = Palette {
    bg_base: color!(0xF6F4EA),
    bg_surface: color!(0xFCFBF5),
    bg_elevated: color!(0xE9E6D8),
    hairline: color!(0xD6D2C0),
    hairline_hover: color!(0x45443C),
    accent: color!(0x0E0E0E),
    on_accent: color!(0xFAF8DF),
    text_primary: color!(0x111111),
    text_muted: color!(0x6C6A60),
    active_green: color!(0x1F7A43),
    warn_amber: color!(0x8A5A00),
    danger_red: color!(0xB3352C),
};

const DAYLIGHT: Palette = Palette {
    bg_base: color!(0xFFFFFF),
    bg_surface: color!(0xFAFAFB),
    bg_elevated: color!(0xECEDF0),
    hairline: color!(0xD9DBE0),
    hairline_hover: color!(0x3C4048),
    accent: color!(0x1C4FD6),
    on_accent: color!(0xFFFFFF),
    text_primary: color!(0x14161A),
    text_muted: color!(0x676C76),
    active_green: color!(0x1B7A45),
    warn_amber: color!(0x8A5A00),
    danger_red: color!(0xB9302B),
};

fn mix(from: Color, to: Color, amount: f32) -> Color {
    let mix = |from: f32, to: f32| from + (to - from) * amount;
    Color::from_rgb(mix(from.r, to.r), mix(from.g, to.g), mix(from.b, to.b))
}

impl Palette {
    pub fn of(appearance: Appearance) -> Self {
        let colors = match appearance.theme {
            AppTheme::Obsidian => OBSIDIAN,
            AppTheme::Graphite => GRAPHITE,
            AppTheme::Midnight => MIDNIGHT,
            AppTheme::Espresso => ESPRESSO,
            AppTheme::Paper => PAPER,
            AppTheme::Daylight => DAYLIGHT,
        };
        let extreme = if appearance.theme.is_light() {
            Color::BLACK
        } else {
            Color::WHITE
        };
        colors.with_contrast(appearance.contrast_amount(), extreme)
    }

    /// Moves everything that has to be read or made out towards the color of the main text.
    /// Backgrounds stay as they are, so a theme keeps its character.
    fn with_contrast(self, amount: f32, extreme: Color) -> Self {
        let text = mix(self.text_primary, extreme, amount);
        Self {
            text_primary: text,
            text_muted: mix(self.text_muted, text, amount * 0.65),
            hairline: mix(self.hairline, text, amount * 0.35),
            active_green: mix(self.active_green, text, amount * 0.25),
            warn_amber: mix(self.warn_amber, text, amount * 0.25),
            danger_red: mix(self.danger_red, text, amount * 0.25),
            ..self
        }
    }

    /// The colors for previews with a text and a background of the user's choice.
    pub fn of_two(text: Color, background: Color, contrast: f32) -> Self {
        let between = |amount| mix(background, text, amount);
        let signals = if background.relative_luminance() > 0.18 {
            PAPER
        } else {
            OBSIDIAN
        };
        // How much of the text is needed for a readable result depends on the two colors.
        let muted = (0..5)
            .map(|step| between(0.65 + 0.23 * contrast + 0.05 * step as f32))
            .find(|color| color.relative_contrast(background) >= 4.5);
        Self {
            bg_base: background,
            bg_surface: between(0.03),
            bg_elevated: between(0.1),
            hairline: between(0.18 + 0.3 * contrast),
            hairline_hover: between(0.85),
            accent: text,
            on_accent: background,
            text_primary: text,
            text_muted: muted.unwrap_or_else(|| between(0.9)),
            ..signals
        }
    }

    /// The colors for previews. They can be as dark or light as the theme, or the opposite.
    pub fn of_canvas(appearance: Appearance, canvas: CanvasTheme) -> Self {
        let theme = match (canvas, appearance.theme.is_light()) {
            (CanvasTheme::Dark, true) => AppTheme::Obsidian,
            (CanvasTheme::Light, false) => AppTheme::Paper,
            _ => appearance.theme,
        };
        Self::of(Appearance {
            theme,
            ..appearance
        })
    }
}

/// How well text can be read, by the Web Content Accessibility Guidelines 2.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Legibility {
    Aaa,
    Aa,
    /// Only large text has enough contrast.
    AaLarge,
    Fail,
}

impl Legibility {
    pub fn of(ratio: f32) -> Self {
        match ratio {
            7.0.. => Self::Aaa,
            4.5.. => Self::Aa,
            3.0.. => Self::AaLarge,
            _ => Self::Fail,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Aaa => "AAA",
            Self::Aa => "AA",
            Self::AaLarge => "AA Large",
            Self::Fail => "Fail",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Aaa => "Easy to read in any size.",
            Self::Aa => "Good to read in any size.",
            Self::AaLarge => "Only good to read in large sizes.",
            Self::Fail => "Hard to read.",
        }
    }

    pub fn color(self) -> Color {
        match self {
            Self::Aaa | Self::Aa => active_green(),
            Self::AaLarge => warn_amber(),
            Self::Fail => danger_red(),
        }
    }
}

/// The contrast between two colors, such as `14.2:1 · AAA`.
pub fn contrast_label(text: Color, background: Color) -> (String, Legibility) {
    let ratio = text.relative_contrast(background);
    let level = Legibility::of(ratio);
    // Rounded down, so that 4.49 does not look like the 4.5 it falls short of.
    let shown = (ratio * 10.0 + 0.001).floor() / 10.0;
    (format!("{shown:.1}:1 · {}", level.label()), level)
}

thread_local! {
    static PALETTE: Cell<Palette> = const { Cell::new(OBSIDIAN) };
}

/// Decides on the colors of everything built and drawn on this thread from now on.
pub fn use_appearance(appearance: Appearance) {
    PALETTE.set(Palette::of(appearance));
}

macro_rules! colors {
    ($($name:ident),*) => {
        $(pub fn $name() -> Color {
            PALETTE.get().$name
        })*
    };
}

colors!(
    bg_base,
    bg_surface,
    bg_elevated,
    hairline,
    hairline_hover,
    accent,
    on_accent,
    text_primary,
    text_muted,
    active_green,
    warn_amber,
    danger_red
);

/// Black for shadows and behind dialogs. A light window needs less of it.
pub fn shade(strength: f32) -> Color {
    let is_light = bg_base().relative_luminance() > 0.5;
    Color::BLACK.scale_alpha(strength * if is_light { 0.45 } else { 1.0 })
}

/// For the few things that are not given colors of their own.
pub fn app_theme(theme: AppTheme) -> Theme {
    if theme.is_light() {
        Theme::Light
    } else {
        Theme::Dark
    }
}

/// What lies in front of the fonts, such as a message.
pub fn floating_style(accent: Color) -> container::Style {
    container::Style {
        background: Some(Background::Color(bg_elevated())),
        border: hairline_border(accent),
        shadow: Shadow {
            color: shade(0.6),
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
            background: accent().scale_alpha(opacity).into(),
            border: iced::border::rounded(3),
        },
    };
    scrollable::Style {
        vertical_rail: rail,
        horizontal_rail: rail,
        ..scrollable::default(theme, status)
    }
}

pub fn accent_slider_style(theme: &Theme, status: slider::Status) -> slider::Style {
    slider_style_on(PALETTE.get())(theme, status)
}

/// For a slider that lies on a preview, which can have other colors than the window.
pub fn slider_style_on(colors: Palette) -> impl Fn(&Theme, slider::Status) -> slider::Style {
    move |_, status| {
        let (handle, radius, filled) = match status {
            slider::Status::Dragged => (colors.text_primary, 7.0, colors.accent),
            slider::Status::Hovered => (colors.text_primary, 6.5, colors.accent),
            slider::Status::Active => (colors.accent, 6.0, colors.accent.scale_alpha(0.85)),
        };
        slider::Style {
            rail: slider::Rail {
                backgrounds: (
                    Background::Color(filled),
                    Background::Color(colors.hairline),
                ),
                width: 3.0,
                border: iced::border::rounded(2),
            },
            handle: slider::Handle {
                shape: slider::HandleShape::Circle { radius },
                background: Background::Color(handle),
                border_width: 1.5,
                border_color: colors.bg_base,
            },
        }
    }
}

pub fn accent_btn_style() -> impl Fn(&Theme, button::Status) -> button::Style {
    |_, status| button::Style {
        background: Some(Background::Color(
            if matches!(status, button::Status::Hovered) {
                text_primary()
            } else {
                accent()
            },
        )),
        text_color: on_accent(),
        border: hairline_border(accent()),
        ..Default::default()
    }
}

pub fn ghost_btn_style(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: Some(Background::Color(
            if active || matches!(status, button::Status::Hovered) {
                bg_elevated()
            } else {
                bg_base()
            },
        )),
        text_color: if active { accent() } else { text_primary() },
        border: hairline_border(hairline()),
        ..Default::default()
    }
}

pub fn transparent_btn_style() -> impl Fn(&Theme, button::Status) -> button::Style {
    |_, _| button::Style {
        background: None,
        text_color: text_primary(),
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
                text_color: text_primary(),
                ..Default::default()
            }
        }
    }
}

/// A line of a menu. Stays marked while the menu it opens is there.
pub fn menu_entry_style(
    color: Color,
    is_open: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let is_marked =
            is_open || matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: is_marked.then(|| Background::Color(color.scale_alpha(0.12))),
            text_color: color,
            ..Default::default()
        }
    }
}

pub fn minimal_input_style(_: &Theme, status: text_input::Status) -> text_input::Style {
    let border_color = match status {
        text_input::Status::Focused { .. } => hairline_hover(),
        text_input::Status::Hovered => mix(hairline(), text_primary(), 0.17),
        _ => Color::TRANSPARENT,
    };
    text_input::Style {
        background: Background::Color(bg_base()),
        border: hairline_border(border_color),
        icon: text_muted(),
        placeholder: text_muted(),
        value: text_primary(),
        selection: accent().scale_alpha(0.25),
    }
}

/// For text with several lines, like [`minimal_input_style`].
pub fn minimal_editor_style(theme: &Theme, status: text_editor::Status) -> text_editor::Style {
    let status = match status {
        text_editor::Status::Active => text_input::Status::Active,
        text_editor::Status::Hovered => text_input::Status::Hovered,
        text_editor::Status::Focused { is_hovered } => text_input::Status::Focused { is_hovered },
        text_editor::Status::Disabled => text_input::Status::Disabled,
    };
    let style = minimal_input_style(theme, status);
    text_editor::Style {
        background: style.background,
        border: style.border,
        placeholder: style.placeholder,
        value: style.value,
        selection: style.selection,
    }
}

pub fn danger_btn_style() -> impl Fn(&Theme, button::Status) -> button::Style {
    |_, status| button::Style {
        background: Some(Background::Color(
            if matches!(status, button::Status::Hovered) {
                danger_red().scale_alpha(0.22)
            } else {
                danger_red().scale_alpha(0.10)
            },
        )),
        text_color: danger_red(),
        border: hairline_border(danger_red()),
        ..Default::default()
    }
}

/// One of several choices, filled while it is the chosen one.
pub fn choice_btn_style(chosen: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: Some(Background::Color(if chosen {
            accent()
        } else if matches!(status, button::Status::Hovered) {
            bg_elevated()
        } else {
            bg_base()
        })),
        text_color: if chosen { on_accent() } else { text_muted() },
        border: subtle_border(if chosen { accent() } else { hairline() }),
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
        background: Background::Color(bg_elevated()),
        border: hairline_border(text_muted()),
        text_color: text_primary(),
        selected_text_color: on_accent(),
        selected_background: Background::Color(accent()),
        shadow: Shadow {
            color: shade(0.5),
            offset: Vector::new(0.0, 4.0),
            blur_radius: 12.0,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(theme: AppTheme, contrast: u8) -> Appearance {
        Appearance {
            theme,
            contrast,
            ..Appearance::default()
        }
    }

    fn palettes(contrast: u8) -> impl Iterator<Item = (AppTheme, Palette)> {
        AppTheme::ALL
            .into_iter()
            .map(move |theme| (theme, Palette::of(look(theme, contrast))))
    }

    #[test]
    fn text_can_be_read_in_every_theme() {
        for contrast in [0, 50, 100] {
            for (theme, colors) in palettes(contrast) {
                let grounds = [colors.bg_base, colors.bg_surface];
                let texts = [
                    colors.text_primary,
                    colors.text_muted,
                    colors.accent,
                    colors.active_green,
                    colors.warn_amber,
                    colors.danger_red,
                ];
                for (n, text) in texts.into_iter().enumerate() {
                    for ground in grounds {
                        let ratio = text.relative_contrast(ground);
                        assert!(ratio >= 4.5, "{theme:?}, text {n}: {ratio:.2}");
                    }
                }
                let ratio = colors.on_accent.relative_contrast(colors.accent);
                assert!(ratio >= 4.5, "{theme:?}, on accent: {ratio:.2}");
            }
        }
    }

    #[test]
    fn more_contrast_makes_secondary_text_and_lines_easier_to_see() {
        for ((theme, low), (_, high)) in palettes(0).zip(palettes(100)) {
            let ratio = |text: Color, colors: Palette| text.relative_contrast(colors.bg_base);
            // The strictest level of the web accessibility guidelines asks for 7.
            assert!(ratio(high.text_muted, high) >= 10.0, "{theme:?}");
            assert!(ratio(high.text_muted, high) > ratio(low.text_muted, low) * 1.8);
            assert!(ratio(high.hairline, high) > ratio(low.hairline, low) * 1.5);
            // Secondary text still looks different from the main text.
            assert!(ratio(high.text_muted, high) < ratio(high.text_primary, high) * 0.85);
            assert_eq!(low.bg_base, high.bg_base);
        }
    }

    /// Compared with the results of the contrast checker of WebAIM.
    #[test]
    fn contrast_is_measured_like_in_the_guidelines() {
        let label = |text: u32, background: u32| {
            let color = |rgb: u32| {
                let [_, r, g, b] = rgb.to_be_bytes();
                Color::from_rgb8(r, g, b)
            };
            contrast_label(color(text), color(background)).0
        };
        assert_eq!(label(0x000000, 0xFFFFFF), "21.0:1 · AAA");
        assert_eq!(label(0xFFFFFF, 0x000000), "21.0:1 · AAA");
        assert_eq!(label(0x595959, 0xFFFFFF), "7.0:1 · AAA");
        assert_eq!(label(0x767676, 0xFFFFFF), "4.5:1 · AA");
        // 4.48, which is not enough
        assert_eq!(label(0x777777, 0xFFFFFF), "4.4:1 · AA Large");
        assert_eq!(label(0x949494, 0xFFFFFF), "3.0:1 · AA Large");
        assert_eq!(label(0xFF0000, 0x0000FF), "2.1:1 · Fail");
        assert_eq!(label(0x123456, 0x123456), "1.0:1 · Fail");
    }

    #[test]
    fn the_colors_of_the_user_are_used_as_they_are() {
        let (text, background) = (color!(0x5A1327), color!(0xF6E7D8));
        for contrast in [0.0, 1.0] {
            let colors = Palette::of_two(text, background, contrast);
            assert_eq!((colors.text_primary, colors.bg_base), (text, background));
            let ratio = |color: Color| color.relative_contrast(background);
            assert!(ratio(colors.text_muted) >= 4.5);
            assert!(ratio(colors.text_muted) < ratio(text));
            assert!(ratio(colors.warn_amber) >= 4.5);
        }
    }

    #[test]
    fn a_canvas_is_as_dark_as_its_name_in_every_theme() {
        for theme in AppTheme::ALL {
            let appearance = look(theme, 0);
            let brightness = |canvas| {
                Palette::of_canvas(appearance, canvas)
                    .bg_base
                    .relative_luminance()
            };
            assert!(brightness(CanvasTheme::Dark) < 0.05);
            assert!(brightness(CanvasTheme::Light) > 0.8);
            let own = Palette::of_canvas(appearance, CanvasTheme::matching(theme));
            assert_eq!(own, Palette::of(appearance));
        }
    }
}

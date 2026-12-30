//! The colors of the interface.
//!
//! They are a [`Palette`], in the shapes of a [`Design`]. [`use_appearance`] chooses the one that the functions
//! named after the colors, such as [`text_primary`], answer with. The view does that before it builds
//! anything, on the thread that also draws the widgets.

use std::cell::Cell;

use iced::overlay::menu;
use iced::widget::{button, container, pick_list, scrollable, slider, text_editor, text_input};
use iced::{Background, Border, Color, Shadow, Theme, Vector, color};
use yafa_core::{AppPalette, Appearance, Design};

use crate::design::{design, shape, use_design};
use crate::state::CanvasTheme;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    /// Behind everything.
    pub bg_window: Color,
    /// Behind fonts, and in fields and boxes.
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
    bg_window: color!(0x0E0E0E),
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
    bg_window: color!(0x1E1F21),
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
    bg_window: color!(0x0B1120),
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
    bg_window: color!(0x17110D),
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
    bg_window: color!(0xF6F4EA),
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
    bg_window: color!(0xFFFFFF),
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

/// Soft pink.
const BLOSSOM: Palette = Palette {
    bg_window: color!(0xFBF1F3),
    bg_base: color!(0xFBF1F3),
    bg_surface: color!(0xFEF9FA),
    bg_elevated: color!(0xF4E1E6),
    hairline: color!(0xE8CDD5),
    hairline_hover: color!(0x6B3F4D),
    accent: color!(0x8A3050),
    on_accent: color!(0xFFF7F9),
    text_primary: color!(0x3B2530),
    text_muted: color!(0x7A5E69),
    active_green: color!(0x2C7650),
    warn_amber: color!(0x86560A),
    danger_red: color!(0xB4303A),
};

/// Soft orange.
const APRICOT: Palette = Palette {
    bg_window: color!(0xFCF2E8),
    bg_base: color!(0xFCF2E8),
    bg_surface: color!(0xFEFAF5),
    bg_elevated: color!(0xF6E3D0),
    hairline: color!(0xEACFB5),
    hairline_hover: color!(0x6B4A30),
    accent: color!(0x863C14),
    on_accent: color!(0xFFF8F1),
    text_primary: color!(0x3A291D),
    text_muted: color!(0x7A6250),
    active_green: color!(0x37733F),
    warn_amber: color!(0x85560A),
    danger_red: color!(0xB3352C),
};

/// Soft green.
const MINT: Palette = Palette {
    bg_window: color!(0xEEF6F0),
    bg_base: color!(0xEEF6F0),
    bg_surface: color!(0xF8FCF9),
    bg_elevated: color!(0xDCEBE1),
    hairline: color!(0xC4DACB),
    hairline_hover: color!(0x36584A),
    accent: color!(0x235C46),
    on_accent: color!(0xF4FCF7),
    text_primary: color!(0x1F2F28),
    text_muted: color!(0x566B61),
    active_green: color!(0x1E7346),
    warn_amber: color!(0x815406),
    danger_red: color!(0xB0332F),
};

/// Soft blue.
const SKY: Palette = Palette {
    bg_window: color!(0xEDF4FA),
    bg_base: color!(0xEDF4FA),
    bg_surface: color!(0xF8FBFE),
    bg_elevated: color!(0xDAE7F3),
    hairline: color!(0xC2D5E6),
    hairline_hover: color!(0x35506B),
    accent: color!(0x265383),
    on_accent: color!(0xF5FAFF),
    text_primary: color!(0x1E2C3A),
    text_muted: color!(0x56687A),
    active_green: color!(0x22724A),
    warn_amber: color!(0x815408),
    danger_red: color!(0xB1332F),
};

/// Soft purple.
const LAVENDER: Palette = Palette {
    bg_window: color!(0xF3F0FA),
    bg_base: color!(0xF3F0FA),
    bg_surface: color!(0xFAF8FE),
    bg_elevated: color!(0xE5DFF4),
    hairline: color!(0xD3CAE9),
    hairline_hover: color!(0x4D4170),
    accent: color!(0x624A9E),
    on_accent: color!(0xFAF7FF),
    text_primary: color!(0x2A2438),
    text_muted: color!(0x675F7C),
    active_green: color!(0x277048),
    warn_amber: color!(0x815409),
    danger_red: color!(0xB1313A),
};

/// Pastel colors on a muted purple.
const DUSK: Palette = Palette {
    bg_window: color!(0x211F2C),
    bg_base: color!(0x211F2C),
    bg_surface: color!(0x272533),
    bg_elevated: color!(0x343143),
    hairline: color!(0x474358),
    hairline_hover: color!(0xE3D3EC),
    accent: color!(0xF2C4DC),
    on_accent: color!(0x2A2233),
    text_primary: color!(0xF0EAF6),
    text_muted: color!(0x9A92AE),
    active_green: color!(0xA8DDB5),
    warn_amber: color!(0xF3D3A0),
    danger_red: color!(0xF2A0A4),
};

fn mix(from: Color, to: Color, amount: f32) -> Color {
    let mix = |from: f32, to: f32| from + (to - from) * amount;
    Color::from_rgb(mix(from.r, to.r), mix(from.g, to.g), mix(from.b, to.b))
}

impl Palette {
    pub fn of(appearance: Appearance) -> Self {
        let colors = match appearance.palette {
            AppPalette::Obsidian => OBSIDIAN,
            AppPalette::Graphite => GRAPHITE,
            AppPalette::Midnight => MIDNIGHT,
            AppPalette::Espresso => ESPRESSO,
            AppPalette::Paper => PAPER,
            AppPalette::Daylight => DAYLIGHT,
            AppPalette::Blossom => BLOSSOM,
            AppPalette::Apricot => APRICOT,
            AppPalette::Mint => MINT,
            AppPalette::Sky => SKY,
            AppPalette::Lavender => LAVENDER,
            AppPalette::Dusk => DUSK,
        };
        let extreme = if appearance.palette.is_light() {
            Color::BLACK
        } else {
            Color::WHITE
        };
        let colors = match appearance.design {
            Design::Fluent => colors.in_layers(appearance.palette.is_light()),
            Design::Cupertino => colors.with_sidebar(),
            Design::Terminal => colors.with_lines(colors.text_muted, 0.45),
            Design::Swiss => colors.with_lines(colors.text_primary, 0.7).flat(),
            Design::Brutalist => colors.with_lines(colors.text_primary, 0.9),
            Design::Editorial | Design::Standard | Design::Soft => colors,
        };
        colors.with_contrast(appearance.contrast_amount(), extreme)
    }

    /// What lies further in front is lighter, like in Windows 11: the window, the area with the
    /// fonts, and then the cards and buttons on it.
    fn in_layers(self, is_light: bool) -> Self {
        let (window, front) = if is_light {
            (mix(self.bg_surface, self.bg_elevated, 0.7), self.bg_base)
        } else {
            let front = mix(self.bg_surface, self.bg_elevated, 0.6);
            (self.bg_base, front)
        };
        Self {
            bg_window: window,
            bg_base: front,
            text_muted: mix(self.text_muted, self.text_primary, 0.2),
            ..self
        }
    }

    /// The sidebar, which is as dark as the window, stands out from the area with the fonts.
    fn with_sidebar(self) -> Self {
        Self {
            bg_window: mix(self.bg_surface, self.bg_elevated, 0.55),
            text_muted: mix(self.text_muted, self.text_primary, 0.2),
            ..self
        }
    }

    /// One background for everything, so that only lines and type divide it.
    fn flat(self) -> Self {
        Self {
            bg_base: self.bg_window,
            bg_surface: self.bg_window,
            ..self
        }
    }

    /// Outlines and lines that are closer to `color`.
    fn with_lines(self, color: Color, amount: f32) -> Self {
        Self {
            hairline: mix(self.hairline, color, amount),
            ..self
        }
    }

    /// Moves everything that has to be read or made out towards the color of the main text.
    /// Backgrounds stay as they are, so a palette keeps its character.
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
            bg_window: background,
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

    /// The colors for previews. They can be as dark or light as the window, or the opposite.
    pub fn of_canvas(appearance: Appearance, canvas: CanvasTheme) -> Self {
        let palette = match (canvas, appearance.palette.is_light()) {
            (CanvasTheme::Dark, true) => AppPalette::Obsidian,
            (CanvasTheme::Light, false) => AppPalette::Paper,
            _ => appearance.palette,
        };
        Self::of(Appearance {
            palette,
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

/// Decides on the colors and shapes of everything built and drawn on this thread from now on.
pub fn use_appearance(appearance: Appearance) {
    PALETTE.set(Palette::of(appearance));
    use_design(appearance.design);
}

macro_rules! colors {
    ($($name:ident),*) => {
        $(pub fn $name() -> Color {
            PALETTE.get().$name
        })*
    };
}

colors!(
    bg_window,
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
pub fn app_theme(palette: AppPalette) -> Theme {
    if palette.is_light() {
        Theme::Light
    } else {
        Theme::Dark
    }
}

/// What lies in front of the fonts, such as a menu. A message can have an outline that stands
/// out.
pub fn floating_style(outline: Option<Color>) -> container::Style {
    let soft = |strength, distance, blur_radius| Shadow {
        color: shade(strength),
        offset: Vector::new(0.0, distance),
        blur_radius,
    };
    let (usual, shadow) = match design() {
        Design::Editorial => (text_muted(), soft(0.6, 4.0, 18.0)),
        Design::Standard | Design::Fluent | Design::Cupertino => {
            (soft_line(), soft(0.45, 4.0, 24.0))
        }
        Design::Soft => (Color::TRANSPARENT, soft(0.5, 8.0, 32.0)),
        Design::Swiss | Design::Terminal => (text_muted(), Shadow::default()),
        Design::Brutalist => (hairline(), hard_shadow(5.0)),
    };
    container::Style {
        background: Some(Background::Color(floating_bg())),
        border: border(outline.unwrap_or(usual), shape().floating),
        shadow,
        ..Default::default()
    }
}

fn floating_bg() -> Color {
    match design() {
        Design::Editorial => bg_elevated(),
        // Buttons have to stand out from it.
        _ => bg_surface(),
    }
}

/// Below the cards of the designs that need it to tell them from the background.
pub fn card_shadow() -> Shadow {
    match design() {
        Design::Soft => Shadow {
            color: shade(0.35),
            offset: Vector::new(0.0, 2.0),
            blur_radius: 10.0,
        },
        Design::Brutalist => hard_shadow(4.0),
        _ => Shadow::default(),
    }
}

/// Like a second sheet behind the first one.
fn hard_shadow(distance: f32) -> Shadow {
    Shadow {
        color: hairline(),
        offset: Vector::new(distance, distance),
        blur_radius: 0.0,
    }
}

/// A dialog in front of the dimmed window.
pub fn dialog_style(outline: Option<Color>) -> container::Style {
    let usual = match design() {
        Design::Editorial | Design::Swiss | Design::Terminal => hairline_hover(),
        Design::Standard | Design::Fluent | Design::Cupertino => soft_line(),
        Design::Soft => Color::TRANSPARENT,
        Design::Brutalist => hairline(),
    };
    container::Style {
        background: Some(Background::Color(bg_surface())),
        border: border(outline.unwrap_or(usual), shape().panel),
        ..Default::default()
    }
}

/// An outlined part of a page or a dialog.
pub fn tile_style(background: Color, outline: Color) -> container::Style {
    let is_boxed = !matches!(design(), Design::Soft | Design::Swiss) || outline != hairline();
    let outline = if is_boxed {
        outline
    } else {
        Color::TRANSPARENT
    };
    container::Style {
        background: Some(Background::Color(background)),
        border: border(outline, shape().tile),
        ..Default::default()
    }
}

/// Something small that is as round as a button, but isn't one.
pub fn control_label_style(background: Color, outline: Color) -> container::Style {
    container::Style {
        background: Some(Background::Color(background)),
        border: control_border(outline),
        ..Default::default()
    }
}

/// The bars above the fonts. Editorial draws a box around each of them.
pub fn bar_style() -> container::Style {
    match design() {
        Design::Editorial => tile_style(bg_window(), hairline()),
        _ => container::Style::default(),
    }
}

/// The left side of the window or of the settings.
pub fn sidebar_style() -> container::Style {
    match design() {
        Design::Editorial => tile_style(bg_window(), hairline()),
        Design::Standard | Design::Soft => container::Style::from(bg_surface()),
        _ => container::Style::from(bg_window()),
    }
}

/// The same in the settings, inside the outline of the dialog.
pub fn settings_sidebar_style() -> container::Style {
    let mut style = sidebar_style();
    style.border = Border {
        radius: iced::border::left((shape().panel - 1.0).max(0.0)),
        ..Border::default()
    };
    if matches!(design(), Design::Standard | Design::Soft) {
        style.background = Some(Background::Color(bg_base()));
    }
    style
}

/// The right side of the window, with the fonts.
pub fn content_style() -> container::Style {
    container::Style {
        border: content_corner(CONTENT_LINE),
        ..container::Style::from(content_bg())
    }
}

/// In Fluent, a line separates the content from the sidebar and the title bar. It lies around
/// [`content_style`], as nothing should be at the edges of the window.
pub fn content_edge_style() -> container::Style {
    container::Style {
        border: content_corner(0.0),
        ..container::Style::from(hairline())
    }
}

/// How wide that line is.
pub const CONTENT_LINE: f32 = 1.0;

fn content_corner(inset: f32) -> Border {
    let radius = match design() {
        Design::Fluent => shape().panel - inset,
        _ => 0.0,
    };
    Border {
        radius: iced::border::top_left(radius),
        ..Border::default()
    }
}

pub fn content_bg() -> Color {
    match design() {
        Design::Fluent => bg_surface(),
        Design::Cupertino => bg_base(),
        _ => bg_window(),
    }
}

/// Between the usual lines and secondary text.
fn soft_line() -> Color {
    mix(hairline(), text_muted(), 0.3)
}

fn border(color: Color, radius: f32) -> Border {
    Border {
        color,
        width: shape().line,
        radius: radius.into(),
    }
}

/// The outline of buttons and fields.
pub fn control_border(color: Color) -> Border {
    border(color, shape().control)
}

/// The outline of one of several choices.
fn choice_border(color: Color) -> Border {
    border(color, shape().choice)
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
        // The mark at the place where scrolling with the middle mouse button has begun.
        auto_scroll: scrollable::AutoScroll {
            background: bg_surface().into(),
            border: Border {
                color: hairline(),
                width: 1.0,
                radius: 20.0.into(),
            },
            shadow: Default::default(),
            icon: text_primary(),
        },
        ..scrollable::default(theme, status)
    }
}

pub fn accent_slider_style(theme: &Theme, status: slider::Status) -> slider::Style {
    slider_style_on(PALETTE.get())(theme, status)
}

/// For a slider that lies on a preview, which can have other colors than the window.
pub fn slider_style_on(colors: Palette) -> impl Fn(&Theme, slider::Status) -> slider::Style {
    move |_, status| {
        let is_fluent = design() == Design::Fluent;
        let rest = match design() {
            // Their lines are too strong for something that is not filled.
            Design::Swiss | Design::Brutalist => colors.text_muted.scale_alpha(0.4),
            _ => colors.hairline,
        };
        let (handle, radius, filled) = match status {
            // There, a colored dot in a ring grows under the mouse.
            _ if is_fluent => (colors.accent, 9.0, colors.accent),
            slider::Status::Dragged => (colors.text_primary, 7.0, colors.accent),
            slider::Status::Hovered => (colors.text_primary, 6.5, colors.accent),
            slider::Status::Active => (colors.accent, 6.0, colors.accent.scale_alpha(0.85)),
        };
        let (rail, ring, ring_color) = match (design(), status) {
            (Design::Editorial | Design::Terminal, _) => (3.0, 1.5, colors.bg_base),
            (Design::Standard | Design::Cupertino, _) => (4.0, 0.0, colors.bg_base),
            (Design::Soft, _) => (6.0, 0.0, colors.bg_base),
            (Design::Swiss, _) => (1.0, 0.0, colors.bg_base),
            (Design::Brutalist, _) => (4.0, 2.0, colors.text_primary),
            (Design::Fluent, slider::Status::Active) => (4.0, 4.5, colors.bg_elevated),
            (Design::Fluent, slider::Status::Hovered) => (4.0, 3.0, colors.bg_elevated),
            (Design::Fluent, slider::Status::Dragged) => (4.0, 5.0, colors.bg_elevated),
        };
        slider::Style {
            rail: slider::Rail {
                backgrounds: (Background::Color(filled), Background::Color(rest)),
                width: rail,
                border: iced::border::rounded(2),
            },
            handle: slider::Handle {
                shape: match design() {
                    Design::Terminal | Design::Brutalist => slider::HandleShape::Rectangle {
                        width: radius as u16 + 2,
                        border_radius: 0.0.into(),
                    },
                    _ => slider::HandleShape::Circle { radius },
                },
                background: Background::Color(handle),
                border_width: ring,
                border_color: ring_color,
            },
        }
    }
}

pub fn accent_btn_style() -> impl Fn(&Theme, button::Status) -> button::Style {
    |_, status| {
        let is_used = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let fill = match design() {
            Design::Editorial if status == button::Status::Hovered => text_primary(),
            _ if is_used => mix(accent(), bg_base(), 0.12),
            _ => accent(),
        };
        button::Style {
            background: Some(Background::Color(fill)),
            text_color: on_accent(),
            border: control_border(match design() {
                Design::Editorial => accent(),
                Design::Brutalist => hairline(),
                _ => fill,
            }),
            ..Default::default()
        }
    }
}

pub fn ghost_btn_style(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: Some(Background::Color(control_fill(
            active || matches!(status, button::Status::Hovered),
        ))),
        text_color: if active { accent() } else { text_primary() },
        border: control_border(control_line()),
        shadow: lower_edge(),
        ..Default::default()
    }
}

/// Buttons that are not in an accent color. Some designs fill them instead of outlining them.
fn control_fill(is_marked: bool) -> Color {
    match (shape().is_filled, is_marked) {
        // They have to stand out from the tinted sidebar as well.
        (true, _) if design() == Design::Cupertino => {
            let amount = if is_marked { 0.16 } else { 0.07 };
            mix(bg_elevated(), text_primary(), amount)
        }
        (true, false) => mix(bg_base(), bg_elevated(), 0.8),
        (true, true) => mix(bg_elevated(), text_primary(), 0.1),
        (_, false) => bg_base(),
        (_, true) => bg_elevated(),
    }
}

pub fn control_line() -> Color {
    if shape().is_filled || design() == Design::Swiss {
        Color::TRANSPARENT
    } else {
        hairline()
    }
}

/// Buttons in Windows 11 have a slightly darker line at the bottom. In Swiss, that is all there
/// is of a button.
fn lower_edge() -> Shadow {
    match design() {
        Design::Fluent | Design::Cupertino => underline(shade(0.3), 1.0),
        Design::Swiss => underline(hairline(), 1.0),
        Design::Brutalist => hard_shadow(2.0),
        _ => Shadow::default(),
    }
}

/// Only to be seen below something with a background.
fn underline(color: Color, width: f32) -> Shadow {
    Shadow {
        color,
        offset: Vector::new(0.0, width),
        blur_radius: 0.0,
    }
}

/// An entry of the sidebar.
pub fn nav_btn_style(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        if matches!(design(), Design::Editorial | Design::Brutalist) {
            return if active {
                accent_btn_style()(theme, status)
            } else {
                ghost_btn_style(false)(theme, status)
            };
        }
        let is_used = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let fill = match (design(), active, is_used) {
            (_, false, false) => None,
            (Design::Swiss | Design::Terminal, true, false) => None,
            (Design::Standard | Design::Soft, true, _) => Some(accent().scale_alpha(0.14)),
            (Design::Cupertino, true, _) => Some(accent()),
            (_, true, _) => Some(text_primary().scale_alpha(0.09)),
            (_, false, true) => Some(text_primary().scale_alpha(0.06)),
        };
        button::Style {
            background: fill.map(Background::Color),
            text_color: nav_ink(active),
            border: iced::border::rounded(shape().control),
            ..Default::default()
        }
    }
}

/// The text on [`nav_btn_style`].
pub fn nav_ink(active: bool) -> Color {
    match design() {
        Design::Editorial | Design::Brutalist | Design::Cupertino if active => on_accent(),
        Design::Standard | Design::Soft | Design::Swiss | Design::Terminal if active => accent(),
        // Without a fill, only the ink tells which one is open.
        Design::Swiss | Design::Terminal => text_muted(),
        _ => text_primary(),
    }
}

/// Without a fill of its own. Except in Editorial, it can be seen that it is a button.
pub fn transparent_btn_style() -> impl Fn(&Theme, button::Status) -> button::Style {
    |_, status| {
        let is_marked = design() != Design::Editorial
            && matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: is_marked.then(|| Background::Color(text_primary().scale_alpha(0.08))),
            text_color: text_primary(),
            border: iced::border::rounded(shape().control),
            ..Default::default()
        }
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
                border: match design() {
                    Design::Editorial | Design::Terminal | Design::Brutalist => {
                        choice_border(hover_border)
                    }
                    _ => iced::border::rounded(shape().choice),
                },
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
            border: iced::border::rounded(shape().control),
            ..Default::default()
        }
    }
}

pub fn minimal_input_style(_: &Theme, status: text_input::Status) -> text_input::Style {
    let border_color = match (design(), status) {
        (Design::Editorial, text_input::Status::Focused { .. }) => hairline_hover(),
        (_, text_input::Status::Focused { .. }) => accent(),
        (_, text_input::Status::Hovered) => mix(hairline(), text_primary(), 0.17),
        (Design::Fluent | Design::Cupertino | Design::Terminal | Design::Brutalist, _) => {
            hairline()
        }
        _ => Color::TRANSPARENT,
    };
    // Without an outline or a line below it, a field needs a fill to be found.
    let fill = control_fill(design() == Design::Swiss);
    text_input::Style {
        background: Background::Color(fill),
        border: control_border(border_color),
        icon: text_muted(),
        placeholder: choice_ink(false),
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

/// For something that removes fonts. The button that Enter presses is filled.
pub fn danger_btn_style(is_chosen: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: Some(Background::Color(
            match (is_chosen, status == button::Status::Hovered) {
                (true, false) => danger_red(),
                (true, true) => mix(danger_red(), bg_base(), 0.12),
                (false, true) => danger_red().scale_alpha(0.22),
                (false, false) => danger_red().scale_alpha(0.10),
            },
        )),
        text_color: if is_chosen { bg_base() } else { danger_red() },
        border: control_border(danger_red()),
        ..Default::default()
    }
}

/// One of several choices, filled or tinted while it is the chosen one.
pub fn choice_btn_style(chosen: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let shadow = match (chosen, design()) {
            (true, Design::Swiss) => underline(accent(), 2.0),
            _ => Shadow::default(),
        };
        let (fill, outline) = match (chosen, design()) {
            (true, Design::Swiss) => (bg_base(), Color::TRANSPARENT),
            (true, Design::Brutalist) => (accent(), hairline()),
            (true, Design::Standard) => (mix(bg_base(), accent(), 0.2), Color::TRANSPARENT),
            (true, _) => (accent(), accent()),
            (false, _) => {
                let fill = control_fill(matches!(status, button::Status::Hovered));
                (fill, control_line())
            }
        };
        button::Style {
            background: Some(Background::Color(fill)),
            text_color: choice_ink(chosen),
            border: choice_border(outline),
            shadow,
            ..Default::default()
        }
    }
}

/// The text on [`choice_btn_style`].
pub fn choice_ink(chosen: bool) -> Color {
    match (chosen, design()) {
        (true, Design::Standard | Design::Swiss) => accent(),
        (true, _) => on_accent(),
        // These fills are closer to the color of the text.
        (false, _) if shape().is_filled => mix(text_muted(), text_primary(), 0.3),
        (false, _) => text_muted(),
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
            border: control_border(if control_line() == Color::TRANSPARENT {
                Color::TRANSPARENT
            } else {
                ink.scale_alpha(if is_used { 0.6 } else { 0.25 })
            }),
        }
    }
}

pub fn menu_style(_: &Theme) -> menu::Style {
    menu::Style {
        background: Background::Color(floating_bg()),
        border: control_border(match design() {
            Design::Editorial | Design::Swiss | Design::Terminal => text_muted(),
            _ => soft_line(),
        }),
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

    fn look_at(palette: AppPalette) -> Appearance {
        look(palette, 0)
    }

    fn look(palette: AppPalette, contrast: u8) -> Appearance {
        Appearance {
            palette,
            contrast,
            ..Appearance::default()
        }
    }

    fn palettes(contrast: u8) -> impl Iterator<Item = ((Design, AppPalette), Palette)> {
        let palettes = move |design| {
            AppPalette::ALL.map(|palette| {
                let look = Appearance {
                    design,
                    ..look(palette, contrast)
                };
                ((design, palette), Palette::of(look))
            })
        };
        Design::ALL.into_iter().flat_map(palettes)
    }

    #[test]
    fn text_can_be_read_in_every_palette_and_design() {
        for contrast in [0, 50, 100] {
            for (look, colors) in palettes(contrast) {
                let grounds = [colors.bg_window, colors.bg_base, colors.bg_surface];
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
                        assert!(ratio >= 4.5, "{look:?}, text {n}: {ratio:.2}");
                    }
                }
                let ratio = colors.on_accent.relative_contrast(colors.accent);
                assert!(ratio >= 4.5, "{look:?}, on accent: {ratio:.2}");
            }
        }
    }

    #[test]
    fn buttons_can_be_read_in_every_palette_and_design() {
        for (look, _) in palettes(0) {
            let (design, palette) = look;
            use_appearance(Appearance {
                design,
                ..look_at(palette)
            });
            for chosen in [false, true] {
                let style = choice_btn_style(chosen)(&Theme::Dark, button::Status::Active);
                let Some(Background::Color(fill)) = style.background else {
                    panic!("no fill");
                };
                let ratio = style.text_color.relative_contrast(fill);
                assert!(ratio >= 4.5, "{look:?}, chosen: {chosen}: {ratio:.2}");
            }
        }
    }

    #[test]
    fn more_contrast_makes_secondary_text_and_lines_easier_to_see() {
        for ((theme, low), (_, high)) in palettes(0).zip(palettes(100)) {
            let ratio = |text: Color, colors: Palette| text.relative_contrast(colors.bg_base);
            // The strictest level of the web accessibility guidelines asks for 7.
            assert!(ratio(high.text_muted, high) >= 10.0, "{theme:?}");
            // Fluent starts with brighter text than the others.
            assert!(ratio(high.text_muted, high) > ratio(low.text_muted, low) * 1.5);
            let lines = (ratio(low.hairline, low), ratio(high.hairline, high));
            assert!(
                lines.1 > lines.0 * 1.5 || lines.0 > 4.5,
                "{theme:?}: {lines:?}"
            );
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
    fn a_canvas_is_as_dark_as_its_name_in_every_palette() {
        for palette in AppPalette::ALL {
            let appearance = look(palette, 0);
            let brightness = |canvas| {
                Palette::of_canvas(appearance, canvas)
                    .bg_base
                    .relative_luminance()
            };
            assert!(brightness(CanvasTheme::Dark) < 0.05);
            assert!(brightness(CanvasTheme::Light) > 0.8);
            let own = Palette::of_canvas(appearance, CanvasTheme::matching(palette));
            assert_eq!(own, Palette::of(appearance));
        }
    }
}

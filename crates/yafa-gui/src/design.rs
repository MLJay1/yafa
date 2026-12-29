//! The shapes and distances of the interface. Users choose them as a theme, independent of the
//! colors in [`crate::theme`]. Everything stays in its place, whatever the design is.

use std::cell::Cell;

use yafa_core::Design;

/// What a [`Design`] looks like where a number is enough. For the rest, the styles in
/// [`crate::theme`] ask for the design itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    pub design: Design,
    /// How round the corners of buttons and fields are.
    pub control: f32,
    /// The same for one of several choices.
    pub choice: f32,
    /// Boxes that belong to a page or a dialog.
    pub tile: f32,
    /// Dialogs and the area with the fonts.
    pub panel: f32,
    /// Menus and what else lies in front of the fonts.
    pub floating: f32,
    pub card: f32,
    /// Between font cards. Without a gap, only lines separate them.
    pub card_gap: f32,
    /// Between the lines of a list of fonts.
    pub row_gap: f32,
    /// How wide outlines are.
    pub line: f32,
    /// The entries of the sidebar.
    pub nav_height: f32,
    pub nav_gap: f32,
    pub nav_text: f32,
    /// Whether buttons are filled instead of outlined.
    pub is_filled: bool,
}

/// Sharp corners and fine lines, inspired by Fontshare.
const EDITORIAL: Shape = Shape {
    design: Design::Editorial,
    control: 0.0,
    choice: 4.0,
    tile: 0.0,
    panel: 0.0,
    floating: 0.0,
    card: 0.0,
    card_gap: 0.0,
    row_gap: 0.0,
    line: 1.0,
    nav_height: 38.0,
    nav_gap: 6.0,
    nav_text: 13.0,
    is_filled: false,
};

/// What people expect of a program. Little that draws attention to itself.
const STANDARD: Shape = Shape {
    design: Design::Standard,
    control: 6.0,
    choice: 6.0,
    tile: 8.0,
    panel: 10.0,
    floating: 8.0,
    card: 8.0,
    card_gap: 12.0,
    row_gap: 0.0,
    line: 1.0,
    nav_height: 32.0,
    nav_gap: 2.0,
    nav_text: 13.0,
    is_filled: true,
};

/// Like the programs that come with Windows 11.
const FLUENT: Shape = Shape {
    design: Design::Fluent,
    control: 4.0,
    choice: 4.0,
    tile: 4.0,
    panel: 8.0,
    floating: 8.0,
    card: 8.0,
    card_gap: 8.0,
    row_gap: 4.0,
    line: 1.0,
    nav_height: 36.0,
    nav_gap: 4.0,
    nav_text: 13.0,
    is_filled: false,
};

/// Like the programs of macOS: a tinted sidebar, and small buttons that are filled.
const CUPERTINO: Shape = Shape {
    design: Design::Cupertino,
    control: 6.0,
    choice: 6.0,
    tile: 10.0,
    panel: 12.0,
    floating: 8.0,
    card: 10.0,
    card_gap: 12.0,
    row_gap: 0.0,
    line: 1.0,
    nav_height: 30.0,
    nav_gap: 2.0,
    nav_text: 13.0,
    is_filled: true,
};

/// Round, with gentle shadows instead of lines.
const SOFT: Shape = Shape {
    design: Design::Soft,
    control: 16.0,
    choice: 14.0,
    tile: 16.0,
    panel: 22.0,
    floating: 14.0,
    card: 20.0,
    card_gap: 16.0,
    row_gap: 6.0,
    line: 1.0,
    nav_height: 38.0,
    nav_gap: 4.0,
    nav_text: 13.0,
    is_filled: true,
};

/// Hardly any boxes. Large type and a few strong lines make the order visible.
const SWISS: Shape = Shape {
    design: Design::Swiss,
    control: 0.0,
    choice: 0.0,
    tile: 0.0,
    panel: 0.0,
    floating: 0.0,
    card: 0.0,
    card_gap: 0.0,
    row_gap: 0.0,
    line: 1.0,
    nav_height: 34.0,
    nav_gap: 2.0,
    nav_text: 16.0,
    is_filled: false,
};

/// Compact, with a typeface for code and dashed lines.
const TERMINAL: Shape = Shape {
    design: Design::Terminal,
    control: 0.0,
    choice: 0.0,
    tile: 0.0,
    panel: 0.0,
    floating: 0.0,
    card: 0.0,
    card_gap: 0.0,
    row_gap: 0.0,
    line: 1.0,
    nav_height: 28.0,
    nav_gap: 0.0,
    nav_text: 14.0,
    is_filled: false,
};

/// Thick outlines, hard shadows and bold labels.
const BRUTALIST: Shape = Shape {
    design: Design::Brutalist,
    control: 0.0,
    choice: 0.0,
    tile: 0.0,
    panel: 0.0,
    floating: 0.0,
    card: 0.0,
    card_gap: 18.0,
    row_gap: 8.0,
    line: 2.0,
    nav_height: 38.0,
    nav_gap: 8.0,
    nav_text: 13.0,
    is_filled: false,
};

impl Shape {
    pub const fn of(design: Design) -> Self {
        match design {
            Design::Editorial => EDITORIAL,
            Design::Standard => STANDARD,
            Design::Fluent => FLUENT,
            Design::Cupertino => CUPERTINO,
            Design::Soft => SOFT,
            Design::Swiss => SWISS,
            Design::Terminal => TERMINAL,
            Design::Brutalist => BRUTALIST,
        }
    }
}

thread_local! {
    static SHAPE: Cell<Shape> = const { Cell::new(EDITORIAL) };
}

/// See [`crate::theme::use_appearance`].
pub(crate) fn use_design(design: Design) {
    SHAPE.set(Shape::of(design));
}

/// The shapes of everything built and drawn on this thread.
pub fn shape() -> Shape {
    SHAPE.get()
}

pub(crate) fn design() -> Design {
    shape().design
}

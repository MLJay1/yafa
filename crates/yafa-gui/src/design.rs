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
    /// Dialogs, menus and the area with the fonts.
    pub panel: f32,
    pub card: f32,
    /// Between font cards. Without a gap, only lines separate them.
    pub card_gap: f32,
    /// Between the lines of a list of fonts.
    pub row_gap: f32,
    /// The entries of the sidebar.
    pub nav_height: f32,
    pub nav_gap: f32,
}

/// Sharp corners and fine lines, inspired by Fontshare.
const EDITORIAL: Shape = Shape {
    design: Design::Editorial,
    control: 0.0,
    choice: 4.0,
    tile: 0.0,
    panel: 0.0,
    card: 0.0,
    card_gap: 0.0,
    row_gap: 0.0,
    nav_height: 38.0,
    nav_gap: 6.0,
};

/// What people expect of a program. Little that draws attention to itself.
const STANDARD: Shape = Shape {
    design: Design::Standard,
    control: 6.0,
    choice: 6.0,
    tile: 8.0,
    panel: 10.0,
    card: 8.0,
    card_gap: 12.0,
    row_gap: 0.0,
    nav_height: 32.0,
    nav_gap: 2.0,
};

/// Like the programs that come with Windows 11.
const FLUENT: Shape = Shape {
    design: Design::Fluent,
    control: 4.0,
    choice: 4.0,
    tile: 4.0,
    panel: 8.0,
    card: 8.0,
    card_gap: 8.0,
    row_gap: 4.0,
    nav_height: 36.0,
    nav_gap: 4.0,
};

impl Shape {
    pub const fn of(design: Design) -> Self {
        match design {
            Design::Editorial => EDITORIAL,
            Design::Standard => STANDARD,
            Design::Fluent => FLUENT,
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

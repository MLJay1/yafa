//! Text widgets in the typeface of the chosen theme. They replace those of iced with the same
//! names, because iced has no way to change the typeface for a whole window.

use iced::Font;
use iced::font::Weight;
use yafa_core::Design;

use crate::design::design;

/// For Terminal. It is as narrow as a usual typeface, so that everything fits as well.
pub const TERMINAL_FONT: &[u8] = include_bytes!("../assets/fonts/Inconsolata-Regular.ttf");

/// The types that belong to the function of the same name.
pub mod text {
    pub use iced::widget::text::*;
}

pub(crate) fn font() -> Font {
    match design() {
        Design::Terminal => Font::with_name("Inconsolata"),
        _ => Font::DEFAULT,
    }
}

/// For the names of buttons and sections. `is_marked` ones stand out in Swiss, which has no fills.
pub(crate) fn label_font(is_marked: bool) -> Font {
    match design() {
        Design::Brutalist => bold(),
        Design::Swiss if is_marked => bold(),
        _ => font(),
    }
}

fn bold() -> Font {
    Font {
        weight: Weight::Bold,
        ..Font::DEFAULT
    }
}

pub fn text<'a>(content: impl text::IntoFragment<'a>) -> text::Text<'a> {
    iced::widget::text(content).font(font())
}

pub fn text_input<'a, Message: Clone>(
    placeholder: &str,
    value: &str,
) -> iced::widget::TextInput<'a, Message> {
    iced::widget::text_input(placeholder, value).font(font())
}

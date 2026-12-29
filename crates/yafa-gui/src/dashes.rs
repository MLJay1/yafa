//! A dashed line, which the borders of iced can't be.

use iced::advanced::layout::{Layout, Limits, Node};
use iced::advanced::renderer::{Quad, Style};
use iced::advanced::widget::Tree;
use iced::advanced::{Renderer as _, Widget};
use iced::{Color, Element, Length, Rectangle, Renderer, Size, Theme, mouse};

const DASH: f32 = 4.0;
const GAP: f32 = 4.0;

/// Fills the space it is given in one direction.
pub struct Dashes {
    is_vertical: bool,
    color: Color,
}

pub fn horizontal(color: Color) -> Dashes {
    Dashes {
        is_vertical: false,
        color,
    }
}

pub fn vertical(color: Color) -> Dashes {
    Dashes {
        is_vertical: true,
        color,
    }
}

impl<Message> Widget<Message, Theme, Renderer> for Dashes {
    fn size(&self) -> Size<Length> {
        if self.is_vertical {
            Size::new(Length::Fixed(1.0), Length::Fill)
        } else {
            Size::new(Length::Fill, Length::Fixed(1.0))
        }
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &Limits) -> Node {
        let size = Widget::<Message, Theme, Renderer>::size(self);
        Node::new(limits.resolve(size.width, size.height, Size::ZERO))
    }

    fn draw(
        &self,
        _: &Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        if bounds.intersection(viewport).is_none() {
            return;
        }
        let length = if self.is_vertical {
            bounds.height
        } else {
            bounds.width
        };
        let mut start = 0.0;
        while start < length {
            let dash = DASH.min(length - start);
            let bounds = if self.is_vertical {
                Rectangle {
                    y: bounds.y + start,
                    height: dash,
                    ..bounds
                }
            } else {
                Rectangle {
                    x: bounds.x + start,
                    width: dash,
                    ..bounds
                }
            };
            let quad = Quad {
                bounds,
                ..Quad::default()
            };
            renderer.fill_quad(quad, self.color);
            start += DASH + GAP;
        }
    }
}

impl<'a, Message: 'a> From<Dashes> for Element<'a, Message> {
    fn from(dashes: Dashes) -> Self {
        Element::new(dashes)
    }
}

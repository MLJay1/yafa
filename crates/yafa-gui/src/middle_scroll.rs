//! Scrolling with the middle mouse button.
//!
//! iced does the scrolling itself: a click starts it, and the next one ends it. It doesn't end
//! when the button is held, moved and released, as people know it from browsers. This makes up
//! for that. It belongs around everything, because the button may be released anywhere.

use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::touch::Finger;
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, touch};

use crate::state::Message;

/// iced starts to scroll at this distance as well.
const MIN_DISTANCE: f32 = 20.0;

pub(crate) struct MiddleScroll<'a> {
    content: Element<'a, Message>,
}

impl<'a> MiddleScroll<'a> {
    pub(crate) fn new(content: impl Into<Element<'a, Message>>) -> Self {
        Self {
            content: content.into(),
        }
    }
}

/// What the middle button does.
#[derive(Default, Clone, Copy, PartialEq)]
enum Middle {
    #[default]
    Up,
    Down(Point),
    /// It is held and has been moved far enough to scroll.
    Dragged,
}

impl Middle {
    /// Takes note of an event. Returns whether it is the end of scrolling.
    fn ends_with(&mut self, event: &Event, cursor: mouse::Cursor) -> bool {
        match (*self, event) {
            (_, Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Middle))) => {
                *self = cursor.position().map_or(Self::Up, Self::Down);
                false
            }
            (Self::Down(start), Event::Mouse(mouse::Event::CursorMoved { position })) => {
                let way = *position - start;
                if way.x.abs().max(way.y.abs()) >= MIN_DISTANCE {
                    *self = Self::Dragged;
                }
                false
            }
            (_, Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Middle))) => {
                std::mem::take(self) == Self::Dragged
            }
            _ => false,
        }
    }
}

/// Lists stop scrolling with any touch, and nothing else reacts to one that never began.
fn stop() -> Event {
    Event::Touch(touch::Event::FingerLost {
        id: Finger(u64::MAX),
        position: Point::ORIGIN,
    })
}

impl Widget<Message, Theme, Renderer> for MiddleScroll<'_> {
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Middle>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Middle::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let is_end = tree.state.downcast_mut::<Middle>().ends_with(event, cursor);
        let stop = is_end.then(stop);
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            stop.as_ref().unwrap_or(event),
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a> From<MiddleScroll<'a>> for Element<'a, Message> {
    fn from(content: MiddleScroll<'a>) -> Self {
        Element::new(content)
    }
}

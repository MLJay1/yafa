//! A row that is scrolled sideways, also with an ordinary mouse wheel.
//!
//! iced hands a wheel that only turns up and down to vertical lists only. Here it moves the row
//! to the side instead, and the row fades out at each end that has more to show.

use iced::advanced::renderer::Quad;
use iced::advanced::widget::operation::Scrollable;
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, renderer};
use iced::gradient::Linear;
use iced::widget::{Id, scrollable};
use iced::{
    Color, Element, Event, Length, Radians, Rectangle, Renderer, Size, Theme, Vector, window,
};

use crate::state::Message;

/// How far one step of the wheel moves the row.
const PIXELS_PER_STEP: f32 = 80.0;
const FADE_WIDTH: f32 = 28.0;
/// The fade reaches this far beyond the row. Edges between two pixels are drawn on both, so a fade
/// of the same height would leave a thin line of the row.
const OVERLAP: f32 = 2.0;

pub(crate) struct SideScroll<'a> {
    content: Element<'a, Message>,
    background: Color,
}

/// How much of the row is out of sight at each end.
#[derive(Default)]
struct Hidden {
    left: f32,
    right: f32,
}

impl<'a> SideScroll<'a> {
    pub(crate) fn new(row: impl Into<Element<'a, Message>>, background: Color) -> Self {
        let content = scrollable(row)
            .direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::hidden(),
            ))
            .width(Length::Fill)
            .into();
        Self {
            content,
            background,
        }
    }
}

/// The same movement, but sideways. In pixels, because iced swaps the directions of steps while
/// Shift is held.
fn sideways(delta: mouse::ScrollDelta) -> mouse::ScrollDelta {
    let (x, y, unit) = match delta {
        mouse::ScrollDelta::Lines { x, y } => (x, y, PIXELS_PER_STEP),
        mouse::ScrollDelta::Pixels { x, y } => (x, y, 1.0),
    };
    let distance = if x.abs() > y.abs() { x } else { y };
    mouse::ScrollDelta::Pixels {
        x: distance * unit,
        y: 0.0,
    }
}

impl Operation for Hidden {
    fn traverse(&mut self, _operate: &mut dyn FnMut(&mut dyn Operation)) {}

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        self.left = translation.x;
        self.right = content_bounds.width - bounds.width - translation.x;
    }
}

impl Widget<Message, Theme, Renderer> for SideScroll<'_> {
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

        let bounds = layout.bounds().expand(OVERLAP);
        let hidden = tree.state.downcast_ref::<Hidden>();
        let right_edge = bounds.x + bounds.width - FADE_WIDTH - OVERLAP;
        renderer.with_layer(bounds, |renderer| {
            // The angle points to the end at which the row disappears.
            for (hidden, x, angle) in [
                (hidden.left, bounds.x, 1.5 * std::f32::consts::PI),
                (hidden.right, right_edge, 0.5 * std::f32::consts::PI),
            ] {
                if hidden < 1.0 {
                    continue;
                }
                // The fade grows with the first pixels, so that it does not jump into view.
                let strength = (hidden / FADE_WIDTH).min(1.0);
                let fade = Linear::new(Radians(angle))
                    .add_stop(0.0, self.background.scale_alpha(0.0))
                    .add_stop(
                        FADE_WIDTH / (FADE_WIDTH + OVERLAP),
                        self.background.scale_alpha(strength),
                    );
                let quad = Quad {
                    bounds: Rectangle {
                        x,
                        width: FADE_WIDTH + OVERLAP,
                        ..bounds
                    },
                    ..Quad::default()
                };
                renderer.fill_quad(quad, fade);
            }
        });
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Hidden>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Hidden::default())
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
        let turned;
        let event = match event {
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                turned = Event::Mouse(mouse::Event::WheelScrolled {
                    delta: sideways(*delta),
                });
                &turned
            }
            event => event,
        };
        let content = self.content.as_widget_mut();
        content.update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );

        // This comes before every frame, whatever has moved the row or changed its width.
        if matches!(event, Event::Window(window::Event::RedrawRequested(_))) {
            let hidden = tree.state.downcast_mut::<Hidden>();
            content.operate(&mut tree.children[0], layout, renderer, hidden);
        }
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
}

impl<'a> From<SideScroll<'a>> for Element<'a, Message> {
    fn from(row: SideScroll<'a>) -> Self {
        Element::new(row)
    }
}

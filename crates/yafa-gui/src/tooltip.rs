//! Explains what is under the mouse once it rests there for a moment.
//!
//! The tooltip of iced builds its text for everything on screen and stays open during clicks.
//! This one only builds the text that is shown, and gets out of the way as soon as something is
//! clicked, dragged, scrolled or typed.

use std::borrow::Cow;
use std::time::{Duration, Instant};

use iced::advanced::overlay::{self, Overlay};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, renderer};
use iced::widget::{container, row};
use iced::{
    Alignment, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, keyboard,
    window,
};

use crate::lettering::text;
use crate::state::Message;
use crate::theme::{accent, control_border, floating_style, text_muted, text_primary};

const DELAY: Duration = Duration::from_millis(450);
const MAX_WIDTH: f32 = 290.0;
/// Between the tooltip and what it is about.
const GAP: f32 = 6.0;
/// Between the tooltip and the edge of the window.
const MARGIN: f32 = 6.0;

/// Where the tooltip goes if there is room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Below,
    Right,
}

struct Tooltip<'a> {
    content: Element<'a, Message>,
    description: Cow<'a, str>,
    shortcut: Option<String>,
    side: Side,
}

/// Adds an explanation to `content` without changing its size or place.
pub(crate) fn with_tooltip<'a>(
    content: impl Into<Element<'a, Message>>,
    description: impl Into<Cow<'a, str>>,
    shortcut: Option<String>,
    side: Side,
) -> Element<'a, Message> {
    Element::new(Tooltip {
        content: content.into(),
        description: description.into(),
        shortcut,
        side,
    })
}

/// The usual tooltip: below, for something without a shortcut.
pub(crate) fn tip<'a>(
    content: impl Into<Element<'a, Message>>,
    description: impl Into<Cow<'a, str>>,
) -> Element<'a, Message> {
    with_tooltip(content, description, None, Side::Below)
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Phase {
    /// The mouse is somewhere else.
    #[default]
    Away,
    Waiting(Instant),
    Open,
    /// The mouse was used. Nothing appears until it has left and come back.
    Dismissed,
}

#[derive(Default)]
struct State {
    phase: Phase,
    /// The text as it was laid out. It is drawn by another [`Bubble`] than the one that did that.
    bubble: Option<Tree>,
}

impl Phase {
    fn after(self, event: &Event, is_over: bool) -> Self {
        let now = match event {
            Event::Window(window::Event::RedrawRequested(now)) => *now,
            Event::Mouse(mouse::Event::CursorMoved { .. }) => Instant::now(),
            Event::Mouse(
                mouse::Event::ButtonPressed(_)
                | mouse::Event::ButtonReleased(_)
                | mouse::Event::WheelScrolled { .. },
            )
            | Event::Keyboard(keyboard::Event::KeyPressed { .. })
                if is_over =>
            {
                return Self::Dismissed;
            }
            Event::Mouse(mouse::Event::CursorLeft) => return Self::Away,
            _ => return self,
        };
        match self {
            _ if !is_over => Self::Away,
            Self::Away => Self::Waiting(now),
            Self::Waiting(since) if now.saturating_duration_since(since) >= DELAY => Self::Open,
            phase => phase,
        }
    }
}

impl Widget<Message, Theme, Renderer> for Tooltip<'_> {
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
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
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );

        let State { phase, bubble } = tree.state.downcast_mut();
        let old = *phase;
        let visible = layout.bounds().intersection(viewport);
        *phase = old.after(event, visible.is_some_and(|area| cursor.is_over(area)));
        if let Phase::Waiting(since) = *phase {
            shell.request_redraw_at(since + DELAY);
        }
        if (old == Phase::Open) != (*phase == Phase::Open) {
            *bubble = None;
            shell.invalidate_layout();
            shell.request_redraw();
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

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let State { phase, bubble } = tree.state.downcast_mut();
        // An open dropdown, or the tooltip of something inside, is more important.
        let inner = self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        );
        if inner.is_some() || *phase != Phase::Open {
            return inner;
        }
        let content = view_bubble(&self.description, self.shortcut.as_deref());
        let tree = bubble.get_or_insert_with(|| Tree::new(&content));
        tree.diff(&content);
        Some(overlay::Element::new(Box::new(Bubble {
            tree,
            content,
            anchor: layout.bounds() + translation,
            side: self.side,
        })))
    }
}

fn view_bubble<'a>(description: &'a str, shortcut: Option<&'a str>) -> Element<'a, Message> {
    let badge = shortcut.map(|keys| {
        let keys = text(keys)
            .size(10)
            .color(accent())
            .wrapping(text::Wrapping::None);
        container(keys).padding([1, 5]).style(|_| container::Style {
            border: control_border(text_muted()),
            ..Default::default()
        })
    });
    let description = text(description).size(11).color(text_primary());
    let content = row![container(description).max_width(MAX_WIDTH)]
        .push(badge)
        .spacing(9)
        .align_y(Alignment::Center);
    container(content)
        .padding([5, 9])
        .style(|_| floating_style(None))
        .into()
}

/// The open tooltip.
struct Bubble<'a> {
    content: Element<'a, Message>,
    tree: &'a mut Tree,
    anchor: Rectangle,
    side: Side,
}

/// Keeps something of a certain size inside of the window.
fn clamped(start: f32, size: f32, window: f32) -> f32 {
    start.min(window - MARGIN - size).max(MARGIN)
}

fn place(anchor: Rectangle, size: Size, window: Size, side: Side) -> Point {
    let right = anchor.x + anchor.width + GAP;
    if side == Side::Right && right + size.width + MARGIN <= window.width {
        let y = anchor.center_y() - size.height / 2.0;
        return Point::new(right, clamped(y, size.height, window.height));
    }
    let x = anchor.center_x() - size.width / 2.0;
    let below = anchor.y + anchor.height + GAP;
    let y = if below + size.height + MARGIN <= window.height {
        below
    } else {
        anchor.y - GAP - size.height
    };
    Point::new(
        clamped(x, size.width, window.width),
        clamped(y, size.height, window.height),
    )
}

impl Overlay<Message, Theme, Renderer> for Bubble<'_> {
    fn layout(&mut self, renderer: &Renderer, window: Size) -> layout::Node {
        let limits = layout::Limits::new(Size::ZERO, window);
        let node = self
            .content
            .as_widget_mut()
            .layout(self.tree, renderer, &limits);
        let position = place(self.anchor, node.size(), window, self.side);
        // Letters look blurred between two pixels.
        node.move_to(Point::new(position.x.round(), position.y.round()))
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        self.content.as_widget().draw(
            self.tree,
            renderer,
            theme,
            style,
            layout,
            cursor,
            &layout.bounds(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tooltip_waits_and_goes_away_with_a_click() {
        let start = Instant::now();
        let frame = |after| Event::Window(window::Event::RedrawRequested(start + after));
        let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));

        let waiting = Phase::Away.after(&frame(Duration::ZERO), true);
        assert_eq!(waiting, Phase::Waiting(start));
        assert_eq!(waiting.after(&frame(DELAY / 2), true), waiting);
        assert_eq!(waiting.after(&frame(DELAY), false), Phase::Away);
        let open = waiting.after(&frame(DELAY), true);
        assert_eq!(open, Phase::Open);

        // A slider is dragged with the button held down.
        let used = open.after(&press, true).after(&frame(DELAY * 9), true);
        assert_eq!(used, Phase::Dismissed);
        assert_eq!(used.after(&frame(DELAY * 9), false), Phase::Away);
        // A click somewhere else says nothing about this one.
        assert_eq!(Phase::Away.after(&press, false), Phase::Away);
    }

    #[test]
    fn a_tooltip_stays_inside_of_the_window() {
        let window = Size::new(900.0, 600.0);
        let size = Size::new(200.0, 30.0);
        for x in [0.0, 440.0, 870.0] {
            for y in [0.0, 300.0, 570.0] {
                for side in [Side::Below, Side::Right] {
                    let anchor = Rectangle::new(Point::new(x, y), Size::new(30.0, 30.0));
                    let bubble = Rectangle::new(place(anchor, size, window, side), size);
                    let whole = Rectangle::with_size(window);
                    assert!(bubble.is_within(&whole), "{anchor:?} {bubble:?}");
                    assert!(!bubble.intersects(&anchor), "{anchor:?} {bubble:?}");
                }
            }
        }
    }
}

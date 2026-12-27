//! A text field that shows its text in the font being previewed.
//!
//! iced can only draw text in fonts it has loaded, while previews are images made by
//! `yafa-render`. An ordinary text input does the typing out of sight: keyboard, clipboard and
//! input methods work as everywhere else. What the user sees and clicks is the image, with a
//! cursor and a selection placed by the letters in it.

use std::time::Duration;

use iced::advanced::image::Renderer as _;
use iced::advanced::mouse::click;
use iced::advanced::renderer::Quad;
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{
    Clipboard, InputMethod, Layout, Renderer as _, Shell, Widget, image, layout, mouse, renderer,
};
use iced::time::Instant;
use iced::widget::text_input::{Value, cursor};
use iced::widget::{Id, TextInput, text_input};
use iced::{
    Background, Border, Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme,
    keyboard, touch, window,
};
use yafa_core::PreviewAlignment;

use crate::state::{Message, RenderedText};
use crate::widgets::Picture;

type InputState = text_input::State<<Renderer as iced::advanced::text::Renderer>::Paragraph>;

const CARET_WIDTH: f32 = 2.0;
const BLINK: Duration = Duration::from_millis(500);
/// A redraw may come a bit early.
const BLINK_TOLERANCE: Duration = Duration::from_millis(20);
const PLACEHOLDER_OPACITY: f32 = 0.35;

pub(crate) struct SpecimenInput<'a> {
    input: TextInput<'a, Message>,
    value: Value,
    /// Where each letter the cursor can stop at begins, counted in `char`s.
    letters: Vec<usize>,
    line: Option<(&'a RenderedText, &'a Picture)>,
    height: f32,
    /// Text up to this width is scaled down until it fits, longer text is scrolled.
    fit_width: f32,
    alignment: PreviewAlignment,
    color: Color,
}

#[derive(Default)]
struct State {
    scroll: f32,
    drag_from: Option<usize>,
    last_click: Option<mouse::Click>,
    shift: bool,
    is_window_unfocused: bool,
    shown_cursor: Option<cursor::State>,
    blinks_since: Option<Instant>,
    now: Option<Instant>,
}

/// The image within the widget.
struct Placement {
    bounds: Rectangle,
    scale: f32,
}

impl<'a> SpecimenInput<'a> {
    pub(crate) fn new(
        id: &Id,
        text: &'a str,
        line: Option<(&'a RenderedText, &'a Picture)>,
    ) -> Self {
        let value = Value::new(text);
        let mut letters = vec![0];
        for i in 0..value.len() {
            let chars = value.select(i, i + 1).to_string().chars().count();
            letters.push(letters[i] + chars);
        }
        Self {
            input: text_input("", text)
                .id(id.clone())
                .on_input(Message::CardPreviewTextChanged)
                .padding(0)
                .width(Length::Fill),
            value,
            letters,
            line,
            height: 40.0,
            fit_width: f32::INFINITY,
            alignment: PreviewAlignment::Left,
            color: Color::WHITE,
        }
    }

    pub(crate) fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub(crate) fn fit_width(mut self, width: f32) -> Self {
        self.fit_width = width;
        self
    }

    pub(crate) fn alignment(mut self, alignment: PreviewAlignment) -> Self {
        self.alignment = alignment;
        self
    }

    pub(crate) fn color(mut self, color: Color) -> Self {
        self.color = color;
        self.input = self.input.style(move |_, _| text_input::Style {
            background: Background::Color(Color::TRANSPARENT),
            border: Border::default(),
            icon: color,
            placeholder: color,
            value: color,
            selection: color.scale_alpha(0.25),
        });
        self
    }

    fn place(&self, area: Rectangle, scroll: f32) -> Option<Placement> {
        let (line, _) = self.line?;
        let Size { width, height } = line.bitmap.display_size();
        if width < 1.0 || height < 1.0 {
            return None;
        }
        let scale = (area.height / height)
            .min(area.width / width.min(self.fit_width))
            .min(1.0);
        let (width, height) = (width * scale, height * scale);
        let room = area.width - width;
        let x = if room < 0.0 {
            -scroll
        } else {
            match self.alignment {
                PreviewAlignment::Left => 0.0,
                PreviewAlignment::Center => room / 2.0,
                PreviewAlignment::Right => room,
            }
        };
        let position = Point::new(area.x + x, area.y + (area.height - height) / 2.0);
        Some(Placement {
            bounds: Rectangle::new(position, Size::new(width, height)),
            scale,
        })
    }

    /// Where the cursor stands in front of letter `index`, measured from the left image edge.
    fn stop(&self, index: usize) -> f32 {
        let Some((line, _)) = self.line else {
            return 0.0;
        };
        // While a letter is being rendered, the image is still the one without it.
        self.letters
            .get(index)
            .and_then(|letter| line.caret_stops.get(*letter))
            .or(line.caret_stops.last())
            .copied()
            .unwrap_or(0.0)
    }

    /// The gap between two letters that is closest to `x`.
    fn index_at(&self, x: f32, area: Rectangle, scroll: f32) -> usize {
        let Some(placement) = self.place(area, scroll) else {
            return self.value.len();
        };
        let x = (x - placement.bounds.x) / placement.scale;
        (0..self.letters.len())
            .min_by(|a, b| {
                let distance = |index: usize| (self.stop(index) - x).abs();
                distance(*a).total_cmp(&distance(*b))
            })
            .unwrap_or_default()
    }

    fn caret(&self, input: &InputState, area: Rectangle, scroll: f32) -> Option<Rectangle> {
        let index = match input.cursor().state(&self.value) {
            cursor::State::Index(index) => index,
            cursor::State::Selection { end, .. } => end,
        };
        let placement = self.place(area, scroll)?;
        let x = placement.bounds.x + self.stop(index) * placement.scale;
        Some(Rectangle {
            x: x - CARET_WIDTH / 2.0,
            width: CARET_WIDTH,
            ..placement.bounds
        })
    }

    /// Scrolls a long text so far that the cursor can be seen.
    fn follow_caret(&self, state: &mut State, input: &InputState, area: Rectangle) {
        let Some(placement) = self.place(area, state.scroll) else {
            return;
        };
        let hidden = placement.bounds.width - area.width;
        if hidden <= 0.0 {
            state.scroll = 0.0;
        } else if let Some(caret) = self.caret(input, area, state.scroll) {
            let margin = 12.0_f32.min(area.width / 4.0);
            let left = area.x + margin - caret.x;
            let right = caret.x + caret.width + margin - (area.x + area.width);
            state.scroll = (state.scroll - left.max(0.0) + right.max(0.0)).clamp(0.0, hidden);
        }
    }
}

fn input_of(tree: &mut Tree) -> &mut InputState {
    tree.children[0].state.downcast_mut()
}

impl Widget<Message, Theme, Renderer> for SpecimenInput<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(
            &self.input as &dyn Widget<Message, Theme, Renderer>,
        )]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[&self.input as &dyn Widget<Message, Theme, Renderer>]);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(self.height))
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let limits = limits.height(self.height);
        let size = limits.resolve(Length::Fill, self.height, Size::ZERO);
        let input = Widget::layout(&mut self.input, &mut tree.children[0], renderer, &limits);

        let mut state = std::mem::take(tree.state.downcast_mut::<State>());
        self.follow_caret(&mut state, input_of(tree), Rectangle::with_size(size));
        *tree.state.downcast_mut() = state;
        layout::Node::with_children(size, vec![input])
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let input = layout.child(0);
        Widget::operate(
            &mut self.input,
            &mut tree.children[0],
            input,
            renderer,
            operation,
        );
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
        let area = layout.bounds();
        let mut state = std::mem::take(tree.state.downcast_mut::<State>());
        let pressed_at = cursor.position_over(area);

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. })
                if pressed_at.is_some() && self.line.is_some() =>
            {
                let position = pressed_at.unwrap_or_default();
                let index = self.index_at(position.x, area, state.scroll);
                let click = mouse::Click::new(position, mouse::Button::Left, state.last_click);
                state.last_click = Some(click);

                let input = input_of(tree);
                let started_at = match input.cursor().state(&self.value) {
                    cursor::State::Index(index) => index,
                    cursor::State::Selection { start, .. } => start,
                };
                let extends = state.shift && input.is_focused();
                input.focus();
                match click.kind() {
                    click::Kind::Single if extends => {
                        input.select_range(started_at, index);
                        state.drag_from = Some(started_at);
                    }
                    click::Kind::Single => {
                        input.move_cursor_to(index);
                        state.drag_from = Some(index);
                    }
                    click::Kind::Double => input.select_range(
                        self.value.previous_start_of_word(index),
                        self.value.next_end_of_word(index),
                    ),
                    click::Kind::Triple => input.select_all(),
                }
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::CursorMoved { .. })
            | Event::Touch(touch::Event::FingerMoved { .. })
                if state.drag_from.is_some() && self.line.is_some() =>
            {
                if let (Some(from), Some(position)) = (state.drag_from, cursor.land().position()) {
                    let index = self.index_at(position.x, area, state.scroll);
                    input_of(tree).select_range(from, index);
                    shell.capture_event();
                }
            }
            _ => {
                match event {
                    Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                    | Event::Touch(
                        touch::Event::FingerLifted { .. } | touch::Event::FingerLost { .. },
                    ) => state.drag_from = None,
                    Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                        state.shift = modifiers.shift();
                    }
                    Event::Window(window::Event::Focused) => state.is_window_unfocused = false,
                    Event::Window(window::Event::Unfocused) => {
                        state.is_window_unfocused = true;
                        state.shift = false;
                        state.drag_from = None;
                    }
                    _ => {}
                }
                // When rendering the specimen image, SpecimenInput manages its own caret blink
                // schedule, so skip forwarding `RedrawRequested` to the hidden inner `TextInput`
                // to avoid scheduling a second out-of-phase 500ms blink timer.
                let skip_inner_redraw = self.line.is_some()
                    && matches!(event, Event::Window(window::Event::RedrawRequested(_)));
                if !skip_inner_redraw {
                    let mut messages = Vec::new();
                    let mut inner = Shell::new(&mut messages);
                    Widget::update(
                        &mut self.input,
                        &mut tree.children[0],
                        event,
                        layout.child(0),
                        cursor,
                        renderer,
                        clipboard,
                        &mut inner,
                        viewport,
                    );
                    // Suggestions of an input method belong next to the visible cursor.
                    if let InputMethod::Enabled { cursor, .. } = inner.input_method_mut()
                        && let Some(caret) = self.caret(input_of(tree), area, state.scroll)
                    {
                        *cursor = caret;
                    }
                    shell.merge(inner, std::convert::identity);
                }
            }
        }

        let input = input_of(tree);
        let shown = input
            .is_focused()
            .then(|| input.cursor().state(&self.value));
        if state.shown_cursor != shown {
            state.shown_cursor = shown;
            state.blinks_since = None;
            self.follow_caret(&mut state, input, area);
            shell.request_redraw();
        }
        if let Event::Window(window::Event::RedrawRequested(now)) = event
            && !state.is_window_unfocused
            && matches!(shown, Some(cursor::State::Index(_)))
        {
            state.now = Some(*now);
            let since = *state.blinks_since.get_or_insert(*now);
            let into_phase = now.saturating_duration_since(since).as_millis() % BLINK.as_millis();
            let rest = BLINK - Duration::from_millis(into_phase as u64);
            shell.request_redraw_at(*now + rest + BLINK_TOLERANCE);
        }
        *tree.state.downcast_mut() = state;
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
        let area = layout.bounds();
        let Some(visible) = area.intersection(viewport) else {
            return;
        };
        let state = tree.state.downcast_ref::<State>();
        let (Some((line, picture)), Some(placement)) = (self.line, self.place(area, state.scroll))
        else {
            // Until the first image arrives, the plain text has to do.
            let input = layout.child(0);
            return Widget::draw(
                &self.input,
                &tree.children[0],
                renderer,
                theme,
                style,
                input,
                cursor,
                viewport,
            );
        };

        let input = tree.children[0].state.downcast_ref::<InputState>();
        renderer.with_layer(visible, |renderer| {
            let mut fill = |bounds, color| {
                let quad = Quad {
                    bounds,
                    ..Quad::default()
                };
                renderer.fill_quad(quad, Background::Color(color));
            };
            if input.is_focused() && !line.caret_stops.is_empty() {
                let selection = input.cursor().selection(&self.value);
                if let Some((start, end)) = selection {
                    let x = |index| placement.bounds.x + self.stop(index) * placement.scale;
                    let (from, to) = (x(start).min(x(end)), x(start).max(x(end)));
                    let marked = Rectangle {
                        x: from,
                        width: to - from,
                        ..placement.bounds
                    };
                    fill(marked, self.color.scale_alpha(0.25));
                } else if state.shows_caret()
                    && let Some(caret) = self.caret(input, area, state.scroll)
                {
                    fill(caret, self.color);
                }
            }
            let opacity = if line.text.is_empty() {
                PLACEHOLDER_OPACITY
            } else {
                1.0
            };
            renderer.draw_image(
                image::Image::new(picture.handle.clone())
                    .opacity(opacity)
                    .snap(true),
                placement.bounds,
                visible,
            );
        });
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Text
        } else {
            mouse::Interaction::None
        }
    }
}

impl State {
    fn shows_caret(&self) -> bool {
        let blinked = match (self.now, self.blinks_since) {
            (Some(now), Some(since)) => {
                now.saturating_duration_since(since).as_millis() / BLINK.as_millis()
            }
            _ => 0,
        };
        !self.is_window_unfocused && blinked % 2 == 0
    }
}

impl<'a> From<SpecimenInput<'a>> for Element<'a, Message> {
    fn from(input: SpecimenInput<'a>) -> Self {
        Element::new(input)
    }
}

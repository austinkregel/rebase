//! A scrollbar for the whole file, in place of the editor's own, which only knows the part
//! that is loaded. It looks the same (iced-code-editor, `render/view.rs`).

use iced::widget::canvas::{self, Action, Canvas, Frame, Geometry, Path};
use iced::{Color, Element, Event, Fill, Point, Rectangle, Renderer, Size, Theme, mouse};
use iced_code_editor::Style;

/// What the editor leaves free for its scrollbar, with the margin on both sides.
const WIDTH: f32 = 12.0;
const MARGIN: f32 = 2.0;
const RAIL: f32 = WIDTH - 2.0 * MARGIN;
const THUMB: f32 = 6.0;
/// In a file of gigabytes a thumb of the right length could not be grabbed.
const SHORTEST: f32 = 24.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Moved {
    /// Dragged to a place from 0 to 1.
    To(f64),
    Released,
}

pub struct Bar {
    /// Where the thumb is, from 0 to 1.
    pub at: f64,
    /// How much of the file is in view, from 0 to 1.
    pub shown: f64,
    pub style: Style,
}

#[derive(Debug, Default)]
pub struct State {
    /// Where the thumb was grabbed, from its top.
    grabbed: Option<f32>,
    is_near: bool,
    is_over: bool,
}

impl Bar {
    pub fn view<'a, Message: 'a>(self, moved: impl Fn(Moved) -> Message + 'a) -> Element<'a, Message> {
        Element::from(Canvas::new(self).width(WIDTH).height(Fill)).map(moved)
    }

    fn length(&self, height: f32) -> f32 {
        (height * self.shown as f32).clamp(SHORTEST.min(height), height)
    }

    fn top(&self, height: f32) -> f32 {
        ((height - self.length(height)) as f64 * self.at) as f32
    }
}

impl canvas::Program<Moved> for Bar {
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<Moved>> {
        let free = bounds.height - self.length(bounds.height);
        let to = |y: f32| Moved::To(if free > 0.0 { f64::from(y / free).clamp(0.0, 1.0) } else { 0.0 });
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let y = cursor.position_in(bounds)?.y;
                let top = self.top(bounds.height);
                let length = self.length(bounds.height);
                // Beside the thumb, its middle comes to the mouse.
                let grabbed = if (top..top + length).contains(&y) { y - top } else { length / 2.0 };
                state.grabbed = Some(grabbed);
                Some(Action::publish(to(y - grabbed)).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.grabbed.take()?;
                Some(Action::publish(Moved::Released).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.grabbed.is_some() => {
                let y = cursor.land().position()?.y - bounds.y;
                Some(Action::publish(to(y - state.grabbed?)).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let is_near = cursor.position().is_some_and(|at| (bounds.y..bounds.y + bounds.height).contains(&at.y));
                let is_over = cursor.is_over(bounds);
                let changed = (is_near, is_over) != (state.is_near, state.is_over);
                (state.is_near, state.is_over) = (is_near, is_over);
                changed.then(Action::request_redraw)
            }
            _ => None,
        }
    }

    fn draw(&self, state: &State, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let pill = |x: f32, y: f32, width: f32, height: f32| {
            Path::rounded_rectangle(Point::new(x, y), Size::new(width, height), (width / 2.0).into())
        };
        frame.fill(&pill(MARGIN, 0.0, RAIL, bounds.height), self.style.scrollbar_background);
        let opacity = match state {
            State { grabbed: Some(_), .. } | State { is_over: true, .. } => 1.0 / 0.6,
            State { is_near: true, .. } => 1.0,
            _ => 0.6,
        };
        let color = self.style.scroller_color;
        let color = Color { a: (color.a * opacity).min(1.0), ..color };
        frame.fill(&pill((WIDTH - THUMB) / 2.0, self.top(bounds.height), THUMB, self.length(bounds.height)), color);
        vec![frame.into_geometry()]
    }
}

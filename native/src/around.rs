//! Goes around a part of the window, for what iced's own widgets don't tell: where exactly a
//! button of the mouse was pressed, and which keys belong to the window and not to the part.

use iced::advanced::layout::{Layout, Limits, Node};
use iced::advanced::widget::operation::scrollable::{AbsoluteOffset, RelativeOffset};
use iced::advanced::widget::operation::{Outcome, Scrollable};
use iced::advanced::widget::{self, Id, Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, mouse, overlay, renderer};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Task, Theme, Vector};

/// Where a container, or something that is scrolled, is in the window.
pub fn place_of(id: &'static str) -> Task<Rectangle> {
    struct Place {
        id: Id,
        found: Option<Rectangle>,
        /// How far what is being looked through is scrolled, and what comes next.
        scrolled: Vector,
        next: Vector,
    }

    impl Operation<Rectangle> for Place {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Rectangle>)) {
            let around = self.scrolled;
            self.scrolled = around + std::mem::take(&mut self.next);
            operate(self);
            self.scrolled = around;
        }

        fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
            if id == Some(&self.id) {
                self.found = Some(bounds - self.scrolled);
            }
        }

        fn scrollable(&mut self, id: Option<&Id>, bounds: Rectangle, _: Rectangle, at: Vector, _: &mut dyn Scrollable) {
            self.container(id, bounds);
            self.next = at;
        }

        fn finish(&self) -> Outcome<Rectangle> {
            self.found.map_or(Outcome::None, Outcome::Some)
        }
    }

    widget::operate(Place { id: Id::new(id), found: None, scrolled: Vector::ZERO, next: Vector::ZERO })
}

/// Where to scroll to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scroll {
    By(f32),
    Page { back: bool },
    Start,
    End,
    /// No further than needed for this part of it to be in view.
    To { top: f32, height: f32 },
    /// This is at the top, if there is enough below it.
    Top(f32),
}

struct Scrolls {
    id: Id,
    to: Scroll,
}

impl<T> Operation<T> for Scrolls {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<T>)) {
        operate(self);
    }

    fn scrollable(&mut self, id: Option<&Id>, bounds: Rectangle, content: Rectangle, at: Vector, state: &mut dyn Scrollable) {
        /// What stays in view of a page, to find the place again.
        const KEPT: f32 = 40.0;
        if id != Some(&self.id) {
            return;
        }
        let page = (bounds.height - KEPT).max(KEPT);
        match self.to {
            Scroll::By(y) => state.scroll_by(AbsoluteOffset { x: 0.0, y }, bounds, content),
            Scroll::Page { back } => state.scroll_by(AbsoluteOffset { x: 0.0, y: if back { -page } else { page } }, bounds, content),
            Scroll::Start => state.snap_to(RelativeOffset { x: None, y: Some(0.0) }),
            Scroll::End => state.snap_to(RelativeOffset { x: None, y: Some(1.0) }),
            Scroll::To { top, height } => {
                let y = at.y.min(top).max(top + height - bounds.height);
                state.scroll_to(AbsoluteOffset { x: None, y: Some(y) });
            }
            Scroll::Top(y) => state.scroll_to(AbsoluteOffset { x: None, y: Some(y) }),
        }
    }
}

/// Scrolls what has this name, if it is there.
pub fn scroll<T: Send + 'static>(id: impl Into<Id>, to: Scroll) -> Task<T> {
    widget::operate(Scrolls { id: id.into(), to })
}

/// Scrolls what has the first name so that what has the second one is at its top.
pub fn scroll_to<T: Send + 'static>(id: impl Into<Id>, what: impl Into<Id>) -> Task<T> {
    widget::operate(Finds { id: id.into(), what: what.into(), top: None, found: None, then: |top, _| Scroll::Top(top) })
}

/// Scrolls what has the first name no further than needed to have what has the second one in view.
pub fn show<T: Send + 'static>(id: impl Into<Id>, what: impl Into<Id>) -> Task<T> {
    widget::operate(Finds { id: id.into(), what: what.into(), top: None, found: None, then: |top, height| Scroll::To { top, height } })
}

/// Looks how far down something is in what can be scrolled, and how high it is, and scrolls there.
/// Both at once: the window isn't drawn again for a second task.
struct Finds {
    id: Id,
    what: Id,
    top: Option<f32>,
    found: Option<(f32, f32)>,
    then: fn(f32, f32) -> Scroll,
}

impl<T: 'static> Operation<T> for Finds {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<T>)) {
        operate(self);
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&self.what) && self.found.is_none() {
            self.found = self.top.map(|top| (bounds.y - top, bounds.height));
        }
    }

    fn scrollable(&mut self, id: Option<&Id>, _: Rectangle, content: Rectangle, _: Vector, _: &mut dyn Scrollable) {
        if id == Some(&self.id) {
            self.top = Some(content.y);
        }
    }

    fn finish(&self) -> Outcome<T> {
        self.found.map_or(Outcome::None, |(top, height)| Outcome::Chain(Box::new(Scrolls { id: self.id.clone(), to: (self.then)(top, height) })))
    }
}

type Pressed<'a, M> = Box<dyn Fn(mouse::Button, Point) -> Option<M> + 'a>;

/// It adds nothing to the widget tree.
pub struct Around<'a, M> {
    content: Element<'a, M>,
    pressed: Option<Pressed<'a, M>>,
    held_back: Option<fn(&Event) -> bool>,
}

impl<'a, M: 'a> Around<'a, M> {
    pub fn new(content: impl Into<Element<'a, M>>) -> Around<'a, M> {
        Around { content: content.into(), pressed: None, held_back: None }
    }

    /// What a press leads to that nothing inside wanted. The place is one in the window, unless
    /// something around it is scrolled.
    pub fn on_press(self, pressed: impl Fn(mouse::Button, Point) -> Option<M> + 'a) -> Around<'a, M> {
        Around { pressed: Some(Box::new(pressed)), ..self }
    }

    /// Which events the part never gets.
    pub fn without(self, held_back: fn(&Event) -> bool) -> Around<'a, M> {
        Around { held_back: Some(held_back), ..self }
    }
}

impl<M> Widget<M, Theme, Renderer> for Around<'_, M> {
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn tag(&self) -> tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.content.as_widget().diff(tree);
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) -> Node {
        self.content.as_widget_mut().layout(tree, renderer, limits)
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.content.as_widget_mut().operate(tree, layout, renderer, operation);
    }

    fn update(
        &mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer,
        clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>, viewport: &Rectangle,
    ) {
        if self.held_back.is_some_and(|is| is(event)) {
            return;
        }
        self.content.as_widget_mut().update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
        if shell.is_event_captured() {
            return;
        }
        if let (Event::Mouse(mouse::Event::ButtonPressed(button)), Some(pressed)) = (event, &self.pressed)
            && let Some(at) = cursor.position_over(layout.bounds())
            && let Some(message) = pressed(*button, at)
        {
            shell.publish(message);
            shell.capture_event();
        }
    }

    fn draw(
        &self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>,
        cursor: mouse::Cursor, viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &Renderer, viewport: &Rectangle, translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(tree, layout, renderer, viewport, translation)
    }
}

impl<'a, M: 'a> From<Around<'a, M>> for Element<'a, M> {
    fn from(around: Around<'a, M>) -> Self {
        Element::new(around)
    }
}

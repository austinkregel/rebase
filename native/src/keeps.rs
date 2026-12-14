//! Keeps how far something was scrolled.
//!
//! iced keeps that where the widget is, so it is gone as soon as something else shows there: a
//! PDF would start at its first page each time its tab was left.

use std::cell::Cell;

use iced::advanced::layout::{Layout, Limits, Node};
use iced::advanced::widget::operation::Scrollable;
use iced::advanced::widget::operation::scrollable::RelativeOffset;
use iced::advanced::widget::{Id, Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, mouse, overlay, renderer};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector};

/// How far it is, from 0 to 1 in each direction. With another width it is still about the same.
pub type Place = Cell<Vector>;

/// Goes around something that is scrolled.
pub struct Keeps<'a, M> {
    at: &'a Place,
    content: Element<'a, M>,
}

impl<'a, M> Keeps<'a, M> {
    pub fn new(at: &'a Place, content: impl Into<Element<'a, M>>) -> Keeps<'a, M> {
        Keeps { at, content: content.into() }
    }
}

/// Whether it was scrolled to its place since it is here.
struct IsBack(bool);

struct GoesBack(Vector);

impl Operation for GoesBack {
    /// What is in it can be scrolled, too, and isn't meant.
    fn traverse(&mut self, _: &mut dyn FnMut(&mut dyn Operation)) {}

    fn scrollable(&mut self, _: Option<&Id>, _: Rectangle, _: Rectangle, _: Vector, state: &mut dyn Scrollable) {
        state.snap_to(RelativeOffset { x: Some(self.0.x), y: Some(self.0.y) });
    }
}

struct Looks(Vector);

impl Operation for Looks {
    fn traverse(&mut self, _: &mut dyn FnMut(&mut dyn Operation)) {}

    fn scrollable(&mut self, _: Option<&Id>, bounds: Rectangle, content: Rectangle, at: Vector, _: &mut dyn Scrollable) {
        // Something that isn't there yet, or fits for now, says nothing about the place.
        let of = |at: f32, room: f32, before: f32| if room > 0.0 { (at / room).clamp(0.0, 1.0) } else { before };
        self.0 = Vector::new(of(at.x, content.width - bounds.width, self.0.x), of(at.y, content.height - bounds.height, self.0.y));
    }
}

impl<M> Widget<M, Theme, Renderer> for Keeps<'_, M> {
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<IsBack>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(IsBack(false))
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) -> Node {
        let node = self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits);
        if !std::mem::replace(&mut tree.state.downcast_mut::<IsBack>().0, true) {
            self.content.as_widget_mut().operate(&mut tree.children[0], Layout::new(&node), renderer, &mut GoesBack(self.at.get()));
        }
        node
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer,
        clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>, viewport: &Rectangle,
    ) {
        let tree = &mut tree.children[0];
        self.content.as_widget_mut().update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
        let mut looks = Looks(self.at.get());
        self.content.as_widget_mut().operate(tree, layout, renderer, &mut looks);
        self.at.set(looks.0);
    }

    fn draw(
        &self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>,
        cursor: mouse::Cursor, viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &Renderer, viewport: &Rectangle, translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
}

impl<'a, M: 'a> From<Keeps<'a, M>> for Element<'a, M> {
    fn from(keeps: Keeps<'a, M>) -> Self {
        Element::new(keeps)
    }
}

#[cfg(test)]
mod tests {
    use iced::advanced::clipboard;
    use iced::advanced::renderer::Headless;
    use iced::futures::executor::block_on;
    use iced::widget::{scrollable, space};
    use iced::{Font, Pixels, window};

    use super::*;

    /// 900 high, in 100.
    fn list(at: &Place) -> Element<'_, ()> {
        Keeps::new(at, scrollable(space().width(50).height(900)).height(100)).into()
    }

    /// Draws it once, scrolled to this place first if there is one. Returns where it is then.
    fn show(tree: &mut Tree, at: &Place, to: Option<f32>) -> f32 {
        let renderer = block_on(<Renderer as Headless>::new(Font::default(), Pixels(13.0), None)).expect("a renderer");
        let mut list = list(at);
        tree.diff(&list);
        let view = Size::new(50.0, 100.0);
        let node = list.as_widget_mut().layout(tree, &renderer, &Limits::new(Size::ZERO, view));
        let layout = Layout::new(&node);
        if let Some(y) = to {
            list.as_widget_mut().operate(tree, layout, &renderer, &mut GoesBack(Vector::new(0.0, y)));
        }
        let event = Event::Window(window::Event::RedrawRequested(std::time::Instant::now()));
        let (mut messages, bounds) = (Vec::new(), Rectangle::with_size(view));
        let mut shell = Shell::new(&mut messages);
        list.as_widget_mut().update(tree, &event, layout, mouse::Cursor::Unavailable, &renderer, &mut clipboard::Null, &mut shell, &bounds);
        let mut looks = Looks(Vector::ZERO);
        list.as_widget_mut().operate(tree, layout, &renderer, &mut looks);
        looks.0.y
    }

    #[test]
    fn what_comes_back_is_where_it_was() {
        let at = Place::default();
        let mut tree = Tree::new(list(&at));
        assert_eq!(show(&mut tree, &at, None), 0.0);
        assert_eq!(show(&mut tree, &at, Some(0.5)), 0.5);
        assert_eq!(at.get().y, 0.5);
        assert_eq!(show(&mut Tree::new(list(&at)), &at, None), 0.5, "something else was there meanwhile");
        // It goes back once, and not each time it is drawn.
        at.set(Vector::ZERO);
        assert_eq!(show(&mut tree, &at, None), 0.5);
    }

    #[test]
    fn what_fits_says_nothing_about_the_place() {
        let mut looks = Looks(Vector::new(0.2, 0.7));
        let room = Rectangle::with_size(Size::new(100.0, 100.0));
        struct Nothing;
        impl Scrollable for Nothing {
            fn snap_to(&mut self, _: RelativeOffset<Option<f32>>) {}
            fn scroll_to(&mut self, _: iced::advanced::widget::operation::scrollable::AbsoluteOffset<Option<f32>>) {}
            fn scroll_by(&mut self, _: iced::advanced::widget::operation::scrollable::AbsoluteOffset, _: Rectangle, _: Rectangle) {}
        }
        looks.scrollable(None, room, Rectangle::with_size(Size::new(200.0, 80.0)), Vector::new(50.0, 0.0), &mut Nothing);
        assert_eq!(looks.0, Vector::new(0.5, 0.7));
    }
}

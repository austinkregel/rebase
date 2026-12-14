//! Keeps apart what widgets remember, when one thing is shown where another was.
//!
//! iced knows widgets by their place. A text shown where another one was would go on with the
//! other's pointer and keyboard. `keyed::Column` is meant for this, but with as many children as
//! before it hands what the old ones remember to the new ones, also when they are another kind of
//! widget, and then the program ends ("Downcast on stateless state").

use iced::advanced::layout::{Layout, Limits, Node};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, mouse, overlay, renderer};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector};

/// `of` says what is shown. As soon as it is another one, nothing is remembered.
pub struct Apart<'a, K, M> {
    of: K,
    content: Element<'a, M>,
}

impl<'a, K, M> Apart<'a, K, M> {
    pub fn new(of: K, content: impl Into<Element<'a, M>>) -> Apart<'a, K, M> {
        Apart { of, content: content.into() }
    }
}

impl<K: Clone + PartialEq + 'static, M> Widget<M, Theme, Renderer> for Apart<'_, K, M> {
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<K>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(self.of.clone())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        let of = tree.state.downcast_mut::<K>();
        if *of == self.of {
            tree.diff_children(std::slice::from_ref(&self.content));
        } else {
            of.clone_from(&self.of);
            tree.children = self.children();
        }
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) -> Node {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer,
        clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>, viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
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

impl<'a, K: Clone + PartialEq + 'static, M: 'a> From<Apart<'a, K, M>> for Element<'a, M> {
    fn from(apart: Apart<'a, K, M>) -> Self {
        Element::new(apart)
    }
}

#[cfg(test)]
mod tests {
    use iced::widget::{container, space, text_input};

    use super::*;

    fn field(of: u8) -> Element<'static, ()> {
        Apart::new(of, text_input::<(), Theme, Renderer>("", "").on_input(|_| ())).into()
    }

    /// Whether the field in there has the keyboard.
    fn has_keyboard(tree: &Tree) -> bool {
        tree.children[0].state.downcast_ref::<text_input::State<<Renderer as iced::advanced::text::Renderer>::Paragraph>>().is_focused()
    }

    fn give_keyboard(tree: &mut Tree) {
        tree.children[0].state.downcast_mut::<text_input::State<<Renderer as iced::advanced::text::Renderer>::Paragraph>>().focus();
    }

    #[test]
    fn the_same_thing_is_remembered() {
        let mut tree = Tree::new(field(1));
        give_keyboard(&mut tree);
        tree.diff(field(1));
        assert!(has_keyboard(&tree));
    }

    #[test]
    fn nothing_goes_over_to_another_thing() {
        let mut tree = Tree::new(field(1));
        give_keyboard(&mut tree);
        tree.diff(field(2));
        assert!(!has_keyboard(&tree));
        tree.diff(field(1));
        assert!(!has_keyboard(&tree));
    }

    /// A terminal where a text was ended the program.
    #[test]
    fn another_kind_of_widget_starts_anew() {
        let empty = |of: u8| -> Element<'static, ()> { Apart::new(of, container(space())).into() };
        let mut tree = Tree::new(empty(1));
        tree.diff(field(2));
        assert!(!has_keyboard(&tree));
        tree.diff(empty(2));
        tree.diff(field(2));
        assert!(!has_keyboard(&tree));
    }
}

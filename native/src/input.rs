//! Keys and clicks. iced's own buttons can't be reached with the keyboard, so moving between
//! them and pressing them is the program's work, as in Sunday.

use iced::keyboard::{self, Modifiers, key::Named};
use iced::widget::pane_grid::Direction;
use iced::{Event, event, mouse, window};

use crate::app::Message;
use crate::files::Towards;
use crate::layout::Side;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Tab { back: bool },
    /// Enter or Space.
    Enter,
    Towards(Towards),
    Escape,
    /// What can be done with what the keyboard is on.
    Menu,
    Rename,
    Delete,
}

/// Keys that mean the same wherever the keyboard is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    Save,
    Close,
    /// The next tab, or the one before.
    Turn { back: bool },
    /// The tab goes to a new part on that side.
    Split(Direction),
    Fold(Side),
    /// To the next part of the window, or the one before. Out of a text, where Tab means Tab.
    Region { back: bool },
}

fn shortcut(key: &keyboard::Key, modifiers: Modifiers) -> Option<Shortcut> {
    use keyboard::Key;
    let shift = modifiers.shift();
    if modifiers.alt() || modifiers.logo() {
        return None;
    }
    if let Key::Named(Named::F6) = key
        && !modifiers.control()
    {
        return Some(Shortcut::Region { back: shift });
    }
    if !modifiers.control() {
        return None;
    }
    match key {
        Key::Named(Named::Tab) => Some(Shortcut::Turn { back: shift }),
        Key::Named(Named::PageUp) if !shift => Some(Shortcut::Turn { back: true }),
        Key::Named(Named::PageDown) if !shift => Some(Shortcut::Turn { back: false }),
        Key::Character(letter) => match (letter.to_lowercase().as_str(), shift) {
            ("s", false) => Some(Shortcut::Save),
            ("w", false) => Some(Shortcut::Close),
            ("b", false) => Some(Shortcut::Fold(Side::Machines)),
            ("j", false) => Some(Shortcut::Fold(Side::Tools)),
            ("\\", false) => Some(Shortcut::Split(Direction::Right)),
            ("\\" | "|", true) => Some(Shortcut::Split(Direction::Down)),
            _ => None,
        },
        _ => None,
    }
}

/// Whether a text doesn't get this, because it is a shortcut of the window.
pub fn is_shortcut(event: &Event) -> bool {
    matches!(event, Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) if shortcut(key, *modifiers).is_some())
}

pub fn read(event: Event, status: event::Status, _: window::Id) -> Option<Message> {
    // A field has had the key already, and done what it means there.
    let used = status == event::Status::Captured;
    if let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, repeat, .. }) = &event
        && let Some(shortcut) = shortcut(key, *modifiers)
    {
        let can_repeat = matches!(shortcut, Shortcut::Turn { .. });
        return (can_repeat || !repeat).then_some(Message::Shortcut(shortcut));
    }
    match event {
        Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Named(key), modifiers, repeat, .. }) => {
            let key = match key {
                Named::Tab => Key::Tab { back: modifiers.shift() },
                Named::Escape if !repeat => Key::Escape,
                Named::ArrowDown => Key::Towards(Towards::Down),
                Named::ArrowUp => Key::Towards(Towards::Up),
                _ if used => return None,
                Named::Enter | Named::Space if !repeat => Key::Enter,
                Named::ContextMenu if !repeat => Key::Menu,
                Named::F10 if !repeat && modifiers == Modifiers::SHIFT => Key::Menu,
                Named::F2 if !repeat && modifiers.is_empty() => Key::Rename,
                Named::Delete if !repeat && modifiers.is_empty() => Key::Delete,
                Named::ArrowRight => Key::Towards(Towards::In),
                Named::ArrowLeft => Key::Towards(Towards::Out),
                Named::Home => Key::Towards(Towards::First),
                Named::End => Key::Towards(Towards::Last),
                _ => return None,
            };
            Some(Message::Key(key))
        }
        Event::Mouse(mouse::Event::ButtonPressed(_)) => Some(Message::Clicked),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => Some(Message::Released),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_keeps_its_own_keys() {
        let press = |named, status| {
            let event = keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(named),
                modified_key: keyboard::Key::Named(named),
                physical_key: keyboard::key::Physical::Unidentified(keyboard::key::NativeCode::Unidentified),
                location: keyboard::Location::Standard,
                modifiers: keyboard::Modifiers::default(),
                text: None,
                repeat: false,
            };
            match read(Event::Keyboard(event), status, window::Id::unique()) {
                Some(Message::Key(key)) => Some(key),
                _ => None,
            }
        };
        let (used, free) = (event::Status::Captured, event::Status::Ignored);
        for named in [Named::Enter, Named::Space, Named::ArrowLeft, Named::Home] {
            assert!(press(named, free).is_some() && press(named, used).is_none(), "{named:?}");
        }
        assert_eq!(press(Named::Escape, used), Some(Key::Escape));
        assert_eq!(press(Named::ArrowDown, used), Some(Key::Towards(Towards::Down)));
    }
    #[test]
    fn shortcuts() {
        let (none, shift, ctrl) = (Modifiers::empty(), Modifiers::SHIFT, Modifiers::CTRL);
        let letter = |it: &str| keyboard::Key::Character(it.into());
        let named = keyboard::Key::Named;
        for (key, modifiers, expected) in [
            (letter("s"), ctrl, Some(Shortcut::Save)),
            (letter("S"), ctrl, Some(Shortcut::Save)),
            (letter("s"), none, None),
            (letter("s"), ctrl | Modifiers::ALT, None),
            (letter("w"), ctrl | shift, None),
            (letter("\\"), ctrl, Some(Shortcut::Split(Direction::Right))),
            (letter("\\"), ctrl | shift, Some(Shortcut::Split(Direction::Down))),
            (named(Named::Tab), none, None),
            (named(Named::Tab), ctrl | shift, Some(Shortcut::Turn { back: true })),
            (named(Named::PageDown), ctrl, Some(Shortcut::Turn { back: false })),
            (named(Named::F6), shift, Some(Shortcut::Region { back: true })),
        ] {
            assert_eq!(shortcut(&key, modifiers), expected, "{key:?} {modifiers:?}");
        }
    }
}

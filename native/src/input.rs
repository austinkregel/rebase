//! Keys and clicks. iced's own buttons can't be reached with the keyboard, so moving between
//! them and pressing them is the program's work, as in Sunday.

use iced::keyboard::{self, key::Named};
use iced::{Event, event, mouse, window};

use crate::app::Message;
use crate::files::Towards;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Tab { back: bool },
    /// Enter or Space.
    Enter,
    Towards(Towards),
    Escape,
}

pub fn read(event: Event, status: event::Status, _: window::Id) -> Option<Message> {
    // A field has had the key already, and done what it means there.
    let used = status == event::Status::Captured;
    match event {
        Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Named(key), modifiers, repeat, .. }) => {
            let key = match key {
                Named::Tab => Key::Tab { back: modifiers.shift() },
                Named::Escape if !repeat => Key::Escape,
                Named::ArrowDown => Key::Towards(Towards::Down),
                Named::ArrowUp => Key::Towards(Towards::Up),
                _ if used => return None,
                Named::Enter | Named::Space if !repeat => Key::Enter,
                Named::ArrowRight => Key::Towards(Towards::In),
                Named::ArrowLeft => Key::Towards(Towards::Out),
                Named::Home => Key::Towards(Towards::First),
                Named::End => Key::Towards(Towards::Last),
                _ => return None,
            };
            Some(Message::Key(key))
        }
        Event::Mouse(mouse::Event::ButtonPressed(_)) => Some(Message::Clicked),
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
}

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
    /// As far as there is room for.
    Page { back: bool },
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
    /// A new terminal.
    Terminal,
    /// Look for something in a terminal, or clear it.
    Find,
    Clear,
    /// Between a text and what it says.
    Preview,
    /// The command palette, or away with it.
    Palette,
}

/// Whether a terminal that has the keyboard gives a shortcut away. Programs there have a use
/// for nearly every key, so the window only has a few.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    Everywhere,
    NotInTerminals,
}

fn shortcut(key: &keyboard::Key, modifiers: Modifiers) -> Option<(Shortcut, Reach)> {
    use keyboard::Key;
    let shift = modifiers.shift();
    let usual = |shortcut| Some((shortcut, Reach::NotInTerminals));
    let always = |shortcut| Some((shortcut, Reach::Everywhere));
    if modifiers.alt() || modifiers.logo() {
        return None;
    }
    if let Key::Named(Named::F6) = key
        && !modifiers.control()
    {
        return if shift { always(Shortcut::Region { back: true }) } else { usual(Shortcut::Region { back: false }) };
    }
    if !modifiers.control() {
        return None;
    }
    match key {
        Key::Named(Named::Tab) => always(Shortcut::Turn { back: shift }),
        Key::Named(Named::PageUp) if !shift => usual(Shortcut::Turn { back: true }),
        Key::Named(Named::PageDown) if !shift => usual(Shortcut::Turn { back: false }),
        Key::Character(letter) => match (letter.to_lowercase().as_str(), shift) {
            ("s", false) => usual(Shortcut::Save),
            ("w", false) => usual(Shortcut::Close),
            ("w", true) => always(Shortcut::Close),
            ("b", false) => usual(Shortcut::Fold(Side::Machines)),
            ("j", false) => usual(Shortcut::Fold(Side::Tools)),
            ("\\", false) => usual(Shortcut::Split(Direction::Right)),
            ("\\" | "|", true) => always(Shortcut::Split(Direction::Down)),
            ("`", false) => always(Shortcut::Terminal),
            ("v", true) => usual(Shortcut::Preview),
            ("f", true) => always(Shortcut::Find),
            ("k", true) => always(Shortcut::Clear),
            ("p", true) => always(Shortcut::Palette),
            _ => None,
        },
        _ => None,
    }
}

/// What a shortcut is called, or nothing if there is none here.
pub fn keys(wanted: Shortcut, is_in_terminal: bool) -> &'static str {
    const ALL: &[&str] = &[
        "Ctrl+S", "Ctrl+W", "Ctrl+Shift+W", "Ctrl+Tab", "Ctrl+Shift+Tab", "Ctrl+\\", "Ctrl+Shift+\\", "Ctrl+B", "Ctrl+J", "F6", "Shift+F6",
        "Ctrl+`", "Ctrl+Shift+F", "Ctrl+Shift+K", "Ctrl+Shift+V", "Ctrl+Shift+P",
    ];
    let does = |keys: &str| match read_keys(keys).and_then(|(key, modifiers)| shortcut(&key, modifiers)) {
        Some((it, reach)) => it == wanted && (reach == Reach::Everywhere || !is_in_terminal),
        None => false,
    };
    ALL.iter().copied().find(|keys| does(keys)).unwrap_or_default()
}

/// Whether the window takes these keys for itself, so that a text never has them.
pub fn is_for_the_window(keys: &str) -> bool {
    read_keys(keys).is_some_and(|(key, modifiers)| shortcut(&key, modifiers).is_some())
}

/// The keys that are written like this.
fn read_keys(keys: &str) -> Option<(keyboard::Key, Modifiers)> {
    let mut parts: Vec<&str> = keys.split('+').collect();
    let key = match parts.pop()? {
        "Tab" => keyboard::Key::Named(Named::Tab),
        "F6" => keyboard::Key::Named(Named::F6),
        key => keyboard::Key::Character(key.to_lowercase().into()),
    };
    let modifiers = parts.into_iter().map(|it| match it {
        "Ctrl" => Some(Modifiers::CTRL),
        "Shift" => Some(Modifiers::SHIFT),
        "Alt" => Some(Modifiers::ALT),
        _ => None,
    });
    Some((key, modifiers.collect::<Option<Vec<_>>>()?.into_iter().fold(Modifiers::empty(), |all, it| all | it)))
}

/// Whether a text doesn't get this, because it is a shortcut of the window.
pub fn is_shortcut(event: &Event) -> bool {
    matches!(event, Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) if shortcut(key, *modifiers).is_some())
}

/// Whether a terminal doesn't get this key.
pub fn is_kept_from_terminals(key: &keyboard::Key, modifiers: Modifiers) -> bool {
    shortcut(key, modifiers).is_some_and(|(_, reach)| reach == Reach::Everywhere)
}

pub fn read(event: Event, status: event::Status, _: window::Id) -> Option<Message> {
    // A field has had the key already, and done what it means there.
    let used = status == event::Status::Captured;
    if let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, repeat, .. }) = &event
        && let Some((shortcut, reach)) = shortcut(key, *modifiers)
    {
        let can_repeat = matches!(shortcut, Shortcut::Turn { .. });
        return (can_repeat || !repeat).then_some(Message::Shortcut(shortcut, reach));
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
                Named::PageUp => Key::Page { back: true },
                Named::PageDown => Key::Page { back: false },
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
    fn shortcuts_have_names() {
        use Shortcut as S;
        for (shortcut, keys_here, in_terminal) in [
            (S::Save, "Ctrl+S", ""),
            (S::Close, "Ctrl+W", "Ctrl+Shift+W"),
            (S::Turn { back: true }, "Ctrl+Shift+Tab", "Ctrl+Shift+Tab"),
            (S::Split(Direction::Right), "Ctrl+\\", ""),
            (S::Split(Direction::Down), "Ctrl+Shift+\\", "Ctrl+Shift+\\"),
            (S::Fold(Side::Tools), "Ctrl+J", ""),
            (S::Fold(Side::Files), "", ""),
            (S::Region { back: true }, "Shift+F6", "Shift+F6"),
            (S::Terminal, "Ctrl+`", "Ctrl+`"),
            (S::Palette, "Ctrl+Shift+P", "Ctrl+Shift+P"),
        ] {
            assert_eq!((keys(shortcut, false), keys(shortcut, true)), (keys_here, in_terminal), "{shortcut:?}");
        }
        // The editor unfolds everything with the first, and the window folds its tools with it.
        assert!(is_for_the_window("Ctrl+J") && is_for_the_window("Ctrl+Shift+P"));
        assert!(!is_for_the_window("Ctrl+K") && !is_for_the_window("Alt+↑") && !is_for_the_window(""));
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
            (letter("e"), ctrl | shift, None),
            (letter("V"), ctrl | shift, Some(Shortcut::Preview)),
            (letter("\\"), ctrl, Some(Shortcut::Split(Direction::Right))),
            (letter("\\"), ctrl | shift, Some(Shortcut::Split(Direction::Down))),
            (named(Named::Tab), none, None),
            (named(Named::Tab), ctrl | shift, Some(Shortcut::Turn { back: true })),
            (named(Named::PageDown), ctrl, Some(Shortcut::Turn { back: false })),
            (named(Named::F6), shift, Some(Shortcut::Region { back: true })),
        ] {
            assert_eq!(shortcut(&key, modifiers).map(|(it, _)| it), expected, "{key:?} {modifiers:?}");
        }
        // A terminal has what programs there use, and there is a way out of it.
        for (key, modifiers, is_kept) in [
            (letter("w"), ctrl, false),
            (letter("\\"), ctrl, false),
            (named(Named::F6), none, false),
            (named(Named::PageUp), ctrl, false),
            (named(Named::Tab), none, false),
            (named(Named::F6), shift, true),
            (named(Named::Tab), ctrl, true),
            (letter("W"), ctrl | shift, true),
            (letter("C"), ctrl | shift, false),
            (letter("V"), ctrl | shift, false),
        ] {
            assert_eq!(is_kept_from_terminals(&key, modifiers), is_kept, "{key:?} {modifiers:?}");
        }
    }
}

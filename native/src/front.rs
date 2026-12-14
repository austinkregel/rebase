//! What stands in front of the window until it is answered: a menu, a question, the command
//! palette (`palette.rs`), or the list of notifications.

use iced::widget::pane_grid::Direction;
use iced::{Point, Size};

use crate::app::Control;
use crate::connection::Change;
use crate::files::{Named, Of, Towards};
use crate::input::Shortcut;
use crate::palette::Palette;
use crate::panes::TabId;
use crate::projects::Does;
use crate::settings::Theme;

/// What can be chosen in front of the window.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Only goes away.
    Nothing,
    Show(TabId),
    /// Asks first about those with changes.
    Close(Vec<TabId>),
    SaveAndClose(Vec<TabId>),
    /// The changes are lost.
    Drop(Vec<TabId>),
    /// To a new part on that side.
    Split(TabId, Direction),
    Copy(String),
    /// Opens a file or folder of the tree.
    Open(String),
    /// A name is typed in the tree.
    Name(Named),
    /// Asks first.
    Delete(String),
    /// It was asked for in this tree.
    Change { of: Of, machine: String, change: Change, force: bool },
    /// Opens a terminal, in a folder if one is named. Asks for the account if it isn't known.
    Terminal { machine: String, folder: Option<String>, user: Option<String> },
    Paste(TabId),
    SelectAll(TabId),
    Clear(TabId),
    Find(TabId),
    Project(Does),
    /// A folder is read once more.
    ReadAgain(String),
    SaveAll,
    ClearNotifications,
    Theme(Theme),
    /// Shows the files of a server.
    Machine(String),
    /// What a button does, and what keys do.
    Press(Control),
    Shortcut(Shortcut),
    /// A command of the editor, by its name, for the text that shows.
    Edit(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub label: String,
    pub action: Action,
    /// It can't be chosen now.
    pub is_off: bool,
    /// There is a line before it.
    pub starts: bool,
    pub is_dangerous: bool,
}

impl Item {
    pub fn new(label: impl Into<String>, action: Action) -> Item {
        Item { label: label.into(), action, is_off: false, starts: false, is_dangerous: false }
    }

    pub fn off_if(self, is_off: bool) -> Item {
        Item { is_off, ..self }
    }

    pub fn starting(self) -> Item {
        Item { starts: true, ..self }
    }

    pub fn starting_if(self, starts: bool) -> Item {
        Item { starts, ..self }
    }

    pub fn dangerous(self) -> Item {
        Item { is_dangerous: true, ..self }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Menu {
    /// Where the pointer was.
    pub at: Point,
    pub items: Vec<Item>,
    /// The one the keyboard is on.
    pub chosen: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Plain,
    /// What most people want.
    Main,
    /// There is no way back.
    Danger,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub asks: String,
    pub says: String,
    /// What was typed so far, if something has to be.
    pub field: Option<String>,
    pub answers: Vec<(String, Kind, Action)>,
    pub chosen: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Front {
    Menu(Menu),
    Question(Question),
    Palette(Palette),
    /// With the one that the keyboard is on.
    Notifications(Option<u64>),
}

impl Question {
    /// About something with no way back. Enter alone doesn't do it.
    pub fn dangerous(asks: String, says: String, does: &str, action: Action) -> Question {
        let answers = vec![("Cancel".to_owned(), Kind::Plain, Action::Nothing), (does.to_owned(), Kind::Danger, action)];
        Question { asks, says, field: None, answers, chosen: 0 }
    }
}

impl Menu {
    pub const ITEM: f32 = 26.0;
    /// The line between two groups, with the room around it.
    pub const LINE: f32 = 9.0;
    /// Around all of them.
    pub const PAD: f32 = 4.0;
    const NARROWEST: f32 = 176.0;
    /// Beside the words, with the border.
    const BESIDE: f32 = 26.0;
    /// What stays free to the window's edge.
    const MARGIN: f32 = 6.0;

    pub fn new(at: Point, items: Vec<Item>) -> Menu {
        Menu { at, items, chosen: None }
    }

    /// Where it is in a window of this size, and how large.
    pub fn place(&self, window: Size, letter: f32) -> (Point, Size) {
        let longest = self.items.iter().map(|item| item.label.chars().count()).max().unwrap_or_default();
        let lines = self.items.iter().filter(|item| item.starts).count();
        let room = Size::new((window.width - 2.0 * Self::MARGIN).max(0.0), (window.height - 2.0 * Self::MARGIN).max(0.0));
        let width = (longest as f32 * letter + Self::BESIDE).max(Self::NARROWEST).min(room.width);
        let height = (self.items.len() as f32 * Self::ITEM + lines as f32 * Self::LINE + 2.0 * Self::PAD + 2.0).min(room.height);
        let within = |at: f32, length: f32, all: f32| at.min(all - Self::MARGIN - length).max(Self::MARGIN);
        (Point::new(within(self.at.x, width, window.width), within(self.at.y, height, window.height)), Size::new(width, height))
    }

    fn step(&mut self, towards: Towards) {
        let can: Vec<usize> = (0..self.items.len()).filter(|at| !self.items[*at].is_off).collect();
        let Some(last) = can.len().checked_sub(1) else { return };
        let at = self.chosen.and_then(|chosen| can.iter().position(|it| *it == chosen));
        let to = match (towards, at) {
            (Towards::First, _) | (Towards::Down, None) => 0,
            (Towards::Last, _) | (Towards::Up, None) => last,
            (Towards::Down, Some(at)) => if at == last { 0 } else { at + 1 },
            (Towards::Up, Some(at)) => at.checked_sub(1).unwrap_or(last),
            (Towards::In | Towards::Out, _) => return,
        };
        self.chosen = Some(can[to]);
    }
}

impl Front {
    /// The arrow keys, and Tab.
    pub fn step(&mut self, towards: Towards) {
        match self {
            Front::Menu(menu) => menu.step(towards),
            Front::Palette(palette) => palette.step(towards),
            // Only the window knows them.
            Front::Notifications(_) => {}
            Front::Question(question) => {
                let last = question.answers.len() - 1;
                question.chosen = match towards {
                    Towards::Up | Towards::Out => question.chosen.checked_sub(1).unwrap_or(last),
                    Towards::Down | Towards::In => if question.chosen == last { 0 } else { question.chosen + 1 },
                    Towards::First => 0,
                    Towards::Last => last,
                };
            }
        }
    }

    /// What Enter does. Nothing yet in a menu that the keyboard isn't in.
    pub fn chosen(&self) -> Option<Action> {
        match self {
            Front::Menu(menu) => menu.chosen.map(|at| menu.items[at].action.clone()),
            Front::Question(question) => Some(question.answers[question.chosen].2.clone()),
            Front::Palette(palette) => palette.action(),
            Front::Notifications(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu() -> Menu {
        let items = vec![
            Item::new("Close", Action::Close(vec![])),
            Item::new("Close Others", Action::Nothing).off_if(true),
            Item::new("Copy Path", Action::Copy("/a".into())).starting(),
        ];
        Menu::new(Point::new(100.0, 50.0), items)
    }

    #[test]
    fn the_keyboard_goes_round_in_a_menu() {
        let mut front = Front::Menu(menu());
        assert_eq!(front.chosen(), None);
        for (towards, at) in [(Towards::Down, 0), (Towards::Down, 2), (Towards::Down, 0), (Towards::Up, 2), (Towards::First, 0), (Towards::In, 0), (Towards::Last, 2)] {
            front.step(towards);
            let Front::Menu(Menu { chosen, .. }) = &front else { panic!() };
            assert_eq!(*chosen, Some(at), "what is off is passed by");
        }
        assert_eq!(front.chosen(), Some(Action::Copy("/a".into())));
    }

    #[test]
    fn a_menu_stays_in_the_window() {
        let window = Size::new(1000.0, 600.0);
        let at = |x, y| Menu { at: Point::new(x, y), ..menu() }.place(window, 7.5);
        let size = Size::new(176.0, 3.0 * 26.0 + 9.0 + 10.0);
        assert_eq!(at(100.0, 50.0), (Point::new(100.0, 50.0), size));
        assert_eq!(at(990.0, 590.0).0, Point::new(1000.0 - 6.0 - 176.0, 600.0 - 6.0 - size.height));
        let many = Menu::new(Point::new(0.0, 300.0), vec![Item::new("x".repeat(40), Action::Nothing); 50]);
        assert_eq!(many.place(window, 7.5), (Point::new(6.0, 6.0), Size::new(326.0, 588.0)), "the rest is scrolled to");
    }

    #[test]
    fn a_question_always_has_an_answer() {
        let answer = |label: &str, action| (label.to_owned(), Kind::Plain, action);
        let answers = vec![answer("Cancel", Action::Nothing), answer("Drop", Action::Drop(vec![])), answer("Save", Action::SaveAndClose(vec![]))];
        let mut front = Front::Question(Question { asks: "?".into(), says: String::new(), field: None, answers, chosen: 2 });
        assert_eq!(front.chosen(), Some(Action::SaveAndClose(vec![])));
        front.step(Towards::In);
        assert_eq!(front.chosen(), Some(Action::Nothing));
        front.step(Towards::Up);
        front.step(Towards::Out);
        assert_eq!(front.chosen(), Some(Action::Drop(vec![])));
    }
}

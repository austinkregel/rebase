//! The middle of the window: the open files, where each of them is, and what happens to them.
//! `view/middle.rs` draws it. What it needs from the rest of the window it puts in `Out`s.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use iced::futures::channel::oneshot;
use iced::widget::pane_grid::{Direction, ResizeEvent};
use iced::{Point, Rectangle, Size, Task};
use iced_code_editor::Message as EditorMessage;
use serde::{Deserialize, Serialize};

use crate::bar::Moved;
use crate::connection::{Answer, Command};
use crate::front::{Action, Item, Kind, Menu, Question};
use crate::look;
use crate::panes::{Pane, Panes, Place, Saved, TabId};
use crate::paths;
use crate::tabs::{Act, Tab, is_click};

/// After this long without moving the scrollbar, the text there is read.
const PAUSE: Duration = Duration::from_millis(150);
/// How far the pointer moves with a tab before that means to take it somewhere.
const STILL: f32 = 5.0;

/// The room in a tab before its name, after it, and for the dot or the cross at its end.
pub const BEFORE: f32 = 12.0;
pub const BETWEEN: f32 = 4.0;
pub const CROSS: f32 = 18.0;
pub const AFTER: f32 = 6.0;

#[derive(Debug, Clone)]
pub enum Message {
    Editor(TabId, EditorMessage),
    /// A tab was pressed. It shows, and goes where the pointer goes.
    Hold(TabId),
    /// The pointer moved with it, in a middle of this size.
    Moved(Point, Size),
    Left,
    LetGo,
    /// The pointer was pressed somewhere in a part.
    Into(Pane),
    Menu(TabId, Point),
    /// The tabs of a part that have no room in its strip, and all others.
    All(Pane, Point),
    Close(TabId),
    Bar(TabId, Moved),
    /// The scrollbar has rested since this move.
    BarRested(TabId, usize),
    Act(TabId, Act),
    Resized(ResizeEvent),
}

/// What the rest of the window has to do.
#[derive(Debug)]
pub enum Out {
    Ask(Command),
    /// The keyboard is for the text now.
    Focus,
    Menu(Menu),
    Question(Question),
    /// What is remembered between starts is different.
    Changed,
}

/// What an open file is remembered by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub machine: String,
    pub path: String,
}

#[derive(Debug)]
struct Held {
    tab: TabId,
    /// Where the pointer was first, in the middle.
    from: Option<Point>,
    is_moved: bool,
    target: Option<(Place, Rectangle)>,
}

#[derive(Default)]
pub struct Middle {
    pub panes: Panes,
    tabs: BTreeMap<TabId, Tab>,
    /// Counts the tabs, and what machines were asked.
    last: u64,
    asked: u64,
    held: Option<Held>,
    is_resized: bool,
    /// The text that has the keyboard.
    typing: Option<TabId>,
    /// Where the texts were drawn last.
    places: Vec<(Pane, TabId)>,
    out: Vec<Out>,
}

impl Middle {
    /// What was open last time. The files are read once they show.
    pub fn load(saved: Saved<File>) -> Middle {
        let mut middle = Middle::default();
        middle.panes = Panes::load(saved, &mut |file| middle_tab(&mut middle.last, &mut middle.tabs, file));
        middle
    }

    pub fn save(&self) -> Saved<File> {
        self.panes.save(&|id| self.tabs.get(&id).map(|tab| File { machine: tab.machine.clone(), path: tab.path.clone() }))
    }

    /// What there is to do for the rest of the window now.
    pub fn out(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.out)
    }

    pub fn tab(&self, id: TabId) -> &Tab {
        self.tabs.get(&id).expect("a tab is in the panes as long as it is open")
    }

    /// The tab that the keyboard is for.
    pub fn shown(&self) -> Option<(TabId, &Tab)> {
        self.panes.shown().map(|id| (id, self.tab(id)))
    }

    /// Whether a text takes the keys.
    pub fn is_typing(&self) -> bool {
        self.typing.is_some()
    }

    /// The files with changes that aren't saved.
    pub fn unsaved(&self) -> impl Iterator<Item = &Tab> {
        self.tabs.values().filter(|tab| tab.is_modified())
    }

    /// Asks for the keyboard.
    fn focus(&mut self) {
        self.out.push(Out::Focus);
    }

    /// Shows a file, in the tab that it has already or in a new one.
    pub fn open(&mut self, machine: &str, path: &str) {
        let known = self.tabs.iter().find(|(_, tab)| tab.machine == machine && tab.path == path).map(|(id, _)| *id);
        match known {
            Some(id) => self.panes.show(id),
            None => {
                let file = File { machine: machine.into(), path: path.into() };
                let id = middle_tab(&mut self.last, &mut self.tabs, file);
                self.panes.add(id);
            }
        }
        self.out.push(Out::Changed);
        self.focus();
    }

    /// The tabs of a file, or of all files in a folder.
    fn within<'a>(&'a self, machine: &'a str, path: &'a str) -> impl Iterator<Item = (TabId, &'a Tab)> {
        let is_it = move |tab: &Tab| tab.machine == machine && (tab.path == path || paths::is_within(&tab.path, path));
        self.tabs.iter().filter(move |(_, tab)| is_it(tab)).map(|(id, tab)| (*id, tab))
    }

    /// How many files there have changes that aren't saved.
    pub fn unsaved_within(&self, machine: &str, path: &str) -> usize {
        self.within(machine, path).filter(|(_, tab)| tab.is_modified()).count()
    }

    /// A file or folder of a machine was renamed. What is open of it stays open.
    pub fn renamed(&mut self, machine: &str, from: &str, to: &str) {
        // A file that isn't there any more can have had the new name. With changes it stays.
        let gone: Vec<TabId> = self.within(machine, to).filter(|(_, tab)| !tab.is_modified()).map(|(id, _)| id).collect();
        self.drop_tabs(&gone);
        let moved: Vec<TabId> = self.within(machine, from).map(|(id, _)| id).collect();
        for id in &moved {
            let tab = self.tabs.get_mut(id).expect("it is open");
            let path = paths::moved(&tab.path, from, to).expect("it is in there");
            tab.moved(path);
        }
        if !moved.is_empty() {
            self.out.push(Out::Changed);
        }
    }

    /// A file or folder of a machine is gone. Whoever deleted it was told about the changes in it.
    pub fn deleted(&mut self, machine: &str, path: &str) {
        let gone: Vec<TabId> = self.within(machine, path).map(|(id, _)| id).collect();
        self.drop_tabs(&gone);
    }

    /// Machines that were away are there again.
    pub fn are_back(&mut self, machines: &BTreeSet<String>) {
        for tab in self.tabs.values_mut().filter(|tab| machines.contains(&tab.machine)) {
            tab.is_back();
        }
    }

    /// Asks the machines that are there for what the tabs need.
    pub fn ask(&mut self, there: &BTreeSet<String>) {
        let visible: Vec<TabId> = self.panes.visible().into_iter().map(|(_, id)| id).collect();
        for (id, tab) in self.tabs.iter_mut().filter(|(_, tab)| there.contains(&tab.machine)) {
            self.out.extend(tab.wanted(visible.contains(id), &mut self.asked).map(Out::Ask));
        }
    }

    pub fn hear(&mut self, answer: Answer) {
        match answer {
            Answer::Read { id, answer } => {
                // It may have been closed meanwhile.
                if let Some(tab) = self.tabs.values_mut().find(|tab| tab.is_reading(id)) {
                    self.out.extend(tab.received(id, answer, &mut self.asked).map(Out::Ask));
                }
            }
            Answer::Patched { id, answer } => {
                let Some((id, tab)) = self.tabs.iter_mut().find(|(_, tab)| tab.is_saving(id)) else { return };
                let closes = tab.saved(&answer);
                let id = *id;
                if closes {
                    self.drop_tabs(&[id]);
                } else if answer.is_err() {
                    // The person has to see why.
                    self.panes.show(id);
                }
            }
            Answer::Listed { .. } | Answer::Changed { .. } => unreachable!("the middle doesn't ask for that: {answer:?}"),
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            // Every press in the window says that, and the window knows better where the keyboard
            // goes: see `settle`.
            Message::Editor(_, EditorMessage::CanvasFocusLost) => {}
            Message::Editor(id, EditorMessage::WriteRequested) => self.save_tab(id, false),
            Message::Editor(id, message) => {
                if is_click(&message) {
                    self.panes.show(id);
                    self.focus();
                }
                // It can still come from a text that was closed.
                let Some(document) = self.tabs.get_mut(&id).and_then(Tab::document_mut) else { return Task::none() };
                return document.update(&message).map(move |message| Message::Editor(id, message));
            }
            Message::Hold(id) => {
                self.show(id);
                self.held = Some(Held { tab: id, from: None, is_moved: false, target: None });
            }
            Message::Moved(at, size) => self.drag(at, size),
            Message::Left => {
                if let Some(held) = &mut self.held {
                    held.target = None;
                }
            }
            Message::LetGo => {
                if let Some(Held { tab, target: Some((place, _)), .. }) = self.held.take() {
                    self.panes.move_to(tab, place);
                    self.out.push(Out::Changed);
                }
                if std::mem::take(&mut self.is_resized) {
                    self.out.push(Out::Changed);
                }
            }
            Message::Into(pane) => {
                self.panes.activate(pane);
                self.focus();
            }
            Message::Menu(id, at) => {
                self.show(id);
                let menu = self.menu(id, at);
                self.out.push(Out::Menu(menu));
            }
            Message::All(pane, at) => {
                let items = self.panes.group(pane).tabs.iter().map(|id| Item::new(self.tab(*id).name(), Action::Show(*id)));
                let menu = Menu::new(at, items.collect());
                self.out.push(Out::Menu(menu));
            }
            Message::Close(id) => self.close(vec![id]),
            Message::Bar(id, moved) => {
                let Some(tab) = self.tabs.get_mut(&id) else { return Task::none() };
                match moved {
                    Moved::Released => tab.let_go(),
                    Moved::To(at) => {
                        let Some(moves) = tab.drag(at) else { return Task::none() };
                        return Task::perform(pause(PAUSE), move |()| Message::BarRested(id, moves));
                    }
                }
            }
            Message::BarRested(id, moves) => {
                if let Some(tab) = self.tabs.get_mut(&id) {
                    tab.paused(moves);
                }
            }
            Message::Act(id, act) => {
                if let Some(tab) = self.tabs.get_mut(&id) {
                    self.out.extend(tab.act(act, &mut self.asked).map(Out::Ask));
                }
                self.show(id);
            }
            Message::Resized(ResizeEvent { split, ratio }) => {
                self.panes.resize(split, ratio);
                self.is_resized = true;
            }
        }
        Task::none()
    }

    /// Does what was chosen in a menu or a question, if that is the middle's.
    pub fn act(&mut self, action: Action) {
        match action {
            Action::Show(id) => self.show(id),
            Action::Close(ids) => self.close(ids),
            Action::Drop(ids) => self.drop_tabs(&ids),
            Action::SaveAndClose(ids) => {
                for id in ids {
                    let Some(tab) = self.tabs.get_mut(&id) else { continue };
                    tab.closes = true;
                    self.save_tab(id, false);
                }
            }
            Action::Split(id, side) => self.split(id, side),
            Action::Nothing | Action::Copy(_) | Action::Open(_) | Action::Name(_) | Action::Delete(_) | Action::Change { .. } => {}
        }
    }

    fn show(&mut self, id: TabId) {
        if self.panes.shown() != Some(id) {
            self.panes.show(id);
            self.out.push(Out::Changed);
        }
        self.focus();
    }

    /// Shows the next tab of this part, or the one before.
    pub fn turn(&mut self, back: bool) {
        self.panes.turn(back);
        self.out.push(Out::Changed);
        self.focus();
    }

    pub fn split(&mut self, id: TabId, side: Direction) {
        if self.panes.can_split(id) {
            let pane = self.panes.pane_of(id).expect("it is open");
            self.panes.move_to(id, Place::Beside(pane, side));
            self.out.push(Out::Changed);
        }
        self.focus();
    }

    pub fn save_tab(&mut self, id: TabId, force: bool) {
        let Some(tab) = self.tabs.get_mut(&id) else { return };
        match tab.save(force, &mut self.asked) {
            Some(command) => self.out.push(Out::Ask(command)),
            None if tab.closes && !tab.is_waiting_to_save() => {
                // Something else changed the file. The line above the text says so.
                tab.closes = false;
                if tab.is_modified() { self.show(id) } else { self.drop_tabs(&[id]) }
            }
            None => {}
        }
    }

    /// Closes tabs, but asks first about those with changes.
    pub fn close(&mut self, ids: Vec<TabId>) {
        let (modified, rest): (Vec<TabId>, Vec<TabId>) = ids.into_iter().partition(|id| self.tabs.get(id).is_some_and(Tab::is_modified));
        self.drop_tabs(&rest);
        if modified.is_empty() {
            return;
        }
        let names: Vec<&str> = modified.iter().map(|id| self.tab(*id).name()).collect();
        let (asks, says) = match names[..] {
            [name] => (format!("Save the changes to {name}?"), "They are lost if you don't.".to_owned()),
            _ => (format!("Save the changes to {} files?", names.len()), format!("{}\n\nThey are lost if you don't.", names.join("\n"))),
        };
        if let [id] = modified[..] {
            self.panes.show(id);
        }
        let answers = vec![
            ("Cancel".to_owned(), Kind::Plain, Action::Nothing),
            ("Don't save".to_owned(), Kind::Plain, Action::Drop(modified.clone())),
            ("Save".to_owned(), Kind::Main, Action::SaveAndClose(modified)),
        ];
        self.out.push(Out::Question(Question { asks, says, answers, chosen: 2 }));
    }

    fn drop_tabs(&mut self, ids: &[TabId]) {
        if ids.is_empty() {
            return;
        }
        for id in ids {
            self.panes.close(*id);
            if let Some(mut tab) = self.tabs.remove(id)
                && let Some(document) = tab.document_mut()
            {
                document.editor.lose_focus();
            }
            self.typing = self.typing.filter(|typing| typing != id);
        }
        self.out.push(Out::Changed);
    }

    fn menu(&self, id: TabId, at: Point) -> Menu {
        let pane = self.panes.pane_of(id).expect("it is open");
        let all = self.panes.group(pane).tabs.clone();
        let others: Vec<TabId> = all.iter().copied().filter(|it| *it != id).collect();
        let is_only = others.is_empty();
        let tab = self.tab(id);
        let items = vec![
            Item::new("Close", Action::Close(vec![id])),
            Item::new("Close Others", Action::Close(others)).off_if(is_only),
            Item::new("Close All", Action::Close(all)),
            Item::new("Split Right", Action::Split(id, Direction::Right)).off_if(is_only).starting(),
            Item::new("Split Down", Action::Split(id, Direction::Down)).off_if(is_only),
            Item::new("Copy Path", Action::Copy(tab.path.clone())).starting(),
            Item::new("Copy File Name", Action::Copy(paths::name(&tab.path).to_owned())),
        ];
        Menu::new(at, items)
    }

    /// How wide the tabs of a part are in a strip of this width.
    pub fn widths(&self, pane: Pane, room: f32) -> Vec<f32> {
        let group = self.panes.group(pane);
        let wanted = |id: &TabId| BEFORE + look::width(self.tab(*id).name(), look::BODY) + BETWEEN + CROSS + AFTER;
        group.widths(&group.tabs.iter().map(wanted).collect::<Vec<_>>(), room)
    }

    /// Whether a tab was pressed and not let go.
    pub fn is_held(&self) -> bool {
        self.held.is_some()
    }

    /// Whether it goes with the pointer, and what to mark of the middle then.
    pub fn dragged(&self) -> Option<Option<Rectangle>> {
        self.held.as_ref().filter(|held| held.is_moved).map(|held| held.target.map(|(_, mark)| mark))
    }

    /// The tab stays where it was.
    pub fn give_up(&mut self) {
        self.held = None;
    }

    fn drag(&mut self, at: Point, size: Size) {
        let Some(held) = &self.held else { return };
        let (tab, from) = (held.tab, held.from.unwrap_or(at));
        let is_moved = held.is_moved || from.distance(at) > STILL;
        let target = self.panes.target(at, size, |pane, room| self.widths(pane, room)).filter(|(place, _)| match place {
            // A part with one tab is already there.
            Place::Beside(pane, _) => self.panes.pane_of(tab) != Some(*pane) || self.panes.can_split(tab),
            Place::Among(..) => true,
        });
        self.held = Some(Held { tab, from: Some(from), is_moved, target: target.filter(|_| is_moved) });
    }

    /// Gives the keyboard to the text that shows in the active part, if the window has it there,
    /// and keeps every text where it was scrolled to. Comes after every change.
    pub fn settle(&mut self, has_keyboard: bool) -> Task<Message> {
        let places = self.panes.visible();
        for (pane, id) in &places {
            if !self.places.contains(&(*pane, *id))
                && let Some(document) = self.tab(*id).document()
            {
                document.editor.restore_scroll();
            }
        }
        self.places = places;
        let typing = self.panes.shown().filter(|id| has_keyboard && self.tab(*id).document().is_some());
        if typing == self.typing {
            return Task::none();
        }
        if let Some(document) = self.typing.and_then(|id| self.tabs.get_mut(&id)).and_then(Tab::document_mut) {
            document.editor.lose_focus();
        }
        self.typing = typing;
        let Some(id) = typing else { return Task::none() };
        let document = self.tabs.get_mut(&id).and_then(Tab::document_mut).expect("it was there just now");
        document.editor.request_focus();
        document.update(&EditorMessage::CanvasFocusGained).map(move |message| Message::Editor(id, message))
    }
}

/// Makes a tab, without a place yet.
fn middle_tab(last: &mut u64, tabs: &mut BTreeMap<TabId, Tab>, file: File) -> TabId {
    *last += 1;
    let id = TabId(*last);
    tabs.insert(id, Tab::new(file.machine, file.path));
    id
}

async fn pause(time: Duration) {
    let (sender, receiver) = oneshot::channel::<()>();
    std::thread::spawn(move || {
        std::thread::sleep(time);
        drop(sender);
    });
    // It ends when the other end is gone.
    let _ = receiver.await;
}

#[cfg(test)]
pub mod tests {
    use iced::widget::pane_grid::Split;

    use super::*;
    use crate::document::{NotSaved, Saved as Written};
    use crate::tabs::tests::{change, read};

    fn there() -> BTreeSet<String> {
        BTreeSet::from(["d".to_owned()])
    }

    /// What the machine is asked for, answered as if every file had its path as its text.
    pub fn answer(middle: &mut Middle) -> Vec<String> {
        middle.ask(&there());
        let mut asked = Vec::new();
        for out in middle.out() {
            let Out::Ask(Command::Read { id, path, .. }) = out else { continue };
            middle.hear(Answer::Read { id, answer: Ok(read(&path, "v0")) });
            asked.push(path);
        }
        asked
    }

    fn with(names: &[&str]) -> Middle {
        let mut middle = Middle::default();
        for name in names {
            middle.open("d", &format!("/{name}"));
            answer(&mut middle);
        }
        middle
    }

    fn id(middle: &Middle, name: &str) -> TabId {
        *middle.tabs.iter().find(|(_, tab)| tab.name() == name).expect("it is open").0
    }

    fn type_in(middle: &mut Middle, name: &str) {
        let id = id(middle, name);
        change(middle.tabs.get_mut(&id).expect("it is open"), "new ");
    }

    /// The names of the tabs, a part after the other, with `<>` around those that show.
    fn names(middle: &Middle) -> String {
        let one = |pane: Pane| {
            let group = middle.panes.group(pane);
            let name = |id: &TabId| if group.shown() == Some(*id) { format!("<{}>", middle.tab(*id).name()) } else { middle.tab(*id).name().to_owned() };
            group.tabs.iter().map(name).collect::<Vec<_>>().join(" ")
        };
        middle.panes.in_order().into_iter().map(one).collect::<Vec<_>>().join(" | ")
    }

    fn question(middle: &mut Middle) -> Option<Question> {
        middle.out().into_iter().find_map(|out| if let Out::Question(question) = out { Some(question) } else { None })
    }

    fn saves(middle: &mut Middle) -> Vec<u64> {
        middle.out().into_iter().filter_map(|out| if let Out::Ask(Command::Patch { id, .. }) = out { Some(id) } else { None }).collect()
    }

    #[test]
    fn a_file_is_open_once() {
        let mut middle = with(&["a", "b"]);
        middle.open("d", "/a");
        assert!(middle.out().iter().any(|out| matches!(out, Out::Focus)));
        assert_eq!((names(&middle).as_str(), answer(&mut middle).len()), ("<a> b", 0));
        middle.open("s", "/a");
        assert_eq!(names(&middle), "a b <a>", "that is another machine's");
        assert_eq!(answer(&mut middle).len(), 0, "which isn't there");
    }

    #[test]
    fn the_next_start_reads_what_shows() {
        let mut middle = with(&["a", "b", "c"]);
        middle.split(id(&middle, "c"), Direction::Right);
        let json = serde_json::to_string(&middle.save()).expect("JSON");
        let mut middle = Middle::load(serde_json::from_str(&json).expect("it is the same"));
        assert_eq!(names(&middle), "a <b> | <c>");
        assert_eq!(answer(&mut middle), ["/b", "/c"]);
        middle.turn(false);
        assert_eq!(answer(&mut middle), ["/a"]);
    }

    #[test]
    fn a_tab_is_taken_to_another_place() {
        let mut middle = with(&["a", "b", "c"]);
        let size = Size::new(900.0, 600.0);
        let (a, c) = (id(&middle, "a"), id(&middle, "c"));
        let go = |middle: &mut Middle, tab, to: &[(f32, f32)]| {
            let _ = middle.update(Message::Hold(tab));
            for (x, y) in to {
                let _ = middle.update(Message::Moved(Point::new(*x, *y), size));
            }
            let mark = middle.dragged();
            let _ = middle.update(Message::LetGo);
            mark
        };
        // A click moves the pointer a little, too.
        assert_eq!(go(&mut middle, a, &[(20.0, 10.0), (23.0, 12.0)]), None);
        assert_eq!(names(&middle), "<a> b c");
        assert!(go(&mut middle, a, &[(20.0, 10.0), (800.0, 10.0)]).flatten().is_some_and(|mark| mark.width < 3.0));
        assert_eq!(names(&middle), "b c <a>");
        go(&mut middle, c, &[(20.0, 10.0), (890.0, 300.0)]);
        assert_eq!(names(&middle), "b <a> | <c>");
        // Beside itself there is nothing to mark.
        assert_eq!(go(&mut middle, c, &[(600.0, 10.0), (890.0, 300.0)]), Some(None));
        assert_eq!(names(&middle), "b <a> | <c>");
        // Out of the middle, and Escape.
        for away in [true, false] {
            let _ = middle.update(Message::Hold(c));
            let _ = middle.update(Message::Moved(Point::new(600.0, 10.0), size));
            let _ = middle.update(Message::Moved(Point::new(50.0, 10.0), size));
            if away { let _ = middle.update(Message::Left); } else { middle.give_up() }
            let _ = middle.update(Message::LetGo);
            assert_eq!(names(&middle), "b <a> | <c>");
        }
    }

    #[test]
    fn changes_are_not_lost_by_closing() {
        let mut middle = with(&["a", "b", "c", "d"]);
        let all = ["a", "b", "c", "d"].map(|name| id(&middle, name));
        middle.close(vec![all[3]]);
        assert!(question(&mut middle).is_none());
        type_in(&mut middle, "a");
        type_in(&mut middle, "b");
        assert_eq!(middle.unsaved().count(), 2);
        middle.close(all[..3].to_vec());
        assert_eq!(names(&middle), "a <b>", "the others close at once");
        let asked = question(&mut middle).expect("a question");
        assert_eq!((asked.asks.as_str(), asked.says.contains("a\nb")), ("Save the changes to 2 files?", true));
        middle.act(asked.answers[0].2.clone());
        assert_eq!(names(&middle), "a <b>");
        // Both are saved. One can't be, so it stays, and shows why.
        middle.act(asked.answers[2].2.clone());
        let [first, second] = saves(&mut middle)[..] else { panic!("two") };
        middle.hear(Answer::Patched { id: first, answer: Err(NotSaved::Failed("no space".into())) });
        middle.hear(Answer::Patched { id: second, answer: Ok(Written { size: 6, version: "v1".into() }) });
        assert_eq!(names(&middle), "<a>");
        assert!(middle.tab(all[0]).notice(true).is_some_and(|notice| notice.says.contains("no space")));
        middle.close(vec![all[0]]);
        let asked = question(&mut middle).expect("a question");
        assert_eq!(asked.asks, "Save the changes to a?");
        middle.act(asked.answers[1].2.clone());
        assert!(middle.panes.is_empty() && middle.tabs.is_empty());
    }

    #[test]
    fn what_another_changed_is_not_closed_by_saving() {
        let mut middle = with(&["a"]);
        let a = id(&middle, "a");
        type_in(&mut middle, "a");
        middle.save_tab(a, false);
        let [save] = saves(&mut middle)[..] else { panic!("one") };
        middle.hear(Answer::Patched { id: save, answer: Err(NotSaved::Stale) });
        middle.act(Action::SaveAndClose(vec![a]));
        assert!(saves(&mut middle).is_empty() && !middle.tab(a).closes);
        assert_eq!(names(&middle), "<a>");
        // Dropped from the line above the text, it is read again.
        let _ = middle.update(Message::Act(a, Act::DropChanges));
        assert_eq!(answer(&mut middle), ["/a"]);
        middle.close(vec![a]);
        assert!(question(&mut middle).is_none() && middle.panes.is_empty());
    }

    #[test]
    fn open_files_go_where_their_folder_goes() {
        let mut middle = with(&["srv/a.rs", "srv2/b", "srv/in/c"]);
        type_in(&mut middle, "c");
        middle.out();
        assert_eq!((middle.unsaved_within("d", "/srv"), middle.unsaved_within("d", "/srv2"), middle.unsaved_within("s", "/srv")), (1, 0, 0));
        middle.renamed("d", "/srv", "/data");
        let path = |middle: &Middle, name: &str| middle.tab(id(middle, name)).path.clone();
        assert_eq!((path(&middle, "a.rs"), path(&middle, "b"), path(&middle, "c")), ("/data/a.rs".into(), "/srv2/b".into(), "/data/in/c".into()));
        assert!(matches!(middle.out()[..], [Out::Changed]));
        middle.renamed("d", "/data/a.rs", "/data/a.py");
        assert_eq!(middle.tab(id(&middle, "a.py")).document().expect("it is open").editor.syntax(), "py");
        let c = id(&middle, "c");
        middle.save_tab(c, false);
        assert!(middle.out().iter().any(|out| matches!(out, Out::Ask(Command::Patch { path, .. }) if path == "/data/in/c")));
        middle.deleted("d", "/data");
        assert_eq!(names(&middle), "<b>");
    }

    #[test]
    fn the_keyboard_is_for_one_text() {
        let mut middle = with(&["a", "b"]);
        let (a, b) = (id(&middle, "a"), id(&middle, "b"));
        let has = |middle: &Middle, id: TabId| middle.tab(id).document().expect("it is open").editor.is_focused();
        let _ = middle.settle(true);
        assert!(middle.is_typing() && has(&middle, b) && !has(&middle, a));
        // Every press beside it says that the text lost the keyboard. The window decides.
        let _ = middle.update(Message::Editor(b, EditorMessage::CanvasFocusLost));
        let _ = middle.settle(true);
        assert!(has(&middle, b));
        let _ = middle.update(Message::Hold(a));
        let _ = middle.settle(true);
        assert!(has(&middle, a) && !has(&middle, b));
        let _ = middle.settle(false);
        assert!(!middle.is_typing() && !has(&middle, a));
        // Not before there is a text.
        middle.open("d", "/c");
        let _ = middle.settle(true);
        assert!(!middle.is_typing());
        answer(&mut middle);
        let _ = middle.settle(true);
        assert!(middle.is_typing());
        let c = id(&middle, "c");
        middle.close(vec![c]);
        assert!(!middle.is_typing());
    }

    #[test]
    fn what_a_menu_offers() {
        let mut middle = with(&["a", "b"]);
        let (a, b) = (id(&middle, "a"), id(&middle, "b"));
        let menu = |middle: &mut Middle, message| {
            let _ = middle.update(message);
            middle.out().into_iter().find_map(|out| if let Out::Menu(menu) = out { Some(menu) } else { None }).expect("a menu")
        };
        let pane = middle.panes.active();
        let offered = menu(&mut middle, Message::Menu(a, Point::ORIGIN));
        assert_eq!((names(&middle).as_str(), &offered.items[1].action), ("<a> b", &Action::Close(vec![b])));
        assert!(offered.items.iter().all(|item| !item.is_off));
        assert_eq!(menu(&mut middle, Message::All(pane, Point::ORIGIN)).items[1], Item::new("b", Action::Show(b)));
        middle.act(Action::Close(vec![b]));
        let off = |item: &Item| item.is_off.then(|| item.label.clone());
        let offered: Vec<String> = menu(&mut middle, Message::Menu(a, Point::ORIGIN)).items.iter().filter_map(off).collect();
        assert_eq!(offered, ["Close Others", "Split Right", "Split Down"]);
    }

    #[test]
    fn a_dragged_split_is_remembered_once() {
        let mut middle = with(&["a", "b"]);
        middle.split(id(&middle, "b"), Direction::Down);
        let split: Split = *middle.panes.grid().layout().splits().next().expect("there is one");
        middle.out();
        for ratio in [0.6, 0.7] {
            let _ = middle.update(Message::Resized(ResizeEvent { split, ratio }));
        }
        assert!(middle.out().is_empty());
        let _ = middle.update(Message::LetGo);
        let _ = middle.update(Message::LetGo);
        assert_eq!(middle.out().len(), 1);
        assert!(matches!(middle.save(), Saved::Split { is_above: true, ratio: 0.7, .. }));
    }
}

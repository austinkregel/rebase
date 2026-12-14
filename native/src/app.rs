//! What the window knows, and what each message changes. `view.rs` only draws it.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use iced::widget::operation::{self, AbsoluteOffset, RelativeOffset};
use iced::{Subscription, Task, clipboard, event};
use sunday_kit::account::Access;
use sunday_kit::console;

use crate::connection::{self, Answer, Command, Event, Handle, State};
use crate::files::{Kind, Place, Towards, Tree};
use crate::front::{Action, Front};
use crate::input::{self, Key, Shortcut};
use crate::layout::{Layout, Side};
use crate::machines::Machines;
use crate::middle::{self, Middle, Out};
use crate::panes::Pane;
use crate::paths;
use crate::tabs::Act;

pub const SEARCH: &str = "search";
pub const PATH: &str = "path";
pub const TREE: &str = "tree";
pub const MACHINES: &str = "machines";
/// The height of a line in the tree.
pub const ROW: f32 = 22.0;
/// Home's console (Sunday's docs/decisions.md, D8).
const HOME: u8 = 1;

/// What the keyboard can be on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Home,
    Fold(Side),
    Search,
    Machines,
    Up,
    Refresh,
    Path,
    Tree,
    /// The button beside the words that nobody is signed in. It leads Home, too.
    SignIn,
    /// What shows in the active part of the middle. A text has all keys but the shortcuts.
    Text,
    /// The button in the line above a text.
    Act,
}

/// Where F6 goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Region {
    Machines,
    Files,
    Part(Pane),
}

#[derive(Debug, Clone)]
pub enum Message {
    Connection(Event),
    Key(Key),
    Shortcut(Shortcut),
    Middle(middle::Message),
    /// In a menu, or as the answer to a question.
    Choose(Action),
    /// A button.
    Press(Control),
    Machine(String),
    /// A line of the tree.
    Entry(String),
    Searched(String),
    /// Enter in the search field.
    Found,
    Typed(String),
    /// Enter in the field with the path.
    Go,
    /// The edge of a column was taken hold of, moved, and let go.
    Grab(Side),
    /// The pointer is over one, or no longer.
    Over(Side, bool),
    Drag { pointer: f32, window: f32 },
    LetGo,
    Scrolled(f32),
    Clicked,
    /// The pointer's button was let go, wherever that was.
    Released,
    /// After a click, whether it was in this field.
    InField(Control, bool),
    HomeShown(Result<(), String>),
}

pub struct App {
    pub access: Access,
    handle: Option<Handle>,
    pub state: State,
    pub machines: Machines,
    /// The machines that answer now.
    there: BTreeSet<String>,
    /// For each machine that was looked at.
    trees: BTreeMap<String, Tree>,
    pub layout: Layout,
    pub middle: Middle,
    /// What has to be answered first.
    pub front: Option<Front>,
    pub dragging: Option<Side>,
    pub over: Option<Side>,
    pub search: String,
    /// The path in its field, while it is being changed.
    pub typed: Option<String>,
    focus: Option<Control>,
    /// The keyboard was used last, so it has to show where it is.
    by_key: bool,
    /// The machine that the keyboard is on.
    at: Option<String>,
    /// How far down the tree is, and how much of it shows.
    pub top: f32,
    pub height: Cell<f32>,
    /// Something that went wrong, for the line at the bottom.
    pub problem: Option<String>,
}

impl App {
    pub fn new(access: Access) -> App {
        let (mut layout, problem) = Layout::load(&access.state_directory);
        let middle = Middle::load(std::mem::take(&mut layout.tabs));
        let mut app = App {
            access,
            handle: None,
            state: State::Connecting,
            machines: Machines::default(),
            there: BTreeSet::new(),
            trees: BTreeMap::new(),
            layout,
            middle,
            front: None,
            dragging: None,
            over: None,
            search: String::new(),
            typed: None,
            focus: None,
            by_key: false,
            at: None,
            top: 0.0,
            height: Cell::new(0.0),
            problem,
        };
        for (machine, place) in &app.layout.places {
            app.trees.insert(machine.clone(), Tree::new(place.clone()));
        }
        app
    }

    pub fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            Subscription::run_with(self.access.clone(), connection::start).map(Message::Connection),
            event::listen_with(input::read),
        ])
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        let mut keyboard = self.keyboard();
        let mut row = self.tree().and_then(Tree::selected_row);
        let mut task = Task::none();
        if matches!(message, Message::Press(_) | Message::Machine(_) | Message::Entry(_)) {
            // It has been there to read long enough.
            self.problem = None;
        }
        match message {
            Message::Connection(event) => self.hear(event),
            Message::Key(key) => {
                self.by_key = true;
                task = self.key(key);
            }
            Message::Shortcut(shortcut) => {
                self.by_key = true;
                task = self.shortcut(shortcut);
            }
            Message::Middle(message) => task = self.middle.update(message).map(Message::Middle),
            Message::Choose(action) => task = self.act(action),
            Message::Press(control) => {
                self.focus = Some(control);
                task = self.press(control);
            }
            Message::Machine(id) => {
                self.focus = Some(Control::Machines);
                self.choose(&id);
            }
            Message::Entry(path) => {
                self.focus = Some(Control::Tree);
                self.open(&path);
                // It is where the pointer is, so there is nothing to scroll to.
                row = self.tree().and_then(Tree::selected_row);
            }
            Message::Searched(letters) => self.search = letters,
            Message::Found => {
                if let Some(id) = self.machines.found(&self.search).first().map(|machine| machine.id().to_owned()) {
                    self.choose(&id);
                }
            }
            Message::Typed(path) => {
                self.focus = Some(Control::Path);
                self.typed = Some(path);
            }
            Message::Go => self.go(),
            Message::Grab(side) => self.dragging = Some(side),
            Message::Over(side, true) => self.over = Some(side),
            // It can be over the next one already.
            Message::Over(side, false) => self.over = self.over.filter(|it| *it != side),
            Message::Drag { pointer, window } => {
                if let Some(side) = self.dragging {
                    self.layout.drag(side, pointer, window);
                }
            }
            Message::LetGo => {
                if self.dragging.take().is_some() {
                    self.save();
                }
            }
            Message::Scrolled(top) => self.top = top,
            Message::Clicked => {
                self.by_key = false;
                let ask = |field, control| operation::is_focused(field).map(move |yes| Message::InField(control, yes));
                task = Task::batch([ask(SEARCH, Control::Search), ask(PATH, Control::Path)]);
            }
            Message::Released => task = self.middle.update(middle::Message::LetGo).map(Message::Middle),
            Message::InField(control, true) => {
                self.focus = Some(control);
                // The field itself already knows.
                keyboard = self.keyboard();
            }
            Message::InField(control, false) => self.focus = self.focus.filter(|focus| *focus != control),
            Message::HomeShown(result) => self.problem = result.err().map(|why| format!("Sunday can't show Home: {why}")),
        }
        let settled = self.settle();
        self.leave();
        let now = self.tree().and_then(Tree::selected_row);
        let scroll = if now != row { self.scroll_to(now) } else { Task::none() };
        let fields = match self.keyboard() {
            now if now == keyboard => Task::none(),
            Some(Control::Search) => operation::focus(SEARCH),
            Some(Control::Path) => operation::focus(PATH),
            // Focusing what isn't a widget takes the keyboard away from the fields.
            _ => operation::focus("nothing"),
        };
        Task::batch([task, settled, scroll, fields])
    }

    /// What has the keyboard. Nothing in the window does while something is in front of it.
    fn keyboard(&self) -> Option<Control> {
        self.focus.filter(|_| self.front.is_none())
    }

    /// Does what the middle needs from the rest of the window, and tells it who has the keyboard.
    fn settle(&mut self) -> Task<Message> {
        self.middle.ask(&self.there);
        let mut is_changed = false;
        for out in self.middle.out() {
            match out {
                Out::Ask(command) => self.handle.as_ref().expect("a file is only open once there was a connection").send(command),
                Out::Focus => self.focus = Some(Control::Text),
                Out::Menu(menu) => self.front = Some(Front::Menu(menu)),
                Out::Question(question) => self.front = Some(Front::Question(question)),
                Out::Changed => is_changed = true,
            }
        }
        if is_changed {
            self.save();
        }
        if self.focus == Some(Control::Act) && self.offer().is_none() {
            self.focus = Some(Control::Text);
        }
        if self.focus == Some(Control::Text) && self.middle.shown().is_none() {
            self.focus = self.tree().is_some().then_some(Control::Tree);
        }
        let has_keyboard = self.keyboard() == Some(Control::Text);
        self.middle.settle(has_keyboard).map(Message::Middle)
    }

    /// What the line above the active text offers to do.
    fn offer(&self) -> Option<Act> {
        let (_, tab) = self.middle.shown()?;
        tab.notice(self.answers(&tab.machine))?.act
    }

    /// Outside its field, a path that was begun is given up. The field shows where the tree is.
    fn leave(&mut self) {
        if self.focus != Some(Control::Path) {
            if self.is_no_path() {
                self.problem = None;
            }
            self.typed = None;
        }
    }

    /// Whether what was typed isn't a path.
    pub fn is_no_path(&self) -> bool {
        self.problem.is_some() && self.typed.as_deref().is_some_and(|typed| paths::tidy(typed).is_none())
    }

    fn hear(&mut self, event: Event) {
        match event {
            Event::Ready(handle) => self.handle = Some(handle),
            Event::State(state) => {
                if state != State::Connected {
                    self.there.clear();
                }
                self.state = state;
            }
            Event::Machines(machines) => {
                self.machines.set(machines);
                let there: BTreeSet<String> = self.machines.found("").iter().filter(|it| it.connected).map(|it| it.id().to_owned()).collect();
                let back: BTreeSet<String> = there.difference(&self.there).cloned().collect();
                for (_, tree) in self.trees.iter_mut().filter(|(machine, _)| back.contains(*machine)) {
                    // Whatever happened to the files while it was away isn't known.
                    tree.read_again();
                }
                self.middle.are_back(&back);
                self.there = there;
            }
            Event::Report(machine, report) => self.machines.report(machine, report),
            Event::Alerts(machine, alerts) => self.machines.alert(machine, alerts),
            // What is known stays on the screen, and it is read again when the machine is back.
            Event::Answer(Answer::Listed { machine, answer: Err(_), .. }) if !self.there.contains(&machine) => {}
            Event::Answer(Answer::Listed { machine, path, answer }) => {
                if let Some(tree) = self.trees.get_mut(&machine) {
                    tree.received(&path, answer);
                }
            }
            Event::Answer(answer) => self.middle.hear(answer),
        }
        self.ask();
    }

    /// Asks for what the tree has to show and isn't there.
    fn ask(&mut self) {
        let (Some(handle), Some(machine)) = (&self.handle, &self.layout.machine) else { return };
        if !self.there.contains(machine) {
            return;
        }
        for path in self.trees.get_mut(machine).map(Tree::wanted).unwrap_or_default() {
            handle.send(Command::List { machine: machine.clone(), path });
        }
    }

    /// The machine whose files are shown.
    pub fn machine(&self) -> Option<&str> {
        self.layout.machine.as_deref()
    }

    pub fn tree(&self) -> Option<&Tree> {
        self.trees.get(self.machine()?)
    }

    /// Whether its files can be read now.
    pub fn is_there(&self) -> bool {
        self.machine().is_some_and(|machine| self.answers(machine))
    }

    pub fn answers(&self, machine: &str) -> bool {
        self.there.contains(machine)
    }

    /// Where the keyboard is, if that has to be shown.
    pub fn is_focused(&self, control: Control) -> bool {
        self.by_key && self.keyboard() == Some(control)
    }

    /// Whether the keyboard was used last.
    pub fn is_by_key(&self) -> bool {
        self.by_key
    }

    /// The machine that the keyboard is on, or would be on.
    pub fn machine_at(&self) -> Option<&str> {
        let found = self.machines.found(&self.search);
        let is_shown = |id: &&str| found.iter().any(|machine| machine.id() == *id);
        self.at.as_deref().filter(is_shown).or(self.machine().filter(is_shown)).or(found.first().map(|machine| machine.id()))
    }

    fn choose(&mut self, id: &str) {
        let Some(machine) = self.machines.get(id) else { return };
        let start = paths::start(&machine.platform);
        self.trees.entry(id.to_owned()).or_insert_with(|| Tree::new(Place { root: start.to_owned(), ..Place::default() }));
        self.at = Some(id.to_owned());
        if self.machine() != Some(id) {
            self.layout.machine = Some(id.to_owned());
            self.typed = None;
            self.top = 0.0;
        }
        self.ask();
        self.save();
    }

    fn change_tree(&mut self, change: impl FnOnce(&mut Tree)) {
        let Some(tree) = self.layout.machine.as_ref().and_then(|machine| self.trees.get_mut(machine)) else { return };
        let before = tree.place.clone();
        change(tree);
        let is_other = tree.place != before;
        self.ask();
        if is_other {
            self.save();
        }
    }

    /// Opens a file of the tree, or opens or closes a folder.
    fn open(&mut self, path: &str) {
        self.change_tree(|tree| tree.press(path));
        let is_file = self.tree().and_then(Tree::selected).is_some_and(|(_, entry)| entry.kind == Kind::File);
        if let Some(machine) = self.layout.machine.as_ref().filter(|_| is_file) {
            self.middle.open(machine, path);
        }
    }

    fn save(&mut self) {
        self.layout.tabs = self.middle.save();
        self.layout.places = self.trees.iter().map(|(machine, tree)| (machine.clone(), tree.place.clone())).collect();
        if let Err(why) = self.layout.save(&self.access.state_directory) {
            log::error!("{why}");
            self.problem = Some(why);
        }
    }

    fn go(&mut self) {
        let Some(typed) = self.typed.take() else { return };
        match paths::tidy(&typed) {
            Some(path) => {
                self.problem = None;
                self.change_tree(|tree| tree.go(path));
            }
            None => {
                self.problem = Some("A path starts at the top, like /srv or C:\\Users".into());
                self.typed = Some(typed);
            }
        }
    }

    /// What can be reached with Tab, in that order.
    fn controls(&self) -> Vec<Control> {
        let mut controls = vec![Control::Fold(Side::Machines)];
        if self.layout.is_open(Side::Machines) {
            controls.push(Control::Search);
        }
        if self.machine_at().is_some() {
            controls.push(Control::Machines);
        }
        controls.push(Control::Fold(Side::Files));
        if let Some(tree) = self.tree().filter(|_| self.layout.is_open(Side::Files)) {
            if paths::parent(&tree.place.root).is_some() {
                controls.push(Control::Up);
            }
            controls.extend([Control::Refresh, Control::Path, Control::Tree]);
        }
        if self.state == State::SignedOut {
            controls.push(Control::SignIn);
        }
        // Tab can't lead into a text, because it doesn't lead out again. F6 does both.
        if self.focus == Some(Control::Text) {
            controls.push(Control::Text);
        }
        if self.offer().is_some() {
            controls.push(Control::Act);
        }
        controls.extend([Control::Fold(Side::Tools), Control::Home]);
        controls
    }

    fn key(&mut self, key: Key) -> Task<Message> {
        if let Some(front) = &mut self.front {
            match key {
                Key::Tab { back } => front.step(if back { Towards::Up } else { Towards::Down }),
                Key::Towards(towards) => front.step(towards),
                Key::Escape => self.front = None,
                Key::Enter => return front.chosen().map_or_else(Task::none, |action| self.act(action)),
            }
            return Task::none();
        }
        if key == Key::Escape && self.middle.is_held() {
            self.middle.give_up();
            return Task::none();
        }
        if self.focus == Some(Control::Text) && self.middle.is_typing() {
            // The text has had it.
            return Task::none();
        }
        match key {
            Key::Tab { back } => {
                let controls = self.controls();
                let count = controls.len();
                let at = self.focus.and_then(|focus| controls.iter().position(|it| *it == focus));
                let next = match (at, back) {
                    (Some(at), false) => (at + 1) % count,
                    (Some(at), true) => (at + count - 1) % count,
                    (None, _) => 0,
                };
                self.focus = Some(controls[next]);
                if self.focus == Some(Control::Tree) {
                    self.enter_tree();
                }
            }
            Key::Enter => match (self.focus, self.machine_at().map(str::to_owned)) {
                (Some(Control::Machines), Some(id)) => self.choose(&id),
                (Some(Control::Tree), _) => {
                    if let Some(path) = self.tree().and_then(Tree::selected).map(|(path, _)| path.to_owned()) {
                        self.open(&path);
                    }
                }
                (Some(control), _) => return self.press(control),
                (None, _) => {}
            },
            Key::Towards(towards) => match self.focus {
                Some(Control::Tree) => self.change_tree(|tree| tree.step(towards)),
                Some(Control::Machines) => return self.step_machines(towards),
                // From the field into what it found.
                Some(Control::Search) if towards == Towards::Down && self.machine_at().is_some() => self.focus = Some(Control::Machines),
                _ => {}
            },
            Key::Escape => match self.focus {
                Some(Control::Search) => self.search.clear(),
                Some(Control::Path) => self.typed = None,
                _ => {}
            },
        }
        Task::none()
    }

    fn shortcut(&mut self, shortcut: Shortcut) -> Task<Message> {
        if self.front.is_some() {
            return Task::none();
        }
        let shown = self.middle.shown().map(|(id, _)| id);
        match (shortcut, shown) {
            (Shortcut::Save, Some(id)) => self.middle.save_tab(id, false),
            (Shortcut::Close, Some(id)) => self.middle.close(vec![id]),
            (Shortcut::Turn { back }, Some(_)) => self.middle.turn(back),
            (Shortcut::Split(side), Some(id)) => self.middle.split(id, side),
            (Shortcut::Save | Shortcut::Close | Shortcut::Turn { .. } | Shortcut::Split(_), None) => {}
            (Shortcut::Fold(side), _) => self.fold(side),
            (Shortcut::Region { back }, _) => return self.next_region(back),
        }
        Task::none()
    }

    /// The column that a control is in.
    fn column(control: Control) -> Option<Side> {
        match control {
            Control::Search | Control::Machines => Some(Side::Machines),
            Control::Up | Control::Refresh | Control::Path | Control::Tree => Some(Side::Files),
            Control::Fold(side) => Some(side),
            Control::Home | Control::SignIn | Control::Text | Control::Act => None,
        }
    }

    fn fold(&mut self, side: Side) {
        self.layout.toggle(side);
        if self.focus.and_then(Self::column) == Some(side) && !self.layout.is_open(side) {
            self.focus = Some(Control::Fold(side));
        }
        self.save();
    }

    fn next_region(&mut self, back: bool) -> Task<Message> {
        let mut regions = Vec::new();
        if self.machine_at().is_some() {
            regions.push(Region::Machines);
        }
        if self.tree().is_some() && self.layout.is_open(Side::Files) {
            regions.push(Region::Files);
        }
        if !self.middle.panes.is_empty() {
            regions.extend(self.middle.panes.in_order().into_iter().map(Region::Part));
        }
        let now = match self.focus {
            Some(Control::Text | Control::Act) => Some(Region::Part(self.middle.panes.active())),
            Some(control) => Self::column(control).and_then(|side| match side {
                Side::Machines => Some(Region::Machines),
                Side::Files => Some(Region::Files),
                Side::Tools => None,
            }),
            None => None,
        };
        let count = regions.len();
        let next = match (regions.iter().position(|region| Some(*region) == now), back) {
            _ if count == 0 => return Task::none(),
            (Some(at), false) => (at + 1) % count,
            (Some(at), true) => (at + count - 1) % count,
            (None, false) => 0,
            (None, true) => count - 1,
        };
        match regions[next] {
            Region::Machines => self.focus = Some(Control::Machines),
            Region::Files => self.enter_tree(),
            Region::Part(pane) => return self.middle.update(middle::Message::Into(pane)).map(Message::Middle),
        }
        Task::none()
    }

    fn enter_tree(&mut self) {
        self.focus = Some(Control::Tree);
        if self.tree().is_some_and(|tree| tree.selected_row().is_none()) {
            // So that there is something to show the keyboard on.
            self.change_tree(|tree| tree.step(Towards::First));
        }
    }

    /// Does what was chosen in front of the window.
    fn act(&mut self, action: Action) -> Task<Message> {
        self.front = None;
        if let Action::Copy(text) = action {
            return clipboard::write(text);
        }
        self.middle.act(action);
        Task::none()
    }

    fn step_machines(&mut self, towards: Towards) -> Task<Message> {
        let ids: Vec<String> = self.machines.found(&self.search).iter().map(|machine| machine.id().to_owned()).collect();
        let Some(at) = self.machine_at().and_then(|id| ids.iter().position(|it| it == id)) else { return Task::none() };
        let to = match towards {
            Towards::Up => at.saturating_sub(1),
            Towards::Down => (at + 1).min(ids.len() - 1),
            Towards::First => 0,
            Towards::Last => ids.len() - 1,
            Towards::In | Towards::Out => at,
        };
        self.at = Some(ids[to].clone());
        let y = to as f32 / (ids.len() - 1).max(1) as f32;
        operation::snap_to(MACHINES, RelativeOffset { x: 0.0, y })
    }

    fn press(&mut self, control: Control) -> Task<Message> {
        match control {
            Control::Home | Control::SignIn => {
                // logind takes a moment, so not on the thread that draws.
                let show = async { console::show(HOME).map_err(|e| e.to_string()) };
                return Task::perform(show, Message::HomeShown);
            }
            Control::Fold(side) => self.fold(side),
            Control::Act => {
                if let (Some(act), Some((id, _))) = (self.offer(), self.middle.shown()) {
                    return self.middle.update(middle::Message::Act(id, act)).map(Message::Middle);
                }
            }
            Control::Up => {
                let up = self.tree().and_then(|tree| paths::parent(&tree.place.root)).map(str::to_owned);
                if let Some(up) = up {
                    self.typed = None;
                    self.change_tree(|tree| tree.go(up));
                }
            }
            Control::Refresh => self.change_tree(Tree::read_again),
            Control::Search | Control::Machines | Control::Path | Control::Tree | Control::Text => {}
        }
        Task::none()
    }

    /// Scrolls as little as needed to have this row in view.
    fn scroll_to(&self, row: Option<usize>) -> Task<Message> {
        let Some(row) = row else { return Task::none() };
        let (start, height) = (row as f32 * ROW, self.height.get());
        let to = if start < self.top {
            start
        } else if start + ROW > self.top + height {
            start + ROW - height
        } else {
            return Task::none();
        };
        operation::scroll_to(TREE, AbsoluteOffset { x: 0.0, y: to.max(0.0) })
    }
}

#[cfg(test)]
pub mod tests {
    use iced_code_editor::Message as EditorMessage;
    use sunday_kit::link::Mailbox;
    use sunday_kit::server::Server;
    use sunday_kit::testing::temporary_directory;

    use super::*;
    use crate::connection::test_handle;
    use crate::document::{NotSaved, Saved};
    use crate::files::tests::entries;
    use crate::tabs::tests::read;
    use crate::machines::tests::machine;

    pub fn app(name: &str) -> (App, Mailbox<Command>) {
        let server = Server::parse("https://machines.example.com").expect("an address");
        let mut app = App::new(Access { server, state_directory: temporary_directory(name) });
        let (handle, asked) = test_handle();
        hear(&mut app, Event::Ready(handle));
        (app, asked)
    }

    fn hear(app: &mut App, event: Event) {
        let _ = app.update(Message::Connection(event));
    }

    pub fn connected(app: &mut App) {
        hear(app, Event::State(State::Connected));
        hear(app, Event::Machines(vec![machine("d", "den", true), machine("s", "studio", true), machine("a", "attic", false)]));
    }

    fn asked(mailbox: &Mailbox<Command>) -> Vec<String> {
        let path = |command| match command {
            Command::List { machine, path } => format!("{machine}:{path}"),
            other => panic!("{other:?}"),
        };
        std::iter::from_fn(|| mailbox.take()).map(path).collect()
    }

    fn key(app: &mut App, key: Key) {
        let _ = app.update(Message::Key(key));
    }

    fn listed(app: &mut App, path: &str, names: &[&str]) {
        hear(app, Event::Answer(Answer::Listed { machine: "d".into(), path: path.into(), answer: Ok(entries(names)) }));
    }

    #[test]
    fn from_a_machine_to_its_files() {
        let (mut app, mailbox) = app("app-files");
        connected(&mut app);
        assert_eq!((asked(&mailbox).len(), app.machine()), (0, None), "nothing is read before someone wants it");
        let _ = app.update(Message::Machine("d".into()));
        assert_eq!(asked(&mailbox), ["d:/"]);
        listed(&mut app, "/", &["srv/", "a.txt"]);
        let _ = app.update(Message::Entry("/srv".into()));
        assert_eq!(asked(&mailbox), ["d:/srv"]);
        // Another machine, and back: nothing is read twice.
        let _ = app.update(Message::Machine("s".into()));
        let _ = app.update(Message::Machine("d".into()));
        assert_eq!(asked(&mailbox), ["s:/"]);
        let _ = app.update(Message::Press(Control::Refresh));
        assert_eq!(asked(&mailbox), ["d:/", "d:/srv"]);
    }

    #[test]
    fn the_next_start_begins_where_this_one_was() {
        let (mut first, mailbox) = app("app-again");
        connected(&mut first);
        let _ = first.update(Message::Machine("d".into()));
        listed(&mut first, "/", &["srv/"]);
        let _ = first.update(Message::Entry("/srv".into()));
        let _ = first.update(Message::Press(Control::Fold(Side::Tools)));
        drop(mailbox);

        let mut app = App::new(first.access.clone());
        let (handle, mailbox) = test_handle();
        hear(&mut app, Event::Ready(handle));
        assert_eq!(asked(&mailbox).len(), 0, "not before the machine is known to be there");
        connected(&mut app);
        assert_eq!(asked(&mailbox), ["d:/"]);
        listed(&mut app, "/", &["srv/"]);
        assert_eq!(asked(&mailbox), ["d:/srv"]);
        assert!(app.layout.is_open(Side::Tools));
    }

    #[test]
    fn an_interruption_leaves_the_files_on_the_screen() {
        let (mut app, mailbox) = app("app-lost");
        connected(&mut app);
        let _ = app.update(Message::Machine("d".into()));
        listed(&mut app, "/", &["srv/"]);
        let _ = app.update(Message::Entry("/srv".into()));
        asked(&mailbox);
        hear(&mut app, Event::State(State::Lost("gone".into())));
        hear(&mut app, Event::Answer(Answer::Listed { machine: "d".into(), path: "/srv".into(), answer: Err("The connection was lost".into()) }));
        assert!(!app.is_there());
        assert_eq!(app.tree().expect("its tree").rows().len(), 2);
        assert_eq!(asked(&mailbox).len(), 0);
        connected(&mut app);
        assert_eq!(asked(&mailbox), ["d:/", "d:/srv"]);
        // The list comes again and again. That alone is no reason to read.
        connected(&mut app);
        assert_eq!(asked(&mailbox).len(), 0);
        // The machine itself was away.
        hear(&mut app, Event::Machines(vec![machine("d", "den", false)]));
        connected(&mut app);
        assert_eq!(asked(&mailbox), ["d:/", "d:/srv"]);
    }

    #[test]
    fn a_path_can_be_typed() {
        let (mut app, mailbox) = app("app-path");
        connected(&mut app);
        let _ = app.update(Message::Machine("d".into()));
        asked(&mailbox);
        let _ = app.update(Message::Typed("srv".into()));
        let _ = app.update(Message::Go);
        assert!(app.problem.is_some() && app.typed.as_deref() == Some("srv"), "it can be corrected");
        assert!(app.is_no_path());
        let _ = app.update(Message::Typed("/srv/www/".into()));
        let _ = app.update(Message::Go);
        assert_eq!((app.problem.as_deref(), app.typed.as_deref()), (None, None));
        assert_eq!(asked(&mailbox), ["d:/srv/www"]);
        let _ = app.update(Message::Press(Control::Up));
        assert_eq!(app.tree().expect("its tree").place.root, "/srv");
        // Whatever else is done instead, the field shows again where the tree is.
        for instead in [Message::Key(Key::Tab { back: false }), Message::Entry("/srv/a".into()), Message::InField(Control::Path, false)] {
            let _ = app.update(Message::Typed("/half".into()));
            assert!(app.typed.is_some() && !app.is_no_path());
            let _ = app.update(instead);
            assert_eq!(app.typed, None);
        }
        let _ = app.update(Message::Typed("half".into()));
        let _ = app.update(Message::Go);
        let _ = app.update(Message::Key(Key::Tab { back: true }));
        assert_eq!((app.typed.as_deref(), app.problem.as_deref()), (None, None), "what was wrong with it went with it");
    }

    #[test]
    fn everything_can_be_reached_with_the_keyboard() {
        let (mut app, mailbox) = app("app-keys");
        let tab = |app: &mut App, back| {
            key(app, Key::Tab { back });
            app.focus.expect("it is somewhere")
        };
        // Before there is anything, and round.
        let order = [
            Control::Fold(Side::Machines),
            Control::Search,
            Control::Fold(Side::Files),
            Control::Fold(Side::Tools),
            Control::Home,
            Control::Fold(Side::Machines),
        ];
        assert_eq!(order.map(|_| tab(&mut app, false)), order);
        connected(&mut app);
        app.focus = Some(Control::Search);
        key(&mut app, Key::Towards(Towards::Down));
        assert_eq!((app.focus, app.machine_at()), (Some(Control::Machines), Some("d")));
        for (towards, at) in [(Towards::Down, "s"), (Towards::Last, "a"), (Towards::Down, "a"), (Towards::First, "d"), (Towards::Up, "d"), (Towards::Down, "s")] {
            key(&mut app, Key::Towards(towards));
            assert_eq!(app.machine_at(), Some(at));
        }
        key(&mut app, Key::Enter);
        assert_eq!((app.machine(), asked(&mailbox)), (Some("s"), vec!["s:/".to_owned()]));
        hear(&mut app, Event::Answer(Answer::Listed { machine: "s".into(), path: "/".into(), answer: Ok(entries(&["srv/"])) }));
        let order = [Control::Fold(Side::Files), Control::Refresh, Control::Path, Control::Tree, Control::Fold(Side::Tools)];
        assert_eq!(order.map(|_| tab(&mut app, false)), order);
        assert_eq!(tab(&mut app, true), Control::Tree);
        key(&mut app, Key::Towards(Towards::Down));
        key(&mut app, Key::Enter);
        assert_eq!(asked(&mailbox), ["s:/srv"]);
        // In a folded column there is only the button that opens it.
        let _ = app.update(Message::Press(Control::Fold(Side::Files)));
        assert_eq!(tab(&mut app, false), Control::Fold(Side::Tools));
        let _ = app.update(Message::Press(Control::Fold(Side::Files)));
        app.focus = Some(Control::Tree);
        // The ring is for the keyboard only.
        assert!(app.is_focused(Control::Tree));
        let _ = app.update(Message::Clicked);
        assert!(!app.is_focused(Control::Tree));
    }

    #[test]
    fn letters_find_a_machine() {
        let (mut app, mailbox) = app("app-search");
        connected(&mut app);
        let _ = app.update(Message::Searched("stu".into()));
        assert_eq!(app.machine_at(), Some("s"));
        let _ = app.update(Message::Found);
        assert_eq!((app.machine(), asked(&mailbox)), (Some("s"), vec!["s:/".to_owned()]));
        app.focus = Some(Control::Search);
        key(&mut app, Key::Escape);
        assert_eq!(app.search, "");
        let _ = app.update(Message::Searched("nothing like it".into()));
        let _ = app.update(Message::Found);
        assert_eq!((app.machine(), app.machine_at()), (Some("s"), None));
        key(&mut app, Key::Towards(Towards::Down));
        assert_eq!(app.focus, Some(Control::Search), "there is nothing to go to");
    }

    #[test]
    fn edges_are_dragged_and_remembered() {
        let (mut app, _mailbox) = app("app-edges");
        let width = |app: &App| app.layout.width(Side::Machines, 1504.0);
        let before = width(&app);
        let _ = app.update(Message::Drag { pointer: 350.0, window: 1504.0 });
        assert_eq!(width(&app), before, "nobody has hold of it");
        let _ = app.update(Message::Grab(Side::Machines));
        let _ = app.update(Message::Drag { pointer: 350.0, window: 1504.0 });
        let _ = app.update(Message::LetGo);
        assert_eq!(width(&App::new(app.access.clone())), 350.0);
    }

    /// Opens a file, and answers with its text.
    fn opened(app: &mut App, mailbox: &Mailbox<Command>, path: &str) {
        let _ = app.update(Message::Entry(path.into()));
        let Some(Command::Read { id, machine, path: asked, .. }) = mailbox.take() else { panic!("it is read") };
        assert_eq!((machine.as_str(), asked.as_str()), ("d", path));
        hear(app, Event::Answer(Answer::Read { id, answer: Ok(read("text", "v0")) }));
    }

    /// One with two files open.
    fn with_files(name: &str) -> (App, Mailbox<Command>) {
        let (mut app, mailbox) = app(name);
        connected(&mut app);
        let _ = app.update(Message::Machine("d".into()));
        asked(&mailbox);
        listed(&mut app, "/", &["srv/", "a.txt", "b.txt"]);
        opened(&mut app, &mailbox, "/a.txt");
        opened(&mut app, &mailbox, "/b.txt");
        (app, mailbox)
    }

    fn typed(app: &mut App, text: &str) {
        let (id, _) = app.middle.shown().expect("a file");
        let _ = app.update(Message::Middle(middle::Message::Editor(id, EditorMessage::Paste(text.into()))));
    }

    #[test]
    fn a_text_has_the_keys() {
        let (mut app, _mailbox) = with_files("app-text");
        let name = |app: &App| app.middle.shown().map(|(_, tab)| tab.name().to_owned());
        assert_eq!((app.focus, name(&app).as_deref()), (Some(Control::Text), Some("b.txt")));
        let row = app.tree().and_then(Tree::selected_row);
        for it in [Key::Tab { back: false }, Key::Enter, Key::Escape, Key::Towards(Towards::Down)] {
            key(&mut app, it);
        }
        assert_eq!((app.focus, app.tree().and_then(Tree::selected_row)), (Some(Control::Text), row));
        let shortcut = |app: &mut App, it| drop(app.update(Message::Shortcut(it)));
        shortcut(&mut app, Shortcut::Turn { back: true });
        assert_eq!(name(&app).as_deref(), Some("a.txt"));
        // Out, and round.
        shortcut(&mut app, Shortcut::Region { back: true });
        assert!(app.focus == Some(Control::Tree) && !app.middle.is_typing());
        key(&mut app, Key::Towards(Towards::First));
        assert_eq!(app.tree().and_then(Tree::selected_row), Some(0));
        shortcut(&mut app, Shortcut::Region { back: true });
        assert_eq!(app.focus, Some(Control::Machines));
        shortcut(&mut app, Shortcut::Region { back: true });
        assert!(app.focus == Some(Control::Text) && app.middle.is_typing());
        shortcut(&mut app, Shortcut::Split(iced::widget::pane_grid::Direction::Right));
        shortcut(&mut app, Shortcut::Region { back: true });
        assert_eq!(name(&app).as_deref(), Some("b.txt"), "the part before");
        shortcut(&mut app, Shortcut::Close);
        shortcut(&mut app, Shortcut::Close);
        assert_eq!((app.focus, name(&app)), (Some(Control::Tree), None), "without a text the keys work in the window again");
        shortcut(&mut app, Shortcut::Close);
        // A column that is folded can't have the keyboard.
        app.focus = Some(Control::Search);
        shortcut(&mut app, Shortcut::Fold(Side::Machines));
        assert_eq!(app.focus, Some(Control::Fold(Side::Machines)));
    }

    #[test]
    fn a_question_comes_first() {
        let (mut app, mailbox) = with_files("app-question");
        typed(&mut app, "more ");
        assert_eq!(app.middle.unsaved(), 1);
        let _ = app.update(Message::Shortcut(Shortcut::Close));
        assert!(matches!(app.front, Some(Front::Question(_))) && !app.middle.is_typing());
        let _ = app.update(Message::Shortcut(Shortcut::Close));
        assert!(app.front.is_some() && !app.is_focused(Control::Text), "nothing else has the keyboard");
        key(&mut app, Key::Escape);
        assert!(app.front.is_none() && app.middle.is_typing() && app.middle.unsaved() == 1);
        let _ = app.update(Message::Shortcut(Shortcut::Close));
        key(&mut app, Key::Enter);
        let Some(Command::Patch { id, path, .. }) = mailbox.take() else { panic!("it is saved") };
        assert_eq!(path, "/b.txt");
        hear(&mut app, Event::Answer(Answer::Patched { id, answer: Ok(Saved { size: 9, version: "v1".into() }) }));
        assert_eq!(app.middle.shown().map(|(_, tab)| tab.name()), Some("a.txt"));
        assert!(app.middle.is_typing());
        // The next start has what is left.
        let next = App::new(app.access.clone());
        assert_eq!(next.middle.shown().map(|(_, tab)| tab.path.as_str()), Some("/a.txt"));
    }

    #[test]
    fn what_is_offered_can_be_reached() {
        let (mut app, mailbox) = with_files("app-offer");
        typed(&mut app, "more ");
        let _ = app.update(Message::Shortcut(Shortcut::Save));
        let Some(Command::Patch { id, .. }) = mailbox.take() else { panic!("it is saved") };
        hear(&mut app, Event::Answer(Answer::Patched { id, answer: Err(NotSaved::Protected) }));
        app.focus = Some(Control::Home);
        key(&mut app, Key::Tab { back: true });
        assert_eq!(app.focus, Some(Control::Fold(Side::Tools)));
        while app.focus != Some(Control::Act) {
            key(&mut app, Key::Tab { back: true });
            assert_ne!(app.focus, Some(Control::Home), "it was passed by");
        }
        key(&mut app, Key::Enter);
        let Some(Command::Patch { patch, .. }) = mailbox.take() else { panic!("it is saved") };
        assert!(patch.force && app.focus == Some(Control::Text));
    }
}

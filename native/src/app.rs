//! What the window knows, and what each message changes. `view.rs` only draws it.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use iced::widget::operation::{self, AbsoluteOffset, RelativeOffset};
use iced::{Subscription, Task, event};
use sunday_kit::account::Access;
use sunday_kit::console;

use crate::connection::{self, Answer, Command, Event, Handle, State};
use crate::files::{Place, Towards, Tree};
use crate::input::{self, Key};
use crate::layout::{Layout, Side};
use crate::machines::Machines;
use crate::paths;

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
}

#[derive(Debug, Clone)]
pub enum Message {
    Connection(Event),
    Key(Key),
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
        let (layout, problem) = Layout::load(&access.state_directory);
        let mut app = App {
            access,
            handle: None,
            state: State::Connecting,
            machines: Machines::default(),
            there: BTreeSet::new(),
            trees: BTreeMap::new(),
            layout,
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
        let before = (self.focus, self.tree().and_then(Tree::selected_row));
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
                self.leave();
                self.change_tree(|tree| tree.press(&path));
                // It is where the pointer is, so there is nothing to scroll to.
                return Task::none();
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
                return Task::batch([ask(SEARCH, Control::Search), ask(PATH, Control::Path)]);
            }
            Message::InField(control, yes) => {
                // The field itself already knows.
                if yes {
                    self.focus = Some(control);
                } else if self.focus == Some(control) {
                    self.focus = None;
                    self.leave();
                }
                return Task::none();
            }
            Message::HomeShown(result) => self.problem = result.err().map(|why| format!("Sunday can't show Home: {why}")),
        }
        self.leave();
        let row = self.tree().and_then(Tree::selected_row);
        let scroll = if row != before.1 { self.scroll_to(row) } else { Task::none() };
        let keyboard = match self.focus {
            now if now == before.0 => Task::none(),
            Some(Control::Search) => operation::focus(SEARCH),
            Some(Control::Path) => operation::focus(PATH),
            // Focusing what isn't a widget takes the keyboard away from the fields.
            _ => operation::focus("nothing"),
        };
        Task::batch([task, scroll, keyboard])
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
                for (machine, tree) in &mut self.trees {
                    // Whatever happened to the files while it was away isn't known.
                    if there.contains(machine) && !self.there.contains(machine) {
                        tree.read_again();
                    }
                }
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
            Event::Answer(other) => unreachable!("nobody asked: {other:?}"),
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
        self.machine().is_some_and(|machine| self.there.contains(machine))
    }

    /// Where the keyboard is, if that has to be shown.
    pub fn is_focused(&self, control: Control) -> bool {
        self.by_key && self.focus == Some(control)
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

    fn save(&mut self) {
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
        controls.extend([Control::Fold(Side::Tools), Control::Home]);
        controls
    }

    fn key(&mut self, key: Key) -> Task<Message> {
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
                if self.focus == Some(Control::Tree) && self.tree().is_some_and(|tree| tree.selected_row().is_none()) {
                    // So that there is something to show the keyboard on.
                    self.change_tree(|tree| tree.step(Towards::First));
                }
            }
            Key::Enter => match (self.focus, self.machine_at().map(str::to_owned)) {
                (Some(Control::Machines), Some(id)) => self.choose(&id),
                (Some(Control::Tree), _) => {
                    if let Some(path) = self.tree().and_then(Tree::selected).map(|(path, _)| path.to_owned()) {
                        self.change_tree(|tree| tree.press(&path));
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
            Control::Fold(side) => {
                self.layout.toggle(side);
                self.save();
            }
            Control::Up => {
                let up = self.tree().and_then(|tree| paths::parent(&tree.place.root)).map(str::to_owned);
                if let Some(up) = up {
                    self.typed = None;
                    self.change_tree(|tree| tree.go(up));
                }
            }
            Control::Refresh => self.change_tree(Tree::read_again),
            Control::Search | Control::Machines | Control::Path | Control::Tree => {}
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
    use sunday_kit::link::Mailbox;
    use sunday_kit::server::Server;
    use sunday_kit::testing::temporary_directory;

    use super::*;
    use crate::connection::test_handle;
    use crate::files::tests::entries;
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
}

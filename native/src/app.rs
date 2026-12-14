//! What the window knows, and what each message changes. `view.rs` only draws it.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use iced::widget::operation::{self, AbsoluteOffset, RelativeOffset};
use iced::{Point, Rectangle, Subscription, Task, clipboard, event};
use sunday_kit::account::Access;
use sunday_kit::console;
use sunday_kit::terminal::{self, Wish};
use sunday_kit::unsaved::Teller;

use crate::around::place_of;
use crate::connection::{self, Answer, Change, Command, Event, Handle, NotChanged, State};
use crate::files::{Kind, Named, Place, Towards, Tree};
use crate::front::{self, Action, Front, Item, Menu, Question};
use crate::input::{self, Key, Reach, Shortcut};
use crate::layout::{Layout, Side};
use crate::look;
use crate::machines::Machines;
use crate::middle::{self, Middle, Out};
use crate::panes::{Pane, TabId};
use crate::paths;
use crate::tabs::{Act, Notice};
use crate::terminals::{self, Start};

pub const SEARCH: &str = "search";
pub const PATH: &str = "path";
pub const TREE: &str = "tree";
/// The field for a name, in the tree.
pub const NAME: &str = "name";
pub const MACHINES: &str = "machines";
/// The field for what is looked for in a terminal.
pub const FIND: &str = "find";
/// The field in a question.
pub const ANSWER: &str = "answer";
/// The height of a line in the tree.
pub const ROW: f32 = 22.0;
/// Rows drawn above and below what shows, so that scrolling never uncovers a gap.
const SPARE: usize = 4;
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
    NewFile,
    NewFolder,
    Refresh,
    Path,
    Tree,
    /// Where a name is typed in the tree.
    Name,
    /// The button beside the words that nobody is signed in. It leads Home, too.
    SignIn,
    /// What shows in the active part of the middle. A text has all keys but the shortcuts.
    Text,
    /// The button in the line above a text.
    Act,
    NewTerminal,
    /// The field for what is looked for in a terminal.
    Find,
    /// The field in a question that is in front of the window.
    Answer,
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
    Shortcut(Shortcut, Reach),
    Middle(middle::Message),
    /// In a menu, or as the answer to a question.
    Choose(Action),
    /// What is typed in a question, and Enter there.
    Answer(String),
    Answered,
    /// A button.
    Press(Control),
    Machine(String),
    /// A line of the tree.
    Entry(String),
    /// What can be done with it, or beside all lines. The place is where the pointer is.
    TreeMenu(Option<String>, Point),
    /// The same for the keyboard. The place is the tree's.
    KeyMenu(Rectangle),
    Naming(String),
    /// Enter in the field for a name.
    Named,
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
    /// Sunday wants to know what would be lost if it closed Rebase.
    teller: Option<Teller>,
    /// Pixels of the screen to one of the design's.
    pub scale: f32,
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
    /// What machines were asked to change and haven't answered, and how many there have been.
    changes: BTreeMap<u64, Asked>,
    asked: u64,
    /// The terminals that others on this device were told to leave alone.
    kept: Option<BTreeSet<String>>,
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

struct Asked {
    machine: String,
    change: Change,
    force: bool,
}

impl App {
    pub fn new(access: Access, teller: Option<Teller>, scale: f32) -> App {
        let (mut layout, problem) = Layout::load(&access.state_directory);
        let middle = Middle::load(std::mem::take(&mut layout.tabs));
        let mut app = App {
            teller,
            scale,
            access,
            handle: None,
            state: State::Connecting,
            machines: Machines::default(),
            there: BTreeSet::new(),
            trees: BTreeMap::new(),
            layout,
            middle,
            changes: BTreeMap::new(),
            asked: 0,
            kept: None,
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
        let naming = |app: &App| app.tree().and_then(Tree::naming).map(|naming| naming.named.clone());
        let mut keyboard = self.keyboard();
        let named = naming(self);
        let mut row = self.tree().and_then(Tree::row_in_view);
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
            // The terminal has had it.
            Message::Shortcut(_, Reach::NotInTerminals) if self.is_in_terminal() => {}
            Message::Shortcut(shortcut, _) => {
                self.by_key = true;
                task = self.shortcut(shortcut);
            }
            Message::Middle(message) => task = self.middle.update(message).map(Message::Middle),
            Message::Choose(action) => task = self.act(action),
            Message::Answer(value) => {
                let about = match &self.front {
                    Some(Front::Question(Question { answers, .. })) => answers.last().map(|(_, _, action)| action.clone()),
                    _ => None,
                };
                if let Some(Action::Terminal { machine, folder, .. }) = about {
                    self.ask_account(machine, folder, value);
                }
            }
            Message::Answered => {
                if let Some(action) = self.front.as_ref().and_then(Front::chosen) {
                    task = self.act(action);
                }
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
                self.open(&path);
                // It is where the pointer is, so there is nothing to scroll to.
                row = self.tree().and_then(Tree::row_in_view);
            }
            Message::TreeMenu(path, at) => {
                self.focus = Some(Control::Tree);
                if let Some(path) = &path {
                    self.change_tree(|tree| tree.select(path));
                    row = self.tree().and_then(Tree::row_in_view);
                }
                self.front = self.tree_menu(path.as_deref()).map(|items| Front::Menu(Menu::new(at, items)));
            }
            Message::KeyMenu(tree) => self.key_menu(tree),
            Message::Naming(name) => self.change_tree(|tree| tree.typed(name)),
            Message::Named => {
                if let Some(machine) = self.layout.machine.clone() {
                    self.named(machine);
                }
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
            Message::Scrolled(top) => {
                let is_drawn = |app: &App| {
                    let tree = app.tree()?;
                    Some(app.drawn(tree.rows().len(), app.height.get()).contains(&tree.row_in_view()?))
                };
                let was_drawn = is_drawn(self);
                self.top = top;
                if self.keyboard() == Some(Control::Name) && was_drawn == Some(false) && is_drawn(self) == Some(true) {
                    // A field that isn't drawn forgets that it had the keyboard.
                    task = operation::focus(NAME);
                }
            }
            Message::Clicked => {
                self.by_key = false;
                let ask = |field, control| operation::is_focused(field).map(move |yes| Message::InField(control, yes));
                task = match self.keyboard() {
                    // A question keeps the keyboard in its field.
                    Some(Control::Answer) => operation::focus(ANSWER),
                    _ => Task::batch([ask(SEARCH, Control::Search), ask(PATH, Control::Path), ask(NAME, Control::Name), ask(FIND, Control::Find)]),
                };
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
        if let Some(teller) = &mut self.teller {
            teller.tell(self.middle.unsaved().map(|tab| tab.name().to_owned()).collect());
        }
        let now = self.tree().and_then(Tree::row_in_view);
        let scroll = if now != row { self.scroll_to(now) } else { Task::none() };
        let fields = match self.keyboard() {
            now if now == keyboard && (now != Some(Control::Name) || naming(self) == named) => Task::none(),
            // Also in a list that is drawn for the first time with it.
            Some(Control::Name) => Task::batch([operation::focus(NAME), operation::select_all(NAME)]),
            Some(Control::Search) => operation::focus(SEARCH),
            Some(Control::Path) => operation::focus(PATH),
            Some(Control::Find) => Task::batch([operation::focus(FIND), operation::select_all(FIND)]),
            Some(Control::Answer) => Task::batch([operation::focus(ANSWER), operation::select_all(ANSWER)]),
            // Focusing what isn't a widget takes the keyboard away from the fields.
            _ => operation::focus("nothing"),
        };
        Task::batch([task, settled, scroll, fields])
    }

    /// What has the keyboard. Nothing in the window does while something is in front of it.
    fn keyboard(&self) -> Option<Control> {
        match &self.front {
            None => self.focus,
            Some(Front::Question(question)) if question.field.is_some() => Some(Control::Answer),
            Some(_) => None,
        }
    }

    /// Whether the keyboard is a terminal's.
    fn is_in_terminal(&self) -> bool {
        self.keyboard() == Some(Control::Text) && self.middle.is_typing() && self.middle.shown_terminal().is_some()
    }

    /// Does what the middle needs from the rest of the window, and tells it who has the keyboard.
    fn settle(&mut self) -> Task<Message> {
        self.middle.ask(&self.there);
        let mut is_changed = false;
        let mut tasks = Vec::new();
        for out in self.middle.out() {
            match out {
                Out::Ask(command) => self.handle.as_ref().expect("a file is only open once there was a connection").send(command),
                Out::Focus => self.focus = Some(Control::Text),
                Out::Menu(menu) => self.front = Some(Front::Menu(menu)),
                Out::Question(question) => self.front = Some(Front::Question(question)),
                Out::Start(id, start) => tasks.push(self.start(id, start)),
                Out::End(start) => self.end(start),
                Out::Find => self.focus = Some(Control::Find),
                Out::Problem(problem) => self.problem = Some(problem),
                Out::Changed => is_changed = true,
            }
        }
        if is_changed {
            self.save();
        }
        if self.focus == Some(Control::Name) && self.tree().and_then(Tree::naming).is_none() {
            self.focus = Some(Control::Tree);
        }
        if self.focus == Some(Control::Act) && self.offer().is_none() {
            self.focus = Some(Control::Text);
        }
        if self.focus == Some(Control::Find) && self.middle.finding.is_none() {
            self.focus = Some(Control::Text);
        }
        if self.focus == Some(Control::Text) && self.middle.panes.is_empty() {
            self.focus = self.tree().is_some().then_some(Control::Tree);
        }
        let has_keyboard = self.keyboard() == Some(Control::Text);
        tasks.push(self.middle.settle(has_keyboard).map(Message::Middle));
        Task::batch(tasks)
    }

    fn follow(&self, start: Start) -> (terminal::Terminal, iced::futures::channel::mpsc::UnboundedReceiver<terminal::Happening>) {
        let name = self.machines.get(&start.machine).expect("it answers").name().to_owned();
        let place = terminal::Place { machine: start.machine, name, user: start.user };
        terminal::start(self.access.clone(), place, start.session, look::terminal())
    }

    /// Starts a terminal, on a thread of its own with a connection of its own.
    fn start(&mut self, id: TabId, start: Start) -> Task<Message> {
        let number = start.number;
        let (following, happened) = self.follow(start);
        self.middle.started(id, following);
        Task::run(happened, move |happening| Message::Middle(middle::Message::Happened(id, number, happening)))
    }

    /// Ends a terminal of an earlier start, whose tab is closed.
    fn end(&mut self, start: Start) {
        if self.answers(&start.machine) {
            self.follow(start).0.wishes.send(Wish::End);
        } else {
            self.problem = Some("The terminal goes on: its machine can't be told to end it now".into());
        }
    }

    /// The account to open a terminal with: the last one here, or else the last one on Home.
    fn account(&self, machine: &str) -> Option<String> {
        self.layout.accounts.get(machine).cloned().or_else(|| self.access.login(machine))
    }

    /// Opens a terminal, or asks for the account if that isn't named.
    fn open_terminal(&mut self, machine: String, folder: Option<String>, user: Option<String>) {
        let can_open = match self.machines.get(&machine) {
            Some(it) if self.answers(&machine) => it.terminal().map_err(|why| format!("{} doesn't open terminals: {why}", it.name())),
            Some(it) => Err(format!("{} is offline", it.name())),
            None => Err("This server is gone from your account".into()),
        };
        if let Err(why) = can_open {
            self.problem = Some(why);
            return;
        }
        match user.as_deref().map(str::trim) {
            None => {
                let account = self.account(&machine).unwrap_or_default();
                self.ask_account(machine, folder, account);
            }
            Some("") => self.ask_account(machine, folder, String::new()),
            Some(user) => {
                let user = user.to_owned();
                self.layout.accounts.insert(machine.clone(), user.clone());
                self.middle.open_terminal(machine, user, folder);
                self.save();
            }
        }
    }

    /// Asks with which account. The words are those of Home's picker.
    fn ask_account(&mut self, machine: String, folder: Option<String>, value: String) {
        let Some(it) = self.machines.get(&machine) else { return };
        let says = if it.asks_password(value.trim()) {
            "The name you sign in to it with. Its password is asked for there."
        } else {
            "This machine opens it without a password."
        };
        let answers = vec![
            ("Cancel".to_owned(), front::Kind::Plain, Action::Nothing),
            ("Open".to_owned(), front::Kind::Main, Action::Terminal { machine: machine.clone(), folder, user: Some(value.clone()) }),
        ];
        let asks = format!("Account on {}", it.name());
        self.front = Some(Front::Question(Question { asks, says: says.into(), field: Some(value), answers, chosen: 1 }));
    }

    /// What the line above the active text offers to do.
    fn offer(&self) -> Option<Act> {
        self.notice(self.middle.panes.shown()?)?.act
    }

    /// What is special about what is in a tab.
    pub fn notice(&self, id: TabId) -> Option<Notice> {
        let machine = self.middle.machine(id);
        let name = self.machines.get(machine).map_or(machine, |it| it.name());
        self.middle.notice(id, self.answers(machine), name)
    }

    /// Outside its field, a path that was begun is given up, and the field shows where the tree
    /// is. A name that was typed is what it should be called, unless that didn't work before.
    fn leave(&mut self) {
        let typing = self.machine().filter(|_| self.focus == Some(Control::Name)).map(str::to_owned);
        let left = self.trees.iter().filter(|(machine, tree)| Some(*machine) != typing.as_ref() && tree.naming().is_some_and(|naming| !naming.is_asked));
        for machine in left.map(|(machine, _)| machine.clone()).collect::<Vec<_>>() {
            let naming = |app: &App| app.trees[&machine].naming().and_then(|naming| naming.problem.clone());
            if naming(self).is_none() {
                self.named(machine.clone());
                self.problem = naming(self).or(self.problem.take());
            }
            let tree = self.trees.get_mut(&machine).expect("it is there");
            if tree.naming().is_some_and(|naming| !naming.is_asked) {
                tree.stop_naming();
            }
        }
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
            Event::Answer(Answer::Changed { id, answer }) => {
                let asked = self.changes.remove(&id).expect("a change is answered once");
                self.changed(asked, answer);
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

    /// What can be done with something in the tree, or with its folder at the top.
    fn tree_menu(&self, path: Option<&str>) -> Option<Vec<Item>> {
        let tree = self.tree()?;
        let is_off = !self.is_there();
        let new = |folder: &str| {
            let (file, new) = (Named::NewFile { folder: folder.to_owned() }, Named::NewFolder { folder: folder.to_owned() });
            [Item::new("New File", Action::Name(file)).off_if(is_off), Item::new("New Folder", Action::Name(new)).off_if(is_off)]
        };
        let machine = self.machine()?;
        let terminal = |folder: &str| {
            let action = Action::Terminal { machine: machine.to_owned(), folder: Some(folder.to_owned()), user: self.account(machine) };
            Item::new("Open in Terminal", action).off_if(is_off || !terminals::can_go_to(folder))
        };
        let Some(path) = path else {
            let mut items = new(&tree.place.root).to_vec();
            items.push(terminal(&tree.place.root));
            return Some(items);
        };
        let mut items = match tree.entry(path)?.kind {
            Kind::Dir => {
                let mut items = new(path).to_vec();
                items.push(terminal(path));
                items
            }
            Kind::File => vec![Item::new("Open", Action::Open(path.to_owned()))],
        };
        items.push(Item::new("Rename", Action::Name(Named::Rename { path: path.to_owned() })).off_if(is_off));
        items.push(Item::new("Delete", Action::Delete(path.to_owned())).off_if(is_off).starting().dangerous());
        Some(items)
    }

    /// Shows the menu below what the keyboard is on.
    fn key_menu(&mut self, place: Rectangle) {
        let Some(tree) = self.tree().filter(|_| self.focus == Some(Control::Tree)) else { return };
        let path = tree.selected().map(|(path, _)| path.to_owned());
        let below = tree.selected_row().map_or(0.0, |row| (row + 1) as f32 * ROW - self.top).clamp(0.0, place.height);
        const IN: f32 = 24.0;
        let at = Point::new(place.x + IN, place.y + below);
        self.front = self.tree_menu(path.as_deref()).map(|items| {
            let mut front = Front::Menu(Menu::new(at, items));
            front.step(Towards::First);
            front
        });
    }

    fn name(&mut self, named: Named) {
        // Another name can have been begun.
        self.leave();
        self.focus = Some(Control::Name);
        self.change_tree(|tree| tree.name(named));
    }

    /// Asks the machine for what the name that was typed is for.
    fn named(&mut self, machine: String) {
        if let Some(change) = self.trees.get_mut(&machine).and_then(Tree::named) {
            self.change(machine, change, false);
        }
    }

    fn change(&mut self, machine: String, change: Change, force: bool) {
        if let Some(tree) = self.trees.get_mut(&machine) {
            tree.is_asked_again(&change);
        }
        self.asked += 1;
        let command = Command::Change { id: self.asked, machine: machine.clone(), change: change.clone(), force };
        self.handle.as_ref().expect("there was a connection, or there would be no files to change").send(command);
        self.changes.insert(self.asked, Asked { machine, change, force });
    }

    /// Whether a machine was asked to change files and hasn't answered.
    pub fn is_changing(&self, machine: &str) -> bool {
        self.changes.values().any(|asked| asked.machine == machine)
    }

    /// Takes what came of a change.
    fn changed(&mut self, Asked { machine, change, force }: Asked, answer: Result<(), NotChanged>) {
        let is_shown = self.machine() == Some(&machine);
        let tree = self.trees.get_mut(&machine).expect("its files were shown");
        let is_named = tree.is_naming(&change);
        // Whoever has gone on to something else isn't called back.
        let is_waiting = is_named && is_shown && self.focus == Some(Control::Name);
        match answer {
            Ok(()) => {
                tree.changed(&change);
                if is_named {
                    tree.stop_naming();
                }
                match &change {
                    Change::NewFile { path } | Change::NewFolder { path } if is_waiting => tree.select(path),
                    Change::NewFile { .. } | Change::NewFolder { .. } => {}
                    Change::Rename { from, to } => self.middle.renamed(&machine, from, to),
                    Change::Delete { path } => self.middle.deleted(&machine, path),
                }
                if let (Change::NewFile { path }, true) = (&change, is_waiting) {
                    self.middle.open(&machine, path);
                }
                self.save();
            }
            Err(NotChanged::Protected) if !force && self.front.is_none() => {
                tree.not_named("This place is protected".into());
                self.front = Some(Front::Question(self.ask_again(machine, change)));
            }
            Err(why) => {
                let why = match why {
                    NotChanged::Protected => "The machine protects this place".to_owned(),
                    NotChanged::Failed(why) => bare(&why, change.path()).to_owned(),
                };
                // A part of it can have been done.
                tree.read_around(change.path());
                if is_waiting {
                    tree.not_named(why);
                    return;
                }
                if is_named {
                    tree.stop_naming();
                }
                let does = match &change {
                    Change::NewFile { .. } | Change::NewFolder { .. } => "make",
                    Change::Rename { .. } => "rename",
                    Change::Delete { .. } => "delete",
                };
                self.problem = Some(format!("Can't {does} {}: {why}", paths::name(change.path())));
            }
        }
    }

    /// A machine wants to be asked twice about some places.
    fn ask_again(&self, machine: String, change: Change) -> Question {
        let (does, again) = match &change {
            Change::NewFile { .. } => ("make this file", "Make it anyway"),
            Change::NewFolder { .. } => ("make this folder", "Make it anyway"),
            Change::Rename { .. } => ("rename this", "Rename anyway"),
            Change::Delete { .. } => ("delete this", "Delete anyway"),
        };
        let name = self.machines.get(&machine).map_or("the machine", |machine| machine.name());
        let says = format!("The system needs the folder of {}, so a mistake there can break {name}.\n\nDo you want to {does} all the same?", change.path());
        Question::dangerous("This place is protected".into(), says, again, Action::Change { machine, change, force: true })
    }

    fn ask_to_delete(&mut self, path: String) {
        let (Some(machine), Some(entry)) = (self.machine(), self.tree().and_then(|tree| tree.entry(&path))) else { return };
        let (what, more) = match entry.kind {
            _ if entry.is_link => ("link", "\nWhat it leads to stays."),
            Kind::Dir => ("folder", "\nThis removes the folder and everything in it."),
            Kind::File => ("file", ""),
        };
        let unsaved = match self.middle.unsaved_within(machine, &path) {
            0 => String::new(),
            1 if entry.kind == Kind::File => "\n\nThe changes that you haven't saved are lost, too.".into(),
            1 => "\n\nA file in it has changes that you haven't saved. They are lost, too.".into(),
            count => format!("\n\n{count} files in it have changes that you haven't saved. They are lost, too."),
        };
        let says = format!("Delete \"{}\"?{more}{unsaved}", entry.name);
        let action = Action::Change { machine: machine.to_owned(), change: Change::Delete { path }, force: false };
        self.front = Some(Front::Question(Question::dangerous(format!("Delete {what}"), says, "Delete", action)));
    }

    fn save(&mut self) {
        self.layout.tabs = self.middle.save();
        self.layout.places = self.trees.iter().map(|(machine, tree)| (machine.clone(), tree.place.clone())).collect();
        if let Err(why) = self.layout.save(&self.access.state_directory) {
            log::error!("{why}");
            self.problem = Some(why);
        }
        let sessions = self.middle.sessions();
        if self.kept.as_ref() != Some(&sessions) {
            if let Err(why) = terminal::keep(&self.access.state_directory, &sessions) {
                log::error!("{why}");
                self.problem = Some(why);
            }
            self.kept = Some(sessions);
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
            if self.is_there() {
                controls.extend([Control::NewFile, Control::NewFolder]);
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
        if self.middle.finding.is_some() {
            controls.push(Control::Find);
        }
        if self.offer().is_some() {
            controls.push(Control::Act);
        }
        controls.push(Control::Fold(Side::Tools));
        if self.is_there() {
            controls.push(Control::NewTerminal);
        }
        controls.push(Control::Home);
        controls
    }

    fn key(&mut self, key: Key) -> Task<Message> {
        if let Some(front) = &mut self.front {
            match key {
                Key::Tab { back } => front.step(if back { Towards::Up } else { Towards::Down }),
                Key::Towards(towards) => front.step(towards),
                Key::Escape => self.front = None,
                Key::Enter => return front.chosen().map_or_else(Task::none, |action| self.act(action)),
                Key::Menu | Key::Rename | Key::Delete => {}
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
                let from = if self.focus == Some(Control::Name) { Some(Control::Tree) } else { self.focus };
                let at = from.and_then(|from| controls.iter().position(|it| *it == from));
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
                Some(Control::Find) if matches!(towards, Towards::Up | Towards::Down) => {
                    return self.middle.update(middle::Message::FindNext { back: towards == Towards::Up }).map(Message::Middle);
                }
                _ => {}
            },
            Key::Escape => match self.focus {
                Some(Control::Find) => self.middle.find_no_more(),
                Some(Control::Search) => self.search.clear(),
                Some(Control::Path) => self.typed = None,
                Some(Control::Name) => self.change_tree(Tree::stop_naming),
                _ => {}
            },
            Key::Menu | Key::Rename | Key::Delete if self.focus != Some(Control::Tree) => {}
            Key::Menu => return place_of(TREE).map(Message::KeyMenu),
            Key::Rename | Key::Delete => {
                let Some((path, _)) = self.tree().filter(|_| self.is_there()).and_then(Tree::selected) else { return Task::none() };
                let path = path.to_owned();
                if key == Key::Rename { self.name(Named::Rename { path }) } else { self.ask_to_delete(path) }
            }
        }
        Task::none()
    }

    fn shortcut(&mut self, shortcut: Shortcut) -> Task<Message> {
        if self.front.is_some() {
            return Task::none();
        }
        let shown = self.middle.panes.shown();
        let terminal = self.middle.shown_terminal().map(|(id, _)| id);
        match (shortcut, shown) {
            (Shortcut::Terminal, _) => self.new_terminal(),
            (Shortcut::Find, _) => {
                if let Some(id) = terminal {
                    self.middle.find(id);
                }
            }
            (Shortcut::Clear, _) => {
                if let Some(id) = terminal {
                    return self.middle.update(middle::Message::Clear(id)).map(Message::Middle);
                }
            }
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

    /// Opens one on the machine of the terminal that has the keyboard, or else on the one whose
    /// files are shown.
    fn new_terminal(&mut self) {
        if let Some((_, it)) = self.middle.shown_terminal().filter(|_| self.is_in_terminal()) {
            let (machine, user) = (it.machine.clone(), it.user.clone());
            self.open_terminal(machine, None, Some(user));
        } else if let Some(machine) = self.machine().map(str::to_owned) {
            let user = self.account(&machine);
            self.open_terminal(machine, None, user);
        }
    }

    /// The column that a control is in.
    fn column(control: Control) -> Option<Side> {
        match control {
            Control::Search | Control::Machines => Some(Side::Machines),
            Control::Up | Control::NewFile | Control::NewFolder | Control::Refresh | Control::Path | Control::Tree | Control::Name => Some(Side::Files),
            Control::Fold(side) => Some(side),
            Control::Home | Control::SignIn | Control::Text | Control::Act | Control::NewTerminal | Control::Find | Control::Answer => None,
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
            Some(Control::Text | Control::Act | Control::Find) => Some(Region::Part(self.middle.panes.active())),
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
        match action {
            Action::Copy(text) => return clipboard::write(text),
            Action::Open(path) => self.open(&path),
            Action::Name(named) => self.name(named),
            Action::Delete(path) => self.ask_to_delete(path),
            Action::Change { machine, change, force } => self.change(machine, change, force),
            Action::Terminal { machine, folder, user } => self.open_terminal(machine, folder, user),
            action => return self.middle.act(action).map(Message::Middle),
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
            Control::Fold(side) => self.fold(side),
            Control::Act => {
                if let (Some(act), Some(id)) = (self.offer(), self.middle.panes.shown()) {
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
            Control::NewFile | Control::NewFolder => {
                if let Some(folder) = self.tree().map(|tree| tree.place.root.clone()) {
                    self.name(if control == Control::NewFile { Named::NewFile { folder } } else { Named::NewFolder { folder } });
                }
            }
            Control::Refresh => self.change_tree(Tree::read_again),
            Control::NewTerminal => self.new_terminal(),
            Control::Search | Control::Machines | Control::Path | Control::Tree | Control::Name | Control::Text | Control::Find | Control::Answer => {}
        }
        Task::none()
    }

    /// The rows of so many that are drawn, in a tree of this height.
    pub fn drawn(&self, count: usize, height: f32) -> Range<usize> {
        // Folding a folder can leave less than what it was scrolled by.
        let top = self.top.min((count as f32 * ROW - height).max(0.0));
        let first = ((top / ROW) as usize).saturating_sub(SPARE);
        first..(((top + height) / ROW).ceil() as usize + SPARE).min(count)
    }

    /// Scrolls as little as needed to have this row in view.
    fn scroll_to(&mut self, row: Option<usize>) -> Task<Message> {
        let Some(row) = row else { return Task::none() };
        let (start, height) = (row as f32 * ROW, self.height.get());
        let to = if start < self.top {
            start
        } else if start + ROW > self.top + height {
            start + ROW - height
        } else {
            return Task::none();
        };
        let all = self.tree().map_or(0, |tree| tree.rows().len()) as f32 * ROW;
        // The rows there are drawn at once. A field for a name has to be, to get the keyboard.
        self.top = to.min(all - height).max(0.0);
        operation::scroll_to(TREE, AbsoluteOffset { x: 0.0, y: self.top })
    }
}

/// What went wrong, without what was done to which path. Systems say that first, and a line of
/// the tree has no room for it.
fn bare<'a>(why: &'a str, path: &str) -> &'a str {
    why.rsplit_once(": ").filter(|(what, _)| what.contains(path)).map_or(why, |(_, why)| why)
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
        let mut app = App::new(Access { server, state_directory: temporary_directory(name) }, None, 1.0);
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

        let mut app = App::new(first.access.clone(), None, 1.0);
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
        let order = [Control::Fold(Side::Files), Control::NewFile, Control::NewFolder, Control::Refresh, Control::Path, Control::Tree, Control::Fold(Side::Tools)];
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
        assert_eq!(width(&App::new(app.access.clone(), None, 1.0)), 350.0);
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
        let shortcut = |app: &mut App, it| drop(app.update(Message::Shortcut(it, Reach::NotInTerminals)));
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
        assert_eq!(app.middle.unsaved().count(), 1);
        let _ = app.update(Message::Shortcut(Shortcut::Close, Reach::NotInTerminals));
        assert!(matches!(app.front, Some(Front::Question(_))) && !app.middle.is_typing());
        let _ = app.update(Message::Shortcut(Shortcut::Close, Reach::NotInTerminals));
        assert!(app.front.is_some() && !app.is_focused(Control::Text), "nothing else has the keyboard");
        key(&mut app, Key::Escape);
        assert!(app.front.is_none() && app.middle.is_typing() && app.middle.unsaved().count() == 1);
        let _ = app.update(Message::Shortcut(Shortcut::Close, Reach::NotInTerminals));
        key(&mut app, Key::Enter);
        let Some(Command::Patch { id, path, .. }) = mailbox.take() else { panic!("it is saved") };
        assert_eq!(path, "/b.txt");
        hear(&mut app, Event::Answer(Answer::Patched { id, answer: Ok(Saved { size: 9, version: "v1".into() }) }));
        assert_eq!(app.middle.shown().map(|(_, tab)| tab.name()), Some("a.txt"));
        assert!(app.middle.is_typing());
        // The next start has what is left.
        let next = App::new(app.access.clone(), None, 1.0);
        assert_eq!(next.middle.shown().map(|(_, tab)| tab.path.as_str()), Some("/a.txt"));
    }

    #[test]
    fn what_is_offered_can_be_reached() {
        let (mut app, mailbox) = with_files("app-offer");
        typed(&mut app, "more ");
        let _ = app.update(Message::Shortcut(Shortcut::Save, Reach::NotInTerminals));
        let Some(Command::Patch { id, .. }) = mailbox.take() else { panic!("it is saved") };
        hear(&mut app, Event::Answer(Answer::Patched { id, answer: Err(NotSaved::Protected) }));
        app.focus = Some(Control::Home);
        key(&mut app, Key::Tab { back: true });
        assert_eq!(app.focus, Some(Control::NewTerminal));
        while app.focus != Some(Control::Act) {
            key(&mut app, Key::Tab { back: true });
            assert_ne!(app.focus, Some(Control::Home), "it was passed by");
        }
        key(&mut app, Key::Enter);
        let Some(Command::Patch { patch, .. }) = mailbox.take() else { panic!("it is saved") };
        assert!(patch.force && app.focus == Some(Control::Text));
    }

    /// What the machine is asked to change, with its number.
    fn change(mailbox: &Mailbox<Command>) -> (u64, Change, bool) {
        loop {
            match mailbox.take() {
                Some(Command::Change { id, machine, change, force }) => {
                    assert_eq!(machine, "d");
                    return (id, change, force);
                }
                Some(Command::List { .. } | Command::Read { .. }) => {}
                other => panic!("{other:?}"),
            }
        }
    }

    fn changed(app: &mut App, id: u64, answer: Result<(), NotChanged>) {
        hear(app, Event::Answer(Answer::Changed { id, answer }));
    }

    fn failed(why: &str) -> Result<(), NotChanged> {
        Err(NotChanged::Failed(why.into()))
    }

    fn choose(app: &mut App, label: &str) {
        let action = match app.front.as_ref().expect("something to choose from") {
            Front::Menu(menu) => menu.items.iter().find(|item| item.label == label && !item.is_off).map(|item| item.action.clone()),
            Front::Question(question) => question.answers.iter().find(|(it, ..)| it == label).map(|(.., action)| action.clone()),
        };
        let _ = app.update(Message::Choose(action.expect("it is offered")));
    }

    fn naming(app: &App) -> Option<&crate::files::Naming> {
        app.tree().and_then(Tree::naming)
    }

    #[test]
    fn a_new_file_opens_once_it_is_there() {
        let (mut app, mailbox) = with_files("app-new");
        let _ = app.update(Message::TreeMenu(Some("/srv".into()), Point::ORIGIN));
        choose(&mut app, "New File");
        assert_eq!((app.focus, app.middle.is_typing()), (Some(Control::Name), false));
        let _ = app.update(Message::Naming("notes.md".into()));
        let _ = app.update(Message::Named);
        let (id, asked, force) = change(&mailbox);
        assert_eq!((asked, force), (Change::NewFile { path: "/srv/notes.md".into() }, false));
        assert!(app.is_changing("d") && !app.is_changing("s"));
        changed(&mut app, id, Ok(()));
        assert!(!app.is_changing("d") && naming(&app).is_none());
        assert_eq!(app.middle.shown().map(|(_, tab)| tab.path.as_str()), Some("/srv/notes.md"));
        assert_eq!(app.focus, Some(Control::Text));
        // A folder doesn't open, and the tree has the keyboard again.
        let _ = app.update(Message::Press(Control::NewFolder));
        let _ = app.update(Message::Naming("data".into()));
        let _ = app.update(Message::Named);
        let (id, asked, _) = change(&mailbox);
        assert_eq!(asked, Change::NewFolder { path: "/data".into() });
        changed(&mut app, id, Ok(()));
        assert_eq!((app.focus, app.tree().and_then(Tree::selected).map(|(path, _)| path)), (Some(Control::Tree), Some("/data")));
    }

    #[test]
    fn a_name_is_kept_until_it_can_be_had() {
        let (mut app, mailbox) = with_files("app-name");
        let _ = app.update(Message::Press(Control::NewFile));
        let _ = app.update(Message::Naming("a.txt".into()));
        let _ = app.update(Message::Named);
        assert!(app.changes.is_empty() && naming(&app).is_some_and(|it| it.problem.is_some()));
        let _ = app.update(Message::Naming("c.txt".into()));
        let _ = app.update(Message::Named);
        let (id, ..) = change(&mailbox);
        changed(&mut app, id, failed("no space"));
        assert_eq!((app.focus, naming(&app).and_then(|it| it.problem.as_deref())), (Some(Control::Name), Some("no space")));
        // Left like that, it is given up.
        let _ = app.update(Message::Entry("/srv".into()));
        assert!(naming(&app).is_none() && app.changes.is_empty());
        let _ = app.update(Message::Press(Control::NewFile));
        key(&mut app, Key::Escape);
        assert_eq!((naming(&app), app.focus), (None, Some(Control::Tree)));
    }

    #[test]
    fn the_path_is_left_out_of_a_reason() {
        for (why, is) in [
            ("rename /etc/a /etc/b: permission denied", "permission denied"),
            ("/b: permission denied", "/b: permission denied"),
            ("The machine isn't connected", "The machine isn't connected"),
        ] {
            assert_eq!(bare(why, "/etc/a"), is);
        }
    }

    #[test]
    fn leaving_the_name_is_enough() {
        let (mut app, mailbox) = with_files("app-leave");
        let shown = |app: &App| app.middle.shown().map(|(_, tab)| tab.path.clone());
        for (name, answer) in [("c", Ok(())), ("e", failed("no space"))] {
            let _ = app.update(Message::Press(Control::NewFile));
            let _ = app.update(Message::Naming(name.into()));
            let _ = app.update(Message::InField(Control::Name, false));
            let (id, ..) = change(&mailbox);
            let is_made = answer.is_ok();
            changed(&mut app, id, answer);
            assert_eq!((naming(&app), app.focus, shown(&app).as_deref()), (None, None, Some("/b.txt")), "nobody is called back");
            assert_eq!(app.problem.as_deref().is_some_and(|it| it.contains("make e: no space")), !is_made);
        }
        // What can't be a name isn't asked for, and the next one begins empty.
        let _ = app.update(Message::Press(Control::NewFile));
        let _ = app.update(Message::Naming("a/b".into()));
        let _ = app.update(Message::Press(Control::NewFolder));
        assert!(app.changes.is_empty() && app.problem.is_some());
        assert_eq!(naming(&app).map(|it| (it.typed.as_str(), it.kind)), Some(("", Kind::Dir)));
        // On another machine, too.
        let _ = app.update(Message::Naming("f".into()));
        let _ = app.update(Message::Machine("s".into()));
        assert_eq!(change(&mailbox).1, Change::NewFolder { path: "/f".into() });
    }

    #[test]
    fn a_protected_place_is_asked_about() {
        let (mut app, mailbox) = with_files("app-protected");
        let _ = app.update(Message::TreeMenu(Some("/b.txt".into()), Point::ORIGIN));
        choose(&mut app, "Rename");
        let _ = app.update(Message::Naming("c.txt".into()));
        let _ = app.update(Message::Named);
        let (id, ..) = change(&mailbox);
        changed(&mut app, id, Err(NotChanged::Protected));
        key(&mut app, Key::Enter);
        assert!(app.front.is_none() && app.changes.is_empty(), "Enter alone doesn't do it");
        assert_eq!(app.focus, Some(Control::Name), "another name may do");
        let _ = app.update(Message::Named);
        let (id, ..) = change(&mailbox);
        changed(&mut app, id, Err(NotChanged::Protected));
        choose(&mut app, "Rename anyway");
        let (id, asked, force) = change(&mailbox);
        assert_eq!((asked, force), (Change::Rename { from: "/b.txt".into(), to: "/c.txt".into() }, true));
        assert!(naming(&app).is_some_and(|it| it.is_asked));
        changed(&mut app, id, Ok(()));
        assert_eq!(naming(&app), None);
        assert_eq!(app.middle.shown().map(|(_, tab)| tab.path.as_str()), Some("/c.txt"), "the open file has the new name");
        // Something else has to be answered first.
        let _ = app.update(Message::Choose(Action::Change { machine: "d".into(), change: Change::Delete { path: "/a.txt".into() }, force: false }));
        let _ = app.update(Message::TreeMenu(None, Point::ORIGIN));
        let (id, ..) = change(&mailbox);
        changed(&mut app, id, Err(NotChanged::Protected));
        assert!(matches!(app.front, Some(Front::Menu(_))) && app.problem.as_deref().is_some_and(|it| it.contains("protects")));
    }

    #[test]
    fn deleting_asks_first() {
        let (mut app, mailbox) = with_files("app-delete");
        typed(&mut app, "more ");
        app.focus = Some(Control::Tree);
        let _ = app.update(Message::Entry("/b.txt".into()));
        app.focus = Some(Control::Tree);
        let _ = app.update(Message::Released);
        key(&mut app, Key::Delete);
        let Some(Front::Question(question)) = &app.front else { panic!("a question") };
        assert!(question.says.contains("haven't saved"), "{}", question.says);
        key(&mut app, Key::Enter);
        assert!(app.changes.is_empty(), "Enter alone doesn't do it");
        key(&mut app, Key::Delete);
        key(&mut app, Key::Towards(Towards::In));
        key(&mut app, Key::Enter);
        let (id, asked, _) = change(&mailbox);
        assert_eq!(asked, Change::Delete { path: "/b.txt".into() });
        changed(&mut app, id, Ok(()));
        assert_eq!(app.middle.shown().map(|(_, tab)| tab.path.as_str()), Some("/a.txt"));
        assert_eq!(app.tree().and_then(Tree::selected).map(|(path, _)| path), Some("/a.txt"));
        key(&mut app, Key::Delete);
        choose(&mut app, "Delete");
        let (id, ..) = change(&mailbox);
        changed(&mut app, id, failed("it is busy"));
        assert!(app.problem.as_deref() == Some("Can't delete a.txt: it is busy") && app.middle.shown().is_some());
    }

    #[test]
    fn the_keyboard_has_a_menu_in_the_tree() {
        let (mut app, _mailbox) = with_files("app-menu");
        app.focus = Some(Control::Tree);
        let place = Rectangle { x: 220.0, y: 100.0, width: 200.0, height: 300.0 };
        let _ = app.update(Message::KeyMenu(place));
        let Some(Front::Menu(menu)) = &app.front else { panic!("a menu") };
        assert_eq!((menu.at.y, menu.chosen), (100.0 + 3.0 * ROW, Some(0)), "below what is selected");
        assert_eq!(menu.items.iter().map(|item| item.label.as_str()).collect::<Vec<_>>(), ["Open", "Rename", "Delete"]);
        key(&mut app, Key::Towards(Towards::Down));
        key(&mut app, Key::Enter);
        assert_eq!(naming(&app).map(|it| it.typed.as_str()), Some("b.txt"));
        // Nothing can be changed on a machine that is away.
        key(&mut app, Key::Escape);
        hear(&mut app, Event::State(State::Lost("gone".into())));
        let _ = app.update(Message::KeyMenu(place));
        let Some(Front::Menu(menu)) = &app.front else { panic!("a menu") };
        assert_eq!(menu.items.iter().map(|item| item.is_off).collect::<Vec<_>>(), [false, true, true]);
        key(&mut app, Key::Escape);
        key(&mut app, Key::Rename);
        key(&mut app, Key::Delete);
        assert!(naming(&app).is_none() && app.front.is_none());
    }

    #[test]
    fn a_field_for_a_name_is_always_drawn() {
        let (mut app, _mailbox) = app("app-drawn");
        connected(&mut app);
        let _ = app.update(Message::Machine("d".into()));
        let names: Vec<String> = (0..500).map(|i| format!("{i:03}")).collect();
        listed(&mut app, "/", &names.iter().map(String::as_str).collect::<Vec<_>>());
        app.height.set(10.0 * ROW);
        let _ = app.update(Message::Scrolled(300.0 * ROW));
        let _ = app.update(Message::Press(Control::NewFile));
        assert!(app.top == 0.0 && app.drawn(501, 10.0 * ROW).contains(&0));
        key(&mut app, Key::Escape);
        let _ = app.update(Message::TreeMenu(Some("/001".into()), Point::ORIGIN));
        key(&mut app, Key::Escape);
        key(&mut app, Key::Towards(Towards::Last));
        key(&mut app, Key::Rename);
        assert_eq!((app.top, app.drawn(500, 10.0 * ROW).end), (490.0 * ROW, 500));
    }
}

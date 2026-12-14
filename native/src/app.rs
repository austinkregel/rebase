//! What the window knows, and what each message changes. `view.rs` only draws it. What has to do
//! with projects is in `app/projects.rs`, what the command palette lists in `app/commands.rs`, and
//! the settings in `app/settings.rs`.

mod commands;
mod projects;
mod settings;

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::time::Instant;

use iced::advanced::widget::Id;
use iced::widget::operation::{self, AbsoluteOffset, RelativeOffset};
use iced::{Point, Rectangle, Subscription, Task, clipboard, event};
use sunday_kit::account::Access;
use sunday_kit::battery;
use sunday_kit::console;
use sunday_kit::terminal::{self, Wish};
use sunday_kit::unsaved::Teller;

use crate::around::{self, Scroll, place_of};
use crate::connection::{self, Answer, Change, Command, Event, Handle, NotChanged, State};
use crate::files::{Kind, Named, Of, Place, Towards, Tree};
use crate::front::{self, Action, Front, Item, Menu, Question};
use crate::git::{self, Git};
use crate::input::{self, Key, Reach, Shortcut};
use crate::layout::{Layout, Part, Side};
use crate::look;
use crate::machines::Machines;
use crate::middle::{self, Middle, Out};
use crate::notifications::{self, Level, Notifications};
use crate::paint;
use crate::panes::{Pane, TabId};
use crate::paths;
use crate::projects::{Does, Projects};
use crate::settings::{Setting, Settings};
use crate::tabs::{Act, Notice};
use crate::terminals::{self, Start};

pub use projects::{Edit, Line};
pub use settings::{Change as SettingChange, FORM, THEMES, row as setting_row};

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
/// The field in the palette, and its list.
pub const PALETTE: &str = "palette";
pub const COMMANDS: &str = "commands";
/// The list behind the bell.
pub const NOTIFICATIONS: &str = "notifications";
/// The fields for a project's name, and for a folder of it.
pub const PROJECT: &str = "project";
pub const FOLDER: &str = "folder";
/// The field for a colour of one's own.
pub const ACCENT: &str = "accent";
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
    /// What the column with the files is about.
    Part(Part),
    /// The fields and buttons for what is typed for a project.
    ProjectName,
    ProjectFolder,
    SaveProject,
    CancelProject,
    NewProject,
    RenameProject,
    /// Out of the project that is open: beside its name, and in the line at the bottom.
    LeaveProject,
    Project,
    /// Asks git again.
    Git,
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
    /// The notifications.
    Bell,
    /// In the form with the settings.
    Setting(Setting),
    /// The field for what is looked for in a terminal.
    Find,
    /// The field in a question that is in front of the window, and that of the palette.
    Answer,
    Palette,
}

impl Control {
    /// The widget that is typed into, if it is one.
    fn field(self) -> Option<&'static str> {
        Some(match self {
            Control::Search => SEARCH,
            Control::Path => PATH,
            Control::Name => NAME,
            Control::Find => FIND,
            Control::Answer => ANSWER,
            Control::Palette => PALETTE,
            Control::ProjectName => PROJECT,
            Control::ProjectFolder => FOLDER,
            Control::Setting(Setting::OwnAccent) => ACCENT,
            _ => return None,
        })
    }

    /// Whether what is in the field is there to be replaced.
    fn is_selected_at_first(self) -> bool {
        !matches!(self, Control::Search | Control::Path)
    }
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
    /// What is typed in the palette.
    Wanted(String),
    /// A button.
    Press(Control),
    Machine(String),
    /// A line of a tree.
    Entry(Of, String),
    /// What can be done with it, or beside all lines. The place is where the pointer is.
    TreeMenu(Option<(Of, String)>, Point),
    /// A project in the list, by its id. Twice opens it.
    Project(String),
    /// Shows its folders there, or no longer.
    Unfold(String),
    ProjectMenu(String, Point),
    /// What is typed for one: its name, or a folder. Enter takes it.
    ProjectName(String),
    ProjectFolder(String),
    ProjectTyped,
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
    Notification(notifications::Message),
    Setting(SettingChange),
    /// Sunday's, which every program on it shows.
    Battery(battery::News),
    CloseBattery,
}

pub struct App {
    /// Sunday wants to know what would be lost if it closed Rebase.
    teller: Option<Teller>,
    /// Pixels of the screen to one of the design's, before anything is set.
    device_scale: f32,
    pub settings: Settings,
    /// The scale that the pointer is choosing.
    scaling: Option<u8>,
    /// What is typed for the accent. Enter was pressed on one that isn't a colour.
    pub accent: Option<String>,
    is_bad_accent: bool,
    pub access: Access,
    handle: Option<Handle>,
    pub state: State,
    pub machines: Machines,
    /// The machines that answer now.
    there: BTreeSet<String>,
    /// For each machine that was looked at, and for each project.
    trees: BTreeMap<Of, Tree>,
    pub projects: Projects,
    /// What is typed for a project.
    pub edit: Option<Edit>,
    /// The project that was pressed last, and when.
    pressed: Option<(String, Instant)>,
    pub layout: Layout,
    pub middle: Middle,
    pub git: Git,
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
    /// Enter was pressed on a path that isn't one.
    is_bad_path: bool,
    pub notifications: Notifications,
    pub battery: battery::Shown,
}

struct Asked {
    of: Of,
    machine: String,
    change: Change,
    force: bool,
}

impl App {
    pub fn new(access: Access, teller: Option<Teller>, scale: f32) -> App {
        let (mut layout, no_layout) = Layout::load(&access.state_directory);
        let (projects, no_projects) = Projects::load(&access.state_directory);
        let (settings, no_settings) = Settings::load(&access.state_directory);
        // Before the first text is opened, which is drawn with them.
        paint::with(settings);
        let is_there = |id: &String| projects.get(id).is_some();
        layout.chosen.take_if(|id| !is_there(id));
        if !layout.project.as_ref().is_some_and(is_there) {
            layout.open_project(None);
            if layout.part == Part::Project {
                layout.part = Part::Projects;
            }
        }
        let mut tabs = vec![(None, std::mem::take(&mut layout.tabs))];
        for id in projects.all().iter().map(|it| &it.id) {
            tabs.extend(layout.work.get_mut(id).map(|work| (Some(id.clone()), std::mem::take(&mut work.tabs))));
        }
        let middle = Middle::load(tabs, layout.project.clone());
        let mut app = App {
            teller,
            device_scale: scale,
            settings,
            scaling: None,
            accent: None,
            is_bad_accent: false,
            access,
            handle: None,
            state: State::Connecting,
            machines: Machines::default(),
            there: BTreeSet::new(),
            trees: BTreeMap::new(),
            projects,
            edit: None,
            pressed: None,
            layout,
            middle,
            git: Git::default(),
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
            is_bad_path: false,
            notifications: Notifications::default(),
            battery: battery::Shown::default(),
        };
        for (title, why) in [("The last layout can't be read", no_layout), ("Your projects can't be read", no_projects), ("Your settings can't be read", no_settings)] {
            if let Some(why) = why {
                app.tell(Level::Error, title, why, "Rebase");
            }
        }
        for (machine, place) in &app.layout.places {
            app.trees.insert(Of::Machine(machine.clone()), Tree::new(place.clone()));
        }
        for project in app.projects.all() {
            let open = app.layout.work.get(&project.id).map(|work| work.open.clone()).unwrap_or_default();
            app.trees.insert(Of::Project(project.id.clone()), Tree::with(project.folders.clone(), open));
        }
        app
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let ticks = self.notifications.is_counting().then(|| iced::time::every(notifications::TICK).map(|now| Message::Notification(notifications::Message::Tick(now))));
        let all = [Subscription::run_with(self.access.clone(), connection::start).map(Message::Connection), event::listen_with(input::read)];
        // Only Sunday knows when it will switch the device off.
        let battery = std::env::var_os("SUNDAY_RUN").map(|_| Subscription::run(battery::start).map(Message::Battery));
        Subscription::batch(all.into_iter().chain(ticks).chain(battery))
    }

    /// Shows something that happened, and keeps it.
    fn tell(&mut self, level: Level, title: impl Into<String>, body: impl Into<String>, source: &'static str) {
        self.notifications.tell(level, title.into(), body.into(), source);
        if matches!(self.front, Some(Front::Notifications(_))) {
            // It shows there.
            self.notifications.read();
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        // What is typed, for what.
        let naming = |app: &App| (app.tree().and_then(Tree::naming).map(|naming| naming.named.clone()), app.edit.as_ref().map(Edit::of));
        let mut keyboard = self.keyboard();
        let named = naming(self);
        let shown = self.showing();
        let focus = self.focus;
        let mut line = self.line_in_view();
        let mut task = Task::none();
        match message {
            Message::Connection(event) => self.hear(event),
            Message::Battery(news) => self.battery.hear(news.notice),
            Message::CloseBattery => self.battery.close(),
            Message::Key(key) => {
                // It does what it does here as well.
                if key == Key::Escape {
                    self.battery.close();
                }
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
            Message::Wanted(typed) => {
                if let Some(Front::Palette(palette)) = &mut self.front {
                    palette.typed(typed);
                    task = around::scroll(COMMANDS, Scroll::Start);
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
            Message::Entry(of, path) => {
                self.focus = Some(Control::Tree);
                self.choose_tree(&of);
                self.open(&path);
                // It is where the pointer is, so there is nothing to scroll to.
                line = self.line_in_view();
            }
            Message::TreeMenu(at_line, at) => {
                self.focus = Some(Control::Tree);
                if let Some((of, path)) = &at_line {
                    self.choose_tree(of);
                    self.change_tree(|tree| tree.select(path));
                    line = self.line_in_view();
                }
                let items = match &at_line {
                    None if self.layout.part == Part::Projects => Some(self.projects_menu()),
                    path => self.tree_menu(path.as_ref().map(|(_, path)| path.as_str())),
                };
                self.front = items.map(|items| Front::Menu(Menu::new(at, items)));
            }
            Message::Project(id) => {
                self.press_project(id);
                line = self.line_in_view();
            }
            Message::Unfold(id) => {
                self.focus = Some(Control::Tree);
                self.unfold(&id, !self.is_unfolded(&id));
                line = self.line_in_view();
            }
            Message::ProjectMenu(id, at) => {
                self.focus = Some(Control::Tree);
                self.choose_project(&id);
                line = self.line_in_view();
                self.front = self.project_menu(&id).map(|items| Front::Menu(Menu::new(at, items)));
            }
            Message::ProjectName(name) => self.typed_for_project(Control::ProjectName, name),
            Message::ProjectFolder(folder) => self.typed_for_project(Control::ProjectFolder, folder),
            Message::ProjectTyped => self.take_edit(),
            Message::KeyMenu(tree) => self.key_menu(tree),
            Message::Naming(name) => self.change_tree(|tree| tree.typed(name)),
            Message::Named => {
                if let Some(of) = self.of() {
                    self.named(of);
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
                let field = self.keyboard().and_then(Control::field);
                let is_drawn = |app: &App| {
                    let lines = app.lines();
                    let at = lines.iter().position(|line| app.is_field(line))?;
                    Some(app.drawn(&lines, app.height.get()).contains(&at))
                };
                let was_drawn = is_drawn(self);
                self.top = top;
                if let (Some(field), Some(false), Some(true)) = (field, was_drawn, is_drawn(self)) {
                    // A field that isn't drawn forgets that it had the keyboard.
                    task = operation::focus(field);
                }
            }
            Message::Clicked => {
                self.by_key = false;
                let fields = [Control::Search, Control::Path, Control::Name, Control::Find, Control::ProjectName, Control::ProjectFolder, Control::Setting(Setting::OwnAccent)];
                let ask = |control: Control| operation::is_focused(control.field().expect("it is a field")).map(move |yes| Message::InField(control, yes));
                task = match self.keyboard() {
                    // A question keeps the keyboard in its field.
                    Some(Control::Answer) => operation::focus(ANSWER),
                    Some(Control::Palette) => operation::focus(PALETTE),
                    _ => Task::batch(fields.map(ask)),
                };
            }
            Message::Released => task = self.middle.update(middle::Message::LetGo).map(Message::Middle),
            Message::InField(control, true) => {
                self.focus = Some(control);
                // The field itself already knows.
                keyboard = self.keyboard();
            }
            Message::InField(control, false) => self.focus = self.focus.filter(|focus| *focus != control),
            Message::HomeShown(Ok(())) => {}
            Message::HomeShown(Err(why)) => self.tell(Level::Error, "Can't show Home", why, "Sunday"),
            Message::Notification(message) => self.notifications.update(message),
            Message::Setting(change) => self.change_setting(change),
        }
        let settled = self.settle();
        self.ask_git();
        self.leave();
        if let Some(teller) = &mut self.teller {
            teller.tell(self.middle.unsaved().map(|tab| tab.name().to_owned()).collect());
        }
        let mut scroll = Task::none();
        if self.showing() != shown {
            self.top = 0.0;
            self.typed = None;
            (line, scroll) = (None, operation::scroll_to(TREE, AbsoluteOffset { x: 0.0, y: 0.0 }));
        }
        let now = self.line_in_view();
        if now != line {
            scroll = scroll.chain(self.scroll_to(now));
        }
        scroll = scroll.chain(self.show_setting(focus));
        let fields = match self.keyboard() {
            now if now == keyboard && naming(self) == named => Task::none(),
            now => match now.and_then(|it| Some((it, it.field()?))) {
                // Also in a list that is drawn for the first time with it.
                Some((control, field)) if control.is_selected_at_first() => Task::batch([operation::focus(field), operation::select_all(field)]),
                Some((_, field)) => operation::focus(field),
                // Focusing what isn't a widget takes the keyboard away from the fields.
                None => operation::focus("nothing"),
            },
        };
        // The field that had the keyboard loses it first: what was done can give it to one that only
        // the editor knows, as the one for what to find.
        fields.chain(Task::batch([task, settled, scroll]))
    }

    /// What is in the column with the files. Another thing begins at its top.
    fn showing(&self) -> (Part, Option<String>) {
        let of = match self.layout.part {
            Part::Files => &self.layout.machine,
            Part::Projects | Part::Settings => &None,
            Part::Project => &self.layout.project,
        };
        (self.layout.part, of.clone())
    }

    /// What has the keyboard. Nothing in the window does while something is in front of it.
    fn keyboard(&self) -> Option<Control> {
        match &self.front {
            None => self.focus,
            Some(Front::Question(question)) if question.field.is_some() => Some(Control::Answer),
            Some(Front::Palette(_)) => Some(Control::Palette),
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
                Out::Tell(level, title, body, source) => self.tell(level, title, body, source),
                Out::Changed => is_changed = true,
                Out::Touched(machine) => self.git.is_old(&machine),
            }
        }
        if is_changed {
            self.save();
        }
        if self.focus == Some(Control::Name) && self.tree().and_then(Tree::naming).is_none() {
            self.focus = Some(Control::Tree);
        }
        self.settle_edit();
        self.settle_settings();
        if self.focus == Some(Control::Act) && self.offer().is_none() {
            self.focus = Some(Control::Text);
        }
        if self.focus == Some(Control::Git) && !self.has_git() {
            self.focus = Some(Control::Home);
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
            self.tell(Level::Warning, "The terminal goes on", middle::NOT_ENDED, "Terminal");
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
            self.tell(Level::Error, "Can't open a terminal", why, "Terminal");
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
        let typing = self.of().filter(|_| self.focus == Some(Control::Name));
        let left = self.trees.iter().filter(|(of, tree)| Some(*of) != typing.as_ref() && tree.naming().is_some_and(|naming| !naming.is_asked));
        for of in left.map(|(of, _)| of.clone()).collect::<Vec<_>>() {
            let naming = |app: &App| app.trees[&of].naming().and_then(|naming| naming.problem.clone());
            if naming(self).is_none() {
                self.named(of.clone());
                if let Some(why) = naming(self) {
                    let is_rename = self.trees[&of].naming().is_some_and(|naming| matches!(naming.named, Named::Rename { .. }));
                    self.tell(Level::Error, if is_rename { "Not renamed" } else { "Not made" }, why, "Files");
                }
            }
            let tree = self.trees.get_mut(&of).expect("it is there");
            if tree.naming().is_some_and(|naming| !naming.is_asked) {
                tree.stop_naming();
            }
        }
        self.leave_edit();
        if self.focus != Some(Control::Path) {
            (self.typed, self.is_bad_path) = (None, false);
        }
    }

    /// Whether what was typed isn't a path.
    pub fn is_no_path(&self) -> bool {
        self.is_bad_path && self.typed.as_deref().is_some_and(|typed| paths::tidy(typed).is_none())
    }

    fn hear(&mut self, event: Event) {
        match event {
            Event::Ready(handle) => self.handle = Some(handle),
            Event::State(state) => {
                if state != State::Connected {
                    self.there.clear();
                }
                match (&self.state, &state) {
                    // Why is in the line above the middle.
                    (State::Connected, State::Lost(_)) => self.tell(Level::Warning, "Connection lost", "The connection to the server dropped. Reconnecting…", "Connection"),
                    (State::Connecting | State::Lost(_) | State::SignedOut, State::Connected) => self.tell(Level::Success, "Connected", "", "Connection"),
                    _ => {}
                }
                self.state = state;
            }
            Event::Machines(machines) => {
                self.machines.set(machines);
                let there: BTreeSet<String> = self.machines.found("").iter().filter(|it| it.connected).map(|it| it.id().to_owned()).collect();
                let back: BTreeSet<String> = there.difference(&self.there).cloned().collect();
                self.find_moved_projects();
                // Whatever happened to the files while it was away isn't known.
                back.iter().for_each(|machine| self.trees_on(machine).for_each(Tree::read_again));
                self.middle.are_back(&back);
                back.iter().for_each(|machine| self.git.is_old(machine));
                self.there = there;
            }
            Event::Report(machine, report) => self.machines.report(machine, report),
            Event::Alerts(machine, alerts) => self.machines.alert(machine, alerts),
            // What is known stays on the screen, and it is read again when the machine is back.
            Event::Answer(Answer::Listed { machine, answer: Err(_), .. }) if !self.there.contains(&machine) => {}
            Event::Answer(Answer::Listed { machine, path, answer }) => {
                // It can be in several.
                self.trees_on(&machine).for_each(|tree| tree.received(&path, answer.clone()));
            }
            Event::Answer(Answer::Changed { id, answer }) => {
                let asked = self.changes.remove(&id).expect("a change is answered once");
                self.changed(asked, answer);
            }
            Event::Answer(Answer::Git(place, said)) => self.git.hear(&place, said, self.there.contains(&place.machine)),
            Event::Answer(answer) => self.middle.hear(answer),
        }
        self.ask();
    }

    /// Asks for what the trees have to show and isn't there.
    fn ask(&mut self) {
        let Some(handle) = &self.handle else { return };
        for of in self.shown_trees() {
            let Some(machine) = self.machine_of(&of).filter(|it| self.there.contains(*it)).map(str::to_owned) else { continue };
            for path in self.trees.get_mut(&of).map(Tree::wanted).unwrap_or_default() {
                handle.send(Command::List { machine: machine.clone(), path });
            }
        }
    }

    /// The folder that git is asked about: the first one of the project that is open, or else of
    /// what the column shows.
    fn git_place(&self) -> Option<git::Place> {
        let of = self.layout.project.clone().map(Of::Project).or_else(|| self.of()).or_else(|| self.layout.machine.clone().map(Of::Machine))?;
        let folder = match &of {
            Of::Machine(_) => self.trees.get(&of)?.root()?,
            Of::Project(id) => self.projects.get(id)?.folders.first()?,
        };
        Some(git::Place { machine: self.machine_of(&of)?.to_owned(), folder: folder.to_owned() })
    }

    fn ask_git(&mut self) {
        let place = self.git_place();
        let is_there = place.as_ref().is_some_and(|place| self.answers(&place.machine));
        if let (Some(handle), Some(place)) = (&self.handle, self.git.look(place, is_there)) {
            handle.send(Command::Git(place));
        }
    }

    /// Whether the line at the bottom has something about git.
    pub fn has_git(&self) -> bool {
        !matches!(self.git.said(), None | Some(Ok(None)))
    }

    /// The tree that the keyboard and the menus are about.
    pub fn of(&self) -> Option<Of> {
        match self.layout.part {
            Part::Files => self.layout.machine.clone().map(Of::Machine),
            Part::Projects => self.layout.chosen.clone().map(Of::Project),
            Part::Project => self.layout.project.clone().map(Of::Project),
            Part::Settings => None,
        }
    }

    pub fn machine_of<'a>(&'a self, of: &'a Of) -> Option<&'a str> {
        match of {
            Of::Machine(id) => Some(id),
            Of::Project(id) => self.projects.get(id).map(|it| it.machine.as_str()),
        }
    }

    /// Every tree with files of this machine.
    fn trees_on(&mut self, machine: &str) -> impl Iterator<Item = &mut Tree> {
        let projects = &self.projects;
        self.trees.iter_mut().filter_map(move |(of, tree)| {
            let is_it = match of {
                Of::Machine(id) => id == machine,
                Of::Project(id) => projects.get(id).is_some_and(|it| it.machine == machine),
            };
            is_it.then_some(tree)
        })
    }

    /// The machine that was chosen, or that of the project that the column shows.
    pub fn machine(&self) -> Option<&str> {
        let project = match self.layout.part {
            Part::Files => None,
            Part::Projects => self.layout.chosen.as_ref(),
            Part::Project | Part::Settings => self.layout.project.as_ref(),
        };
        project.and_then(|id| self.projects.get(id)).map(|it| it.machine.as_str()).or(self.layout.machine.as_deref())
    }

    pub fn tree(&self) -> Option<&Tree> {
        self.trees.get(&self.of()?)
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

    /// Shows the files of a machine.
    fn choose(&mut self, id: &str) {
        if !self.choose_machine(id) {
            return;
        }
        self.at = Some(id.to_owned());
        self.layout.part = Part::Files;
        self.ask();
        self.save();
    }

    /// The machine for whatever comes next, if it is one of the account.
    fn choose_machine(&mut self, id: &str) -> bool {
        let Some(machine) = self.machines.get(id) else { return false };
        let start = paths::start(&machine.platform);
        self.trees.entry(Of::Machine(id.to_owned())).or_insert_with(|| Tree::new(Place { root: start.to_owned(), ..Place::default() }));
        self.layout.machine = Some(id.to_owned());
        true
    }

    fn change_tree(&mut self, change: impl FnOnce(&mut Tree)) {
        let Some(tree) = self.of().and_then(|of| self.trees.get_mut(&of)) else { return };
        let before = (tree.root().map(str::to_owned), tree.open.clone());
        change(tree);
        let is_other = (tree.root(), &tree.open) != (before.0.as_deref(), &before.1);
        self.ask();
        if is_other {
            self.save();
        }
    }

    /// Opens a file of the tree, or opens or closes a folder.
    fn open(&mut self, path: &str) {
        self.change_tree(|tree| tree.press(path));
        let is_file = self.tree().and_then(Tree::selected).is_some_and(|(_, entry)| entry.kind == Kind::File);
        if let Some(machine) = self.machine().filter(|_| is_file).map(str::to_owned) {
            self.middle.open(&machine, path);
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
            let root = tree.root()?;
            let mut items = new(root).to_vec();
            items.push(terminal(root));
            items.extend(self.folder_menu(machine, root));
            return Some(items);
        };
        if let (None, Some(Of::Project(id))) = (tree.entry(path), self.of()) {
            let does = Does::Remove { id, folder: path.to_owned() };
            let mut items = new(path).to_vec();
            items.push(terminal(path));
            items.push(Item::new("Read Again", Action::ReadAgain(path.to_owned())).off_if(is_off));
            items.push(Item::new("Remove from Project", Action::Project(does)).starting().dangerous());
            return Some(items);
        }
        let kind = tree.entry(path)?.kind;
        let is_folder = kind == Kind::Dir;
        let mut items = match kind {
            Kind::Dir => {
                let mut items = new(path).to_vec();
                items.push(terminal(path));
                items.extend(self.folder_menu(machine, path));
                items
            }
            Kind::File => vec![Item::new("Open", Action::Open(path.to_owned()))],
        };
        items.push(Item::new("Rename", Action::Name(Named::Rename { path: path.to_owned() })).off_if(is_off).starting_if(is_folder));
        items.push(Item::new("Delete", Action::Delete(path.to_owned())).off_if(is_off).starting().dangerous());
        Some(items)
    }

    /// Shows the menu below what the keyboard is on.
    fn key_menu(&mut self, place: Rectangle) {
        if self.focus != Some(Control::Tree) {
            return;
        }
        let lines = self.lines();
        let below = lines.iter().position(|line| line.is_selected()).map_or(0.0, |at| height(&lines[..=at]) - self.top).clamp(0.0, place.height);
        const IN: f32 = 24.0;
        let at = Point::new(place.x + IN, place.y + below);
        let items = match self.chosen_row() {
            Some(id) => self.project_menu(&id),
            None if self.layout.part == Part::Projects && self.tree().is_none() => Some(self.projects_menu()),
            None => self.tree_menu(self.tree().and_then(Tree::selected_path)),
        };
        self.front = items.map(|items| {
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
    fn named(&mut self, of: Of) {
        if let (Some(change), Some(machine)) = (self.trees.get_mut(&of).and_then(Tree::named), self.machine_of(&of).map(str::to_owned)) {
            self.change(of, machine, change, false);
        }
    }

    fn change(&mut self, of: Of, machine: String, change: Change, force: bool) {
        if let Some(tree) = self.trees.get_mut(&of) {
            tree.is_asked_again(&change);
        }
        self.asked += 1;
        let command = Command::Change { id: self.asked, machine: machine.clone(), change: change.clone(), force };
        self.handle.as_ref().expect("there was a connection, or there would be no files to change").send(command);
        self.changes.insert(self.asked, Asked { of, machine, change, force });
    }

    /// Whether a machine was asked to change files and hasn't answered.
    pub fn is_changing(&self, machine: &str) -> bool {
        self.changes.values().any(|asked| asked.machine == machine)
    }

    /// Takes what came of a change.
    fn changed(&mut self, Asked { of, machine, change, force }: Asked, answer: Result<(), NotChanged>) {
        // The project whose tree it was can be deleted meanwhile.
        let is_named = self.trees.get(&of).is_some_and(|tree| tree.is_naming(&change));
        // Whoever has gone on to something else isn't called back.
        let is_waiting = is_named && self.of().as_ref() == Some(&of) && self.focus == Some(Control::Name);
        let stop_naming = |app: &mut App| {
            if let Some(tree) = app.trees.get_mut(&of).filter(|_| is_named) {
                tree.stop_naming();
            }
        };
        match answer {
            Ok(()) => {
                self.git.is_old(&machine);
                self.trees_on(&machine).for_each(|tree| tree.changed(&change));
                stop_naming(self);
                match &change {
                    Change::NewFile { path } | Change::NewFolder { path } => {
                        if let Some(tree) = self.trees.get_mut(&of).filter(|_| is_waiting) {
                            tree.select(path);
                        }
                    }
                    Change::Rename { from, to } => {
                        self.middle.renamed(&machine, from, to);
                        if self.projects.renamed(&machine, from, to) {
                            self.save_projects();
                        }
                    }
                    Change::Delete { path } => self.middle.deleted(&machine, path),
                }
                if let (Change::NewFile { path }, true) = (&change, is_waiting) {
                    self.middle.open(&machine, path);
                }
                self.save();
            }
            Err(NotChanged::Protected) if !force && self.front.is_none() => {
                if let Some(tree) = self.trees.get_mut(&of) {
                    tree.not_named("This place is protected".into());
                }
                self.front = Some(Front::Question(self.ask_again(of, machine, change)));
            }
            Err(why) => {
                let why = match why {
                    NotChanged::Protected => "The machine protects this place".to_owned(),
                    NotChanged::Failed(why) => bare(&why, change.path()).to_owned(),
                };
                // A part of it can have been done.
                self.trees_on(&machine).for_each(|tree| tree.read_around(change.path()));
                if is_waiting {
                    self.trees.get_mut(&of).expect("the name is in it").not_named(why);
                    return;
                }
                stop_naming(self);
                let does = match &change {
                    Change::NewFile { .. } | Change::NewFolder { .. } => "make",
                    Change::Rename { .. } => "rename",
                    Change::Delete { .. } => "delete",
                };
                self.tell(Level::Error, format!("Can't {does} {}", paths::name(change.path())), why, "Files");
            }
        }
    }

    /// A machine wants to be asked twice about some places.
    fn ask_again(&self, of: Of, machine: String, change: Change) -> Question {
        let (does, again) = match &change {
            Change::NewFile { .. } => ("make this file", "Make it anyway"),
            Change::NewFolder { .. } => ("make this folder", "Make it anyway"),
            Change::Rename { .. } => ("rename this", "Rename anyway"),
            Change::Delete { .. } => ("delete this", "Delete anyway"),
        };
        let name = self.machines.get(&machine).map_or("the machine", |machine| machine.name());
        let says = format!("The system needs the folder of {}, so a mistake there can break {name}.\n\nDo you want to {does} all the same?", change.path());
        Question::dangerous("This place is protected".into(), says, again, Action::Change { of, machine, change, force: true })
    }

    fn ask_to_delete(&mut self, path: String) {
        let (Some(of), Some(machine), Some(entry)) = (self.of(), self.machine(), self.tree().and_then(|tree| tree.entry(&path))) else { return };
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
        let action = Action::Change { of, machine: machine.to_owned(), change: Change::Delete { path }, force: false };
        self.front = Some(Front::Question(Question::dangerous(format!("Delete {what}"), says, "Delete", action)));
    }

    fn save(&mut self) {
        self.layout.tabs = self.middle.save(&None);
        for (of, tree) in &self.trees {
            match of {
                Of::Machine(id) => drop(self.layout.places.insert(id.clone(), tree.place().expect("a machine's tree has one folder"))),
                Of::Project(id) => {
                    let work = self.layout.work.entry(id.clone()).or_default();
                    (work.open, work.tabs) = (tree.open.clone(), self.middle.save(&Some(id.clone())));
                }
            }
        }
        if let Err(why) = self.layout.save(&self.access.state_directory) {
            log::error!("the layout can't be saved: {why}");
            self.tell(Level::Error, "What is open can't be remembered", why, "Rebase");
        }
        let sessions = self.middle.sessions();
        if self.kept.as_ref() != Some(&sessions) {
            if let Err(why) = terminal::keep(&self.access.state_directory, &sessions) {
                log::error!("{why}");
                self.tell(Level::Error, "The open terminals can't be remembered", why, "Rebase");
            }
            self.kept = Some(sessions);
        }
    }

    fn go(&mut self) {
        let Some(typed) = self.typed.take() else { return };
        match paths::tidy(&typed) {
            Some(path) => {
                self.is_bad_path = false;
                self.change_tree(|tree| tree.go(path));
            }
            None => {
                (self.typed, self.is_bad_path) = (Some(typed), true);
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
        if self.layout.is_open(Side::Files) {
            controls.extend(self.parts().map(Control::Part));
            match (self.layout.part, self.tree()) {
                (Part::Files, Some(tree)) => {
                    if tree.root().and_then(paths::parent).is_some() {
                        controls.push(Control::Up);
                    }
                    if self.is_there() {
                        controls.extend([Control::NewFile, Control::NewFolder]);
                    }
                    controls.extend([Control::Refresh, Control::Path, Control::Tree]);
                }
                (Part::Files, None) => {}
                (Part::Projects | Part::Project, _) => controls.extend(self.project_controls()),
                (Part::Settings, _) => controls.extend(Setting::all().map(Control::Setting)),
            }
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
        if self.layout.project.is_some() {
            controls.push(Control::Project);
        }
        if self.has_git() {
            controls.push(Control::Git);
        }
        controls.extend([Control::Bell, Control::Home]);
        controls
    }

    fn key(&mut self, key: Key) -> Task<Message> {
        if let Some(Front::Notifications(chosen)) = self.front {
            return self.key_in_notifications(key, chosen);
        }
        if let Some(front) = &mut self.front {
            match key {
                Key::Tab { back } => front.step(if back { Towards::Up } else { Towards::Down }),
                Key::Towards(towards) => front.step(towards),
                Key::Escape => self.front = None,
                Key::Enter => return front.chosen().map_or_else(Task::none, |action| self.act(action)),
                Key::Page { back } => {
                    if let Front::Palette(palette) = front {
                        palette.page(back);
                    }
                }
                Key::Menu | Key::Rename | Key::Delete => {}
            }
            if let Some(Front::Palette(palette)) = &self.front {
                let (top, height) = palette.row();
                return around::scroll(COMMANDS, Scroll::To { top, height });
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
                let from = match self.focus {
                    Some(Control::Name) => Some(Control::Tree),
                    Some(control) if self.is_in_list(control) => Some(Control::Tree),
                    focus => focus,
                };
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
                    if let Some(id) = self.chosen_row() {
                        self.open_project(&id);
                    } else if let Some(path) = self.tree().and_then(Tree::selected_path).map(str::to_owned) {
                        self.open(&path);
                    }
                }
                (Some(control), _) => return self.press(control),
                (None, _) => {}
            },
            Key::Towards(towards) => match self.focus {
                Some(Control::Tree) if self.layout.part == Part::Projects => self.step_projects(towards),
                Some(Control::Tree) => self.change_tree(|tree| tree.step(towards)),
                Some(Control::Machines) => return self.step_machines(towards),
                Some(Control::Text) => return self.middle.step(towards).map(Message::Middle),
                Some(Control::Setting(setting)) => self.step_setting(setting, towards),
                // From the field into what it found.
                Some(Control::Search) if towards == Towards::Down && self.machine_at().is_some() => self.focus = Some(Control::Machines),
                Some(Control::Find) if matches!(towards, Towards::Up | Towards::Down) => {
                    return self.middle.update(middle::Message::FindNext { back: towards == Towards::Up }).map(Message::Middle);
                }
                _ => {}
            },
            Key::Page { back } if self.focus == Some(Control::Text) => return self.middle.page(back).map(Message::Middle),
            Key::Page { .. } => {}
            Key::Escape => match self.focus {
                Some(Control::Find) => self.middle.find_no_more(),
                Some(Control::Search) => self.search.clear(),
                Some(Control::Path) => self.typed = None,
                Some(Control::Setting(Setting::OwnAccent)) => self.accent = None,
                Some(Control::Name) => self.change_tree(Tree::stop_naming),
                Some(Control::ProjectName | Control::ProjectFolder | Control::SaveProject | Control::CancelProject) => self.drop_edit(),
                _ => {}
            },
            Key::Menu | Key::Rename | Key::Delete if self.focus != Some(Control::Tree) => {}
            Key::Menu => return place_of(TREE).map(Message::KeyMenu),
            Key::Rename | Key::Delete if self.chosen_row().is_some() => {
                let id = self.chosen_row().expect("there was one just now");
                return self.act(Action::Project(if key == Key::Rename { Does::Rename(id) } else { Does::Delete(id) }));
            }
            Key::Rename | Key::Delete => {
                let Some((path, _)) = self.tree().filter(|_| self.is_there()).and_then(Tree::selected) else { return Task::none() };
                let path = path.to_owned();
                if key == Key::Rename { self.name(Named::Rename { path }) } else { self.ask_to_delete(path) }
            }
        }
        Task::none()
    }

    fn key_in_notifications(&mut self, key: Key, chosen: Option<u64>) -> Task<Message> {
        let all = self.notifications.all();
        let to = match key {
            Key::Escape => {
                self.front = None;
                return Task::none();
            }
            Key::Page { back } => return around::scroll(NOTIFICATIONS, Scroll::Page { back }),
            // Those of the machine are over them.
            Key::Towards(Towards::First) => return around::scroll(NOTIFICATIONS, Scroll::Start),
            Key::Towards(Towards::Last) => all.last().map(|it| it.id),
            Key::Towards(Towards::Up) | Key::Tab { back: true } => self.notifications.beside(chosen, true),
            Key::Towards(Towards::Down) | Key::Tab { back: false } => self.notifications.beside(chosen, false),
            Key::Delete => {
                let Some(id) = chosen else { return Task::none() };
                let next = self.notifications.beside(chosen, false).filter(|next| *next != id).or_else(|| self.notifications.beside(chosen, true)).filter(|next| *next != id);
                self.notifications.update(notifications::Message::Drop(id));
                next
            }
            Key::Towards(Towards::In | Towards::Out) | Key::Enter | Key::Menu | Key::Rename => return Task::none(),
        };
        self.front = Some(Front::Notifications(to));
        to.map_or_else(Task::none, |id| around::scroll_to(NOTIFICATIONS, card(id)))
    }

    fn shortcut(&mut self, shortcut: Shortcut) -> Task<Message> {
        if shortcut == Shortcut::Palette && matches!(self.front, Some(Front::Palette(_))) {
            self.front = None;
            return Task::none();
        }
        if self.front.is_some() {
            return Task::none();
        }
        let shown = self.middle.panes.shown();
        let terminal = self.middle.shown_terminal().map(|(id, _)| id);
        match (shortcut, shown) {
            (Shortcut::Palette, _) => self.open_palette(),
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
            (Shortcut::Preview, Some(id)) => self.middle.turn_over(id),
            (Shortcut::Close, Some(id)) => self.middle.close(vec![id]),
            (Shortcut::Turn { back }, Some(_)) => self.middle.turn(back),
            (Shortcut::Split(side), Some(id)) => self.middle.split(id, side),
            (Shortcut::Save | Shortcut::Preview | Shortcut::Close | Shortcut::Turn { .. } | Shortcut::Split(_), None) => {}
            (Shortcut::Fold(side), _) => self.fold(side),
            (Shortcut::Region { back }, _) => return self.next_region(back),
        }
        Task::none()
    }

    /// Opens one on the machine of the terminal that has the keyboard, or else on the one whose
    /// files are shown. On the machine of the project that is open it starts in its folder.
    fn new_terminal(&mut self) {
        let (machine, user) = if let Some((_, it)) = self.middle.shown_terminal().filter(|_| self.is_in_terminal()) {
            (it.machine.clone(), Some(it.user.clone()))
        } else if let Some(machine) = self.machine() {
            (machine.to_owned(), self.account(machine))
        } else {
            return;
        };
        let folder = self.open_one().filter(|it| it.machine == machine).and_then(|it| it.folders.first());
        let folder = folder.filter(|it| terminals::can_go_to(it)).cloned();
        self.open_terminal(machine, folder, user);
    }

    /// The column that a control is in.
    fn column(control: Control) -> Option<Side> {
        match control {
            Control::Search | Control::Machines => Some(Side::Machines),
            Control::Up | Control::NewFile | Control::NewFolder | Control::Refresh | Control::Path | Control::Tree | Control::Name => Some(Side::Files),
            Control::Part(_) | Control::ProjectName | Control::ProjectFolder | Control::SaveProject | Control::CancelProject => Some(Side::Files),
            Control::NewProject | Control::RenameProject | Control::LeaveProject | Control::Setting(_) => Some(Side::Files),
            Control::Fold(side) => Some(side),
            Control::Project | Control::Git | Control::Home | Control::SignIn | Control::Text | Control::Act | Control::NewTerminal | Control::Bell | Control::Find | Control::Answer | Control::Palette => None,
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
        if (self.tree().is_some() || !self.lines().is_empty() || self.layout.part == Part::Settings) && self.layout.is_open(Side::Files) {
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
            Region::Files if self.layout.part == Part::Settings => self.focus = Some(Control::Setting(Setting::Scale)),
            Region::Files => self.enter_tree(),
            Region::Part(pane) => return self.middle.update(middle::Message::Into(pane)).map(Message::Middle),
        }
        Task::none()
    }

    fn enter_tree(&mut self) {
        self.focus = Some(Control::Tree);
        if self.lines().iter().any(Line::is_selected) {
            return;
        }
        if self.layout.part == Part::Projects {
            self.step_projects(Towards::First);
        } else {
            // So that there is something to show the keyboard on.
            self.change_tree(|tree| tree.step(Towards::First));
        }
    }

    /// Does what was chosen in front of the window.
    fn act(&mut self, action: Action) -> Task<Message> {
        let before = self.front.take();
        match action {
            Action::Copy(text) => return clipboard::write(text),
            Action::Open(path) => self.open(&path),
            Action::Name(named) => self.name(named),
            Action::Delete(path) => self.ask_to_delete(path),
            Action::Change { of, machine, change, force } => self.change(of, machine, change, force),
            Action::Project(does) => {
                let at = if let Some(Front::Menu(menu)) = before { Some(menu.at) } else { None };
                self.do_with_project(does, at);
            }
            Action::ReadAgain(path) => self.change_tree(|tree| tree.read_folder(&path)),
            Action::Machine(id) => {
                self.focus = Some(Control::Machines);
                self.choose(&id);
            }
            Action::Press(control) => {
                // What it is about can be in a column that is folded.
                if let Some(side) = Self::column(control).filter(|side| !self.layout.is_open(*side)) {
                    self.fold(side);
                }
                self.focus = Some(control);
                return self.press(control);
            }
            Action::Theme(theme) => self.set(|settings| settings.theme = theme),
            Action::ClearNotifications => self.notifications.update(notifications::Message::Clear),
            // First the keyboard goes back to where it was. A new terminal is on the machine of the
            // one that has it, and some commands of the editor give it to a field of their own.
            Action::Shortcut(shortcut) => return self.settle().chain(self.shortcut(shortcut)),
            Action::Edit(_) => {
                self.focus = Some(Control::Text);
                return self.settle().chain(self.middle.act(action).map(Message::Middle));
            }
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
                let up = self.tree().and_then(Tree::root).and_then(paths::parent).map(str::to_owned);
                if let Some(up) = up {
                    self.typed = None;
                    self.change_tree(|tree| tree.go(up));
                }
            }
            Control::NewFile | Control::NewFolder => {
                if let Some(folder) = self.tree().and_then(Tree::root).map(str::to_owned) {
                    self.name(if control == Control::NewFile { Named::NewFile { folder } } else { Named::NewFolder { folder } });
                }
            }
            Control::Refresh => {
                self.change_tree(Tree::read_again);
                if let Some(machine) = self.machine().map(str::to_owned) {
                    self.git.is_old(&machine);
                }
            }
            Control::NewTerminal => self.new_terminal(),
            Control::Bell => {
                self.notifications.read();
                self.front = Some(Front::Notifications(None));
            }
            Control::Part(part) => self.show_part(part),
            Control::Setting(setting) => return self.press_setting(setting),
            Control::NewProject => self.begin_project(),
            Control::RenameProject => {
                if let Some(id) = self.layout.project.clone() {
                    self.do_with_project(Does::Rename(id), None);
                }
            }
            Control::LeaveProject | Control::Project => self.leave_project(),
            Control::Git => {
                if let Some(place) = self.git_place() {
                    self.git.is_old(&place.machine);
                }
            }
            Control::SaveProject => self.take_edit(),
            Control::CancelProject => self.drop_edit(),
            Control::Search | Control::Machines | Control::Path | Control::Tree | Control::Name | Control::Text | Control::Find | Control::Answer | Control::Palette => {}
            Control::ProjectName | Control::ProjectFolder => {}
        }
        Task::none()
    }

    /// Which of the lines are drawn, in a column of this height.
    pub fn drawn(&self, lines: &[Line<'_>], room: f32) -> Range<usize> {
        // Folding a folder can leave less than what it was scrolled by.
        let top = self.top.min((height(lines) - room).max(0.0));
        let mut end = 0.0;
        let ends: Vec<f32> = lines.iter().map(|line| { end += line.height(); end }).collect();
        let first = ends.partition_point(|end| *end <= top);
        // The first one that starts below.
        let after = (ends.partition_point(|end| *end < top + room) + 1).min(lines.len());
        first.saturating_sub(SPARE)..(after + SPARE).min(lines.len())
    }

    /// Scrolls as little as needed to have this line in view.
    fn scroll_to(&mut self, line: Option<usize>) -> Task<Message> {
        let Some(line) = line else { return Task::none() };
        let lines = self.lines();
        let (start, end, room, all) = (height(&lines[..line]), height(&lines[..=line]), self.height.get(), height(&lines));
        let to = if start < self.top {
            start
        } else if end > self.top + room {
            end - room
        } else {
            return Task::none();
        };
        // The lines there are drawn at once. A field for a name has to be, to get the keyboard.
        self.top = to.min(all - room).max(0.0);
        operation::scroll_to(TREE, AbsoluteOffset { x: 0.0, y: self.top })
    }
}

/// A notification in the list.
pub fn card(id: u64) -> Id {
    Id::from(format!("notification {id}"))
}

/// How high these lines are together.
pub fn height(lines: &[Line<'_>]) -> f32 {
    lines.iter().map(Line::height).sum()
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

    pub fn hear(app: &mut App, event: Event) {
        let _ = app.update(Message::Connection(event));
    }

    pub fn connected(app: &mut App) {
        hear(app, Event::State(State::Connected));
        hear(app, Event::Machines(vec![machine("d", "den", true), machine("s", "studio", true), machine("a", "attic", false)]));
    }

    /// The newest notification.
    pub fn told(app: &App) -> String {
        app.notifications.all().first().map(|it| format!("{}: {}", it.title, it.body)).unwrap_or_default()
    }

    /// What is asked next, besides of git: every place has that asked about it.
    pub fn next(mailbox: &Mailbox<Command>) -> Option<Command> {
        std::iter::from_fn(|| mailbox.take()).find(|command| !matches!(command, Command::Git(_)))
    }

    pub fn asked(mailbox: &Mailbox<Command>) -> Vec<String> {
        let path = |command| match command {
            Command::List { machine, path } => format!("{machine}:{path}"),
            other => panic!("{other:?}"),
        };
        std::iter::from_fn(|| next(mailbox)).map(path).collect()
    }

    /// A line of the files of that machine is pressed, or has its menu opened.
    pub fn entry(path: &str) -> Message {
        Message::Entry(Of::Machine("d".into()), path.into())
    }

    pub fn tree_menu(path: &str) -> Message {
        Message::TreeMenu(Some((Of::Machine("d".into()), path.into())), Point::ORIGIN)
    }

    pub fn key(app: &mut App, key: Key) {
        let _ = app.update(Message::Key(key));
    }

    pub fn listed(app: &mut App, path: &str, names: &[&str]) {
        hear(app, Event::Answer(Answer::Listed { machine: "d".into(), path: path.into(), answer: Ok(entries(names)) }));
    }

    /// Esc does what it does, and closes the notice too.
    #[test]
    fn escape_closes_what_sunday_says_about_the_battery() {
        use sunday_kit::battery::{News, Notice};
        let (mut app, _asked) = app("battery");
        let says = |app: &mut App, notice| drop(app.update(Message::Battery(News { reading: None, notice: Some(notice) })));
        says(&mut app, Notice::Low(20));
        app.front = Some(Front::Notifications(None));
        key(&mut app, Key::Escape);
        assert_eq!((app.battery.notice(), app.front.is_none()), (None, true));
        says(&mut app, Notice::Ending(3, 60));
        key(&mut app, Key::Escape);
        assert_eq!(app.battery.notice(), Some(Notice::Ending(3, 60)), "that can't be closed");
    }

    #[test]
    fn from_a_machine_to_its_files() {
        let (mut app, mailbox) = app("app-files");
        connected(&mut app);
        assert_eq!((asked(&mailbox).len(), app.machine()), (0, None), "nothing is read before someone wants it");
        let _ = app.update(Message::Machine("d".into()));
        assert_eq!(asked(&mailbox), ["d:/"]);
        listed(&mut app, "/", &["srv/", "a.txt"]);
        let _ = app.update(entry("/srv"));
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
        let _ = first.update(entry("/srv"));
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
        let _ = app.update(entry("/srv"));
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
        assert!(app.is_no_path() && app.typed.as_deref() == Some("srv"), "it can be corrected");
        let _ = app.update(Message::Typed("/srv/www/".into()));
        let _ = app.update(Message::Go);
        assert_eq!((app.is_no_path(), app.typed.as_deref()), (false, None));
        assert_eq!(asked(&mailbox), ["d:/srv/www"]);
        let _ = app.update(Message::Press(Control::Up));
        assert_eq!(app.tree().and_then(Tree::root), Some("/srv"));
        // Whatever else is done instead, the field shows again where the tree is.
        for instead in [Message::Key(Key::Tab { back: false }), entry("/srv/a"), Message::InField(Control::Path, false)] {
            let _ = app.update(Message::Typed("/half".into()));
            assert!(app.typed.is_some() && !app.is_no_path());
            let _ = app.update(instead);
            assert_eq!(app.typed, None);
        }
        let _ = app.update(Message::Typed("half".into()));
        let _ = app.update(Message::Go);
        let _ = app.update(Message::Key(Key::Tab { back: true }));
        assert_eq!((app.typed.as_deref(), app.is_no_path(), app.is_bad_path), (None, false, false), "what was wrong with it went with it");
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
            Control::Part(Part::Files),
            Control::Part(Part::Projects),
            Control::Part(Part::Settings),
            Control::Fold(Side::Tools),
            Control::Bell,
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
        let order = [Control::Fold(Side::Files), Control::Part(Part::Files), Control::Part(Part::Projects), Control::Part(Part::Settings), Control::NewFile, Control::NewFolder, Control::Refresh, Control::Path, Control::Tree, Control::Fold(Side::Tools)];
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
    pub fn opened(app: &mut App, mailbox: &Mailbox<Command>, path: &str) {
        let _ = app.update(entry(path));
        let Some(Command::Read { id, machine, path: asked, .. }) = next(mailbox) else { panic!("it is read") };
        assert_eq!((machine.as_str(), asked.as_str()), ("d", path));
        hear(app, Event::Answer(Answer::Read { id, answer: Ok(read("text", "v0")) }));
    }

    /// One with two files open.
    pub fn with_files(name: &str) -> (App, Mailbox<Command>) {
        let (mut app, mailbox) = app(name);
        connected(&mut app);
        let _ = app.update(Message::Machine("d".into()));
        asked(&mailbox);
        listed(&mut app, "/", &["srv/", "a.txt", "b.txt"]);
        opened(&mut app, &mailbox, "/a.txt");
        opened(&mut app, &mailbox, "/b.txt");
        (app, mailbox)
    }

    pub fn typed(app: &mut App, text: &str) {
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
        let Some(Command::Patch { id, path, .. }) = next(&mailbox) else { panic!("it is saved") };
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
        let Some(Command::Patch { id, .. }) = next(&mailbox) else { panic!("it is saved") };
        hear(&mut app, Event::Answer(Answer::Patched { id, answer: Err(NotSaved::Protected) }));
        app.focus = Some(Control::Bell);
        key(&mut app, Key::Tab { back: true });
        assert_eq!(app.focus, Some(Control::NewTerminal));
        while app.focus != Some(Control::Act) {
            key(&mut app, Key::Tab { back: true });
            assert_ne!(app.focus, Some(Control::Home), "it was passed by");
        }
        key(&mut app, Key::Enter);
        let Some(Command::Patch { patch, .. }) = next(&mailbox) else { panic!("it is saved") };
        assert!(patch.force && app.focus == Some(Control::Text));
    }

    /// What the machine is asked to change, with its number.
    pub fn change(mailbox: &Mailbox<Command>) -> (u64, Change, bool) {
        loop {
            match next(mailbox) {
                Some(Command::Change { id, machine, change, force }) => {
                    assert_eq!(machine, "d");
                    return (id, change, force);
                }
                Some(Command::List { .. } | Command::Read { .. }) => {}
                other => panic!("{other:?}"),
            }
        }
    }

    pub fn changed(app: &mut App, id: u64, answer: Result<(), NotChanged>) {
        hear(app, Event::Answer(Answer::Changed { id, answer }));
    }

    fn failed(why: &str) -> Result<(), NotChanged> {
        Err(NotChanged::Failed(why.into()))
    }

    pub fn choose(app: &mut App, label: &str) {
        let action = match app.front.as_ref().expect("something to choose from") {
            Front::Menu(menu) => menu.items.iter().find(|item| item.label == label && !item.is_off).map(|item| item.action.clone()),
            Front::Question(question) => question.answers.iter().find(|(it, ..)| it == label).map(|(.., action)| action.clone()),
            Front::Palette(palette) => palette.found().find(|it| it.name == label).map(|it| it.action.clone()),
            Front::Notifications(_) => None,
        };
        let _ = app.update(Message::Choose(action.expect("it is offered")));
    }

    #[test]
    fn the_connection_is_told_about() {
        let (mut app, _mailbox) = app("app-told");
        let titles = |app: &App| app.notifications.showing().map(|it| it.title.clone()).collect::<Vec<_>>();
        connected(&mut app);
        assert_eq!(titles(&app), ["Connected"]);
        for why in ["the server is gone", "still gone"] {
            hear(&mut app, Event::State(State::Lost(why.into())));
        }
        assert_eq!((titles(&app).len(), told(&app).as_str()), (2, "Connection lost: The connection to the server dropped. Reconnecting…"), "only once");
        hear(&mut app, Event::State(State::Connected));
        assert_eq!(titles(&app), ["Connected", "Connection lost", "Connected"]);
    }

    #[test]
    fn notifications_are_kept_behind_the_bell() {
        let (mut app, _mailbox) = with_files("app-bell");
        for name in ["a", "b", "c"] {
            app.tell(Level::Error, name, "", "Test");
        }
        let count = app.notifications.all().len();
        assert_eq!(app.notifications.unread(), count);
        let _ = app.update(Message::Press(Control::Bell));
        assert!(app.notifications.unread() == 0 && app.notifications.showing().count() == 0 && !app.middle.is_typing());
        // What comes meanwhile is in the list at once, and nowhere else.
        app.tell(Level::Warning, "d", "", "Test");
        assert!(app.notifications.unread() == 0 && app.notifications.showing().count() == 0);
        let chosen = |app: &App| {
            let Some(Front::Notifications(chosen)) = app.front else { panic!("the list") };
            chosen.map(|id| app.notifications.all().iter().find(|it| it.id == id).expect("it is there").title.clone())
        };
        key(&mut app, Key::Delete);
        assert_eq!((chosen(&app), app.notifications.all().len()), (None, count + 1), "none is chosen yet");
        for (pressed, at) in [(Key::Towards(Towards::Down), "d"), (Key::Tab { back: false }, "c"), (Key::Delete, "b"), (Key::Towards(Towards::Up), "d"), (Key::Towards(Towards::Last), "Connected"), (Key::Delete, "a")] {
            key(&mut app, pressed);
            assert_eq!(chosen(&app).as_deref(), Some(at), "{pressed:?}");
        }
        (0..3).for_each(|_| key(&mut app, Key::Delete));
        assert!(app.notifications.all().is_empty() && chosen(&app).is_none());
        key(&mut app, Key::Escape);
        assert!(app.front.is_none());
    }

    fn naming(app: &App) -> Option<&crate::files::Naming> {
        app.tree().and_then(Tree::naming)
    }

    #[test]
    fn a_new_file_opens_once_it_is_there() {
        let (mut app, mailbox) = with_files("app-new");
        let _ = app.update(tree_menu("/srv"));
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
        let _ = app.update(entry("/srv"));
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
            assert_eq!(told(&app) == "Can't make e: no space", !is_made, "{}", told(&app));
        }
        // What can't be a name isn't asked for, and the next one begins empty.
        let _ = app.update(Message::Press(Control::NewFile));
        let _ = app.update(Message::Naming("a/b".into()));
        let _ = app.update(Message::Press(Control::NewFolder));
        assert!(app.changes.is_empty() && told(&app).starts_with("Not made: "), "{}", told(&app));
        assert_eq!(naming(&app).map(|it| (it.typed.as_str(), it.kind)), Some(("", Kind::Dir)));
        // On another machine, too.
        let _ = app.update(Message::Naming("f".into()));
        let _ = app.update(Message::Machine("s".into()));
        assert_eq!(change(&mailbox).1, Change::NewFolder { path: "/f".into() });
    }

    #[test]
    fn a_protected_place_is_asked_about() {
        let (mut app, mailbox) = with_files("app-protected");
        let _ = app.update(tree_menu("/b.txt"));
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
        let _ = app.update(Message::Choose(Action::Change { of: Of::Machine("d".into()), machine: "d".into(), change: Change::Delete { path: "/a.txt".into() }, force: false }));
        let _ = app.update(Message::TreeMenu(None, Point::ORIGIN));
        let (id, ..) = change(&mailbox);
        changed(&mut app, id, Err(NotChanged::Protected));
        assert!(matches!(app.front, Some(Front::Menu(_))) && told(&app).contains("protects"));
    }

    #[test]
    fn deleting_asks_first() {
        let (mut app, mailbox) = with_files("app-delete");
        typed(&mut app, "more ");
        app.focus = Some(Control::Tree);
        let _ = app.update(entry("/b.txt"));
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
        assert!(told(&app) == "Can't delete a.txt: it is busy" && app.middle.shown().is_some());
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
        assert!(app.top == 0.0 && app.drawn(&app.lines(), 10.0 * ROW).contains(&0));
        key(&mut app, Key::Escape);
        let _ = app.update(tree_menu("/001"));
        key(&mut app, Key::Escape);
        key(&mut app, Key::Towards(Towards::Last));
        key(&mut app, Key::Rename);
        assert_eq!((app.top, app.drawn(&app.lines(), 10.0 * ROW).end), (490.0 * ROW, 500));
    }

    /// The folders that git was asked about.
    fn git_asked(mailbox: &Mailbox<Command>) -> Vec<String> {
        let folder = |command| if let Command::Git(place) = command { Some(format!("{}:{}", place.machine, place.folder)) } else { None };
        std::iter::from_fn(|| mailbox.take()).filter_map(folder).collect()
    }

    fn git_says(app: &mut App, folder: &str, said: git::Said) {
        hear(app, Event::Answer(Answer::Git(git::Place { machine: "d".into(), folder: folder.into() }, said)));
    }

    #[test]
    fn git_is_asked_again_when_files_can_be_different() {
        let (mut app, mailbox) = app("app-git");
        let status = || Ok(Some(git::Status { branch: Some("main".into()), changed: 1 }));
        connected(&mut app);
        assert!(git_asked(&mailbox).is_empty(), "about what?");
        let _ = app.update(Message::Machine("d".into()));
        assert_eq!(git_asked(&mailbox), ["d:/"]);
        git_says(&mut app, "/", Ok(None));
        assert!(!app.has_git() && !app.controls().contains(&Control::Git));
        listed(&mut app, "/", &["srv/", "a.txt"]);
        let _ = app.update(Message::Typed("/srv".into()));
        let _ = app.update(Message::Go);
        assert_eq!(git_asked(&mailbox), ["d:/srv"]);
        git_says(&mut app, "/srv", status());
        assert!(app.controls().contains(&Control::Git));
        // Nothing has happened since.
        connected(&mut app);
        assert!(git_asked(&mailbox).is_empty());

        listed(&mut app, "/srv", &["a.txt"]);
        let _ = app.update(entry("/srv/a.txt"));
        let Some(Command::Read { id, .. }) = next(&mailbox) else { panic!("it is read") };
        hear(&mut app, Event::Answer(Answer::Read { id, answer: Ok(read("/srv/a.txt", "v0")) }));
        typed(&mut app, "more");
        let _ = app.update(Message::Shortcut(Shortcut::Save, Reach::NotInTerminals));
        let Some(Command::Patch { id, .. }) = next(&mailbox) else { panic!("it is saved") };
        assert!(git_asked(&mailbox).is_empty(), "not before it is");
        hear(&mut app, Event::Answer(Answer::Patched { id, answer: Ok(Saved { size: 5, version: "v1".into() }) }));
        assert_eq!(git_asked(&mailbox), ["d:/srv"]);
        git_says(&mut app, "/srv", status());

        let _ = app.update(Message::Press(Control::Git));
        assert_eq!(git_asked(&mailbox), ["d:/srv"]);
        // While the machine is away, the last that it said stays.
        hear(&mut app, Event::State(State::Lost("gone".into())));
        git_says(&mut app, "/srv", Err("The connection was lost".into()));
        assert_eq!(app.git.said(), Some(&status()));
        connected(&mut app);
        assert_eq!(git_asked(&mailbox), ["d:/srv"]);
        git_says(&mut app, "/srv", Err("git took too long".into()));
        assert!(app.has_git(), "there is a reason to see");
    }
}

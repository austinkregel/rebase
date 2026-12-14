//! The middle of the window: the open files and terminals, where each of them is, and what
//! happens to them. Every project has its own, beside those without a project. One of them shows,
//! and the others stay as they are: their terminals go on, and changes aren't lost.
//! `view/middle.rs` draws it. What it needs from the rest of the window it puts in `Out`s.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use iced::advanced::widget::Id;
use iced::futures::channel::oneshot;
use iced::widget::pane_grid::{Direction, ResizeEvent};
use iced::{Point, Rectangle, Size, Task, clipboard};
use iced::advanced::clipboard::Kind as Clipboard;
use iced_code_editor::Message as EditorMessage;
use serde::{Deserialize, Serialize};
use sunday_kit::terminal::{self, Happening, Wish};

use crate::around::{self, Scroll};
use crate::bar::Moved;
use crate::connection::{Answer, Command};
use crate::document::NotSaved;
use crate::files::Towards;
use crate::front::{Action, Item, Kind, Menu, Question};
use crate::look;
use crate::notifications::Level;
use crate::panes::{Pane, Panes, Place, Saved, TabId};
use crate::paths;
use crate::tabs::{Act, Notice, Tab, is_click};
use crate::terminals::{Start, Terminal, Wants};
use crate::viewers::markdown::{self, Target};
use crate::viewers::{Job, Made, Said, Viewer};

/// After this long without moving the scrollbar, the text there is read.
const PAUSE: Duration = Duration::from_millis(150);
/// How long a terminal lights up for the bell.
const FLASH: Duration = Duration::from_millis(120);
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
    /// Something happened in a terminal, in this start of it.
    Happened(TabId, u64, Happening),
    /// The person typed into it, or a program there asked for what the mouse does.
    Typed(TabId, String),
    Sized(TabId, terminal::Size),
    /// It was scrolled, so other buttons make sense.
    Scrolled,
    ToBottom(TabId),
    FlashOver(TabId),
    Clear(TabId),
    /// What can be done with it, at this place.
    TerminalMenu(TabId, Point),
    Pasted(TabId, Option<String>),
    /// The field to look for something in it, or nothing more.
    Find(TabId),
    Finding(String),
    FindNext { back: bool },
    /// Whether capitals matter.
    FindExactly(bool),
    FindNoMore,
    /// Something about a file that isn't shown as text.
    Viewer(TabId, Said),
    /// The text, or what it says.
    Turn(TabId),
    Link(TabId, String),
}

/// What scrolls in a tab.
pub fn scrolled(id: TabId) -> Id {
    Id::from(format!("tab {}", id.0))
}

/// A heading in a tab.
pub fn heading(id: TabId, anchor: &str) -> Id {
    Id::from(format!("tab {} #{anchor}", id.0))
}

/// Why a terminal isn't gone with its tab.
pub const NOT_ENDED: &str = "Its machine can't be told to end it now.";

/// What the rest of the window has to do.
#[derive(Debug)]
pub enum Out {
    Ask(Command),
    /// The keyboard is for the text now.
    Focus,
    Menu(Menu),
    Question(Question),
    /// A terminal is to be started, and what happens in it told.
    Start(TabId, Start),
    /// One that was never started here is to be ended on its machine.
    End(Start),
    /// The keyboard is for the field to look for something in a terminal.
    Find,
    Tell(Level, String, String, &'static str),
    /// What is remembered between starts is different.
    Changed,
    /// Files of this machine can be different: one was saved, or a command has ended.
    Touched(String),
}

/// What a tab is remembered by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Kept {
    File { machine: String, path: String },
    Terminal { machine: String, user: String, session: String, number: usize, folder: Option<String> },
}

/// What is in a tab.
pub enum Content<'a> {
    File(&'a Tab),
    Terminal(&'a Terminal),
}

/// What somebody looks for in a terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub tab: TabId,
    pub words: String,
    pub is_exact: bool,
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
    /// The project that they belong to, if any, and those of the others.
    project: Option<String>,
    others: BTreeMap<Option<String>, Panes>,
    tabs: BTreeMap<TabId, Tab>,
    terminals: BTreeMap<TabId, Terminal>,
    pub finding: Option<Finding>,
    /// Counts the tabs, and what machines were asked.
    last: u64,
    asked: u64,
    held: Option<Held>,
    is_resized: bool,
    /// The text or terminal that has the keyboard.
    typing: Option<TabId>,
    /// Where the texts were drawn last.
    places: Vec<(Pane, TabId)>,
    out: Vec<Out>,
}

impl Middle {
    /// What was open last time, without a project and in each. The files are read once they show,
    /// and the terminals gone back to.
    pub fn load(saved: impl IntoIterator<Item = (Option<String>, Saved<Kept>)>, project: Option<String>) -> Middle {
        let mut middle = Middle::default();
        for (of, saved) in saved {
            let panes = Panes::load(saved, &mut |kept| {
                middle.last += 1;
                let id = TabId(middle.last);
                match kept {
                    Kept::File { machine, path } => drop(middle.tabs.insert(id, Tab::new(machine, path))),
                    Kept::Terminal { machine, user, session, number, folder } => {
                        middle.terminals.insert(id, Terminal::again(machine, user, folder, number, session));
                    }
                }
                id
            });
            middle.others.insert(of, panes);
        }
        middle.panes = middle.others.remove(&project).unwrap_or_default();
        middle.project = project;
        middle
    }

    fn panes_of(&self, project: &Option<String>) -> Option<&Panes> {
        if self.project == *project { Some(&self.panes) } else { self.others.get(project) }
    }

    /// What is to be remembered of a project, or of what is in none.
    pub fn save(&self, project: &Option<String>) -> Saved<Kept> {
        let Some(panes) = self.panes_of(project) else { return Saved::default() };
        panes.save(&|id| match self.content(id) {
            Content::File(tab) => Some(Kept::File { machine: tab.machine.clone(), path: tab.path.clone() }),
            Content::Terminal(it) => Some(Kept::Terminal {
                machine: it.machine.clone(),
                user: it.user.clone(),
                // Before it has one, or when it is gone, there is nothing to go back to.
                session: it.session()?.to_owned(),
                number: it.number,
                folder: it.folder.clone(),
            }),
        })
    }

    /// Shows what is open in this project, or what is in none.
    pub fn go_to(&mut self, project: Option<String>) {
        if self.project == project {
            return;
        }
        self.held = None;
        let finding = self.finding.take();
        self.forget_found(finding.as_ref());
        let panes = self.others.remove(&project).unwrap_or_default();
        let before = std::mem::replace(&mut self.panes, panes);
        self.others.insert(std::mem::replace(&mut self.project, project), before);
        self.out.push(Out::Changed);
    }

    /// The project whose tabs show.
    pub fn project(&self) -> Option<&str> {
        self.project.as_deref()
    }

    /// How many files with changes, and how many terminals are open in a project.
    pub fn count(&self, project: &str) -> (usize, usize) {
        let Some(panes) = self.panes_of(&Some(project.to_owned())) else { return (0, 0) };
        let tabs = || panes.in_order().into_iter().flat_map(|pane| &panes.group(pane).tabs);
        let modified = tabs().filter(|id| self.tabs.get(id).is_some_and(Tab::is_modified)).count();
        (modified, tabs().filter(|id| self.terminals.contains_key(id)).count())
    }

    /// Closes all that is open in a project. Whoever deleted it was told what is lost.
    pub fn forget(&mut self, project: &str) {
        let Some(panes) = self.panes_of(&Some(project.to_owned())) else { return };
        let all: Vec<TabId> = panes.in_order().into_iter().flat_map(|pane| panes.group(pane).tabs.clone()).collect();
        self.drop_tabs(&all);
        self.others.remove(&Some(project.to_owned()));
    }

    /// Gives every text and terminal what is set now, also those that don't show.
    pub fn dress(&mut self) {
        self.tabs.values_mut().for_each(Tab::dress);
        self.terminals.values().for_each(Terminal::dress);
    }

    /// The terminals that the next start goes back to.
    pub fn sessions(&self) -> BTreeSet<String> {
        self.terminals.values().filter_map(|it| it.session().map(str::to_owned)).collect()
    }

    /// What there is to do for the rest of the window now.
    pub fn out(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.out)
    }

    pub fn content(&self, id: TabId) -> Content<'_> {
        match self.tabs.get(&id) {
            Some(tab) => Content::File(tab),
            None => Content::Terminal(self.terminals.get(&id).expect("a tab is in the panes as long as it is open")),
        }
    }

    /// The file that the keyboard is for.
    pub fn shown(&self) -> Option<(TabId, &Tab)> {
        self.panes.shown().and_then(|id| Some((id, self.tabs.get(&id)?)))
    }

    /// The terminal that the keyboard is for.
    pub fn shown_terminal(&self) -> Option<(TabId, &Terminal)> {
        self.panes.shown().and_then(|id| Some((id, self.terminals.get(&id)?)))
    }

    /// The terminals of the project that shows, in the order they were opened in.
    pub fn terminals(&self) -> impl Iterator<Item = (TabId, &Terminal)> {
        self.terminals.iter().map(|(id, it)| (*id, it)).filter(|(id, _)| self.panes.pane_of(*id).is_some())
    }

    pub fn name(&self, id: TabId) -> String {
        match self.content(id) {
            Content::File(tab) => tab.name().to_owned(),
            Content::Terminal(it) => {
                let name = it.name();
                // Several can be in the same folder.
                let is_alone = self.terminals().all(|(other, it)| other == id || it.name() != name);
                if is_alone { name } else { format!("{name} {}", it.number) }
            }
        }
    }

    pub fn machine(&self, id: TabId) -> &str {
        match self.content(id) {
            Content::File(tab) => &tab.machine,
            Content::Terminal(it) => &it.machine,
        }
    }

    /// What is special about what is in a tab. `is_there` is whether its machine answers, and
    /// `name` what people call it.
    pub fn notice(&self, id: TabId, is_there: bool, name: &str) -> Option<Notice> {
        match self.content(id) {
            Content::File(tab) => tab.notice(is_there),
            Content::Terminal(it) => it.notice(name),
        }
    }

    /// Whether this one has the keyboard.
    pub fn has_keyboard(&self, id: TabId) -> bool {
        self.typing == Some(id)
    }

    /// Whether a text or a terminal takes the keys.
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
        // In another project it can be open as well.
        let known = self.within(machine, path).find(|(id, tab)| tab.path == path && self.panes.pane_of(*id).is_some()).map(|(id, _)| id);
        match known {
            Some(id) => self.panes.show(id),
            None => {
                let id = self.next();
                self.tabs.insert(id, Tab::new(machine.into(), path.into()));
                // Files and terminals go beside their own kind.
                if let Some(pane) = self.pane_for(|id| self.tabs.contains_key(&id)) {
                    self.panes.activate(pane);
                }
                self.panes.add(id);
            }
        }
        self.out.push(Out::Changed);
        self.focus();
    }

    fn next(&mut self) -> TabId {
        self.last += 1;
        TabId(self.last)
    }

    /// The active part if it has a tab like this, or else the first part that does.
    fn pane_for(&self, is_it: impl Fn(TabId) -> bool) -> Option<Pane> {
        let has = |pane: &Pane| self.panes.group(*pane).tabs.iter().any(|id| is_it(*id));
        std::iter::once(self.panes.active()).chain(self.panes.in_order()).find(has)
    }

    /// Opens a new terminal: beside the others, or else below the files.
    pub fn open_terminal(&mut self, machine: String, user: String, folder: Option<String>) {
        let number = 1 + self.terminals.values().map(|it| it.number).max().unwrap_or_default();
        let id = self.next();
        match self.pane_for(|id| self.terminals.contains_key(&id)) {
            Some(pane) => {
                self.panes.activate(pane);
                self.panes.add(id);
            }
            None if self.panes.is_empty() => self.panes.add(id),
            None => self.panes.add_below(id),
        }
        self.terminals.insert(id, Terminal::new(machine, user, folder, number));
        self.focus();
    }

    /// A terminal was started. What happens in it comes as `Message::Happened`.
    pub fn started(&mut self, id: TabId, following: terminal::Terminal) {
        self.terminals.get_mut(&id).expect("it was asked for just now").started(following);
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
        for (id, it) in self.terminals.iter_mut().filter(|(_, it)| there.contains(&it.machine)) {
            self.out.extend(it.wanted(visible.contains(id)).map(|start| Out::Start(*id, start)));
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
                let (id, file) = (*id, (tab.machine.clone(), tab.path.clone()));
                if answer.is_ok() {
                    // Another project can have it open, too.
                    for (_, tab) in self.tabs.iter_mut().filter(|(it, tab)| **it != id && (&tab.machine, &tab.path) == (&file.0, &file.1)) {
                        tab.is_old();
                    }
                    self.out.push(Out::Touched(file.0));
                }
                if closes {
                    self.drop_tabs(&[id]);
                } else if let Err(why) = answer {
                    // The person has to see why. A file of another project doesn't show.
                    self.panes.show(id);
                    if !self.panes.visible().iter().any(|(_, shown)| *shown == id) {
                        let why = match why {
                            NotSaved::Protected => "The system needs this folder, so a mistake there can break the machine.".into(),
                            NotSaved::Stale => "Something else changed the file meanwhile.".into(),
                            NotSaved::Failed(why) => why,
                        };
                        self.out.push(Out::Tell(Level::Error, format!("Can't save {}", paths::name(&file.1)), why, "Files"));
                    }
                }
            }
            Answer::Listed { .. } | Answer::Changed { .. } | Answer::Git(..) => unreachable!("the middle doesn't ask for that: {answer:?}"),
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
                    if let Some(tab) = self.tabs.get_mut(&id) {
                        tab.clicked();
                    }
                }
                // It can still come from a text that was closed.
                let Some(document) = self.tabs.get_mut(&id).and_then(Tab::text_mut) else { return Task::none() };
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
                let items = self.panes.group(pane).tabs.iter().map(|id| Item::new(self.name(*id), Action::Show(*id)));
                let menu = Menu::new(at, items.collect());
                self.out.push(Out::Menu(menu));
            }
            Message::Close(id) => self.close(vec![id]),
            Message::Bar(id, moved) => {
                if let (Some(screen), Moved::To(at)) = (self.terminals.get(&id).and_then(Terminal::screen), &moved) {
                    let scrolled = screen.scrolled();
                    screen.scroll_to(((1.0 - at) * (scrolled.above + scrolled.below) as f64).round() as usize);
                }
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
                if let Some(it) = self.terminals.get_mut(&id) {
                    match act {
                        Act::Go => it.go(),
                        _ => it.start_again(),
                    }
                }
                if let Some(tab) = self.tabs.get_mut(&id) {
                    self.out.extend(tab.act(act, &mut self.asked).map(Out::Ask));
                }
                self.show(id);
            }
            Message::Resized(ResizeEvent { split, ratio }) => {
                self.panes.resize(split, ratio);
                self.is_resized = true;
            }
            Message::Happened(id, start, happening) => {
                // It can be said of one that was closed, or started again.
                let Some(it) = self.terminals.get_mut(&id).filter(|it| it.is_start(start)) else { return Task::none() };
                match it.happened(happening) {
                    Wants::Nothing => {}
                    Wants::Flash => return Task::perform(pause(FLASH), move |()| Message::FlashOver(id)),
                    Wants::Copy(Clipboard::Standard, text) => return clipboard::write(text),
                    Wants::Copy(Clipboard::Primary, text) => return clipboard::write_primary(text),
                    Wants::Remember => self.out.push(Out::Changed),
                    Wants::Ran => self.out.push(Out::Touched(it.machine.clone())),
                    Wants::Close => self.drop_tabs(&[id]),
                }
            }
            Message::FlashOver(id) => {
                if let Some(it) = self.terminals.get_mut(&id) {
                    it.flash = false;
                }
            }
            Message::Typed(id, text) => {
                if let Some(it) = self.terminals.get_mut(&id) {
                    it.typed(text);
                }
            }
            Message::Sized(id, terminal::Size { cols, rows }) => {
                if let Some(it) = self.terminals.get(&id) {
                    it.wish(Wish::Size { cols, rows });
                }
            }
            Message::Scrolled => {}
            Message::ToBottom(id) => {
                if let Some(screen) = self.terminals.get(&id).and_then(Terminal::screen) {
                    screen.scroll_to(0);
                }
                self.show(id);
            }
            Message::Clear(id) => {
                if let Some(it) = self.terminals.get(&id) {
                    it.clear();
                }
                self.show(id);
            }
            Message::TerminalMenu(id, at) => {
                if let Some(menu) = self.terminals.get(&id).and_then(|it| terminal_menu(id, it, at)) {
                    self.out.push(Out::Menu(menu));
                }
            }
            Message::Pasted(id, text) => {
                if let (Some(it), Some(text)) = (self.terminals.get(&id), text)
                    && let Some(screen) = it.screen()
                {
                    it.wish(Wish::Type(screen.pasted(&text)));
                }
            }
            Message::Find(id) => self.find(id),
            Message::Finding(words) => {
                if let Some(finding) = &mut self.finding {
                    finding.words = words;
                    self.look();
                }
            }
            Message::FindExactly(is_exact) => {
                if let Some(finding) = &mut self.finding {
                    finding.is_exact = is_exact;
                    self.look();
                }
                self.out.push(Out::Find);
            }
            Message::FindNext { back } => {
                if let Some(screen) = self.finding.as_ref().and_then(|it| self.terminals.get(&it.tab)).and_then(Terminal::screen) {
                    screen.find_next(back);
                }
                self.out.push(Out::Find);
            }
            Message::FindNoMore => self.find_no_more(),
            Message::Viewer(id, said) => {
                // A press on something in there is one in its part, too.
                if matches!(said, Said::Choose(_) | Said::Whole(_)) {
                    self.show(id);
                }
                if let Some(viewer) = self.tabs.get_mut(&id).and_then(Tab::viewer_mut) {
                    viewer.update(said);
                }
            }
            Message::Turn(id) => self.turn_over(id),
            Message::Link(id, link) => return self.follow(id, &link),
        }
        Task::none()
    }

    /// Shows the text of a file, or what that says.
    pub fn turn_over(&mut self, id: TabId) {
        let Some(tab) = self.tabs.get_mut(&id) else { return };
        tab.turn();
        // Another text or none has the keyboard now.
        tab.lose_keys();
        self.typing = self.typing.filter(|typing| *typing != id);
        // A text that shows again has to be scrolled to its place again.
        self.places.retain(|(_, shown)| *shown != id);
        self.show(id);
    }

    fn follow(&mut self, id: TabId, link: &str) -> Task<Message> {
        let Some(tab) = self.tabs.get(&id) else { return Task::none() };
        match markdown::target(link, &tab.path) {
            Target::Heading(anchor) => return around::scroll_to(scrolled(id), heading(id, &anchor)),
            Target::File(path) => {
                let machine = tab.machine.clone();
                self.panes.show(id);
                self.open(&machine, &path);
            }
            Target::Elsewhere(address) => {
                let answers = vec![("Cancel".to_owned(), Kind::Plain, Action::Nothing), ("Copy".to_owned(), Kind::Main, Action::Copy(address.clone()))];
                let says = format!("{address}\n\nRebase can't open it, but another program can.");
                self.out.push(Out::Question(Question { asks: "Copy this address?".into(), says, field: None, answers, chosen: 1 }));
            }
        }
        Task::none()
    }

    /// An arrow key, where no text has the keyboard.
    pub fn step(&mut self, towards: Towards) -> Task<Message> {
        const LINE: f32 = 40.0;
        let Some((id, tab)) = self.panes.shown().and_then(|id| Some((id, self.tabs.get_mut(&id)?))) else { return Task::none() };
        if tab.step(towards) {
            let row = tab.viewer().and_then(Viewer::row);
            return row.map_or_else(Task::none, |(top, height)| around::scroll(scrolled(id), Scroll::To { top, height }));
        }
        let to = match towards {
            Towards::Up => Scroll::By(-LINE),
            Towards::Down => Scroll::By(LINE),
            Towards::First => Scroll::Start,
            Towards::Last => Scroll::End,
            Towards::In | Towards::Out => return Task::none(),
        };
        around::scroll(scrolled(id), to)
    }

    pub fn page(&mut self, back: bool) -> Task<Message> {
        let Some((id, tab)) = self.panes.shown().and_then(|id| Some((id, self.tabs.get_mut(&id)?))) else { return Task::none() };
        if tab.page(back) { Task::none() } else { around::scroll(scrolled(id), Scroll::Page { back }) }
    }

    /// Opens the field to look for something in a terminal. There is one for all of them.
    pub fn find(&mut self, id: TabId) {
        if !self.terminals.contains_key(&id) {
            return;
        }
        let before = self.finding.take();
        if before.as_ref().is_none_or(|it| it.tab != id) {
            self.forget_found(before.as_ref());
        }
        let (words, is_exact) = before.map(|it| (it.words, it.is_exact)).unwrap_or_default();
        self.finding = Some(Finding { tab: id, words, is_exact });
        self.panes.show(id);
        self.look();
        self.out.push(Out::Find);
    }

    fn look(&self) {
        if let Some(Finding { tab, words, is_exact }) = &self.finding
            && let Some(screen) = self.terminals.get(tab).and_then(Terminal::screen)
        {
            screen.find(words, *is_exact);
        }
    }

    fn forget_found(&self, finding: Option<&Finding>) {
        if let Some(screen) = finding.and_then(|it| self.terminals.get(&it.tab)).and_then(Terminal::screen) {
            screen.find("", false);
        }
    }

    pub fn find_no_more(&mut self) {
        let finding = self.finding.take();
        self.forget_found(finding.as_ref());
        if let Some(finding) = finding.filter(|it| self.terminals.contains_key(&it.tab)) {
            self.show(finding.tab);
        }
    }

    /// Does what was chosen in a menu or a question, if that is the middle's.
    pub fn act(&mut self, action: Action) -> Task<Message> {
        match action {
            Action::Paste(id) => return clipboard::read().map(move |text| Message::Pasted(id, text)),
            Action::SelectAll(id) => {
                if let Some(screen) = self.terminals.get(&id).and_then(Terminal::screen) {
                    screen.select_all();
                }
            }
            Action::Clear(id) => return self.update(Message::Clear(id)),
            Action::Find(id) => self.find(id),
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
            Action::SaveAll => {
                let all: Vec<TabId> = self.tabs.iter().filter(|(_, tab)| tab.is_modified()).map(|(id, _)| *id).collect();
                all.into_iter().for_each(|id| self.save_tab(id, false));
            }
            Action::Edit(name) => {
                let Some((id, text)) = self.shown().and_then(|(id, tab)| Some((id, tab.text()?))) else { return Task::none() };
                if let Some(command) = text.editor.commands().into_iter().find(|it| it.label == name) {
                    return self.update(Message::Editor(id, command.message));
                }
            }
            Action::Theme(_) | Action::ClearNotifications | Action::Machine(_) | Action::Press(_) | Action::Shortcut(_) | Action::Nothing | Action::Copy(_) | Action::Open(_) | Action::Name(_) | Action::Delete(_) | Action::Change { .. } | Action::Terminal { .. } | Action::Project(_) | Action::ReadAgain(_) => {}
        }
        Task::none()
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

    /// Closes tabs, but asks first about those with changes. A terminal ends with its tab.
    pub fn close(&mut self, ids: Vec<TabId>) {
        let (modified, rest): (Vec<TabId>, Vec<TabId>) = ids.into_iter().partition(|id| self.tabs.get(id).is_some_and(Tab::is_modified));
        self.drop_tabs(&rest);
        if modified.is_empty() {
            return;
        }
        let names: Vec<&str> = modified.iter().map(|id| self.tabs[id].name()).collect();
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
        self.out.push(Out::Question(Question { asks, says, field: None, answers, chosen: 2 }));
    }

    fn drop_tabs(&mut self, ids: &[TabId]) {
        if ids.is_empty() {
            return;
        }
        for id in ids {
            self.panes.close(*id);
            self.others.values_mut().for_each(|panes| panes.close(*id));
            if let Some(mut tab) = self.tabs.remove(id) {
                tab.lose_keys();
            }
            if let Some(it) = self.terminals.remove(id) {
                self.end(it);
            }
            self.finding.take_if(|finding| finding.tab == *id);
            self.typing = self.typing.filter(|typing| typing != id);
        }
        self.out.push(Out::Changed);
    }

    fn end(&mut self, mut it: Terminal) {
        match it.wanted(true) {
            // It is there from an earlier start, and wasn't looked at in this one.
            Some(start) if start.session.is_some() => self.out.push(Out::End(start)),
            Some(_) => {}
            None => {
                if matches!(it.state, terminal::State::Reconnecting { .. } | terminal::State::SignedOut { .. }) {
                    self.out.push(Out::Tell(Level::Warning, format!("{} goes on", it.name()), NOT_ENDED.into(), "Terminal"));
                }
                it.wish(Wish::End);
            }
        }
    }

    fn menu(&self, id: TabId, at: Point) -> Menu {
        let pane = self.panes.pane_of(id).expect("it is open");
        let all = self.panes.group(pane).tabs.clone();
        let others: Vec<TabId> = all.iter().copied().filter(|it| *it != id).collect();
        let is_only = others.is_empty();
        let mut items = vec![
            Item::new("Close", Action::Close(vec![id])),
            Item::new("Close Others", Action::Close(others)).off_if(is_only),
            Item::new("Close All", Action::Close(all)),
            Item::new("Split Right", Action::Split(id, Direction::Right)).off_if(is_only).starting(),
            Item::new("Split Down", Action::Split(id, Direction::Down)).off_if(is_only),
        ];
        if let Content::File(tab) = self.content(id) {
            items.push(Item::new("Copy Path", Action::Copy(tab.path.clone())).starting());
            items.push(Item::new("Copy File Name", Action::Copy(paths::name(&tab.path).to_owned())));
        }
        Menu::new(at, items)
    }

    /// How wide the tabs of a part are in a strip of this width.
    pub fn widths(&self, pane: Pane, room: f32) -> Vec<f32> {
        let group = self.panes.group(pane);
        let wanted = |id: &TabId| BEFORE + look::width(&self.name(*id), look::BODY) + BETWEEN + CROSS + AFTER;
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
                && let Some(document) = self.tabs.get(id).and_then(Tab::text)
            {
                document.editor.restore_scroll();
            }
        }
        self.places = places;
        let can_type = |id: &TabId| match self.content(*id) {
            Content::File(tab) => tab.takes_keys(),
            Content::Terminal(it) => it.screen().is_some(),
        };
        let typing = self.panes.shown().filter(|id| has_keyboard && can_type(id));
        let work = self.work();
        if typing == self.typing {
            return work;
        }
        if let Some(tab) = self.typing.and_then(|id| self.tabs.get_mut(&id)) {
            tab.lose_keys();
        }
        self.typing = typing;
        let Some((id, document)) = typing.and_then(|id| Some((id, self.tabs.get_mut(&id)?.text_mut()?))) else { return work };
        document.editor.request_focus();
        let focused = document.update(&EditorMessage::CanvasFocusGained).map(move |message| Message::Editor(id, message));
        Task::batch([work, focused])
    }

    /// What files that show have to be decoded or drawn, beside the window's own thread.
    fn work(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();
        for (_, id) in self.panes.visible() {
            if let Some(viewer) = self.tabs.get_mut(&id).and_then(Tab::viewer_mut)
                && let Some(job) = viewer.work()
            {
                let number = viewer.number;
                tasks.push(Task::perform(aside(job), move |made| Message::Viewer(id, Said::Made(number, made))));
            }
        }
        Task::batch(tasks)
    }
}

/// Does work in a thread of its own.
async fn aside(job: Job) -> Made {
    let (sender, receiver) = oneshot::channel();
    std::thread::spawn(move || {
        // Nobody waits for it any more if this fails.
        let _ = sender.send(job());
    });
    receiver.await.expect("a job always has a result, also when what it uses breaks")
}

/// What the right button offers in a terminal that shows something.
fn terminal_menu(id: TabId, it: &Terminal, at: Point) -> Option<Menu> {
    let selected = it.screen()?.selected();
    let (is_none, has_ended) = (selected.is_none(), it.has_ended());
    let new = |user: Option<String>| Action::Terminal { machine: it.machine.clone(), folder: None, user };
    let items = vec![
        Item::new("Copy", Action::Copy(selected.unwrap_or_default())).off_if(is_none),
        Item::new("Paste", Action::Paste(id)).off_if(has_ended),
        Item::new("Select All", Action::SelectAll(id)),
        Item::new("Find", Action::Find(id)).starting(),
        Item::new("Clear", Action::Clear(id)).off_if(has_ended),
        Item::new("New Terminal", new(Some(it.user.clone()))).starting(),
        Item::new("New Terminal As…", new(None)),
    ];
    Some(Menu::new(at, items))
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
    use crate::document::{Read, Saved as Written};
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
            let name = |id: &TabId| if group.shown() == Some(*id) { format!("<{}>", middle.name(*id)) } else { middle.name(*id) };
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
        let json = serde_json::to_string(&middle.save(&None)).expect("JSON");
        let mut middle = Middle::load([(None, serde_json::from_str(&json).expect("it is the same"))], None);
        assert_eq!(names(&middle), "a <b> | <c>");
        assert_eq!(answer(&mut middle), ["/b", "/c"]);
        middle.turn(false);
        assert_eq!(answer(&mut middle), ["/a"]);
    }

    #[test]
    fn every_project_has_its_own() {
        let mut middle = with(&["a", "b"]);
        type_in(&mut middle, "a");
        let project = |it: &str| Some(it.to_owned());
        middle.go_to(project("p"));
        assert_eq!((names(&middle).as_str(), middle.project()), ("", Some("p")));
        middle.open("d", "/b");
        middle.open_terminal("d".into(), "ada".into(), Some("/srv/app".into()));
        assert_eq!((names(&middle).as_str(), answer(&mut middle)), ("<b> | <app>", vec!["/b".to_owned()]), "also what is open elsewhere");
        middle.open_terminal("d".into(), "ada".into(), Some("/srv/app".into()));
        assert_eq!(names(&middle), "<b> | app 1 <app 2>");
        // What was changed elsewhere is still there, and is counted.
        assert_eq!((middle.unsaved().count(), middle.count("p"), middle.count("q")), (1, (0, 2), (0, 0)));
        middle.go_to(None);
        assert_eq!((names(&middle).as_str(), middle.terminals().count()), ("a <b>", 0));
        assert!(middle.tabs[&id(&middle, "a")].is_modified());
        // Saved in one, it is read again in the other.
        type_in(&mut middle, "b");
        let b = middle.panes.shown().expect("b");
        middle.save_tab(b, false);
        let [save] = saves(&mut middle)[..] else { panic!("one") };
        middle.hear(Answer::Patched { id: save, answer: Ok(Written { size: 6, version: "v1".into() }) });
        assert!(answer(&mut middle).is_empty(), "not while it doesn't show");
        // A file that can't be saved shows why above its text, and one that doesn't show is told about.
        for (project_, told) in [(None, 0), (project("p"), 1)] {
            middle.go_to(None);
            type_in(&mut middle, "b");
            let b = middle.panes.shown().expect("b");
            middle.save_tab(b, false);
            let [save] = saves(&mut middle)[..] else { panic!("one") };
            middle.go_to(project_);
            middle.hear(Answer::Patched { id: save, answer: Err(NotSaved::Failed("no space".into())) });
            let tells = middle.out().into_iter().filter(|it| matches!(it, Out::Tell(_, title, why, _) if title == "Can't save b" && why == "no space"));
            assert_eq!(tells.count(), told);
        }
        middle.go_to(project("p"));
        assert_eq!(answer(&mut middle), ["/b"]);
        // The next start has all of it.
        let saved = [(None, middle.save(&None)), (project("p"), middle.save(&project("p")))];
        let mut next = Middle::load(saved, project("p"));
        assert_eq!(names(&next), "<b>", "terminals only once they have begun");
        next.go_to(None);
        assert_eq!(names(&next), "a <b>");
        // From elsewhere, too.
        next.deleted("d", "/b");
        next.go_to(project("p"));
        assert!(next.panes.is_empty());
        middle.go_to(None);
        middle.forget("p");
        assert_eq!((middle.terminals.len(), middle.tabs.len(), middle.save(&project("p"))), (0, 2, Saved::default()));
        middle.forget("q");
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
        let _ = middle.act(asked.answers[0].2.clone());
        assert_eq!(names(&middle), "a <b>");
        // Both are saved. One can't be, so it stays, and shows why.
        let _ = middle.act(asked.answers[2].2.clone());
        let [first, second] = saves(&mut middle)[..] else { panic!("two") };
        middle.hear(Answer::Patched { id: first, answer: Err(NotSaved::Failed("no space".into())) });
        middle.hear(Answer::Patched { id: second, answer: Ok(Written { size: 6, version: "v1".into() }) });
        assert_eq!(names(&middle), "<a>");
        assert!(middle.tabs[&all[0]].notice(true).is_some_and(|notice| notice.says.contains("no space")));
        middle.close(vec![all[0]]);
        let asked = question(&mut middle).expect("a question");
        assert_eq!(asked.asks, "Save the changes to a?");
        let _ = middle.act(asked.answers[1].2.clone());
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
        let _ = middle.act(Action::SaveAndClose(vec![a]));
        assert!(saves(&mut middle).is_empty() && !middle.tabs[&a].closes);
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
        let path = |middle: &Middle, name: &str| middle.tabs[&id(middle, name)].path.clone();
        assert_eq!((path(&middle, "a.rs"), path(&middle, "b"), path(&middle, "c")), ("/data/a.rs".into(), "/srv2/b".into(), "/data/in/c".into()));
        assert!(matches!(middle.out()[..], [Out::Changed]));
        middle.renamed("d", "/data/a.rs", "/data/a.py");
        assert_eq!(middle.tabs[&id(&middle, "a.py")].document().expect("it is open").editor.syntax(), "py");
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
        let has = |middle: &Middle, id: TabId| middle.tabs[&id].document().expect("it is open").editor.is_focused();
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

    /// Opens a file that has these bytes.
    fn open(middle: &mut Middle, name: &str, bytes: &[u8]) -> TabId {
        middle.open("d", &format!("/{name}"));
        for _ in 0..3 {
            middle.ask(&there());
            for out in middle.out() {
                let Out::Ask(Command::Read { id, .. }) = out else { continue };
                middle.hear(Answer::Read { id, answer: Ok(Read { bytes: bytes.to_vec(), size: bytes.len() as u64, version: "v".into() }) });
            }
        }
        id(middle, crate::paths::name(name))
    }

    #[test]
    fn links_lead_to_files_and_addresses() {
        let mut middle = Middle::default();
        let notes = open(&mut middle, "docs/notes.md", b"# A\n");
        let link = |middle: &mut Middle, to: &str| drop(middle.update(Message::Link(notes, to.into())));
        link(&mut middle, "../src/b.rs");
        assert_eq!((names(&middle).as_str(), answer(&mut middle)), ("notes.md <b.rs>", vec!["/src/b.rs".to_owned()]));
        link(&mut middle, "#a");
        assert!(question(&mut middle).is_none());
        link(&mut middle, "https://example.org/");
        let asked = question(&mut middle).expect("a question");
        assert_eq!(asked.answers[1].2, Action::Copy("https://example.org/".into()));
    }

    #[test]
    fn the_keyboard_is_for_a_text_only_while_one_shows() {
        let mut middle = Middle::default();
        let notes = open(&mut middle, "notes.md", b"# A\n");
        let _ = middle.settle(true);
        assert!(!middle.is_typing());
        let _ = middle.update(Message::Turn(notes));
        let _ = middle.settle(true);
        assert!(middle.is_typing());
        let _ = middle.update(Message::Turn(notes));
        assert!(!middle.is_typing());
        let _ = middle.settle(true);
        assert!(!middle.is_typing() && !middle.tabs[&notes].document().expect("it is open").editor.is_focused());
        // In an archive the arrow keys are for the list, until somebody clicks into the text.
        let file = crate::viewers::archive::tests::file(&[("a", Some(b"1")), ("b", Some(b"2"))]);
        let zip = open(&mut middle, "c.zip", &file);
        let _ = middle.step(Towards::Down);
        let _ = middle.settle(true);
        assert!(middle.tabs[&zip].text().is_some_and(|text| text.editor.content() == "1") && !middle.is_typing());
        let _ = middle.update(Message::Editor(zip, EditorMessage::MouseClick(Point::ORIGIN)));
        let _ = middle.settle(true);
        assert!(middle.is_typing());
        let _ = middle.update(Message::Viewer(zip, Said::Choose(1)));
        let _ = middle.settle(true);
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
        let _ = middle.act(Action::Close(vec![b]));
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
        assert!(matches!(middle.save(&None), Saved::Split { is_above: true, ratio: 0.7, .. }));
    }
}

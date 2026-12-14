//! Projects: their list, the one that the window is for, and what is typed for one.

use std::time::{Duration, Instant};

use super::{App, Control, ROW};
use crate::files::{Of, Row, Towards, Tree, What};
use crate::front::{Action, Front, Item, Menu, Question};
use crate::layout::{Part, Side};
use crate::notifications::Level;
use crate::paths;
use crate::projects::{Does, Project};

/// How soon after a press another one makes it a double one.
const TWICE: Duration = Duration::from_millis(500);
/// A project in the list has two lines of words.
const PROJECT: f32 = 43.0;

/// What something is typed for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Typed {
    /// A new one on this machine.
    New { machine: String },
    /// Another name.
    Name { id: String },
    /// One more folder.
    Folder { id: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    of: Typed,
    pub name: String,
    pub folder: String,
    /// Why it can't be taken like that.
    pub problem: Option<String>,
}

impl Edit {
    pub fn of(&self) -> Typed {
        self.of.clone()
    }

    /// The machine of a new one.
    pub fn new_on(&self) -> Option<&str> {
        match &self.of {
            Typed::New { machine } => Some(machine),
            _ => None,
        }
    }
}

/// One line of the column with the files.
#[derive(Debug)]
pub enum Line<'a> {
    /// `typed` is its name while that is changed.
    Project { project: &'a Project, is_unfolded: bool, is_chosen: bool, typed: Option<&'a str> },
    /// Where a folder is typed, and what is wrong with it.
    Adding(&'a str),
    Problem(&'a str),
    /// This project has none.
    NoFolders(&'a str),
    File(&'a Of, Row<'a>),
}

impl Line<'_> {
    pub fn height(&self) -> f32 {
        if matches!(self, Line::Project { .. }) { PROJECT } else { ROW }
    }

    pub fn is_selected(&self) -> bool {
        match self {
            Line::Project { is_chosen, .. } => *is_chosen,
            Line::File(_, Row { what: What::Entry { is_selected, .. } | What::Folder { is_selected, .. }, .. }) => *is_selected,
            _ => false,
        }
    }
}

impl App {
    /// What the column with the files can be about now.
    pub fn parts(&self) -> impl Iterator<Item = Part> + use<> {
        [Part::Files, Part::Projects].into_iter().chain(self.layout.project.is_some().then_some(Part::Project)).chain([Part::Settings])
    }

    /// The project that the window is for.
    pub fn open_one(&self) -> Option<&Project> {
        self.projects.get(self.layout.project.as_deref()?)
    }

    pub fn is_unfolded(&self, id: &str) -> bool {
        self.layout.work.get(id).is_some_and(|work| work.is_unfolded)
    }

    pub fn lines(&self) -> Vec<Line<'_>> {
        let mut lines = Vec::new();
        match self.layout.part {
            Part::Files => {
                if let Some((of, tree)) = self.of().and_then(|of| self.trees.get_key_value(&of)) {
                    lines.extend(tree.rows().into_iter().map(|row| Line::File(of, row)));
                }
            }
            Part::Project => {
                if let Some(project) = self.open_one() {
                    self.add_folders(project, &mut lines);
                }
            }
            Part::Projects => {
                let chosen = self.chosen_row();
                for project in self.projects.all() {
                    let typed = self.edit.as_ref().filter(|edit| edit.of == Typed::Name { id: project.id.clone() }).map(|edit| edit.name.as_str());
                    let is_unfolded = self.is_unfolded(&project.id);
                    lines.push(Line::Project { project, is_unfolded, is_chosen: chosen.as_ref() == Some(&project.id), typed });
                    if is_unfolded {
                        self.add_folders(project, &mut lines);
                    }
                }
            }
            Part::Settings => {}
        }
        lines
    }

    fn add_folders<'a>(&'a self, project: &'a Project, lines: &mut Vec<Line<'a>>) {
        let adding = self.edit.as_ref().filter(|edit| edit.of == Typed::Folder { id: project.id.clone() });
        if let Some(edit) = adding {
            lines.push(Line::Adding(&edit.folder));
            lines.extend(edit.problem.as_deref().map(Line::Problem));
        } else if project.folders.is_empty() {
            lines.push(Line::NoFolders(&project.id));
        }
        let (of, tree) = self.trees.get_key_value(&Of::Project(project.id.clone())).expect("every project has one");
        lines.extend(tree.rows().into_iter().map(|row| Line::File(of, row)));
    }

    /// Whether something is typed in this line.
    pub(super) fn is_field(&self, line: &Line<'_>) -> bool {
        matches!(line, Line::Adding(_) | Line::Project { typed: Some(_), .. } | Line::File(_, Row { what: What::Naming(_), .. }))
    }

    /// The line that has to be in view: where something is typed, or what is selected.
    pub(super) fn line_in_view(&self) -> Option<usize> {
        let lines = self.lines();
        lines.iter().position(|line| self.is_field(line)).or_else(|| lines.iter().position(Line::is_selected))
    }

    /// The trees that show.
    pub(super) fn shown_trees(&self) -> Vec<Of> {
        match self.layout.part {
            Part::Projects => self.projects.all().iter().filter(|it| self.is_unfolded(&it.id)).map(|it| Of::Project(it.id.clone())).collect(),
            Part::Files | Part::Project | Part::Settings => self.of().into_iter().collect(),
        }
    }

    /// The project in the list that is selected itself, and not something in it.
    pub(super) fn chosen_row(&self) -> Option<String> {
        let is_it = self.layout.part == Part::Projects && self.tree()?.selected_path().is_none();
        self.layout.chosen.clone().filter(|_| is_it)
    }

    /// Whether this is a field in the list, which Tab counts as the list itself.
    pub(super) fn is_in_list(&self, control: Control) -> bool {
        let is_new = self.edit.as_ref().is_some_and(|edit| edit.new_on().is_some());
        matches!(control, Control::ProjectName | Control::ProjectFolder) && !is_new
    }

    pub(super) fn project_controls(&self) -> Vec<Control> {
        let mut controls = match self.layout.part {
            Part::Project => vec![Control::LeaveProject, Control::RenameProject],
            _ if self.machine().is_some() => vec![Control::NewProject],
            _ => vec![],
        };
        if self.layout.part == Part::Projects && self.edit.as_ref().is_some_and(|edit| edit.new_on().is_some()) {
            controls.extend([Control::ProjectName, Control::ProjectFolder, Control::SaveProject, Control::CancelProject]);
        }
        if !self.lines().is_empty() {
            controls.push(Control::Tree);
        }
        controls
    }

    pub(super) fn show_part(&mut self, part: Part) {
        self.layout.part = part;
        if let (Part::Files, Some(machine)) = (part, self.layout.machine.clone()) {
            // It can be that of a project, whose other files were never looked at.
            self.choose_machine(&machine);
        }
        self.ask();
        self.save();
    }

    /// Makes this the one that the keyboard and the menus are about. It shows no other selection.
    pub(super) fn choose_project(&mut self, id: &str) {
        let Some(machine) = self.projects.get(id).map(|it| it.machine.clone()) else { return };
        self.layout.chosen = Some(id.to_owned());
        for (of, tree) in &mut self.trees {
            if matches!(of, Of::Project(_)) {
                tree.unselect();
            }
        }
        self.choose_machine(&machine);
        self.save();
    }

    /// The same for the project that has this tree, if it is one's.
    pub(super) fn choose_tree(&mut self, of: &Of) {
        if let (Of::Project(id), Part::Projects) = (of, self.layout.part)
            && self.layout.chosen.as_ref() != Some(id)
        {
            self.choose_project(id);
        }
    }

    pub(super) fn unfold(&mut self, id: &str, yes: bool) {
        self.layout.work.entry(id.to_owned()).or_default().is_unfolded = yes;
        if let Some(tree) = self.trees.get_mut(&Of::Project(id.to_owned())).filter(|_| !yes) {
            tree.unselect();
        }
        self.ask();
        self.save();
    }

    pub(super) fn press_project(&mut self, id: String) {
        let before = self.pressed.take();
        if before.is_some_and(|(it, at)| it == id && at.elapsed() < TWICE) {
            self.open_project(&id);
            return;
        }
        self.focus = Some(Control::Tree);
        self.choose_project(&id);
        self.unfold(&id, true);
        self.pressed = Some((id, Instant::now()));
    }

    /// The window is for this one alone: its files, its tabs, its terminals.
    pub(super) fn open_project(&mut self, id: &str) {
        if self.projects.get(id).is_none() {
            return;
        }
        self.choose_project(id);
        self.unfold(id, true);
        self.layout.open_project(Some(id.to_owned()));
        self.layout.part = Part::Project;
        self.middle.go_to(Some(id.to_owned()));
        self.focus = Some(if self.layout.is_open(Side::Files) { Control::Tree } else { Control::Fold(Side::Files) });
        self.ask();
        self.save();
    }

    /// Back to all servers and projects, and what was open there.
    pub(super) fn leave_project(&mut self) {
        self.layout.open_project(None);
        if self.layout.part == Part::Project {
            self.layout.part = Part::Projects;
        }
        self.middle.go_to(None);
        if matches!(self.focus, Some(Control::Project | Control::LeaveProject | Control::RenameProject | Control::Part(Part::Project))) {
            self.focus = Some(Control::Tree);
        }
        self.ask();
        self.save();
    }

    /// The arrow keys in the list: over the projects, and into those that are unfolded.
    pub(super) fn step_projects(&mut self, towards: Towards) {
        let ids: Vec<String> = self.projects.all().iter().map(|it| it.id.clone()).collect();
        let Some(last) = ids.len().checked_sub(1) else { return };
        let Some(at) = self.layout.chosen.as_ref().and_then(|id| ids.iter().position(|it| it == id)) else {
            self.choose_project(&ids[0]);
            return;
        };
        let now = |app: &App| app.tree().map(|tree| (tree.selected_path().map(str::to_owned), tree.open.clone()));
        let before = now(self);
        let is_within = before.as_ref().is_some_and(|(selected, _)| selected.is_some());
        let goes_in = |app: &App, at: usize| app.is_unfolded(&ids[at]) && !app.projects.all()[at].folders.is_empty();
        let to_the_end_of = |app: &mut App, at: usize| {
            app.choose_project(&ids[at]);
            if goes_in(app, at) {
                // The first one is where it starts.
                app.change_tree(|tree| tree.step(Towards::First));
                app.change_tree(|tree| tree.step(Towards::Last));
            }
        };
        match towards {
            Towards::First => self.choose_project(&ids[0]),
            Towards::Last => to_the_end_of(self, last),
            Towards::In if !is_within && !self.is_unfolded(&ids[at]) => self.unfold(&ids[at], true),
            Towards::Out if !is_within => self.unfold(&ids[at], false),
            Towards::Up if !is_within => if at > 0 { to_the_end_of(self, at - 1) },
            Towards::Down | Towards::In if !is_within && goes_in(self, at) => self.change_tree(|tree| tree.step(Towards::First)),
            Towards::Down if !is_within => if at < last { self.choose_project(&ids[at + 1]) },
            Towards::In if !is_within => {}
            Towards::Up | Towards::Down | Towards::In | Towards::Out => {
                self.change_tree(|tree| tree.step(towards));
                match towards {
                    _ if now(self) != before => {}
                    Towards::Down if at < last => self.choose_project(&ids[at + 1]),
                    Towards::Up | Towards::Out => self.change_tree(Tree::unselect),
                    _ => {}
                }
            }
        }
    }

    /// What can be done with a project in the list.
    pub(super) fn project_menu(&self, id: &str) -> Option<Vec<Item>> {
        self.projects.get(id)?;
        let item = |label, does: fn(String) -> Does| Item::new(label, Action::Project(does(id.to_owned())));
        Some(vec![
            item("Open", Does::Open),
            item("Rename", Does::Rename),
            item("Add Folder…", Does::AddFolder),
            item("Move to Another Server…", Does::Elsewhere).off_if(self.elsewhere(id).is_empty()),
            item("Delete Project", Does::Delete).starting().dangerous(),
        ])
    }

    /// The other machines that a project can belong to.
    fn elsewhere(&self, id: &str) -> Vec<Item> {
        let Some(project) = self.projects.get(id) else { return Vec::new() };
        let others = self.machines.found("").into_iter().filter(|it| it.connected && it.id() != project.machine);
        others.map(|it| Item::new(it.name(), Action::Project(Does::Move { id: id.to_owned(), machine: it.id().to_owned() }))).collect()
    }

    /// What can be done beside all of them.
    pub(super) fn projects_menu(&self) -> Vec<Item> {
        vec![Item::new("New Project…", Action::Project(Does::Begin)).off_if(self.machine().is_none())]
    }

    /// What can be done for projects with a folder of a machine.
    pub(super) fn folder_menu(&self, machine: &str, folder: &str) -> Vec<Item> {
        let here = self.projects.all().iter().filter(|it| it.machine == machine);
        let add = |it: &Project| {
            let does = Does::Add { id: it.id.clone(), folder: folder.to_owned() };
            Item::new(format!("Add to \"{}\"", it.name), Action::Project(does)).off_if(it.can_have(folder).is_err())
        };
        let mut items: Vec<Item> = here.map(add).collect();
        items.push(Item::new("New Project from Folder", Action::Project(Does::New { machine: machine.to_owned(), folder: folder.to_owned() })));
        let first = items.remove(0);
        items.insert(0, first.starting());
        items
    }

    /// `at` is where the menu was that this was chosen in.
    pub(super) fn do_with_project(&mut self, does: Does, at: Option<iced::Point>) {
        match does {
            Does::Open(id) => self.open_project(&id),
            Does::Begin => self.begin_project(),
            Does::Rename(id) => {
                let Some(name) = self.projects.get(&id).map(|it| it.name.clone()) else { return };
                self.begin(Typed::Name { id }, name, String::new());
            }
            Does::AddFolder(id) => {
                self.unfold(&id, true);
                self.begin(Typed::Folder { id }, String::new(), String::new());
            }
            Does::Add { id, folder } => match self.projects.add_folder(&id, &folder) {
                Ok(()) => self.folders_changed(&id),
                Err(why) => self.tell(Level::Error, "Folder not added", why, "Projects"),
            },
            Does::Remove { id, folder } => {
                self.projects.remove_folder(&id, &folder);
                self.folders_changed(&id);
            }
            Does::New { machine, folder } => {
                let name = paths::name(&folder).to_owned();
                self.layout.part = Part::Projects;
                let id = self.make_project(&name, machine, vec![folder]);
                // It can have another one at once.
                self.begin(Typed::Name { id }, name, String::new());
            }
            Does::Elsewhere(id) => {
                let mut front = Front::Menu(Menu::new(at.unwrap_or_default(), self.elsewhere(&id)));
                if self.by_key {
                    front.step(Towards::First);
                }
                self.front = Some(front);
            }
            Does::Move { id, machine } => self.move_project(&id, &machine),
            Does::Delete(id) => self.ask_to_forget(id),
            Does::Forget(id) => self.forget_project(&id),
        }
    }

    pub(super) fn save_projects(&mut self) {
        if let Err(why) = self.projects.save(&self.access.state_directory) {
            log::error!("the projects can't be saved: {why}");
            self.tell(Level::Error, "Your projects can't be saved", why, "Projects");
        }
    }

    fn folders_changed(&mut self, id: &str) {
        let Some(folders) = self.projects.get(id).map(|it| it.folders.clone()) else { return };
        self.trees.get_mut(&Of::Project(id.to_owned())).expect("every project has one").set_folders(folders);
        self.save_projects();
        self.ask();
        self.save();
    }

    fn make_project(&mut self, name: &str, machine: String, folders: Vec<String>) -> String {
        let id = self.projects.add(name, machine, folders.clone());
        let open = folders.iter().cloned().collect();
        self.trees.insert(Of::Project(id.clone()), Tree::with(folders, open));
        self.save_projects();
        self.choose_project(&id);
        self.unfold(&id, true);
        id
    }

    fn move_project(&mut self, id: &str, machine: &str) {
        self.projects.move_to(id, machine);
        let Some(project) = self.projects.get(id) else { return };
        // What was read of it is another machine's.
        let tree = self.trees.get_mut(&Of::Project(id.to_owned())).expect("every project has one");
        *tree = Tree::with(project.folders.clone(), std::mem::take(&mut tree.open));
        self.save_projects();
        if self.layout.chosen.as_deref() == Some(id) {
            self.choose_machine(machine);
        }
        self.ask();
        self.save();
    }

    /// A machine can come back under another id, after it was set up again for example. Its
    /// projects go along (docs/PROJECT-MODE.md in this repository).
    pub(super) fn find_moved_projects(&mut self) {
        for (id, machine) in self.projects.returned(&self.machines) {
            log::info!("the machine of project {id} is {machine} now");
            self.move_project(&id, &machine);
        }
    }

    fn ask_to_forget(&mut self, id: String) {
        let Some(project) = self.projects.get(&id) else { return };
        let mut says = format!("Remove the project \"{}\"?\nThis only deletes it here, not any files.", project.name);
        let (unsaved, terminals) = self.middle.count(&id);
        let lost = [(unsaved, "file in it has changes that aren't saved. They are lost.", "files in it have changes that aren't saved. They are lost."), (terminals, "terminal in it ends.", "terminals in it end.")];
        for (count, one, many) in lost.into_iter().filter(|(count, ..)| *count > 0) {
            says += &format!("\n\n{count} {}", if count == 1 { one } else { many });
        }
        self.front = Some(Front::Question(Question::dangerous("Delete project".into(), says, "Delete", Action::Project(Does::Forget(id)))));
    }

    fn forget_project(&mut self, id: &str) {
        if self.layout.project.as_deref() == Some(id) {
            self.leave_project();
        }
        self.middle.forget(id);
        let at = self.projects.all().iter().position(|it| it.id == id);
        self.projects.forget(id);
        self.trees.remove(&Of::Project(id.to_owned()));
        self.layout.work.remove(id);
        if self.layout.chosen.as_deref() == Some(id) {
            // The keyboard goes on from the one that takes its place.
            let all = self.projects.all();
            self.layout.chosen = None;
            if let Some(next) = at.and_then(|at| all.get(at).or(all.last())).map(|it| it.id.clone()) {
                self.choose_project(&next);
            }
        }
        self.save_projects();
        self.save();
    }

    /// Opens the form for a new one, with the folder that the files show.
    pub(super) fn begin_project(&mut self) {
        let Some(machine) = self.machine().map(str::to_owned) else { return };
        let folder = self.trees.get(&Of::Machine(machine.clone())).and_then(Tree::root).unwrap_or_default().to_owned();
        // At the top there is no name to go by.
        let name = if paths::parent(&folder).is_some() { paths::name(&folder).to_owned() } else { String::new() };
        self.layout.part = Part::Projects;
        self.begin(Typed::New { machine }, name, folder);
    }

    fn begin(&mut self, of: Typed, name: String, folder: String) {
        // Another one can have been begun.
        self.leave_edit();
        self.focus = Some(if matches!(of, Typed::Folder { .. }) { Control::ProjectFolder } else { Control::ProjectName });
        self.edit = Some(Edit { of, name, folder, problem: None });
    }

    pub(super) fn typed_for_project(&mut self, control: Control, value: String) {
        let Some(edit) = &mut self.edit else { return };
        self.focus = Some(control);
        *(if control == Control::ProjectName { &mut edit.name } else { &mut edit.folder }) = value;
        edit.problem = None;
    }

    pub(super) fn drop_edit(&mut self) {
        self.edit = None;
    }

    /// Takes what was typed, or says what is wrong with it.
    pub(super) fn take_edit(&mut self) {
        let Some(mut edit) = self.edit.take() else { return };
        let (name, folder) = (edit.name.trim().to_owned(), edit.folder.trim());
        let folder = match folder {
            "" => Ok(None),
            typed => paths::tidy(typed).map(Some).ok_or_else(|| "A folder starts at the top, like /srv or C:\\Users".to_owned()),
        };
        let done = match (&edit.of, folder) {
            (Typed::New { .. } | Typed::Folder { .. }, Err(why)) => Err(why),
            (Typed::New { .. }, _) if name.is_empty() => Err("It needs a name".into()),
            (Typed::New { machine }, Ok(folder)) => {
                self.make_project(&name, machine.clone(), folder.into_iter().collect());
                Ok(())
            }
            (Typed::Name { id }, _) => {
                if !name.is_empty() {
                    self.projects.rename(id, &name);
                    self.save_projects();
                }
                Ok(())
            }
            (Typed::Folder { id }, Ok(Some(folder))) => self.projects.add_folder(id, &folder).map(|()| self.folders_changed(id)),
            (Typed::Folder { .. }, Ok(None)) => Ok(()),
        };
        if let Err(why) = done {
            edit.problem = Some(why);
            self.edit = Some(edit);
        }
    }

    /// Without what was typed, its fields and buttons are gone.
    pub(super) fn settle_edit(&mut self) {
        if matches!(self.focus, Some(Control::ProjectName | Control::ProjectFolder | Control::SaveProject | Control::CancelProject)) && self.edit.is_none() {
            self.focus = Some(Control::Tree);
        }
    }

    /// Going on to something else takes a name or a folder, too. A new project has buttons for it.
    pub(super) fn leave_edit(&mut self) {
        let is_left = match self.edit.as_ref().map(|edit| &edit.of) {
            None | Some(Typed::New { .. }) => false,
            Some(Typed::Name { .. }) => self.focus != Some(Control::ProjectName),
            Some(Typed::Folder { .. }) => self.focus != Some(Control::ProjectFolder),
        };
        if is_left {
            let was_wrong = self.edit.as_ref().is_some_and(|edit| edit.problem.is_some());
            self.take_edit();
            if let Some(Edit { problem: Some(why), .. }) = self.edit.take()
                && !was_wrong
            {
                // A name is always taken.
                self.tell(Level::Error, "Folder not added", why, "Projects");
            }
        }
    }

    /// What the form for a new project says: on which machine it is, or what is wrong.
    pub fn new_project(&self) -> Option<(&Edit, &str)> {
        let edit = self.edit.as_ref().filter(|_| self.layout.part == Part::Projects)?;
        let machine = edit.new_on()?;
        Some((edit, self.machines.get(machine).map_or(machine, |it| it.name())))
    }

    /// The name of the open project while it is typed.
    pub fn typed_name(&self) -> Option<&str> {
        let project = self.layout.project.clone()?;
        self.edit.as_ref().filter(|edit| edit.of == Typed::Name { id: project }).map(|edit| edit.name.as_str())
    }
}

#[cfg(test)]
mod tests {
    use iced::Point;
    use sunday_kit::link::Mailbox;

    use super::*;
    use crate::app::Message;
    use crate::notifications;
    use crate::app::tests::{app, change, changed, choose, connected, hear, key, next, told, tree_menu, typed, with_files};
    use crate::connection::{Answer, Change, Command, Event};
    use crate::files::tests::entries;
    use crate::input::{Key, Reach, Shortcut};
    use crate::machines::tests::machine;

    /// One with a project "app" with two folders, whose files are known, and an empty one.
    fn with_projects(name: &str) -> (App, Mailbox<Command>, [String; 2]) {
        let (mut app, mailbox) = app(name);
        connected(&mut app);
        app.layout.part = Part::Projects;
        let first = app.make_project("app", "d".into(), vec!["/srv/app".into(), "/opt/lib".into()]);
        let second = app.make_project("none", "s".into(), vec![]);
        app.layout.chosen = None;
        listed(&mut app, "/srv/app", &["src/", "a.rs"]);
        listed(&mut app, "/opt/lib", &["b.rs"]);
        while next(&mailbox).is_some() {}
        (app, mailbox, [first, second])
    }

    fn listed(app: &mut App, path: &str, names: &[&str]) {
        hear(app, Event::Answer(Answer::Listed { machine: "d".into(), path: path.into(), answer: Ok(entries(names)) }));
    }

    fn send(app: &mut App, message: Message) {
        drop(app.update(message));
    }

    /// The lines, with `<` after what is selected.
    fn shown(app: &App) -> Vec<String> {
        let line = |line: &Line| {
            let words = match line {
                Line::Project { project, typed, .. } => typed.map_or(project.name.clone(), |typed| format!("[{typed}]")),
                Line::Adding(typed) => format!(" [{typed}]"),
                Line::Problem(_) => " !".into(),
                Line::NoFolders(_) => " none".into(),
                Line::File(_, Row { depth, what }) => format!("{} {}", " ".repeat(*depth), match what {
                    What::Folder { path, .. } => path,
                    What::Entry { entry, .. } => entry.name.as_str(),
                    What::Naming(_) => "[]",
                    _ => "…",
                }),
            };
            format!("{words}{}", if line.is_selected() { " <" } else { "" })
        };
        app.lines().iter().map(line).collect()
    }

    fn selected(app: &App) -> String {
        shown(app).into_iter().find_map(|line| line.strip_suffix(" <").map(|it| it.trim().to_owned())).expect("something is selected")
    }

    #[test]
    fn arrow_keys_walk_over_all_projects() {
        let (mut app, _mailbox, ids) = with_projects("projects-keys");
        assert_eq!(shown(&app), ["app", " /srv/app", "  src", "  a.rs", " /opt/lib", "  b.rs", "none", " none"]);
        app.height.set(400.0);
        app.enter_tree();
        for (towards, at) in [
            (Towards::First, "app"),
            (Towards::Up, "app"),
            (Towards::Down, "/srv/app"),
            (Towards::Down, "src"),
            (Towards::Down, "a.rs"),
            (Towards::Out, "/srv/app"),
            (Towards::Out, "/srv/app"),
            (Towards::Out, "app"),
            (Towards::In, "/srv/app"),
            (Towards::Down, "/opt/lib"),
            (Towards::In, "b.rs"),
            (Towards::Down, "none"),
            (Towards::Down, "none"),
            (Towards::In, "none"),
            (Towards::Up, "b.rs"),
            (Towards::Last, "none"),
            (Towards::First, "app"),
            (Towards::Out, "app"),
            (Towards::Down, "none"),
            (Towards::Up, "app"),
            (Towards::In, "app"),
            (Towards::Last, "none"),
        ] {
            key(&mut app, Key::Towards(towards));
            assert_eq!(selected(&app), at, "{towards:?}");
            assert_eq!(app.lines().iter().filter(|line| line.is_selected()).count(), 1);
        }
        assert_eq!((app.machine(), app.is_unfolded(&ids[0])), (Some("s"), true));
        // What can be done with it goes by what it is.
        app.choose_project(&ids[0]);
        let place = iced::Rectangle { x: 200.0, y: 100.0, width: 200.0, height: 400.0 };
        send(&mut app, Message::KeyMenu(place));
        let Some(Front::Menu(menu)) = &app.front else { panic!("a menu") };
        assert_eq!((menu.at.y, menu.items[0].label.as_str()), (100.0 + PROJECT, "Open"));
        key(&mut app, Key::Escape);
        key(&mut app, Key::Towards(Towards::Down));
        key(&mut app, Key::Delete);
        key(&mut app, Key::Rename);
        assert!(app.front.is_none() && app.focus == Some(Control::Tree), "a folder of it is not deleted from here");
        send(&mut app, Message::KeyMenu(place));
        choose(&mut app, "Remove from Project");
        assert_eq!(shown(&app)[..3], ["app <", " /opt/lib", "  b.rs"]);
    }

    #[test]
    fn one_is_made_from_a_folder() {
        let (mut app, mailbox) = with_files("projects-from-folder");
        send(&mut app, tree_menu("/srv"));
        choose(&mut app, "New Project from Folder");
        assert_eq!((app.layout.part, app.focus), (Part::Projects, Some(Control::ProjectName)));
        assert_eq!(shown(&app), ["[srv] <", " /srv", "  …"], "its name can be another one at once");
        send(&mut app, Message::ProjectName(" the app ".into()));
        send(&mut app, Message::ProjectTyped);
        assert_eq!((selected(&app).as_str(), app.focus), ("the app", Some(Control::Tree)));
        assert!(matches!(next(&mailbox), Some(Command::List { path, .. }) if path == "/srv"));
        // A folder that it has can't be added.
        send(&mut app, Message::Press(Control::Part(Part::Files)));
        for (path, can) in [("/srv", false), ("/b.txt", false)] {
            send(&mut app, tree_menu(path));
            let Some(Front::Menu(menu)) = &app.front else { panic!("a menu") };
            assert_eq!(menu.items.iter().any(|item| item.label == "Add to \"the app\"" && !item.is_off), can);
            key(&mut app, Key::Escape);
        }
        // The next start knows it.
        let next = App::new(app.access.clone(), None, 1.0);
        assert_eq!(next.projects.all(), app.projects.all());
        assert_eq!(next.layout.chosen, app.layout.chosen);
    }

    #[test]
    fn one_is_made_with_the_form() {
        let (mut app, _mailbox) = with_files("projects-form");
        send(&mut app, Message::Press(Control::Part(Part::Projects)));
        send(&mut app, Message::Press(Control::NewProject));
        let edit = |app: &App| app.new_project().map(|(edit, machine)| (edit.name.clone(), edit.folder.clone(), machine.to_owned(), edit.problem.is_some()));
        assert_eq!(edit(&app), Some((String::new(), "/".into(), "den".into(), false)));
        assert_eq!(app.project_controls()[1..], [Control::ProjectName, Control::ProjectFolder, Control::SaveProject, Control::CancelProject]);
        send(&mut app, Message::ProjectTyped);
        assert!(edit(&app).is_some_and(|it| it.3), "it needs a name");
        send(&mut app, Message::ProjectName("app".into()));
        send(&mut app, Message::ProjectFolder("srv".into()));
        send(&mut app, Message::Press(Control::SaveProject));
        assert!(edit(&app).is_some_and(|it| it.3) && app.projects.all().is_empty(), "that is no whole path");
        // It is kept while something else is looked at.
        send(&mut app, Message::Press(Control::Part(Part::Files)));
        assert_eq!(app.new_project(), None);
        send(&mut app, Message::Press(Control::Part(Part::Projects)));
        send(&mut app, Message::ProjectFolder("/srv/".into()));
        send(&mut app, Message::Press(Control::SaveProject));
        assert_eq!((edit(&app), shown(&app)[..2].to_vec()), (None, vec!["app <".to_owned(), " /srv".into()]));
        assert_eq!(app.focus, Some(Control::Tree));
        send(&mut app, Message::Press(Control::NewProject));
        key(&mut app, Key::Escape);
        assert_eq!((edit(&app), app.focus), (None, Some(Control::Tree)));
    }

    #[test]
    fn a_folder_is_added_and_a_name_changed() {
        let (mut app, _mailbox, ids) = with_projects("projects-edit");
        send(&mut app, Message::ProjectMenu(ids[1].clone(), Point::ORIGIN));
        choose(&mut app, "Add Folder…");
        assert_eq!(shown(&app)[6..], ["none <", " []"]);
        send(&mut app, Message::ProjectFolder("data".into()));
        send(&mut app, Message::ProjectTyped);
        assert_eq!((shown(&app)[7..].to_vec(), app.focus), (vec![" [data]".to_owned(), " !".into()], Some(Control::ProjectFolder)));
        // Going on to something else gives up what can't be, and takes what can.
        send(&mut app, Message::InField(Control::ProjectFolder, false));
        assert_eq!((shown(&app)[7..].to_vec(), told(&app).as_str()), (vec![" none".to_owned()], "Connected: "));
        for (folder, is_taken) in [("data", false), ("/data", true)] {
            send(&mut app, Message::Notification(notifications::Message::Clear));
            send(&mut app, Message::Choose(Action::Project(Does::AddFolder(ids[1].clone()))));
            send(&mut app, Message::ProjectFolder(folder.into()));
            send(&mut app, Message::InField(Control::ProjectFolder, false));
            assert_eq!((app.edit.is_none(), app.notifications.all().is_empty()), (true, is_taken));
        }
        assert_eq!(shown(&app)[7..], [" /data", "  …"]);
        app.choose_project(&ids[0]);
        app.focus = Some(Control::Tree);
        key(&mut app, Key::Rename);
        send(&mut app, Message::ProjectName("lost".into()));
        key(&mut app, Key::Escape);
        assert_eq!(shown(&app)[0], "app <");
        key(&mut app, Key::Rename);
        send(&mut app, Message::ProjectName("kept".into()));
        key(&mut app, Key::Tab { back: false });
        assert_eq!((shown(&app)[0].as_str(), app.projects.all()[0].name.as_str()), ("kept <", "kept"));
    }

    #[test]
    fn the_window_is_for_the_one_that_is_open() {
        let (mut app, mailbox, ids) = with_projects("projects-open");
        app.middle.open("d", "/elsewhere");
        send(&mut app, Message::Project(ids[0].clone()));
        assert!(app.layout.project.is_none() && app.machine() == Some("d") && app.layout.is_open(Side::Machines), "once is a look");
        send(&mut app, Message::Project(ids[0].clone()));
        assert_eq!((app.layout.part, app.open_one().map(|it| it.name.as_str())), (Part::Project, Some("app")));
        assert!(!app.layout.is_open(Side::Machines) && app.middle.panes.is_empty());
        assert_eq!(shown(&app), ["/srv/app", " src", " a.rs", "/opt/lib", " b.rs"].map(|it| format!(" {it}")));
        // A file of it.
        app.focus = Some(Control::Tree);
        key(&mut app, Key::Towards(Towards::First));
        key(&mut app, Key::Towards(Towards::Last));
        while next(&mailbox).is_some() {}
        key(&mut app, Key::Enter);
        assert!(matches!(next(&mailbox), Some(Command::Read { machine, path, .. }) if machine == "d" && path == "/opt/lib/b.rs"));
        // Another server can still be looked at.
        send(&mut app, Message::Machine("s".into()));
        assert_eq!((app.layout.part, app.machine(), app.middle.project()), (Part::Files, Some("s"), Some(ids[0].as_str())));
        // The next start is in it, too.
        let mut next = App::new(app.access.clone(), None, 1.0);
        assert_eq!((next.middle.project(), next.middle.shown().map(|(_, tab)| tab.name())), (Some(ids[0].as_str()), Some("b.rs")));
        let parts = [Part::Files, Part::Projects, Part::Project, Part::Settings];
        assert_eq!(next.parts().collect::<Vec<_>>(), parts);
        next.focus = Some(Control::Project);
        key(&mut next, Key::Enter);
        assert_eq!((next.middle.project(), next.layout.part, next.parts().count()), (None, Part::Files, 3));
        assert!(next.layout.is_open(Side::Machines));
        assert_eq!(next.middle.shown().map(|(_, tab)| tab.name()), Some("elsewhere"));
    }

    #[test]
    fn terminals_start_in_its_folder() {
        let (mut app, _mailbox, ids) = with_projects("projects-terminal");
        app.layout.accounts = [("d".to_owned(), "ada".to_owned()), ("s".to_owned(), "ada".to_owned())].into();
        app.open_project(&ids[0]);
        // These machines don't open any, so this goes as far as the question whether one can be.
        let folder = |app: &App| app.open_one().filter(|it| Some(it.machine.as_str()) == app.machine()).and_then(|it| it.folders.first().cloned());
        assert_eq!(folder(&app).as_deref(), Some("/srv/app"));
        send(&mut app, Message::Shortcut(Shortcut::Terminal, Reach::Everywhere));
        assert!(told(&app).starts_with("Can't open a terminal: den doesn't open terminals"), "{}", told(&app));
        app.choose("s");
        assert_eq!(folder(&app), None, "that folder is on another machine");
    }

    #[test]
    fn deleting_one_says_what_is_lost() {
        let (mut app, mailbox, ids) = with_projects("projects-delete");
        app.open_project(&ids[0]);
        app.middle.open("d", "/srv/app/a.rs");
        send(&mut app, Message::Released);
        let id = loop {
            match next(&mailbox) {
                Some(Command::Read { id, .. }) => break id,
                Some(_) => {}
                None => panic!("it is read"),
            }
        };
        hear(&mut app, Event::Answer(Answer::Read { id, answer: Ok(crate::tabs::tests::read("text", "v0")) }));
        typed(&mut app, "more ");
        app.leave_project();
        assert_eq!((app.middle.unsaved().count(), app.middle.count(&ids[0])), (1, (1, 0)), "it isn't lost by leaving");
        app.layout.part = Part::Projects;
        app.focus = Some(Control::Tree);
        app.choose_project(&ids[0]);
        app.open_project(&ids[0]);
        app.show_part(Part::Projects);
        key(&mut app, Key::Delete);
        let Some(Front::Question(question)) = &app.front else { panic!("a question") };
        assert!(question.says.contains("not any files") && question.says.contains("1 file in it has changes"), "{}", question.says);
        key(&mut app, Key::Enter);
        assert_eq!(app.projects.all().len(), 2, "Enter alone doesn't do it");
        key(&mut app, Key::Delete);
        choose(&mut app, "Delete");
        assert_eq!((shown(&app), app.middle.unsaved().count()), (vec!["none <".to_owned(), " none".into()], 0));
        assert!(app.layout.project.is_none() && app.middle.project().is_none() && app.layout.is_open(Side::Machines));
        key(&mut app, Key::Delete);
        choose(&mut app, "Delete");
        assert_eq!((shown(&app).len(), app.layout.chosen.as_deref()), (0, None));
        assert!(App::new(app.access.clone(), None, 1.0).projects.all().is_empty());
    }

    #[test]
    fn its_folders_follow_the_files() {
        let (mut app, mailbox, ids) = with_projects("projects-rename");
        send(&mut app, Message::Machine("d".into()));
        listed(&mut app, "/", &["srv/", "opt/"]);
        send(&mut app, tree_menu("/srv"));
        choose(&mut app, "Rename");
        send(&mut app, Message::Naming("data".into()));
        send(&mut app, Message::Named);
        let (id, ..) = change(&mailbox);
        changed(&mut app, id, Ok(()));
        app.show_part(Part::Projects);
        assert_eq!(shown(&app)[..3], ["app", " /data/app", "  src"]);
        assert_eq!(App::new(app.access.clone(), None, 1.0).projects.all()[0].folders, ["/data/app", "/opt/lib"]);
        // A new file in the project shows in the files as well.
        app.choose_tree(&Of::Project(ids[0].clone()));
        send(&mut app, Message::Choose(Action::Name(crate::files::Named::NewFile { folder: "/data/app".into() })));
        send(&mut app, Message::Naming("new".into()));
        send(&mut app, Message::Named);
        let (id, asked, _) = change(&mailbox);
        assert_eq!(asked, Change::NewFile { path: "/data/app/new".into() });
        changed(&mut app, id, Ok(()));
        assert_eq!(selected(&app), "new");
        // The project is gone before the machine answers.
        key(&mut app, Key::Towards(Towards::First));
        send(&mut app, Message::Choose(Action::Change { of: Of::Project(ids[0].clone()), machine: "d".into(), change: asked, force: false }));
        let (id, ..) = change(&mailbox);
        app.forget_project(&ids[0]);
        changed(&mut app, id, Ok(()));
    }

    #[test]
    fn it_goes_with_its_machine() {
        let (mut app, mailbox, ids) = with_projects("projects-machine");
        hear(&mut app, Event::Machines(vec![machine("D", "den", true), machine("s", "studio", true)]));
        assert_eq!(app.projects.all()[0].machine, "D");
        let asked: Vec<String> = std::iter::from_fn(|| next(&mailbox)).map(|it| if let Command::List { machine, path } = it { format!("{machine}:{path}") } else { panic!("{it:?}") }).collect();
        assert_eq!(asked, ["D:/srv/app", "D:/opt/lib"]);
        send(&mut app, Message::ProjectMenu(ids[0].clone(), Point::new(5.0, 6.0)));
        choose(&mut app, "Move to Another Server…");
        let Some(Front::Menu(menu)) = &app.front else { panic!("a menu") };
        assert_eq!((menu.at, menu.items.len()), (Point::new(5.0, 6.0), 1), "in its place");
        choose(&mut app, "studio");
        assert_eq!((app.projects.all()[0].machine.as_str(), app.machine()), ("s", Some("s")));
        assert_eq!(shown(&app)[..3], ["app <", " /srv/app", "  …"]);
    }
}

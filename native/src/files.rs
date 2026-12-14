//! The folders of a machine, as a tree. Every folder is read when it is first shown, and again
//! when the connection has been away.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::connection::Change;
use crate::paths;

/// An agent stops at this many names. Until v0.0.58 it didn't say so (compute-agent,
/// pkg/dirbrowse).
const MOST: usize = 5_000;

/// What is in a folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listing {
    pub entries: Vec<Entry>,
    /// There is more than that.
    pub is_cut: bool,
}

/// One thing in a folder, as in `dir_list_response`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: Kind,
    #[serde(default)]
    pub size: u64,
    #[serde(default, rename = "isSymlink")]
    pub is_link: bool,
    #[serde(default, rename = "linkTarget")]
    pub target: String,
}

/// For a link, what it leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Dir,
    File,
}

/// What is remembered of a machine's files between starts. What is in the folders is not.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// The folder at the top.
    pub root: String,
    /// The folders that are open, also in ones that aren't.
    pub open: BTreeSet<String>,
}

#[derive(Debug, Default)]
struct Folder {
    entries: Option<Vec<Entry>>,
    is_cut: bool,
    problem: Option<String>,
    /// It was asked for, and there is no answer yet.
    asked: bool,
    /// What is here may have changed meanwhile.
    is_old: bool,
}

/// What a name is typed for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Named {
    NewFile { folder: String },
    NewFolder { folder: String },
    Rename { path: String },
}

impl Named {
    /// The folder that the name is for.
    fn folder(&self) -> &str {
        match self {
            Named::NewFile { folder } | Named::NewFolder { folder } => folder,
            Named::Rename { path } => paths::parent(path).unwrap_or(path),
        }
    }

    /// The name that it has now.
    fn now(&self) -> &str {
        match self {
            Named::NewFile { .. } | Named::NewFolder { .. } => "",
            Named::Rename { path } => paths::name(path),
        }
    }
}

/// A name that is being typed in the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Naming {
    pub named: Named,
    pub typed: String,
    /// Why that can't be its name.
    pub problem: Option<String>,
    /// The machine was asked for it, and hasn't answered.
    pub is_asked: bool,
    /// What is renamed, or would be there.
    pub kind: Kind,
}

/// What a tree is about.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Of {
    /// All files of a machine, by its id.
    Machine(String),
    /// The folders of a project, by its id.
    Project(String),
}

/// What is at the top of a tree.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Top {
    /// What is in this folder.
    In(String),
    /// These folders, none of them in another one.
    Each(Vec<String>),
}

#[derive(Debug)]
pub struct Tree {
    top: Top,
    /// The folders that are open, also in ones that aren't.
    pub open: BTreeSet<String>,
    folders: BTreeMap<String, Folder>,
    selected: Option<String>,
    naming: Option<Naming>,
}

/// A line of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row<'a> {
    pub depth: usize,
    pub what: What<'a>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What<'a> {
    Entry { path: String, entry: &'a Entry, is_open: bool, is_selected: bool },
    /// One of the folders at the top.
    Folder { path: &'a str, is_open: bool, is_selected: bool },
    /// Where the name is typed.
    Naming(&'a Naming),
    Reading,
    Empty,
    Problem(&'a str),
    /// The machine may have left some out.
    More(usize),
}

impl Tree {
    pub fn new(place: Place) -> Tree {
        Tree { top: Top::In(place.root), open: place.open, folders: BTreeMap::new(), selected: None, naming: None }
    }

    /// One with these folders at the top, of which some are open.
    pub fn with(folders: Vec<String>, open: BTreeSet<String>) -> Tree {
        Tree { top: Top::Each(folders), ..Tree::new(Place { root: String::new(), open }) }
    }

    /// The folder that it shows the inside of.
    pub fn root(&self) -> Option<&str> {
        match &self.top {
            Top::In(root) => Some(root),
            Top::Each(_) => None,
        }
    }

    /// What is remembered of it, if it is a machine's.
    pub fn place(&self) -> Option<Place> {
        Some(Place { root: self.root()?.to_owned(), open: self.open.clone() })
    }

    fn is_at_the_top(&self, path: &str) -> bool {
        matches!(&self.top, Top::Each(folders) if folders.iter().any(|it| it == path))
    }

    /// Other folders are at the top. New ones are open.
    pub fn set_folders(&mut self, folders: Vec<String>) {
        let Top::Each(before) = std::mem::replace(&mut self.top, Top::Each(folders.clone())) else { unreachable!("a machine's tree has one folder") };
        self.open.extend(folders.iter().filter(|it| !before.contains(it)).cloned());
        let is_in = |path: &str| folders.iter().any(|it| it == path || paths::is_within(path, it));
        self.open.retain(|path| is_in(path));
        self.folders.retain(|path, _| is_in(path));
        self.selected.take_if(|path| !is_in(path));
        self.naming.take_if(|naming| !is_in(naming.named.folder()));
    }

    /// The folders to ask the machine for now. They count as asked for.
    pub fn wanted(&mut self) -> Vec<String> {
        let mut wanted = Vec::new();
        let mut look = match &self.top {
            Top::In(root) => vec![root.clone()],
            Top::Each(folders) => folders.iter().filter(|it| self.open.contains(*it)).rev().cloned().collect(),
        };
        while let Some(path) = look.pop() {
            let folder = self.folders.entry(path.clone()).or_default();
            if !folder.asked && (folder.is_old || (folder.entries.is_none() && folder.problem.is_none())) {
                folder.asked = true;
                wanted.push(path.clone());
            }
            for entry in folder.entries.iter().flatten().filter(|entry| entry.kind == Kind::Dir) {
                let inside = paths::join(&path, &entry.name);
                if self.open.contains(&inside) {
                    look.push(inside);
                }
            }
        }
        wanted
    }

    pub fn received(&mut self, path: &str, answer: Result<Listing, String>) {
        let Some(folder) = self.folders.get_mut(path) else { return };
        folder.asked = false;
        folder.is_old = false;
        (folder.entries, folder.problem) = match answer {
            Ok(Listing { mut entries, is_cut }) => {
                folder.is_cut = is_cut || entries.len() >= MOST;
                sort(&mut entries);
                (Some(entries), None)
            }
            Err(why) => (None, Some(why)),
        };
        if let Some(selected) = &self.selected
            && paths::parent(selected) == Some(path)
            && self.entry(selected).is_none()
            && !self.is_at_the_top(selected)
        {
            self.selected = None;
        }
        let named = self.naming.as_ref().filter(|naming| naming.named.folder() == path);
        if let Some(Naming { named: Named::Rename { path }, .. }) = named
            && self.entry(path).is_none()
        {
            self.naming = None;
        }
    }

    /// Everything is read again as soon as that is possible. What is there stays until then.
    pub fn read_again(&mut self) {
        for folder in self.folders.values_mut() {
            folder.asked = false;
            folder.is_old = true;
        }
    }

    /// What is in this folder is read again, and nothing else.
    pub fn read_folder(&mut self, path: &str) {
        if let Some(folder) = self.folders.get_mut(path) {
            folder.asked = false;
            folder.is_old = true;
        }
        self.open.insert(path.to_owned());
    }

    /// The folder that this is in is read again.
    pub fn read_around(&mut self, path: &str) {
        if let Some(folder) = paths::parent(path).and_then(|folder| self.folders.get_mut(folder)) {
            // An answer that is on its way may be from before.
            folder.asked = false;
            folder.is_old = true;
        }
    }

    /// Opens another folder at the top.
    pub fn go(&mut self, root: String) {
        self.top = Top::In(root);
        self.selected = None;
        self.naming = None;
        self.read_again();
    }

    pub fn is_reading(&self) -> bool {
        self.folders.values().any(|folder| folder.asked)
    }

    pub fn selected(&self) -> Option<(&str, &Entry)> {
        let path = self.selected.as_deref()?;
        Some((path, self.entry(path)?))
    }

    /// Also when that is a folder at the top, which isn't an entry of another one.
    pub fn selected_path(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    pub fn entry(&self, path: &str) -> Option<&Entry> {
        let folder = paths::parent(path)?;
        self.folders.get(folder)?.entries.iter().flatten().find(|entry| paths::join(folder, &entry.name) == path)
    }

    pub fn select(&mut self, path: &str) {
        self.selected = Some(path.to_owned());
    }

    pub fn unselect(&mut self) {
        self.selected = None;
    }

    /// Selects it, and opens or closes it if it is a folder.
    pub fn press(&mut self, path: &str) {
        self.select(path);
        if self.is_at_the_top(path) || self.entry(path).is_some_and(|entry| entry.kind == Kind::Dir) {
            self.open(path, !self.open.contains(path));
        }
    }

    fn open(&mut self, path: &str, yes: bool) {
        if !yes {
            self.open.remove(path);
            return;
        }
        self.open.insert(path.to_owned());
        // It didn't work before, and opening it once more is another try.
        if let Some(folder) = self.folders.get_mut(path)
            && folder.problem.is_some()
        {
            folder.is_old = true;
        }
    }

    /// A name can be typed for this now. New things are shown in their folder, so that opens.
    pub fn name(&mut self, named: Named) {
        let kind = match &named {
            Named::NewFile { .. } => Kind::File,
            Named::NewFolder { .. } => Kind::Dir,
            Named::Rename { path } => match self.entry(path) {
                Some(entry) => entry.kind,
                // It went away while the menu was there.
                None => return,
            },
        };
        match &named {
            Named::NewFile { folder } | Named::NewFolder { folder } if Some(folder.as_str()) != self.root() => {
                let folder = folder.clone();
                self.open(&folder, true);
            }
            Named::NewFile { .. } | Named::NewFolder { .. } => {}
            Named::Rename { path } => self.selected = Some(path.clone()),
        }
        let typed = named.now().to_owned();
        self.naming = Some(Naming { named, typed, problem: None, is_asked: false, kind });
    }

    pub fn naming(&self) -> Option<&Naming> {
        self.naming.as_ref()
    }

    pub fn typed(&mut self, name: String) {
        // Once the machine was asked, it is too late for another name.
        if let Some(naming) = self.naming.as_mut().filter(|naming| !naming.is_asked) {
            naming.typed = name;
            naming.problem = None;
        }
    }

    pub fn stop_naming(&mut self) {
        self.naming = None;
    }

    /// What the typed name leads to. The name is done with if there is nothing to do; if it
    /// can't be had, it says why.
    pub fn named(&mut self) -> Option<Change> {
        let naming = self.naming.as_ref().filter(|naming| !naming.is_asked)?;
        let (folder, now) = (naming.named.folder().to_owned(), naming.named.now());
        let name = naming.typed.trim().to_owned();
        if name.is_empty() || naming.typed == now {
            self.naming = None;
            return None;
        }
        let path = paths::join(&folder, &name);
        let is_taken = name != now && self.entry(&path).is_some();
        let checked = paths::check_name(&folder, &name).and_then(|()| if is_taken { Err(format!("{name} is there already")) } else { Ok(()) });
        let naming = self.naming.as_mut().expect("it was there just now");
        if let Err(why) = checked {
            naming.problem = Some(why);
            return None;
        }
        naming.is_asked = true;
        Some(match &naming.named {
            Named::NewFile { .. } => Change::NewFile { path },
            Named::NewFolder { .. } => Change::NewFolder { path },
            Named::Rename { path: from } => Change::Rename { from: from.clone(), to: path },
        })
    }

    /// Whether the typed name is what this change is for.
    pub fn is_naming(&self, change: &Change) -> bool {
        let Some(naming) = &self.naming else { return false };
        match (&naming.named, change) {
            (Named::NewFile { folder }, Change::NewFile { path }) | (Named::NewFolder { folder }, Change::NewFolder { path }) => {
                paths::join(folder, naming.typed.trim()) == *path
            }
            (Named::Rename { path }, Change::Rename { from, .. }) => path == from,
            _ => false,
        }
    }

    /// The machine is asked for it once more.
    pub fn is_asked_again(&mut self, change: &Change) {
        if self.is_naming(change) {
            let naming = self.naming.as_mut().expect("it was there just now");
            (naming.is_asked, naming.problem) = (true, None);
        }
    }

    /// The machine didn't do what the name was for. Another name may help.
    pub fn not_named(&mut self, why: String) {
        if let Some(naming) = self.naming.as_mut().filter(|naming| naming.is_asked) {
            naming.is_asked = false;
            naming.problem = Some(why);
        }
    }

    /// The machine has done this. What is shown is changed at once, and read again as well.
    pub fn changed(&mut self, change: &Change) {
        let (path, added) = match change {
            Change::NewFile { path } => (path, Some(new(path, Kind::File))),
            Change::NewFolder { path } => (path, Some(new(path, Kind::Dir))),
            Change::Delete { path } => {
                let next = self.beside(path);
                self.selected = self.selected.take().and_then(|selected| if selected == *path || paths::is_within(&selected, path) { next } else { Some(selected) });
                self.open.retain(|open| open != path && !paths::is_within(open, path));
                self.folders.retain(|folder, _| folder != path && !paths::is_within(folder, path));
                (path, None)
            }
            Change::Rename { from, to } => {
                let entry = self.entry(from).map(|entry| Entry { name: paths::name(to).to_owned(), ..entry.clone() });
                let now = |path: String| paths::moved(&path, from, to).unwrap_or(path);
                if let Top::Each(folders) = &mut self.top {
                    *folders = std::mem::take(folders).into_iter().map(now).collect();
                }
                self.selected = self.selected.take().map(now);
                self.open = std::mem::take(&mut self.open).into_iter().map(now).collect();
                // What was asked for under the old name won't be answered under the new one.
                let move_folder = |(path, folder): (String, Folder)| match paths::moved(&path, from, to) {
                    Some(path) => (path, Folder { asked: false, is_old: true, ..folder }),
                    None => (path, folder),
                };
                self.folders = std::mem::take(&mut self.folders).into_iter().map(move_folder).collect();
                self.take_out(from);
                (to, entry)
            }
        };
        self.take_out(path);
        let entries = paths::parent(path).and_then(|folder| self.folders.get_mut(folder)?.entries.as_mut());
        if let (Some(added), Some(entries)) = (added, entries) {
            entries.push(added);
            sort(entries);
        }
        self.read_around(path);
    }

    fn take_out(&mut self, path: &str) {
        if let Some(entries) = paths::parent(path).and_then(|folder| self.folders.get_mut(folder)?.entries.as_mut()) {
            entries.retain(|entry| entry.name != paths::name(path));
        }
    }

    /// The line after it, the one before if that was the last, or the folder it is in.
    fn beside(&self, path: &str) -> Option<String> {
        let folder = paths::parent(path)?;
        let names: Vec<&str> = self.folders.get(folder)?.entries.iter().flatten().map(|entry| entry.name.as_str()).collect();
        let at = names.iter().position(|name| *name == paths::name(path))?;
        let next = names.get(at + 1).or(at.checked_sub(1).map(|before| &names[before]));
        next.map(|name| paths::join(folder, name)).or((Some(folder) != self.root()).then(|| folder.to_owned()))
    }

    pub fn rows(&self) -> Vec<Row<'_>> {
        let mut rows = Vec::new();
        match &self.top {
            Top::In(root) => self.add_rows(root, 0, &mut rows),
            Top::Each(folders) => {
                for path in folders {
                    let is_open = self.open.contains(path);
                    let is_selected = self.selected.as_ref() == Some(path);
                    rows.push(Row { depth: 0, what: What::Folder { path, is_open, is_selected } });
                    if is_open {
                        self.add_rows(path, 1, &mut rows);
                    }
                }
            }
        }
        rows
    }

    fn add_naming<'a>(naming: &'a Naming, depth: usize, rows: &mut Vec<Row<'a>>) {
        rows.push(Row { depth, what: What::Naming(naming) });
        if let Some(why) = &naming.problem {
            rows.push(Row { depth, what: What::Problem(why) });
        }
    }

    fn add_rows<'a>(&'a self, path: &str, depth: usize, rows: &mut Vec<Row<'a>>) {
        let naming = self.naming.as_ref().filter(|naming| naming.named.folder() == path);
        let new = naming.filter(|naming| !matches!(naming.named, Named::Rename { .. }));
        if let Some(new) = new {
            Self::add_naming(new, depth, rows);
        }
        let folder = self.folders.get(path);
        if let Some(why) = folder.and_then(|folder| folder.problem.as_deref()) {
            rows.push(Row { depth, what: What::Problem(why) });
            return;
        }
        let Some((entries, is_cut)) = folder.and_then(|folder| Some((folder.entries.as_ref()?, folder.is_cut))) else {
            rows.push(Row { depth, what: What::Reading });
            return;
        };
        if entries.is_empty() && new.is_none() {
            rows.push(Row { depth, what: What::Empty });
        }
        for entry in entries {
            let inside = paths::join(path, &entry.name);
            let is_open = entry.kind == Kind::Dir && self.open.contains(&inside);
            let is_selected = self.selected.as_ref() == Some(&inside);
            match naming {
                Some(naming) if naming.named == (Named::Rename { path: inside.clone() }) => Self::add_naming(naming, depth, rows),
                _ => rows.push(Row { depth, what: What::Entry { path: inside.clone(), entry, is_open, is_selected } }),
            }
            if is_open {
                self.add_rows(&inside, depth + 1, rows);
            }
        }
        if is_cut {
            rows.push(Row { depth, what: What::More(entries.len()) });
        }
    }

    /// The row that has to be in view: where a name is typed, or what is selected.
    pub fn row_in_view(&self) -> Option<usize> {
        let naming = self.rows().iter().position(|row| matches!(row.what, What::Naming(_)));
        naming.or_else(|| self.selected_row())
    }

    /// The row of what is selected, if it is in an open folder.
    pub fn selected_row(&self) -> Option<usize> {
        self.rows().iter().position(|row| matches!(row.what, What::Entry { is_selected: true, .. } | What::Folder { is_selected: true, .. }))
    }

    /// The arrow keys.
    pub fn step(&mut self, towards: Towards) {
        let rows = self.rows();
        let paths: Vec<(String, bool, bool)> = rows
            .iter()
            .filter_map(|row| match &row.what {
                What::Entry { path, entry, is_open, .. } => Some((path.clone(), entry.kind == Kind::Dir, *is_open)),
                What::Folder { path, is_open, .. } => Some(((*path).to_owned(), true, *is_open)),
                _ => None,
            })
            .collect();
        let Some(last) = paths.len().checked_sub(1) else { return };
        let at = paths.iter().position(|(path, ..)| Some(path) == self.selected.as_ref());
        let Some(at) = at else {
            // Nothing is selected, or it is in a folder that was closed.
            let outside = self.selected.as_ref().and_then(|selected| paths.iter().rposition(|(path, ..)| paths::is_within(selected, path)));
            self.selected = Some(paths[outside.unwrap_or(0)].0.clone());
            return;
        };
        let (path, is_folder, is_open) = &paths[at];
        let to = match towards {
            Towards::Up => at.saturating_sub(1),
            Towards::Down => (at + 1).min(last),
            Towards::First => 0,
            Towards::Last => last,
            Towards::In if *is_folder && !is_open => {
                self.open(path, true);
                return;
            }
            Towards::In => match paths.get(at + 1) {
                Some((next, ..)) if paths::is_within(next, path) => at + 1,
                _ => at,
            },
            Towards::Out if *is_open => {
                self.open(path, false);
                return;
            }
            Towards::Out => paths.iter().position(|(it, ..)| paths::parent(path) == Some(it)).unwrap_or(at),
        };
        self.selected = Some(paths[to].0.clone());
    }
}

fn sort(entries: &mut [Entry]) {
    entries.sort_by_cached_key(|entry| (entry.kind != Kind::Dir, entry.name.to_lowercase(), entry.name.clone()));
}

/// Something that was just made.
fn new(path: &str, kind: Kind) -> Entry {
    Entry { name: paths::name(path).to_owned(), kind, size: 0, is_link: false, target: String::new() }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Towards {
    Up,
    Down,
    /// Into a folder, or out of it.
    In,
    Out,
    First,
    Last,
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn entry(name: &str) -> Entry {
        let (name, kind) = name.strip_suffix('/').map_or((name, Kind::File), |name| (name, Kind::Dir));
        Entry { name: name.into(), kind, size: 0, is_link: false, target: String::new() }
    }

    pub fn entries(names: &[&str]) -> Listing {
        Listing { entries: names.iter().map(|name| entry(name)).collect(), is_cut: false }
    }

    fn tree() -> Tree {
        let mut tree = Tree::new(Place { root: "/".into(), open: BTreeSet::new() });
        assert_eq!(tree.wanted(), ["/"]);
        tree.received("/", Ok(entries(&["b.txt", "srv/", "A.txt", "etc/"])));
        tree
    }

    /// The tree as text: two spaces for each level, `>` for what is selected.
    fn shown(tree: &Tree) -> Vec<String> {
        let line = |row: Row| {
            let words = match row.what {
                What::Entry { entry, is_open, is_selected, .. } => {
                    let sign = if entry.kind == Kind::File { "" } else if is_open { "-" } else { "+" };
                    format!("{sign}{}{}", entry.name, if is_selected { " <" } else { "" })
                }
                What::Folder { path, is_open, is_selected } => format!("{}{path}{}", if is_open { "-" } else { "+" }, if is_selected { " <" } else { "" }),
                What::Naming(Naming { typed, is_asked, .. }) => format!("[{typed}]{}", if *is_asked { "?" } else { "" }),
                What::Reading => "…".into(),
                What::Empty => "(empty)".into(),
                What::Problem(why) => format!("!{why}"),
                What::More(count) => format!("({count})"),
            };
            format!("{}{words}", "  ".repeat(row.depth))
        };
        tree.rows().into_iter().map(line).collect()
    }

    #[test]
    fn folders_come_first_and_open_when_pressed() {
        let mut tree = tree();
        assert_eq!(shown(&tree), ["+etc", "+srv", "A.txt", "b.txt"]);
        assert_eq!(tree.wanted(), [""; 0]);
        tree.press("/srv");
        assert_eq!(shown(&tree), ["+etc", "-srv <", "  …", "A.txt", "b.txt"]);
        assert_eq!(tree.wanted(), ["/srv"]);
        assert!(tree.wanted().is_empty() && tree.is_reading(), "once is enough");
        tree.received("/srv", Ok(Listing::default()));
        assert_eq!(shown(&tree), ["+etc", "-srv <", "  (empty)", "A.txt", "b.txt"]);
        tree.press("/srv");
        assert_eq!(shown(&tree)[1], "+srv <");
        tree.press("/b.txt");
        assert_eq!(tree.selected().map(|(path, entry)| (path, entry.kind)), Some(("/b.txt", Kind::File)));
        // Opened again, it is there at once.
        tree.press("/srv");
        assert!(tree.wanted().is_empty());
    }

    #[test]
    fn a_problem_stays_until_the_next_try() {
        let mut tree = tree();
        tree.press("/etc");
        tree.wanted();
        tree.received("/etc", Err("permission denied".into()));
        assert_eq!(shown(&tree)[1], "  !permission denied");
        assert!(tree.wanted().is_empty(), "it is not asked over and over");
        tree.press("/etc");
        tree.press("/etc");
        assert_eq!(tree.wanted(), ["/etc"]);
    }

    #[test]
    fn after_an_interruption_all_that_is_open_is_read_again() {
        let mut tree = tree();
        for path in ["/srv", "/etc"] {
            tree.press(path);
            tree.wanted();
        }
        tree.received("/srv", Ok(entries(&["www/"])));
        tree.press("/srv/www");
        tree.wanted();
        // Two of them were never answered.
        tree.read_again();
        tree.press("/etc");
        assert_eq!(shown(&tree), ["+etc <", "-srv", "  -www", "    …", "A.txt", "b.txt"], "what was there stays");
        assert_eq!(tree.wanted(), ["/", "/srv", "/srv/www"], "and not what is closed");
        // Meanwhile the folder is gone, and what was selected with it.
        tree.received("/", Ok(entries(&["b.txt"])));
        assert_eq!((shown(&tree), tree.selected()), (vec!["b.txt".to_owned()], None));
        // Closed ones are old too.
        tree.received("/", Ok(entries(&["etc/"])));
        tree.press("/etc");
        assert_eq!(tree.wanted(), ["/etc"]);
    }

    #[test]
    fn what_was_open_opens_again_after_a_start() {
        let open = ["/srv".to_owned(), "/srv/www".into(), "/gone".into()].into();
        let mut tree = Tree::new(Place { root: "/".into(), open });
        assert_eq!(tree.wanted(), ["/"]);
        tree.received("/", Ok(entries(&["srv/"])));
        assert_eq!(tree.wanted(), ["/srv"]);
        tree.received("/srv", Ok(entries(&["www/"])));
        assert_eq!(tree.wanted(), ["/srv/www"]);
        tree.go("/srv/www".into());
        assert_eq!(tree.wanted(), ["/srv/www"]);
        // Something for a folder that nobody knows is no harm.
        tree.received("/nowhere", Ok(Listing::default()));
    }

    #[test]
    fn arrow_keys_walk_the_tree() {
        let mut tree = tree();
        let mut step = |towards, expected: &[&str]| {
            tree.step(towards);
            for path in tree.wanted() {
                tree.received(&path, Ok(entries(&["one", "two/"])));
            }
            assert_eq!(shown(&tree), expected, "{towards:?}");
        };
        step(Towards::Down, &["+etc <", "+srv", "A.txt", "b.txt"]);
        step(Towards::Up, &["+etc <", "+srv", "A.txt", "b.txt"]);
        step(Towards::In, &["-etc <", "  +two", "  one", "+srv", "A.txt", "b.txt"]);
        step(Towards::In, &["-etc", "  +two <", "  one", "+srv", "A.txt", "b.txt"]);
        step(Towards::Down, &["-etc", "  +two", "  one <", "+srv", "A.txt", "b.txt"]);
        step(Towards::In, &["-etc", "  +two", "  one <", "+srv", "A.txt", "b.txt"]);
        step(Towards::Out, &["-etc <", "  +two", "  one", "+srv", "A.txt", "b.txt"]);
        step(Towards::Last, &["-etc", "  +two", "  one", "+srv", "A.txt", "b.txt <"]);
        step(Towards::Down, &["-etc", "  +two", "  one", "+srv", "A.txt", "b.txt <"]);
        step(Towards::Out, &["-etc", "  +two", "  one", "+srv", "A.txt", "b.txt <"]);
        step(Towards::First, &["-etc <", "  +two", "  one", "+srv", "A.txt", "b.txt"]);
        step(Towards::Out, &["+etc <", "+srv", "A.txt", "b.txt"]);
    }

    #[test]
    fn keys_go_on_from_a_folder_that_was_closed_around_them() {
        let mut tree = tree();
        tree.press("/srv");
        tree.wanted();
        tree.received("/srv", Ok(entries(&["one"])));
        tree.press("/srv/one");
        tree.open.clear();
        assert_eq!(tree.selected_row(), None);
        tree.step(Towards::Down);
        assert_eq!(tree.selected_row(), Some(1));
    }

    /// With `/srv` open, and in it `www/` and `notes`.
    fn with_srv() -> Tree {
        let mut tree = tree();
        tree.press("/srv");
        tree.wanted();
        tree.received("/srv", Ok(entries(&["www/", "notes"])));
        tree
    }

    #[test]
    fn a_new_thing_is_named_in_its_folder() {
        let mut tree = tree();
        tree.name(Named::NewFile { folder: "/srv".into() });
        assert_eq!(shown(&tree), ["+etc", "-srv", "  []", "  …", "A.txt", "b.txt"], "the folder opens");
        assert_eq!(tree.wanted(), ["/srv"]);
        tree.received("/srv", Ok(Listing::default()));
        tree.typed(" notes ".into());
        assert_eq!(shown(&tree)[1..4], ["-srv", "  [ notes ]", "A.txt"], "it isn't empty");
        let change = tree.named();
        assert_eq!(change, Some(Change::NewFile { path: "/srv/notes".into() }));
        tree.typed("too late".into());
        assert_eq!((shown(&tree)[2].as_str(), tree.named()), ("  [ notes ]?", None), "once is enough");
        tree.not_named("no space".into());
        assert_eq!(shown(&tree)[2..4], ["  [ notes ]", "  !no space"]);
        tree.typed("n".into());
        assert_eq!(shown(&tree)[2..4], ["  [n]", "A.txt"]);
        tree.named();
        tree.stop_naming();
        tree.changed(&Change::NewFile { path: "/srv/n".into() });
        assert_eq!(shown(&tree)[1..4], ["-srv", "  n", "A.txt"], "it is there at once");
        assert_eq!(tree.wanted(), ["/srv"], "and read again");
        // At the top.
        tree.name(Named::NewFolder { folder: "/".into() });
        assert_eq!(shown(&tree)[..2], ["[]", "+etc"]);
        assert_eq!((tree.named(), tree.naming()), (None, None), "nothing typed is nothing to do");
    }

    #[test]
    fn a_name_that_cannot_be() {
        let mut tree = with_srv();
        let mut why = |named: Named, name: &str| {
            tree.name(named);
            tree.typed(name.into());
            assert_eq!(tree.named(), None);
            let problem = tree.naming().and_then(|naming| naming.problem.clone());
            assert!(tree.named().is_none() && problem == tree.naming().and_then(|naming| naming.problem.clone()));
            problem.unwrap_or_default()
        };
        let notes = || Named::Rename { path: "/srv/notes".into() };
        assert!(why(notes(), "www").contains("www is there already"));
        assert!(why(notes(), "a/b").contains("/ in it"));
        assert!(why(Named::NewFolder { folder: "/srv".into() }, "notes").contains("notes is there already"));
        assert_eq!(why(notes(), "notes"), "", "that is its name");
        assert_eq!(why(Named::Rename { path: "/gone".into() }, "x"), "");
        assert_eq!(tree.naming(), None);
    }

    #[test]
    fn what_is_renamed_takes_all_in_it_along() {
        let mut tree = with_srv();
        tree.press("/srv/www");
        assert_eq!(tree.wanted(), ["/srv/www"]);
        tree.received("/srv/www", Ok(entries(&["one"])));
        tree.press("/srv/www/one");
        tree.name(Named::Rename { path: "/srv".into() });
        assert_eq!(shown(&tree), ["+etc", "[srv]", "  -www", "    one", "  notes", "A.txt", "b.txt"], "the name stands in its place");
        assert_eq!(tree.row_in_view(), Some(1));
        tree.typed("data".into());
        let change = tree.named().expect("it is renamed");
        assert_eq!(change, Change::Rename { from: "/srv".into(), to: "/data".into() });
        tree.changed(&change);
        tree.stop_naming();
        assert_eq!(shown(&tree), ["-data <", "  -www", "    one", "  notes", "+etc", "A.txt", "b.txt"]);
        assert_eq!(tree.open, ["/data".to_owned(), "/data/www".into()].into());
        assert_eq!(tree.wanted(), ["/", "/data", "/data/www"]);
        // Something else was quicker.
        tree.name(Named::Rename { path: "/data".into() });
        tree.received("/", Ok(entries(&["etc/"])));
        assert_eq!((shown(&tree), tree.naming()), (vec!["+etc".to_owned()], None));
    }

    #[test]
    fn what_is_deleted_leaves_the_keyboard_beside_it() {
        let mut tree = with_srv();
        let mut delete = |path: &str| {
            tree.changed(&Change::Delete { path: path.into() });
            (shown(&tree), tree.open.len())
        };
        assert_eq!(delete("/b.txt").0, ["+etc", "-srv <", "  +www", "  notes", "A.txt"]);
        tree.press("/srv/www");
        let mut delete = |path: &str| {
            tree.changed(&Change::Delete { path: path.into() });
            (shown(&tree), tree.open.len())
        };
        assert_eq!(delete("/srv/www"), (["+etc", "-srv", "  notes <", "A.txt"].map(str::to_owned).to_vec(), 1));
        assert_eq!(delete("/srv/notes").0, ["+etc", "-srv <", "  (empty)", "A.txt"]);
        assert_eq!(delete("/srv"), (["+etc", "A.txt <"].map(str::to_owned).to_vec(), 0));
        assert_eq!(delete("/A.txt").0, ["+etc <"]);
        assert_eq!(delete("/etc").0, ["(empty)"]);
        assert_eq!(tree.selected(), None);
    }

    #[test]
    fn a_folder_that_was_cut_short_says_so() {
        let mut tree = tree();
        let mut last = |names: &[&str], is_cut| {
            tree.read_again();
            tree.wanted();
            tree.received("/", Ok(Listing { is_cut, ..entries(names) }));
            shown(&tree).last().cloned()
        };
        assert_eq!(last(&["a", "b"], true).as_deref(), Some("(2)"));
        assert_eq!(last(&["a", "b"], false).as_deref(), Some("b"));
        // Older agents don't say it.
        let names: Vec<String> = (0..MOST).map(|i| format!("{i:04}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        assert_eq!(last(&names, false).as_deref(), Some("(5000)"));
    }

    #[test]
    fn folders_of_a_project() {
        let mut tree = Tree::with(vec!["/srv/app".into(), "/opt/lib".into()], BTreeSet::new());
        assert_eq!((shown(&tree), tree.wanted()), (vec!["+/srv/app".to_owned(), "+/opt/lib".into()], vec![]));
        tree.press("/srv/app");
        assert_eq!(tree.wanted(), ["/srv/app"]);
        tree.received("/srv/app", Ok(entries(&["src/", "a.rs"])));
        assert_eq!(shown(&tree), ["-/srv/app <", "  +src", "  a.rs", "+/opt/lib"]);
        assert!(tree.selected().is_none() && tree.selected_path() == Some("/srv/app"), "it can't be renamed or deleted from here");
        for (towards, at) in [(Towards::Down, "/srv/app/src"), (Towards::Last, "/opt/lib"), (Towards::Out, "/opt/lib"), (Towards::Up, "/srv/app/a.rs"), (Towards::Out, "/srv/app")] {
            tree.step(towards);
            assert_eq!(tree.selected_path(), Some(at), "{towards:?}");
        }
        // A new thing at the top of one.
        tree.name(Named::NewFile { folder: "/opt/lib".into() });
        assert_eq!(shown(&tree)[3..], ["-/opt/lib", "  []", "  …"]);
        tree.set_folders(vec!["/srv/app".into(), "/new".into()]);
        assert_eq!(shown(&tree), ["-/srv/app <", "  +src", "  a.rs", "-/new", "  …"]);
        assert!(tree.naming().is_none() && tree.wanted() == ["/new"]);
        // It goes where its folder goes.
        tree.changed(&Change::Rename { from: "/srv".into(), to: "/data".into() });
        assert_eq!(shown(&tree)[..2], ["-/data/app <", "  +src"]);
        tree.set_folders(vec!["/new".into()]);
        assert_eq!((tree.selected_path(), tree.open.len()), (None, 1));
    }

    #[test]
    fn entries_are_read() {
        let json = r#"[{"name":"src","type":"dir"},{"name":"now","type":"file","size":7,"mode":"Lrwxrwxrwx","modTime":"2026-12-13T10:00:00Z","isSymlink":true,"linkTarget":"v2"}]"#;
        let read: Vec<Entry> = serde_json::from_str(json).expect("entries");
        assert_eq!(read[0], entry("src/"));
        assert_eq!((read[1].size, read[1].is_link, read[1].target.as_str()), (7, true, "v2"));
    }
}

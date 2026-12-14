//! The folders of a machine, as a tree. Every folder is read when it is first shown, and again
//! when the connection has been away.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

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

#[derive(Debug)]
pub struct Tree {
    pub place: Place,
    folders: BTreeMap<String, Folder>,
    selected: Option<String>,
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
    Reading,
    Empty,
    Problem(&'a str),
    /// The machine may have left some out.
    More(usize),
}

impl Tree {
    pub fn new(place: Place) -> Tree {
        Tree { place, folders: BTreeMap::new(), selected: None }
    }

    /// The folders to ask the machine for now. They count as asked for.
    pub fn wanted(&mut self) -> Vec<String> {
        let mut wanted = Vec::new();
        let mut look = vec![self.place.root.clone()];
        while let Some(path) = look.pop() {
            let folder = self.folders.entry(path.clone()).or_default();
            if !folder.asked && (folder.is_old || (folder.entries.is_none() && folder.problem.is_none())) {
                folder.asked = true;
                wanted.push(path.clone());
            }
            for entry in folder.entries.iter().flatten().filter(|entry| entry.kind == Kind::Dir) {
                let inside = paths::join(&path, &entry.name);
                if self.place.open.contains(&inside) {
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
                entries.sort_by_cached_key(|entry| (entry.kind != Kind::Dir, entry.name.to_lowercase(), entry.name.clone()));
                (Some(entries), None)
            }
            Err(why) => (None, Some(why)),
        };
        if let Some(selected) = &self.selected
            && paths::parent(selected) == Some(path)
            && self.entry(selected).is_none()
        {
            self.selected = None;
        }
    }

    /// Everything is read again as soon as that is possible. What is there stays until then.
    pub fn read_again(&mut self) {
        for folder in self.folders.values_mut() {
            folder.asked = false;
            folder.is_old = true;
        }
    }

    /// Opens another folder at the top.
    pub fn go(&mut self, root: String) {
        self.place.root = root;
        self.selected = None;
        self.read_again();
    }

    pub fn is_reading(&self) -> bool {
        self.folders.values().any(|folder| folder.asked)
    }

    pub fn selected(&self) -> Option<(&str, &Entry)> {
        let path = self.selected.as_deref()?;
        Some((path, self.entry(path)?))
    }

    fn entry(&self, path: &str) -> Option<&Entry> {
        let folder = paths::parent(path)?;
        self.folders.get(folder)?.entries.iter().flatten().find(|entry| paths::join(folder, &entry.name) == path)
    }

    /// Selects it, and opens or closes it if it is a folder.
    pub fn press(&mut self, path: &str) {
        self.selected = Some(path.to_owned());
        if self.entry(path).is_some_and(|entry| entry.kind == Kind::Dir) {
            self.open(path, !self.place.open.contains(path));
        }
    }

    fn open(&mut self, path: &str, yes: bool) {
        if !yes {
            self.place.open.remove(path);
            return;
        }
        self.place.open.insert(path.to_owned());
        // It didn't work before, and opening it once more is another try.
        if let Some(folder) = self.folders.get_mut(path)
            && folder.problem.is_some()
        {
            folder.is_old = true;
        }
    }

    pub fn rows(&self) -> Vec<Row<'_>> {
        let mut rows = Vec::new();
        self.add_rows(&self.place.root, 0, &mut rows);
        rows
    }

    fn add_rows<'a>(&'a self, path: &str, depth: usize, rows: &mut Vec<Row<'a>>) {
        let folder = self.folders.get(path);
        if let Some(why) = folder.and_then(|folder| folder.problem.as_deref()) {
            rows.push(Row { depth, what: What::Problem(why) });
            return;
        }
        let Some((entries, is_cut)) = folder.and_then(|folder| Some((folder.entries.as_ref()?, folder.is_cut))) else {
            rows.push(Row { depth, what: What::Reading });
            return;
        };
        if entries.is_empty() {
            rows.push(Row { depth, what: What::Empty });
        }
        for entry in entries {
            let inside = paths::join(path, &entry.name);
            let is_open = entry.kind == Kind::Dir && self.place.open.contains(&inside);
            let is_selected = self.selected.as_ref() == Some(&inside);
            rows.push(Row { depth, what: What::Entry { path: inside.clone(), entry, is_open, is_selected } });
            if is_open {
                self.add_rows(&inside, depth + 1, rows);
            }
        }
        if is_cut {
            rows.push(Row { depth, what: What::More(entries.len()) });
        }
    }

    /// The row of what is selected, if it is in an open folder.
    pub fn selected_row(&self) -> Option<usize> {
        self.rows().iter().position(|row| matches!(row.what, What::Entry { is_selected: true, .. }))
    }

    /// The arrow keys.
    pub fn step(&mut self, towards: Towards) {
        let rows = self.rows();
        let paths: Vec<(String, bool, bool)> = rows
            .iter()
            .filter_map(|row| match &row.what {
                What::Entry { path, entry, is_open, .. } => Some((path.clone(), entry.kind == Kind::Dir, *is_open)),
                _ => None,
            })
            .collect();
        let Some(last) = paths.len().checked_sub(1) else { return };
        let at = paths.iter().position(|(path, ..)| Some(path) == self.selected.as_ref());
        let Some(at) = at else {
            // Nothing is selected, or it is in a folder that was closed.
            let outside = self.selected.as_ref().and_then(|selected| paths.iter().rposition(|(path, ..)| is_within(selected, path)));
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
                Some((next, ..)) if is_within(next, path) => at + 1,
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

fn is_within(path: &str, folder: &str) -> bool {
    std::iter::successors(paths::parent(path), |path| paths::parent(path)).any(|it| it == folder)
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
        tree.place.open.clear();
        assert_eq!(tree.selected_row(), None);
        tree.step(Towards::Down);
        assert_eq!(tree.selected_row(), Some(1));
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
    fn entries_are_read() {
        let json = r#"[{"name":"src","type":"dir"},{"name":"now","type":"file","size":7,"mode":"Lrwxrwxrwx","modTime":"2026-12-13T10:00:00Z","isSymlink":true,"linkTarget":"v2"}]"#;
        let read: Vec<Entry> = serde_json::from_str(json).expect("entries");
        assert_eq!(read[0], entry("src/"));
        assert_eq!((read[1].size, read[1].is_link, read[1].target.as_str()), (7, true, "v2"));
    }
}

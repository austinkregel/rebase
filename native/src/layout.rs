//! How the window is divided, and what was open in it. It is remembered between starts, for
//! this device only.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::files::Place;
use crate::kept::{self, Problem};
use crate::middle::Kept;
use crate::panes::Saved;

const FILE: &str = "rebase.json";

/// The width of a column that is folded up.
pub const RAIL: f32 = 26.0;
/// The line between two columns, which can be dragged.
pub const EDGE: f32 = 3.0;
/// How narrow and how wide a column can be.
const LEAST: f32 = 120.0;
const MOST: f32 = 560.0;
/// What the middle always keeps, if the window is wide enough at all.
const MIDDLE_LEAST: f32 = 360.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Machines,
    Files,
    Tools,
}

impl Side {
    const ALL: [Side; 3] = [Side::Machines, Side::Files, Side::Tools];
}

/// What the column with the files is about.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// All files of the chosen machine.
    #[default]
    Files,
    /// All projects.
    Projects,
    /// The project that is open.
    Project,
}

/// What is remembered of a project beside the project itself.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Work {
    /// Whether its folders show in the list of projects.
    pub is_unfolded: bool,
    /// Its folders that are open, and those in them.
    pub open: BTreeSet<String>,
    /// What is open in the middle while the project is.
    pub tabs: Saved<Kept>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Column {
    width: f32,
    is_open: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    machines: Column,
    files: Column,
    tools: Column,
    /// The machine whose files are shown.
    pub machine: Option<String>,
    /// What was open on each machine.
    pub places: BTreeMap<String, Place>,
    /// The open files and terminals without a project, and how the middle is divided.
    #[serde(default)]
    pub tabs: Saved<Kept>,
    /// The account that a terminal was opened with last, for each machine.
    #[serde(default)]
    pub accounts: BTreeMap<String, String>,
    #[serde(default)]
    pub part: Part,
    /// For each project, by its id.
    #[serde(default)]
    pub work: BTreeMap<String, Work>,
    /// The project that was chosen last in their list.
    #[serde(default)]
    pub chosen: Option<String>,
    /// The project that is open. The window is for it alone.
    #[serde(default)]
    pub project: Option<String>,
    /// The machines were folded for it, and come back after it.
    #[serde(default)]
    folded: bool,
}

impl Default for Layout {
    fn default() -> Layout {
        let column = |width, is_open| Column { width, is_open };
        Layout {
            machines: column(190.0, true),
            files: column(230.0, true),
            tools: column(340.0, false),
            machine: None,
            places: BTreeMap::new(),
            tabs: Saved::default(),
            accounts: BTreeMap::new(),
            part: Part::default(),
            work: BTreeMap::new(),
            chosen: None,
            project: None,
            folded: false,
        }
    }
}

impl Layout {
    /// The layout of last time, and what is wrong if that can't be read. It isn't worth
    /// stopping for, but the person should know why everything is back to where it began.
    pub fn load(folder: &Path) -> (Layout, Option<String>) {
        match kept::load(folder, FILE) {
            Ok(layout) => (layout.unwrap_or_default(), None),
            Err(Problem::Damaged) => (Layout::default(), Some("The last layout was damaged, so this is a new one".into())),
            Err(Problem::Unread(why)) => (Layout::default(), Some(format!("The last layout can't be read: {why}"))),
        }
    }

    pub fn save(&self, folder: &Path) -> Result<(), String> {
        kept::save(folder, FILE, self).map_err(|e| format!("The layout can't be saved: {e}"))
    }

    fn column(&self, side: Side) -> Column {
        match side {
            Side::Machines => self.machines,
            Side::Files => self.files,
            Side::Tools => self.tools,
        }
    }

    fn column_mut(&mut self, side: Side) -> &mut Column {
        match side {
            Side::Machines => &mut self.machines,
            Side::Files => &mut self.files,
            Side::Tools => &mut self.tools,
        }
    }

    pub fn is_open(&self, side: Side) -> bool {
        self.column(side).is_open
    }

    pub fn toggle(&mut self, side: Side) {
        let column = self.column_mut(side);
        column.is_open = !column.is_open;
    }

    /// Folds the machines while a project is open, and gives them back as they were.
    pub fn open_project(&mut self, project: Option<String>) {
        let was_open = self.project.is_some();
        match (was_open, project.is_some()) {
            (false, true) => {
                self.folded = self.machines.is_open;
                self.machines.is_open = false;
            }
            (true, false) => self.machines.is_open |= std::mem::take(&mut self.folded),
            _ => {}
        }
        self.project = project;
    }

    /// The width that a column has in a window of this width. In a narrow one the columns give
    /// way to the middle, the last one first, and have their own width again in a wider one.
    pub fn width(&self, side: Side, window: f32) -> f32 {
        let wanted = |side: Side| if self.is_open(side) { self.column(side).width } else { RAIL };
        let least = |side: Side| if self.is_open(side) { LEAST } else { RAIL };
        let mut too_much = Side::ALL.map(wanted).iter().sum::<f32>() + 3.0 * EDGE + MIDDLE_LEAST - window;
        for giving in Side::ALL.into_iter().rev() {
            let gives = too_much.clamp(0.0, wanted(giving) - least(giving));
            if giving == side {
                return wanted(side) - gives;
            }
            too_much -= gives;
        }
        unreachable!("every side is one of them")
    }

    /// Puts the edge of a column where the pointer is.
    pub fn drag(&mut self, side: Side, pointer: f32, window: f32) {
        let width = match side {
            Side::Machines => pointer,
            Side::Files => pointer - self.width(Side::Machines, window) - EDGE,
            Side::Tools => window - pointer,
        };
        let others: f32 = Side::ALL.into_iter().filter(|it| *it != side).map(|it| self.width(it, window)).sum();
        let room = window - others - 3.0 * EDGE - MIDDLE_LEAST;
        self.column_mut(side).width = width.min(room).clamp(LEAST, MOST);
    }
}

#[cfg(test)]
mod tests {
    use sunday_kit::testing::temporary_directory;

    use super::*;

    const WINDOW: f32 = 1504.0;

    fn widths(layout: &Layout, window: f32) -> [f32; 3] {
        Side::ALL.map(|side| layout.width(side, window))
    }

    #[test]
    fn it_is_remembered() {
        let folder = temporary_directory("layout");
        let (mut layout, problem) = Layout::load(&folder);
        assert_eq!((&layout, problem), (&Layout::default(), None));
        layout.toggle(Side::Tools);
        layout.machine = Some("m".into());
        layout.places.insert("m".into(), Place { root: "/srv".into(), open: ["/srv/www".into()].into() });
        layout.tabs = Saved::Tabs { tabs: vec![
            Kept::File { machine: "m".into(), path: "/srv/a".into() },
            Kept::Terminal { machine: "m".into(), user: "ada".into(), session: "s1".into(), number: 2, folder: None },
        ], shown: 1 };
        layout.accounts.insert("m".into(), "ada".into());
        let tabs = Saved::Tabs { tabs: vec![Kept::File { machine: "m".into(), path: "/srv/b".into() }], shown: 0 };
        layout.work.insert("p".into(), Work { is_unfolded: true, open: ["/srv".into()].into(), tabs });
        (layout.part, layout.chosen) = (Part::Project, Some("p".into()));
        layout.open_project(Some("p".into()));
        layout.save(&folder).expect("it can be saved");
        assert_eq!(Layout::load(&folder), (layout, None));

        std::fs::write(folder.join(FILE), "{").expect("it can be written");
        let (layout, problem) = Layout::load(&folder);
        assert!(layout == Layout::default() && problem.is_some_and(|it| it.contains("damaged")));
        assert!(Layout::default().save(Path::new("/nowhere")).is_err());
    }

    #[test]
    fn columns_give_way_to_the_middle() {
        let mut layout = Layout::default();
        assert_eq!(widths(&layout, WINDOW), [190.0, 230.0, RAIL]);
        layout.toggle(Side::Tools);
        assert_eq!(widths(&layout, WINDOW), [190.0, 230.0, 340.0]);
        // The last gives first.
        assert_eq!(widths(&layout, 1000.0), [190.0, 230.0, 211.0]);
        assert_eq!(widths(&layout, 850.0), [190.0, 171.0, 120.0]);
        assert_eq!(widths(&layout, 750.0), [141.0, 120.0, 120.0]);
        assert_eq!(widths(&layout, 600.0), [120.0, 120.0, 120.0]);
        layout.toggle(Side::Machines);
        assert_eq!(widths(&layout, 750.0), [RAIL, 230.0, 125.0]);
        assert!(!layout.is_open(Side::Machines));
    }

    #[test]
    fn machines_are_folded_for_a_project() {
        let mut layout = Layout::default();
        let mut go = |project: Option<&str>| {
            layout.open_project(project.map(str::to_owned));
            layout.is_open(Side::Machines)
        };
        assert_eq!([Some("a"), Some("b"), None, None].map(&mut go), [false, false, true, true]);
        go(Some("a"));
        layout.toggle(Side::Machines);
        layout.open_project(Some("b".into()));
        assert!(layout.is_open(Side::Machines), "someone wanted to see them");
        layout.open_project(None);
        layout.toggle(Side::Machines);
        layout.open_project(Some("a".into()));
        layout.open_project(None);
        assert!(!layout.is_open(Side::Machines), "they were folded before");
    }

    /// Those of the first versions had no projects.
    #[test]
    fn an_older_one_is_still_good() {
        let mut json = serde_json::to_value(Layout::default()).expect("JSON");
        let fields = json.as_object_mut().expect("an object");
        for new in ["part", "work", "chosen", "project", "folded"] {
            fields.remove(new).expect("it is one of them");
        }
        assert_eq!(serde_json::from_value::<Layout>(json).expect("a layout"), Layout::default());
    }

    #[test]
    fn edges_follow_the_pointer() {
        let mut layout = Layout::default();
        layout.toggle(Side::Tools);
        layout.drag(Side::Machines, 320.0, WINDOW);
        layout.drag(Side::Files, 320.0 + EDGE + 250.0, WINDOW);
        layout.drag(Side::Tools, WINDOW - 500.0, WINDOW);
        assert_eq!(widths(&layout, WINDOW), [320.0, 250.0, 500.0]);
        // Not beyond what is sensible, nor into what the middle needs.
        layout.drag(Side::Machines, 5.0, WINDOW);
        assert_eq!(layout.width(Side::Machines, WINDOW), LEAST);
        layout.drag(Side::Files, WINDOW, WINDOW);
        assert_eq!(widths(&layout, WINDOW), [LEAST, WINDOW - LEAST - 500.0 - 3.0 * EDGE - MIDDLE_LEAST, 500.0]);
    }
}

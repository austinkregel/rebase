//! Projects: folders of one machine that belong together, under a name. They are saved on this
//! device. On the machine nothing is changed by making or deleting one.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::kept::{self, Problem};
use crate::machines::Machines;
use crate::paths;

const FILE: &str = "projects.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    /// The id of its machine.
    pub machine: String,
    /// Where terminals start and git looks is the first one. None is in another one.
    pub folders: Vec<String>,
}

/// What can be done with projects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Does {
    /// The window is for it alone from now on.
    Open(String),
    /// The form for a new one.
    Begin,
    /// A name is typed for it.
    Rename(String),
    /// A folder is typed for it.
    AddFolder(String),
    Add { id: String, folder: String },
    Remove { id: String, folder: String },
    /// From a folder of a machine.
    New { machine: String, folder: String },
    /// It belongs to another machine, where its folders have the same paths.
    Move { id: String, machine: String },
    /// Shows those that it can be moved to.
    Elsewhere(String),
    /// Asks first.
    Delete(String),
    Forget(String),
}

#[derive(Debug, Default)]
pub struct Projects {
    list: Vec<Project>,
    /// Why they can't be read. What is in the file is not to be overwritten then.
    unread: Option<String>,
}

impl Projects {
    /// Those of last time, and what is wrong if they can't be read.
    pub fn load(folder: &Path) -> (Projects, Option<String>) {
        match kept::load(folder, FILE) {
            Ok(list) => (Projects { list: list.unwrap_or_default(), unread: None }, None),
            Err(Problem::Damaged) => (Projects::default(), Some(format!("The list of projects was damaged. What was in it is in {FILE}.damaged"))),
            Err(Problem::Unread(why)) => {
                let says = format!("Your projects can't be read: {why}");
                (Projects { list: Vec::new(), unread: Some(says.clone()) }, Some(says))
            }
        }
    }

    pub fn save(&self, folder: &Path) -> Result<(), String> {
        match &self.unread {
            Some(why) => Err(why.clone()),
            None => kept::save(folder, FILE, &self.list).map_err(|e| format!("The projects can't be saved: {e}")),
        }
    }

    pub fn all(&self) -> &[Project] {
        &self.list
    }

    pub fn get(&self, id: &str) -> Option<&Project> {
        self.list.iter().find(|it| it.id == id)
    }

    fn get_mut(&mut self, id: &str) -> Option<&mut Project> {
        self.list.iter_mut().find(|it| it.id == id)
    }

    /// Makes one, and says which.
    pub fn add(&mut self, name: &str, machine: String, folders: Vec<String>) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        self.list.push(Project { id: id.clone(), name: name.to_owned(), machine, folders });
        id
    }

    pub fn rename(&mut self, id: &str, name: &str) {
        if let Some(it) = self.get_mut(id) {
            it.name = name.to_owned();
        }
    }

    pub fn move_to(&mut self, id: &str, machine: &str) {
        if let Some(it) = self.get_mut(id) {
            it.machine = machine.to_owned();
        }
    }

    pub fn add_folder(&mut self, id: &str, folder: &str) -> Result<(), String> {
        let Some(it) = self.get_mut(id) else { return Ok(()) };
        it.can_have(folder)?;
        it.folders.push(folder.to_owned());
        Ok(())
    }

    pub fn remove_folder(&mut self, id: &str, folder: &str) {
        if let Some(it) = self.get_mut(id) {
            it.folders.retain(|it| it != folder);
        }
    }

    pub fn forget(&mut self, id: &str) {
        self.list.retain(|it| it.id != id);
    }

    /// A file or folder of a machine has another name. Says whether that is about any project.
    pub fn renamed(&mut self, machine: &str, from: &str, to: &str) -> bool {
        let mut is_changed = false;
        for folder in self.list.iter_mut().filter(|it| it.machine == machine).flat_map(|it| &mut it.folders) {
            if let Some(now) = paths::moved(folder, from, to) {
                *folder = now;
                is_changed = true;
            }
        }
        is_changed
    }

    /// Those whose machine came back under another id: with other capitals, or as what was its
    /// name. Only if there is exactly one that it can be.
    pub fn returned(&self, machines: &Machines) -> Vec<(String, String)> {
        let there: Vec<_> = machines.found("").into_iter().filter(|it| it.connected).collect();
        let now = |project: &Project| {
            let was = project.machine.to_lowercase();
            let mut same = there.iter().filter(|it| it.id().to_lowercase() == was || it.name().to_lowercase() == was);
            let (one, another) = (same.next()?, same.next());
            (another.is_none() && one.id() != project.machine).then(|| (project.id.clone(), one.id().to_owned()))
        };
        self.list.iter().filter(|it| !machines.get(&it.machine).is_some_and(|machine| machine.connected)).filter_map(now).collect()
    }
}

impl Project {
    /// Whether this can be one more folder of it. The same file isn't shown in two places.
    pub fn can_have(&self, folder: &str) -> Result<(), String> {
        for has in &self.folders {
            if has == folder {
                return Err(format!("{folder} is in {} already", self.name));
            }
            if paths::is_within(folder, has) {
                return Err(format!("{folder} is in {has}, which is in {} already", self.name));
            }
            if paths::is_within(has, folder) {
                return Err(format!("{has} is in {} already. Remove it first to have all of {folder}", self.name));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub mod tests {
    use std::fs;

    use sunday_kit::testing::temporary_directory;

    use super::*;
    use crate::machines::tests::machine;

    #[test]
    fn they_are_remembered() {
        let folder = temporary_directory("projects");
        let (mut projects, problem) = Projects::load(&folder);
        assert_eq!((projects.all().len(), problem), (0, None));
        let id = projects.add("app", "d".into(), vec!["/srv/app".into()]);
        projects.rename(&id, "the app");
        projects.move_to(&id, "s");
        projects.add_folder(&id, "/srv/lib").expect("it is another one");
        projects.save(&folder).expect("they can be saved");
        let (again, _) = Projects::load(&folder);
        let expected = Project { id: id.clone(), name: "the app".into(), machine: "s".into(), folders: vec!["/srv/app".into(), "/srv/lib".into()] };
        assert_eq!(again.all(), [expected]);
        projects.remove_folder(&id, "/srv/app");
        assert_eq!(projects.get(&id).expect("it is there").folders, ["/srv/lib"]);
        projects.forget(&id);
        assert!(projects.all().is_empty());
    }

    #[test]
    fn what_can_not_be_read_is_not_overwritten() {
        let folder = temporary_directory("projects-unread");
        fs::create_dir(folder.join(FILE)).expect("it can be made");
        let (mut projects, problem) = Projects::load(&folder);
        assert!(problem.is_some_and(|it| it.contains("can't be read")));
        projects.add("app", "d".into(), vec![]);
        assert!(projects.save(&folder).is_err() && folder.join(FILE).is_dir());
        fs::remove_dir(folder.join(FILE)).expect("it is empty");
        fs::write(folder.join(FILE), "[{").expect("it can be written");
        assert!(Projects::load(&folder).1.is_some_and(|it| it.contains("damaged")));
    }

    #[test]
    fn no_folder_is_in_another_one() {
        let mut projects = Projects::default();
        let id = projects.add("app", "d".into(), vec!["/srv/app".into()]);
        for (folder, why) in [("/srv/app", "already"), ("/srv/app/src", "is in /srv/app"), ("/srv", "Remove it first")] {
            assert!(projects.add_folder(&id, folder).is_err_and(|it| it.contains(why)), "{folder}");
        }
        assert!(projects.add_folder(&id, "/srv/app2").is_ok());
        assert!(projects.renamed("d", "/srv", "/data") && !projects.renamed("s", "/data", "/srv") && !projects.renamed("d", "/srv", "/x"));
        assert_eq!(projects.get(&id).expect("it is there").folders, ["/data/app", "/data/app2"]);
    }

    #[test]
    fn a_machine_that_came_back_under_another_id() {
        let mut machines = Machines::default();
        let mut projects = Projects::default();
        let id = projects.add("app", "den".into(), vec![]);
        let mut now = |list| {
            machines.set(list);
            projects.returned(&machines)
        };
        assert_eq!(now(vec![machine("Den", "x", true)]), [(id.clone(), "Den".to_owned())]);
        assert_eq!(now(vec![machine("7f", "DEN", true), machine("den", "den", false)]), [(id, "7f".to_owned())]);
        assert_eq!(now(vec![machine("7f", "DEN", true), machine("8a", "den", true)]), [], "it can be either");
        assert_eq!(now(vec![machine("7f", "DEN", false)]), [], "it isn't there");
        assert_eq!(now(vec![machine("den", "x", true), machine("7f", "den", true)]), [], "its own is there");
    }
}

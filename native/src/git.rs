//! What git says about a folder of a machine, and when to ask it again.

/// Agents run only what they are allowed to. This is what Rebase has always asked.
pub const COMMAND: &str = "git status --porcelain --branch";

/// A folder on a machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub machine: String,
    pub folder: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// `None` if a commit is checked out, and not a branch.
    pub branch: Option<String>,
    /// The files that aren't as in the last commit, with those that git doesn't know.
    pub changed: usize,
}

/// `Ok(None)` is a folder that isn't in a repository. An error says why it isn't known.
pub type Said = Result<Option<Status>, String>;

/// What came of the command.
#[derive(Debug, Default)]
pub struct Ran<'a> {
    pub code: i64,
    pub out: &'a str,
    /// What git complains about.
    pub complaint: &'a str,
    /// What the agent says about it.
    pub error: &'a str,
}

impl Ran<'_> {
    pub fn read(&self) -> Said {
        if self.code == 0 && self.error.is_empty() {
            return Status::read(self.out).map(Some);
        }
        let has = |words: &str| self.complaint.contains(words) || self.error.contains(words);
        let first = |text: &str| text.lines().map(str::trim).find(|line| !line.is_empty()).map(|line| line.trim_start_matches("fatal: ").to_owned());
        Err(match self.code {
            128 if has("not a git repository") => return Ok(None),
            128 if has("dubious ownership") => "This folder belongs to another account than the one that the agent runs as, and git doesn't read it then".into(),
            126 if has("command not allowed") => format!("The agent isn't allowed to run \"{COMMAND}\". What it may run is set on the server and in its configuration"),
            124 => "git took too long".into(),
            _ if has("executable file not found") => "git isn't installed there".into(),
            code => first(self.complaint).or(first(self.error)).unwrap_or_else(|| format!("git ended with {code} and gave no reason")),
        })
    }
}

impl Status {
    /// Reads what `COMMAND` prints: the branch, and a line for each file.
    fn read(out: &str) -> Result<Status, String> {
        let mut lines = out.lines().filter(|line| !line.trim().is_empty());
        let Some(head) = lines.next().and_then(|line| line.strip_prefix("## ")) else {
            return Err("git answered something else than it was asked for".into());
        };
        let head = head.trim();
        // Older ones call it "Initial commit".
        let new = ["No commits yet on ", "Initial commit on "].iter().find_map(|words| head.strip_prefix(words));
        let branch = match new {
            Some(branch) => Some(branch),
            None if head == "HEAD (no branch)" => None,
            // What follows is the branch of another repository that it is compared with. No name
            // has two dots in it.
            None => head.split("...").next(),
        };
        Ok(Status { branch: branch.map(str::to_owned), changed: lines.count() })
    }

    pub fn name(&self) -> &str {
        self.branch.as_deref().unwrap_or("no branch")
    }
}

/// What is known about the folder that the window is about.
#[derive(Debug, Default)]
pub struct Git {
    place: Option<Place>,
    said: Option<Said>,
    /// Something happened since it was asked.
    is_old: bool,
    /// One question at a time: going through a list is no reason to ask about all of it.
    is_asked: bool,
}

impl Git {
    pub fn said(&self) -> Option<&Said> {
        self.said.as_ref()
    }

    /// What it says may have changed on this machine.
    pub fn is_old(&mut self, machine: &str) {
        self.is_old |= self.place.as_ref().is_some_and(|place| place.machine == machine);
    }

    /// The window is about this folder. Returns it if git has to be asked now.
    pub fn look(&mut self, place: Option<Place>, is_there: bool) -> Option<Place> {
        if place != self.place {
            (self.place, self.said, self.is_old) = (place, None, true);
        }
        let place = self.place.clone().filter(|_| is_there && self.is_old && !self.is_asked)?;
        (self.is_old, self.is_asked) = (false, true);
        Some(place)
    }

    /// `is_there` is whether the machine still is. What is known stays if it isn't.
    pub fn hear(&mut self, place: &Place, said: Said, is_there: bool) {
        self.is_asked = false;
        if self.place.as_ref() == Some(place) && (is_there || said.is_ok()) {
            self.said = Some(said);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn printed(out: &str) -> Said {
        Ran { out, ..Ran::default() }.read()
    }

    fn status(branch: &str, changed: usize) -> Said {
        Ok(Some(Status { branch: Some(branch.into()), changed }))
    }

    #[test]
    fn what_git_prints() {
        assert_eq!(printed("## main\n"), status("main", 0));
        assert_eq!(printed("## fix/a.b...origin/fix/a.b [ahead 1, behind 2]\n M a.rs\nR  b -> c\n?? new dir/\n"), status("fix/a.b", 3));
        assert_eq!(printed("## No commits yet on trunk\r\n?? a\r\n"), status("trunk", 1));
        assert_eq!(printed("## Initial commit on master\n"), status("master", 0));
        assert_eq!(printed("## HEADER...origin/HEADER\n"), status("HEADER", 0));
        assert_eq!(printed("## HEAD (no branch)\n M a\n"), Ok(Some(Status { branch: None, changed: 1 })));
        assert!(printed("").is_err() && printed(" M a.rs\n").is_err(), "nothing is made up");
    }

    #[test]
    fn why_git_says_nothing() {
        let failed = |code, complaint, error| Ran { code, out: "", complaint, error }.read();
        assert_eq!(failed(128, "fatal: not a git repository (or any of the parent directories): .git\n", "exit status 128"), Ok(None));
        let why = |code, complaint, error| failed(code, complaint, error).unwrap_err();
        assert!(why(128, "fatal: detected dubious ownership in repository at '/srv/app'\nTo add an exception", "exit status 128").contains("another account"));
        assert!(why(126, "command blocked by allowlist: git status", "command not allowed: git status").contains("isn't allowed to run"));
        assert_eq!(why(126, "cwd not allowed", "/srv is outside of the allowed roots"), "cwd not allowed");
        assert!(why(1, "", "exec: \"git\": executable file not found in $PATH").contains("isn't installed"));
        assert!(why(124, "", "signal: killed").contains("too long"));
        assert_eq!(why(128, "\nfatal: bad object HEAD\n", "exit status 128"), "bad object HEAD");
        assert_eq!(why(3, "", ""), "git ended with 3 and gave no reason");
        assert_eq!(why(0, "", "lost"), "lost", "a code alone says nothing");
    }

    #[test]
    fn one_question_at_a_time() {
        let place = |folder: &str| Some(Place { machine: "m".into(), folder: folder.into() });
        let mut git = Git::default();
        assert_eq!(git.look(None, true), None);
        assert_eq!(git.look(place("/a"), false), None, "not while the machine is away");
        assert_eq!(git.look(place("/a"), true), place("/a"));
        assert_eq!(git.look(place("/b"), true), None);
        assert_eq!(git.look(place("/c"), true), None);
        git.hear(&place("/a").unwrap(), status("a", 1), true);
        assert_eq!(git.said(), None, "that was about another folder");
        assert_eq!(git.look(place("/c"), true), place("/c"), "and the one between was never asked about");
        git.hear(&place("/c").unwrap(), status("c", 1), true);
        assert_eq!((git.look(place("/c"), true), git.said()), (None, Some(&status("c", 1))));
        // It stays on the screen until there is something newer.
        git.is_old("another");
        assert_eq!(git.look(place("/c"), true), None);
        git.is_old("m");
        assert_eq!((git.look(place("/c"), true), git.said()), (place("/c"), Some(&status("c", 1))));
        // What happens while it is asked isn't in the answer.
        git.is_old("m");
        git.hear(&place("/c").unwrap(), Err("The connection was lost".into()), false);
        assert_eq!((git.look(place("/c"), true), git.said()), (place("/c"), Some(&status("c", 1))));
        git.hear(&place("/c").unwrap(), Err("git took too long".into()), true);
        assert!(git.said().is_some_and(Result::is_err));
    }
}

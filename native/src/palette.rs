//! The command palette: everything that Rebase can do now, found by its name. As in today's
//! Rebase (`src/components/CommandPalette.vue`).

use crate::files::Towards;
use crate::front::Action;

#[derive(Debug, Clone, PartialEq)]
pub struct Command {
    pub group: &'static str,
    pub name: String,
    /// The keys that do the same, or nothing.
    pub keys: String,
    pub action: Action,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Palette {
    pub typed: String,
    commands: Vec<Command>,
    /// Those that what was typed can mean, best first.
    found: Vec<usize>,
    pub chosen: usize,
}

impl Palette {
    pub const ROW: f32 = 28.0;
    /// Over the first one and below the last.
    pub const PAD: f32 = 4.0;
    /// How many rows show at once, at most.
    pub const SHOWN: usize = 11;

    pub fn new(commands: Vec<Command>) -> Palette {
        Palette { typed: String::new(), found: (0..commands.len()).collect(), commands, chosen: 0 }
    }

    pub fn typed(&mut self, typed: String) {
        let words = typed.trim();
        let mut found: Vec<(usize, usize)> = (0..self.commands.len()).filter_map(|at| Some((self.commands[at].score(words)?, at))).collect();
        // Equal ones stay in their order.
        found.sort_by_key(|(score, _)| *score);
        self.found = found.into_iter().map(|(_, at)| at).collect();
        (self.typed, self.chosen) = (typed, 0);
    }

    pub fn found(&self) -> impl ExactSizeIterator<Item = &Command> {
        self.found.iter().map(|at| &self.commands[*at])
    }

    pub fn step(&mut self, towards: Towards) {
        let last = self.found.len().saturating_sub(1);
        self.chosen = match towards {
            Towards::Up => self.chosen.saturating_sub(1),
            Towards::Down => last.min(self.chosen + 1),
            Towards::First => 0,
            Towards::Last => last,
            Towards::In | Towards::Out => self.chosen,
        };
    }

    pub fn page(&mut self, back: bool) {
        let page = Self::SHOWN - 1;
        let last = self.found.len().saturating_sub(1);
        self.chosen = if back { self.chosen.saturating_sub(page) } else { last.min(self.chosen + page) };
    }

    pub fn action(&self) -> Option<Action> {
        self.found().nth(self.chosen).map(|command| command.action.clone())
    }

    /// Where the chosen one is in the list, and how high.
    pub fn row(&self) -> (f32, f32) {
        // With the room over the first and below the last one.
        (self.chosen as f32 * Self::ROW, Self::ROW + 2.0 * Self::PAD)
    }
}

impl Command {
    /// How far this is from what was typed, if it can be meant. The group counts as a part of
    /// the name, but nobody has to type it.
    fn score(&self, typed: &str) -> Option<usize> {
        let alone = score(&self.name, typed);
        let whole = score(&format!("{} {}", self.group, self.name), typed);
        alone.into_iter().chain(whole).min()
    }
}

/// How much of a text is passed over to find these letters in it, in their order.
fn score(text: &str, typed: &str) -> Option<usize> {
    let mut letters = text.chars().flat_map(char::to_lowercase);
    let mut over = 0;
    for letter in typed.chars().flat_map(char::to_lowercase) {
        over += letters.position(|it| it == letter)?;
    }
    Some(over)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn palette() -> Palette {
        let command = |group, name: &str| Command { group, name: name.into(), keys: String::new(), action: Action::Copy(name.into()) };
        Palette::new(vec![
            command("File", "Save"),
            command("File", "Save All"),
            command("File", "New File"),
            command("Editor", "Split Right"),
            command("Terminal", "New Terminal"),
            command("Editor", "Größe Ändern"),
        ])
    }

    fn found(palette: &mut Palette, typed: &str) -> Vec<String> {
        palette.typed(typed.into());
        palette.found().map(|it| it.name.clone()).collect()
    }

    #[test]
    fn commands_are_found_by_some_of_their_letters() {
        let mut palette = palette();
        assert_eq!(found(&mut palette, "").len(), 6);
        assert_eq!(found(&mut palette, " save "), ["Save", "Save All"]);
        assert_eq!(found(&mut palette, "nt"), ["New Terminal"]);
        assert_eq!(found(&mut palette, "new")[..2], ["New File", "New Terminal"]);
        assert_eq!(found(&mut palette, "terminal new"), ["New Terminal"]);
        assert_eq!(found(&mut palette, "editor"), ["Split Right", "Größe Ändern"]);
        assert_eq!(found(&mut palette, "ÄND"), ["Größe Ändern"]);
        assert!(found(&mut palette, "xyz").is_empty() && palette.action().is_none());
    }

    #[test]
    fn the_best_one_is_chosen_first() {
        let mut palette = palette();
        palette.step(Towards::Down);
        assert_eq!(palette.action(), Some(Action::Copy("Save All".into())));
        palette.typed("split".into());
        assert_eq!(palette.action(), Some(Action::Copy("Split Right".into())));
        palette.typed(String::new());
        for (towards, at) in [(Towards::Up, 0), (Towards::Down, 1), (Towards::Last, 5), (Towards::Down, 5), (Towards::In, 5), (Towards::First, 0)] {
            palette.step(towards);
            assert_eq!(palette.chosen, at);
        }
        palette.page(false);
        assert_eq!(palette.chosen, 5);
        palette.page(true);
        assert_eq!(palette.chosen, 0);
    }
}

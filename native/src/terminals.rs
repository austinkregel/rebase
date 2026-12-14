//! A terminal in a tab: a login on a machine, which belongs to that machine. The tab follows it,
//! and goes back to it when Rebase starts again. The terminal itself is `sunday_kit::terminal`.

use sunday_kit::terminal::{Happening, Shared, State, Terminal as Following, Wish};

use crate::look;
use crate::paths;
use crate::tabs::{Act, Notice};

pub struct Terminal {
    pub machine: String,
    pub user: String,
    /// The folder that it was opened for, which gives it its name.
    pub folder: Option<String>,
    /// What tells it from others without a folder.
    pub number: usize,
    /// What the machine calls it, as long as it can be gone back to.
    session: Option<String>,
    /// The folder that its shell hasn't been sent to yet.
    goes_to: Option<String>,
    /// Counts how often it was started: what is still said of an earlier start means nothing.
    start: u64,
    /// `None` until it shows for the first time.
    following: Option<Following>,
    pub state: State,
    /// The bell has just rung.
    pub flash: bool,
    /// Whether its shell waited for a command when it was looked at last, and nothing was
    /// entered since.
    waits: bool,
}

/// What the rest of the window has to do about something that happened.
#[derive(Debug, PartialEq)]
pub enum Wants {
    Nothing,
    /// The bell rings.
    Flash,
    Copy(iced::advanced::clipboard::Kind, String),
    /// It can be gone back to from now on, or no longer.
    Remember,
    /// A command has ended, so files can be different.
    Ran,
    /// The person has ended it.
    Close,
}

/// Where a terminal starts, and as whom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    /// Which start of it this is.
    pub number: u64,
    pub machine: String,
    pub user: String,
    /// The terminal to go back to. Without one it is a new one.
    pub session: Option<String>,
}

impl Terminal {
    pub fn new(machine: String, user: String, folder: Option<String>, number: usize) -> Terminal {
        let goes_to = folder.clone();
        Terminal { machine, user, folder, number, session: None, goes_to, start: 0, following: None, state: State::Connecting, flash: false, waits: false }
    }

    /// One that was open when Rebase ended.
    pub fn again(machine: String, user: String, folder: Option<String>, number: usize, session: String) -> Terminal {
        Terminal { session: Some(session), goes_to: None, ..Terminal::new(machine, user, folder, number) }
    }

    pub fn name(&self) -> String {
        match self.folder.as_deref().map(paths::name) {
            Some(name) if !name.is_empty() => name.to_owned(),
            _ => format!("Terminal {}", self.number),
        }
    }

    pub fn session(&self) -> Option<&str> {
        self.session.as_deref()
    }

    /// What there is to see, once it was started.
    pub fn screen(&self) -> Option<&Shared> {
        self.following.as_ref().map(|it| &it.screen)
    }

    /// Draws it with what is set now. Its machine is told how much fits with the next frame.
    pub fn dress(&self) {
        if let Some(screen) = self.screen() {
            screen.set_look(look::terminal());
        }
    }

    pub fn has_ended(&self) -> bool {
        matches!(self.state, State::Ended { .. })
    }

    /// Where to start it now, if that is to be done.
    pub fn wanted(&mut self, is_shown: bool) -> Option<Start> {
        if !is_shown || self.following.is_some() {
            return None;
        }
        Some(Start { number: self.start, machine: self.machine.clone(), user: self.user.clone(), session: self.session.clone() })
    }

    pub fn started(&mut self, following: Following) {
        (self.following, self.state) = (Some(following), State::Connecting);
    }

    /// Whether this is said of it as it is now.
    pub fn is_start(&self, number: u64) -> bool {
        self.start == number && self.following.is_some()
    }

    /// Starts another one in its place, or goes back to the same if that is there still.
    pub fn start_again(&mut self) {
        if self.has_ended() {
            (self.following, self.state) = (None, State::Connecting);
            self.start += 1;
            self.goes_to = self.folder.clone().filter(|_| self.session.is_none());
        }
    }

    pub fn happened(&mut self, happening: Happening) -> Wants {
        match happening {
            Happening::Changed => {
                let screen = self.screen().expect("it was started");
                screen.noticed();
                let waits = screen.is_at_prompt();
                let waited = std::mem::replace(&mut self.waits, waits);
                if self.waits && !waited {
                    self.go();
                    return Wants::Ran;
                }
            }
            Happening::Bell if !self.flash => {
                self.flash = true;
                return Wants::Flash;
            }
            Happening::Bell | Happening::Over => {}
            Happening::Copied(kind, text) => return Wants::Copy(kind, text),
            Happening::Opened(session) => {
                self.session = Some(session);
                return Wants::Remember;
            }
            Happening::Gone => {
                self.session = None;
                return Wants::Remember;
            }
            Happening::State(State::Finished) => return Wants::Close,
            Happening::State(state) => self.state = state,
        }
        Wants::Nothing
    }

    /// Takes the shell to the folder that it was opened for.
    pub fn go(&mut self) {
        if let Some(folder) = self.goes_to.take() {
            self.wish(Wish::Type(format!("cd -- {}\r", quoted(&folder))));
        }
    }

    pub fn wish(&self, wish: Wish) {
        if let Some(following) = &self.following {
            following.wishes.send(wish);
        }
    }

    /// What the person typed. After its end, Enter starts another.
    pub fn typed(&mut self, text: String) {
        match &self.state {
            State::Ended { .. } => {
                if text == "\r" {
                    self.start_again();
                }
            }
            _ => {
                // A quick command is over before the screen is looked at again.
                self.waits &= !text.contains('\r');
                self.wish(Wish::Type(text));
            }
        }
    }

    /// Takes away what was printed.
    pub fn clear(&self) {
        if let Some(screen) = self.screen()
            && !screen.clear_away()
        {
            // What fills the screen draws itself again at Ctrl+L.
            self.wish(Wish::Type("\x0c".into()));
        }
    }

    /// What is special about it. `name` is its machine's.
    pub fn notice(&self, name: &str) -> Option<Notice> {
        let notice = |says: String, is_wrong, act| Some(Notice { says, is_wrong, act });
        match &self.state {
            State::Connecting | State::Finished => None,
            State::Connected => {
                let folder = self.goes_to.as_ref()?;
                notice(format!("Goes to {folder} as soon as the shell there is ready"), false, Some(Act::Go))
            }
            State::Reconnecting { why, .. } => notice(format!("Reconnecting to {name}: {why}. What runs there goes on. Nothing you type now is sent."), false, None),
            State::SignedOut { .. } => notice("Sign in on Home to go on here. What runs there goes on.".into(), false, None),
            State::Ended { why } => {
                let act = if self.session.is_some() { Act::GoBack } else { Act::StartAgain };
                notice(format!("Ended: {why}"), true, Some(act))
            }
        }
    }
}

/// Whether a shell can be sent to a folder. In a name, characters that a keyboard sends for
/// something else would do that.
pub fn can_go_to(folder: &str) -> bool {
    !folder.chars().any(char::is_control)
}

/// A path as one word of a command.
fn quoted(path: &str) -> String {
    format!("'{}'", path.replace('\'', r"'\''"))
}

#[cfg(test)]
pub mod tests {
    use iced::futures::channel::mpsc::{UnboundedReceiver, unbounded};
    use sunday_kit::link::{Mailbox, mailbox};
    use sunday_kit::terminal::remote::Screen;

    use super::*;

    /// What a terminal is followed with, and what is wished of it.
    pub fn following() -> (Following, Mailbox<Wish>, UnboundedReceiver<Happening>) {
        let (happenings, happened) = unbounded();
        let (wishes, wished) = mailbox();
        (Following { screen: Shared::new(happenings, look::terminal()), wishes }, wished, happened)
    }

    pub fn typed(wished: &Mailbox<Wish>) -> String {
        std::iter::from_fn(|| wished.take()).map(|wish| if let Wish::Type(text) = wish { text } else { format!("{wish:?}") }).collect()
    }

    fn started(folder: Option<&str>) -> (Terminal, Mailbox<Wish>) {
        let mut terminal = Terminal::new("d".into(), "ada".into(), folder.map(str::to_owned), 1);
        assert!(terminal.wanted(true).is_some_and(|start| start.session.is_none()));
        let (following, wished, _) = following();
        terminal.started(following);
        (terminal, wished)
    }

    fn says(terminal: &mut Terminal, text: &str) -> Wants {
        terminal.screen().expect("it was started").show(text, false);
        terminal.happened(Happening::Changed)
    }

    #[test]
    fn a_command_has_ended_when_the_shell_waits_again() {
        let (mut terminal, _wished) = started(None);
        assert_eq!(says(&mut terminal, "Password: "), Wants::Nothing);
        assert_eq!(says(&mut terminal, "\x1b[?2004h$ "), Wants::Ran, "a login can change files, too");
        terminal.typed("make".into());
        assert_eq!(says(&mut terminal, "make"), Wants::Nothing);
        terminal.typed("\r".into());
        assert_eq!(says(&mut terminal, "\x1b[?2004l\r\nbuilding"), Wants::Nothing);
        assert_eq!(says(&mut terminal, "\r\n\x1b[?2004h$ "), Wants::Ran);
        assert_eq!(says(&mut terminal, "l"), Wants::Nothing);
        // So quick that nobody saw it run.
        terminal.typed("ls\r".into());
        assert_eq!(says(&mut terminal, "\x1b[?2004l\r\na\r\n\x1b[?2004h$ "), Wants::Ran);
    }

    #[test]
    fn a_path_is_only_typed_at_a_prompt() {
        let (mut terminal, wished) = started(Some("/srv/it's here"));
        assert_eq!(terminal.name(), "it's here");
        terminal.happened(Happening::State(State::Connected));
        // The path would be taken for the password.
        says(&mut terminal, "Password: ");
        assert_eq!(typed(&wished), "");
        assert!(terminal.notice("den").is_some_and(|it| it.says.contains("/srv/it's here") && it.act == Some(Act::Go)));
        says(&mut terminal, "\r\n\x1b[?2004hada@den:~$ ");
        assert_eq!(typed(&wished), "cd -- '/srv/it'\\''s here'\r");
        assert_eq!(terminal.notice("den"), None);
        says(&mut terminal, "\x1b[?2004l\r\n\x1b[?2004hada@den:/srv$ ");
        assert_eq!(typed(&wished), "", "once");
        assert!(!can_go_to("/srv/\x03rm") && can_go_to("/srv/Übung 1"));
    }

    #[test]
    fn it_can_be_gone_back_to_until_it_is_gone() {
        let (mut terminal, _wished) = started(None);
        assert_eq!((terminal.name().as_str(), terminal.session()), ("Terminal 1", None));
        assert_eq!(terminal.happened(Happening::Opened("s1".into())), Wants::Remember);
        assert_eq!(terminal.session(), Some("s1"));
        terminal.happened(Happening::State(State::Ended { why: "it was opened on another device".into() }));
        assert_eq!(terminal.notice("den").and_then(|it| it.act), Some(Act::GoBack));
        terminal.start_again();
        assert!(!terminal.is_start(0));
        assert_eq!(terminal.wanted(true).map(|it| (it.number, it.session)), Some((1, Some("s1".into()))));
        terminal.started(following().0);
        assert!(terminal.is_start(1) && terminal.wanted(true).is_none());
        assert_eq!(terminal.happened(Happening::Gone), Wants::Remember);
        terminal.happened(Happening::State(State::Ended { why: "the terminal has ended".into() }));
        assert_eq!(terminal.notice("den").and_then(|it| it.act), Some(Act::StartAgain));
        // Enter does that, too, and nothing else does anything.
        terminal.typed("x".into());
        assert!(terminal.has_ended());
        terminal.typed("\r".into());
        assert_eq!(terminal.wanted(true).and_then(|it| it.session), None);
    }

    #[test]
    fn one_from_before_waits_until_it_shows() {
        let mut terminal = Terminal::again("d".into(), "ada".into(), Some("/srv".into()), 2, "s1".into());
        assert_eq!(terminal.wanted(false), None);
        assert_eq!(terminal.wanted(true).and_then(|it| it.session), Some("s1".into()));
        let (following, wished, _) = following();
        terminal.started(following);
        says(&mut terminal, "\x1b[?2004h$ ");
        assert_eq!(typed(&wished), "", "it has been to its folder");
    }

    #[test]
    fn what_the_rest_of_the_window_does() {
        let (mut terminal, wished) = started(None);
        assert_eq!((terminal.happened(Happening::Bell), terminal.happened(Happening::Bell)), (Wants::Flash, Wants::Nothing));
        assert_eq!(terminal.happened(Happening::State(State::Finished)), Wants::Close);
        terminal.clear();
        assert_eq!(typed(&wished), "");
        says(&mut terminal, "\x1b[?1049h");
        terminal.clear();
        assert_eq!(typed(&wished), "\x0c");
    }
}

//! What is in most tabs: a file on a machine, from the moment somebody wants it. The others
//! have terminals (`terminals.rs`).

use std::ops::Range;

use iced::widget::markdown::Content;
use iced_code_editor::Message as EditorMessage;

use crate::connection::Command;
use crate::document::{Document, HEAD, NotSaved, Piece, Read, Request, Saved, WHOLE};
use crate::files::Towards;
use crate::keeps::Place;
use crate::look;
use crate::paths;
use crate::viewers::{self, Kind, Retry, Said, Shows, Viewer, markdown, picture};

pub struct Tab {
    pub machine: String,
    pub path: String,
    pub state: State,
    /// What the machine was asked to read and hasn't answered.
    reading: Option<(u64, Reading)>,
    /// What its text says, if it is for more than reading the text: shown in place of that.
    pub preview: Option<Preview>,
    /// The text is to show nevertheless.
    is_source: bool,
    /// Why the text shows though it was not asked for.
    note: String,
    /// How far it was scrolled, if it isn't a text: texts know that themselves.
    pub at: Place,
    /// Counts the viewers.
    viewers: u64,
    saving: Option<u64>,
    /// It closes as soon as it is saved.
    pub closes: bool,
    /// Where the scrollbar of a large file was dragged to, until the text there is shown.
    pub dragged: Option<f64>,
    is_dragging: bool,
    /// Counts the moves, to notice a pause.
    moves: usize,
}

pub enum State {
    /// It is read once it shows.
    Closed,
    Failed(String),
    Open(Box<Document>),
    /// It is something else than a text.
    Viewed(Box<Viewer>),
}

/// What a text is turned into.
pub enum Preview {
    Markdown(Content),
    Drawing(Box<Viewer>),
}

/// The longest text that a preview is made of. All of it is laid out at once: 1.9 MB of Markdown
/// took 6 seconds and 900 MB of memory.
const PREVIEW: usize = 500_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Written {
    Markdown,
    Svg,
}

#[derive(Debug)]
enum Reading {
    /// What tells whether it is text, and how long it is.
    Start,
    All,
    Part(Request),
    /// For a viewer.
    Stretch(Range<u64>),
}

/// What can be done about a file or a terminal, from the line above it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    LoadWhole,
    Stop,
    TryAgain,
    DropChanges,
    Save,
    /// Also though the place is protected.
    SaveAnyway,
    /// Sends a terminal to the folder that it was opened for.
    Go,
    /// Goes back to a terminal, or starts another in its place.
    GoBack,
    StartAgain,
}

impl Act {
    pub fn label(self) -> &'static str {
        match self {
            Act::LoadWhole => "Load whole file",
            Act::Stop => "Stop",
            Act::TryAgain | Act::Save => "Try again",
            Act::DropChanges => "Drop them and read the file again",
            Act::SaveAnyway => "Save anyway",
            Act::Go => "Go now",
            Act::GoBack => "Go back to it",
            Act::StartAgain => "Start another",
        }
    }
}

/// What is special about a file or a terminal now, and what can be done about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub says: String,
    pub is_wrong: bool,
    pub act: Option<Act>,
}

/// The name the editor finds a syntax by: the file's extension, or its whole name.
pub fn syntax(path: &str) -> String {
    let name = paths::name(path);
    name.rsplit_once('.').map_or(name, |(_, extension)| extension).to_lowercase()
}

impl Tab {
    pub fn new(machine: String, path: String) -> Tab {
        Tab {
            machine, path, state: State::Closed, reading: None, preview: None, is_source: false, note: String::new(), at: Place::default(), viewers: 0,
            saving: None, closes: false, dragged: None, is_dragging: false, moves: 0,
        }
    }

    /// The file has another path now. What it is read as goes by its name.
    pub fn moved(&mut self, path: String) {
        let written = self.written();
        self.path = path;
        let syntax = syntax(&self.path);
        if let Some(document) = self.document_mut() {
            document.editor.set_syntax(&syntax);
        }
        if self.written() != written {
            self.is_source = false;
            self.look();
        }
    }

    fn written(&self) -> Option<Written> {
        match syntax(&self.path).as_str() {
            "md" | "markdown" | "mdown" | "mkd" => Some(Written::Markdown),
            "svg" => Some(Written::Svg),
            _ => None,
        }
    }

    /// Whether the person can choose between the text and what it says. For that all of the text
    /// is needed.
    pub fn has_preview(&self) -> bool {
        self.written().is_some() && self.document().is_some_and(|document| !document.is_in_parts())
    }

    /// Shows the text, or what it says.
    pub fn turn(&mut self) {
        if self.has_preview() {
            self.is_source = self.preview.is_some();
            self.look();
        }
    }

    /// Makes of the text as it is now what is shown in its place, if that is wanted.
    fn look(&mut self) {
        self.preview = None;
        self.note.clear();
        if self.is_source || !self.has_preview() {
            return;
        }
        let text = self.document().expect("it has a preview").editor.content();
        if text.len() > PREVIEW {
            let (size, most) = (look::bytes(text.len() as u64), look::bytes(PREVIEW as u64));
            (self.is_source, self.note) = (true, format!("No preview: this is {size}, and more than {most} would take too long"));
            return;
        }
        self.preview = match self.written().expect("it has a preview") {
            Written::Markdown => Some(Preview::Markdown(Content::parse(&markdown::without_html(&text)))),
            Written::Svg => match viewers::safely(|| picture::draw(&text)) {
                Ok(picture) => {
                    self.viewers += 1;
                    Some(Preview::Drawing(Box::new(Viewer::of_picture(self.viewers, picture))))
                }
                Err(why) => {
                    (self.is_source, self.note) = (true, format!("The drawing can't be shown: {why}"));
                    None
                }
            },
        };
    }

    pub fn viewer(&self) -> Option<&Viewer> {
        match (&self.state, &self.preview) {
            (State::Viewed(viewer), _) | (_, Some(Preview::Drawing(viewer))) => Some(viewer),
            _ => None,
        }
    }

    pub fn viewer_mut(&mut self) -> Option<&mut Viewer> {
        match (&mut self.state, &mut self.preview) {
            (State::Viewed(viewer), _) | (_, Some(Preview::Drawing(viewer))) => Some(viewer),
            _ => None,
        }
    }

    /// The text that shows, which can be one in an archive.
    pub fn text(&self) -> Option<&Document> {
        match &self.state {
            State::Open(document) if self.preview.is_none() => Some(document),
            State::Viewed(viewer) => match &viewer.shows {
                Shows::Archive(archive) => archive.document(),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn text_mut(&mut self) -> Option<&mut Document> {
        match &mut self.state {
            State::Open(document) if self.preview.is_none() => Some(document),
            State::Viewed(viewer) => match &mut viewer.shows {
                Shows::Archive(archive) => archive.document_mut(),
                _ => None,
            },
            _ => None,
        }
    }

    /// Gives the text what is set now, also under its preview.
    pub fn dress(&mut self) {
        let text = if matches!(self.state, State::Open(_)) { self.document_mut() } else { self.text_mut() };
        if let Some(document) = text {
            document.dress();
        }
    }

    /// Whether the keys are for the text.
    pub fn takes_keys(&self) -> bool {
        match &self.state {
            State::Viewed(viewer) => matches!(&viewer.shows, Shows::Archive(archive) if archive.is_in_text) && self.text().is_some(),
            _ => self.text().is_some(),
        }
    }

    /// The person clicked into the text.
    pub fn clicked(&mut self) {
        if let State::Viewed(viewer) = &mut self.state
            && let Shows::Archive(archive) = &mut viewer.shows
        {
            archive.is_in_text = true;
        }
    }

    pub fn lose_keys(&mut self) {
        // Also one that something else shows over now.
        match &mut self.state {
            State::Open(document) => document.editor.lose_focus(),
            _ => {
                if let Some(document) = self.text_mut() {
                    document.editor.lose_focus();
                }
            }
        }
    }

    /// Takes an arrow key, if that isn't for what can be scrolled.
    pub fn step(&mut self, towards: Towards) -> bool {
        self.viewer_mut().is_some_and(|viewer| viewer.step(towards))
    }

    /// The same for a page. Only the bytes know how much one is.
    pub fn page(&mut self, back: bool) -> bool {
        let Some(viewer) = self.viewer_mut() else { return false };
        let Shows::Bytes(bytes) = &viewer.shows else { return false };
        let rows = bytes.page();
        viewer.update(Said::Rows(if back { -rows } else { rows }));
        true
    }

    pub fn name(&self) -> &str {
        paths::name(&self.path)
    }

    pub fn document(&self) -> Option<&Document> {
        match &self.state {
            State::Open(document) => Some(document),
            _ => None,
        }
    }

    pub fn document_mut(&mut self) -> Option<&mut Document> {
        match &mut self.state {
            State::Open(document) => Some(document),
            _ => None,
        }
    }

    pub fn is_modified(&self) -> bool {
        self.document().is_some_and(Document::is_modified)
    }

    /// Whether this was its question to the machine.
    pub fn is_reading(&self, id: u64) -> bool {
        self.reading.as_ref().is_some_and(|(asked, _)| *asked == id)
    }

    pub fn is_saving(&self, id: u64) -> bool {
        self.saving == Some(id)
    }

    pub fn is_waiting_to_save(&self) -> bool {
        self.saving.is_some()
    }

    /// Returns what to ask the machine for now, if anything.
    pub fn wanted(&mut self, is_shown: bool, next: &mut u64) -> Option<Command> {
        if self.reading.is_some() {
            return None;
        }
        let (reading, pieces) = match &mut self.state {
            State::Closed if is_shown => (Reading::Start, vec![Piece::File(0..HEAD)]),
            State::Closed | State::Failed(_) => return None,
            State::Open(document) => {
                let request = document.next_read()?;
                let pieces = request.pieces.clone();
                (Reading::Part(request), pieces)
            }
            State::Viewed(viewer) => {
                let range = viewer.next_read().filter(|_| is_shown)?;
                (Reading::Stretch(range.clone()), vec![Piece::File(range)])
            }
        };
        Some(self.read(reading, pieces, next))
    }

    fn read(&mut self, reading: Reading, pieces: Vec<Piece>, next: &mut u64) -> Command {
        *next += 1;
        self.reading = Some((*next, reading));
        Command::Read { id: *next, machine: self.machine.clone(), path: self.path.clone(), pieces }
    }

    /// Takes the answer, if it was this tab that asked. It can lead to another question.
    pub fn received(&mut self, id: u64, answer: Result<Read, String>, next: &mut u64) -> Option<Command> {
        let (_, reading) = self.reading.take_if(|(asked, _)| *asked == id)?;
        let request = match reading {
            Reading::Part(request) => request,
            Reading::Stretch(range) => {
                if let State::Viewed(viewer) = &mut self.state {
                    viewer.received(range, answer);
                }
                return None;
            }
            Reading::Start | Reading::All => {
                let is_start = matches!(reading, Reading::Start);
                match answer {
                    // Small enough to have all of it at once.
                    Ok(read) if is_start && read.size > HEAD && read.size <= WHOLE && matches!(viewers::kind(&read.bytes), Kind::Text | Kind::Utf16) => return Some(self.read(Reading::All, vec![Piece::File(0..WHOLE)], next)),
                    Ok(read) => self.open(read),
                    Err(why) => self.state = State::Failed(why),
                }
                return None;
            }
        };
        let document = self.document_mut()?;
        document.received(&request, answer);
        if !document.is_going() && !self.is_dragging {
            self.dragged = None;
        }
        None
    }

    /// Shows a file of which this was read: the start, or all of it.
    fn open(&mut self, read: Read) {
        let syntax = syntax(&self.path);
        let mut kind = viewers::kind(&read.bytes);
        if kind == Kind::Utf16 {
            if read.bytes.len() as u64 == read.size
                && let Some(text) = viewers::utf16(&read.bytes)
            {
                // Without a version it can't be changed.
                let bytes = text.into_bytes();
                let mut document = Document::open(Read { size: bytes.len() as u64, bytes, version: String::new() }, &syntax);
                document.note = "This is UTF-16 text, which can't be edited here".into();
                self.state = State::Open(Box::new(document));
                return self.look();
            }
            kind = Kind::Bytes(None);
        }
        if kind == Kind::Text {
            self.state = State::Open(Box::new(Document::open(read, &syntax)));
            // A text that is loaded in parts is shown as that until somebody wants something else.
            self.is_source |= !self.has_preview();
            return self.look();
        }
        self.viewers += 1;
        self.state = State::Viewed(Box::new(Viewer::new(self.viewers, kind, read)));
    }

    fn try_again(&mut self) {
        match &mut self.state {
            State::Failed(_) => self.state = State::Closed,
            State::Open(document) => document.try_again(),
            State::Viewed(viewer) => {
                if viewer.try_again() == Retry::FromTheStart {
                    self.state = State::Closed;
                }
            }
            State::Closed => {}
        }
    }

    pub fn save(&mut self, force: bool, next: &mut u64) -> Option<Command> {
        let patch = self.document_mut()?.save(force)?;
        *next += 1;
        self.saving = Some(*next);
        Some(Command::Patch { id: *next, machine: self.machine.clone(), path: self.path.clone(), patch })
    }

    /// Takes what came of saving, and returns whether it closes now.
    pub fn saved(&mut self, answer: &Result<Saved, NotSaved>) -> bool {
        self.saving = None;
        if let Some(document) = self.document_mut() {
            document.saved(answer.clone());
        }
        // Not if there were changes meanwhile, and whoever wanted it has to see why it isn't saved.
        std::mem::take(&mut self.closes) && answer.is_ok() && !self.is_modified()
    }

    /// The machine is back, so what failed without it is worth another try.
    pub fn is_back(&mut self) {
        self.try_again();
    }

    /// The file was saved from elsewhere. Without changes of its own it is read again once it
    /// shows; with some, saving it will say so.
    pub fn is_old(&mut self) {
        if !self.is_modified() {
            (self.state, self.reading, self.preview) = (State::Closed, None, None);
        }
    }

    /// Does what the line above the text offers. Saving is a command of its own.
    pub fn act(&mut self, act: Act, next: &mut u64) -> Option<Command> {
        match (act, &mut self.state) {
            (Act::Save, _) => return self.save(false, next),
            (Act::SaveAnyway, _) => return self.save(true, next),
            (Act::TryAgain, _) => self.try_again(),
            (Act::LoadWhole, State::Open(document)) => document.load_whole(),
            (Act::DropChanges, State::Open(document)) => document.drop_changes(),
            (Act::Stop, State::Open(document)) => {
                document.stop();
                self.dragged = None;
            }
            (Act::Go | Act::GoBack | Act::StartAgain, _) => unreachable!("a file doesn't offer that"),
            (_, State::Closed | State::Failed(_) | State::Viewed(_)) => {}
        }
        None
    }

    /// The scrollbar was dragged. Returns the number of the move if the text there isn't loaded.
    pub fn drag(&mut self, at: f64) -> Option<usize> {
        (self.dragged, self.is_dragging) = (Some(at), true);
        self.moves += 1;
        let moves = self.moves;
        self.document_mut().is_some_and(|document| !document.show_if_loaded(at)).then_some(moves)
    }

    /// The scrollbar has rested for a moment since that move.
    pub fn paused(&mut self, moves: usize) {
        if self.is_dragging && self.moves == moves {
            self.jump();
        }
    }

    pub fn let_go(&mut self) {
        self.is_dragging = false;
        self.jump();
        if self.document().is_some_and(|document| !document.is_going()) {
            self.dragged = None;
        }
    }

    fn jump(&mut self) {
        let Some(at) = self.dragged else { return };
        if let Some(document) = self.document_mut() {
            document.jump(at);
        }
    }

    /// What is special about the file. `is_there` is whether its machine answers.
    pub fn notice(&self, is_there: bool) -> Option<Notice> {
        let says = |says: &str, act| Some(Notice { says: says.into(), is_wrong: false, act });
        let wrong = |says: String, act| Some(Notice { says, is_wrong: true, act });
        let document = match &self.state {
            State::Failed(why) => return wrong(why.clone(), is_there.then_some(Act::TryAgain)),
            State::Closed => return None,
            State::Open(document) => document,
            State::Viewed(viewer) => {
                if let Some(error) = &viewer.error {
                    return wrong(error.clone(), is_there.then_some(Act::TryAgain));
                }
                if let Shows::Archive(archive) = &viewer.shows
                    && let Some(why) = &archive.broken
                {
                    return wrong(why.clone(), None);
                }
                return match (&viewer.why, viewer.loaded()) {
                    (Some(why), _) => says(why, None),
                    (None, Some(at)) => says(&format!("Loading: {:.0} %", at * 100.0), None),
                    (None, None) => None,
                };
            }
        };
        let load_whole = document.can_load_whole().then_some(Act::LoadWhole);
        if document.is_stale() {
            return wrong("Something else changed the file. Your changes don't fit it any more and can't be saved.".into(), Some(Act::DropChanges));
        }
        match &document.save_error {
            Some(NotSaved::Protected) => return wrong("Not saved yet: the system needs this folder, so a mistake here can break the machine.".into(), Some(Act::SaveAnyway)),
            Some(NotSaved::Failed(why)) => return wrong(format!("Not saved: {why}"), Some(Act::Save)),
            Some(NotSaved::Stale) | None => {}
        }
        if let Some(error) = &document.error {
            return wrong(error.clone(), is_there.then_some(Act::TryAgain));
        }
        if let Some(at) = document.loading() {
            return says(&format!("Loading the whole file: {:.0} %", at * 100.0), Some(Act::Stop));
        }
        if let Some(number) = document.looking_for() {
            return says(&format!("Looking for line {number}"), Some(Act::Stop));
        }
        if !self.note.is_empty() {
            return says(&self.note, None);
        }
        if !document.note.is_empty() {
            return says(&document.note, None);
        }
        if document.is_not_utf8() {
            return says("Not all of the file is UTF-8 text (shown as \u{FFFD}), so it can't be edited", None);
        }
        if document.is_without_version() {
            return says("This machine's agent needs an update before files on it can be edited", None);
        }
        if !document.is_in_parts() {
            return None;
        }
        if document.selects_all_loaded() {
            says("Only the part that is loaded is selected", load_whole)
        } else if document.editor.is_search_open() {
            says("Search only covers the part that is loaded", load_whole)
        } else {
            let all = document.position().size as f64 / f64::from(1 << 20);
            says(&format!("{all:.1} MB in all, loaded in parts"), load_whole)
        }
    }
}

/// Whether the person has clicked into the text with this.
pub fn is_click(message: &EditorMessage) -> bool {
    use EditorMessage as M;
    matches!(message, M::MouseClick(_) | M::DoubleClick(_) | M::TripleClick(_) | M::ShiftClick(_) | M::AltClick(_) | M::JumpClick(_) | M::ToggleFold(_) | M::ContextMenuRequested(_))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::document::Patch;

    pub fn read(text: &str, version: &str) -> Read {
        Read { bytes: text.into(), size: text.len() as u64, version: version.into() }
    }

    /// Opens a small file.
    pub fn open(text: &str) -> Tab {
        let (mut tab, mut next) = (Tab::new("d".into(), "/srv/a.txt".into()), 0);
        let Some(Command::Read { id, .. }) = tab.wanted(true, &mut next) else { panic!("it is read") };
        assert!(tab.received(id, Ok(read(text, "v0")), &mut next).is_none());
        tab
    }

    pub fn change(tab: &mut Tab, text: &str) {
        let document = tab.document_mut().expect("it is open");
        document.editor.request_focus();
        let _ = document.update(&EditorMessage::CanvasFocusGained);
        let _ = document.update(&EditorMessage::Paste(text.into()));
    }

    #[test]
    fn a_file_is_read_when_it_shows() {
        let (mut tab, mut next) = (Tab::new("d".into(), "/srv/a.txt".into()), 5);
        assert!(tab.wanted(false, &mut next).is_none());
        let Some(Command::Read { id: 6, machine, path, pieces }) = tab.wanted(true, &mut next) else { panic!() };
        assert_eq!((machine.as_str(), path.as_str(), pieces), ("d", "/srv/a.txt", vec![Piece::File(0..HEAD)]));
        assert!(tab.wanted(true, &mut next).is_none(), "once is enough");
        assert!(tab.received(99, Ok(read("other", "v")), &mut next).is_none() && tab.document().is_none(), "that was for another one");
        assert!(tab.received(6, Ok(read("text", "v")), &mut next).is_none());
        assert_eq!(tab.document().expect("it is open").editor.content(), "text");
        assert_eq!(tab.notice(true), None);
    }

    #[test]
    fn a_longer_one_is_read_whole_and_a_large_one_in_parts() {
        let text = "0123456789abcde\n".repeat(10_000);
        let (mut tab, mut next) = (Tab::new("d".into(), "/a".into()), 0);
        tab.wanted(true, &mut next);
        let start = Read { bytes: text.as_bytes()[..HEAD as usize].to_vec(), size: text.len() as u64, version: "v".into() };
        let Some(Command::Read { id, pieces, .. }) = tab.received(1, Ok(start.clone()), &mut next) else { panic!("there is more") };
        assert_eq!(pieces, [Piece::File(0..WHOLE)]);
        tab.received(id, Ok(read(&text, "v")), &mut next);
        assert!(tab.document().is_some_and(|document| !document.is_in_parts()));

        let mut tab = Tab::new("d".into(), "/b".into());
        let Some(Command::Read { id, .. }) = tab.wanted(true, &mut next) else { panic!() };
        assert!(tab.received(id, Ok(Read { size: 3 * WHOLE, ..start }), &mut next).is_none());
        let Some(Command::Read { id, pieces, .. }) = tab.wanted(true, &mut next) else { panic!("the text that shows") };
        let [Piece::File(range)] = &pieces[..] else { panic!("{pieces:?}") };
        let bytes = b"0123456789abcde\n".repeat((range.end - range.start) as usize / 16 + 1)[..(range.end - range.start) as usize].to_vec();
        tab.received(id, Ok(Read { bytes, size: 3 * WHOLE, version: "v".into() }), &mut next);
        let notice = tab.notice(true).expect("it isn't all there");
        assert_eq!((notice.says.as_str(), notice.act), ("6.0 MB in all, loaded in parts", Some(Act::LoadWhole)));
    }

    /// Opens a file with this name.
    pub fn named(name: &str, bytes: &[u8]) -> Tab {
        let (mut tab, mut next) = (Tab::new("d".into(), format!("/srv/{name}")), 0);
        tab.wanted(true, &mut next);
        let mut read = Read { bytes: bytes[..bytes.len().min(HEAD as usize)].to_vec(), size: bytes.len() as u64, version: "v".into() };
        if tab.received(1, Ok(read.clone()), &mut next).is_some() {
            read.bytes = bytes.to_vec();
            tab.received(2, Ok(read), &mut next);
        }
        tab
    }

    #[test]
    fn markdown_is_shown_as_what_it_says() {
        let mut tab = named("a.md", b"# One
");
        let items = |tab: &Tab| if let Some(Preview::Markdown(content)) = &tab.preview { content.items().len() } else { 0 };
        assert!(tab.has_preview() && tab.text().is_none() && !tab.takes_keys());
        assert_eq!(items(&tab), 1);
        // The text is there, too, and what is changed in it shows.
        tab.turn();
        assert!(tab.preview.is_none() && tab.text().is_some() && tab.takes_keys());
        change(&mut tab, "Two\n\n");
        tab.turn();
        assert!(items(&tab) == 2 && tab.is_modified());
        // It goes by the name.
        tab.moved("/srv/a.txt".into());
        assert!(tab.preview.is_none() && !tab.has_preview());
        tab.turn();
        assert!(tab.text().is_some());
        tab.moved("/srv/b.md".into());
        assert_eq!(items(&tab), 2);
    }

    #[test]
    fn a_long_text_has_no_preview_and_says_why() {
        let long = named("a.md", &b"word ".repeat(PREVIEW / 5 + 1));
        let notice = long.notice(true).expect("a reason");
        assert!(long.text().is_some() && notice.says.contains("would take too long"), "{}", notice.says);
        assert!(named("a.md", &b"word ".repeat(PREVIEW / 5)).preview.is_some());
    }

    #[test]
    fn a_drawing_is_shown_unless_it_is_broken() {
        let mut tab = named("a.svg", br#"<svg xmlns="http://www.w3.org/2000/svg" width="5" height="7"/>"#);
        assert_eq!(tab.viewer().expect("a drawing").about(), "5 × 7 · SVG");
        tab.turn();
        assert!(tab.viewer().is_none() && tab.notice(true).is_none());
        change(&mut tab, "<");
        tab.turn();
        assert!(tab.text().is_some() && tab.notice(true).is_some_and(|notice| notice.says.starts_with("The drawing can't be shown: ")));
        // What matters more is said first.
        let mut next = 5;
        assert!(tab.save(false, &mut next).is_some() && !tab.saved(&Err(NotSaved::Failed("no space".into()))));
        assert!(tab.notice(true).is_some_and(|notice| notice.says == "Not saved: no space"));
        // Repaired, it is there again.
        let document = tab.document_mut().expect("it is open");
        let _ = document.update(&EditorMessage::Undo);
        tab.turn();
        assert!(tab.viewer().is_some());
    }

    #[test]
    fn what_is_no_text_has_a_viewer() {
        let tab = named("notes.md", &crate::viewers::tests::png(30, 20));
        assert!(tab.viewer().is_some() && tab.document().is_none() && !tab.takes_keys(), "the name says something else");
        let mut tab = named("a", b"\x7fELF\0\0\0\0");
        assert!(tab.viewer().is_some_and(|viewer| viewer.about() == "Binary file · 8 bytes"));
        assert!(tab.step(Towards::Down) && tab.page(false) && tab.page(true));
        let mut next = 5;
        assert!(tab.save(true, &mut next).is_none() && !tab.is_modified());
        let text = named("a.txt", b"\xff\xfeh\0i\0");
        let document = text.text().expect("it is one");
        assert_eq!((document.editor.content().as_str(), document.editor.read_only()), ("hi", true));
        assert!(text.notice(true).is_some_and(|notice| notice.says.contains("UTF-16")));
    }

    #[test]
    fn what_fails_can_be_tried_again() {
        let (mut tab, mut next) = (Tab::new("d".into(), "/a".into()), 0);
        for is_back in [false, true] {
            let Some(Command::Read { id, .. }) = tab.wanted(true, &mut next) else { panic!() };
            tab.received(id, Err("permission denied".into()), &mut next);
            assert!(tab.wanted(true, &mut next).is_none(), "not by itself");
            let notice = tab.notice(true).expect("a reason");
            assert_eq!((notice.is_wrong, notice.act), (true, Some(Act::TryAgain)));
            assert_eq!(tab.notice(false).and_then(|it| it.act), None, "nobody would answer");
            if is_back { tab.is_back() } else { assert!(tab.act(Act::TryAgain, &mut next).is_none()) }
        }
        assert!(tab.wanted(true, &mut next).is_some());
    }

    #[test]
    fn only_changes_are_saved_and_the_reason_is_told_if_not() {
        let (mut tab, mut next) = (open("one\ntwo\n"), 10);
        assert!(tab.save(false, &mut next).is_none(), "there is nothing to save");
        change(&mut tab, "new ");
        assert!(tab.is_modified());
        let Some(Command::Patch { id: 11, patch, .. }) = tab.save(false, &mut next) else { panic!() };
        assert_eq!((patch.version.as_str(), patch.edits.len(), patch.force), ("v0", 1, false));
        assert!(tab.save(false, &mut next).is_none(), "it is on its way");
        tab.closes = true;
        assert!(tab.is_saving(11) && !tab.is_saving(99));
        assert!(!tab.saved(&Err(NotSaved::Protected)));
        assert!(!tab.closes && tab.is_modified());
        assert_eq!(tab.notice(true).and_then(|it| it.act), Some(Act::SaveAnyway));
        let Some(Command::Patch { id, patch: Patch { force: true, .. }, .. }) = tab.act(Act::SaveAnyway, &mut next) else { panic!() };
        assert!(tab.is_saving(id) && !tab.saved(&Err(NotSaved::Failed("no space".into()))));
        assert_eq!(tab.notice(true).map(|it| it.says), Some("Not saved: no space".into()));
        let Some(Command::Patch { id, .. }) = tab.act(Act::Save, &mut next) else { panic!() };
        assert!(tab.is_saving(id) && !tab.saved(&Ok(Saved { size: 12, version: "v1".into() })));
        assert!(!tab.is_modified() && tab.notice(true).is_none());
        // It closes once it is saved, but not if something was typed meanwhile.
        for (typed, closes) in [("", true), ("more", false)] {
            change(&mut tab, "x");
            assert!(tab.save(false, &mut next).is_some());
            tab.closes = true;
            if !typed.is_empty() {
                change(&mut tab, typed);
            }
            assert_eq!(tab.saved(&Ok(Saved { size: 13, version: "v2".into() })), closes);
            assert!(!tab.closes);
        }
    }

    #[test]
    fn names_of_syntaxes() {
        for (path, name) in [("/a/b.PHP", "php"), ("/a.d/Makefile", "makefile"), ("C:\\x\\y.tar.gz", "gz"), ("/.bashrc", "bashrc")] {
            assert_eq!(syntax(path), name);
        }
    }
}

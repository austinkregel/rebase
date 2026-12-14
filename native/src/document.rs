//! One open file: what of it is in the editor, what to read next, and what was changed.
//!
//! Up to [`WHOLE`] a file is read whole. A larger one is shown in parts: the editor holds a few
//! megabytes around what is in view, the next part is read before the view gets there, and
//! distant ones are dropped. What was edited is kept here, also when its text is dropped, and
//! only that is sent to save it.
//!
//! Every offset counts in the text as it is now, with the changes.
//!
//! Nothing here waits or draws. [`Document::next_read`] says what to read, and
//! [`Document::received`] takes what came. [`Document::save`] says what to write, and
//! [`Document::saved`] takes what came of it.

mod changes;
mod file;
mod pieces;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ops::Range;

use iced::Task;
use iced_code_editor::{CodeEditor, LspPosition, LspRange, LspTextChange, Message};

use crate::look;
use changes::{Change, Lines, Steps};
use pieces::Pieces;
pub use file::{NotSaved, Patch, Read, Saved};
pub use pieces::{Edit, Piece};

const MB: u64 = 1 << 20;

/// Files up to this size are read whole at once.
pub const WHOLE: u64 = 2 * MB;
/// The most the editor can hold: what Rebase's editor can today
/// (`FILE_LIMITS.editableMaxBytes`).
pub const MOST: u64 = 25 * MB;
/// How much one read asks for.
const PART: u64 = MB;
/// The next part is read when less than this is left in the direction of the view.
const AHEAD: u64 = MB / 2;
/// How much the editor holds before something is dropped.
const HELD: u64 = 4 * MB;
/// This much before and after the view is never dropped.
const KEPT: u64 = MB + MB / 2;
/// Dropping less is not worth it.
const LEAST_DROPPED: u64 = MB / 4;
/// What a file is judged by: whether it is text, and for the colours what it starts with.
pub const HEAD: u64 = 64 << 10;
/// A part is cut at a line break if there is one this close to its end.
const NEAR: usize = 64 << 10;
/// Lines shown above the one that was gone to.
const LINES_ABOVE: usize = 5;

const START: (usize, usize) = (0, 0);
const END: (usize, usize) = (usize::MAX, 0);

/// A range to read, and what for.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    /// Counts up. The answer to another one than the last is of no use any more.
    id: u64,
    offset: u64,
    /// What is there: bytes to read from the file, and changed ones that are not saved yet.
    pub pieces: Vec<Piece>,
    why: Why,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Why {
    /// The text after the loaded one.
    After,
    /// The text before it.
    Before,
    /// Text from somewhere else, to show instead.
    Jump(Goal),
    /// Text to count lines in, up to a line (counted from 0).
    Count(usize),
}

/// Where in the file to go.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Goal {
    /// This byte at the top of the view.
    Top(u64),
    /// The line at this byte, with some lines above it.
    Line(u64),
    /// The end of the file.
    End,
    /// A line counted from 0.
    Number(usize),
}

/// The bytes the editor has, and where lines start in them.
struct Loaded {
    start: u64,
    bytes: Vec<u8>,
    lines: Vec<usize>,
    /// How many lines the editor had for them when they were last the same.
    shown: usize,
}

impl Loaded {
    fn new(start: u64, bytes: Vec<u8>) -> Self {
        let mut loaded = Self { start, bytes, lines: Vec::new(), shown: 0 };
        loaded.find_lines();
        loaded
    }

    fn find_lines(&mut self) {
        self.lines.clear();
        self.lines.push(0);
        self.lines.extend(self.bytes.iter().enumerate().filter(|(_, b)| **b == b'\n').map(|(i, _)| i + 1));
    }

    fn replace(&mut self, range: Range<usize>, inserted: &[u8]) {
        let first = self.lines.partition_point(|line| *line <= range.start);
        let last = self.lines.partition_point(|line| *line <= range.end);
        for line in &mut self.lines[last..] {
            *line = *line - range.end + range.start + inserted.len();
        }
        let new = inserted.iter().enumerate().filter(|(_, b)| **b == b'\n').map(|(i, _)| range.start + i + 1);
        self.lines.splice(first..last, new);
        self.bytes.splice(range, inserted.iter().copied());
    }

    fn end(&self) -> u64 {
        self.start + self.bytes.len() as u64
    }

    fn index(&self, offset: u64) -> usize {
        (offset.clamp(self.start, self.end()) - self.start) as usize
    }

    /// The editor's line and column for a byte of the file.
    fn place(&self, offset: u64) -> (usize, usize) {
        let at = self.index(offset);
        let line = self.lines.partition_point(|start| *start <= at) - 1;
        (line, characters(&self.bytes[self.lines[line]..at]))
    }

    /// The byte of the file at the editor's line and column.
    fn offset(&self, (line, column): (usize, usize)) -> u64 {
        let Some(start) = self.lines.get(line).copied() else { return self.end() };
        let end = self.lines.get(line + 1).copied().unwrap_or(self.bytes.len());
        self.start + (start + byte_of(&self.bytes[start..end], column)) as u64
    }

    /// What a change does to the loaded text, if anything. Of one that goes beyond it only the
    /// removed bytes count.
    fn change_here(&self, change: &Change) -> Option<Change> {
        let all = self.start..=self.end();
        if all.contains(&change.offset) && all.contains(&change.end()) {
            return Some(change.clone());
        }
        let (from, to) = (change.offset.max(self.start), change.end().min(self.end()));
        (from < to).then(|| Change { offset: from, removed: self.bytes[self.index(from)..self.index(to)].to_vec(), inserted: Vec::new() })
    }
}

/// What the editor shows of some bytes, and whether they are UTF-8.
fn decode(bytes: &[u8]) -> (String, bool) {
    match String::from_utf8_lossy(bytes) {
        Cow::Borrowed(text) => (text.to_owned(), true),
        Cow::Owned(text) => (text, false),
    }
}

/// How many characters text has once what is not UTF-8 is replaced.
fn characters(bytes: &[u8]) -> usize {
    if bytes.is_ascii() {
        return bytes.len();
    }
    bytes.utf8_chunks().map(|chunk| chunk.valid().chars().count() + usize::from(!chunk.invalid().is_empty())).sum()
}

/// Where a character of such text starts, or the end of it.
fn byte_of(bytes: &[u8], mut character: usize) -> usize {
    if bytes.is_ascii() {
        return character.min(bytes.len());
    }
    let mut before = 0;
    for chunk in bytes.utf8_chunks() {
        for (byte, _) in chunk.valid().char_indices() {
            if character == 0 {
                return before + byte;
            }
            character -= 1;
        }
        before += chunk.valid().len();
        if character == 0 {
            return before;
        }
        if !chunk.invalid().is_empty() {
            character -= 1;
            before += chunk.invalid().len();
        }
    }
    before
}

/// Where a part can start without cutting a line, or at least a character, in two.
fn clean_start(bytes: &[u8]) -> usize {
    if let Some(at) = bytes.iter().take(NEAR).position(|b| *b == b'\n') {
        return at + 1;
    }
    let rest = bytes.iter().take(3).take_while(|b| **b & 0xC0 == 0x80).count();
    // Four or more of them are no character, wherever it is cut.
    if bytes.get(rest).is_some_and(|b| b & 0xC0 == 0x80) { 0 } else { rest }
}

/// Where a part best starts: with a line or, within a very long one, where a value most likely
/// does. From inside a string the colours of all that follows would be wrong.
fn good_start(bytes: &[u8]) -> usize {
    let cut = clean_start(bytes);
    if bytes[..cut].ends_with(b"\n") {
        return cut;
    }
    let near = &bytes[cut..bytes.len().min(cut + NEAR)];
    cut + near.utf8_chunks().next().map_or(0, |text| CodeEditor::start_within_line(text.valid()))
}

/// Where it can end. Never between the two bytes of a Windows line break.
fn clean_end(bytes: &[u8]) -> usize {
    let near = bytes.len().saturating_sub(NEAR);
    if let Some(at) = bytes[near..].iter().rposition(|b| *b == b'\n') {
        return near + at + 1;
    }
    let mut end = bytes.len();
    let rest = bytes.iter().rev().take(3).take_while(|b| **b & 0xC0 == 0x80).count();
    if let Some(first) = bytes.len().checked_sub(rest + 1) {
        let length = match bytes[first] {
            0xC0..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF7 => 4,
            _ => 1,
        };
        if first + length > bytes.len() {
            end = first;
        }
    }
    if bytes[..end].ends_with(b"\r") { end - 1 } else { end }
}

fn count_breaks(bytes: &[u8]) -> usize {
    bytes.iter().filter(|b| **b == b'\n').count()
}

/// Whether bytes are of something else than text. As in Rebase (`sniff`).
fn is_binary(head: &[u8]) -> bool {
    let scanned = &head[..head.len().min(4096)];
    let control = scanned.iter().filter(|b| **b < 9 || (11..=12).contains(*b) || (14..32).contains(*b)).count();
    scanned.contains(&0) || control * 10 > scanned.len() * 3
}

pub struct Document {
    pub editor: CodeEditor,
    loaded: Loaded,
    /// All of the text.
    pieces: Pieces,
    steps: Steps,
    /// The file that is read and changed: its size, and what names this state of it.
    file_size: u64,
    version: String,
    /// The number of the editor's text that `loaded` has.
    revision: u64,
    /// Where the cursor was after a character was typed. If the next one is typed there, one
    /// undo takes back both.
    typed_to: Option<u64>,
    /// The state that is being saved, and the changes since.
    saving: Option<(u64, Vec<Change>)>,
    /// Whether a line starts where the loaded text does, as far as that is known.
    starts_line: bool,
    /// What the file starts with.
    head: String,
    /// How many lines end before these bytes, as far as that is known.
    known: BTreeMap<u64, usize>,
    goal: Option<Goal>,
    /// What is being read.
    waiting: Option<(u64, Why)>,
    /// Whether to load all of it, and then to keep it.
    all: bool,
    not_utf8: bool,
    /// The file was changed by something else, so the changes here don't fit it any more.
    is_stale: bool,
    /// What went wrong. Nothing more is read until [`Document::try_again`].
    pub error: Option<String>,
    /// Why the last try to save failed.
    pub save_error: Option<NotSaved>,
    /// Something to say about the last action, or about the file.
    pub note: String,
    requests: u64,
}

/// What is in view, in bytes of the text.
#[derive(Debug, Clone, PartialEq)]
pub struct Position {
    pub view: Range<u64>,
    pub size: u64,
}

impl Document {
    /// Opens a file of which the start was read, or all of it: then it stays loaded.
    pub fn open(start: Read, syntax: &str) -> Result<Self, String> {
        let Read { bytes, size, version } = start;
        let head = &bytes[..bytes.len().min(HEAD as usize)];
        if is_binary(head) {
            return Err("this is not a text file".into());
        }
        let head = String::from_utf8_lossy(&head[..clean_end(head)]).into_owned();
        let editor = look::editor("", syntax);
        let mut document = Self {
            revision: editor.revision(),
            editor,
            loaded: Loaded::new(0, Vec::new()),
            pieces: Pieces::of_file(size),
            steps: Steps::default(),
            file_size: size,
            version,
            typed_to: None,
            saving: None,
            starts_line: true,
            head,
            known: BTreeMap::from([(0, 0)]),
            goal: Some(Goal::Top(0)),
            waiting: None,
            all: false,
            not_utf8: false,
            is_stale: false,
            error: None,
            save_error: None,
            note: String::new(),
            requests: 0,
        };
        if bytes.len() as u64 == size {
            document.all = true;
            document.show(0, bytes, Goal::Top(0));
        }
        document.set_up();
        Ok(document)
    }

    /// Hands a message to the editor, except for what concerns more than it has, and keeps
    /// what that changed.
    pub fn update(&mut self, message: &Message) -> Task<Message> {
        match message {
            // Only to be looked at and copied.
            Message::Undo | Message::Redo if self.is_stale => return Task::none(),
            Message::CtrlHome if self.loaded.start > 0 => {
                self.go(Goal::Top(0));
                return Task::none();
            }
            Message::CtrlEnd if self.loaded.end() < self.size() => {
                self.go(Goal::End);
                return Task::none();
            }
            Message::GotoLineOutside(number) if self.is_in_parts() => {
                self.go(Goal::Number(number - 1));
                return Task::none();
            }
            Message::GotoLineOutside(_) => {
                self.note = format!("The file has {} lines", self.editor.lines().count());
                return self.editor.update(&Message::CtrlEnd);
            }
            Message::Undo => {
                let changes = self.steps.undo();
                return self.change(changes);
            }
            Message::Redo => {
                let changes = self.steps.redo();
                return self.change(changes);
            }
            Message::CtrlHome | Message::CtrlEnd | Message::OpenGotoLine => self.note.clear(),
            _ => {}
        }
        let cursor = self.cursor();
        let task = self.editor.update(message);
        if self.editor.revision() != self.revision {
            self.edited(cursor, matches!(message, Message::CharacterInput(_)));
        }
        task
    }

    /// The byte at the cursor.
    fn cursor(&self) -> u64 {
        self.loaded.offset(self.editor.cursor_position())
    }

    /// Keeps what was changed in the editor. The cursor was at `cursor` before that.
    fn edited(&mut self, cursor: u64, is_typed: bool) {
        self.revision = self.editor.revision();
        let Loaded { start, bytes, lines, shown } = &self.loaded;
        let now: Vec<&str> = self.editor.lines().collect();
        let before = Lines { bytes, starts: lines, count: *shown };
        let mut changes = before.changes(&now, (cursor - start) as usize);
        if changes.is_empty() {
            return;
        }
        for change in &mut changes {
            change.offset += start;
        }
        let goes_on = is_typed && self.typed_to == Some(cursor);
        self.apply(&changes);
        self.loaded.shown = self.editor.lines().count();
        self.steps.add(changes, goes_on);
        self.typed_to = is_typed.then(|| self.cursor());
    }

    /// Changes the text here, not in the editor.
    fn apply(&mut self, changes: &[Change]) {
        // The last ones first: that way the others keep their places.
        for change in changes.iter().rev() {
            let Change { offset, removed, inserted } = change;
            let end = change.end();
            let moved = |at: u64| at - end + offset + inserted.len() as u64;

            self.pieces.replace(*offset..end, inserted);
            if let Some((_, since)) = &mut self.saving {
                since.push(change.clone());
            }
            let later = self.known.split_off(&(offset + 1)).split_off(&end);
            let lines = |lines: usize| lines + count_breaks(inserted) - count_breaks(removed);
            self.known.extend(later.into_iter().map(|(at, before)| (moved(at), lines(before))));
            if let Some(Goal::Top(at) | Goal::Line(at)) = &mut self.goal {
                *at = if *at >= end { moved(*at) } else { (*at).min(*offset) };
            }

            let here = self.loaded.change_here(change);
            let is_here = here.as_ref() == Some(change);
            if !is_here {
                // It was read for the text as it was.
                self.waiting = None;
            }
            if let Some(here) = here {
                let range = self.loaded.index(here.offset)..self.loaded.index(here.end());
                self.loaded.replace(range, &here.inserted);
            }
            if *offset < self.loaded.start {
                if end >= self.loaded.start {
                    // What comes before is not known if nothing was inserted.
                    self.starts_line = inserted.ends_with(b"\n");
                }
                self.loaded.start = moved(self.loaded.start.max(end));
            }
        }
        if matches!(self.waiting, Some((_, Why::Jump(_) | Why::Count(_)))) {
            self.waiting = None;
        }
    }

    /// Makes changes for undo or redo, and goes there.
    fn change(&mut self, changes: Option<Vec<Change>>) -> Task<Message> {
        let Some(changes) = changes else { return Task::none() };
        self.typed_to = None;
        let here: Vec<Change> = changes.iter().filter_map(|it| self.loaded.change_here(it)).collect();
        // The editor does not count a line break at the very end, so it gets its end anew.
        let (at_end, others): (Vec<_>, Vec<_>) = here.into_iter().partition(|it| it.end() == self.loaded.end());
        let edits: Vec<LspTextChange> = others
            .iter()
            .map(|change| LspTextChange {
                range: LspRange { start: self.position_of(change.offset), end: self.position_of(change.end()) },
                text: String::from_utf8_lossy(&change.inserted).replace("\r\n", "\n"),
            })
            .collect();
        let end = at_end.last().map(|it| it.inserted.len());
        self.apply(&changes);

        self.editor.set_read_only(false);
        self.editor.apply_lsp_text_edits(&edits);
        if let Some(end) = end {
            let from = self.loaded.bytes.len() - end;
            let text = String::from_utf8_lossy(&self.loaded.bytes[from..]).into_owned();
            self.editor.replace_around(START..self.loaded.place(self.loaded.start + from as u64), "", &text);
        }
        self.set_up();

        let moved: i64 = changes.iter().rev().skip(1).map(|it| it.inserted.len() as i64 - it.removed.len() as i64).sum();
        let Some(last) = changes.last() else { return Task::none() };
        let to = last.offset.saturating_add_signed(moved) + last.inserted.len() as u64;
        if (self.loaded.start..=self.loaded.end()).contains(&to) && !self.loaded.bytes.is_empty() {
            self.goal = None;
            let (line, column) = self.loaded.place(to);
            self.editor.set_cursor(line, column)
        } else {
            self.go(Goal::Line(to));
            Task::none()
        }
    }

    fn position_of(&self, offset: u64) -> LspPosition {
        let (line, column) = self.loaded.place(offset);
        LspPosition { line: line as u32, character: column as u32 }
    }

    /// Whether there are changes that are not saved.
    pub fn is_modified(&self) -> bool {
        self.steps.is_modified()
    }

    pub fn is_saving(&self) -> bool {
        self.saving.is_some()
    }

    /// Whether the file was changed by something else while there are changes here.
    pub fn is_stale(&self) -> bool {
        self.is_stale
    }

    /// Returns what to write to the file, if there is anything. Nothing is read until
    /// [`Document::saved`] got what came of it.
    pub fn save(&mut self, force: bool) -> Option<Patch> {
        if !self.is_modified() || self.is_saving() || self.is_stale {
            return None;
        }
        self.save_error = None;
        self.typed_to = None;
        // It could be read before or after the file is another one.
        self.waiting = None;
        self.saving = Some((self.steps.state(), Vec::new()));
        Some(Patch { version: self.version.clone(), edits: self.pieces.edits(self.file_size), force })
    }

    /// Takes what came of saving. Changes that were made meanwhile are still to be saved.
    pub fn saved(&mut self, result: Result<Saved, NotSaved>) {
        let Some((state, since)) = self.saving.take() else { return };
        match result {
            Ok(Saved { size, version }) => {
                (self.file_size, self.version) = (size, version);
                self.pieces = Pieces::of_file(size);
                for change in since {
                    self.pieces.replace(change.offset..change.end(), &change.inserted);
                }
                self.steps.saved(state);
            }
            Err(NotSaved::Stale) => self.set_stale(),
            Err(why) => self.save_error = Some(why),
        }
    }

    fn set_stale(&mut self) {
        self.is_stale = true;
        self.waiting = None;
        self.lock();
    }

    /// Reads the file again, without the changes made here.
    pub fn drop_changes(&mut self) {
        let top = self.position().view.start;
        self.read_anew(self.file_size, String::new(), top);
    }

    /// Goes on with another state of the file. Nothing here belongs to it.
    fn read_anew(&mut self, size: u64, version: String, top: u64) {
        if size <= self.file_size {
            // If it only grew, as logs do, the lines before are most likely the same.
            self.known = BTreeMap::from([(0, 0)]);
        }
        (self.file_size, self.version) = (size, version);
        self.pieces = Pieces::of_file(size);
        self.steps = Steps::default();
        self.is_stale = false;
        self.save_error = None;
        self.typed_to = None;
        self.go(Goal::Top(top.min(size)));
        self.lock();
    }

    /// Only what can be saved can be edited.
    fn lock(&mut self) {
        self.editor.set_read_only(self.not_utf8 || self.is_stale || self.is_without_version());
    }

    fn size(&self) -> u64 {
        self.pieces.len()
    }

    fn go(&mut self, goal: Goal) {
        self.goal = Some(goal);
        // Whatever is being read was for another place.
        self.waiting = None;
        self.note.clear();
        self.error = None;
    }

    /// Shows the text at a place from 0 to 1 in the file, if it is loaded. If not,
    /// [`Document::jump`] gets it.
    pub fn show_if_loaded(&mut self, at: f64) -> bool {
        let offset = self.offset_at(at);
        let (start, end) = (self.loaded.start, self.loaded.end());
        // The view must be full.
        let last = if end == self.size() { end } else { end.saturating_sub(HEAD) };
        if self.loaded.bytes.is_empty() || !(start..=last).contains(&offset) {
            return false;
        }
        let (line, column) = self.loaded.place(line_near(&self.loaded, offset));
        self.goal = None;
        self.editor.show_at_top(line, column);
        true
    }

    /// Goes to a place from 0 to 1 in the file.
    pub fn jump(&mut self, at: f64) {
        if !self.show_if_loaded(at) {
            self.go(if at >= 1.0 { Goal::End } else { Goal::Top(self.offset_at(at)) });
        }
    }

    fn offset_at(&self, at: f64) -> u64 {
        let Position { view, size } = self.position();
        (at.clamp(0.0, 1.0) * size.saturating_sub(view.end - view.start) as f64) as u64
    }

    /// What of the text is in view.
    pub fn position(&self) -> Position {
        let Range { start, end } = self.editor.visible_range();
        let (start, mut end) = (self.loaded.offset(start), self.loaded.offset(end));
        // The last line break has no line after it to be seen.
        if matches!(&self.loaded.bytes[self.loaded.index(end)..], b"\n" | b"\r\n") {
            end = self.loaded.end();
        }
        Position { view: start..end.max(start), size: self.size() }
    }

    /// Which bytes the editor has.
    pub fn loaded(&self) -> Range<u64> {
        self.loaded.start..self.loaded.end()
    }

    /// Whether something else than what is in view was asked for, and is not there yet.
    pub fn is_going(&self) -> bool {
        self.goal.is_some()
    }

    /// The number of the line that is being looked for.
    pub fn looking_for(&self) -> Option<usize> {
        match self.goal {
            Some(Goal::Number(line)) => Some(line + 1),
            _ => None,
        }
    }

    /// Whether all of the text in the editor is selected, though it is not all of the file.
    pub fn selects_all_loaded(&self) -> bool {
        self.is_in_parts()
            && self.editor.selection_range().is_some_and(|(from, to)| {
                let rest = &self.loaded.bytes[self.loaded.index(self.loaded.offset(to))..];
                from == START && matches!(rest, b"" | b"\n" | b"\r\n")
            })
    }

    /// The cursor's column, counted from 0, if the start of its line is loaded.
    pub fn column(&self) -> Option<usize> {
        let (line, column) = self.editor.cursor_position();
        (line > 0 || self.starts_line).then_some(column)
    }

    /// How much of the file is there, from 0 to 1, while all of it is being loaded.
    pub fn loading(&self) -> Option<f64> {
        (self.all && self.is_in_parts()).then(|| self.loaded.bytes.len() as f64 / self.size() as f64)
    }

    /// Whether the file has bytes that are no UTF-8 text. It can't be edited then.
    pub fn is_not_utf8(&self) -> bool {
        self.not_utf8
    }

    /// An agent that doesn't name the state a file is in (before file_patch) can't change parts
    /// of it either.
    pub fn is_without_version(&self) -> bool {
        self.version.is_empty()
    }

    /// Whether only a part of the file is in the editor.
    pub fn is_in_parts(&self) -> bool {
        self.loaded() != (0..self.size())
    }

    /// Whether the file is too long to be loaded whole without being asked to.
    pub fn is_large(&self) -> bool {
        self.size() > WHOLE
    }

    /// Whether all of the file can be loaded.
    pub fn can_load_whole(&self) -> bool {
        self.size() <= MOST
    }

    /// Starts loading all of the file, to search it or to select all.
    pub fn load_whole(&mut self) {
        self.all = self.can_load_whole();
    }

    /// Stops what takes long: loading the whole file, or looking for a line.
    pub fn stop(&mut self) {
        self.all = false;
        self.waiting = None;
        // Without any text there is nothing to go back to.
        self.goal = self.loaded.bytes.is_empty().then_some(Goal::Top(0));
    }

    /// Reads on after an error.
    pub fn try_again(&mut self) {
        self.error = None;
    }

    /// Returns what to read now, if anything. Call it after every change, also of the view.
    pub fn next_read(&mut self) -> Option<Request> {
        if self.error.is_some() || self.is_stale || self.is_saving() || self.waiting.is_some() {
            return None;
        }
        let (offset, length, why) = self.next_part()?;
        self.requests += 1;
        self.waiting = Some((self.requests, why));
        Some(Request { id: self.requests, offset, pieces: self.pieces.part(offset..offset + length), why })
    }

    fn next_part(&mut self) -> Option<(u64, u64, Why)> {
        let Position { view, size } = self.position();
        let around = |offset: u64| {
            let start = offset.saturating_sub(PART / 4).min(size.saturating_sub(PART));
            // From a place that is known the line numbers are too.
            let start = self.known.range(start.saturating_sub(PART / 4)..=start).next_back().map_or(start, |(known, _)| *known);
            start.saturating_sub(1)
        };
        match self.goal {
            // There may be nothing left to go to.
            Some(_) if size == 0 => {
                self.show(0, Vec::new(), Goal::Top(0));
                None
            }
            Some(goal @ (Goal::Top(offset) | Goal::Line(offset))) => Some((around(offset), PART + 1, Why::Jump(goal))),
            Some(Goal::End) => Some((size.saturating_sub(PART + 1), PART + 1, Why::Jump(Goal::End))),
            Some(Goal::Number(line)) => {
                // A place with that number of lines before it may be in the middle of the line.
                let (offset, _) = self.known.iter().rev().find(|(offset, lines)| **lines < line || **offset == 0)?;
                Some((*offset, PART, Why::Count(line)))
            }
            None => {
                let Range { start, end } = self.loaded();
                let is_after = end < size && (self.all || end - view.end < AHEAD);
                let is_before = start > 0 && (self.all || view.start - start < AHEAD);
                if (is_after || is_before) && !self.all && self.is_held_by_selection() {
                    self.note = "The selection is as long as can be loaded (25 MB)".into();
                    return None;
                }
                if is_after {
                    Some((end, PART, Why::After))
                } else if is_before {
                    let from = start.saturating_sub(PART);
                    Some((from, start - from, Why::Before))
                } else {
                    None
                }
            }
        }
    }

    /// Whether nothing more can be loaded because the selection keeps all of it.
    fn is_held_by_selection(&self) -> bool {
        self.loaded.bytes.len() as u64 >= MOST && self.editor.selection_range().is_some()
    }

    /// Takes what a read gave.
    pub fn received(&mut self, request: &Request, read: Result<Read, String>) {
        if self.waiting != Some((request.id, request.why)) {
            return;
        }
        self.waiting = None;
        let Read { bytes, size, version } = match read {
            Ok(read) => read,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        // Counting lines is always followed by a jump, which notices it too.
        if version != self.version && !matches!(request.why, Why::Count(_)) {
            if self.is_modified() {
                self.set_stale();
                return;
            }
            let is_only_file = request.pieces.iter().all(|it| matches!(it, Piece::File(_)));
            let is_complete = size >= self.file_size && is_only_file;
            let top = self.position().view.start;
            self.read_anew(size, version, top);
            match request.why {
                // This read got the file as it is now already. Otherwise one that is written to
                // all the time would never be shown.
                Why::Jump(goal) if is_complete => self.goal = Some(goal),
                Why::Jump(Goal::Top(at) | Goal::Line(at)) => {
                    self.goal = Some(Goal::Top(at.min(size)));
                    return;
                }
                Why::Jump(goal) => {
                    self.goal = Some(goal);
                    return;
                }
                _ => {
                    self.note = "Something else changed the file, so it was read again".into();
                    return;
                }
            }
        }
        if bytes.is_empty() && request.offset < self.size() {
            self.error = Some("Reading gave nothing, though the file goes on".into());
            return;
        }
        match request.why {
            Why::After => self.add_after(bytes),
            Why::Before => self.add_before(bytes),
            Why::Jump(goal) => self.show(request.offset, bytes, goal),
            Why::Count(line) => self.count(request.offset, &bytes, line),
        }
    }

    /// How much can be dropped at each end: none of the view, of what is near it, or of the
    /// selection.
    fn droppable(&self, added: u64) -> (u64, u64) {
        if self.all {
            return (0, 0);
        }
        let mut view = self.position().view;
        view = view.start.saturating_sub(KEPT)..view.end + KEPT;
        if let Some((start, end)) = self.editor.selection_range() {
            view = view.start.min(self.loaded.offset(start))..view.end.max(self.loaded.offset(end));
        }
        let excess = (self.loaded.bytes.len() as u64 + added).saturating_sub(HELD);
        let at_most = |free: u64| Some(free.min(excess)).filter(|it| *it >= LEAST_DROPPED).unwrap_or(0);
        (at_most(view.start.saturating_sub(self.loaded.start)), at_most(self.loaded.end().saturating_sub(view.end)))
    }

    fn add_after(&mut self, mut bytes: Vec<u8>) {
        let (free, _) = self.droppable(bytes.len() as u64);
        if self.loaded.end() + (bytes.len() as u64) < self.size() {
            bytes.truncate(clean_end(&bytes));
        }
        let mut start = START;
        if free > 0 {
            let (line, column) = self.loaded.place(self.loaded.start + free);
            start = self.editor.cut_before(line, column);
        }
        let dropped = self.loaded.index(self.loaded.offset(start));
        let (text, is_utf8) = decode(&bytes);
        self.not_utf8 |= !is_utf8;
        self.editor.replace_around(start..END, "", &text);
        self.remember();
        if dropped > 0 {
            self.starts_line = self.loaded.bytes[..dropped].ends_with(b"\n");
        }
        self.loaded.bytes.drain(..dropped);
        self.loaded.start += dropped as u64;
        self.loaded.bytes.extend(bytes);
        self.loaded_changed();
    }

    fn add_before(&mut self, mut bytes: Vec<u8>) {
        let (_, free) = self.droppable(bytes.len() as u64);
        if bytes.len() as u64 != self.loaded.start.min(PART) {
            // It has to end where the loaded text starts.
            self.error = Some("A read ended before the text that comes after it".into());
            return;
        }
        self.starts_line = true;
        if bytes.len() as u64 != self.loaded.start {
            let cut = good_start(&bytes);
            self.starts_line = bytes.drain(..cut).next_back() == Some(b'\n');
        }
        let mut end = END;
        if free > 0 {
            let (line, column) = self.loaded.place(self.loaded.end() - free);
            end = self.editor.cut_before(line, column);
        }
        let kept = self.loaded.index(self.loaded.offset(end));
        let start = self.loaded.start - bytes.len() as u64;
        self.editor.set_text_before(if start == 0 { "" } else { &self.head });
        let (text, is_utf8) = decode(&bytes);
        self.not_utf8 |= !is_utf8;
        self.editor.replace_around(START..end, &text, "");
        self.remember();
        self.loaded.start = start;
        self.loaded.bytes.truncate(kept);
        self.loaded.bytes.splice(..0, bytes);
        self.loaded_changed();
    }

    fn show(&mut self, mut offset: u64, mut bytes: Vec<u8>, goal: Goal) {
        if offset + (bytes.len() as u64) < self.size() {
            bytes.truncate(clean_end(&bytes));
        }
        self.starts_line = offset == 0;
        if offset > 0 {
            // It was read from one byte earlier, which tells whether a line starts here.
            let lines = self.known.get(&(offset + 1)).copied();
            let cut = if bytes.starts_with(b"\n") { 1 } else { good_start(&bytes) };
            self.starts_line = bytes[..cut].ends_with(b"\n");
            if let (Some(lines), Some(rest)) = (lines, bytes.get(1..cut)) {
                self.known.insert(offset + cut as u64, lines + count_breaks(rest));
            }
            bytes.drain(..cut);
            offset += cut as u64;
        }
        self.loaded = Loaded::new(offset, bytes);
        let target = match goal {
            Goal::Top(0) => 0,
            Goal::Top(to) => line_near(&self.loaded, to.max(offset)),
            Goal::Line(to) => to,
            Goal::End | Goal::Number(_) => self.loaded.end(),
        };
        // In a file that something else changed it can be within a character now.
        let after = self.loaded.index(target);
        let is_start = |at: &usize| self.loaded.bytes.get(*at).is_none_or(|b| b & 0xC0 != 0x80);
        let at = (after.saturating_sub(3)..=after).rev().find(is_start).unwrap_or(after);
        let (before, is_before_utf8) = decode(&self.loaded.bytes[..at]);
        let (after, is_after_utf8) = decode(&self.loaded.bytes[at..]);
        self.not_utf8 |= !(is_before_utf8 && is_after_utf8);
        self.editor.set_text_before(if offset == 0 { "" } else { &self.head });
        self.editor.replace_around(START..START, &before, &after);
        let (line, column) = self.loaded.place(self.loaded.start + at as u64);
        self.goal = None;
        self.loaded_changed();
        match goal {
            Goal::Line(_) => self.editor.show_at_top(line.saturating_sub(LINES_ABOVE), 0),
            _ => self.editor.show_at_top(line, column),
        }
    }

    /// Looks for a line in the text after a place where the number of lines is known.
    fn count(&mut self, offset: u64, bytes: &[u8], line: usize) {
        let Some(before) = self.known.get(&offset).copied() else { return };
        let mut breaks = bytes.iter().enumerate().filter(|(_, b)| **b == b'\n').map(|(i, _)| i + 1);
        let found = if line == before { Some(0) } else { breaks.nth(line - before - 1) };
        let is_last = offset + bytes.len() as u64 >= self.size();
        match found {
            // After the last line break there may be no line.
            Some(at) if offset + (at as u64) < self.size() => {
                let at = offset + at as u64;
                self.known.insert(at, line);
                self.goal = Some(Goal::Line(at));
            }
            _ if !is_last => {
                let end = clean_end(bytes);
                self.known.insert(offset + end as u64, before + count_breaks(&bytes[..end]));
            }
            _ => {
                let lines = before + count_breaks(bytes) + usize::from(!bytes.ends_with(b"\n") && !bytes.is_empty());
                self.note = format!("The file has {lines} lines");
                self.goal = Some(Goal::End);
            }
        }
    }

    fn loaded_changed(&mut self) {
        self.loaded.find_lines();
        self.set_up();
    }

    /// Tells the editor about its text once it has another one than before.
    fn set_up(&mut self) {
        self.loaded.shown = self.editor.lines().count();
        self.revision = self.editor.revision();
        self.remember();
        self.lock();
        self.editor.set_excerpt(self.is_large());
        self.editor.set_first_line_number(self.lines_before().map(|lines| lines + 1));
    }

    /// How many lines end before the loaded text, if that is known.
    fn lines_before(&self) -> Option<usize> {
        let Loaded { start, bytes, .. } = &self.loaded;
        let (known, lines) = self.known.range(*start..=self.loaded.end()).next()?;
        Some(lines - count_breaks(&bytes[..(known - start) as usize]))
    }

    /// Notes how many lines end before the loaded text and at its end.
    fn remember(&mut self) {
        if let Some(lines) = self.lines_before() {
            self.known.insert(self.loaded.start, lines);
            self.known.insert(self.loaded.end(), lines + self.loaded.lines.len() - 1);
        }
    }
}

/// The start of the line at a byte, if that is near.
fn line_near(loaded: &Loaded, offset: u64) -> u64 {
    let at = loaded.index(offset);
    let start = loaded.lines[loaded.lines.partition_point(|start| *start <= at) - 1];
    if at - start <= NEAR {
        return loaded.start + start as u64;
    }
    loaded.start + clean_end(&loaded.bytes[..at]) as u64
}

#[cfg(test)]
mod tests;

//! One open file: what of it is in the editor, and what to read next.
//!
//! Up to [`WHOLE`] a file is read whole and can be edited. A larger one is shown in parts:
//! the editor holds a few megabytes around what is in view, the next part is read before
//! the view gets there, and distant ones are dropped. That can only be read. Up to
//! [`EDITABLE`] the whole file can still be loaded to edit it.
//!
//! Nothing here waits or draws. [`Document::next_read`] says what to read, and
//! [`Document::received`] takes what came.

use std::collections::BTreeMap;
use std::ops::Range;

use iced::Task;
use iced_code_editor::{CodeEditor, Message};

use crate::look;
use crate::source::Read;

const MB: u64 = 1 << 20;

/// Files up to this size are read whole at once.
pub const WHOLE: u64 = 2 * MB;
/// The largest file that can be edited (`FILE_LIMITS.editableMaxBytes` in Rebase).
pub const EDITABLE: u64 = 25 * MB;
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
    pub offset: u64,
    pub length: u64,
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
    /// A piece of the whole file, to edit it.
    Whole,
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
}

impl Loaded {
    fn new(start: u64, bytes: Vec<u8>) -> Self {
        let mut loaded = Self { start, bytes, lines: Vec::new() };
        loaded.find_lines();
        loaded
    }

    fn find_lines(&mut self) {
        self.lines.clear();
        self.lines.push(0);
        self.lines.extend(self.bytes.iter().enumerate().filter(|(_, b)| **b == b'\n').map(|(i, _)| i + 1));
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

/// Reading a file in parts.
struct Parts {
    loaded: Loaded,
    size: u64,
    /// Whether a line starts where the loaded text does, as far as that is known.
    starts_line: bool,
    /// What the file starts with.
    head: String,
    /// How many lines end before these bytes, as far as that is known.
    known: BTreeMap<u64, usize>,
    goal: Option<Goal>,
    /// The part that is being read.
    waiting: Option<u64>,
    /// What of the whole file is there already, while that is being loaded.
    whole: Option<Vec<u8>>,
    waiting_for_whole: Option<u64>,
    not_utf8: bool,
}

pub struct Document {
    pub editor: CodeEditor,
    /// `None` when the whole file is in the editor.
    parts: Option<Parts>,
    /// What went wrong. Nothing more is read until [`Document::try_again`].
    pub error: Option<String>,
    /// Something to say about the last action, or about the file.
    pub note: String,
    requests: u64,
}

/// What is in view, in bytes of the file.
#[derive(Debug, Clone, PartialEq)]
pub struct Position {
    pub view: Range<u64>,
    pub size: u64,
}

impl Document {
    /// An editor that has all of its text.
    pub fn whole(editor: CodeEditor) -> Self {
        Self { editor, parts: None, error: None, note: String::new(), requests: 0 }
    }

    /// Opens a file of which the start was read: all of it up to [`WHOLE`], else [`HEAD`].
    pub fn open(start: Read, syntax: &str) -> Result<Self, String> {
        let Read { bytes, size } = start;
        let head = &bytes[..bytes.len().min(HEAD as usize)];
        if is_binary(head) {
            return Err("this is not a text file".into());
        }
        let mut document = Self::whole(look::editor("", syntax));
        if size <= WHOLE {
            match String::from_utf8(bytes) {
                Ok(text) => document.editor = look::editor(&text, syntax),
                Err(e) => {
                    document.editor = look::editor(&String::from_utf8_lossy(e.as_bytes()), syntax);
                    document.editor.set_read_only(true);
                    document.note = NOT_UTF8.into();
                }
            }
            return Ok(document);
        }
        let head = String::from_utf8_lossy(&head[..clean_end(head)]).into_owned();
        document.editor.set_read_only(true);
        document.editor.set_excerpt(true);
        document.parts = Some(Parts {
            loaded: Loaded::new(0, Vec::new()),
            size,
            starts_line: true,
            head,
            known: BTreeMap::from([(0, 0)]),
            goal: Some(Goal::Top(0)),
            waiting: None,
            whole: None,
            waiting_for_whole: None,
            not_utf8: false,
        });
        Ok(document)
    }

    /// Hands a message to the editor, except for what concerns more than it has.
    pub fn update(&mut self, message: &Message) -> Task<Message> {
        if let Some(parts) = &mut self.parts {
            let goal = match message {
                Message::CtrlHome if parts.loaded.start > 0 => Some(Goal::Top(0)),
                Message::CtrlEnd if parts.loaded.end() < parts.size => Some(Goal::End),
                Message::GotoLineOutside(number) => Some(Goal::Number(number - 1)),
                _ => None,
            };
            if goal.is_some() {
                self.go(goal);
                return Task::none();
            }
        }
        if matches!(message, Message::CtrlHome | Message::CtrlEnd | Message::OpenGotoLine) {
            self.note.clear();
        }
        self.editor.update(message)
    }

    fn go(&mut self, goal: Option<Goal>) {
        if let Some(parts) = &mut self.parts {
            parts.goal = goal;
            // Whatever is being read was for another place.
            parts.waiting = None;
            self.note.clear();
            self.error = None;
        }
    }

    /// Shows the text at a place from 0 to 1 in the file, if it is loaded. If not,
    /// [`Document::jump`] gets it.
    pub fn show_if_loaded(&mut self, at: f64) -> bool {
        let Some(offset) = self.offset_at(at) else { return false };
        let Some(parts) = &mut self.parts else { return false };
        let Loaded { start, bytes, .. } = &parts.loaded;
        // The view must be full.
        let last = if parts.loaded.end() == parts.size { parts.size } else { parts.loaded.end().saturating_sub(HEAD) };
        if bytes.is_empty() || !(*start..=last).contains(&offset) {
            return false;
        }
        let (line, column) = parts.loaded.place(line_near(&parts.loaded, offset));
        parts.goal = None;
        self.editor.show_at_top(line, column);
        true
    }

    /// Goes to a place from 0 to 1 in the file.
    pub fn jump(&mut self, at: f64) {
        if !self.show_if_loaded(at) {
            let goal = self.offset_at(at).map(|offset| if at >= 1.0 { Goal::End } else { Goal::Top(offset) });
            self.go(goal);
        }
    }

    fn offset_at(&self, at: f64) -> Option<u64> {
        let Position { view, size } = self.position()?;
        Some((at.clamp(0.0, 1.0) * (size - (view.end - view.start)) as f64) as u64)
    }

    /// What of the file is in view, or `None` if all of it is in the editor.
    pub fn position(&self) -> Option<Position> {
        let parts = self.parts.as_ref()?;
        let loaded = &parts.loaded;
        let Range { start, end } = self.editor.visible_range();
        let (start, mut end) = (loaded.offset(start), loaded.offset(end));
        // The last line break has no line after it to be seen.
        if matches!(&loaded.bytes[loaded.index(end)..], b"\n" | b"\r\n") {
            end = loaded.end();
        }
        Some(Position { view: start..end.max(start), size: parts.size.max(1) })
    }

    /// Which bytes the editor has, if not all of them.
    pub fn loaded(&self) -> Option<Range<u64>> {
        self.parts.as_ref().map(|parts| parts.loaded.start..parts.loaded.end())
    }

    /// Whether something else than what is in view was asked for, and is not there yet.
    pub fn is_going(&self) -> bool {
        self.parts.as_ref().is_some_and(|parts| parts.goal.is_some())
    }

    /// The number of the line that is being looked for.
    pub fn looking_for(&self) -> Option<usize> {
        match self.parts.as_ref()?.goal {
            Some(Goal::Number(line)) => Some(line + 1),
            _ => None,
        }
    }

    /// Whether all of the text in the editor is selected, though it is not all of the file.
    pub fn selects_all_loaded(&self) -> bool {
        self.parts.as_ref().is_some_and(|parts| {
            let Loaded { start, bytes, .. } = &parts.loaded;
            let all = self.editor.selection_range().is_some_and(|(from, to)| {
                let rest = &bytes[parts.loaded.index(parts.loaded.offset(to))..];
                from == START && matches!(rest, b"" | b"\n" | b"\r\n")
            });
            all && (*start > 0 || parts.loaded.end() < parts.size)
        })
    }

    /// The cursor's column, counted from 0, if the start of its line is loaded.
    pub fn column(&self) -> Option<usize> {
        let (line, column) = self.editor.cursor_position();
        (line > 0 || self.parts.as_ref().is_none_or(|parts| parts.starts_line)).then_some(column)
    }

    /// How much of the whole file is there, from 0 to 1, while it is being loaded.
    pub fn loading(&self) -> Option<f64> {
        let parts = self.parts.as_ref()?;
        Some(parts.whole.as_ref()?.len() as f64 / parts.size.max(1) as f64)
    }

    /// Why the file can't be loaded to edit it. `None` if it can, or is already.
    pub fn why_not_editable(&self) -> Option<&'static str> {
        let parts = self.parts.as_ref()?;
        if parts.size > EDITABLE {
            Some("Files over 25 MB can only be read")
        } else if parts.not_utf8 {
            Some(NOT_UTF8)
        } else {
            None
        }
    }

    /// Whether only a part of the file is in the editor.
    pub fn is_in_parts(&self) -> bool {
        self.parts.is_some()
    }

    /// Starts loading the whole file to edit it.
    pub fn load_whole(&mut self) {
        if self.why_not_editable().is_none()
            && let Some(parts) = &mut self.parts
        {
            parts.whole = Some(Vec::with_capacity(parts.size as usize));
            parts.waiting_for_whole = None;
            self.error = None;
        }
    }

    /// Stops what takes long: loading the whole file, or looking for a line.
    pub fn stop(&mut self) {
        if let Some(parts) = &mut self.parts {
            (parts.whole, parts.waiting_for_whole) = (None, None);
            (parts.goal, parts.waiting) = (None, None);
            // Without any text there is nothing to go back to.
            if parts.loaded.bytes.is_empty() {
                parts.goal = Some(Goal::Top(0));
            }
        }
    }

    /// Reads on after an error.
    pub fn try_again(&mut self) {
        self.error = None;
    }

    /// Returns what to read now, if anything. Call it after every change, also of the view.
    pub fn next_read(&mut self) -> Option<Request> {
        if self.error.is_some() {
            return None;
        }
        // Loading the whole file goes on beside the parts, so that one can read meanwhile.
        if let Some(parts) = &mut self.parts
            && parts.waiting_for_whole.is_none()
            && let Some(whole) = &parts.whole
        {
            self.requests += 1;
            parts.waiting_for_whole = Some(self.requests);
            return Some(Request { id: self.requests, offset: whole.len() as u64, length: PART, why: Why::Whole });
        }
        let (offset, length, why) = self.next_part()?;
        self.requests += 1;
        self.parts.as_mut()?.waiting = Some(self.requests);
        Some(Request { id: self.requests, offset, length, why })
    }

    fn next_part(&mut self) -> Option<(u64, u64, Why)> {
        let view = self.position()?.view;
        let held_by_selection = self.is_held_by_selection();
        let parts = self.parts.as_mut()?;
        if parts.waiting.is_some() {
            return None;
        }
        let around = |offset: u64| {
            let start = offset.saturating_sub(PART / 4).min(parts.size.saturating_sub(PART));
            // From a place that is known the line numbers are too.
            let start = parts.known.range(start.saturating_sub(PART / 4)..=start).next_back().map_or(start, |(known, _)| *known);
            start.saturating_sub(1)
        };
        match parts.goal {
            Some(goal @ (Goal::Top(offset) | Goal::Line(offset))) => Some((around(offset), PART + 1, Why::Jump(goal))),
            Some(Goal::End) => Some((parts.size.saturating_sub(PART + 1), PART + 1, Why::Jump(Goal::End))),
            Some(Goal::Number(line)) => {
                // A place with that number of lines before it may be in the middle of the line.
                let (offset, _) = parts.known.iter().rev().find(|(offset, lines)| **lines < line || **offset == 0)?;
                Some((*offset, PART, Why::Count(line)))
            }
            None => {
                let Loaded { start, .. } = parts.loaded;
                let end = parts.loaded.end();
                let (is_after, is_before) =
                    (end < parts.size && end - view.end < AHEAD, start > 0 && view.start - start < AHEAD);
                if (is_after || is_before) && held_by_selection {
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
        self.parts.as_ref().is_some_and(|parts| parts.loaded.bytes.len() as u64 >= EDITABLE) && self.editor.selection_range().is_some()
    }

    /// Takes what a read gave.
    pub fn received(&mut self, request: &Request, read: Result<Read, String>) {
        let Some(parts) = &mut self.parts else { return };
        let waiting = if request.why == Why::Whole { &mut parts.waiting_for_whole } else { &mut parts.waiting };
        if *waiting != Some(request.id) {
            return;
        }
        *waiting = None;
        let Read { bytes, size } = match read {
            Ok(read) => read,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        let shortest = parts.loaded.end().max(parts.whole.as_ref().map_or(0, |whole| whole.len() as u64));
        if size < shortest {
            // What is shown is not in the file any more.
            self.error = Some("The file got shorter while it was open".into());
            *parts = Parts {
                loaded: Loaded::new(0, Vec::new()),
                size,
                starts_line: true,
                known: BTreeMap::from([(0, 0)]),
                goal: Some(Goal::Top(0)),
                whole: None,
                waiting: None,
                waiting_for_whole: None,
                head: std::mem::take(&mut parts.head),
                not_utf8: false,
            };
            return;
        }
        parts.size = size;
        if bytes.is_empty() && request.offset < size {
            self.error = Some("Reading gave nothing, though the file goes on".into());
            return;
        }
        match request.why {
            Why::After => self.add_after(bytes),
            Why::Before => self.add_before(bytes),
            Why::Jump(goal) => self.show(request.offset, bytes, goal),
            Why::Count(line) => self.count(request.offset, &bytes, line),
            Why::Whole => self.add_to_whole(&bytes),
        }
    }

    /// How much can be dropped at each end: none of the view, of what is near it, or of the
    /// selection.
    fn droppable(&self, added: u64) -> Option<(u64, u64)> {
        let Position { mut view, .. } = self.position()?;
        let loaded = &self.parts.as_ref()?.loaded;
        view = view.start.saturating_sub(KEPT)..view.end + KEPT;
        if let Some((start, end)) = self.editor.selection_range() {
            view = view.start.min(loaded.offset(start))..view.end.max(loaded.offset(end));
        }
        let excess = (loaded.bytes.len() as u64 + added).saturating_sub(HELD);
        let at_most = |free: u64| Some(free.min(excess)).filter(|it| *it >= LEAST_DROPPED).unwrap_or(0);
        Some((at_most(view.start.saturating_sub(loaded.start)), at_most(loaded.end().saturating_sub(view.end))))
    }

    fn add_after(&mut self, mut bytes: Vec<u8>) {
        let Some((free, _)) = self.droppable(bytes.len() as u64) else { return };
        let Some(parts) = &mut self.parts else { return };
        if parts.loaded.end() + (bytes.len() as u64) < parts.size {
            bytes.truncate(clean_end(&bytes));
        }
        let mut start = START;
        if free > 0 {
            let (line, column) = parts.loaded.place(parts.loaded.start + free);
            start = self.editor.cut_before(line, column);
        }
        let dropped = parts.loaded.index(parts.loaded.offset(start));
        self.editor.replace_around(start..END, "", &parts.decode(&bytes));
        parts.remember();
        if dropped > 0 {
            parts.starts_line = parts.loaded.bytes[..dropped].ends_with(b"\n");
        }
        parts.loaded.bytes.drain(..dropped);
        parts.loaded.start += dropped as u64;
        parts.loaded.bytes.extend(bytes);
        self.loaded_changed();
    }

    fn add_before(&mut self, mut bytes: Vec<u8>) {
        let Some((_, free)) = self.droppable(bytes.len() as u64) else { return };
        let Some(parts) = &mut self.parts else { return };
        if bytes.len() as u64 != parts.loaded.start.min(PART) {
            // It has to end where the loaded text starts.
            self.error = Some("A read ended before the text that comes after it".into());
            return;
        }
        parts.starts_line = true;
        if bytes.len() as u64 != parts.loaded.start {
            let cut = good_start(&bytes);
            parts.starts_line = bytes.drain(..cut).next_back() == Some(b'\n');
        }
        let mut end = END;
        if free > 0 {
            let (line, column) = parts.loaded.place(parts.loaded.end() - free);
            end = self.editor.cut_before(line, column);
        }
        let kept = parts.loaded.index(parts.loaded.offset(end));
        let start = parts.loaded.start - bytes.len() as u64;
        self.editor.set_text_before(if start == 0 { "" } else { &parts.head });
        self.editor.replace_around(START..end, &parts.decode(&bytes), "");
        parts.remember();
        parts.loaded.start = start;
        parts.loaded.bytes.truncate(kept);
        parts.loaded.bytes.splice(..0, bytes);
        self.loaded_changed();
    }

    fn show(&mut self, mut offset: u64, mut bytes: Vec<u8>, goal: Goal) {
        let Some(parts) = &mut self.parts else { return };
        if offset + (bytes.len() as u64) < parts.size {
            bytes.truncate(clean_end(&bytes));
        }
        parts.starts_line = offset == 0;
        if offset > 0 {
            // It was read from one byte earlier, which tells whether a line starts here.
            let lines = parts.known.get(&(offset + 1)).copied();
            let cut = if bytes.starts_with(b"\n") { 1 } else { good_start(&bytes) };
            parts.starts_line = bytes[..cut].ends_with(b"\n");
            if let (Some(lines), Some(rest)) = (lines, bytes.get(1..cut)) {
                parts.known.insert(offset + cut as u64, lines + count_breaks(rest));
            }
            bytes.drain(..cut);
            offset += cut as u64;
        }
        parts.loaded = Loaded::new(offset, bytes);
        let loaded = &parts.loaded;
        let target = match goal {
            Goal::Top(0) => 0,
            Goal::Top(to) => line_near(loaded, to.max(offset)),
            Goal::Line(to) => to,
            Goal::End | Goal::Number(_) => loaded.end(),
        };
        let at = loaded.index(target);
        let (before, after) = (parts.loaded.bytes[..at].to_vec(), parts.loaded.bytes[at..].to_vec());
        self.editor.set_text_before(if offset == 0 { "" } else { &parts.head });
        self.editor.replace_around(START..START, &parts.decode(&before), &parts.decode(&after));
        let (line, column) = parts.loaded.place(target);
        parts.goal = None;
        self.loaded_changed();
        match goal {
            Goal::Line(_) => self.editor.show_at_top(line.saturating_sub(LINES_ABOVE), 0),
            _ => self.editor.show_at_top(line, column),
        }
    }

    /// Looks for a line in the text after a place where the number of lines is known.
    fn count(&mut self, offset: u64, bytes: &[u8], line: usize) {
        let Some(parts) = &mut self.parts else { return };
        let Some(before) = parts.known.get(&offset).copied() else { return };
        let mut breaks = bytes.iter().enumerate().filter(|(_, b)| **b == b'\n').map(|(i, _)| i + 1);
        let found = if line == before { Some(0) } else { breaks.nth(line - before - 1) };
        let is_last = offset + bytes.len() as u64 >= parts.size;
        match found {
            // After the last line break there may be no line.
            Some(at) if offset + (at as u64) < parts.size => {
                let at = offset + at as u64;
                parts.known.insert(at, line);
                parts.goal = Some(Goal::Line(at));
            }
            _ if !is_last => {
                let end = clean_end(bytes);
                parts.known.insert(offset + end as u64, before + count_breaks(&bytes[..end]));
            }
            _ => {
                let lines = before + count_breaks(bytes) + usize::from(!bytes.ends_with(b"\n") && !bytes.is_empty());
                self.note = format!("The file has {lines} lines");
                parts.goal = Some(Goal::End);
            }
        }
    }

    fn add_to_whole(&mut self, bytes: &[u8]) {
        let Some(parts) = &mut self.parts else { return };
        let Some(whole) = &mut parts.whole else { return };
        whole.extend_from_slice(bytes);
        if (whole.len() as u64) < parts.size {
            return;
        }
        let whole = std::mem::take(whole);
        parts.whole = None;
        if whole.len() as u64 > EDITABLE {
            self.note = "The file grew, and is too large to edit now".into();
            return;
        }
        if std::str::from_utf8(&whole).is_err() {
            parts.not_utf8 = true;
            return;
        }
        // It goes on where it was: the same text at the top, and the cursor where it was.
        let top = parts.loaded.offset(self.editor.visible_range().start);
        let cursor = parts.loaded.offset(self.editor.cursor_position());
        let loaded = Loaded::new(0, whole);
        let at = loaded.index(cursor);
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        self.parts = None;
        self.note.clear();
        self.editor.set_excerpt(false);
        self.editor.set_read_only(false);
        self.editor.set_text_before("");
        self.editor.set_first_line_number(Some(1));
        self.editor.replace_around(START..START, &text(&loaded.bytes[..at]), &text(&loaded.bytes[at..]));
        let (line, column) = loaded.place(top);
        self.editor.show_at_top(line, column);
    }

    fn loaded_changed(&mut self) {
        let Some(parts) = &mut self.parts else { return };
        parts.loaded.find_lines();
        parts.remember();
        self.editor.set_first_line_number(parts.lines_before().map(|lines| lines + 1));
    }
}

impl Parts {
    /// What the editor shows of some bytes.
    fn decode(&mut self, bytes: &[u8]) -> String {
        let text = String::from_utf8_lossy(bytes);
        self.not_utf8 |= matches!(text, std::borrow::Cow::Owned(_));
        text.into_owned()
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

const NOT_UTF8: &str = "Not all of the file is UTF-8 text (shown as \u{FFFD}), so it can't be edited";

#[cfg(test)]
mod tests;

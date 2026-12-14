//! What an edit changed, and the steps to undo.
//!
//! The editor has its own undo history, but loses it whenever a part of the file is dropped or
//! added. This one stays, and also knows what was changed in text that is not loaded any more.

use std::collections::VecDeque;

/// Places with less than this between them are changed in one go.
const NEAR: usize = 4 << 10;
/// How much text the steps may keep, in bytes. The oldest are forgotten beyond that.
const MOST: usize = 64 << 20;
const BLOCK: usize = 4 << 10;

/// Bytes that take the place of others. Always whole characters, so that a part of the file that
/// ends at one ends between characters.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub offset: u64,
    pub removed: Vec<u8>,
    pub inserted: Vec<u8>,
}

impl Change {
    /// Where the removed bytes ended.
    pub fn end(&self) -> u64 {
        self.offset + self.removed.len() as u64
    }
}

/// Text as it was before an edit, in lines.
pub struct Lines<'a> {
    pub bytes: &'a [u8],
    /// Where lines start: at 0, and after each line break.
    pub starts: &'a [usize],
    /// How many of them the editor had. It has no line for what comes after a last line break,
    /// unless someone added that line.
    pub count: usize,
}

impl Lines<'_> {
    fn start(&self, line: usize) -> usize {
        self.starts.get(line).copied().unwrap_or(self.bytes.len())
    }

    fn with_end(&self, line: usize) -> &[u8] {
        &self.bytes[self.start(line)..self.start(line + 1)]
    }

    fn end(&self, line: usize) -> &[u8] {
        let line = self.with_end(line);
        let length = if line.ends_with(b"\r\n") { 2 } else { usize::from(line.ends_with(b"\n")) };
        &line[line.len() - length..]
    }

    /// Whether the last line has a line break at its end too.
    fn is_closed(&self) -> bool {
        self.count < self.starts.len()
    }

    fn is_same(&self, line: usize, text: &str) -> bool {
        let old = self.with_end(line);
        // Pasted text can have a Windows line break, which to the editor is a character of the
        // line and a line break.
        old.strip_suffix(b"\n").map_or(old == text.as_bytes(), |old| {
            old == text.as_bytes() || old.strip_suffix(b"\r") == Some(text.as_bytes())
        })
    }

    /// Finds what is different in the text the editor has now. Lines that are the same keep
    /// their line breaks, whatever kind they are.
    ///
    /// `caret` is where the cursor was. Of several places where the change could have been, as
    /// when a space was added to others, it is that one.
    pub fn changes(&self, now: &[&str], caret: usize) -> Vec<Change> {
        let (old, new) = (self.count, now.len());
        // Without a line break at the end the last line only equals a last line.
        let is_same = |i: usize, j: usize| (self.is_closed() || (i + 1 == old) == (j + 1 == new)) && self.is_same(i, now[j]);
        let first = (0..old.min(new)).take_while(|i| is_same(*i, *i)).count();
        let after = (0..old.min(new) - first).take_while(|i| is_same(old - 1 - i, new - 1 - i)).count();
        let (old_end, new_end) = (old - after, new - after);

        let mut changes: Vec<Change> = Vec::new();
        let mut add = |lines: std::ops::Range<usize>, inserted: &[u8]| {
            let start = self.start(lines.start);
            let Some(change) = trimmed(start, &self.bytes[start..self.start(lines.end)], inserted, caret) else { return };
            if let Some(last) = changes.last_mut()
                && change.offset as usize - (last.end() as usize) < NEAR
            {
                let between = &self.bytes[last.end() as usize..change.offset as usize];
                last.removed.extend_from_slice(between);
                last.inserted.extend_from_slice(between);
                last.removed.extend(change.removed);
                last.inserted.extend(change.inserted);
            } else {
                changes.push(change);
            }
        };
        let mut line = Vec::new();
        if old == new {
            for i in (first..old_end).filter(|i| !self.is_same(*i, now[*i])) {
                line.clear();
                add_line(&mut line, now[i], self.end(i));
                add(i..i + 1, &line);
            }
        } else {
            for (i, text) in now.iter().enumerate().take(new_end).skip(first) {
                let is_last = i + 1 == new_end;
                if is_last && after == 0 && !self.is_closed() {
                    line.extend_from_slice(text.as_bytes());
                    continue;
                }
                // The line break of the line it was, or else that of one nearby.
                let was = if is_last && old_end > first { old_end - 1 } else { i };
                let near = [Some(was).filter(|it| *it < old_end), first.checked_sub(1), Some(old_end), Some(0)];
                let end = near.into_iter().flatten().map(|it| self.end(it)).find(|end| !end.is_empty());
                add_line(&mut line, text, end.unwrap_or(b"\n"));
            }
            add(first..old_end, &line);
        }
        changes
    }
}

fn add_line(to: &mut Vec<u8>, text: &str, end: &[u8]) {
    to.extend_from_slice(text.as_bytes());
    to.extend_from_slice(if text.ends_with('\r') { b"\n" } else { end });
}

/// The change from one text to another without what is the same at both ends.
fn trimmed(offset: usize, old: &[u8], new: &[u8], caret: usize) -> Option<Change> {
    if old == new {
        return None;
    }
    // Neither characters nor Windows line breaks are cut in two.
    let is_within = |text: &[u8], at: usize| match text.get(at) {
        Some(b'\n') => text[..at].ends_with(b"\r"),
        Some(byte) => byte & 0xC0 == 0x80,
        None => false,
    };
    let mut start = same_start(old, new);
    if (offset..offset + start).contains(&caret) {
        start = caret - offset;
    }
    while start > 0 && (is_within(old, start) || is_within(new, start)) {
        start -= 1;
    }
    let mut after = same_end(&old[start..], &new[start..]);
    while after > 0 && (is_within(old, old.len() - after) || is_within(new, new.len() - after)) {
        after -= 1;
    }
    Some(Change {
        offset: (offset + start) as u64,
        removed: old[start..old.len() - after].to_vec(),
        inserted: new[start..new.len() - after].to_vec(),
    })
}

/// How many bytes are the same at the start of both. Lines can be megabytes long.
fn same_start(a: &[u8], b: &[u8]) -> usize {
    let (blocks_a, blocks_b) = (a.as_chunks::<BLOCK>().0, b.as_chunks::<BLOCK>().0);
    let same = blocks_a.iter().zip(blocks_b).take_while(|(a, b)| a == b).count() * BLOCK;
    same + a[same..].iter().zip(&b[same..]).take_while(|(a, b)| a == b).count()
}

fn same_end(a: &[u8], b: &[u8]) -> usize {
    let (blocks_a, blocks_b) = (a.as_rchunks::<BLOCK>().1, b.as_rchunks::<BLOCK>().1);
    let same = blocks_a.iter().rev().zip(blocks_b.iter().rev()).take_while(|(a, b)| a == b).count() * BLOCK;
    let (a, b) = (&a[..a.len() - same], &b[..b.len() - same]);
    same + a.iter().rev().zip(b.iter().rev()).take_while(|(a, b)| a == b).count()
}

/// The way back from some changes: what they inserted is removed, where it is then.
fn inverse(changes: &[Change]) -> Vec<Change> {
    let mut moved = 0;
    let back = changes.iter().map(|Change { offset, removed, inserted }| {
        let offset = offset.saturating_add_signed(moved);
        moved += inserted.len() as i64 - removed.len() as i64;
        Change { offset, removed: inserted.clone(), inserted: removed.clone() }
    });
    back.collect()
}

/// What one undo takes back. Every state of the text has a number.
#[derive(Debug)]
struct Step {
    changes: Vec<Change>,
    before: u64,
    after: u64,
}

impl Step {
    fn size(&self) -> usize {
        self.changes.iter().map(|it| it.removed.len() + it.inserted.len()).sum()
    }
}

/// What was done, and which of it is saved.
#[derive(Debug, Default)]
pub struct Steps {
    done: VecDeque<Step>,
    undone: Vec<Step>,
    /// How many states there were.
    states: u64,
    now: u64,
    saved: u64,
}

impl Steps {
    /// Adds an edit. It can go on from the last one, as another character that was typed.
    pub fn add(&mut self, changes: Vec<Change>, goes_on: bool) {
        self.undone.clear();
        self.states += 1;
        let before = std::mem::replace(&mut self.now, self.states);
        if goes_on
            && let [new] = &changes[..]
            && let Some(Step { changes: last, after, .. }) = self.done.back_mut()
            && let [last] = &mut last[..]
            && let Some(start) = new.offset.checked_sub(last.offset)
            && let end = start as usize + new.removed.len()
            && end <= last.inserted.len()
        {
            last.inserted.splice(start as usize..end, new.inserted.iter().copied());
            *after = self.now;
            return;
        }
        self.done.push_back(Step { changes, before, after: self.now });
        let mut size: usize = self.done.iter().map(Step::size).sum();
        while size > MOST && self.done.len() > 1 {
            size -= self.done.pop_front().map_or(0, |step| step.size());
        }
    }

    /// Goes one step back, and returns what that changes.
    pub fn undo(&mut self) -> Option<Vec<Change>> {
        let step = self.done.pop_back()?;
        let back = inverse(&step.changes);
        self.now = step.before;
        self.undone.push(step);
        Some(back)
    }

    pub fn redo(&mut self) -> Option<Vec<Change>> {
        let step = self.undone.pop()?;
        let changes = step.changes.clone();
        self.now = step.after;
        self.done.push_back(step);
        Some(changes)
    }

    #[cfg(test)]
    pub fn undo_count(&self) -> usize {
        self.done.len()
    }

    pub fn is_modified(&self) -> bool {
        self.now != self.saved
    }

    /// The number of the state the text is in now.
    pub fn state(&self) -> u64 {
        self.now
    }

    /// Notes which state is saved.
    pub fn saved(&mut self, state: u64) {
        self.saved = state;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn starts(bytes: &[u8]) -> Vec<usize> {
        [0].into_iter().chain(bytes.iter().enumerate().filter(|(_, b)| **b == b'\n').map(|(i, _)| i + 1)).collect()
    }

    /// What the bytes are after an edit that left the editor with other lines.
    fn edited(old: &str, now: &[&str]) -> String {
        let starts = starts(old.as_bytes());
        let count = old.lines().count().max(1);
        let lines = Lines { bytes: old.as_bytes(), starts: &starts, count };
        let mut new = old.as_bytes().to_vec();
        for Change { offset, removed, inserted } in lines.changes(now, usize::MAX).into_iter().rev() {
            let range = offset as usize..offset as usize + removed.len();
            assert_eq!(new[range.clone()], removed);
            assert!(std::str::from_utf8(&removed).is_ok() && std::str::from_utf8(&inserted).is_ok());
            new.splice(range, inserted);
        }
        String::from_utf8(new).expect("text")
    }

    #[test]
    fn line_breaks_stay_as_they_are() {
        for (old, now, expected) in [
            ("a\r\nb\nc\r\n", &["a", "b", "c"][..], "a\r\nb\nc\r\n"),
            ("a\r\nb\nc\r\n", &["a", "x", "c"], "a\r\nx\nc\r\n"),
            // A new line is like the one it was split from.
            ("a\r\nbb\nc\n", &["a", "b", "b", "c"], "a\r\nb\nb\nc\n"),
            ("aa\r\nb\nc\n", &["a", "a", "b", "c"], "a\r\na\r\nb\nc\n"),
            // Two lines made one keep the last line break.
            ("a\r\nb\nc\n", &["ab", "c"], "ab\nc\n"),
            ("a\nb\r\nc\n", &["ab", "c"], "ab\r\nc\n"),
            // Without a line break at the end.
            ("a\r\nb", &["a", "b", ""], "a\r\nb\r\n"),
            ("a\r\nb", &["a", "b", "c"], "a\r\nb\r\nc"),
            ("a\r\nb", &["a"], "a"),
            ("a", &["a", ""], "a\n"),
            ("", &["x"], "x"),
            ("", &["", ""], "\n"),
            // With one.
            ("a\n", &["a", ""], "a\n\n"),
            ("a\r\nb\r\n", &[""], "\r\n"),
            ("a\nb\n", &["x", "a", "b"], "x\na\nb\n"),
            // Pasted from Windows.
            ("a\nb\n", &["a", "x\r", "y\r", "b"], "a\nx\r\ny\r\nb\n"),
            ("a\r\nb\r\n", &["a", "x\r", "y\r", "b"], "a\r\nx\r\ny\r\nb\r\n"),
            ("a\nx\r\nb\n", &["a", "x\r", "c"], "a\nx\r\nc\n"),
            ("é\nb", &["è", "b"], "è\nb"),
            // These two end with the same byte.
            ("é\nb", &["©", "b"], "©\nb"),
            ("汉字\n字汉\n", &["汉汉", "字字"], "汉汉\n字字\n"),
        ] {
            assert_eq!(edited(old, now), expected, "{old:?} to {now:?}");
        }
    }

    #[test]
    fn places_far_apart_are_changes_of_their_own() {
        let old = "line\n".repeat(5_000);
        let starts = starts(old.as_bytes());
        let mut now = vec!["line"; 5_000];
        (now[10], now[11], now[4_000]) = ("line!", "lin", "xline");
        let lines = Lines { bytes: old.as_bytes(), starts: &starts, count: 5_000 };
        let change = |offset, removed: &[u8], inserted: &[u8]| Change { offset, removed: removed.into(), inserted: inserted.into() };
        assert_eq!(lines.changes(&now, 0), [change(54, b"\nline", b"!\nlin"), change(20_000, b"", b"x")]);
    }

    #[test]
    fn redo_comes_back_to_what_was_not_saved() {
        let typed = |offset, text: &str| vec![Change { offset, removed: vec![], inserted: text.into() }];
        let mut steps = Steps::default();
        steps.add(typed(0, "a"), false);
        steps.saved(steps.state());
        steps.add(typed(1, "b"), true);
        assert_eq!((steps.undo_count(), steps.is_modified()), (1, true));
        steps.undo();
        assert!(steps.is_modified());
        assert_eq!(steps.redo(), Some(typed(0, "ab")));
        assert!(steps.is_modified(), "only the first letter was saved");
    }

    #[test]
    fn undo_finds_places_that_have_moved() {
        let change = |offset, removed: &str, inserted: &str| Change { offset, removed: removed.into(), inserted: inserted.into() };
        let mut steps = Steps::default();
        steps.add(vec![change(1, "", "long"), change(10, "abc", "d"), change(20, "e", "")], false);
        assert_eq!(steps.undo(), Some(vec![change(1, "long", ""), change(14, "d", "abc"), change(22, "", "e")]));
    }

    #[test]
    fn what_reaches_beyond_the_last_edit_is_a_step_of_its_own() {
        let change = |offset, removed: &str, inserted: &str| vec![Change { offset, removed: removed.into(), inserted: inserted.into() }];
        let mut steps = Steps::default();
        steps.add(change(0, "", "ab"), false);
        steps.add(change(1, "b ", "c"), true);
        assert_eq!(steps.undo_count(), 2);
        assert_eq!(steps.undo(), Some(change(1, "c", "b ")));
        assert_eq!(steps.undo(), Some(change(0, "ab", "")));
    }

    #[test]
    fn a_change_is_where_the_cursor_was() {
        let old = b"a    b\n";
        let lines = Lines { bytes: old, starts: &[0, 7], count: 1 };
        for caret in 1..5 {
            let changes = lines.changes(&["a     b"], caret);
            assert_eq!(changes, [Change { offset: caret as u64, removed: vec![], inserted: b" ".into() }]);
        }
    }
}

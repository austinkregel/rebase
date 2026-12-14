use std::sync::{Mutex, MutexGuard, PoisonError};

use iced_code_editor::ArrowDirection;

use super::*;

/// A file in memory.
struct File(Vec<u8>);

impl File {
    fn version(&self) -> String {
        let start: usize = self.0.iter().take(100).map(|b| usize::from(*b)).sum();
        format!("{}-{start}", self.0.len())
    }

    fn read(&self, pieces: &[Piece]) -> Read {
        let at = |offset: u64| (offset as usize).min(self.0.len());
        let bytes = pieces.iter().flat_map(|piece| match piece {
            Piece::File(range) => &self.0[at(range.start)..at(range.end)],
            Piece::New(bytes) => bytes,
        });
        Read { bytes: bytes.copied().collect(), size: self.0.len() as u64, version: self.version() }
    }

    fn start(&self, length: u64) -> Read {
        self.read(&[Piece::File(0..length)])
    }

    fn open(&self, syntax: &str) -> Document {
        let start = if self.0.len() as u64 <= WHOLE { WHOLE } else { HEAD };
        let mut document = Document::open(self.start(start), syntax).expect("text");
        self.serve(&mut document);
        document
    }

    /// Answers everything the document asks for, and returns how much that was.
    fn serve(&self, document: &mut Document) -> u64 {
        let mut read = 0;
        for _ in 0..1_000 {
            let Some(request) = document.next_read() else { return read };
            let answer = self.read(&request.pieces);
            read += answer.bytes.len() as u64;
            document.received(&request, Ok(answer));
        }
        panic!("it reads without end");
    }

    /// The file's text as an editor shows it.
    fn text(&self, range: Range<u64>) -> String {
        String::from_utf8_lossy(&self.0[range.start as usize..range.end as usize]).replace("\r\n", "\n")
    }

    /// Changes the file as the agent would.
    fn patch(&mut self, patch: &Patch) -> Result<Saved, NotSaved> {
        if patch.version != self.version() {
            return Err(NotSaved::Stale);
        }
        let mut last = u64::MAX;
        for Edit { offset, remove, insert } in patch.edits.iter().rev() {
            assert!(offset + remove <= last, "in order, and none on top of another");
            last = *offset;
            self.0.splice(*offset as usize..(offset + remove) as usize, insert.iter().copied());
        }
        Ok(Saved { size: self.0.len() as u64, version: self.version() })
    }

    /// All of the text in a document, with its changes.
    fn all(&self, document: &Document) -> Vec<u8> {
        self.read(&document.pieces.part(0..u64::MAX)).bytes
    }

    /// A change of about this range: like all of them, of whole characters.
    fn change(&self, Range { start, end }: Range<u64>, inserted: &str) -> Change {
        let clean = |at: u64| (0..=at as usize).rev().find(|at| self.0.get(*at).is_none_or(|b| b & 0xC0 != 0x80));
        let (start, end) = (clean(start).unwrap_or(0), clean(end).unwrap_or(0));
        Change { offset: start as u64, removed: self.0[start..end].to_vec(), inserted: inserted.into() }
    }

    /// Checks that what the document has is the same everywhere.
    fn check_changed(&self, document: &Document) {
        let all = self.all(document);
        assert_eq!(all.len() as u64, document.position().size);
        let range = document.loaded();
        let loaded = &all[range.start as usize..range.end as usize];
        assert!(loaded == document.loaded.bytes, "the text of {range:?}");
        assert!(document.loaded.lines == Loaded::new(0, loaded.to_vec()).lines, "the lines of {range:?}");
        let mut shown = String::from_utf8_lossy(loaded).replace("\r\n", "\n");
        if document.editor.lines().count() == count_breaks(loaded) {
            shown.pop();
        }
        let differs = document.editor.lines().zip(shown.split('\n')).enumerate().find(|(_, (is, should))| is != should);
        assert_eq!(differs, None, "the editor's text of {range:?}");
        assert_eq!(document.editor.lines().count(), shown.split('\n').count(), "lines of {range:?}");
        let (mut before, mut lines) = (0, 0);
        for (at, known) in &document.known {
            lines += count_breaks(&all[before..*at as usize]);
            before = *at as usize;
            assert_eq!(*known, lines, "lines before {at}");
        }
        assert!(!document.starts_line || all[..range.start as usize].last().is_none_or(|b| *b == b'\n'));
        let first = document.editor.first_line_number();
        assert!(first.is_none_or(|first| first == count_breaks(&all[..range.start as usize]) + 1));
    }

    /// Checks that the editor has the file's text, and that nothing around the view is missing.
    fn check(&self, document: &Document) {
        let loaded = document.loaded();
        assert!(lines_of(document) == self.text(loaded.clone()).lines().collect::<Vec<_>>(), "the text of {loaded:?}");
        let Position { view, size } = document.position();
        assert_eq!(size, self.0.len() as u64);
        assert!(loaded.start == 0 || view.start - loaded.start >= AHEAD, "{view:?} in {loaded:?}");
        assert!(loaded.end == size || loaded.end - view.end >= AHEAD, "{view:?} in {loaded:?}");
        assert!(loaded.end - loaded.start <= HELD + LEAST_DROPPED, "{loaded:?} is too much");
        if let Some(first) = document.editor.first_line_number() {
            assert_eq!(first, count_breaks(&self.0[..loaded.start as usize]) + 1);
        }
    }
}

fn lines_of(document: &Document) -> Vec<String> {
    document.editor.content().lines().map(String::from).collect()
}

/// Scrolls as far as `bytes` bytes of text, like someone turning the wheel.
fn scroll(document: &mut Document, bytes: i64) {
    let at = document.position().view.start;
    let (line, column) = document.loaded.place(at.saturating_add_signed(bytes));
    document.editor.show_at_top(line, column);
}

fn lines(size: u64) -> File {
    let mut text = String::new();
    for i in 0.. {
        if text.len() as u64 >= size {
            break;
        }
        let word = ["order ", "é, ", "汉字 ", "😀 ", "\t{"][i % 5];
        text += &format!("{i}: {}{}", word.repeat(i * 7 % 40), if i % 11 == 0 { "\r\n" } else { "\n" });
    }
    File(text.into_bytes())
}

fn one_line(size: u64) -> File {
    let mut text = String::from("[");
    for i in 0.. {
        if text.len() as u64 >= size {
            break;
        }
        text += &format!("{{\"id\":{i},\"name\":\"汉 order\"}},");
    }
    File((text + "null]").into_bytes())
}

#[test]
fn a_file_without_a_version_can_only_be_read() {
    let _keyboard = keyboard();
    let read = Read { bytes: b"one\ntwo".to_vec(), size: 7, version: String::new() };
    let mut document = Document::open(read, "txt").expect("text");
    focus(&mut document.editor);
    let _ = document.update(&Message::Paste("new".into()));
    assert!(document.is_without_version() && !document.is_modified());
    assert_eq!(lines_of(&document), ["one", "two"]);
}

#[test]
fn a_small_file_is_whole_and_can_be_edited() {
    let mut document = File(b"one\ntwo\n".to_vec()).open("txt");
    assert!(!document.is_in_parts() && !document.editor.read_only());
    assert_eq!(document.editor.content(), "one\ntwo\n");
    assert_eq!(document.next_read(), None);
}

#[test]
fn a_large_file_is_read_bit_by_bit_while_scrolling() {
    for file in [lines(9 * MB), one_line(9 * MB)] {
        let mut document = file.open("json");
        assert!(document.is_in_parts() && document.editor.excerpt());
        file.check(&document);
        let first = document.loaded();
        assert!(first.start == 0 && first.end <= 2 * MB, "only what is needed: {first:?}");
        // Down to the end, and up again.
        for step in [150_000, -150_000] {
            for _ in 0..80 {
                scroll(&mut document, step);
                let at = document.position().view;
                file.serve(&mut document);
                assert_eq!(document.position().view, at, "what is in view does not move");
                file.check(&document);
                assert!(document.editor.first_line_number().is_some(), "read without a gap");
            }
            let Position { view, size } = document.position();
            assert!(if step > 0 { view.end == size } else { view.start == 0 }, "{view:?} of {size}");
        }
    }
}

#[test]
fn a_jump_reads_only_what_is_around_its_goal() {
    for file in [lines(30 * MB), one_line(30 * MB)] {
        let mut document = file.open("json");
        for at in [0.5, 0.9, 0.21, 0.22, 1.0, 0.0, 0.7] {
            document.jump(at);
            let read = file.serve(&mut document);
            assert!(read <= 3 * MB, "{read} bytes to jump to {at}");
            file.check(&document);
            let Position { view, size } = document.position();
            let wanted = (at * (size - (view.end - view.start)) as f64) as u64;
            assert!(view.start.abs_diff(wanted) < 5_000, "{view:?} for {at} of {size}");
            if at == 0.5 {
                assert_eq!(document.editor.first_line_number(), None, "what comes before was not read");
            }
        }
    }
}

#[test]
fn line_numbers_are_known_again_where_everything_before_was_read() {
    let file = lines(12 * MB);
    let mut document = file.open("txt");
    for _ in 0..40 {
        scroll(&mut document, 200_000);
        file.serve(&mut document);
    }
    let read_up_to = document.loaded().end;
    assert!(read_up_to > 7 * MB && read_up_to < 11 * MB, "{read_up_to}");
    document.jump(0.95);
    file.serve(&mut document);
    assert_eq!(document.editor.first_line_number(), None);
    for at in [0.1, 0.3, 0.5] {
        document.jump(at);
        file.serve(&mut document);
        assert!(document.editor.first_line_number().is_some(), "{at}");
        file.check(&document);
    }
}

#[test]
fn keys_go_to_the_start_and_the_end_of_the_file() {
    let file = lines(12 * MB);
    let mut document = file.open("txt");
    let _ = document.update(&Message::CtrlEnd);
    assert!(document.is_going());
    file.serve(&mut document);
    let Position { view, size } = document.position();
    assert_eq!(view.end, size);
    let all = lines_of(&document);
    let last = (all.len() - 1, all[all.len() - 1].chars().count());
    assert_eq!(document.editor.cursor_position(), last);
    let _ = document.update(&Message::CtrlHome);
    file.serve(&mut document);
    assert_eq!((document.position().view.start, document.editor.cursor_position()), (0, (0, 0)));
    file.check(&document);
}

#[test]
fn going_to_a_line_looks_for_it() {
    let file = lines(12 * MB);
    let text = file.text(0..file.0.len() as u64);
    let all = text.lines().count();
    let mut document = file.open("txt");
    for number in [all / 2, all / 4, 3, all, all - 1, 1] {
        // The editor goes to a line that it has, and sends this for another one.
        let first = document.editor.first_line_number().expect("all before it was read");
        if (first..first + lines_of(&document).len()).contains(&number) {
            let _ = document.update(&Message::GotoPosition(number - first, 0));
        } else {
            let _ = document.update(&Message::GotoLineOutside(number));
        }
        file.serve(&mut document);
        file.check(&document);
        let first = document.editor.first_line_number().expect("all before it was read");
        assert_eq!(document.editor.cursor_position(), (number - first, 0));
        assert_eq!(lines_of(&document)[number - first], text.lines().nth(number - 1).unwrap_or_default());
    }
    let _ = document.update(&Message::GotoLineOutside(all + 1));
    file.serve(&mut document);
    assert_eq!(document.note, format!("The file has {all} lines"));
    let Position { view, size } = document.position();
    assert_eq!(view.end, size);
}

#[test]
fn a_line_is_found_at_its_start_also_when_it_is_very_long() {
    let mut text = one_line(5 * MB).0;
    text.extend_from_slice(b"\nsecond\n");
    let second = text.len() - 7;
    text.extend_from_slice(&one_line(5 * MB).0);
    text.extend_from_slice(b"\nlast");
    let file = File(text);
    let mut document = file.open("json");
    for (number, at) in [(2, second), (1, 0), (3, second + 7), (4, file.0.len() - 4), (3, second + 7)] {
        let _ = document.update(&Message::GotoLineOutside(number));
        file.serve(&mut document);
        let cursor = document.loaded.offset(document.editor.cursor_position());
        assert_eq!(cursor, at as u64, "line {number}");
        file.check(&document);
    }
}

#[test]
fn the_column_is_only_given_where_its_line_starts_in_what_is_loaded() {
    let file = one_line(9 * MB);
    let mut document = file.open("json");
    assert_eq!(document.column(), Some(0));
    for _ in 0..30 {
        scroll(&mut document, 150_000);
        file.serve(&mut document);
        let (_, column) = document.editor.cursor_position();
        let is_all_there = document.loaded().start == 0;
        assert_eq!(document.column(), is_all_there.then_some(column));
    }
    assert_eq!(document.column(), None);
    for at in [0.5, 1.0] {
        document.jump(at);
        file.serve(&mut document);
        assert_eq!(document.column(), None, "{at}");
    }
    document.jump(0.0);
    file.serve(&mut document);
    assert_eq!(document.column(), Some(0));

    // Where lines are short, every part starts with a whole one.
    let file = lines(9 * MB);
    let mut document = file.open("txt");
    for at in [0.5, 0.45, 0.6, 1.0] {
        document.jump(at);
        file.serve(&mut document);
        assert!(document.column().is_some(), "{at}");
        let _ = document.update(&Message::GotoPosition(0, 3));
        assert_eq!(document.column(), Some(3), "{at}");
    }
}

#[test]
fn a_part_starts_with_a_line_or_where_a_value_does() {
    for (file, is_one_line) in [(lines(12 * MB), false), (one_line(12 * MB), true)] {
        let mut document = file.open("json");
        let check = |document: &Document| {
            file.check(document);
            let start = document.loaded().start as usize;
            let (before, after) = file.0.split_at(start);
            if is_one_line {
                assert!(start == 0 || before.ends_with(b"},") && after.starts_with(b"{\"id\""), "{start}");
            } else {
                assert!(start == 0 || before.ends_with(b"\n"), "{start}");
            }
        };
        // Places that were not read before, also from there on upwards.
        for at in [0.5, 0.9, 1.0, 0.7] {
            document.jump(at);
            file.serve(&mut document);
            check(&document);
            for _ in 0..12 {
                scroll(&mut document, -150_000);
                file.serve(&mut document);
                check(&document);
            }
        }
        // Places up to which the lines are counted.
        document.jump(0.0);
        for _ in 0..40 {
            file.serve(&mut document);
            scroll(&mut document, 200_000);
        }
        for at in [0.1, 0.95, 0.3, 0.2, 0.5, 0.1, 0.3] {
            document.jump(at);
            file.serve(&mut document);
            check(&document);
            assert_eq!(document.editor.first_line_number().is_some(), at < 0.9, "{at}");
        }
    }
}

#[test]
fn answers_for_a_place_left_behind_are_ignored() {
    let file = lines(12 * MB);
    let mut document = file.open("txt");
    document.jump(0.5);
    let old = document.next_read().expect("a jump reads");
    assert_eq!(document.next_read(), None, "one at a time");
    document.jump(0.9);
    let new = document.next_read().expect("so does the next");
    document.received(&old, Ok(file.read(&old.pieces)));
    assert!(document.is_going(), "not that place");
    document.received(&new, Ok(file.read(&new.pieces)));
    assert!(!document.is_going());
    file.serve(&mut document);
    let Position { view, size } = document.position();
    assert!((view.start as f64 / size as f64 - 0.9).abs() < 0.01);
    file.check(&document);
}

#[test]
fn a_failed_read_waits_until_it_is_tried_again() {
    let file = lines(12 * MB);
    let mut document = file.open("txt");
    document.jump(0.5);
    let request = document.next_read().expect("a jump reads");
    document.received(&request, Err("no connection".into()));
    assert_eq!(document.error.as_deref(), Some("no connection"));
    assert_eq!(document.next_read(), None);
    document.try_again();
    file.serve(&mut document);
    assert!(document.error.is_none() && !document.is_going());
    file.check(&document);
}

#[test]
fn a_file_that_grows_goes_on() {
    let mut file = lines(6 * MB);
    let mut document = file.open("txt");
    let _ = document.update(&Message::CtrlEnd);
    file.serve(&mut document);
    file.0.extend(lines(3 * MB).0);
    // Any read tells the new size.
    document.jump(0.2);
    file.serve(&mut document);
    let _ = document.update(&Message::CtrlEnd);
    file.serve(&mut document);
    file.check(&document);
    assert_eq!(document.position().view.end, file.0.len() as u64);
}

#[test]
fn a_file_that_is_written_to_all_the_time_is_still_shown() {
    let mut file = lines(6 * MB);
    let mut document = file.open("txt");
    document.jump(0.6);
    let mut reads = 0;
    while document.is_going() {
        file.0.extend_from_slice(b"one more line\n");
        let request = document.next_read().expect("it is still going there");
        document.received(&request, Ok(file.read(&request.pieces)));
        reads += 1;
        assert!(reads < 3, "it starts over and over");
    }
    assert!(document.error.is_none());
    file.serve(&mut document);
    file.check(&document);
}

#[test]
fn a_file_that_got_shorter_is_read_anew() {
    let mut file = lines(12 * MB);
    let mut document = file.open("txt");
    document.jump(0.9);
    file.serve(&mut document);
    file.0.truncate(3 * MB as usize);
    document.jump(0.2);
    file.serve(&mut document);
    file.check(&document);
    let Position { view, size } = document.position();
    assert!(view.start > 2 * MB && view.end <= size && size == 3 * MB, "{view:?}");
}

#[test]
fn lines_are_counted_anew_in_a_file_that_was_rewritten() {
    let mut file = lines(6 * MB);
    let mut document = file.open("txt");
    for _ in 0..20 {
        scroll(&mut document, 200_000);
        file.serve(&mut document);
    }
    // As long as before, with other lines.
    for byte in file.0.iter_mut().take(MB as usize).filter(|it| **it == b'\n') {
        *byte = b' ';
    }
    document.jump(0.95);
    file.serve(&mut document);
    for at in [0.5, 0.2, 0.0] {
        document.jump(at);
        file.serve(&mut document);
        file.check(&document);
        file.check_changed(&document);
    }
}

#[test]
fn the_whole_file_can_be_loaded() {
    for file in [lines(9 * MB), one_line(9 * MB)] {
        let mut document = file.open("txt");
        document.jump(0.6);
        file.serve(&mut document);
        let view = document.position().view;
        let cursor = document.cursor();

        document.load_whole();
        assert!(document.loading().is_some_and(|at| at < 0.5));
        file.serve(&mut document);
        assert!(!document.is_in_parts() && document.loading().is_none());
        assert!(lines_of(&document) == file.text(0..file.0.len() as u64).lines().collect::<Vec<_>>());
        assert_eq!((document.position().view, document.cursor()), (view, cursor), "it stays where it was");
        assert_eq!(document.editor.first_line_number(), Some(1));
        // It stays loaded.
        document.jump(0.0);
        assert!(!document.is_going());
        assert_eq!(file.serve(&mut document), 0);
        assert!(!document.is_in_parts());
        let _ = document.update(&Message::GotoLineOutside(1_000_000));
        let all = file.text(0..file.0.len() as u64).lines().count();
        assert_eq!(document.note, format!("The file has {all} lines"));
        assert_eq!(document.editor.cursor_position().0, all - 1);
    }
}

#[test]
fn loading_the_whole_file_can_be_stopped() {
    let file = lines(5 * MB);
    let mut document = file.open("txt");
    document.load_whole();
    for _ in 0..2 {
        let request = document.next_read().expect("the next part");
        document.received(&request, Ok(file.read(&request.pieces)));
    }
    assert!(document.loading().is_some_and(|at| at > 0.5 && at < 0.9), "{:?}", document.loading());
    document.stop();
    assert_eq!(document.loading(), None);
    file.serve(&mut document);
    assert!(document.is_in_parts());
    file.check(&document);
}

#[test]
fn what_is_no_clean_text_is_not_edited() {
    assert!(Document::open(File(b"\x7fELF\0\0".to_vec()).start(HEAD), "txt").is_err());
    let small = File(b"caf\xe9\n".to_vec()).open("txt");
    assert!(small.editor.read_only() && small.is_not_utf8());
    assert_eq!(small.editor.content(), "caf\u{FFFD}\n");

    let mut file = lines(4 * MB);
    for at in (0..file.0.len()).step_by(3_001) {
        file.0[at] = 0xE9;
    }
    let mut document = file.open("txt");
    assert!(document.editor.read_only() && document.is_not_utf8());
    for _ in 0..30 {
        scroll(&mut document, 130_000);
        file.serve(&mut document);
        file.check(&document);
    }

    let huge = lines(MOST + MB);
    let mut document = huge.open("txt");
    document.load_whole();
    assert!(!document.can_load_whole() && document.loading().is_none());
}

#[test]
fn a_selection_is_not_dropped() {
    let file = lines(9 * MB);
    let mut document = file.open("txt");
    let _ = document.update(&Message::GotoPosition(10, 2));
    let from = document.loaded.offset((10, 2));
    // Holding Shift while the text goes by.
    for _ in 0..60 {
        for _ in 0..80 {
            let _ = document.update(&Message::PageDown(true));
        }
        let (line, column) = document.editor.cursor_position();
        document.editor.show_at_top(line, column);
        file.serve(&mut document);
    }
    let (start, end) = document.editor.selection_range().expect("selected");
    let (start, end) = (document.loaded.offset(start), document.loaded.offset(end));
    assert_eq!(start, from);
    assert!(end > 5 * MB, "{end}");
    let selected = document.editor.selected_text().expect("selected");
    assert!(selected == file.text(start..end));
}

#[test]
fn selecting_everything_says_that_it_is_only_a_part() {
    let file = lines(9 * MB);
    let mut document = file.open("txt");
    let _ = document.update(&Message::SelectAll);
    assert!(document.selects_all_loaded());
    let _ = document.update(&Message::GotoPosition(1, 0));
    assert!(!document.selects_all_loaded());
    let mut small = File(b"one".to_vec()).open("txt");
    let _ = small.update(&Message::SelectAll);
    assert!(!small.selects_all_loaded());
}

#[test]
fn places_and_offsets_are_the_same_both_ways() {
    let text = "a汉\r\n\n😀é\nend".as_bytes();
    let mut broken = text.to_vec();
    broken.splice(4..4, [0xFF, 0xE6, 0xB1]);
    for bytes in [text.to_vec(), broken] {
        let shown = String::from_utf8_lossy(&bytes).into_owned();
        let loaded = Loaded::new(100, bytes);
        for (line, text) in shown.split('\n').enumerate() {
            for column in 0..=text.chars().count() {
                let offset = loaded.offset((line, column));
                assert_eq!(loaded.place(offset), (line, column), "{shown:?}");
            }
        }
        assert_eq!(loaded.offset((9, 0)), loaded.end());
    }
}

#[test]
fn parts_are_cut_between_characters() {
    let _keyboard = keyboard();
    let text = "汉é😀x".as_bytes();
    for at in 0..=text.len() {
        let (first, second) = text.split_at(at);
        assert!(std::str::from_utf8(&first[..clean_end(first)]).is_ok(), "{at}");
        assert!(std::str::from_utf8(&second[clean_start(second)..]).is_ok(), "{at}");
        assert!(first.len() - clean_end(first) <= 3 && clean_start(second) <= 3);
    }
    assert_eq!(clean_end(b"abc\r"), 3);
    assert_eq!(clean_end(b"abc\r\nde"), 5);
    assert_eq!(clean_start(b"abc\nde"), 4);
}

/// A small generator of repeatable random numbers (xorshift).
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }

    fn at(&mut self) -> f64 {
        [0.0, 1.0, self.below(1_000) as f64 / 1_000.0, self.below(1_000) as f64 / 1_000.0][self.below(4)]
    }

    /// Something that changes the text.
    fn edit(&mut self) -> Message {
        match self.below(11) {
            0..5 => Message::CharacterInput(['x', 'é', '汉', ' ', '('][self.below(5)]),
            5 => Message::Enter,
            6 => Message::Backspace,
            7 => Message::Delete,
            8 => Message::Paste("pasted\n汉 lines\n".repeat(1 + self.below(30))),
            9 => Message::DuplicateLineDown,
            _ => Message::MoveLineUp,
        }
    }
}

/// All editors share one keyboard focus, so tests that type take turns.
fn keyboard() -> MutexGuard<'static, ()> {
    static KEYBOARD: Mutex<()> = Mutex::new(());
    KEYBOARD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Makes it the editor that takes keys.
fn focus(editor: &mut CodeEditor) {
    editor.request_focus();
    let _ = editor.update(&Message::CanvasFocusGained);
}

/// Edits at random all over a file, with undo, redo and saving, and checks after each step that
/// nothing else changed than in an editor that has that text alone. Returns how often undo or
/// redo went to a place that was not loaded.
fn edit_at_random(mut file: File, seed: u64, steps: usize) -> usize {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let hash = |bytes: &[u8]| {
        let mut hasher = DefaultHasher::new();
        bytes.hash(&mut hasher);
        hasher.finish()
    };
    let mut random = Random(seed);
    let has_cut_lines = count_breaks(&file.0) == 0;
    let mut document = file.open("txt");
    focus(&mut document.editor);
    // Every text there was, as far as undo and redo go.
    let mut texts = vec![hash(&file.0)];
    let mut now = 0_usize;
    let (mut undone_elsewhere, mut saves) = (0, 0);
    for step in 0..steps {
        let says = |what: &str| format!("seed {seed}, step {step}: {what}");
        // A read that is answered after the text was changed.
        let mut answer = None;
        if random.below(4) == 0 {
            if random.below(2) == 0 {
                document.jump(random.at());
            } else {
                scroll(&mut document, random.below(2_000_000) as i64 - 1_000_000);
            }
            answer = document.next_read().map(|request| (file.read(&request.pieces), request));
        }
        match random.below(10) {
            0 => {
                document.jump(random.at());
                file.serve(&mut document);
            }
            1 => {
                scroll(&mut document, random.below(1_000_000) as i64 - 500_000);
                file.serve(&mut document);
            }
            2 => {
                for _ in 0..random.below(12) {
                    let is_undo = random.below(3) > 0;
                    let _ = document.update(if is_undo { &Message::Undo } else { &Message::Redo });
                    undone_elsewhere += usize::from(document.is_going());
                    let to = if is_undo { now.saturating_sub(1) } else { (now + 1).min(texts.len() - 1) };
                    assert!(hash(&file.all(&document)) == texts[to], "{}", says("undo or redo"));
                    now = to;
                    if random.below(2) == 0 {
                        file.serve(&mut document);
                    }
                    file.check_changed(&document);
                }
                file.serve(&mut document);
            }
            3 => 'saving: {
                let expected = file.all(&document);
                let Some(patch) = document.save(false) else { break 'saving };
                assert_eq!(document.next_read(), None, "not while it is being saved");
                let change = random.edit();
                let goes_on_typing = random.below(2) == 0;
                if goes_on_typing {
                    let _ = document.update(&change);
                }
                if random.below(4) == 0 {
                    document.saved(Err(NotSaved::Failed("no room".into())));
                    assert!(document.is_modified() && document.save_error.is_some());
                } else {
                    let saved = file.patch(&patch);
                    document.saved(saved);
                    assert!(file.0 == expected, "{}", says("saving"));
                    saves += 1;
                }
                if goes_on_typing && hash(&file.all(&document)) != texts[now] {
                    texts.truncate(now + 1);
                    texts.push(hash(&file.all(&document)));
                    now += 1;
                }
                assert_eq!(hash(&file.all(&document)), texts[now], "{}", says("typing while it is saved"));
            }
            _ => {
                let count = document.editor.lines().count();
                // Often at the ends of what is loaded.
                let line = [0, count - 1, random.below(count), random.below(count)][random.below(4)];
                let length = document.editor.lines().nth(line).unwrap_or_default().chars().count();
                let column = [0, length, random.below(length + 1)][random.below(3)];
                let mut messages = vec![Message::GotoPosition(line, column)];
                if random.below(3) == 0 {
                    // Rows stay where they are when a line gets more text before it, so up and
                    // down lead elsewhere than in an editor that has all of the line at once.
                    let directions = [ArrowDirection::Left, ArrowDirection::Right, ArrowDirection::Up, ArrowDirection::Down];
                    let direction = directions[random.below(if has_cut_lines { 2 } else { 4 })];
                    messages.extend(vec![Message::ArrowKey(direction, true); random.below(40)]);
                }
                messages.push(random.edit());

                let before = file.all(&document);
                let range = document.loaded();
                let text = file_text(&document.loaded.bytes);
                let mut alone = look::editor(&text, "txt");
                if alone.lines().count() < count {
                    // The line after the last line break was added by an edit.
                    alone = look::editor(text.trim_end_matches('\n'), "txt");
                    let breaks = count - alone.lines().count();
                    let _ = alone.update(&Message::CtrlEnd);
                    let _ = alone.update(&Message::Paste("\n".repeat(breaks)));
                }
                focus(&mut alone);
                for message in &messages {
                    let _ = alone.update(message);
                }
                // Only one of them can have the keyboard.
                focus(&mut document.editor);
                for message in &messages {
                    let _ = document.update(message);
                }
                let after = file.all(&document);
                let expected = [&before[..range.start as usize], alone.content().as_bytes(), &before[range.end as usize..]].concat();
                let (is, should) = (file_text(&after), file_text(&expected));
                let same = is.bytes().zip(should.bytes()).take_while(|(a, b)| a == b).count();
                let near = |text: &str| String::from_utf8_lossy(&text.as_bytes()[same.saturating_sub(30)..text.len().min(same + 30)]).into_owned();
                assert!(is == should, "{}: {:?}, not {:?}", says(&format!("{messages:?}")), near(&is), near(&should));
                if after != before {
                    // Typed right after the last character, it belongs to the same step.
                    let is_new = document.steps.undo_count() > now;
                    now += usize::from(is_new);
                    texts.truncate(now);
                    texts.push(hash(&after));
                }
                if random.below(2) == 0 {
                    file.serve(&mut document);
                }
            }
        }
        if let Some((read, request)) = answer {
            document.received(&request, Ok(read));
        }
        assert_eq!(document.error, None);
        file.check_changed(&document);
        assert_eq!(document.editor.read_only(), document.is_not_utf8());
    }
    assert!(saves > 0);
    undone_elsewhere
}

/// Text with one kind of line break.
fn file_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n")
}

#[test]
fn a_file_in_parts_is_edited_like_any_text() {
    let _keyboard = keyboard();
    let mut undone_elsewhere = 0;
    for seed in 1..=2 {
        undone_elsewhere += edit_at_random(lines(7 * MB), seed, 150);
        undone_elsewhere += edit_at_random(one_line(5 * MB), seed, 60);
        edit_at_random(File(b"one\r\ntwo\nthree".to_vec()), seed, 600);
    }
    assert!(undone_elsewhere > 3, "{undone_elsewhere}");
}

#[test]
fn one_undo_takes_back_what_was_typed_in_one_go() {
    let _keyboard = keyboard();
    let mut document = File(b"one\ntwo\n".to_vec()).open("txt");
    focus(&mut document.editor);
    let typed = |document: &mut Document, text: &str| {
        for c in text.chars() {
            let _ = document.update(&Message::CharacterInput(c));
            let _ = document.update(&Message::Tick);
        }
    };
    let _ = document.update(&Message::GotoPosition(1, 0));
    typed(&mut document, "é汉x ");
    let _ = document.update(&Message::Backspace);
    typed(&mut document, "yz");
    let _ = document.update(&Message::GotoPosition(0, 3));
    typed(&mut document, "!?");
    let mut texts = vec![document.editor.content()];
    assert_eq!(texts[0], "one!?\né汉xyztwo\n");
    for (cursor, text) in [((0, 3), "one\né汉xyztwo\n"), ((1, 3), "one\né汉xtwo\n"), ((1, 4), "one\né汉x two\n"), ((1, 0), "one\ntwo\n")] {
        assert!(document.is_modified());
        let _ = document.update(&Message::Undo);
        assert_eq!((document.editor.content().as_str(), document.editor.cursor_position()), (text, cursor));
        texts.push(text.into());
    }
    assert!(!document.is_modified());
    let _ = document.update(&Message::Undo);
    for text in texts.iter().rev().skip(1) {
        let _ = document.update(&Message::Redo);
        assert_eq!(&document.editor.content(), text);
    }
}

#[test]
fn a_place_within_a_character_is_its_start() {
    let file = File("汉é\n".repeat(MB as usize).into_bytes());
    let mut document = file.open("txt");
    for (at, start) in [(0, 0), (1, 0), (2, 0), (3, 3), (4, 3), (5, 5)] {
        let line = 600_000 * 6;
        document.go(Goal::Line(line + at));
        file.serve(&mut document);
        file.check(&document);
        assert_eq!(document.cursor(), line + start);
        assert!(!document.is_not_utf8());
    }
}

#[test]
fn where_to_go_moves_with_the_text() {
    let _keyboard = keyboard();
    let file = lines(7 * MB);
    let mut document = file.open("txt");
    focus(&mut document.editor);
    document.go(Goal::Line(4 * MB));
    let old = document.next_read().expect("it reads that");
    let _ = document.update(&Message::Paste("some\ntext\n".into()));
    document.received(&old, Ok(file.read(&old.pieces)));
    assert!(document.is_going(), "that was read for the text as it was");
    file.serve(&mut document);
    let goal = 4 * MB + document.position().size - file.0.len() as u64;
    let at = document.cursor();
    // Or at the start of the character there.
    assert!(goal > 4 * MB && (goal - 3..=goal).contains(&at), "{at}");
    file.check_changed(&document);
}

#[test]
fn what_was_read_before_a_change_elsewhere_is_read_again() {
    let file = lines(7 * MB);
    let mut document = file.open("txt");
    document.jump(0.5);
    file.serve(&mut document);
    scroll(&mut document, -(MB as i64));
    let old = document.next_read().expect("the part before");
    let start = document.loaded().start;
    document.apply(&[file.change(start - 1_000..start - 10, "new")]);
    document.received(&old, Ok(file.read(&old.pieces)));
    file.serve(&mut document);
    assert!(document.loaded().start < start - 1_000);
    file.check_changed(&document);
}

#[test]
fn a_change_across_the_edge_of_what_is_loaded_is_undone() {
    let _keyboard = keyboard();
    let file = lines(9 * MB);
    for (from, to) in [(-500, 700), (-500, 0), (0, 700)] {
        for is_end in [false, true] {
            let mut document = file.open("txt");
            focus(&mut document.editor);
            document.jump(0.5);
            file.serve(&mut document);
            let Range { start, end } = document.loaded();
            let edge = if is_end { end } else { start };
            let changes = vec![file.change(edge.saturating_add_signed(from)..edge.saturating_add_signed(to), "汉x")];
            let _ = document.change(Some(changes.clone()));
            document.steps.add(changes, false);
            assert_ne!(file.all(&document), file.0);
            file.serve(&mut document);
            file.check_changed(&document);
            let _ = document.update(&Message::Undo);
            file.check_changed(&document);
            file.serve(&mut document);
            file.check(&document);
            assert!(file.all(&document) == file.0);
        }
    }
}

#[test]
fn line_numbers_stay_right_when_lines_before_are_changed() {
    let _keyboard = keyboard();
    let file = lines(7 * MB);
    let mut document = file.open("txt");
    focus(&mut document.editor);
    let all = file.text(0..file.0.len() as u64).lines().count();
    let go = |document: &mut Document, number: usize| {
        let _ = document.update(&Message::GotoLineOutside(number));
        file.serve(document);
        assert!(document.editor.first_line_number().is_some());
        file.check_changed(document);
    };
    // Places where the number of lines is known, with one of them among the removed lines.
    for number in [all - 1, all / 2, all / 3] {
        go(&mut document, number);
    }
    for (key, count) in [(Message::Delete, 30), (Message::Paste("a\nb\nc\n".into()), 0)] {
        let (line, _) = document.editor.cursor_position();
        let _ = document.update(&Message::GotoPosition(line - 5, 0));
        for _ in 0..count {
            let _ = document.update(&Message::ArrowKey(ArrowDirection::Down, true));
        }
        let _ = document.update(&key);
        file.check_changed(&document);
        let cursor = document.cursor();
        go(&mut document, 1);
        go(&mut document, all - 100);
        go(&mut document, all / 2);
        document.go(Goal::Line(cursor));
        file.serve(&mut document);
        file.check_changed(&document);
        assert_eq!(document.cursor(), cursor);
        // A part that starts at the nearest place where the number is known.
        document.go(Goal::Line(cursor + PART / 4 + 5_000));
        file.serve(&mut document);
        assert!(document.editor.first_line_number().is_some());
        file.check_changed(&document);
        document.go(Goal::Line(cursor));
        file.serve(&mut document);
    }
    let _ = document.update(&Message::Undo);
    let _ = document.update(&Message::Undo);
    file.serve(&mut document);
    go(&mut document, all);
    assert_eq!(file.all(&document), file.0);
}

#[test]
fn a_file_is_not_saved_over_what_something_else_wrote() {
    let _keyboard = keyboard();
    let mut file = lines(6 * MB);
    let mut document = file.open("txt");
    focus(&mut document.editor);
    let _ = document.update(&Message::CharacterInput('x'));
    file.0.splice(0..3, *b"else");
    // Saving notices it.
    let patch = document.save(false).expect("changes");
    let result = file.patch(&patch);
    assert!(matches!(result, Err(NotSaved::Stale)));
    document.saved(result);
    assert!(document.is_stale() && document.is_modified() && document.editor.read_only());
    assert!(document.next_read().is_none() && document.save(false).is_none());
    let _ = document.update(&Message::Undo);
    assert!(document.editor.content().starts_with('x') && document.is_modified(), "the changes can still be copied");
    document.drop_changes();
    file.serve(&mut document);
    file.check(&document);
    assert!(!document.is_stale() && !document.is_modified() && !document.editor.read_only());

    // And so does reading more of it.
    focus(&mut document.editor);
    let _ = document.update(&Message::CharacterInput('y'));
    file.0.splice(0..4, *b"other");
    document.jump(0.5);
    file.serve(&mut document);
    assert!(document.is_stale() && document.editor.content().starts_with('y'));
}

#[test]
fn without_changes_a_file_that_something_else_wrote_is_read_again() {
    let mut file = lines(6 * MB);
    let mut document = file.open("txt");
    scroll(&mut document, 900_000);
    file.serve(&mut document);
    let top = document.position().view.start;
    file.0.splice(0..1, *b"z");
    scroll(&mut document, 900_000);
    file.serve(&mut document);
    scroll(&mut document, -1_600_000);
    file.serve(&mut document);
    assert!(document.note.contains("read again") && document.position().view.start < top);
    file.check(&document);
    document.jump(0.0);
    file.serve(&mut document);
    assert!(document.editor.content().starts_with('z'));
}

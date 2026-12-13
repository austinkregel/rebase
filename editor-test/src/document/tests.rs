use super::*;

/// A file in memory.
struct File(Vec<u8>);

impl File {
    fn read(&self, offset: u64, length: u64) -> Read {
        let at = |offset: u64| (offset as usize).min(self.0.len());
        Read { bytes: self.0[at(offset)..at(offset + length)].to_vec(), size: self.0.len() as u64 }
    }

    fn open(&self, syntax: &str) -> Document {
        let start = if self.0.len() as u64 <= WHOLE { WHOLE } else { HEAD };
        let mut document = Document::open(self.read(0, start), syntax).expect("text");
        self.serve(&mut document);
        document
    }

    /// Answers everything the document asks for, and returns how much that was.
    fn serve(&self, document: &mut Document) -> u64 {
        let mut read = 0;
        for _ in 0..1_000 {
            let Some(request) = document.next_read() else { return read };
            let answer = self.read(request.offset, request.length);
            read += answer.bytes.len() as u64;
            document.received(&request, Ok(answer));
        }
        panic!("it reads without end");
    }

    /// The file's text as an editor shows it.
    fn text(&self, range: Range<u64>) -> String {
        String::from_utf8_lossy(&self.0[range.start as usize..range.end as usize]).replace("\r\n", "\n")
    }

    /// Checks that the editor has the file's text, and that nothing around the view is missing.
    fn check(&self, document: &Document) {
        let loaded = document.loaded().expect("in parts");
        assert!(lines_of(document) == self.text(loaded.clone()).lines().collect::<Vec<_>>(), "the text of {loaded:?}");
        let Position { view, size } = position(document);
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

fn position(document: &Document) -> Position {
    document.position().expect("in parts")
}

fn loaded(document: &Document) -> &Loaded {
    &document.parts.as_ref().expect("in parts").loaded
}

/// Scrolls as far as `bytes` bytes of text, like someone turning the wheel.
fn scroll(document: &mut Document, bytes: i64) {
    let at = position(document).view.start;
    let (line, column) = loaded(document).place(at.saturating_add_signed(bytes));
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
        assert!(document.editor.read_only() && document.editor.excerpt());
        file.check(&document);
        let first = document.loaded().expect("in parts");
        assert!(first.start == 0 && first.end <= 2 * MB, "only what is needed: {first:?}");
        // Down to the end, and up again.
        for step in [150_000, -150_000] {
            for _ in 0..80 {
                scroll(&mut document, step);
                let at = position(&document).view;
                file.serve(&mut document);
                assert_eq!(position(&document).view, at, "what is in view does not move");
                file.check(&document);
                assert!(document.editor.first_line_number().is_some(), "read without a gap");
            }
            let Position { view, size } = position(&document);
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
            let Position { view, size } = position(&document);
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
    let read_up_to = document.loaded().expect("in parts").end;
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
    let Position { view, size } = position(&document);
    assert_eq!(view.end, size);
    let all = lines_of(&document);
    let last = (all.len() - 1, all[all.len() - 1].chars().count());
    assert_eq!(document.editor.cursor_position(), last);
    let _ = document.update(&Message::CtrlHome);
    file.serve(&mut document);
    assert_eq!((position(&document).view.start, document.editor.cursor_position()), (0, (0, 0)));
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
    let Position { view, size } = position(&document);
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
        let cursor = loaded(&document).offset(document.editor.cursor_position());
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
        let is_all_there = document.loaded().expect("in parts").start == 0;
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
            let start = document.loaded().expect("in parts").start as usize;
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
    document.received(&old, Ok(file.read(old.offset, old.length)));
    assert!(document.is_going(), "not that place");
    document.received(&new, Ok(file.read(new.offset, new.length)));
    assert!(!document.is_going());
    file.serve(&mut document);
    let Position { view, size } = position(&document);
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
    assert_eq!(position(&document).view.end, file.0.len() as u64);
}

#[test]
fn a_file_that_got_shorter_is_reported_and_read_anew() {
    let mut file = lines(12 * MB);
    let mut document = file.open("txt");
    document.jump(0.9);
    file.serve(&mut document);
    file.0.truncate(3 * MB as usize);
    document.jump(0.2);
    file.serve(&mut document);
    assert!(document.error.is_some());
    document.try_again();
    file.serve(&mut document);
    file.check(&document);
    assert_eq!(position(&document).view.start, 0);
}

#[test]
fn the_whole_file_can_be_loaded_to_edit_it() {
    for file in [lines(5 * MB), one_line(5 * MB)] {
        let mut document = file.open("txt");
        document.jump(0.6);
        file.serve(&mut document);
        let top = position(&document).view.start;
        let cursor = loaded(&document).offset(document.editor.cursor_position());

        assert_eq!(document.why_not_editable(), None);
        document.load_whole();
        assert_eq!(document.loading(), Some(0.0));
        file.serve(&mut document);
        assert!(!document.is_in_parts() && !document.editor.read_only() && !document.editor.excerpt());
        let text = file.text(0..file.0.len() as u64);
        assert!(lines_of(&document) == text.lines().collect::<Vec<_>>());
        let whole = Loaded::new(0, file.0.clone());
        assert_eq!(document.editor.cursor_position(), whole.place(cursor));
        let shown = whole.offset(document.editor.visible_range().start);
        assert!(top.abs_diff(shown) < 300, "{shown} instead of {top}");
        assert_eq!(document.editor.first_line_number(), Some(1));
        assert!(!document.editor.is_modified());
        document.editor.request_focus();
        let _ = document.update(&Message::Paste("x".into()));
        assert!(document.editor.is_modified());
    }
}

#[test]
fn loading_the_whole_file_can_be_stopped() {
    let file = lines(5 * MB);
    let mut document = file.open("txt");
    document.load_whole();
    let request = document.next_read().expect("the first piece");
    document.received(&request, Ok(file.read(request.offset, request.length)));
    assert!(document.loading().is_some_and(|at| at > 0.1 && at < 0.3));
    document.stop();
    assert_eq!(document.loading(), None);
    file.serve(&mut document);
    assert!(document.is_in_parts());
    file.check(&document);
}

#[test]
fn what_is_no_clean_text_is_not_edited() {
    assert!(Document::open(File(b"\x7fELF\0\0".to_vec()).read(0, HEAD), "txt").is_err());
    let small = File(b"caf\xe9\n".to_vec()).open("txt");
    assert!(small.editor.read_only());
    assert_eq!((small.editor.content().as_str(), small.note.as_str()), ("caf\u{FFFD}\n", NOT_UTF8));

    let mut file = lines(4 * MB);
    for at in (0..file.0.len()).step_by(3_001) {
        file.0[at] = 0xE9;
    }
    let mut document = file.open("txt");
    assert_eq!(document.why_not_editable(), Some(NOT_UTF8));
    for _ in 0..30 {
        scroll(&mut document, 130_000);
        file.serve(&mut document);
        file.check(&document);
    }

    let huge = lines(EDITABLE + MB);
    let mut document = huge.open("txt");
    document.load_whole();
    assert!(document.why_not_editable().is_some() && document.loading().is_none());
}

#[test]
fn a_selection_is_not_dropped() {
    let file = lines(9 * MB);
    let mut document = file.open("txt");
    let _ = document.update(&Message::GotoPosition(10, 2));
    let from = loaded(&document).offset((10, 2));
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
    let (start, end) = (loaded(&document).offset(start), loaded(&document).offset(end));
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

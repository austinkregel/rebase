//! A file as its bytes: 16 in a row, as numbers and as the letters that they would be. Only
//! what is in view is read, so the file can be of any size.

use std::ops::Range;

use crate::files::Towards;

/// How many are in a row.
pub const ROW: u64 = 16;
/// How high a row is.
pub const HEIGHT: f32 = 18.0;
/// The room above the first row.
pub const PAD: f32 = 8.0;
/// This much around what is in view is read with it.
const AROUND: u64 = 64 << 10;

#[derive(Debug, Default)]
pub struct Bytes {
    /// The first row in view, and how many fit.
    row: u64,
    rows: u64,
    start: u64,
    loaded: Vec<u8>,
}

impl Bytes {
    /// For a file that starts with these.
    pub fn new(start: Vec<u8>) -> Bytes {
        Bytes { loaded: start, ..Bytes::default() }
    }

    /// The bytes in view.
    fn view(&self, size: u64) -> Range<u64> {
        let start = (self.row * ROW).min(size);
        start..size.min(start + self.rows.max(1) * ROW)
    }

    pub fn next_read(&self, size: u64) -> Option<Range<u64>> {
        let view = self.view(size);
        let end = self.start + self.loaded.len() as u64;
        let is_there = view.is_empty() || (self.start <= view.start && view.end <= end);
        (!is_there).then(|| (view.start.saturating_sub(AROUND) / ROW * ROW)..size.min(view.end + AROUND))
    }

    pub fn received(&mut self, offset: u64, bytes: Vec<u8>) {
        (self.start, self.loaded) = (offset, bytes);
    }

    /// The rows in view: where each starts, and what is in it as far as that was read.
    pub fn rows(&self, size: u64) -> impl Iterator<Item = (u64, &[u8])> {
        let end = self.start + self.loaded.len() as u64;
        self.view(size).step_by(ROW as usize).map(move |at| {
            let is_there = (self.start..end).contains(&at);
            (at, if is_there { &self.loaded[(at - self.start) as usize..(end.min(at + ROW) - self.start) as usize] } else { &[][..] })
        })
    }

    /// The last row that can be the first in view.
    fn last(&self, size: u64) -> u64 {
        size.div_ceil(ROW).saturating_sub(self.rows)
    }

    /// Where the view is in the file, and how much of that it is, from 0 to 1. `None` if all of
    /// it is in view.
    pub fn place(&self, size: u64) -> Option<(f64, f64)> {
        let last = self.last(size);
        (last > 0).then(|| (self.row as f64 / last as f64, self.rows as f64 / size.div_ceil(ROW) as f64))
    }

    /// There is so much room for them now.
    pub fn fit(&mut self, height: f32, size: u64) {
        self.rows = ((height - 2.0 * PAD) / HEIGHT).max(1.0) as u64;
        self.row = self.row.min(self.last(size));
    }

    pub fn scroll(&mut self, rows: i64, size: u64) {
        self.row = self.row.saturating_add_signed(rows).min(self.last(size));
    }

    pub fn scroll_to(&mut self, at: f64, size: u64) {
        self.row = (at * self.last(size) as f64).round() as u64;
    }

    pub fn step(&mut self, towards: Towards, size: u64) {
        match towards {
            Towards::Up => self.scroll(-1, size),
            Towards::Down => self.scroll(1, size),
            Towards::First => self.row = 0,
            Towards::Last => self.row = self.last(size),
            Towards::In | Towards::Out => {}
        }
    }

    /// How many rows a page has, with one to find the place again.
    pub fn page(&self) -> i64 {
        self.rows.saturating_sub(1).max(1) as i64
    }
}

/// How a row reads, with room where the file has no more bytes.
pub fn numbers(bytes: &[u8]) -> String {
    let numbers = bytes.iter().enumerate().map(|(at, byte)| format!("{}{byte:02x}", if at == 8 { "  " } else if at == 0 { "" } else { " " }));
    numbers.collect()
}

pub fn letters(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| if (0x20..0x7f).contains(byte) { char::from(*byte) } else { '.' }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: u64 = 1 << 40;

    #[test]
    fn a_row() {
        assert_eq!(numbers(b"\0\x01Hello, w\xff"), "00 01 48 65 6c 6c 6f 2c  20 77 ff");
        assert_eq!(letters(b"\0\x01Hello, w\xff"), "..Hello, w.");
    }

    #[test]
    fn only_what_is_in_view_is_read() {
        let mut bytes = Bytes::new(vec![1; 64 << 10]);
        bytes.fit(2.0 * PAD + 10.5 * HEIGHT, SIZE);
        assert!(bytes.next_read(SIZE).is_none());
        assert_eq!(bytes.rows(SIZE).map(|(at, row)| (at, row.len())).collect::<Vec<_>>(), (0..10).map(|it| (it * 16, 16)).collect::<Vec<_>>());
        bytes.scroll_to(0.5, SIZE);
        assert_eq!(bytes.rows(SIZE).map(|(_, row)| row.len()).sum::<usize>(), 0, "not yet");
        let range = bytes.next_read(SIZE).expect("another part");
        assert!(range.start < SIZE / 2 && range.end > SIZE / 2 && range.end - range.start < 200_000, "{range:?}");
        bytes.received(range.start, vec![2; (range.end - range.start) as usize]);
        assert!(bytes.next_read(SIZE).is_none() && bytes.rows(SIZE).all(|(_, row)| row == [2; 16]));
        bytes.step(Towards::Down, SIZE);
        bytes.scroll(bytes.page(), SIZE);
        assert!(bytes.next_read(SIZE).is_none(), "the next page was read with it");
    }

    #[test]
    fn the_end_is_the_end() {
        let mut bytes = Bytes::new(vec![1; 100]);
        bytes.fit(2.0 * PAD + 3.0 * HEIGHT, 100);
        bytes.scroll(1000, 100);
        assert_eq!(bytes.rows(100).map(|(at, row)| (at, row.len())).collect::<Vec<_>>(), [(64, 16), (80, 16), (96, 4)]);
        assert_eq!(bytes.place(100), Some((1.0, 3.0 / 7.0)));
        bytes.fit(1000.0, 100);
        assert_eq!((bytes.place(100), bytes.rows(100).count()), (None, 7));
        // It can also get shorter, or have nothing in it.
        bytes.received(0, Vec::new());
        assert_eq!((bytes.next_read(0), bytes.rows(0).count()), (None, 0));
    }
}

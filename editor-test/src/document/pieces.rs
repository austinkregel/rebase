//! A file's text with the changes that are not saved yet: stretches of the file as it is, and
//! new text between them.

use std::ops::Range;

#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    /// These bytes of the file.
    File(Range<u64>),
    New(Vec<u8>),
}

impl Piece {
    fn len(&self) -> u64 {
        match self {
            Self::File(range) => range.end - range.start,
            Self::New(bytes) => bytes.len() as u64,
        }
    }

    fn part(&self, range: Range<u64>) -> Self {
        match self {
            Self::File(all) => Self::File(all.start + range.start..all.start + range.end),
            Self::New(bytes) => Self::New(bytes[range.start as usize..range.end as usize].to_vec()),
        }
    }
}

/// What to change in the file: at `offset`, remove `remove` bytes and insert others. Offsets
/// count in the file as it is, as in `file_patch` (docs/PROTOCOL-RANGED-IO.md).
#[derive(Debug, Clone, PartialEq)]
pub struct Edit {
    pub offset: u64,
    pub remove: u64,
    pub insert: Vec<u8>,
}

#[derive(Debug, Default)]
pub struct Pieces(Vec<Piece>);

impl Pieces {
    /// A file without changes.
    pub fn of_file(size: u64) -> Self {
        let mut pieces = Self::default();
        pieces.push(Piece::File(0..size));
        pieces
    }

    pub fn len(&self) -> u64 {
        self.0.iter().map(Piece::len).sum()
    }

    /// Adds a piece at the end, in one with the last if it goes on from that.
    fn push(&mut self, piece: Piece) {
        if piece.len() == 0 {
            return;
        }
        match (self.0.last_mut(), piece) {
            (Some(Piece::File(last)), Piece::File(next)) if last.end == next.start => last.end = next.end,
            (Some(Piece::New(last)), Piece::New(next)) => last.extend(next),
            (_, piece) => self.0.push(piece),
        }
    }

    /// The pieces of a stretch of the text.
    pub fn part(&self, range: Range<u64>) -> Vec<Piece> {
        let mut part = Self::default();
        let mut start = 0;
        for piece in &self.0 {
            let end = start + piece.len();
            let (from, to) = (range.start.max(start), range.end.min(end));
            if from < to {
                part.push(piece.part(from - start..to - start));
            }
            start = end;
        }
        part.0
    }

    pub fn replace(&mut self, range: Range<u64>, inserted: &[u8]) {
        let first = self.split(range.start);
        let last = self.split(range.end);
        self.0.splice(first..last, (!inserted.is_empty()).then(|| Piece::New(inserted.to_vec())));
        // Typing goes on in one piece. The later ones first, or the earlier ones move them.
        for index in [first + 1, first] {
            self.join(index);
        }
    }

    /// Makes a piece start at a place in the text, and returns which.
    fn split(&mut self, at: u64) -> usize {
        let mut start = 0;
        for (index, piece) in self.0.iter_mut().enumerate() {
            let within = at - start;
            if within == 0 {
                return index;
            }
            if within < piece.len() {
                let rest = match piece {
                    Piece::File(range) => {
                        let rest = range.start + within..range.end;
                        range.end = rest.start;
                        Piece::File(rest)
                    }
                    Piece::New(bytes) => Piece::New(bytes.split_off(within as usize)),
                };
                self.0.insert(index + 1, rest);
                return index + 1;
            }
            start += piece.len();
        }
        self.0.len()
    }

    /// Puts a piece in one with the one before it, if it goes on from that.
    fn join(&mut self, index: usize) {
        let Some(([.., before], [piece, ..])) = self.0.split_at_mut_checked(index) else { return };
        match (before, piece) {
            (Piece::File(before), Piece::File(next)) if before.end == next.start => before.end = next.end,
            (Piece::New(before), Piece::New(next)) => before.append(next),
            _ => return,
        }
        self.0.remove(index);
    }

    /// What makes a file of that size into this text.
    pub fn edits(&self, size: u64) -> Vec<Edit> {
        let mut edits = Vec::new();
        let (mut offset, mut insert) = (0, Vec::new());
        for piece in self.0.iter().chain([&Piece::File(size..size)]) {
            match piece {
                Piece::New(bytes) => insert.extend_from_slice(bytes),
                Piece::File(range) => {
                    if range.start > offset || !insert.is_empty() {
                        edits.push(Edit { offset, remove: range.start - offset, insert: std::mem::take(&mut insert) });
                    }
                    offset = range.end;
                }
            }
        }
        edits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_goes_on_is_one_piece() {
        let mut pieces = Pieces::of_file(10);
        let with = |text: &str| vec![Piece::File(0..5), Piece::New(text.into()), Piece::File(5..10)];
        pieces.replace(5..5, b"b");
        assert_eq!(pieces.0, with("b"));
        pieces.replace(6..6, b"c");
        assert_eq!(pieces.0, with("bc"));
        pieces.replace(5..5, b"a");
        assert_eq!(pieces.0, with("abc"), "typed before it");
        pieces.replace(5..8, b"");
        assert_eq!(pieces.0, [Piece::File(0..10)], "as it was");
    }
}

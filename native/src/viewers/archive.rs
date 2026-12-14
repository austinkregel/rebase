//! What is in a zip archive. Only its list is read, which is at its end, and then whatever is
//! looked at, so it can be of any size.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::io::{self, Read as _};
use std::ops::Range;

use iced::Size;
use iced::widget::image::Handle;
use rawzip::{CompressionMethod, Error, ErrorKind, MAX_CENTRAL_DIRECTORY_RECORD_SIZE, ReaderAt, ZipArchive, ZipArchiveEntryWayfinder, ZipLocator};

use super::picture::{self, Picture};
use super::{Job, Kind, Made, Room, kind, safely};
use crate::document::{Document, Read, WHOLE};
use crate::files::Towards;
use crate::look;
use crate::tabs::syntax;

/// How much is read at a time for the list. The end of a file is enough for most.
const PART: u64 = 256 << 10;
/// The largest picture that is taken out to look at it.
const LARGEST_PICTURE: u64 = 32 << 20;

/// What was read of the file so far.
#[derive(Debug, Default)]
struct Parts {
    size: u64,
    parts: BTreeMap<u64, Vec<u8>>,
    /// The first byte that was wanted and isn't there.
    missing: Cell<Option<u64>>,
}

impl Parts {
    /// The part that a byte is in, and where.
    fn at(&self, offset: u64) -> Option<&[u8]> {
        let (start, bytes) = self.parts.range(..=offset).next_back()?;
        bytes.get((offset - start) as usize..).filter(|rest| !rest.is_empty())
    }

    /// What to read to have this byte: not what is there already.
    fn around(&self, offset: u64, before: u64, length: u64) -> Range<u64> {
        let floor = self.parts.range(..=offset).next_back().map_or(0, |(start, bytes)| start + bytes.len() as u64);
        let end = self.parts.range(offset..).next().map_or(self.size, |(start, _)| *start);
        offset.saturating_sub(before).max(floor)..end.min(offset + length)
    }
}

impl ReaderAt for Parts {
    fn read_at(&self, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
        if offset >= self.size || buffer.is_empty() {
            return Ok(0);
        }
        let Some(bytes) = self.at(offset) else {
            self.missing.set(Some(offset));
            return Err(io::Error::other("this wasn't read yet"));
        };
        let count = bytes.len().min(buffer.len());
        buffer[..count].copy_from_slice(&bytes[..count]);
        Ok(count)
    }
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub size: u64,
    pub is_folder: bool,
    is_locked: bool,
    method: CompressionMethod,
    place: ZipArchiveEntryWayfinder,
}

impl Entry {
    /// Its name is all there is to go by. What it really is turns out when it is read.
    pub fn is_picture(&self) -> bool {
        ["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "svg"].contains(&syntax(&self.name).as_str())
    }

    /// Why it can't be looked at, as far as that is known before it is read.
    fn refusal(&self) -> Option<String> {
        if self.is_folder {
            return Some("A folder".into());
        }
        if self.is_locked {
            return Some("It is locked with a password.".into());
        }
        if ![CompressionMethod::STORE, CompressionMethod::DEFLATE].contains(&self.method) {
            return Some(format!("It is compressed in a way that can't be read here ({}).", self.method));
        }
        let most = if self.is_picture() { LARGEST_PICTURE } else { WHOLE };
        (self.size > most).then(|| format!("With {} it is too large to be shown here.", look::bytes(self.size)))
    }
}

/// What there is to see of the entry that was chosen.
pub enum Inside {
    Nothing,
    Reading,
    Says(String),
    Text(Box<Document>),
    /// It has to be decoded first.
    Encoded(Kind, Vec<u8>),
    Picture(Picture),
}

/// How high an entry is in the list.
pub const ROW: f32 = 24.0;

/// Which of so many rows are in view, and some beside them, if the list is as high as this and was
/// scrolled so far, from 0 to 1.
pub fn in_view(count: usize, at: f32, height: f32) -> Range<usize> {
    const BESIDE: f32 = 10.0;
    let top = at * (count as f32 * ROW - height).max(0.0) / ROW;
    let first = (top - BESIDE).max(0.0) as usize;
    let end = (top + height / ROW + BESIDE).ceil() as usize;
    first.min(count)..end.min(count)
}

pub struct Archive {
    parts: Parts,
    /// What is in it, once that is known.
    pub entries: Option<Vec<Entry>>,
    /// The reason if it can't be read.
    pub broken: Option<String>,
    pub chosen: Option<usize>,
    pub inside: Inside,
    /// The person clicked into the text. Until then the arrow keys are for the list.
    pub is_in_text: bool,
    wanted: Option<Range<u64>>,
}

fn why(error: &Error) -> String {
    match error.kind() {
        ErrorKind::MissingEndOfCentralDirectory => "its list is missing. Maybe only a part of the file arrived where it is".into(),
        ErrorKind::Eof => "it ends too early".into(),
        _ => error.to_string(),
    }
}

impl Archive {
    /// For an archive of which the start was read.
    pub fn new(size: u64, start: Vec<u8>) -> Archive {
        let parts = Parts { size, parts: BTreeMap::from([(0, start)]), missing: Cell::new(None) };
        let mut archive = Archive { parts, entries: None, broken: None, chosen: None, inside: Inside::Nothing, is_in_text: false, wanted: None };
        archive.go_on();
        archive
    }

    pub fn next_read(&mut self) -> Option<Range<u64>> {
        self.wanted.clone()
    }

    pub fn received(&mut self, offset: u64, bytes: Vec<u8>) {
        self.wanted = None;
        self.parts.parts.insert(offset, bytes);
        self.go_on();
    }

    /// Does what can be done with what was read, and finds out what else is needed.
    fn go_on(&mut self) {
        self.parts.missing.set(None);
        if self.entries.is_none() {
            let listed = safely(|| self.list().map_err(|e| why(&e)));
            if let Some(offset) = self.parts.missing.take() {
                // The list is looked for from the end, and then read from its start.
                self.wanted = Some(self.parts.around(offset, PART, PART));
                return;
            }
            match listed {
                Ok(entries) => self.entries = Some(entries),
                Err(why) => self.broken = Some(format!("This archive can't be read: {why}.")),
            }
            return;
        }
        let (Some(at), Inside::Reading) = (self.chosen, &self.inside) else { return };
        let entry = self.entries.as_ref().expect("one of them was chosen")[at].clone();
        let taken = safely(|| self.take(&entry).map_err(|e| why(&e)));
        if let Some(offset) = self.parts.missing.take() {
            // All of it, with what stands before it: its name and other things.
            let rest = entry.place.compressed_size_hint() + 1024;
            self.wanted = Some(self.parts.around(offset, 0, rest + entry.name.len() as u64));
            return;
        }
        self.inside = match taken {
            Ok(bytes) => show(&entry, bytes),
            Err(why) => Inside::Says(format!("It can't be read: {why}.")),
        };
    }

    fn open<'a>(&'a self, buffer: &mut [u8]) -> Result<ZipArchive<&'a Parts>, Error> {
        ZipLocator::new().locate_in_reader(&self.parts, buffer, self.parts.size).map_err(|(_, error)| error)
    }

    fn list(&self) -> Result<Vec<Entry>, Error> {
        let mut buffer = vec![0; MAX_CENTRAL_DIRECTORY_RECORD_SIZE];
        let archive = self.open(&mut buffer)?;
        let mut entries = Vec::new();
        let mut all = archive.entries(&mut buffer);
        while let Some(entry) = all.next_entry()? {
            entries.push(Entry {
                name: String::from_utf8_lossy(entry.file_path().as_bytes()).into_owned(),
                size: entry.uncompressed_size_hint(),
                is_folder: entry.is_dir(),
                is_locked: entry.flags().is_encrypted(),
                method: entry.compression_method(),
                place: entry.wayfinder(),
            });
        }
        Ok(entries)
    }

    fn take(&self, entry: &Entry) -> Result<Vec<u8>, Error> {
        let mut buffer = vec![0; MAX_CENTRAL_DIRECTORY_RECORD_SIZE];
        let archive = self.open(&mut buffer)?;
        let found = archive.get_entry(entry.place)?;
        // It can say that it is small and be endless.
        let most = entry.size + 1;
        let mut bytes = Vec::new();
        let read = match entry.method {
            CompressionMethod::DEFLATE => found.verifying_reader(flate2::read::DeflateDecoder::new(found.reader())).take(most).read_to_end(&mut bytes),
            _ => found.verifying_reader(found.reader()).take(most).read_to_end(&mut bytes),
        };
        read.map_err(|error| Error::from(ErrorKind::IO(error)))?;
        Ok(bytes)
    }

    pub fn choose(&mut self, at: usize) {
        let Some(entry) = self.entries.as_ref().and_then(|entries| entries.get(at)) else { return };
        if self.chosen == Some(at) {
            return;
        }
        (self.chosen, self.is_in_text) = (Some(at), false);
        // What was read for the one before isn't needed any more, only the list.
        self.wanted = None;
        self.inside = entry.refusal().map_or(Inside::Reading, Inside::Says);
        self.go_on();
    }

    /// Where the chosen entry is in the list, and how high.
    pub fn row(&self) -> Option<(f32, f32)> {
        self.chosen.map(|at| (at as f32 * ROW, ROW))
    }

    pub fn step(&mut self, towards: Towards) {
        let Some(last) = self.entries.as_ref().and_then(|entries| entries.len().checked_sub(1)) else { return };
        let at = match (towards, self.chosen) {
            (Towards::First, _) | (Towards::Down, None) => 0,
            (Towards::Last, _) | (Towards::Up, None) => last,
            (Towards::Down, Some(at)) => last.min(at + 1),
            (Towards::Up, Some(at)) => at.saturating_sub(1),
            (Towards::In | Towards::Out, _) => return,
        };
        self.choose(at);
    }

    pub fn work(&mut self, room: Option<Room>) -> Option<Job> {
        match &mut self.inside {
            Inside::Encoded(Kind::Picture(format), bytes) => {
                let (at, format, bytes) = (self.chosen?, *format, std::mem::take(bytes));
                self.inside = Inside::Reading;
                Some(Box::new(move || Made::Inside(at, safely(|| picture::decode(&bytes, format)))))
            }
            Inside::Encoded(_, bytes) => {
                let (at, bytes) = (self.chosen?, std::mem::take(bytes));
                self.inside = Inside::Reading;
                Some(Box::new(move || Made::Inside(at, safely(|| picture::draw(&String::from_utf8_lossy(&bytes))))))
            }
            Inside::Picture(picture) => {
                let (at, job) = (self.chosen?, picture.work(room?)?);
                Some(Box::new(move || match job() {
                    Made::Fitted(size, drawn) => Made::InsideFitted(at, size, drawn),
                    made => made,
                }))
            }
            Inside::Nothing | Inside::Reading | Inside::Says(_) | Inside::Text(_) => None,
        }
    }

    pub fn drawn(&mut self, at: usize, picture: Result<Picture, String>) {
        // Another one can have been chosen meanwhile.
        if self.chosen == Some(at) {
            self.inside = picture.map_or_else(|why| Inside::Says(format!("The picture can't be shown: {why}.")), Inside::Picture);
        }
    }

    pub fn fitted(&mut self, at: usize, size: Size<u32>, drawn: Result<Handle, String>) {
        if self.chosen == Some(at)
            && let Inside::Picture(picture) = &mut self.inside
        {
            picture.fitted(size, drawn);
        }
    }

    pub fn document(&self) -> Option<&Document> {
        if let Inside::Text(document) = &self.inside { Some(document) } else { None }
    }

    pub fn document_mut(&mut self) -> Option<&mut Document> {
        if let Inside::Text(document) = &mut self.inside { Some(document) } else { None }
    }
}

/// What to show of something that was taken out.
fn show(entry: &Entry, bytes: Vec<u8>) -> Inside {
    let syntax = syntax(&entry.name);
    match kind(&bytes) {
        Kind::Text if syntax == "svg" => Inside::Encoded(Kind::Text, bytes),
        Kind::Text => {
            let size = bytes.len() as u64;
            // Without a version it can be read and not changed.
            Inside::Text(Box::new(Document::open(Read { bytes, size, version: String::new() }, &syntax)))
        }
        it @ Kind::Picture(_) => Inside::Encoded(it, bytes),
        Kind::Pdf | Kind::Archive | Kind::Utf16 | Kind::Bytes(_) => Inside::Says(format!("Not a text or a picture, {}.", look::bytes(entry.size))),
    }
}

#[cfg(test)]
pub mod tests {
    use std::io::Write;

    use super::*;
    use crate::viewers::tests::{open, png, serve};
    use crate::viewers::{Said, Shows, Viewer};

    /// An archive with these files in it. An entry without bytes is a folder.
    pub fn file(entries: &[(&str, Option<&[u8]>)]) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut archive = rawzip::ZipArchiveWriter::new(&mut bytes);
        for (name, content) in entries {
            let Some(content) = content else {
                archive.new_dir(name).create().expect("a folder");
                continue;
            };
            let (mut entry, config) = archive.new_file(name).compression_method(CompressionMethod::DEFLATE).start().expect("an entry");
            let mut writer = config.wrap(flate2::write::DeflateEncoder::new(&mut entry, flate2::Compression::default()));
            writer.write_all(content).expect("it is in memory");
            let (encoder, descriptor) = writer.finish().expect("it is in memory");
            encoder.finish().expect("it is in memory");
            entry.finish(descriptor).expect("it is in memory");
        }
        archive.finish().expect("it is in memory");
        bytes
    }

    /// Bytes that get no smaller.
    fn noise(count: usize) -> Vec<u8> {
        let next = |it: &u32| Some(it.wrapping_mul(1_664_525).wrapping_add(1_013_904_223));
        std::iter::successors(Some(7u32), next).map(|it| (it >> 24) as u8).take(count).collect()
    }

    fn archive(viewer: &Viewer) -> &Archive {
        let Shows::Archive(archive) = &viewer.shows else { panic!("an archive") };
        archive
    }

    #[test]
    fn what_is_chosen_is_shown() {
        let picture = png(30, 20);
        let drawing = br#"<svg xmlns="http://www.w3.org/2000/svg" width="5" height="7"/>"#;
        let file = file(&[("src/", None), ("src/main.rs", Some(b"fn main() {}\n")), ("a.png", Some(&picture)), ("b.svg", Some(drawing)), ("c", Some(b"\x7fELF\0\0"))]);
        let mut viewer = open(&file);
        let entries = archive(&viewer).entries.as_ref().expect("the list");
        let list: Vec<(&str, u64, bool)> = entries.iter().map(|it| (it.name.as_str(), it.size, it.is_folder)).collect();
        assert_eq!(list[..2], [("src/", 0, true), ("src/main.rs", 13, false)]);
        assert_eq!(viewer.about(), format!("5 entries · {}", look::bytes(file.len() as u64)));
        let mut choose = |at| {
            viewer.update(Said::Choose(at));
            serve(&mut viewer, &file);
            match &archive(&viewer).inside {
                Inside::Text(document) => format!("{} {}", document.editor.content(), document.editor.read_only()),
                Inside::Picture(picture) => picture.about(),
                Inside::Says(says) => says.clone(),
                Inside::Nothing | Inside::Reading | Inside::Encoded(..) => panic!("it isn't done"),
            }
        };
        assert_eq!(choose(1), "fn main() {}\n true");
        assert_eq!(choose(2), "30 × 20 · PNG");
        assert_eq!(choose(3), "5 × 7 · SVG");
        assert_eq!(choose(4), "Not a text or a picture, 6 bytes.");
        assert_eq!(choose(0), "A folder");
    }

    #[test]
    fn only_what_is_needed_is_read() {
        let (large, small) = (noise(3 << 20), noise(40_000));
        let file = file(&[("large", Some(&large)), ("small.png", Some(&small)), ("later", Some(&large))]);
        let mut viewer = open(&file);
        let read = |viewer: &Viewer| archive(viewer).parts.parts.values().map(Vec::len).sum::<usize>();
        assert!(read(&viewer) < 600_000, "{}", read(&viewer));
        let before = read(&viewer);
        viewer.update(Said::Choose(1));
        assert_eq!(serve(&mut viewer, &file), 1);
        assert!(read(&viewer) - before < 45_000);
        viewer.update(Said::Choose(2));
        assert!(matches!(&archive(&viewer).inside, Inside::Says(says) if says == "With 3.1 MB it is too large to be shown here."));
    }

    #[test]
    fn arrow_keys_go_through_the_list() {
        let file = file(&[("a", Some(b"1")), ("b", Some(b"2"))]);
        let mut viewer = open(&file);
        for (towards, at) in [(Towards::Down, 0), (Towards::Down, 1), (Towards::Down, 1), (Towards::Up, 0), (Towards::Last, 1), (Towards::First, 0)] {
            assert!(viewer.step(towards));
            assert_eq!(archive(&viewer).chosen, Some(at));
        }
        let mut empty = open(&super::tests::file(&[]));
        empty.step(Towards::Down);
        assert!(archive(&empty).entries.as_ref().is_some_and(Vec::is_empty) && archive(&empty).chosen.is_none());
    }

    #[test]
    fn a_long_list_is_drawn_in_part() {
        assert_eq!(in_view(5, 0.0, 600.0), 0..5);
        assert_eq!(in_view(20_000, 0.0, 600.0), 0..35);
        assert_eq!(in_view(20_000, 1.0, 600.0), 19_965..20_000);
        let middle = in_view(20_000, 0.5, 600.0);
        assert!(middle.start < 9_980 && middle.end > 10_020 && middle.len() < 50, "{middle:?}");
        assert_eq!(in_view(0, 0.5, 600.0), 0..0);
    }

    #[test]
    fn a_broken_one_says_so() {
        let whole = file(&[("a.txt", Some(&b"some text ".repeat(50)))]);
        let viewer = open(&whole[..whole.len() - 30]);
        assert!(archive(&viewer).broken.as_deref().is_some_and(|why| why.starts_with("This archive can't be read: its list is missing")), "{:?}", archive(&viewer).broken);
        let mut damaged = whole.clone();
        damaged[45..50].fill(0xff);
        let mut viewer = open(&damaged);
        viewer.update(Said::Choose(0));
        serve(&mut viewer, &damaged);
        assert!(matches!(&archive(&viewer).inside, Inside::Says(says) if says.starts_with("It can't be read: ")));
    }
}

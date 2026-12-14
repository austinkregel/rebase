//! What shows a file that is no text to edit: pictures, PDFs, zip archives, and for everything
//! else its bytes. And how it is found out which of them a file needs.
//!
//! Nothing here waits or draws. [`Viewer::next_read`] says what to read, and [`Viewer::received`]
//! takes what came. [`Viewer::work`] hands out what takes too long to do between two frames, and
//! [`Viewer::made`] takes what came of it. `view/viewers.rs` draws it.

pub mod archive;
pub mod bytes;
pub mod markdown;
pub mod pdf;
pub mod picture;

use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};

use iced::Size;
use iced::widget::image::Handle;
use image::ImageFormat;

use crate::document::Read;
use crate::files::Towards;
use crate::look;
use archive::Archive;
use bytes::Bytes;
use pdf::Pdf;
use picture::Picture;

/// The largest picture or PDF that is read: all of it has to be in memory.
pub const MOST: u64 = 64 << 20;
/// How much one read asks for.
const PART: u64 = 2 << 20;

/// What a file is shown as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    /// Text of two bytes for each letter, which the editor can't change.
    Utf16,
    Picture(ImageFormat),
    Pdf,
    Archive,
    /// With the reason if somebody would expect something else.
    Bytes(Option<&'static str>),
}

const NO_SOUND: &str = "Sound and video can't be played here yet. These are the bytes of the file.";
const NO_PICTURE: &str = "This kind of picture can't be shown here. These are the bytes of the file.";

/// Whether these bytes aren't text, as today's Rebase judges it (`sniff`).
pub fn is_binary(head: &[u8]) -> bool {
    let scanned = &head[..head.len().min(4096)];
    let control = scanned.iter().filter(|b| **b < 9 || (11..=12).contains(*b) || (14..32).contains(*b)).count();
    scanned.contains(&0) || control * 10 > scanned.len() * 3
}

/// Goes by what a file starts with. Its name only says what somebody thought it was.
pub fn kind(head: &[u8]) -> Kind {
    if head.starts_with(b"%PDF-") {
        return Kind::Pdf;
    }
    // The second one is an archive with nothing in it.
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        return Kind::Archive;
    }
    if head.starts_with(&[0xff, 0xfe]) || head.starts_with(&[0xfe, 0xff]) {
        return Kind::Utf16;
    }
    if !is_binary(head) {
        return Kind::Text;
    }
    if let Ok(format) = image::guess_format(head) {
        return if format.reading_enabled() { Kind::Picture(format) } else { Kind::Bytes(Some(NO_PICTURE)) };
    }
    Kind::Bytes(if is_sound_or_video(head) { Some(NO_SOUND) } else { None })
}

fn is_sound_or_video(head: &[u8]) -> bool {
    const STARTS: [&[u8]; 9] = [
        b"ID3", b"OggS", b"fLaC", b"FLV\x01", b"MThd", b"\x1a\x45\xdf\xa3", b"\xff\xfb", b"\xff\xf1", b"\x00\x00\x01\xba",
    ];
    let has = |at: usize, what: &[u8]| head.get(at..at + what.len()) == Some(what);
    STARTS.iter().any(|start| head.starts_with(start)) || has(4, b"ftyp") || (has(0, b"RIFF") && (has(8, b"WAVE") || has(8, b"AVI ")))
}

/// What text of two bytes for each letter says.
pub fn utf16(bytes: &[u8]) -> Option<String> {
    let (mark, letters) = bytes.split_at_checked(2)?;
    let (pairs, rest) = letters.as_chunks::<2>();
    let read = if mark == [0xff, 0xfe] { u16::from_le_bytes } else { u16::from_be_bytes };
    rest.is_empty().then(|| String::from_utf16(&pairs.iter().map(|pair| read(*pair)).collect::<Vec<_>>()).ok())?
}

/// Where something is drawn: how much room there is, and how many pixels are in one of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Room {
    pub size: Size,
    pub scale: f32,
}

/// What somebody does with what is shown, and what comes of the work.
#[derive(Debug, Clone)]
pub enum Said {
    Room(Room),
    /// A picture in its own size, or as large as there is room for.
    Whole(bool),
    /// A page of a PDF came into view, or left it.
    Page(usize, bool),
    /// Something in an archive was chosen.
    Choose(usize),
    /// The bytes were scrolled by rows.
    Rows(i64),
    /// Or to a place from 0 to 1.
    To(f64),
    /// What came of the work that the viewer with this number handed out.
    Made(u64, Made),
}

/// What came of work.
#[derive(Debug, Clone)]
pub enum Made {
    Picture(Result<Picture, String>),
    Pdf(Result<Pdf, String>),
    /// The picture was drawn in another size.
    Fitted(Size<u32>, Result<Handle, String>),
    /// The same for one in an archive, which is there at this place.
    InsideFitted(usize, Size<u32>, Result<Handle, String>),
    /// So many pixels wide.
    Page(usize, u32, Result<Handle, String>),
    /// A picture in an archive was decoded.
    Inside(usize, Result<Picture, String>),
}

pub type Job = Box<dyn FnOnce() -> Made + Send>;

/// Files come from anywhere, and what reads them is others' work. If it breaks over one, then
/// only that file can't be shown.
pub fn safely<T>(work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| Err("something in it breaks what reads such files".into()))
}

/// What is only of use when all of it was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whole {
    Picture(ImageFormat),
    Pdf,
}

impl Whole {
    fn name(self) -> &'static str {
        match self {
            Whole::Picture(_) => "picture",
            Whole::Pdf => "PDF",
        }
    }
}

pub enum Shows {
    Loading(Whole, Vec<u8>),
    Picture(Picture),
    Pdf(Pdf),
    Archive(Archive),
    Bytes(Bytes),
}

pub struct Viewer {
    /// Tells what was made for this one from what was made for an earlier one.
    pub number: u64,
    pub size: u64,
    version: String,
    pub shows: Shows,
    /// Why it isn't shown as what it is.
    pub why: Option<String>,
    /// What went wrong. Nothing more is read until [`Viewer::try_again`].
    pub error: Option<String>,
    pub room: Option<Room>,
    is_working: bool,
}

impl Viewer {
    /// For a file of which the start was read.
    pub fn new(number: u64, kind: Kind, start: Read) -> Viewer {
        let Read { bytes, size, version } = start;
        let (shows, why) = match kind {
            Kind::Picture(format) => whole(Whole::Picture(format), bytes, size),
            Kind::Pdf => whole(Whole::Pdf, bytes, size),
            Kind::Archive => (Shows::Archive(Archive::new(size, bytes)), None),
            Kind::Bytes(why) => (Shows::Bytes(Bytes::new(bytes)), why.map(str::to_owned)),
            Kind::Text | Kind::Utf16 => unreachable!("the editor shows text"),
        };
        Viewer { number, size, version, shows, why, error: None, room: None, is_working: false }
    }

    /// For a picture that was drawn from a text.
    pub fn of_picture(number: u64, picture: Picture) -> Viewer {
        Viewer { number, size: 0, version: String::new(), shows: Shows::Picture(picture), why: None, error: None, room: None, is_working: false }
    }

    /// What has to be read now, if anything.
    pub fn next_read(&mut self) -> Option<Range<u64>> {
        if self.error.is_some() {
            return None;
        }
        match &mut self.shows {
            Shows::Loading(_, bytes) => {
                let at = bytes.len() as u64;
                (at < self.size && !self.is_working).then(|| at..self.size.min(at + PART))
            }
            Shows::Archive(archive) => archive.next_read(),
            Shows::Bytes(bytes) => bytes.next_read(self.size),
            Shows::Picture(_) | Shows::Pdf(_) => None,
        }
    }

    pub fn received(&mut self, range: Range<u64>, answer: Result<Read, String>) {
        if let Err(why) = self.take(range, answer) {
            self.error = Some(why);
        }
    }

    fn take(&mut self, range: Range<u64>, answer: Result<Read, String>) -> Result<(), String> {
        let Read { bytes, size, version } = answer?;
        // Bytes can be looked at while they change. The others have to fit together.
        if let Shows::Bytes(shown) = &mut self.shows {
            (self.size, self.version) = (size, version);
            shown.received(range.start, bytes);
            return Ok(());
        }
        if (size, &version) != (self.size, &self.version) {
            return Err("The file was changed while it was read".into());
        }
        if bytes.len() as u64 != range.end - range.start {
            return Err("The machine sent less than it was asked for".into());
        }
        match &mut self.shows {
            Shows::Loading(_, loaded) => loaded.extend(bytes),
            Shows::Archive(archive) => archive.received(range.start, bytes),
            Shows::Bytes(_) | Shows::Picture(_) | Shows::Pdf(_) => unreachable!("nothing was asked for"),
        }
        Ok(())
    }

    /// Reads on after something went wrong. What has to fit together starts anew.
    pub fn try_again(&mut self) -> Retry {
        match (self.error.take(), &self.shows) {
            (Some(_), Shows::Loading(..) | Shows::Archive(_)) => Retry::FromTheStart,
            _ => Retry::Goes,
        }
    }

    /// How much of it was read, if it needs all of it.
    pub fn loaded(&self) -> Option<f64> {
        match &self.shows {
            Shows::Loading(_, bytes) if (bytes.len() as u64) < self.size => Some(bytes.len() as f64 / self.size as f64),
            _ => None,
        }
    }

    /// What there is to do now, if anything.
    pub fn work(&mut self) -> Option<Job> {
        if self.is_working {
            return None;
        }
        let job: Job = match &mut self.shows {
            Shows::Loading(what, bytes) if bytes.len() as u64 == self.size => {
                let (what, bytes) = (*what, std::mem::take(bytes));
                Box::new(move || match what {
                    Whole::Picture(format) => Made::Picture(safely(|| picture::decode(&bytes, format))),
                    Whole::Pdf => Made::Pdf(safely(|| pdf::open(bytes))),
                })
            }
            Shows::Picture(picture) => picture.work(self.room?)?,
            Shows::Pdf(pdf) => pdf.work(self.room?)?,
            Shows::Archive(archive) => archive.work(self.room)?,
            Shows::Loading(..) | Shows::Bytes(_) => return None,
        };
        self.is_working = true;
        Some(job)
    }

    fn made(&mut self, made: Made) {
        self.is_working = false;
        let failed = match (made, &mut self.shows) {
            (Made::Picture(Ok(picture)), shows) => {
                *shows = Shows::Picture(picture);
                return;
            }
            (Made::Pdf(Ok(pdf)), shows) => {
                *shows = Shows::Pdf(pdf);
                return;
            }
            (Made::Picture(Err(why)), _) => format!("The picture can't be shown: {why}. These are the bytes of the file."),
            (Made::Pdf(Err(why)), _) => format!("The PDF can't be shown: {why}. These are the bytes of the file."),
            (Made::Fitted(size, drawn), Shows::Picture(picture)) => return picture.fitted(size, drawn),
            (Made::InsideFitted(at, size, drawn), Shows::Archive(archive)) => return archive.fitted(at, size, drawn),
            (Made::Page(number, width, drawn), Shows::Pdf(pdf)) => return pdf.drawn(number, width, drawn),
            (Made::Inside(at, picture), Shows::Archive(archive)) => return archive.drawn(at, picture),
            (Made::Fitted(..) | Made::Page(..) | Made::Inside(..) | Made::InsideFitted(..), _) => unreachable!("only those hand that out"),
        };
        (self.shows, self.why) = (Shows::Bytes(Bytes::new(Vec::new())), Some(failed));
    }

    pub fn update(&mut self, said: Said) {
        match (said, &mut self.shows) {
            (Said::Made(number, made), _) => {
                // The file can have been read again meanwhile.
                if number == self.number {
                    self.made(made);
                }
            }
            (Said::Room(room), shows) => {
                self.room = Some(room);
                if let Shows::Bytes(bytes) = shows {
                    bytes.fit(room.size.height, self.size);
                }
            }
            (Said::Whole(is_whole), Shows::Picture(picture)) => picture.is_whole = is_whole,
            (Said::Page(number, is_seen), Shows::Pdf(pdf)) => pdf.saw(number, is_seen),
            (Said::Choose(at), Shows::Archive(archive)) => archive.choose(at),
            (Said::Rows(rows), Shows::Bytes(bytes)) => bytes.scroll(rows, self.size),
            (Said::To(at), Shows::Bytes(bytes)) => bytes.scroll_to(at, self.size),
            // It shows something else since.
            (Said::Whole(_) | Said::Page(..) | Said::Choose(_) | Said::Rows(_) | Said::To(_), _) => {}
        }
    }

    /// Takes an arrow key, if that isn't for what can be scrolled around it.
    pub fn step(&mut self, towards: Towards) -> bool {
        match &mut self.shows {
            Shows::Bytes(bytes) => bytes.step(towards, self.size),
            Shows::Archive(archive) => archive.step(towards),
            Shows::Loading(..) | Shows::Picture(_) | Shows::Pdf(_) => return false,
        }
        true
    }

    /// The row in a list that has to be in view.
    pub fn row(&self) -> Option<(f32, f32)> {
        if let Shows::Archive(archive) = &self.shows { archive.row() } else { None }
    }

    /// What it is, in a few words.
    pub fn about(&self) -> String {
        let size = look::bytes(self.size);
        let count = |count: usize, one: &str, many: &str| format!("{count} {}", if count == 1 { one } else { many });
        match &self.shows {
            Shows::Loading(what, _) => format!("{} · {size}", if *what == Whole::Pdf { "PDF" } else { "Picture" }),
            Shows::Picture(picture) if self.size == 0 => picture.about(),
            Shows::Picture(picture) => format!("{} · {size}", picture.about()),
            Shows::Pdf(pdf) => format!("{} · {size}", count(pdf.pages.len(), "page", "pages")),
            Shows::Archive(archive) => match &archive.entries {
                Some(entries) => format!("{} · {size}", count(entries.len(), "entry", "entries")),
                None => format!("Archive · {size}"),
            },
            Shows::Bytes(_) => format!("Binary file · {size}"),
        }
    }
}

/// What trying again leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Retry {
    Goes,
    FromTheStart,
}

/// Something of which all is needed, if that isn't too much.
fn whole(what: Whole, bytes: Vec<u8>, size: u64) -> (Shows, Option<String>) {
    if size <= MOST {
        return (Shows::Loading(what, bytes), None);
    }
    let why = format!("With {} the {} is too large to be shown. These are the bytes of the file.", look::bytes(size), what.name());
    (Shows::Bytes(Bytes::new(bytes)), Some(why))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A picture of one colour.
    pub fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(Vec::new());
        let pixels = image::RgbaImage::from_pixel(width, height, image::Rgba([200, 30, 60, 255]));
        pixels.write_to(&mut bytes, ImageFormat::Png).expect("a PNG");
        bytes.into_inner()
    }

    pub const ROOM: Room = Room { size: Size::new(432.0, 332.0), scale: 2.0 };

    fn start(bytes: &[u8], at_most: usize) -> Read {
        Read { bytes: bytes[..bytes.len().min(at_most)].to_vec(), size: bytes.len() as u64, version: "v".into() }
    }

    /// A viewer for this file, which gets everything it asks for.
    pub fn open(bytes: &[u8]) -> Viewer {
        let mut viewer = Viewer::new(1, kind(bytes), start(bytes, 1000));
        viewer.update(Said::Room(ROOM));
        serve(&mut viewer, bytes);
        viewer
    }

    /// Returns how often something was read.
    pub fn serve(viewer: &mut Viewer, bytes: &[u8]) -> usize {
        for count in 0..1000 {
            while let Some(job) = viewer.work() {
                viewer.update(Said::Made(viewer.number, job()));
            }
            let Some(range) = viewer.next_read() else { return count };
            let part = bytes[range.start as usize..range.end as usize].to_vec();
            viewer.received(range, Ok(Read { bytes: part, size: bytes.len() as u64, version: "v".into() }));
        }
        panic!("it never has enough");
    }

    #[test]
    fn what_a_file_is_goes_by_what_is_in_it() {
        let long = |start: &[u8]| [start, &[0; 40]].concat();
        for (head, is) in [
            (b"hello\n".to_vec(), Kind::Text),
            (Vec::new(), Kind::Text),
            // A text can start like a BMP does.
            (b"BMW is a car".to_vec(), Kind::Text),
            (b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>".to_vec(), Kind::Text),
            (b"\xff\xfeh\0i\0".to_vec(), Kind::Utf16),
            (png(3, 3), Kind::Picture(ImageFormat::Png)),
            (long(b"\xff\xd8\xff\xe0"), Kind::Picture(ImageFormat::Jpeg)),
            (long(b"GIF89a"), Kind::Picture(ImageFormat::Gif)),
            (long(b"II*\0"), Kind::Bytes(Some(NO_PICTURE))),
            (long(b"\0\0\0\x1cftypavif"), Kind::Bytes(Some(NO_PICTURE))),
            (b"%PDF-1.7\n".to_vec(), Kind::Pdf),
            (long(b"PK\x03\x04"), Kind::Archive),
            (long(b"ID3\x03"), Kind::Bytes(Some(NO_SOUND))),
            (long(b"\0\0\0\x20ftypisom"), Kind::Bytes(Some(NO_SOUND))),
            (long(b"RIFF\x24\0\0\0WAVE"), Kind::Bytes(Some(NO_SOUND))),
            (long(b"\x7fELF"), Kind::Bytes(None)),
        ] {
            assert_eq!(kind(&head), is, "{:?}", String::from_utf8_lossy(&head));
        }
    }

    #[test]
    fn text_of_two_bytes_for_a_letter() {
        assert_eq!(utf16(b"\xff\xfeh\0\xe9\0").as_deref(), Some("hé"));
        assert_eq!(utf16(b"\xfe\xff\0h\0\xe9").as_deref(), Some("hé"));
        assert_eq!(utf16(b"\xff\xfeh\0\xe9"), None, "half a letter");
        assert_eq!(utf16(b"\xff\xfe\x00\xd8"), None, "half a pair");
    }

    #[test]
    fn what_has_to_be_whole_is_read_in_parts() {
        // With enough in it to be more than one part.
        let mut file = png(40, 30);
        file.resize(PART as usize * 2 + 5000, 0);
        let mut viewer = Viewer::new(1, kind(&file), start(&file, 1000));
        assert!(viewer.loaded().is_some_and(|at| at < 0.01) && viewer.work().is_none());
        assert_eq!(serve(&mut viewer, &file), 3);
        assert!(matches!(&viewer.shows, Shows::Picture(picture) if picture.size == Size::new(40.0, 30.0)));
        assert_eq!(viewer.about(), "40 × 30 · PNG · 4.2 MB");
    }

    #[test]
    fn what_cant_be_shown_is_shown_as_bytes_with_the_reason() {
        let mut broken = png(40, 30);
        let end = broken.len();
        broken[30..end].fill(7);
        for (file, says) in [(broken, "The picture can't be shown: "), (b"%PDF-1.7\nnothing".to_vec(), "The PDF can't be shown: ")] {
            let viewer = open(&file);
            assert!(matches!(viewer.shows, Shows::Bytes(_)));
            assert!(viewer.why.as_deref().is_some_and(|why| why.starts_with(says)), "{:?}", viewer.why);
        }
        let large = Viewer::new(1, Kind::Pdf, Read { bytes: b"%PDF-1.7".to_vec(), size: MOST + 1, version: "v".into() });
        assert!(matches!(large.shows, Shows::Bytes(_)) && large.why.is_some_and(|why| why.contains("too large")));
    }

    #[test]
    fn something_that_breaks_is_only_a_reason() {
        assert_eq!(safely::<()>(|| panic!("a broken file")).unwrap_err(), "something in it breaks what reads such files");
    }

    #[test]
    fn a_file_that_changes_is_read_anew() {
        let mut file = png(40, 30);
        file.resize(5000, 0);
        let mut viewer = Viewer::new(1, kind(&file), start(&file, 1000));
        let range = viewer.next_read().expect("there is more");
        viewer.received(range, Ok(Read { bytes: file[1000..].to_vec(), size: 5000, version: "w".into() }));
        assert_eq!(viewer.error.as_deref(), Some("The file was changed while it was read"));
        assert!(viewer.next_read().is_none() && viewer.work().is_none());
        assert_eq!(viewer.try_again(), Retry::FromTheStart);
    }

    #[test]
    fn what_was_made_for_an_earlier_one_is_left() {
        let file = png(40, 30);
        let mut viewer = Viewer::new(7, kind(&file), start(&file, 1000));
        let job = viewer.work().expect("it is all there");
        assert!(viewer.work().is_none(), "one thing at a time");
        viewer.update(Said::Made(6, Made::Picture(Err("no".into()))));
        assert!(matches!(viewer.shows, Shows::Loading(..)));
        viewer.update(Said::Made(7, job()));
        assert!(matches!(viewer.shows, Shows::Picture(_)));
    }
}

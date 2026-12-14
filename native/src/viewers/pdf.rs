//! The pages of a PDF, below each other. Those in view are drawn, one at a time.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Debug, Formatter};
use std::sync::Arc;

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::{self, LoadPdfError};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};
use iced::Size;
use iced::widget::image::Handle;

use super::{Job, Made, Room, safely};

/// The room beside the pages, and between them.
pub const PAD: f32 = 16.0;
pub const GAP: f32 = 12.0;
/// A page gets no larger than this, for each of its points.
const LARGEST: f32 = 2.0;
/// No side of a drawing gets longer than this, in pixels.
const LONGEST: f32 = 8192.0;

#[derive(Clone)]
pub struct Pdf {
    file: Arc<hayro_syntax::Pdf>,
    /// How large each page is, in points.
    pub pages: Vec<Size>,
    seen: BTreeSet<usize>,
    /// What was drawn, how many pixels wide. `None` is a page that can't be.
    drawn: BTreeMap<usize, (u32, Option<Handle>)>,
}

impl Debug for Pdf {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pdf").field("pages", &self.pages.len()).finish_non_exhaustive()
    }
}

pub fn open(bytes: Vec<u8>) -> Result<Pdf, String> {
    let file = hayro_syntax::Pdf::new(bytes).map_err(|e| match e {
        LoadPdfError::Decryption(_) => "it is locked with a password".to_owned(),
        LoadPdfError::Invalid => "it is broken".to_owned(),
    })?;
    let pages: Vec<Size> = file.pages().iter().map(|page| page.render_dimensions().into()).collect();
    if pages.is_empty() {
        return Err("it has no pages".into());
    }
    Ok(Pdf { file: Arc::new(file), pages, seen: BTreeSet::new(), drawn: BTreeMap::new() })
}

impl Pdf {
    /// How large a page is shown where there is this much room.
    pub fn shown(&self, number: usize, room: f32) -> Size {
        let page = self.pages[number];
        page * ((room - 2.0 * PAD).max(1.0) / page.width).min(LARGEST)
    }

    /// What to show of a page. Until it is drawn in the right size, that is another one.
    pub fn page(&self, number: usize) -> Option<&Handle> {
        self.drawn.get(&number)?.1.as_ref()
    }

    pub fn is_broken(&self, number: usize) -> bool {
        self.drawn.get(&number).is_some_and(|(_, drawn)| drawn.is_none())
    }

    pub fn saw(&mut self, number: usize, is_seen: bool) {
        if is_seen {
            self.seen.insert(number);
        } else {
            self.seen.remove(&number);
        }
        // Pages are large. The neighbours of those in view are soon there again.
        let seen = &self.seen;
        self.drawn.retain(|number, _| seen.range(number.saturating_sub(1)..=number + 1).next().is_some());
    }

    pub fn work(&self, room: Room) -> Option<Job> {
        let wanted = |number: usize| {
            let shown = self.shown(number, room.size.width) * room.scale;
            (shown.width * (LONGEST / shown.width.max(shown.height)).min(1.0)).round().max(1.0) as u32
        };
        let number = *self.seen.iter().find(|number| self.drawn.get(number).is_none_or(|(width, _)| *width != wanted(**number)))?;
        let (file, width, page) = (self.file.clone(), wanted(number), self.pages[number]);
        Some(Box::new(move || Made::Page(number, width, safely(|| Ok(draw(&file, number, width as f32 / page.width))))))
    }

    pub fn drawn(&mut self, number: usize, width: u32, drawn: Result<Handle, String>) {
        if let Err(why) = &drawn {
            log::warn!("page {} of a PDF can't be drawn: {why}", number + 1);
        }
        self.drawn.insert(number, (width, drawn.ok()));
    }
}

fn draw(file: &hayro_syntax::Pdf, number: usize, scale: f32) -> Handle {
    let size = PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE };
    let pixels = render(&file.pages()[number], &RenderCache::new(), &InterpreterSettings::default(), &RenderSettings::default(), &size);
    Handle::from_rgba(u32::from(pixels.width()), u32::from(pixels.height()), pixels.data_as_u8_slice().to_vec())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::viewers::Shows;
    use crate::viewers::tests::{ROOM, open as view, serve};

    /// A PDF with pages of 200 by 100 points, each with a black bar at its left and a word.
    pub fn file(pages: usize) -> Vec<u8> {
        let content = "0 0 20 100 re f BT /F 24 Tf 60 40 Td (Hello) Tj ET";
        let kids: Vec<String> = (0..pages).map(|it| format!("{} 0 R", it + 5)).collect();
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            format!("<< /Type /Pages /Count {pages} /Kids [{}] >>", kids.join(" ")),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        ];
        let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 3 0 R /Resources << /Font << /F 4 0 R >> >> >>";
        objects.extend(std::iter::repeat_n(page.to_owned(), pages));
        let mut file = String::from("%PDF-1.7\n");
        let mut places = Vec::new();
        for (number, object) in objects.iter().enumerate() {
            places.push(format!("{:010} 00000 n \n", file.len()));
            file += &format!("{} 0 obj\n{object}\nendobj\n", number + 1);
        }
        let table = file.len();
        let count = objects.len() + 1;
        file += &format!("xref\n0 {count}\n0000000000 65535 f \n{}trailer\n<< /Size {count} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n", places.concat());
        file.into_bytes()
    }

    #[test]
    fn pages_are_drawn_when_they_are_seen() {
        let bytes = file(5);
        let mut viewer = view(&bytes);
        let Shows::Pdf(pdf) = &mut viewer.shows else { panic!("{:?}", viewer.why) };
        assert_eq!(pdf.pages, [Size::new(200.0, 100.0); 5]);
        assert!(pdf.work(ROOM).is_none(), "none is in view yet");
        for number in 0..3 {
            pdf.saw(number, true);
        }
        serve(&mut viewer, &bytes);
        let Shows::Pdf(pdf) = &mut viewer.shows else { panic!() };
        // Twice as large as it is, in a window with two pixels for each.
        assert_eq!(pdf.shown(0, ROOM.size.width), Size::new(400.0, 200.0));
        let Some(Handle::Rgba { width, height, pixels, .. }) = pdf.page(1) else { panic!("it was drawn") };
        assert_eq!((*width, *height), (800, 400));
        let at = |x: usize, y: usize| &pixels[4 * (y * 800 + x)..][..4];
        assert_eq!((at(10, 10), at(700, 10)), (&[0, 0, 0, 255][..], &[255; 4][..]));
        // The word is there as well, with a font that the file only names.
        assert!((240..500).any(|x| (150..240).any(|y| at(x, y)[0] < 50)));
        pdf.saw(0, false);
        pdf.saw(1, false);
        assert!(pdf.page(0).is_none() && pdf.page(1).is_some() && pdf.page(2).is_some(), "what is far away is dropped");
    }

    #[test]
    fn another_width_draws_them_again() {
        let mut pdf = open(file(1)).expect("a PDF");
        pdf.saw(0, true);
        let Made::Page(0, 800, drawn) = pdf.work(ROOM).expect("the page")() else { panic!() };
        pdf.drawn(0, 800, drawn);
        assert!(pdf.work(ROOM).is_none());
        let narrow = Room { size: Size::new(132.0, 300.0), ..ROOM };
        assert!(matches!(pdf.work(narrow).expect("the page")(), Made::Page(0, 200, Ok(_))) && pdf.page(0).is_some());
        pdf.drawn(0, 200, Err("no".into()));
        assert!(pdf.work(narrow).is_none() && pdf.is_broken(0), "not again and again");
    }
}

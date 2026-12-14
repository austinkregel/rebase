//! A picture: made of pixels, or drawn from an SVG. It is drawn in exactly the size that it is
//! shown in, off the thread that draws the window. Left to the renderer, a large one shown small
//! loses its thin lines.

use std::fmt::{self, Debug, Formatter};
use std::io::Cursor;
use std::sync::{Arc, OnceLock};

use iced::Size;
use iced::widget::image::Handle;
use image::imageops::{FilterType, resize};
use image::{DynamicImage, ImageBuffer, ImageDecoder, ImageFormat, ImageReader, Rgba};
use resvg::{tiny_skia, usvg};
use usvg::fontdb;

use super::{Job, Made, Room, safely};
use crate::look;

/// The room that is left around it.
pub const PAD: f32 = 16.0;
/// What the rest of Sunday is written in.
const SANS: &str = sunday_kit::style::FONTS[0].0;
/// No side of a drawing gets longer than this, in pixels.
const LONGEST: f32 = 8192.0;

#[derive(Clone)]
enum Drawing {
    Pixels { size: Size<u32>, handle: Handle },
    Lines(Arc<usvg::Tree>),
}

#[derive(Clone)]
pub struct Picture {
    drawing: Drawing,
    pub size: Size,
    format: String,
    /// Shown in its own size, though there may not be room for that.
    pub is_whole: bool,
    fitted: Option<(Size<u32>, Handle)>,
    /// It can't be drawn in this size.
    failed: Option<Size<u32>>,
}

impl Debug for Picture {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("Picture").field("size", &self.size).field("format", &self.format).finish_non_exhaustive()
    }
}

pub fn decode(bytes: &[u8], format: ImageFormat) -> Result<Picture, String> {
    let mut decoder = ImageReader::with_format(Cursor::new(bytes), format).into_decoder().map_err(|e| e.to_string())?;
    // Cameras write pictures as they hold them, and how to turn them beside it.
    let turned = decoder.orientation().map_err(|e| e.to_string())?;
    let mut pixels = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    pixels.apply_orientation(turned);
    let pixels = pixels.into_rgba8();
    let (width, height) = pixels.dimensions();
    let handle = Handle::from_rgba(width, height, pixels.into_raw());
    let name = format.extensions_str().first().copied().unwrap_or_default().to_uppercase();
    let drawing = Drawing::Pixels { size: Size::new(width, height), handle };
    Ok(Picture::new(drawing, Size::new(width as f32, height as f32), name))
}

/// The fonts that texts in drawings get: the same on every machine, those that come with the
/// program.
fn fonts() -> Arc<fontdb::Database> {
    static FONTS: OnceLock<Arc<fontdb::Database>> = OnceLock::new();
    let load = || {
        let mut fonts = fontdb::Database::new();
        for (_, _, bytes) in sunday_kit::style::FONTS {
            fonts.load_font_data(bytes.to_vec());
        }
        for bytes in look::FONTS {
            fonts.load_font_data(bytes.to_vec());
        }
        fonts.set_serif_family(SANS);
        fonts.set_sans_serif_family(SANS);
        fonts.set_monospace_family(look::MONO);
        Arc::new(fonts)
    };
    FONTS.get_or_init(load).clone()
}

/// Draws an SVG from its text.
pub fn draw(text: &str) -> Result<Picture, String> {
    let mut options = usvg::Options { fontdb: fonts(), font_family: SANS.into(), ..usvg::Options::default() };
    // It would read pictures from this machine's own files.
    options.image_href_resolver.resolve_string = Box::new(|_, _| None);
    let tree = usvg::Tree::from_str(text, &options).map_err(|e| e.to_string())?;
    let size = Size::new(tree.size().width(), tree.size().height());
    Ok(Picture::new(Drawing::Lines(Arc::new(tree)), size, "SVG".into()))
}

fn render(tree: &usvg::Tree, size: Size<u32>) -> Result<Handle, String> {
    let mut pixels = tiny_skia::Pixmap::new(size.width, size.height).ok_or("it has no size")?;
    let scale = tiny_skia::Transform::from_scale(size.width as f32 / tree.size().width(), size.height as f32 / tree.size().height());
    resvg::render(tree, scale, &mut pixels.as_mut());
    let straight = pixels.pixels().iter().flat_map(|pixel| {
        let color = pixel.demultiply();
        [color.red(), color.green(), color.blue(), color.alpha()]
    });
    Ok(Handle::from_rgba(size.width, size.height, straight.collect::<Vec<u8>>()))
}

impl Picture {
    fn new(drawing: Drawing, size: Size, format: String) -> Picture {
        Picture { drawing, size, format, is_whole: false, fitted: None, failed: None }
    }

    pub fn about(&self) -> String {
        format!("{} × {} · {}", self.size.width.round(), self.size.height.round(), self.format)
    }

    /// Whether there is not enough room for its own size.
    pub fn is_larger_than(&self, room: Size) -> bool {
        self.share(room) < 1.0
    }

    /// How much of its own size there is room for.
    fn share(&self, room: Size) -> f32 {
        let (width, height) = ((room.width - 2.0 * PAD).max(1.0), (room.height - 2.0 * PAD).max(1.0));
        (width / self.size.width).min(height / self.size.height).min(1.0)
    }

    /// How large it is shown.
    pub fn shown(&self, room: Size) -> Size {
        if self.is_whole { self.size } else { self.size * self.share(room) }
    }

    /// That in pixels, if it has to be drawn for it.
    fn target(&self, room: Room) -> Option<Size<u32>> {
        let shown = self.shown(room.size) * room.scale;
        let shown = shown * (LONGEST / shown.width.max(shown.height)).min(1.0);
        let target = Size::new((shown.width.round() as u32).max(1), (shown.height.round() as u32).max(1));
        match &self.drawing {
            // It has no more pixels than that. The renderer makes them larger.
            Drawing::Pixels { size, .. } if target.width >= size.width || target.height >= size.height => None,
            _ => Some(target),
        }
    }

    /// What to show now. Until it is drawn in the right size, that is another one.
    pub fn handle(&self, room: Room) -> Option<&Handle> {
        let fitted = self.fitted.as_ref().map(|(_, handle)| handle);
        match &self.drawing {
            Drawing::Pixels { handle, .. } if self.target(room).is_none() => Some(handle),
            Drawing::Pixels { handle, .. } => fitted.or(Some(handle)),
            Drawing::Lines(_) => fitted,
        }
    }

    pub fn work(&self, room: Room) -> Option<Job> {
        let target = self.target(room)?;
        if self.fitted.as_ref().is_some_and(|(size, _)| *size == target) || self.failed == Some(target) {
            return None;
        }
        let drawing = self.drawing.clone();
        Some(Box::new(move || {
            let drawn = safely(|| match drawing {
                Drawing::Lines(tree) => render(&tree, target),
                Drawing::Pixels { handle, .. } => {
                    let Handle::Rgba { width, height, pixels, .. } = &handle else { unreachable!("it was made of pixels") };
                    let pixels: ImageBuffer<Rgba<u8>, &[u8]> = ImageBuffer::from_raw(*width, *height, pixels.as_ref()).expect("as many as were read");
                    let small = resize(&pixels, target.width, target.height, FilterType::Triangle);
                    Ok(Handle::from_rgba(target.width, target.height, small.into_raw()))
                }
            });
            Made::Fitted(target, drawn)
        }))
    }

    pub fn fitted(&mut self, size: Size<u32>, drawn: Result<Handle, String>) {
        match drawn {
            Ok(handle) => self.fitted = Some((size, handle)),
            Err(why) => {
                log::warn!("a picture can't be drawn {} × {}: {why}", size.width, size.height);
                self.failed = Some(size);
            }
        }
    }

    /// Whether it can't be drawn at all.
    pub fn is_broken(&self) -> bool {
        self.failed.is_some() && self.fitted.is_none() && matches!(self.drawing, Drawing::Lines(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewers::tests::{ROOM, png};

    fn work(picture: &mut Picture, room: Room) -> Option<Size<u32>> {
        let Made::Fitted(size, drawn) = picture.work(room)?() else { panic!("another kind of work") };
        assert!(drawn.is_ok());
        picture.fitted(size, drawn);
        assert!(picture.work(room).is_none(), "once is enough");
        Some(size)
    }

    fn pixels(handle: &Handle) -> (u32, u32, &[u8]) {
        let Handle::Rgba { width, height, pixels, .. } = handle else { panic!("pixels") };
        (*width, *height, pixels)
    }

    #[test]
    fn a_large_one_is_drawn_in_the_size_it_is_shown_in() {
        let mut picture = decode(&png(1600, 600), ImageFormat::Png).expect("a picture");
        assert!(picture.is_larger_than(ROOM.size));
        assert_eq!(picture.shown(ROOM.size), Size::new(400.0, 150.0));
        assert_eq!(pixels(picture.handle(ROOM).expect("itself")).0, 1600);
        // Two pixels for each one of the window.
        assert_eq!(work(&mut picture, ROOM), Some(Size::new(800, 300)));
        let (width, height, bytes) = pixels(picture.handle(ROOM).expect("the small one"));
        assert_eq!((width, height, &bytes[..4]), (800, 300, &[200, 30, 60, 255][..]));
        // In its own size, and with more room than it needs, it is shown as it is.
        picture.is_whole = true;
        assert_eq!((picture.shown(ROOM.size), work(&mut picture, ROOM)), (Size::new(1600.0, 600.0), None));
        assert_eq!(pixels(picture.handle(ROOM).expect("itself")).0, 1600);
        picture.is_whole = false;
        assert!(picture.work(Room { size: Size::new(3000.0, 2000.0), scale: 1.0 }).is_none());
    }

    #[test]
    fn a_small_one_stays_small() {
        let picture = decode(&png(20, 10), ImageFormat::Png).expect("a picture");
        assert!(picture.shown(ROOM.size) == Size::new(20.0, 10.0) && !picture.is_larger_than(ROOM.size) && picture.work(ROOM).is_none());
    }

    #[test]
    fn an_svg_is_always_drawn_sharp() {
        let text = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="#ff0000" fill-opacity="0.5"/></svg>"##;
        let mut picture = draw(text).expect("a drawing");
        assert_eq!(picture.about(), "40 × 20 · SVG");
        assert!(picture.handle(ROOM).is_none());
        assert_eq!(work(&mut picture, ROOM), Some(Size::new(80, 40)));
        let (_, _, bytes) = pixels(picture.handle(ROOM).expect("it was drawn"));
        assert!(bytes[0] == 255 && (126..=129).contains(&bytes[3]), "{:?}", &bytes[..4]);
        assert!(draw("<svg").is_err() && draw("hello").is_err());
    }

    #[test]
    fn words_in_an_svg_have_a_font() {
        let text = |family: &str| format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="60" height="30"><text y="20" font-family="{family}">Hi</text></svg>"#);
        for family in ["Comic Sans MS", "serif", "monospace"] {
            let mut picture = draw(&text(family)).expect("a drawing");
            work(&mut picture, ROOM);
            let (_, _, bytes) = pixels(picture.handle(ROOM).expect("it was drawn"));
            assert!(bytes.chunks(4).any(|pixel| pixel[3] > 200), "nothing is written in {family}");
        }
    }

    /// It comes from another machine, and has no business with the files of this one.
    #[test]
    fn an_svg_gets_no_files_of_this_machine() {
        let path = std::env::temp_dir().join(format!("rebase-svg-{}.png", std::process::id()));
        std::fs::write(&path, png(10, 10)).expect("a file");
        let text = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><image href="{}" width="10" height="10"/></svg>"#, path.display());
        let mut picture = draw(&text).expect("a drawing");
        work(&mut picture, ROOM);
        std::fs::remove_file(&path).expect("it was there");
        let (_, _, bytes) = pixels(picture.handle(ROOM).expect("it was drawn"));
        assert!(bytes.iter().all(|byte| *byte == 0));
    }
}

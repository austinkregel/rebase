//! Files that aren't shown as text: pictures, PDFs, archives, bytes, and what Markdown says.
//! As today's Rebase shows them (`src/components/viewers/`).

use std::cell::Cell;

use iced::font::Weight;
use iced::widget::canvas::{self, Action, Canvas, Frame, Geometry};
use iced::widget::markdown::{self, Bullet, HeadingLevel, Highlight, Item, Text as Words, Uri};
use iced::widget::text::{self, LineHeight, Wrapping};
use iced::widget::{Column, center, column, container, image, responsive, rich_text, row, scrollable, sensor, space, stack};
use iced::{Alignment, Border, Color, ContentFit, Element, Event, Fill, Font, Padding, Point, Rectangle, Renderer, Size, Theme, color, mouse};

use super::middle::waiting;
use crate::app::{App, Message};
use crate::apart::Apart;
use crate::around::Around;
use crate::bar::{Bar, Moved};
use crate::input;
use crate::keeps::{Keeps, Place};
use crate::look::{self, ROUND, SMALL, Tone, Tool, Type, filled, icon, rounded};
use crate::middle::{self, Message as Change};
use crate::paint;
use crate::panes::TabId;
use crate::tabs::{Preview, Tab};
use crate::viewers::archive::{self, Archive, Inside, ROW};
use crate::viewers::bytes::{self, Bytes, letters, numbers};
use crate::viewers::markdown::anchor;
use crate::viewers::pdf::{self, Pdf};
use crate::viewers::picture::{PAD, Picture};
use crate::viewers::{Room, Said, Shows, Viewer};

/// The line with the tools, as high as that of a terminal.
const HEAD: f32 = 34.0;

fn says(id: TabId, said: Said) -> Message {
    Message::Middle(Change::Viewer(id, said))
}

/// The line over a file that is, or can be, shown as something else than text.
pub fn tools(id: TabId, tab: &Tab) -> Element<'_, Message> {
    let viewer = tab.viewer();
    if viewer.is_none() && !tab.has_preview() {
        return space().into();
    }
    let tool = |drawing, does, change| look::tool(drawing, does, Tool::Small, paint::subtle(), false, Some(Message::Middle(change)));
    let about = viewer.map(|viewer| look::badge(viewer.about(), Tone::Plain));
    let mut line = row![].push(about).push(space().width(Fill)).align_y(Alignment::Center).spacing(8);
    if let Some(Viewer { shows: Shows::Picture(picture), room: Some(room), .. }) = viewer
        && (picture.is_whole || picture.is_larger_than(room.size))
    {
        let (drawing, does) = if picture.is_whole { (icon::SMALLER, "Fit into the window") } else { (icon::LARGER, "In its own size") };
        line = line.push(tool(drawing, does, Change::Viewer(id, Said::Whole(!picture.is_whole))));
    }
    if tab.has_preview() {
        let is_preview = tab.preview.is_some();
        let (drawing, does) = if is_preview { (icon::SOURCE, "View Source (Ctrl+Shift+V)") } else { (icon::PREVIEW, "View Preview (Ctrl+Shift+V)") };
        line = line.push(tool(drawing, does, Change::Turn(id)));
    }
    column![container(line).padding([0, 12]).center_y(HEAD).width(Fill).style(filled(paint::surface())), look::line_across()].into()
}

/// What is shown in place of the text.
pub fn preview<'a>(app: &'a App, id: TabId, at: &'a Place, preview: &'a Preview) -> Element<'a, Message> {
    match preview {
        Preview::Markdown(content) => written(id, at, content.items()),
        Preview::Drawing(viewer) => body(app, id, at, viewer),
    }
}

pub fn body<'a>(app: &'a App, id: TabId, at: &'a Place, viewer: &'a Viewer) -> Element<'a, Message> {
    let nothing = || space().width(Fill).height(Fill).into();
    let content = match (&viewer.shows, viewer.room) {
        // The line above says what went wrong.
        (Shows::Loading(..), _) if viewer.error.is_some() => return nothing(),
        (Shows::Loading(..), _) => return quiet(waiting(app, app.middle.machine(id), "reading…")),
        (Shows::Archive(shown), _) => return responsive(move |size| entries(app, id, at, viewer, shown, size)).into(),
        // It has to know how much room there is first.
        (_, None) => nothing(),
        (Shows::Picture(shown), Some(room)) => picture(id, at, shown, room),
        (Shows::Pdf(shown), Some(room)) => pages(id, at, shown, room),
        (Shows::Bytes(shown), Some(_)) => rows(id, viewer.size, shown),
    };
    measured(id, app.scale(), content)
}

fn quiet<'a>(says: impl Into<String>) -> Element<'a, Message> {
    let says = look::words(says.into(), SMALL, paint::subtle()).align_x(Alignment::Center).wrapping(Wrapping::WordOrGlyph);
    center(container(says).max_width(420.0)).padding(16).into()
}

/// Tells the viewer how much room there is for what it shows.
fn measured<'a>(id: TabId, scale: f32, content: Element<'a, Message>) -> Element<'a, Message> {
    let tell = move |size| says(id, Said::Room(Room { size, scale }));
    sensor(container(content).width(Fill).height(Fill)).on_show(tell).on_resize(tell).into()
}

fn picture<'a>(id: TabId, at: &'a Place, picture: &'a Picture, room: Room) -> Element<'a, Message> {
    let Some(handle) = picture.handle(room) else {
        return if picture.is_broken() { quiet("It can't be drawn in this size.") } else { space().into() };
    };
    let shown = picture.shown(room.size);
    let drawn = image(handle.clone()).width(shown.width).height(shown.height).content_fit(ContentFit::Fill);
    let content: Element<'_, Message> = if picture.is_whole {
        // As much room as there is, or as it needs.
        let width = room.size.width.max(shown.width + 2.0 * PAD);
        let height = room.size.height.max(shown.height + 2.0 * PAD);
        let bars = scrollable::Direction::Both { vertical: look::bar(), horizontal: look::bar() };
        let content = look::scrolling(middle::scrolled(id), container(drawn).center_x(width).center_y(height));
        Keeps::new(at, content.direction(bars).width(Fill).height(Fill)).into()
    } else {
        center(drawn).into()
    };
    stack![Canvas::new(Board).width(Fill).height(Fill), content].into()
}

/// The squares that show through a picture.
struct Board;

impl<M> canvas::Program<M> for Board {
    /// With the colour that it was drawn with.
    type State = (canvas::Cache, Cell<Option<Color>>);

    fn draw(&self, (cache, drawn): &Self::State, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        const SIDE: f32 = 10.0;
        const DARK: Color = Color { a: 0.12, ..color!(0x808080) };
        let back = paint::surface();
        if drawn.replace(Some(back)) != Some(back) {
            cache.clear();
        }
        vec![cache.draw(renderer, bounds.size(), |frame| {
            frame.fill_rectangle(Point::ORIGIN, bounds.size(), back);
            for y in 0..(bounds.height / SIDE).ceil() as u32 {
                for x in (y % 2..(bounds.width / SIDE).ceil() as u32).step_by(2) {
                    frame.fill_rectangle(Point::new(x as f32 * SIDE, y as f32 * SIDE), Size::new(SIDE, SIDE), DARK);
                }
            }
        })]
    }
}

fn pages<'a>(id: TabId, at: &'a Place, pdf: &'a Pdf, room: Room) -> Element<'a, Message> {
    let pages = (0..pdf.pages.len()).map(|number| {
        let size = pdf.shown(number, room.size.width);
        let drawn: Element<'_, Message> = match pdf.page(number) {
            Some(handle) => image(handle.clone()).width(size.width).height(size.height).content_fit(ContentFit::Fill).into(),
            None => {
                let says = if pdf.is_broken(number) { "This page can't be drawn." } else { "" };
                center(look::words(says, SMALL, color!(0x555555))).width(size.width).height(size.height).into()
            }
        };
        let page = container(drawn).style(filled(Color::WHITE));
        // Those near the view are drawn before they come into it.
        sensor(page).on_show(move |_| says(id, Said::Page(number, true))).on_hide(says(id, Said::Page(number, false))).anticipate(200).into()
    });
    let pages = Column::with_children(pages).spacing(pdf::GAP).width(Fill).align_x(Alignment::Center).padding(pdf::PAD);
    let pages = Keeps::new(at, look::scrolling(middle::scrolled(id), pages).width(Fill).height(Fill));
    container(pages).style(filled(paint::surface())).into()
}

/// The rows of the bytes that are in view.
struct Rows<'a> {
    size: u64,
    bytes: &'a Bytes,
}

impl canvas::Program<Said> for Rows<'_> {
    /// What is left of a movement that was less than a row.
    type State = f32;

    fn update(&self, left: &mut f32, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<Said>> {
        /// How far one step of a wheel goes.
        const LINES: f32 = 3.0;
        let Event::Mouse(mouse::Event::WheelScrolled { delta }) = event else { return None };
        cursor.position_over(bounds)?;
        *left -= match delta {
            mouse::ScrollDelta::Lines { y, .. } => y * LINES,
            mouse::ScrollDelta::Pixels { y, .. } => y / bytes::HEIGHT,
        };
        let rows = left.trunc();
        *left -= rows;
        Some(if rows == 0.0 { Action::capture() } else { Action::publish(Said::Rows(rows as i64)).and_capture() })
    }

    fn draw(&self, _: &f32, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        const TEXT: f32 = 12.5;
        const BETWEEN: f32 = 24.0;
        let mut frame = Frame::new(renderer, bounds.size());
        let digits = format!("{:x}", self.size.saturating_sub(1)).len().max(8);
        let wide = |letters: usize| letters as f32 * TEXT * look::LETTER;
        let numbers_at = PAD + wide(digits) + BETWEEN;
        let letters_at = numbers_at + wide(3 * bytes::ROW as usize) + BETWEEN;
        for (number, (at, row)) in self.bytes.rows(self.size).enumerate() {
            let y = bytes::PAD + number as f32 * bytes::HEIGHT;
            let mut write = |content: String, x: f32, color: Color| {
                frame.fill_text(canvas::Text {
                    content,
                    position: Point::new(x, y),
                    color,
                    size: TEXT.into(),
                    line_height: LineHeight::Absolute(bytes::HEIGHT.into()),
                    font: look::FONT,
                    ..canvas::Text::default()
                });
            };
            write(format!("{at:0digits$x}"), PAD, paint::subtle());
            write(numbers(row), numbers_at, paint::fg());
            write(letters(row), letters_at, paint::muted());
        }
        vec![frame.into_geometry()]
    }
}

fn rows(id: TabId, size: u64, bytes: &Bytes) -> Element<'_, Message> {
    let rows = Element::from(Canvas::new(Rows { size, bytes }).width(Fill).height(Fill)).map(move |said| says(id, said));
    let bar = bytes.place(size).map(|(at, shown)| {
        let bar = Bar { at, shown, style: look::editor_style() }.view(move |moved| match moved {
            Moved::To(at) => says(id, Said::To(at)),
            Moved::Released => says(id, Said::Rows(0)),
        });
        container(bar).align_right(Fill)
    });
    stack![rows].push(bar).into()
}

/// What is in an archive, with what is chosen beside it.
fn entries<'a>(app: &App, id: TabId, at: &'a Place, viewer: &'a Viewer, archive: &'a Archive, size: Size) -> Element<'a, Message> {
    const SIDE: f32 = 10.0;
    const ICON: f32 = 14.0;
    const BETWEEN: f32 = 6.0;
    // Most of a narrow part is for what is chosen.
    let list_width = (size.width * 0.4).min(260.0).round();
    let has_stopped = viewer.error.is_some() || archive.broken.is_some();
    let reading = || if has_stopped { space().width(Fill).height(Fill).into() } else { quiet(waiting(app, app.middle.machine(id), "reading…")) };
    let Some(entries) = &archive.entries else { return reading() };
    let one = |number: usize| {
        let entry = &entries[number];
        let (drawing, size) = match entry.is_folder {
            true => (icon::FOLDER, String::new()),
            false => (if entry.is_picture() { icon::PICTURE } else { icon::FILE }, look::bytes(entry.size)),
        };
        let name = look::fitted_path(&entry.name, SMALL, list_width - 2.0 * SIDE - ICON - 2.0 * BETWEEN - look::width(&size, look::MICRO));
        let is_cut = name != entry.name;
        let content = row![look::icon(drawing, ICON, paint::subtle()), look::short_wide(name, SMALL, paint::fg()), look::words(size, look::MICRO, paint::subtle())];
        let is_chosen = archive.chosen == Some(number);
        let content = content.spacing(BETWEEN).align_y(Alignment::Center);
        let line = look::row_button(content, ROW, Padding::ZERO.horizontal(SIDE), is_chosen, false, says(id, Said::Choose(number)));
        if is_cut { look::hint(line, entry.name.as_str()) } else { line }
    };
    let list: Element<'_, Message> = if entries.is_empty() {
        quiet("There is nothing in it.")
    } else {
        // Only what is in view, as there can be thousands.
        let drawn = archive::in_view(entries.len(), at.get().y, size.height);
        let space = |rows: usize| space().height(rows as f32 * ROW);
        let lines = column![space(drawn.start)].extend(drawn.clone().map(one)).push(space(entries.len() - drawn.end)).width(Fill);
        Keeps::new(at, look::scrolling(middle::scrolled(id), lines).on_scroll(|_| Message::Middle(Change::Scrolled)).height(Fill)).into()
    };
    let inside: Element<'_, Message> = match (&archive.inside, viewer.room) {
        (Inside::Nothing, _) => quiet("select an entry to preview"),
        (Inside::Reading | Inside::Encoded(..), _) => reading(),
        (Inside::Says(says), _) => quiet(says.as_str()),
        (Inside::Text(document), _) => {
            let text = document.editor.view().map(move |message| Message::Middle(Change::Editor(id, message)));
            Around::new(text).without(input::is_shortcut).into()
        }
        (Inside::Picture(shown), Some(room)) => picture(id, at, shown, room),
        (Inside::Picture(_), None) => space().into(),
    };
    let list = container(list).width(list_width).height(Fill).style(filled(paint::surface()));
    let line = container(space().width(1).height(Fill)).style(filled(paint::line()));
    row![list, line, measured(id, app.scale(), Apart::new(archive.chosen, inside).into())].into()
}

/// The size of the text that Markdown is written in, and how far apart its lines are.
const TEXT: f32 = 13.0;
const LINES: f32 = 1.65;

fn settings() -> markdown::Settings {
    let style = markdown::Style {
        font: look::FONT,
        inline_code_highlight: Highlight { background: paint::hover().into(), border: Border { radius: ROUND.into(), ..Border::default() } },
        inline_code_padding: [0, 4].into(),
        inline_code_color: paint::fg(),
        inline_code_font: look::FONT,
        code_block_font: look::FONT,
        link_color: paint::accent(),
    };
    markdown::Settings {
        h1_size: (TEXT * 1.7).into(),
        h2_size: (TEXT * 1.35).into(),
        h3_size: (TEXT * 1.15).into(),
        code_size: 12.into(),
        spacing: 14.into(),
        ..markdown::Settings::with_text_size(TEXT, style)
    }
}

/// What Markdown says.
fn written<'a>(id: TabId, at: &'a Place, items: &'a [Item]) -> Element<'a, Message> {
    const WIDEST: f32 = 760.0;
    let written = Element::from(markdown::view_with(items, settings(), &Written { id })).map(move |link| Message::Middle(Change::Link(id, link)));
    let pad = Padding { top: 28.0, bottom: 64.0, left: 32.0, right: 32.0 };
    let content = container(container(written).width(Fill).max_width(WIDEST)).padding(pad).center_x(Fill);
    Keeps::new(at, look::scrolling(middle::scrolled(id), content).width(Fill).height(Fill)).into()
}

/// How Markdown is drawn.
struct Written {
    id: TabId,
}

/// The parts of a line. iced asks for a bolder face than the one that the program has, and gets
/// one of another font.
fn spans(text: &Words, settings: markdown::Settings, is_bold: bool) -> Vec<text::Span<'static, Uri>> {
    const BOLD: Font = Font { weight: Weight::Semibold, ..look::FONT };
    let font = |font: Option<Font>| font.filter(|font| !is_bold && font.weight != Weight::Bold).unwrap_or(BOLD);
    text.spans(settings.style).iter().map(|span| span.clone().font(font(span.font))).collect()
}

fn line<'a>(text: &Words, settings: markdown::Settings, size: f32) -> Element<'a, Uri> {
    rich_text(spans(text, settings, false)).size(size).line_height(LINES).on_link_click(|link| link).wrapping(Wrapping::WordOrGlyph).into()
}

impl Written {
    /// The points of a list, with what is before each.
    fn list<'a>(&self, settings: markdown::Settings, bullets: &'a [Bullet], mark: impl Fn(usize) -> String, width: f32) -> Element<'a, Uri> {
        let settings = markdown::Settings { spacing: 6.into(), ..settings };
        let lines = bullets.iter().enumerate().map(|(number, bullet)| {
            let (items, mark, width) = match bullet {
                Bullet::Point { items } => (items, mark(number), width),
                Bullet::Task { items, done } => (items, if *done { "[x]" } else { "[ ]" }.to_owned(), 3.0 * TEXT * look::LETTER),
            };
            let mark = look::words(mark, Type { size: TEXT, height: TEXT * LINES }, paint::subtle()).width(width.ceil());
            row![mark, markdown::view_with(items, settings, &Written { id: self.id })].spacing(8).into()
        });
        Column::with_children(lines).spacing(4).padding(Padding { left: 8.0, ..Padding::ZERO }).into()
    }
}

impl<'a> markdown::Viewer<'a, Uri> for Written {
    fn on_link_click(link: Uri) -> Uri {
        link
    }

    /// Only what is written about it: the picture itself would have to be read, too.
    fn image(&self, settings: markdown::Settings, link: &'a Uri, _: &'a str, about: &Words) -> Element<'a, Uri> {
        let content = row![look::icon(icon::PICTURE, 14.0, paint::subtle()), line(about, settings, SMALL.size)].spacing(6).align_y(Alignment::Center);
        let shown = container(content).padding([2, 8]).style(rounded(paint::surface(), Some(paint::line()), ROUND));
        look::hint(shown, link.as_str())
    }

    fn heading(&self, settings: markdown::Settings, level: &'a HeadingLevel, text: &'a Words, index: usize) -> Element<'a, Uri> {
        let (size, has_line) = match level {
            HeadingLevel::H1 => (settings.h1_size, true),
            HeadingLevel::H2 => (settings.h2_size, true),
            HeadingLevel::H3 => (settings.h3_size, false),
            _ => (settings.text_size, false),
        };
        let spans = spans(text, settings, true);
        let plain: String = spans.iter().map(|span| span.text.as_ref()).collect();
        let words = rich_text(spans).size(size).line_height(1.3).on_link_click(|link| link).wrapping(Wrapping::WordOrGlyph);
        let content = column![words].push(has_line.then(look::line_across)).spacing(6);
        let pad = Padding { top: if index > 0 { 10.0 } else { 0.0 }, ..Padding::ZERO };
        container(content).padding(pad).id(middle::heading(self.id, &anchor(&plain))).into()
    }

    fn paragraph(&self, settings: markdown::Settings, text: &Words) -> Element<'a, Uri> {
        line(text, settings, TEXT)
    }

    fn code_block(&self, settings: markdown::Settings, _: Option<&'a str>, code: &'a str, _: &'a [Words]) -> Element<'a, Uri> {
        let code = look::words(code.trim_end_matches('\n'), Type { size: settings.code_size.0, height: 18.0 }, paint::fg()).wrapping(Wrapping::None);
        let code = look::sideways(container(code).padding([14, 16]));
        container(code).width(Fill).style(rounded(paint::surface(), Some(paint::line()), 6.0)).into()
    }

    fn unordered_list(&self, settings: markdown::Settings, bullets: &'a [Bullet]) -> Element<'a, Uri> {
        self.list(settings, bullets, |_| "•".to_owned(), TEXT * look::LETTER)
    }

    fn ordered_list(&self, settings: markdown::Settings, start: u64, bullets: &'a [Bullet]) -> Element<'a, Uri> {
        let last = format!("{}.", start + bullets.len().saturating_sub(1) as u64);
        self.list(settings, bullets, move |number| format!("{}.", start + number as u64), last.len() as f32 * TEXT * look::LETTER)
    }

    fn quote(&self, settings: markdown::Settings, contents: &'a [Item]) -> Element<'a, Uri> {
        let content = container(markdown::view_with(contents, settings, &Written { id: self.id })).padding(Padding { left: 17.0, ..Padding::ZERO });
        // Over what is said, so that it gets as high.
        let line = container(space().width(3).height(Fill)).style(filled(paint::active()));
        stack![content, line].into()
    }

    fn rule(&self, _: markdown::Settings) -> Element<'a, Uri> {
        container(look::line_across()).padding([6, 0]).into()
    }

    fn table(&self, settings: markdown::Settings, columns: &'a [markdown::Column], rows: &'a [markdown::Row]) -> Element<'a, Uri> {
        let table = markdown::table(self, markdown::Settings { spacing: 12.into(), ..settings }, columns, rows);
        container(table).style(rounded(paint::bg(), Some(paint::line()), ROUND)).into()
    }
}

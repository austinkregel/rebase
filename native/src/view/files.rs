//! The column with the files of a server.

use iced::widget::{column, container, opaque, responsive, row, space};
use iced::{Alignment, Element, Length, Padding, Point, mouse};

use super::{HEAD, fold, note, rail, tool};
use crate::app::{App, Control, Message, NAME, PATH, ROW, TREE};
use crate::around::Around;
use crate::connection::State;
use crate::files::{Kind, Row, Tree, What};
use crate::layout::Side;
use crate::look::{self, ACCENT, BODY, FG, LINE, MICRO, MUTED, RED, SMALL, SUBTLE, Tool, YELLOW, dot, filled, icon};
use crate::paths;

/// Where the first line starts, and how much further in every folder inside another does.
const START: f32 = 8.0;
const INDENT: f32 = 14.0;
const CHEVRON: f32 = 12.0;
const ICON: f32 = 14.0;
/// Between the parts of a line.
const GAP: f32 = 3.0;

pub fn view(app: &App) -> Element<'_, Message> {
    if !app.layout.is_open(Side::Files) {
        return rail(app, Side::Files, space().into());
    }
    let head = row![part(icon::FILES), space().width(Length::Fill), fold(app, Side::Files)].align_y(Alignment::Center);
    let head = container(head).padding([0, 8]).center_y(HEAD);
    let Some(tree) = app.tree() else {
        let section = look::section("files", None, vec![]);
        return column![head, look::line_across(), section, look::line_across(), note("choose a server to see its files")].into();
    };
    let mut tools = Vec::new();
    if app.machine().is_some_and(|machine| app.is_changing(machine)) {
        tools.push(look::hint(dot(6.0, YELLOW), "Changing"));
    } else if app.is_there() && tree.is_reading() {
        tools.push(look::hint(dot(6.0, YELLOW), "Reading"));
    }
    if paths::parent(&tree.place.root).is_some() {
        tools.push(tool(app, icon::UP, "The folder above", Tool::Small, Control::Up));
    }
    if app.is_there() {
        tools.push(tool(app, icon::NEW_FILE, "New file", Tool::Small, Control::NewFile));
        tools.push(tool(app, icon::NEW_FOLDER, "New folder", Tool::Small, Control::NewFolder));
    }
    tools.push(tool(app, icon::AGAIN, "Read again", Tool::Small, Control::Refresh));
    let path = app.typed.as_deref().unwrap_or(&tree.place.root);
    let line = if app.is_no_path() { RED } else { LINE };
    let path = look::entry(PATH, "a folder, like /srv", path, BODY, [4, 6].into(), Some(line)).on_input(Message::Typed).on_submit(Message::Go);
    let is_away = app.state == State::Connected && !app.is_there();
    let notice = match app.machine().and_then(|id| app.machines.get(id)) {
        _ if !is_away => space().into(),
        Some(machine) => note(format!("{} is offline", machine.name())),
        None if app.machines.are_known() => note("This server is gone from your account."),
        None => note("getting your servers…"),
    };
    // Nothing was read before it went away, and nothing is on its way.
    let is_unknown = !app.is_there() && tree.rows().iter().all(|row| row.what == What::Reading);
    let lines: Element<'_, Message> = match tree.rows()[..] {
        _ if is_unknown => space().into(),
        // With nothing else to show, there is room for the whole sentence.
        [Row { what: What::Problem(why), .. }] => container(look::words(why, SMALL, RED)).padding([8, 10]).into(),
        _ => responsive(move |room| lines(app, tree, room.height)).into(),
    };
    // The notice has its place also when there is none: if the lines had another place in the
    // column, they would forget how far they were scrolled.
    let section = look::section("files", None, tools);
    column![head, look::line_across(), section, look::line_across(), container(path).padding(6), look::line_across(), notice, lines].into()
}

/// The part of the column that shows.
fn part<'a>(drawing: &'static [u8]) -> Element<'a, Message> {
    const LINE_HEIGHT: f32 = 2.0;
    let line = container(space().width(Length::Fill).height(LINE_HEIGHT)).style(filled(ACCENT));
    column![container(look::icon(drawing, 18.0, FG)).center(Length::Fill), line].width(22).height(HEAD).into()
}

/// The lines of the tree that show. A folder can have thousands.
fn lines<'a>(app: &'a App, tree: &'a Tree, height: f32) -> Element<'a, Message> {
    app.height.set(height);
    let rows = tree.rows();
    let count = rows.len();
    let drawn = app.drawn(count, height);
    let mut shown = column![space().height(drawn.start as f32 * ROW)];
    for row in rows.into_iter().skip(drawn.start).take(drawn.len()) {
        shown = shown.push(one(app, row));
    }
    let shown = shown.push(space().height((count - drawn.end) as f32 * ROW));
    let lines = look::scrolling(TREE, shown).on_scroll(|at| Message::Scrolled(at.absolute_offset().y)).height(Length::Fill);
    Around::new(lines).on_press(|button, at| (button == mouse::Button::Right).then_some(Message::TreeMenu(None, at))).into()
}

fn one<'a>(app: &App, row: Row<'a>) -> Element<'a, Message> {
    let start = START + row.depth as f32 * INDENT;
    let pad = Padding { left: start, right: look::BAR + GAP, ..Padding::ZERO };
    // Where the icons of the files beside it are.
    let plain = |content| container(content).padding(Padding { left: start + CHEVRON + GAP, ..pad }).center_y(ROW).clip(true).into();
    match row.what {
        What::Reading => plain(look::short("reading…", SMALL, SUBTLE)),
        What::Empty => plain(look::short("empty", SMALL, SUBTLE)),
        What::Problem(why) => plain(look::hint(look::short(why, SMALL, RED), why)),
        What::More(count) => {
            let words = look::short(format!("only the first {count}"), SMALL, YELLOW);
            plain(look::hint(words, "There is more in this folder than could be listed."))
        }
        What::Entry { path, entry, is_open, is_selected } => {
            let is_folder = entry.kind == Kind::Dir;
            let chevron: Element<'_, Message> = match (is_folder, is_open) {
                (true, true) => look::icon(icon::OPEN, CHEVRON, SUBTLE).into(),
                (true, false) => look::icon(icon::CLOSED, CHEVRON, SUBTLE).into(),
                (false, _) => space().width(CHEVRON).into(),
            };
            let drawing = if !is_folder { icon::FILE } else if is_open { icon::FOLDER_OPEN } else { icon::FOLDER };
            let color = if is_selected { FG } else { MUTED };
            let mut content = row![chevron, look::icon(drawing, ICON, SUBTLE), look::short(entry.name.as_str(), BODY, color)].spacing(GAP);
            if entry.is_link {
                content = content.push(look::hint(look::short("→", MICRO, SUBTLE), format!("A link to {}", entry.target)));
            }
            let is_focused = is_selected && app.is_focused(Control::Tree);
            let line = look::row_button(content.align_y(Alignment::Center), ROW, pad, is_selected, is_focused, Message::Entry(path.clone()));
            let top = app.top;
            let menu = move |button, at: Point| (button == mouse::Button::Right).then(|| Message::TreeMenu(Some(path.clone()), Point::new(at.x, at.y - top)));
            Around::new(line).on_press(menu).into()
        }
        What::Naming(naming) => {
            let (drawing, hint) = if naming.kind == Kind::Dir { (icon::FOLDER, "folder name") } else { (icon::FILE, "file name") };
            let line = if naming.problem.is_some() { RED } else if naming.is_asked { LINE } else { ACCENT };
            let field = look::entry(NAME, hint, &naming.typed, BODY, [1, 4].into(), Some(line)).on_input(Message::Naming).on_submit(Message::Named);
            let content = row![space().width(CHEVRON), look::icon(drawing, ICON, SUBTLE), field].spacing(GAP).align_y(Alignment::Center);
            // What is pressed in it is for the field only.
            opaque(container(content).padding(pad).center_y(ROW))
        }
    }
}

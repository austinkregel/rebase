//! The column with the files: those of a server, the projects, and the project that is open.

use iced::widget::{Row as Across, column, container, opaque, responsive, row, space};
use iced::{Alignment, Element, Length, Padding, Point, mouse};

use super::middle::waiting;
use super::{HEAD, fold, note, projects, rail, settings, tool};
use crate::app::{App, Control, Line, Message, NAME, PATH, ROW, TREE, height};
use crate::around::Around;
use crate::connection::State;
use crate::files::{Kind, Of, Row, What};
use crate::layout::{Part, Side};
use crate::look::{self, BODY, MICRO, SMALL, Tool, dot, icon};
use crate::paint;
use crate::paths;

/// Where the first line starts, and how much further in every folder inside another does.
pub const START: f32 = 8.0;
pub const INDENT: f32 = 14.0;
pub const CHEVRON: f32 = 12.0;
pub const ICON: f32 = 14.0;
/// Between the parts of a line.
pub const GAP: f32 = 3.0;

pub fn view(app: &App) -> Element<'_, Message> {
    if !app.layout.is_open(Side::Files) {
        return rail(app, Side::Files, space().into());
    }
    let parts = app.parts().map(|part| {
        let (drawing, name) = match part {
            Part::Files => (icon::FILES, "Files"),
            Part::Projects => (icon::PROJECTS, "Projects"),
            Part::Project => (icon::PROJECT, "Project"),
            Part::Settings => (icon::SETTINGS, "Settings"),
        };
        let control = Control::Part(part);
        look::part(drawing, name, HEAD, app.layout.part == part, app.is_focused(control), Message::Press(control))
    });
    let parts = Across::with_children(parts).spacing(6);
    let head = row![parts, space().width(Length::Fill), fold(app, Side::Files)].align_y(Alignment::Center);
    let head = container(head).padding([0, 8]).center_y(HEAD);
    let content = match app.layout.part {
        Part::Files => files(app),
        Part::Projects => projects::list(app),
        Part::Project => projects::one(app),
        Part::Settings => settings::view(app),
    };
    column![head, look::line_across(), content].into()
}

fn files(app: &App) -> Element<'_, Message> {
    let Some((tree, root)) = app.tree().and_then(|tree| Some((tree, tree.root()?))) else {
        let section = look::section("files", None, vec![]);
        return column![section, look::line_across(), note("choose a server to see its files")].into();
    };
    let mut tools = Vec::new();
    if app.machine().is_some_and(|machine| app.is_changing(machine)) {
        tools.push(look::hint(dot(6.0, paint::yellow()), "Changing"));
    } else if app.is_there() && tree.is_reading() {
        tools.push(look::hint(dot(6.0, paint::yellow()), "Reading"));
    }
    if paths::parent(root).is_some() {
        tools.push(tool(app, icon::UP, "The folder above", Tool::Small, Control::Up));
    }
    if app.is_there() {
        tools.push(tool(app, icon::NEW_FILE, "New file", Tool::Small, Control::NewFile));
        tools.push(tool(app, icon::NEW_FOLDER, "New folder", Tool::Small, Control::NewFolder));
    }
    tools.push(tool(app, icon::AGAIN, "Read again", Tool::Small, Control::Refresh));
    let path = app.typed.as_deref().unwrap_or(root);
    let line = if app.is_no_path() { paint::red() } else { paint::line() };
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
        [Row { what: What::Problem(why), .. }] => container(look::words(why, SMALL, paint::red())).padding([8, 10]).into(),
        _ => lines(app),
    };
    // The notice has its place also when there is none: if the lines had another place in the
    // column, they would forget how far they were scrolled.
    let section = look::section("files", None, tools);
    column![section, look::line_across(), container(path).padding(6), look::line_across(), notice, lines].into()
}

/// The lines of the column that show. A folder can have thousands.
pub fn lines(app: &App) -> Element<'_, Message> {
    responsive(move |room| {
        app.height.set(room.height);
        let lines = app.lines();
        let drawn = app.drawn(&lines, room.height);
        let (above, below) = (height(&lines[..drawn.start]), height(&lines[drawn.end..]));
        let mut shown = column![space().height(above)];
        for line in lines.into_iter().skip(drawn.start).take(drawn.len()) {
            shown = shown.push(match line {
                Line::File(of, row) => one(app, of, row),
                other => projects::line(app, other),
            });
        }
        let lines = look::scrolling(TREE, shown.push(space().height(below)));
        let lines = lines.on_scroll(|at| Message::Scrolled(at.absolute_offset().y)).height(Length::Fill);
        Around::new(lines).on_press(|button, at| (button == mouse::Button::Right).then_some(Message::TreeMenu(None, at))).into()
    })
    .into()
}

/// What shows that something can be opened, or is open.
pub fn chevron<'a>(is_open: bool) -> Element<'a, Message> {
    look::icon(if is_open { icon::OPEN } else { icon::CLOSED }, CHEVRON, paint::subtle()).into()
}

fn one<'a>(app: &App, of: &Of, row: Row<'a>) -> Element<'a, Message> {
    // In the list a project's folders are in the project.
    let depth = row.depth + usize::from(app.layout.part == Part::Projects);
    let start = START + depth as f32 * INDENT;
    let pad = Padding { left: start, right: look::BAR + GAP, ..Padding::ZERO };
    // Where the icons of the files beside it are.
    let plain = |content| container(content).padding(Padding { left: start + CHEVRON + GAP, ..pad }).center_y(ROW).clip(true).into();
    // A line that can be pressed.
    let pressed = |content: Across<'a, Message>, path: String, is_selected| {
        let is_focused = is_selected && app.is_focused(Control::Tree);
        let content = content.spacing(GAP).align_y(Alignment::Center);
        let line = look::row_button(content, ROW, pad, is_selected, is_focused, Message::Entry(of.clone(), path.clone()));
        let (top, of) = (app.top, of.clone());
        let menu = move |button, at: Point| (button == mouse::Button::Right).then(|| Message::TreeMenu(Some((of.clone(), path.clone())), Point::new(at.x, at.y - top)));
        Around::new(line).on_press(menu)
    };
    match row.what {
        What::Reading => {
            let machine = app.machine_of(of).unwrap_or_default();
            plain(look::short(waiting(app, machine, "reading…"), SMALL, paint::subtle()))
        }
        What::Folder { path, is_open, is_selected } => {
            let drawing = if is_open { icon::FOLDER_OPEN } else { icon::FOLDER };
            let content = row![chevron(is_open), look::icon(drawing, ICON, paint::subtle()), look::short(paths::name(path), BODY, paint::fg())];
            look::hint(pressed(content, path.to_owned(), is_selected), path)
        }
        What::Empty => plain(look::short("empty", SMALL, paint::subtle())),
        What::Problem(why) => plain(look::hint(look::short(why, SMALL, paint::red()), why)),
        What::More(count) => {
            let words = look::short(format!("only the first {count}"), SMALL, paint::yellow());
            plain(look::hint(words, "There is more in this folder than could be listed."))
        }
        What::Entry { path, entry, is_open, is_selected } => {
            let is_folder = entry.kind == Kind::Dir;
            let chevron = if is_folder { chevron(is_open) } else { space().width(CHEVRON).into() };
            let drawing = if !is_folder { icon::FILE } else if is_open { icon::FOLDER_OPEN } else { icon::FOLDER };
            let color = if is_selected { paint::fg() } else { paint::muted() };
            let mut content = row![chevron, look::icon(drawing, ICON, paint::subtle()), look::short(entry.name.as_str(), BODY, color)];
            if entry.is_link {
                content = content.push(look::hint(look::short("→", MICRO, paint::subtle()), format!("A link to {}", entry.target)));
            }
            pressed(content, path, is_selected).into()
        }
        What::Naming(naming) => {
            let (drawing, hint) = if naming.kind == Kind::Dir { (icon::FOLDER, "folder name") } else { (icon::FILE, "file name") };
            let line = if naming.problem.is_some() { paint::red() } else if naming.is_asked { paint::line() } else { paint::accent() };
            let field = look::entry(NAME, hint, &naming.typed, BODY, [1, 4].into(), Some(line)).on_input(Message::Naming).on_submit(Message::Named);
            let content = row![space().width(CHEVRON), look::icon(drawing, ICON, paint::subtle()), field].spacing(GAP).align_y(Alignment::Center);
            // What is pressed in it is for the field only.
            opaque(container(content).padding(pad).center_y(ROW))
        }
    }
}

//! The projects in the column with the files: their list, and the one that is open.

use iced::widget::{column, container, opaque, row, space, text::Wrapping};
use iced::{Alignment, Element, Length, Padding, Point, mouse};

use super::files::{CHEVRON, GAP, ICON, INDENT, START, chevron, lines};
use super::machines;
use super::{note, status, tool};
use crate::app::{App, Control, Edit, FOLDER, Line, Message, PROJECT, ROW};
use crate::around::Around;
use crate::front::Action;
use crate::look::{self, BODY, SMALL, Tone, Tool, dot, icon};
use crate::paint;
use crate::projects::{Does, Project};

const NAME: &str = "project name";
const PATH: &str = "a folder, like /srv";

/// All of them.
pub fn list(app: &App) -> Element<'_, Message> {
    let new = app.machine().map(|_| Message::Press(Control::NewProject));
    let does = if new.is_some() { "New project" } else { "Choose a server to make a project on it" };
    let add = look::tool(icon::ADD, does, Tool::Small, paint::subtle(), app.is_focused(Control::NewProject), new);
    let form = app.new_project().map_or_else(|| space().into(), |(edit, machine)| form(app, edit, machine));
    let lines = if app.projects.all().is_empty() { note("No projects yet. Find a folder in Files, and make one from it there.") } else { lines(app) };
    column![look::section("projects", None, vec![add]), look::line_across(), form, lines].into()
}

/// The fields for a new one.
fn form<'a>(app: &App, edit: &'a Edit, machine: &'a str) -> Element<'a, Message> {
    let field = |id, hint, value: &str| look::entry(id, hint, value, BODY, [4, 8].into(), Some(paint::line())).on_submit(Message::ProjectTyped);
    let (says, color) = match &edit.problem {
        Some(why) => (why.as_str(), paint::red()),
        None => (machine, paint::subtle()),
    };
    let answers = row![
        look::main_push("Save", paint::accent(), app.is_focused(Control::SaveProject), Message::Press(Control::SaveProject)),
        look::push("Cancel", app.is_focused(Control::CancelProject), Message::Press(Control::CancelProject)),
    ];
    let content = column![
        field(PROJECT, NAME, &edit.name).on_input(Message::ProjectName),
        field(FOLDER, PATH, &edit.folder).on_input(Message::ProjectFolder),
        look::words(says, SMALL, color).wrapping(Wrapping::WordOrGlyph),
        answers.spacing(8),
    ];
    column![container(content.spacing(8)).padding(12), look::line_across()].into()
}

/// A line of the list that isn't a file.
pub fn line<'a>(app: &'a App, line: Line<'a>) -> Element<'a, Message> {
    let height = line.height();
    let within = START + INDENT;
    let pad = Padding { left: within, right: look::BAR + GAP, ..Padding::ZERO };
    // Where the icons of the folders are.
    let beside = Padding { left: within + CHEVRON + GAP, ..pad };
    match line {
        Line::Project { project, is_unfolded, is_chosen, typed } => self::project(app, project, is_unfolded, is_chosen, typed, height),
        Line::Adding(typed) => {
            let has_problem = app.edit.as_ref().is_some_and(|edit| edit.problem.is_some());
            let field = name_field(FOLDER, PATH, typed, has_problem).on_input(Message::ProjectFolder);
            let content = row![space().width(CHEVRON), look::icon(icon::FOLDER, ICON, paint::subtle()), field].spacing(GAP).align_y(Alignment::Center);
            opaque(container(content).padding(pad).center_y(ROW))
        }
        Line::Problem(why) => container(look::hint(look::short(why, SMALL, paint::red()), why)).padding(beside).center_y(ROW).clip(true).into(),
        Line::NoFolders(id) => {
            let says = row![look::short("no folders —", BODY, paint::subtle()), look::short("add one", BODY, paint::accent())].spacing(6);
            let add = Message::Choose(Action::Project(Does::AddFolder(id.to_owned())));
            look::row_button(says, ROW, beside, false, false, add)
        }
        Line::File(..) => unreachable!("files.rs draws those"),
    }
}

/// A field in the place of a name. It is taken with Enter.
fn name_field<'a>(id: &'static str, hint: &str, typed: &str, has_problem: bool) -> iced::widget::text_input::TextInput<'a, Message> {
    look::entry(id, hint, typed, BODY, [1, 4].into(), Some(if has_problem { paint::red() } else { paint::accent() })).on_submit(Message::ProjectTyped)
}

fn project<'a>(app: &'a App, project: &'a Project, is_unfolded: bool, is_chosen: bool, typed: Option<&'a str>, height: f32) -> Element<'a, Message> {
    let machine = app.machines.get(&project.machine);
    let folder = look::icon(if is_unfolded { icon::FOLDER_OPEN } else { icon::FOLDER }, ICON, paint::subtle());
    let name: Element<'_, Message> = match typed {
        Some(typed) => name_field(PROJECT, NAME, typed, false).on_input(Message::ProjectName).into(),
        None => look::short_wide(project.name.as_str(), BODY, paint::fg()),
    };
    let count = project.folders.len();
    let place = format!("{} · {count} folder{}", machine.map_or(project.machine.as_str(), |it| it.name()), if count == 1 { "" } else { "s" });
    let is_offline = app.machines.are_known() && !machine.is_some_and(|it| it.connected);
    let name = row![name].push(is_offline.then(|| look::badge("OFFLINE", Tone::Plain))).spacing(4).align_y(Alignment::Center);
    let about = column![name, look::short(place, SMALL, paint::subtle())].width(Length::Fill);
    let mut content = row![space().width(CHEVRON), folder, about].spacing(GAP).align_y(Alignment::Center);
    if app.middle.count(&project.id).0 > 0 {
        content = content.push(look::hint(dot(6.0, paint::yellow()), "It has changes that aren't saved"));
    }
    let pad = Padding { left: START, right: look::BAR + GAP, ..Padding::ZERO };
    let back = if is_chosen { paint::active() } else { iced::Color::TRANSPARENT };
    if typed.is_some() {
        return opaque(container(content).padding(pad).width(Length::Fill).center_y(height).style(look::filled(back)));
    }
    let is_focused = is_chosen && app.is_focused(Control::Tree);
    let line = look::row_button(content, height, pad, is_chosen, is_focused, Message::Project(project.id.clone()));
    let line = look::hint(line, if count == 0 { project.name.clone() } else { project.folders.join("\n") });
    // It is over the line, which does something else.
    let fold = iced::widget::button(container(chevron(is_unfolded)).center(Length::Fill)).padding(0).width(START + CHEVRON + GAP).height(height);
    let fold = fold.style(|_, _| iced::widget::button::Style::default()).on_press(Message::Unfold(project.id.clone()));
    let top = app.top;
    Around::new(iced::widget::stack![line, fold])
        .on_press(move |button, at: Point| (button == mouse::Button::Right).then(|| Message::ProjectMenu(project.id.clone(), Point::new(at.x, at.y - top))))
        .into()
}

/// The one that the window is for.
pub fn one(app: &App) -> Element<'_, Message> {
    let Some(project) = app.open_one() else { return space().into() };
    let leave = tool(app, icon::CLOSE, "Leave the project", Tool::Small, Control::LeaveProject);
    let section = look::section("project", None, vec![leave]);
    let name: Element<'_, Message> = match app.typed_name() {
        Some(typed) => row![name_field(PROJECT, NAME, typed, false).on_input(Message::ProjectName)].into(),
        None => {
            let rename = tool(app, icon::EDIT, "Rename", Tool::Bare, Control::RenameProject);
            row![look::short_wide(project.name.as_str(), BODY, paint::fg()), rename].align_y(Alignment::Center).into()
        }
    };
    const NAME_HEIGHT: f32 = 22.0;
    let name = row![look::words("◆", BODY, paint::accent()), name].spacing(6).align_y(Alignment::Center);
    let about = column![container(name).center_y(NAME_HEIGHT), machines::in_short(app, &project.machine)].push(git(app)).spacing(4);
    let about = container(about).padding([8, 12]).width(Length::Fill);
    column![section, look::line_across(), about, look::line_across(), lines(app)].into()
}

/// What git says about its first folder. If it doesn't say, the reason.
fn git(app: &App) -> Option<Element<'_, Message>> {
    let says: Element<'_, Message> = match app.git.said()? {
        Ok(None) => return None,
        Ok(Some(it)) => row![look::short(it.name(), SMALL, paint::subtle())].push(status::changed(it, SMALL)).spacing(6).into(),
        Err(why) => look::words(format!("No state from git: {why}"), SMALL, paint::subtle()).wrapping(Wrapping::WordOrGlyph).into(),
    };
    Some(row![look::icon(icon::BRANCH, 12.0, paint::subtle()), says].spacing(4).into())
}

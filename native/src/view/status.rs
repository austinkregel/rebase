//! The line at the bottom: the connection, the server, what is open, and the way Home.

use iced::widget::{button, container, row, text::{IntoFragment, Wrapping}};
use iced::{Alignment, Border, Element, Length};
use sunday_kit::widgets::ring;

use super::terminal;
use crate::app::{App, Control, Message};
use crate::connection::State;
use crate::files::Tree;
use crate::git::Status;
use crate::look::{self, BODY, ROUND, Tool, dot, filled, icon};
use crate::paint;

pub const HEIGHT: f32 = 29.0;
/// The longest name of a project or a branch.
const WIDEST: f32 = 180.0;

pub fn view(app: &App) -> Element<'_, Message> {
    let (color, says) = match &app.state {
        State::Connecting => (paint::yellow(), "connecting"),
        State::Connected => (paint::green(), "open"),
        State::Lost(_) => (paint::yellow(), "reconnecting"),
        State::SignedOut => (paint::red(), "signed out"),
    };
    let state = row![dot(7.0, color), look::words(says, BODY, color)].spacing(7).align_y(Alignment::Center);
    let mut line = row![].push(app.open_one().map(|project| project_button(app, &project.name)));
    line = line.push(state).push(look::short(app.access.server.host(), BODY, paint::subtle()));
    if let Some(machine) = app.machine().and_then(|id| app.machines.get(id)) {
        line = line.push(look::short(machine.name(), BODY, paint::subtle()));
        if let Some(milliseconds) = machine.round_trip.filter(|_| machine.connected && app.state == State::Connected) {
            line = line.push(look::short(format!("ping {milliseconds}ms"), BODY, paint::subtle()));
        }
    }
    line = line.push(git(app));
    let shown = match (app.middle.shown(), app.middle.shown_terminal()) {
        (Some((_, tab)), _) => Some(tab.path.clone()),
        (_, Some((_, it))) => Some(terminal::place(app, it)),
        (None, None) => app.tree().and_then(Tree::selected_path).map(str::to_owned),
    };
    let (says, color) = if app.is_no_path() {
        ("A path starts at the top, like /srv or C:\\Users".to_owned(), paint::red())
    } else {
        (shown.unwrap_or_default(), paint::subtle())
    };
    line = line.push(container(look::hint(look::short(says.clone(), BODY, color), says)).align_right(Length::Fill).clip(true));
    let unsaved = app.middle.unsaved().count();
    if unsaved > 0 {
        line = line.push(look::words(format!("{unsaved} unsaved"), BODY, paint::yellow()));
    }
    let home = look::tool(icon::HOME, "Home", Tool::Medium, paint::accent(), app.is_focused(Control::Home), Some(Message::Press(Control::Home)));
    let new = app.is_there().then_some(Message::Press(Control::NewTerminal));
    let terminal = look::tool(icon::NEW_TERMINAL, "New terminal (Ctrl+`)", Tool::Medium, paint::subtle(), app.is_focused(Control::NewTerminal), new);
    let line = line.push(terminal).push(super::notifications::bell(app)).push(home).spacing(12).align_y(Alignment::Center);
    container(line).padding([0, 10]).center_y(HEIGHT).width(Length::Fill).clip(true).style(filled(paint::surface())).into()
}

/// Says that the window is for one project, and is the way out.
fn project_button<'a>(app: &App, name: &str) -> Element<'a, Message> {
    let name = look::fitted(&format!("◆ {name}"), BODY, WIDEST);
    press(app, look::words(name, BODY, paint::accent()).wrapping(Wrapping::None), "Leave the project", Control::Project)
}

/// The branch of the folder that the window is about, and how many files are changed there. If
/// git doesn't say, the hint says why. Nothing if it isn't a repository.
fn git(app: &App) -> Option<Element<'_, Message>> {
    let drawing = look::icon(icon::BRANCH, 14.0, paint::subtle());
    Some(match app.git.said()? {
        Ok(None) => return None,
        Ok(Some(status)) => {
            let name = look::words(look::fitted(status.name(), BODY, WIDEST), BODY, paint::subtle()).wrapping(Wrapping::None);
            let content = row![drawing, name].push(changed(status, BODY)).spacing(5).align_y(Alignment::Center);
            let says = status.branch.as_ref().map_or_else(|| "A commit is checked out, and not a branch".into(), |branch| format!("On the branch {branch}"));
            press(app, content, format!("{says}. Press to ask git again"), Control::Git)
        }
        Err(why) => press(app, drawing, format!("No state from git: {why}. Press to ask again"), Control::Git),
    })
}

/// How many files git has something to say about, if there are any.
pub fn changed<'a>(status: &Status, style: look::Type) -> Option<Element<'a, Message>> {
    (status.changed > 0).then(|| look::words(format!("{} changed", status.changed), style, paint::yellow()).wrapping(Wrapping::None).into())
}

/// Something in the line that can be pressed.
fn press<'a>(app: &App, content: impl Into<Element<'a, Message>>, says: impl IntoFragment<'a>, control: Control) -> Element<'a, Message> {
    let pressed = button(content).padding([2, 4]).on_press(Message::Press(control)).style(|_, status| button::Style {
        background: (status == button::Status::Hovered).then_some(paint::hover().into()),
        border: Border { radius: ROUND.into(), ..Border::default() },
        ..button::Style::default()
    });
    look::hint(ring(pressed, ROUND.into(), false, app.is_focused(control).then_some(paint::accent())), says)
}

//! The line at the bottom: the connection, the server, what is open, and the way Home.

use iced::widget::{button, container, row, text::Wrapping};
use iced::{Alignment, Border, Element, Length};
use sunday_kit::widgets::ring;

use super::terminal;
use crate::app::{App, Control, Message};
use crate::connection::State;
use crate::files::Tree;
use crate::look::{self, ACCENT, BODY, GREEN, HOVER, RED, ROUND, SUBTLE, SURFACE, Tool, YELLOW, dot, filled, icon};

const HEIGHT: f32 = 29.0;

pub fn view(app: &App) -> Element<'_, Message> {
    let (color, says) = match &app.state {
        State::Connecting => (YELLOW, "connecting"),
        State::Connected => (GREEN, "open"),
        State::Lost(_) => (YELLOW, "reconnecting"),
        State::SignedOut => (RED, "signed out"),
    };
    let state = row![dot(7.0, color), look::words(says, BODY, color)].spacing(7).align_y(Alignment::Center);
    let mut line = row![].push(app.open_one().map(|project| project_button(app, &project.name)));
    line = line.push(state).push(look::short(app.access.server.host(), BODY, SUBTLE));
    if let Some(machine) = app.machine().and_then(|id| app.machines.get(id)) {
        line = line.push(look::short(machine.name(), BODY, SUBTLE));
        if let Some(milliseconds) = machine.round_trip.filter(|_| machine.connected && app.state == State::Connected) {
            line = line.push(look::short(format!("ping {milliseconds}ms"), BODY, SUBTLE));
        }
    }
    let shown = match (app.middle.shown(), app.middle.shown_terminal()) {
        (Some((_, tab)), _) => Some(tab.path.clone()),
        (_, Some((_, it))) => Some(terminal::place(app, it)),
        (None, None) => app.tree().and_then(Tree::selected_path).map(str::to_owned),
    };
    let (says, color) = match &app.problem {
        Some(problem) => (problem.clone(), RED),
        None => (shown.unwrap_or_default(), SUBTLE),
    };
    line = line.push(container(look::hint(look::short(says.clone(), BODY, color), says)).align_right(Length::Fill).clip(true));
    let unsaved = app.middle.unsaved().count();
    if unsaved > 0 {
        line = line.push(look::words(format!("{unsaved} unsaved"), BODY, YELLOW));
    }
    let home = look::tool(icon::HOME, "Home", Tool::Medium, ACCENT, app.is_focused(Control::Home), Some(Message::Press(Control::Home)));
    let new = app.is_there().then_some(Message::Press(Control::NewTerminal));
    let terminal = look::tool(icon::NEW_TERMINAL, "New terminal (Ctrl+`)", Tool::Medium, SUBTLE, app.is_focused(Control::NewTerminal), new);
    let line = line.push(terminal).push(home).spacing(12).align_y(Alignment::Center);
    container(line).padding([0, 10]).center_y(HEIGHT).width(Length::Fill).clip(true).style(filled(SURFACE)).into()
}

/// Says that the window is for one project, and is the way out.
fn project_button<'a>(app: &App, name: &str) -> Element<'a, Message> {
    const WIDEST: f32 = 180.0;
    let name = look::fitted(&format!("◆ {name}"), BODY, WIDEST);
    let control = button(look::words(name, BODY, ACCENT).wrapping(Wrapping::None)).padding([2, 4]).on_press(Message::Press(Control::Project)).style(|_, status| button::Style {
        background: (status == button::Status::Hovered).then_some(HOVER.into()),
        border: Border { radius: ROUND.into(), ..Border::default() },
        ..button::Style::default()
    });
    look::hint(ring(control, ROUND.into(), false, app.is_focused(Control::Project).then_some(ACCENT)), "Leave the project")
}

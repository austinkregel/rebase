//! The window: three columns around the middle, and a line at the bottom.

mod battery;
mod files;
mod front;
mod machines;
mod middle;
mod notifications;
mod palette;
mod projects;
mod settings;
mod status;
mod terminal;
mod tools;
mod viewers;

use iced::widget::{column, container, mouse_area, opaque, responsive, row, space, stack};
use iced::{Element, Length, mouse};

use crate::app::{App, Control, Message};
use crate::layout::{EDGE, RAIL, Side};
use crate::look::{self, SMALL, Tool, filled, icon};
use crate::paint;

/// The first line of every column.
const HEAD: f32 = 36.0;
/// How far beside the line between two columns it can still be taken hold of.
const REACH: f32 = 3.0;

pub fn view(app: &App) -> Element<'_, Message> {
    let body = responsive(move |window| body(app, window.width));
    let window = container(column![body, look::line_across(), status::view(app)]).style(filled(paint::bg()));
    stack![window, notifications::showing(app), front::view(app)].extend(battery::notice(app)).into()
}

fn body(app: &App, window: f32) -> Element<'_, Message> {
    let width = |side| app.layout.width(side, window);
    let side = |side, content| container(content).width(width(side)).height(Length::Fill).clip(true).style(filled(paint::surface()));
    let edge = |side| {
        let is_held = app.dragging == Some(side) || (app.dragging.is_none() && app.over == Some(side));
        container(space().width(EDGE).height(Length::Fill)).style(filled(if is_held { paint::accent() } else { paint::line() }))
    };
    let columns = row![
        side(Side::Machines, machines::view(app)),
        edge(Side::Machines),
        side(Side::Files, files::view(app)),
        edge(Side::Files),
        container(middle::view(app)).width(Length::Fill).height(Length::Fill).clip(true),
        edge(Side::Tools),
        side(Side::Tools, tools::view(app)),
    ];
    // While an edge is dragged, the pointer is for nothing else. There is always something
    // here: if the columns had another place in the window, they would forget how far they
    // were scrolled.
    let over: Element<'_, Message> = match app.dragging {
        Some(_) => opaque(
            mouse_area(space().width(Length::Fill).height(Length::Fill))
                .on_move(move |at| Message::Drag { pointer: at.x, window })
                .on_release(Message::LetGo)
                .interaction(mouse::Interaction::ResizingHorizontally),
        ),
        None => row![
            space().width(width(Side::Machines) - REACH),
            handle(app, Side::Machines),
            space().width(width(Side::Files) - 2.0 * REACH),
            handle(app, Side::Files),
            space().width(Length::Fill),
            handle(app, Side::Tools),
            space().width(width(Side::Tools) - REACH),
        ]
        .into(),
    };
    stack![columns, over].into()
}

/// Where the line beside a column is taken hold of. Beside a folded one it can't be.
fn handle(app: &App, side: Side) -> Element<'_, Message> {
    let place = space().width(EDGE + 2.0 * REACH).height(Length::Fill);
    if !app.layout.is_open(side) {
        return place.into();
    }
    mouse_area(place)
        .on_press(Message::Grab(side))
        .on_enter(Message::Over(side, true))
        .on_exit(Message::Over(side, false))
        .interaction(mouse::Interaction::ResizingHorizontally)
        .into()
}

fn tool<'a>(app: &App, drawing: &'static [u8], does: &'a str, size: Tool, control: Control) -> Element<'a, Message> {
    look::tool(drawing, does, size, paint::subtle(), app.is_focused(control), Some(Message::Press(control)))
}

/// The button that folds a column, or opens it again. It points to where the column goes.
fn fold(app: &App, side: Side) -> Element<'_, Message> {
    let is_open = app.layout.is_open(side);
    let (does, drawing) = match (is_open, side == Side::Tools) {
        (true, false) => ("Fold", icon::FOLD_LEFT),
        (true, true) => ("Fold", icon::FOLD_RIGHT),
        (false, false) => (name(side), icon::FOLD_RIGHT),
        (false, true) => (name(side), icon::FOLD_LEFT),
    };
    tool(app, drawing, does, Tool::Bare, Control::Fold(side))
}

fn name(side: Side) -> &'static str {
    match side {
        Side::Machines => "Servers",
        Side::Files => "Files",
        Side::Tools => "Tools",
    }
}

/// A folded column: the button that opens it again, and what is worth showing of it.
fn rail<'a>(app: &'a App, side: Side, rest: Element<'a, Message>) -> Element<'a, Message> {
    column![container(fold(app, side)).center_x(RAIL).center_y(HEAD), rest].width(RAIL).into()
}

/// A sentence where a list would be.
fn note<'a>(says: impl iced::widget::text::IntoFragment<'a>) -> Element<'a, Message> {
    container(look::words(says, SMALL, paint::subtle())).padding([8, 10]).into()
}

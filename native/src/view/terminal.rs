//! A terminal in its tab: a line with what can be done with it, and the screen below.

use iced::widget::{Column, center, column, container, row, space, stack};
use iced::{Alignment, Color, Element, Length, Padding, Point};
use sunday_kit::terminal::{Found, Screen, Scrolled, Size, State};

use crate::app::{App, Control, FIND, Message};
use crate::bar::Bar;
use crate::input;
use crate::front::Action;
use crate::look::{self, BODY, MICRO, SMALL, Tone, Tool, dot, filled, icon};
use crate::middle::{Finding, Message as Change};
use crate::paint;
use crate::panes::TabId;
use crate::terminals::Terminal;

/// What the widget says. It doesn't know which tab it is in.
#[derive(Debug, Clone)]
enum Said {
    Typed(String),
    Sized(Size),
    Scrolled,
    Menu(Point),
}

/// The line with the tools.
const HEAD: f32 = 34.0;

/// The colour that says how it is.
pub fn color(terminal: &Terminal) -> Color {
    match terminal.state {
        State::Connected => paint::green(),
        State::Connecting | State::Reconnecting { .. } | State::SignedOut { .. } => paint::yellow(),
        State::Ended { .. } | State::Finished => paint::red(),
    }
}

/// Who is signed in where.
pub fn place(app: &App, terminal: &Terminal) -> String {
    let machine = app.machines.get(&terminal.machine).map_or(terminal.machine.as_str(), |it| it.name());
    format!("{} on {machine}", terminal.user)
}

/// The line over the notice and the screen.
pub fn tools<'a>(app: &App, id: TabId, terminal: &Terminal) -> Element<'a, Message> {
    let tool = |drawing, does, change| look::tool(drawing, does, Tool::Small, paint::subtle(), false, Some(Message::Middle(change)));
    let mut line = row![dot(6.0, color(terminal)), look::badge(place(app, terminal), Tone::Plain), space().width(Length::Fill)].align_y(Alignment::Center);
    if let Some(screen) = terminal.screen() {
        if screen.scrolled().below > 0 {
            line = line.push(tool(icon::BOTTOM, "To the end", Change::ToBottom(id)));
        }
        line = line.push(tool(icon::SEARCH, "Find (Ctrl+Shift+F)", Change::Find(id)));
        if !terminal.has_ended() {
            line = line.push(tool(icon::CLEAR, "Clear (Ctrl+Shift+K)", Change::Clear(id)));
        }
    }
    column![container(line.spacing(8)).padding([0, 12]).center_y(HEAD).width(Length::Fill).style(filled(paint::surface())), look::line_across()].into()
}

pub fn screen<'a>(app: &'a App, id: TabId, terminal: &'a Terminal) -> Element<'a, Message> {
    let Some(shared) = terminal.screen() else {
        return center(look::words(super::middle::waiting(app, &terminal.machine, "connecting…"), SMALL, paint::subtle())).into();
    };
    let screen = Screen {
        terminal: shared,
        scale: app.scale(),
        flash: terminal.flash,
        focused: app.middle.has_keyboard(id),
        // A press anywhere in a part gives it the keyboard.
        on_focus: None,
        reserved: Some(input::is_kept_from_terminals),
        on_scroll: Some(Said::Scrolled),
        on_menu: Some(Said::Menu),
        on_type: Said::Typed,
        on_size: Said::Sized,
    };
    let screen = Element::from(screen).map(move |said| {
        Message::Middle(match said {
            Said::Typed(text) => Change::Typed(id, text),
            Said::Sized(size) => Change::Sized(id, size),
            Said::Scrolled => Change::Scrolled,
            Said::Menu(at) => Change::TerminalMenu(id, at),
        })
    });
    let Scrolled { above, below, shown } = shared.scrolled();
    let all = (above + below + shown) as f64;
    let bar: Element<'_, Message> = if above + below > 0 {
        let bar = Bar { at: above as f64 / (above + below) as f64, shown: shown as f64 / all, style: look::editor_style() };
        bar.view(move |moved| Message::Middle(Change::Bar(id, moved)))
    } else {
        space().into()
    };
    let finding = app.middle.finding.as_ref().filter(|it| it.tab == id);
    let find: Element<'_, Message> = match finding {
        Some(finding) => container(find(finding, shared.found())).align_right(Length::Fill).padding(Padding { top: 6.0, right: 18.0, ..Padding::ZERO }).into(),
        None => space().into(),
    };
    stack![screen, container(bar).align_right(Length::Fill), find].into()
}

/// The field for what is looked for, over the screen.
fn find<'a>(finding: &Finding, found: Found) -> Element<'a, Message> {
    let tool = |drawing, does, change| look::tool(drawing, does, Tool::Small, paint::subtle(), false, Some(Message::Middle(change)));
    let field = look::entry(FIND, "Find", &finding.words, BODY, [2, 4].into(), None)
        .width(152)
        .on_input(|words| Message::Middle(Change::Finding(words)))
        .on_submit(Message::Middle(Change::FindNext { back: true }));
    let mut line = row![look::icon(icon::SEARCH, 14.0, paint::subtle()), field].spacing(4).align_y(Alignment::Center);
    if !finding.words.is_empty() {
        let (says, color) = if found.count == 0 { ("No results".to_owned(), paint::red()) } else { (format!("{} of {}", found.at, found.count), paint::subtle()) };
        line = line.push(look::words(says, MICRO, color));
    }
    let line = line
        .push(look::toggle("Aa", "Match case", finding.is_exact, Message::Middle(Change::FindExactly(!finding.is_exact))))
        .push(tool(icon::PREVIOUS, "Previous match (Enter, ↑)", Change::FindNext { back: true }))
        .push(tool(icon::OPEN, "Next match (↓)", Change::FindNext { back: false }))
        .push(tool(icon::CLOSE, "Close (Esc)", Change::FindNoMore));
    container(line).padding([4, 8]).style(look::floating).into()
}

/// The terminals that are open, for the column on the right.
pub fn list(app: &App) -> Element<'_, Message> {
    const ROW: f32 = 28.0;
    let is_there = app.is_there();
    let new = || Message::Press(Control::NewTerminal);
    let add = look::tool(icon::ADD, "New terminal (Ctrl+`)", Tool::Small, paint::subtle(), app.is_focused(Control::NewTerminal), is_there.then(new));
    let mut lines = Column::new();
    for (id, terminal) in app.middle.terminals() {
        let machine = app.machines.get(&terminal.machine).map_or(terminal.machine.as_str(), |it| it.name());
        let content = row![
            dot(6.0, color(terminal)),
            look::short_wide(app.middle.name(id), BODY, paint::fg()),
            container(look::short(machine, SMALL, paint::subtle())).max_width(80),
            look::plain_tool(icon::CLOSE, Tool::Bare, paint::subtle(), false, Some(Message::Middle(Change::Close(id)))),
        ];
        let is_shown = app.middle.panes.shown() == Some(id);
        let pad = Padding { left: 12.0, right: 8.0, ..Padding::ZERO };
        lines = lines.push(look::row_button(content.spacing(6).align_y(Alignment::Center), ROW, pad, is_shown, false, Message::Choose(Action::Show(id))));
    }
    if app.middle.terminals().next().is_none() {
        lines = lines.push(super::note(if is_there { "No terminals open." } else { "No terminals open. Choose a server that is there to open one." }));
    }
    column![look::section("terminals", None, vec![add]), look::line_across(), look::scrolling("terminals", lines)].into()
}

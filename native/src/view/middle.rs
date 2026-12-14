//! The middle: the open files and terminals in tabs, in parts beside and below each other.

use iced::widget::pane_grid::{self, PaneGrid};
use iced::widget::text::Wrapping;
use iced::widget::{Column, Row, center, column, container, hover, mouse_area, opaque, pin, responsive, row, space, stack};
use iced::{Alignment, Color, Element, Length, Padding, Size, mouse};

use crate::app::{App, Control, Message};
use crate::apart::Apart;
use crate::around::Around;
use crate::bar::Bar;
use crate::connection::State;
use crate::document::Position;
use crate::files::{Entry, Kind, Tree};
use crate::look::{self, BODY, NAME, SMALL, Tool, dot, filled, icon};
use crate::middle::{AFTER, BEFORE, BETWEEN, CROSS, Content, Message as Change};
use crate::paint;
use crate::panes::{GAP, Group, LEAST, MORE, Pane, STRIP, TabId};
use crate::tabs::{self, Tab};
use super::{terminal, viewers};
use crate::{input, middle};

const WIDEST: f32 = 420.0;
/// How far beside the line between two parts it can still be taken hold of.
const REACH: f32 = 3.0;

pub fn view(app: &App) -> Element<'_, Message> {
    let banner = match &app.state {
        State::SignedOut => {
            let home = look::push("Go to Home", app.is_focused(Control::SignIn), Message::Press(Control::SignIn));
            look::banner("You're signed out. Sign in on Home, then come back here.", paint::yellow(), vec![home])
        }
        State::Lost(why) => {
            let says = format!("Can't reach {}: {why}. Rebase keeps trying.", app.access.server.host());
            look::banner(says, paint::yellow(), vec![])
        }
        State::Connecting | State::Connected => space().into(),
    };
    let parts = if app.middle.panes.is_empty() { nothing_open(app) } else { responsive(move |size| parts(app, size)).into() };
    Column::with_children([banner, parts]).height(Length::Fill).into()
}

fn nothing_open(app: &App) -> Element<'_, Message> {
    let (name, color, says) = match app.tree().and_then(Tree::selected) {
        Some((path, entry)) if entry.kind == Kind::File => (entry.name.as_str(), paint::fg(), about(path, entry)),
        _ => ("rebase", paint::subtle(), "select a file".to_owned()),
    };
    let name = look::words(name, NAME, color).align_x(Alignment::Center).wrapping(Wrapping::WordOrGlyph);
    let says = look::words(says, BODY, paint::subtle()).align_x(Alignment::Center).wrapping(Wrapping::WordOrGlyph);
    let content = column![name, container(says).max_width(WIDEST)].spacing(6).align_x(Alignment::Center);
    center(content).padding(16).into()
}

fn parts(app: &App, size: Size) -> Element<'_, Message> {
    let regions = app.middle.panes.regions(size);
    let grid = PaneGrid::new(app.middle.panes.grid(), move |pane, group, _| part(app, pane, group, regions[&pane].width).into())
        .spacing(GAP)
        .min_size(LEAST)
        .on_click(|pane| Message::Middle(Change::Into(pane)))
        .on_resize(REACH, |event| Message::Middle(Change::Resized(event)))
        .style(|_| {
            let line = pane_grid::Line { color: paint::accent(), width: GAP };
            let hovered_region = pane_grid::Highlight { background: Color::TRANSPARENT.into(), border: iced::Border::default() };
            pane_grid::Style { hovered_region, picked_split: line, hovered_split: line }
        });
    // As long as a tab is held the pointer is for nothing else. There is always something over
    // the parts, so that they keep their place in the window.
    let over: Element<'_, Message> = if app.middle.is_held() {
        let dragged = app.middle.dragged();
        let mark: Element<'_, Message> = match dragged.flatten() {
            Some(at) => {
                // Between two tabs it is only a line.
                let color = if at.width < GAP { paint::accent() } else { Color { a: 0.2, ..paint::accent() } };
                pin(container(space().width(at.width).height(at.height)).style(filled(color))).x(at.x).y(at.y).into()
            }
            None => space().into(),
        };
        let area = mouse_area(space().width(Length::Fill).height(Length::Fill))
            .on_move(move |at| Message::Middle(Change::Moved(at, size)))
            .on_exit(Message::Middle(Change::Left))
            .interaction(if dragged.is_some() { mouse::Interaction::Grabbing } else { mouse::Interaction::Idle });
        // The first one is what the others get their room from.
        stack![opaque(area), mark].into()
    } else {
        space().into()
    };
    // Another project has other parts.
    let grid = Apart::new(app.middle.project().map(str::to_owned), container(grid).style(filled(paint::line())));
    stack![grid, over].into()
}

fn part<'a>(app: &'a App, pane: Pane, group: &'a Group, width: f32) -> Element<'a, Message> {
    let strip = container(strip(app, pane, group, width)).width(Length::Fill).height(STRIP).style(filled(paint::surface()));
    let Some(id) = group.shown() else { return strip.into() };
    let notice = match app.notice(id) {
        Some(notice) => {
            let is_focused = app.middle.panes.active() == pane && app.is_focused(Control::Act);
            let act = notice.act.map(|act| look::push(act.label(), is_focused, Message::Middle(Change::Act(id, act))));
            look::banner(notice.says, if notice.is_wrong { paint::red() } else { paint::muted() }, act.into_iter().collect())
        }
        None => space().into(),
    };
    let (tools, body) = match app.middle.content(id) {
        Content::File(tab) => (viewers::tools(id, tab), body(app, id, tab)),
        Content::Terminal(it) => (terminal::tools(app, id, it), terminal::screen(app, id, it)),
    };
    // What a text remembers of the pointer belongs to that text only.
    let body = Apart::new(id, body);
    container(column![strip, tools, notice, body]).style(filled(paint::bg())).into()
}

fn strip<'a>(app: &'a App, pane: Pane, group: &'a Group, room: f32) -> Element<'a, Message> {
    let widths = app.middle.widths(pane, room);
    let is_cut = widths.contains(&0.0);
    let shown = group.tabs.iter().zip(widths).filter(|(_, width)| *width > 0.0);
    let mut tabs = Row::new().height(STRIP);
    for (id, width) in shown {
        tabs = tabs.push(one(app, pane, *id, group.shown() == Some(*id), width));
    }
    if is_cut {
        let more = container(look::icon(icon::OPEN, 16.0, paint::subtle())).center_x(MORE).center_y(Length::Fill);
        let more = Around::new(look::hint(more, "All tabs"))
            .on_press(move |button, at| (button == mouse::Button::Left).then_some(Message::Middle(Change::All(pane, at))));
        tabs = tabs.push(space().width(Length::Fill)).push(more);
    }
    tabs.into()
}

fn one<'a>(app: &'a App, pane: Pane, id: TabId, is_shown: bool, width: f32) -> Element<'a, Message> {
    let content = app.middle.content(id);
    let color = match (is_shown, app.middle.panes.active() == pane) {
        (true, true) => paint::fg(),
        (true, false) => paint::muted(),
        (false, _) => paint::subtle(),
    };
    let back = if is_shown { paint::bg() } else { paint::surface() };
    let pad = Padding { left: BEFORE, right: AFTER, ..Padding::ZERO };
    let mark = match content {
        Content::File(tab) => tab.is_modified().then_some(paint::yellow()),
        // Only what isn't as it should be.
        Content::Terminal(it) => Some(terminal::color(it)).filter(|color| *color != paint::green()),
    };
    let mark: Element<'_, Message> = mark.map_or_else(|| space().into(), |color| dot(6.0, color));
    let name = look::fitted(&app.middle.name(id), BODY, width - BEFORE - BETWEEN - CROSS - AFTER);
    let content = row![look::short_wide(name, BODY, color), container(mark).center_x(CROSS)].spacing(BETWEEN).align_y(Alignment::Center);
    let content = container(content).padding(pad).width(width).center_y(STRIP).style(filled(back));
    let close = look::plain_tool(icon::CLOSE, Tool::Bare, paint::subtle(), false, Some(Message::Middle(Change::Close(id))));
    // Over the dot.
    let close = container(container(close).style(filled(back))).padding(pad).align_right(width).center_y(STRIP);
    let place = match app.middle.content(id) {
        Content::File(tab) => match app.machines.get(&tab.machine) {
            Some(machine) => format!("{} on {}", tab.path, machine.name()),
            None => tab.path.clone(),
        },
        Content::Terminal(it) => terminal::place(app, it),
    };
    Around::new(look::hint(hover(content, close), place))
        .on_press(move |button, at| match button {
            mouse::Button::Left => Some(Message::Middle(Change::Hold(id))),
            mouse::Button::Right => Some(Message::Middle(Change::Menu(id, at))),
            mouse::Button::Middle => Some(Message::Middle(Change::Close(id))),
            _ => None,
        })
        .into()
}

fn body<'a>(app: &'a App, id: TabId, tab: &'a Tab) -> Element<'a, Message> {
    let document = match &tab.state {
        tabs::State::Open(document) => match &tab.preview {
            Some(preview) => return viewers::preview(app, id, &tab.at, preview),
            None => document,
        },
        tabs::State::Viewed(viewer) => return viewers::body(app, id, &tab.at, viewer),
        // The line above says why.
        tabs::State::Failed(_) => return space().width(Length::Fill).height(Length::Fill).into(),
        tabs::State::Closed => return center(look::words(waiting(app, &tab.machine, "reading…"), SMALL, paint::subtle())).into(),
    };
    let text = document.editor.view().map(move |message| Message::Middle(Change::Editor(id, message)));
    let text = Around::new(text).without(input::is_shortcut);
    // The editor's own only knows the part that is loaded.
    let bar: Element<'_, Message> = if document.is_large() {
        let Position { view, size } = document.position();
        let seen = view.end - view.start;
        let at = tab.dragged.unwrap_or(view.start as f64 / size.saturating_sub(seen).max(1) as f64);
        let bar = Bar { at: at.min(1.0), shown: seen as f64 / size as f64, style: look::editor_style() };
        bar.view(move |moved| Message::Middle(middle::Message::Bar(id, moved)))
    } else {
        space().into()
    };
    stack![text, container(bar).align_right(Length::Fill)].into()
}

/// What a tab waits for that has nothing to show. `does` is what its machine does if it is there.
pub fn waiting(app: &App, machine: &str, does: &str) -> String {
    match (&app.state, app.machines.get(machine)) {
        _ if app.answers(machine) => does.to_owned(),
        (State::Connected, Some(machine)) => format!("{} is offline", machine.name()),
        (State::Connected, None) if app.machines.are_known() => "This server is gone from your account.".to_owned(),
        _ => "waiting for the connection…".to_owned(),
    }
}

fn about(path: &str, entry: &Entry) -> String {
    let link = if entry.is_link { format!("\na link to {}", entry.target) } else { String::new() };
    format!("{path}\n{}{link}", look::bytes(entry.size))
}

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
use crate::look::{self, ACCENT, BG, BODY, FG, LINE, MUTED, NAME, RED, SMALL, SUBTLE, SURFACE, Tool, YELLOW, dot, filled, icon};
use crate::middle::{AFTER, BEFORE, BETWEEN, CROSS, Content, Message as Change};
use crate::panes::{GAP, Group, LEAST, MORE, Pane, STRIP, TabId};
use crate::tabs::{self, Tab};
use super::terminal;
use crate::{input, middle};

const WIDEST: f32 = 420.0;
/// How far beside the line between two parts it can still be taken hold of.
const REACH: f32 = 3.0;

pub fn view(app: &App) -> Element<'_, Message> {
    let banner = match &app.state {
        State::SignedOut => {
            let home = look::push("Go to Home", app.is_focused(Control::SignIn), Message::Press(Control::SignIn));
            look::banner("You're signed out. Sign in on Home, then come back here.", YELLOW, vec![home])
        }
        State::Lost(why) => {
            let says = format!("Can't reach {}: {why}. Rebase keeps trying.", app.access.server.host());
            look::banner(says, YELLOW, vec![])
        }
        State::Connecting | State::Connected => space().into(),
    };
    let parts = if app.middle.panes.is_empty() { nothing_open(app) } else { responsive(move |size| parts(app, size)).into() };
    Column::with_children([banner, parts]).height(Length::Fill).into()
}

fn nothing_open(app: &App) -> Element<'_, Message> {
    let (name, color, says) = match app.tree().and_then(Tree::selected) {
        Some((path, entry)) if entry.kind == Kind::File => (entry.name.as_str(), FG, about(path, entry)),
        _ => ("rebase", SUBTLE, "select a file".to_owned()),
    };
    let name = look::words(name, NAME, color).align_x(Alignment::Center).wrapping(Wrapping::WordOrGlyph);
    let says = look::words(says, BODY, SUBTLE).align_x(Alignment::Center).wrapping(Wrapping::WordOrGlyph);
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
            let line = pane_grid::Line { color: ACCENT, width: GAP };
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
                let color = if at.width < GAP { ACCENT } else { Color { a: 0.2, ..ACCENT } };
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
    let grid = Apart::new(app.middle.project().map(str::to_owned), container(grid).style(filled(LINE)));
    stack![grid, over].into()
}

fn part<'a>(app: &'a App, pane: Pane, group: &'a Group, width: f32) -> Element<'a, Message> {
    let strip = container(strip(app, pane, group, width)).width(Length::Fill).height(STRIP).style(filled(SURFACE));
    let Some(id) = group.shown() else { return strip.into() };
    let notice = match app.notice(id) {
        Some(notice) => {
            let is_focused = app.middle.panes.active() == pane && app.is_focused(Control::Act);
            let act = notice.act.map(|act| look::push(act.label(), is_focused, Message::Middle(Change::Act(id, act))));
            look::banner(notice.says, if notice.is_wrong { RED } else { MUTED }, act.into_iter().collect())
        }
        None => space().into(),
    };
    let (tools, body) = match app.middle.content(id) {
        Content::File(tab) => (space().into(), body(app, id, tab)),
        Content::Terminal(it) => (terminal::tools(app, id, it), terminal::screen(app, id, it)),
    };
    // What a text remembers of the pointer belongs to that text only.
    let body = Apart::new(id, body);
    container(column![strip, tools, notice, body]).style(filled(BG)).into()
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
        let more = container(look::icon(icon::OPEN, 16.0, SUBTLE)).center_x(MORE).center_y(Length::Fill);
        let more = Around::new(look::hint(more, "All tabs"))
            .on_press(move |button, at| (button == mouse::Button::Left).then_some(Message::Middle(Change::All(pane, at))));
        tabs = tabs.push(space().width(Length::Fill)).push(more);
    }
    tabs.into()
}

fn one<'a>(app: &'a App, pane: Pane, id: TabId, is_shown: bool, width: f32) -> Element<'a, Message> {
    let content = app.middle.content(id);
    let color = match (is_shown, app.middle.panes.active() == pane) {
        (true, true) => FG,
        (true, false) => MUTED,
        (false, _) => SUBTLE,
    };
    let back = if is_shown { BG } else { SURFACE };
    let pad = Padding { left: BEFORE, right: AFTER, ..Padding::ZERO };
    let mark = match content {
        Content::File(tab) => tab.is_modified().then_some(YELLOW),
        // Only what isn't as it should be.
        Content::Terminal(it) => Some(terminal::color(it)).filter(|color| *color != look::GREEN),
    };
    let mark: Element<'_, Message> = mark.map_or_else(|| space().into(), |color| dot(6.0, color));
    let name = look::fitted(&app.middle.name(id), BODY, width - BEFORE - BETWEEN - CROSS - AFTER);
    let content = row![look::short_wide(name, BODY, color), container(mark).center_x(CROSS)].spacing(BETWEEN).align_y(Alignment::Center);
    let content = container(content).padding(pad).width(width).center_y(STRIP).style(filled(back));
    let close = look::plain_tool(icon::CLOSE, Tool::Bare, SUBTLE, false, Some(Message::Middle(Change::Close(id))));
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
        tabs::State::Open(document) => document,
        // The line above says why.
        tabs::State::Failed(_) => return space().width(Length::Fill).height(Length::Fill).into(),
        tabs::State::Closed => return center(look::words(waiting(app, &tab.machine, "reading…"), SMALL, SUBTLE)).into(),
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
    format!("{path}\n{}{link}", bytes(entry.size))
}

/// A size as a person would say it.
fn bytes(count: u64) -> String {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    if count < 1000 {
        return if count == 1 { "1 byte".into() } else { format!("{count} bytes") };
    }
    let mut value = count as f64 / 1000.0;
    let mut unit = 0;
    // 999.95 would be written as 1000.0.
    while value >= 999.95 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_well() {
        for (count, words) in [
            (0, "0 bytes"),
            (1, "1 byte"),
            (999, "999 bytes"),
            (1_000, "1.0 KB"),
            (999_949, "999.9 KB"),
            (999_950, "1.0 MB"),
            (2_345_678_901, "2.3 GB"),
            (u64::MAX, "18446.7 PB"),
        ] {
            assert_eq!(bytes(count), words);
        }
    }
}

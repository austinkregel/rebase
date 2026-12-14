//! The column with the servers, and how they are doing.

use iced::widget::{Row, column, container, row, space, stack, svg};
use iced::{Alignment, Color, Element, Length, Padding};
use sunday_kit::server::Machine;

use super::{HEAD, fold, note, rail};
use crate::app::{App, Control, MACHINES, Message, SEARCH};
use crate::connection::State;
use crate::layout::{RAIL, Side};
use crate::look::{self, BODY, MICRO, SMALL, TITLE, Tone, dot, icon};
use crate::machines::{Battery, Figures, Level, level};
use crate::paint;

/// With three lines, and with one.
const THERE: f32 = 54.0;
const AWAY: f32 = 28.0;
const DOT: f32 = 9.0;

pub fn view(app: &App) -> Element<'_, Message> {
    if !app.layout.is_open(Side::Machines) {
        return rail(app, Side::Machines, folded(app));
    }
    let name = row![look::icon(icon::TERMINAL, 16.0, paint::subtle()), look::capitals("rebase", TITLE, paint::subtle()), space().width(Length::Fill), fold(app, Side::Machines)];
    let head = container(name.spacing(6).align_y(Alignment::Center)).padding([0, 10]).center_y(HEAD);
    let search = look::entry(SEARCH, "filter…", &app.search, SMALL, Padding { left: 20.0, ..Padding::from([3, 6]) }, None);
    let search = search.on_input(Message::Searched).on_submit(Message::Found);
    let glass = container(look::icon(icon::SEARCH, 10.0, paint::subtle())).padding([0, 6]).center_y(Length::Fill);
    let search = container(stack![search, glass]).padding([7, 10]);
    let section = look::section("servers", Some(icon::SERVERS), vec![]);
    column![head, look::line_across(), section, look::line_across(), search, list(app)].into()
}

fn list(app: &App) -> Element<'_, Message> {
    let found = app.machines.found(&app.search);
    if !app.machines.are_known() {
        let is_coming = matches!(app.state, State::Connected | State::Connecting);
        return note(if is_coming { "getting your servers…" } else { "your servers aren't known yet" });
    }
    if app.machines.is_empty() {
        return note("No servers yet. They appear here once their agent is installed and signed in to your account.");
    }
    if found.is_empty() {
        return note("no matches");
    }
    let away = found.iter().position(|machine| !machine.connected);
    let mut rows = column![].padding(Padding { bottom: 8.0, ..Padding::ZERO });
    if away == Some(0) && app.search.trim().is_empty() {
        rows = rows.push(note("no servers online"));
    }
    for (at, machine) in found.iter().enumerate() {
        if away == Some(at) {
            let line = || container(look::line_across()).width(Length::Fill);
            let words = look::capitals("offline", MICRO, paint::subtle());
            rows = rows.push(container(row![line(), words, line()].spacing(8).align_y(Alignment::Center)).padding([6, 10]));
        }
        let height = if machine.connected { THERE } else { AWAY };
        rows = rows.push(button(app, machine, described(app, machine), height, [0, 10].into()));
    }
    look::scrolling(MACHINES, rows).height(Length::Fill).into()
}

fn button<'a>(app: &App, machine: &Machine, content: Element<'a, Message>, height: f32, pad: Padding) -> Element<'a, Message> {
    let is_focused = app.is_focused(Control::Machines) && app.machine_at() == Some(machine.id());
    let is_chosen = app.machine() == Some(machine.id());
    look::row_button(content, height, pad, is_chosen, is_focused, Message::Machine(machine.id().to_owned()))
}

/// What the dot says. While nobody can say how a server is, what is known is from before.
fn color(app: &App, machine: &Machine) -> Color {
    match app.state {
        State::Connected if machine.connected => paint::green(),
        State::Connecting | State::Lost(_) if machine.connected => paint::yellow(),
        _ => paint::subtle(),
    }
}

/// One server in a line, for the project that is on it.
pub fn in_short<'a>(app: &'a App, id: &'a str) -> Element<'a, Message> {
    let machine = app.machines.get(id);
    let color = machine.map_or(paint::subtle(), |machine| color(app, machine));
    let mut line = row![dot(7.0, color), look::short(machine.map_or(id, |it| it.name()), SMALL, paint::subtle())].spacing(6).align_y(Alignment::Center);
    let figures = machine.filter(|_| app.answers(id)).and_then(|it| app.machines.figures(it));
    for (name, percent) in figures.into_iter().flat_map(|it| [("cpu", it.processor), ("mem", it.memory)]) {
        if let Some(percent) = percent {
            line = line.push(look::short(format!("· {name} {percent}%"), SMALL, paint::subtle()));
        }
    }
    if app.state == State::Connected && app.machines.are_known() && !app.answers(id) {
        line = line.push(look::short("· offline", SMALL, paint::yellow()));
    }
    line.into()
}

/// Only their dots. The names show when the pointer rests on one. While a project is open that is
/// only its server: the others are there once the column is open.
fn folded(app: &App) -> Element<'_, Message> {
    let is_shown = |machine: &&Machine| app.open_one().is_none_or(|project| project.machine == machine.id());
    let dots = app.machines.found("").into_iter().filter(is_shown).map(|machine| {
        let content = container(dot(7.0, color(app, machine))).center_x(Length::Fill);
        look::hint(button(app, machine, content.into(), RAIL, Padding::ZERO), machine.name())
    });
    look::scrolling(MACHINES, column(dots)).height(Length::Fill).into()
}

fn described<'a>(app: &'a App, machine: &'a Machine) -> Element<'a, Message> {
    let is_sure = app.state == State::Connected;
    let ink = if !machine.connected { paint::subtle() } else if is_sure { paint::fg() } else { paint::muted() };
    let mut name = row![dot(DOT, color(app, machine)), look::short_wide(machine.name(), BODY, ink)].spacing(6).align_y(Alignment::Center);
    if !machine.connected {
        return name.into();
    }
    if let Some(alerts) = app.machines.alerts(machine) {
        name = name.push(look::badge(alerts.count.to_string(), if alerts.has_critical { Tone::Danger } else { Tone::Warning }));
    }
    let figures = app.machines.figures(machine);
    let shares = match figures {
        Some(figures) => shares(figures, is_sure),
        None => look::words("no figures yet", MICRO, paint::subtle()).into(),
    };
    let ping = match machine.round_trip.filter(|_| is_sure) {
        Some(milliseconds) => format!("{milliseconds}ms"),
        None => "—".to_owned(),
    };
    let rest = row![container(heat(figures)).width(Length::Fill).clip(true), look::words(ping, MICRO, paint::subtle())];
    let indent = |line| container(line).padding(Padding { left: DOT + 6.0, ..Padding::ZERO }).clip(true);
    column![name, indent(shares), indent(rest.into())].spacing(1).into()
}

fn ink(level: Level) -> Color {
    match level {
        Level::Fine => paint::green(),
        Level::High => paint::yellow(),
        Level::Critical => paint::red(),
    }
}

/// How much of it is in use, or was when there was a connection.
fn shares<'a>(figures: &Figures, is_sure: bool) -> Element<'a, Message> {
    let shares = [("CPU", figures.processor), ("MEM", figures.memory), ("DISK", figures.disk)];
    let shares = shares.into_iter().filter_map(|(name, percent)| {
        let percent = percent?;
        let percent = look::words(format!("{percent}%"), MICRO, if is_sure { ink(level(percent)) } else { paint::subtle() }).wrapping(iced::widget::text::Wrapping::None);
        Some(row![look::words(name, MICRO, paint::subtle()), percent].spacing(3).into())
    });
    Row::with_children(shares).spacing(7).into()
}

/// The temperature and the battery, of those that say.
fn heat<'a>(figures: Option<&Figures>) -> Element<'a, Message> {
    let mut line = row![].spacing(7).align_y(Alignment::Center);
    if let Some(it) = figures.and_then(|figures| figures.temperature) {
        let color = if it.is_hot { paint::red() } else { paint::muted() };
        let words = look::words(format!("{}°", it.degrees), MICRO, color);
        line = line.push(row![look::icon(icon::THERMOMETER, 10.0, color).width(5), words].spacing(2).align_y(Alignment::Center));
    }
    if let Some(it) = figures.and_then(|figures| figures.battery) {
        let mut battery = row![battery(it), look::words(format!("{}%", it.percent), MICRO, paint::muted())].spacing(3).align_y(Alignment::Center);
        if it.is_charging {
            battery = battery.push(look::icon(icon::CHARGING, 8.0, paint::green()));
        }
        line = line.push(battery);
    }
    line.into()
}

/// A battery filled as far as it is charged.
fn battery<'a>(it: Battery) -> Element<'a, Message> {
    const LOW: u8 = 15;
    let hex = |color: Color| {
        let [red, green, blue, _] = color.into_rgba8();
        format!("#{red:02x}{green:02x}{blue:02x}")
    };
    let (line, width) = (hex(paint::muted()), 0.2 * f32::from(it.percent));
    let filling = hex(if it.percent <= LOW { paint::red() } else if it.is_charging { paint::green() } else { paint::muted() });
    let drawing = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 28 16"><rect x="0.5" y="0.5" width="24" height="15" rx="2" fill="none" stroke="{line}"/><rect x="25" y="5" width="3" height="6" rx="1" fill="{line}"/><rect x="2" y="2" width="{width}" height="12" rx="1" fill="{filling}"/></svg>"#
    );
    svg(svg::Handle::from_memory(drawing.into_bytes())).width(14).height(8).into()
}

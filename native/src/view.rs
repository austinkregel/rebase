//! The window: a bar at the top, three columns around the middle, and a line at the bottom.

use iced::widget::text::{IntoFragment, Wrapping};
use iced::widget::{Column, Svg, center, column, container, mouse_area, opaque, responsive, row, space, stack, tooltip};
use iced::{Alignment, Color, Element, Length, Padding, mouse};
use sunday_kit::icons::{Icon, drawn, icon};
use sunday_kit::server::Machine;
use sunday_kit::style::tokens::{TextStyle, radius, shadow, size, space as sp, text_style as ts};
use sunday_kit::style::{PALETTE, filled, floating, styled};
use sunday_kit::widgets::{self, Kind, Mark, SMALL_ICON, TIGHT, entry, focus_ring, mark, row_button, scrolling};

use crate::app::{App, Control, MACHINES, Message, PATH, ROW, SEARCH, TREE};
use crate::connection::State;
use crate::files::{Entry, Kind as What, Row, Tree, What as Line};
use crate::layout::{EDGE, RAIL, Side};
use crate::machines::{Figures, is_high};
use crate::paths;

const FOLDER: &[u8] = include_bytes!("../icons/folder.svg");
const FILE: &[u8] = include_bytes!("../icons/file.svg");
const OPEN: &[u8] = include_bytes!("../icons/open.svg");
const BACK: &[u8] = include_bytes!("../icons/back.svg");

/// Buttons with only an icon, and those in the top bar.
const TOOL: f32 = 28.0;
const HOME_WIDTH: f32 = 84.0;
const STATUS_HEIGHT: f32 = 28.0;
/// How much further in every folder inside another starts.
const INDENT: f32 = 14.0;
/// Rows drawn above and below what shows, so that scrolling never uncovers a gap.
const SPARE: usize = 4;
const TEXT_MAX: f32 = 420.0;

pub fn view(app: &App) -> Element<'_, Message> {
    let body = responsive(move |window| body(app, window.width));
    let window = column![top_bar(app), line(), body, line(), status(app)];
    container(window).style(filled(PALETTE.bg, None, 0.0)).into()
}

fn line<'a>() -> Element<'a, Message> {
    container(space().width(Length::Fill).height(size::BORDER_WIDTH)).style(filled(PALETTE.line, None, 0.0)).into()
}

/// Words on one line. What doesn't fit is cut off.
fn short<'a>(words: impl IntoFragment<'a>, style: TextStyle, color: Color) -> Element<'a, Message> {
    container(styled(words, style).wrapping(Wrapping::None).color(color)).clip(true).into()
}

/// The same, pushing what comes after it to the end of the line.
fn short_wide<'a>(words: impl IntoFragment<'a>, style: TextStyle, color: Color) -> Element<'a, Message> {
    container(styled(words, style).wrapping(Wrapping::None).color(color)).width(Length::Fill).clip(true).into()
}

/// A small button with an icon. What it does shows when the pointer rests on it.
fn tool<'a>(app: &App, glyph: Svg<'a>, does: &'a str, control: Control) -> Element<'a, Message> {
    let sides = (TOOL - SMALL_ICON) / 2.0;
    let press = row_button(glyph, TOOL, sides, radius::SM.into(), false, app.is_focused(control), Some(Message::Press(control)));
    let words = container(styled(does, ts::CAPTION)).padding([sp::S1, sp::S2]);
    let words = words.style(floating(PALETTE.surface_raised, Some(PALETTE.line), radius::SM, shadow::RAISED));
    tooltip(container(press).width(TOOL), words, tooltip::Position::Bottom).gap(sp::S1).into()
}

fn top_bar(app: &App) -> Element<'_, Message> {
    let p = PALETTE;
    let home = row![icon(Icon::Home, SMALL_ICON, p.ink), styled("Home", ts::LABEL)].spacing(TIGHT).align_y(Alignment::Center);
    let home = row_button(home, TOOL, sp::S2, radius::SM.into(), false, app.is_focused(Control::Home), Some(Message::Press(Control::Home)));
    let here = match app.machine() {
        Some(id) => app.machines.get(id).map_or(id, Machine::name),
        None => "Rebase",
    };
    let host = app.access.server.host();
    let (which, words) = match &app.state {
        State::Connecting => (Mark::Connecting, format!("Connecting to {host}…")),
        State::Connected => (Mark::Online, host.to_owned()),
        State::Lost(_) => (Mark::Connecting, format!("Can't reach {host}")),
        State::SignedOut => (Mark::Offline, "Signed out".to_owned()),
    };
    let server = row![mark(which), styled(words, ts::CAPTION).color(p.ink_muted)].spacing(TIGHT).align_y(Alignment::Center);
    let bar = row![container(home).width(HOME_WIDTH), short_wide(here, ts::LABEL, p.ink), server];
    container(bar.spacing(sp::S3).align_y(Alignment::Center))
        .padding(Padding { left: sp::S2, right: sp::S4, ..Padding::ZERO })
        .center_y(size::TOPBAR_HEIGHT)
        .into()
}

fn body(app: &App, window: f32) -> Element<'_, Message> {
    let side = |side, content| container(content).width(app.layout.width(side, window)).height(Length::Fill).clip(true);
    let columns = row![
        side(Side::Machines, machines(app)),
        edge(app, Side::Machines),
        side(Side::Files, files(app)),
        edge(app, Side::Files),
        container(middle(app)).width(Length::Fill).height(Length::Fill).clip(true),
        edge(app, Side::Tools),
        side(Side::Tools, tools(app)),
    ];
    // While an edge is dragged, the pointer is for nothing else. This is always here: if the
    // columns had another place in the window, they would forget how far they were scrolled.
    let over: Element<'_, Message> = match app.dragging {
        Some(_) => opaque(
            mouse_area(space().width(Length::Fill).height(Length::Fill))
                .on_move(move |at| Message::Drag { pointer: at.x, window })
                .on_release(Message::LetGo)
                .interaction(mouse::Interaction::ResizingHorizontally),
        ),
        None => space().into(),
    };
    stack![columns, over].into()
}

/// The line between two columns. Beside a folded one it can't be dragged.
fn edge(app: &App, side: Side) -> Element<'_, Message> {
    let color = if app.dragging == Some(side) { PALETTE.accent } else { PALETTE.line };
    let line = container(space().width(size::BORDER_WIDTH).height(Length::Fill)).style(filled(color, None, 0.0));
    let line = container(line).center_x(EDGE).height(Length::Fill);
    if !app.layout.is_open(side) {
        return line.into();
    }
    mouse_area(line).on_press(Message::Grab(side)).interaction(mouse::Interaction::ResizingHorizontally).into()
}

/// The top of a column: its name, what can be done in it, and the button that folds it.
fn head<'a>(app: &App, side: Side, name: &'a str, tools: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    let fold = match side {
        Side::Tools => icon(Icon::Chevron, SMALL_ICON, PALETTE.ink_muted),
        Side::Machines | Side::Files => drawn(BACK, SMALL_ICON, PALETTE.ink_muted),
    };
    let fold = tool(app, fold, "Fold", Control::Fold(side));
    let mut head = row![short_wide(name, ts::LABEL, PALETTE.ink)].align_y(Alignment::Center);
    for tool in tools {
        head = head.push(tool);
    }
    container(head.push(fold)).padding(Padding { left: sp::S3, right: TIGHT, ..Padding::ZERO }).center_y(size::TOPBAR_HEIGHT).into()
}

/// A folded column: the button that opens it again, and what is worth showing of it.
fn rail<'a>(app: &App, side: Side, name: &'a str, rest: Element<'a, Message>) -> Element<'a, Message> {
    let open = match side {
        Side::Tools => drawn(BACK, SMALL_ICON, PALETTE.ink_muted),
        Side::Machines | Side::Files => icon(Icon::Chevron, SMALL_ICON, PALETTE.ink_muted),
    };
    let open = container(tool(app, open, name, Control::Fold(side))).center(RAIL);
    column![open, rest].width(RAIL).into()
}

/// A sentence where a list would be.
fn note<'a>(words: impl IntoFragment<'a>) -> Element<'a, Message> {
    container(styled(words, ts::CAPTION).color(PALETTE.ink_muted)).padding([sp::S2, sp::S3]).into()
}

fn machines(app: &App) -> Element<'_, Message> {
    let is_open = app.layout.is_open(Side::Machines);
    let found = app.machines.found(if is_open { &app.search } else { "" });
    let away = found.iter().position(|machine| !machine.connected);
    let mut rows = column![].padding(Padding { left: TIGHT, right: TIGHT, bottom: sp::S2, ..Padding::ZERO });
    for (at, machine) in found.iter().enumerate() {
        if is_open && away == Some(at) {
            let words = styled("Offline", ts::CAPTION).color(PALETTE.ink_muted);
            rows = rows.push(container(words).padding([sp::S2, TIGHT]));
        }
        let content = if is_open { described(app, machine) } else { initials(machine) };
        let (height, sides) = match (is_open, machine.connected) {
            (true, true) => (size::ROW_HEIGHT, TIGHT),
            _ => (TOOL + sp::S1, if is_open { TIGHT } else { 0.0 }),
        };
        let is_focused = app.is_focused(Control::Machines) && app.machine_at() == Some(machine.id());
        let is_chosen = app.machine() == Some(machine.id());
        rows = rows.push(row_button(content, height, sides, radius::SM.into(), is_chosen, is_focused, Some(Message::Machine(machine.id().to_owned()))));
    }
    if !is_open {
        return rail(app, Side::Machines, "Machines", scrolling(MACHINES, rows).height(Length::Fill).into());
    }
    let search = entry(SEARCH, "Find a machine", &app.search, false).on_input(Message::Searched).on_submit(Message::Found);
    let search = container(focus_ring(search, radius::MD, app.is_focused(Control::Search))).padding([sp::S1, sp::S3]);
    let list: Element<'_, Message> = if !found.is_empty() {
        scrolling(MACHINES, rows).height(Length::Fill).into()
    } else if !app.machines.are_known() {
        note(if app.state == State::Connected || app.state == State::Connecting { "Getting your machines…" } else { "Your machines aren't known yet." })
    } else if app.machines.is_empty() {
        note("No machines yet. They appear here once their agent is installed and signed in to your account.")
    } else {
        note(format!("No machine has “{}” in its name.", app.search.trim()))
    };
    column![head(app, Side::Machines, "Machines", vec![]), search, space().height(sp::S1), list].into()
}

/// For a folded column: the letters a name starts with, on the colour of its state.
fn initials<'a>(machine: &Machine) -> Element<'a, Message> {
    let color = if machine.connected { PALETTE.ink } else { PALETTE.ink_disabled };
    let letters: String = machine.name().chars().take(2).collect();
    container(styled(letters, ts::CAPTION).wrapping(Wrapping::None).color(color)).center_x(Length::Fill).into()
}

fn described<'a>(app: &'a App, machine: &'a Machine) -> Element<'a, Message> {
    let p = PALETTE;
    let is_live = app.state == State::Connected;
    let (which, color) = match &app.state {
        State::Connected if machine.connected => (Mark::Online, p.ink),
        // Nobody can say now how it is. What follows is from before.
        State::Connecting | State::Lost(_) if machine.connected => (Mark::Connecting, p.ink_muted),
        _ => (Mark::Offline, p.ink_muted),
    };
    let mut name = row![mark(which), short_wide(machine.name(), ts::LABEL, color)].spacing(TIGHT).align_y(Alignment::Center);
    if !machine.connected {
        return name.into();
    }
    if let Some(alerts) = app.machines.alerts(machine) {
        let color = if alerts.has_critical { p.status_error } else { p.ink_muted };
        name = name.push(icon(Icon::Alert, SMALL_ICON - 2.0, color)).push(styled(alerts.count.to_string(), ts::CAPTION).color(color));
    }
    if let Some(milliseconds) = machine.round_trip.filter(|_| is_live) {
        name = name.push(styled(format!("{milliseconds} ms"), ts::CAPTION).color(p.ink_muted));
    }
    let figures = match app.machines.figures(machine) {
        Some(figures) => described_figures(figures),
        None => styled("No figures yet", ts::CAPTION).color(p.ink_muted).into(),
    };
    let indented = container(figures).padding(Padding { left: size::STATUS_DOT + TIGHT, ..Padding::ZERO }).clip(true);
    column![name, indented].into()
}

fn described_figures<'a>(figures: &Figures) -> Element<'a, Message> {
    let p = PALETTE;
    let color = |is_high| if is_high { p.status_error } else { p.ink_muted };
    let words = |words: String, is_high| styled(words, ts::CAPTION).wrapping(Wrapping::None).color(color(is_high));
    let mut line = row![].spacing(sp::S2);
    for (name, percent) in [("CPU", figures.processor), ("Mem", figures.memory), ("Disk", figures.disk)] {
        if let Some(percent) = percent {
            line = line.push(words(format!("{name} {percent}%"), is_high(percent)));
        }
    }
    if let Some(it) = figures.temperature {
        line = line.push(words(format!("{}°", it.degrees), it.is_hot));
    }
    if let Some(it) = figures.battery {
        let glyph = if it.is_charging { Icon::BatteryCharging } else { Icon::BatteryHalf };
        let battery = row![icon(glyph, SMALL_ICON, p.ink_muted), words(format!("{}%", it.percent), false)];
        line = line.push(battery.spacing(2.0).align_y(Alignment::Center));
    }
    line.into()
}

fn files(app: &App) -> Element<'_, Message> {
    if !app.layout.is_open(Side::Files) {
        return rail(app, Side::Files, "Files", space().into());
    }
    let Some(tree) = app.tree() else {
        return column![head(app, Side::Files, "Files", vec![]), note("Choose a machine to see its files.")].into();
    };
    let mut tools = Vec::new();
    if app.is_there() && tree.is_reading() {
        tools.push(container(mark(Mark::Connecting)).padding([0.0, sp::S2]).into());
    }
    if paths::parent(&tree.place.root).is_some() {
        tools.push(tool(app, icon(Icon::ArrowUp, SMALL_ICON, PALETTE.ink_muted), "The folder above", Control::Up));
    }
    tools.push(tool(app, icon(Icon::Restart, SMALL_ICON, PALETTE.ink_muted), "Read again", Control::Refresh));
    let path = app.typed.as_deref().unwrap_or(&tree.place.root);
    let path = entry(PATH, "A folder, like /srv", path, app.is_no_path()).on_input(Message::Typed).on_submit(Message::Go);
    let path = container(focus_ring(path, radius::MD, app.is_focused(Control::Path))).padding([sp::S1, sp::S3]);
    let is_away = app.state == State::Connected && !app.is_there();
    let notice = match app.machine().and_then(|id| app.machines.get(id)) {
        _ if !is_away => space().into(),
        Some(machine) => note(format!("{} is offline.", machine.name())),
        None if app.machines.are_known() => note("This machine is gone from your account."),
        None => note("Getting your machines…"),
    };
    // Nothing was read before it went away, and nothing is on its way.
    let is_unknown = is_away && tree.rows().iter().all(|row| row.what == Line::Reading);
    let lines: Element<'_, Message> = match tree.rows()[..] {
        _ if is_unknown => space().into(),
        // With nothing else to show, there is room for the whole sentence.
        [Row { what: Line::Problem(why), .. }] => container(widgets::alert(why, ts::CAPTION)).padding([sp::S2, sp::S3]).into(),
        _ => responsive(move |room| lines(app, tree, room.height)).into(),
    };
    // The notice has its place also when there is none: if the lines had another place in the
    // column, they would forget how far they were scrolled.
    column![head(app, Side::Files, "Files", tools), path, space().height(sp::S1), notice, lines].into()
}

/// The lines of the tree that show. A folder can have thousands.
fn lines<'a>(app: &'a App, tree: &'a Tree, height: f32) -> Element<'a, Message> {
    app.height.set(height);
    let rows = tree.rows();
    let count = rows.len();
    // Folding a folder can leave less than what it was scrolled by.
    let top = app.top.min((count as f32 * ROW - height).max(0.0));
    let first = ((top / ROW) as usize).saturating_sub(SPARE);
    let last = (((top + height) / ROW).ceil() as usize + SPARE).min(count);
    let mut shown = column![space().height(first as f32 * ROW)];
    for row in rows.into_iter().skip(first).take(last - first) {
        shown = shown.push(one(app, row));
    }
    let shown = shown.push(space().height((count - last) as f32 * ROW)).padding([0.0, TIGHT]);
    scrolling(TREE, shown).on_scroll(|at| Message::Scrolled(at.absolute_offset().y)).height(Length::Fill).into()
}

fn one<'a>(app: &App, row: Row<'a>) -> Element<'a, Message> {
    let p = PALETTE;
    let indent = || space().width(row.depth as f32 * INDENT);
    let plain = |content| {
        container(row![indent(), space().width(SMALL_ICON + 2.0 * sp::S1), content].align_y(Alignment::Center))
            .padding([0.0, TIGHT])
            .center_y(ROW)
            .clip(true)
            .into()
    };
    match row.what {
        Line::Reading => plain(short("Reading…", ts::CAPTION, p.ink_muted)),
        Line::Empty => plain(short("Empty", ts::CAPTION, p.ink_muted)),
        Line::Problem(why) => {
            let words = container(short(why, ts::CAPTION, p.status_error));
            let whole = container(styled(why, ts::CAPTION)).max_width(TEXT_MAX).padding([sp::S1, sp::S2]);
            let whole = whole.style(floating(p.surface_raised, Some(p.line), radius::SM, shadow::RAISED));
            plain(tooltip(words, whole, tooltip::Position::Bottom).into())
        }
        Line::More(count) => plain(short(format!("Only the first {count}. There may be more."), ts::CAPTION, p.ink_muted)),
        Line::Entry { path, entry, is_open, is_selected } => {
            let is_folder = entry.kind == What::Dir;
            let fold: Element<'_, Message> = match (is_folder, is_open) {
                (true, true) => drawn(OPEN, SMALL_ICON, p.ink_muted).into(),
                (true, false) => icon(Icon::Chevron, SMALL_ICON, p.ink_muted).into(),
                (false, _) => space().width(SMALL_ICON).into(),
            };
            let glyph = drawn(if is_folder { FOLDER } else { FILE }, SMALL_ICON, if is_folder { p.accent } else { p.ink_muted });
            let mut content = row![indent(), fold, glyph, short(entry.name.as_str(), ts::CAPTION, p.ink)].spacing(sp::S1);
            if entry.is_link {
                content = content.push(short(format!("→ {}", entry.target), ts::CAPTION, p.ink_muted));
            }
            let is_focused = is_selected && app.is_focused(Control::Tree);
            let content = content.align_y(Alignment::Center);
            row_button(content, ROW, TIGHT, radius::SM.into(), is_selected, is_focused, Some(Message::Entry(path)))
        }
    }
}

fn middle(app: &App) -> Element<'_, Message> {
    let mut column = Column::new().height(Length::Fill);
    let banner = match &app.state {
        State::SignedOut => {
            let home = widgets::push("Go to Home", Kind::Secondary, false, Message::Press(Control::Home));
            Some(widgets::banner(Icon::Lock, "You're signed out.".into(), "Sign in on Home, then come back here.".into(), Some(home)))
        }
        State::Lost(why) => {
            let strong = format!("Can't reach {}.", app.access.server.host());
            Some(widgets::banner(Icon::Alert, strong, format!("{why}. Rebase keeps trying."), None))
        }
        State::Connecting | State::Connected => None,
    };
    if let Some(banner) = banner {
        column = column.push(container(banner).padding(sp::S4));
    }
    let p = PALETTE;
    let (glyph, title, text) = match app.tree().and_then(Tree::selected) {
        Some((path, entry)) if entry.kind == What::File => (FILE, entry.name.as_str(), about(path, entry)),
        _ => (FOLDER, "No file is open", "Choose one on the left.".to_owned()),
    };
    let words = styled(text, ts::BODY).color(p.ink_muted).align_x(Alignment::Center).wrapping(Wrapping::WordOrGlyph);
    let title = styled(title, ts::TITLE).align_x(Alignment::Center).wrapping(Wrapping::WordOrGlyph);
    let content = column![drawn(glyph, sp::S8, p.ink_muted), title, container(words).max_width(TEXT_MAX)];
    column.push(center(content.spacing(sp::S3).align_x(Alignment::Center)).padding(sp::S4)).into()
}

fn about(path: &str, entry: &Entry) -> String {
    let link = if entry.is_link { format!("\nA link to {}", entry.target) } else { String::new() };
    format!("{path}\n{}{link}\n\nRebase can't open files yet.", bytes(entry.size))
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

fn tools(app: &App) -> Element<'_, Message> {
    if !app.layout.is_open(Side::Tools) {
        return rail(app, Side::Tools, "Tools", space().into());
    }
    column![head(app, Side::Tools, "Tools", vec![]), note("There are no tools yet.")].into()
}

fn status(app: &App) -> Element<'_, Message> {
    let p = PALETTE;
    let content: Element<'_, Message> = if let Some(problem) = &app.problem {
        widgets::alert(problem, ts::CAPTION)
    } else if let Some((path, entry)) = app.tree().and_then(Tree::selected) {
        let mut line = row![short_wide(path, ts::CAPTION, p.ink_muted)].spacing(sp::S4);
        if entry.kind == What::File {
            line = line.push(short(bytes(entry.size), ts::CAPTION, p.ink_muted));
        }
        line.into()
    } else {
        space().into()
    };
    container(content).padding([0.0, sp::S3]).center_y(STATUS_HEIGHT).width(Length::Fill).clip(true).into()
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

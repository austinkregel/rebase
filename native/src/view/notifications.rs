//! Notifications: those at the bottom right, the bell, and the list behind it. As in today's
//! Rebase: `src/components/NotificationToasts.vue` and `src/plugins/notifications/`.

use std::time::SystemTime;

use iced::widget::{Column, button, column, container, keyed, mouse_area, opaque, pin, row, space, stack};
use iced::{Alignment, Border, Color, Element, Fill, Padding};
use sunday_kit::widgets::ring;

use super::status::HEIGHT;
use crate::app::{App, Control, Message, NOTIFICATIONS, card as id_of};
use crate::front::Action;
use crate::look::{self, BODY, MICRO, SMALL, Tone, Tool, dot, icon, rounded};
use crate::machines::{Alert, Alerts};
use crate::notifications::{Level, Message as Says, Notification};
use crate::paint;

const WIDTH: f32 = 384.0;
/// The list is never higher.
const HIGHEST: f32 = 448.0;
/// How many lines of one show at the bottom right. The list has them all.
const LINES: f32 = 6.0;
const CORNER: f32 = 8.0;

fn says(message: Says) -> Message {
    Message::Notification(message)
}

fn color(level: Level) -> Color {
    match level {
        Level::Success => paint::green(),
        Level::Warning => paint::yellow(),
        Level::Error => paint::red(),
    }
}

/// What a machine has alerts about, for the machine that is chosen.
fn alerts(app: &App) -> Option<&Alerts> {
    app.machines.alerts(app.machines.get(app.machine()?)?)
}

/// Those that show for a while. Nothing while the list is open, as they are in it.
pub fn showing(app: &App) -> Element<'_, Message> {
    let mut all: Vec<&Notification> = app.notifications.showing().collect();
    // The newest is the nearest to the bell.
    all.reverse();
    let cards = all.into_iter().map(|it| {
        let content = opaque(container(card(it, true, false)).style(rounded(paint::elevated(), Some(paint::line()), CORNER)));
        (it.id, mouse_area(content).on_enter(says(Says::Over(it.id, true))).on_exit(says(Says::Over(it.id, false))).into())
    });
    let cards = container(keyed::Column::with_children(cards).spacing(8)).max_width(WIDTH);
    container(cards).align_right(Fill).align_bottom(Fill).padding(Padding { bottom: HEIGHT + 15.0, ..Padding::new(16.0) }).into()
}

/// The button in the line at the bottom, with how many are new.
pub fn bell(app: &App) -> Element<'_, Message> {
    // Where the number begins, over the corner of the bell.
    const OVER: f32 = 14.0;
    let alerts = alerts(app);
    let worst = app.notifications.worst();
    let tone = match (worst, alerts) {
        (Some(Level::Error), _) | (_, Some(Alerts { has_critical: true, .. })) => paint::red(),
        (Some(Level::Warning), _) | (_, Some(_)) => paint::yellow(),
        _ => paint::subtle(),
    };
    let button = look::tool(icon::BELL, "Notifications", Tool::Medium, tone, app.is_focused(Control::Bell), Some(Message::Press(Control::Bell)));
    let (mark, width): (Element<'_, Message>, f32) = match app.notifications.unread() {
        0 if alerts.is_some() => (dot(6.0, tone), 6.0),
        0 => return button,
        count => {
            let count = if count > 99 { "99+".to_owned() } else { count.to_string() };
            let width = look::width(&count, MICRO) + 8.0;
            let back = if tone == paint::subtle() { paint::accent() } else { tone };
            (container(look::words(count, MICRO, paint::bg())).center_x(width).style(rounded(back, None, 6.0)).into(), width)
        }
    };
    let button = container(button).padding(Padding { right: (OVER + width - 24.0).max(0.0), ..Padding::ZERO });
    stack![button, pin(mark).x(OVER)].into()
}

/// The list, over the bell.
pub fn all(app: &App, chosen: Option<u64>) -> Element<'_, Message> {
    let away = mouse_area(space().width(Fill).height(Fill)).on_press(Message::Choose(Action::Nothing)).on_right_press(Message::Choose(Action::Nothing));
    let (list, alerts) = (app.notifications.all(), alerts(app).map(Alerts::all).unwrap_or_default());
    let clear = (!list.is_empty()).then(|| look::push("Clear all", false, says(Says::Clear)));
    let head = row![look::words("Notifications", BODY, paint::fg()).width(Fill)].push(clear).align_y(Alignment::Center);
    let mut content = Column::new().spacing(4).padding(Padding { right: look::BAR + 4.0, ..Padding::new(8.0) });
    if list.is_empty() && alerts.is_empty() {
        content = content.push(container(look::words("You're all caught up", SMALL, paint::subtle())).center_x(Fill).padding([24, 4]));
    }
    let name = |name| container(look::capitals(name, MICRO, paint::subtle())).padding([2, 4]);
    if !alerts.is_empty() {
        content = content.push(name("System")).extend(alerts.iter().map(alert));
        if !list.is_empty() {
            content = content.push(name("Recent"));
        }
    }
    content = content.extend(list.iter().map(|it| {
        let is_chosen = chosen == Some(it.id);
        container(card(it, false, is_chosen)).id(id_of(it.id)).into()
    }));
    let content = column![container(head).center_y(36.0).padding([0, 12]), look::line_across(), look::scrolling(NOTIFICATIONS, content)];
    let panel = container(container(content).padding(1).style(look::raised)).max_width(WIDTH).max_height(HIGHEST);
    let placed = container(opaque(panel)).align_right(Fill).align_bottom(Fill).padding(Padding { bottom: HEIGHT + 7.0, right: 10.0, left: 10.0, top: 10.0 });
    stack![opaque(away), placed].into()
}

/// Something that the log of the machine's system has.
fn alert(it: &Alert) -> Element<'_, Message> {
    let tone = match it.severity.as_str() {
        "critical" | "error" => Tone::Danger,
        "warning" => Tone::Warning,
        _ => Tone::Plain,
    };
    let many = (it.count > 1).then(|| look::words(format!("×{}", it.count), MICRO, paint::subtle()));
    let head = row![look::badge(it.severity.to_uppercase(), tone), look::words(it.category.replace('_', " ").to_uppercase(), MICRO, paint::subtle()).width(Fill)];
    let content = column![head.push(many).spacing(6).align_y(Alignment::Center), long(&it.message, paint::fg())].spacing(4);
    container(content).padding([8, 10]).width(Fill).style(rounded(paint::surface(), Some(paint::line()), CORNER)).into()
}

fn long(words: &str, color: Color) -> iced::widget::Text<'_> {
    look::words(words, SMALL, color).width(Fill).wrapping(iced::widget::text::Wrapping::WordOrGlyph)
}

/// One of them. At the bottom right it has less room, and is only put away.
fn card(it: &Notification, is_for_a_while: bool, is_chosen: bool) -> Element<'_, Message> {
    let drawing = match it.level {
        Level::Success => icon::DONE,
        Level::Warning => icon::CAREFUL,
        Level::Error => icon::WRONG,
    };
    let title = look::words(it.title.as_str(), BODY, paint::fg()).width(Fill).wrapping(iced::widget::text::Wrapping::WordOrGlyph);
    let age = look::words(it.age(SystemTime::now()), MICRO, paint::subtle());
    let mut content = column![row![title, age].spacing(8).align_y(Alignment::Center)].spacing(4).width(Fill);
    if !it.body.is_empty() {
        let body = container(long(&it.body, paint::muted())).clip(true);
        content = content.push(if is_for_a_while { body.max_height(LINES * SMALL.height) } else { body });
    }
    if is_for_a_while && is_long(&it.body) {
        let more = button(look::words("Show more", MICRO, paint::accent())).padding(0).on_press(Message::Press(Control::Bell)).style(|_, _| button::Style::default());
        content = content.push(more);
    }
    content = content.push(look::capitals(it.source, MICRO, paint::subtle()));
    let (does, message) = if is_for_a_while { ("Put it away", Says::PutAway(it.id)) } else { ("Remove", Says::Drop(it.id)) };
    let close = look::tool(icon::CLOSE, does, Tool::Bare, paint::subtle(), false, Some(says(message)));
    let whole = container(row![container(look::icon(drawing, 16.0, color(it.level))).padding([1, 0]), content, close].spacing(10)).padding(10).width(Fill);
    let whole = if is_for_a_while { whole } else { whole.style(|_| container::Style { border: Border { color: paint::line(), width: 1.0, radius: CORNER.into() }, ..container::Style::default() }) };
    ring(whole, CORNER.into(), true, is_chosen.then_some(paint::accent()))
}

/// Whether it needs more lines than show at the bottom right.
fn is_long(body: &str) -> bool {
    // Beside the icon and the button, with the room between and around them.
    let letters = (WIDTH - 72.0) / look::width("m", SMALL);
    body.lines().map(|line| (line.chars().count() as f32 / letters).ceil().max(1.0)).sum::<f32>() > LINES
}

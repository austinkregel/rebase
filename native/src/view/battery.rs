//! What Sunday says about the battery over any session (its design's BatteryNotice), in
//! Rebase's look. An empty battery ends Rebase too.

use iced::widget::{column, container, opaque, row};
use iced::{Element, Fill, Padding};
use sunday_kit::battery::{Notice, words};

use crate::app::{App, Message};
use crate::look::{self, BODY, SMALL, Tool, icon};
use crate::paint;

const WIDTH: f32 = 420.0;

pub fn notice(app: &App) -> Option<Element<'_, Message>> {
    let notice = app.battery.notice()?;
    let (drawing, color, closes) = match notice {
        Notice::Low(_) => (icon::CAREFUL, paint::yellow(), true),
        Notice::Critical(_) => (icon::WRONG, paint::red(), true),
        Notice::Ending(..) => (icon::WRONG, paint::red(), false),
        Notice::Cancelled(_) => (icon::CHARGING, paint::green(), false),
    };
    let (strong, more) = words(notice);
    let content = column![look::words(strong, BODY, paint::fg()), look::words(more, SMALL, paint::muted())].spacing(2);
    let close = closes.then(|| look::tool(icon::CLOSE, "Close (Esc)", Tool::Bare, paint::subtle(), false, Some(Message::CloseBattery)));
    let line = row![container(look::icon(drawing, 16.0, color)).padding([1, 0]), content].push(close).spacing(10);
    let card = opaque(container(line).padding(10).max_width(WIDTH).style(look::floating));
    Some(container(card).center_x(Fill).padding(Padding { top: 16.0, ..Padding::ZERO }).into())
}

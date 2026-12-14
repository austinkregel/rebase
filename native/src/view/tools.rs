//! The column on the right, for the terminals and what else comes.

use iced::widget::{column, container, row};
use iced::{Alignment, Element};

use super::{fold, rail, terminal};
use crate::app::{App, Message};
use crate::layout::Side;
use crate::look::{self, SMALL};
use crate::paint;

const HEAD: f32 = 22.0;

pub fn view(app: &App) -> Element<'_, Message> {
    if !app.layout.is_open(Side::Tools) {
        return rail(app, Side::Tools, iced::widget::space().into());
    }
    let head = row![fold(app, Side::Tools), look::capitals("tools", SMALL, paint::subtle())].spacing(6).align_y(Alignment::Center);
    column![container(head).padding([0, 8]).center_y(HEAD), look::line_across(), terminal::list(app)].into()
}

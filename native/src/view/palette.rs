//! The command palette. As in today's Rebase: `src/components/CommandPalette.vue`.

use iced::widget::{Column, button, column, container, mouse_area, opaque, responsive, row, space, stack};
use iced::{Alignment, Color, Element, Fill, Length, Padding};

use crate::app::{COMMANDS, Message, PALETTE};
use crate::front::Action;
use crate::look::{self, BODY, MICRO, ROUND, SMALL, TITLE, filled, rounded};
use crate::paint;
use crate::palette::{Command, Palette};

const WIDEST: f32 = 576.0;
/// How far down it is, for each pixel of the window's height.
const DOWN: f32 = 0.12;

pub fn view(palette: &Palette) -> Element<'_, Message> {
    responsive(move |window| {
        let dark = mouse_area(container(space().width(Fill).height(Fill)).style(filled(Color { a: 0.4, ..Color::BLACK })))
            .on_press(Message::Choose(Action::Nothing))
            .on_right_press(Message::Choose(Action::Nothing));
        let top = (window.height * DOWN).round();
        let content = container(opaque(panel(palette))).max_width(WIDEST);
        let placed = container(content).center_x(Fill).padding(Padding { top, ..Padding::new(16.0) });
        stack![opaque(dark), placed].into()
    })
    .into()
}

fn panel(palette: &Palette) -> Element<'_, Message> {
    const FIELD: f32 = 40.0;
    let field = look::bare_entry(PALETTE, "Type a command…", &palette.typed, TITLE, [0, 12].into()).on_input(Message::Wanted).on_submit(Message::Answered);
    let found = palette.found();
    let list: Element<'_, Message> = if found.len() == 0 {
        container(look::words("No matching commands", BODY, paint::subtle())).padding([8, 12]).into()
    } else {
        let height = found.len().min(Palette::SHOWN) as f32 * Palette::ROW + 2.0 * Palette::PAD;
        let lines = found.enumerate().map(|(at, command)| one(command, palette.chosen == at));
        // As much of it as the window has room for.
        container(look::scrolling(COMMANDS, Column::with_children(lines).padding([Palette::PAD, 0.0]))).max_height(height).into()
    };
    let content = column![container(field).center_y(FIELD), look::line_across(), list];
    container(content).padding(1).style(look::raised).into()
}

fn one(command: &Command, is_chosen: bool) -> Element<'_, Message> {
    let keys = (!command.keys.is_empty()).then(|| container(look::words(command.keys.as_str(), MICRO, paint::subtle())).padding([0, 4]).style(rounded(paint::elevated(), Some(paint::line()), ROUND)));
    let content = row![
        look::words(format!("{}:", command.group), SMALL, paint::subtle()),
        look::short_wide(command.name.as_str(), BODY, if is_chosen { paint::fg() } else { paint::muted() }),
    ];
    button(container(content.push(keys).spacing(8).align_y(Alignment::Center)).center_y(Fill))
        .width(Fill)
        .height(Length::Fixed(Palette::ROW))
        .padding([0, 12])
        .style(move |_, status| {
            let background = match status {
                _ if is_chosen => Some(Color { a: 0.15, ..paint::accent() }),
                button::Status::Hovered | button::Status::Pressed => Some(paint::hover()),
                button::Status::Active | button::Status::Disabled => None,
            };
            button::Style { background: background.map(Into::into), ..button::Style::default() }
        })
        .on_press_with(|| Message::Choose(command.action.clone()))
        .into()
}

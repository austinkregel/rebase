//! What stands in front of the window: a menu, or a question.

use iced::widget::{Column, Row, button, column, container, mouse_area, opaque, pin, responsive, space, stack};
use iced::{Border, Color, Element, Length, Shadow, Vector};
use sunday_kit::widgets::ring;

use crate::app::{ANSWER, App, Message};
use crate::front::{Action, Front, Item, Kind, Menu, Question};
use crate::look::{self, ACCENT, BG, BODY, ELEVATED, FG, HOVER, LINE, MUTED, RED, ROUND, SUBTLE, TITLE, rounded};

const MENU: &str = "menu";
/// How wide a question is at most.
const WIDEST: f32 = 384.0;

pub fn view(app: &App) -> Element<'_, Message> {
    match &app.front {
        None => space().into(),
        Some(Front::Menu(it)) => responsive(move |window| {
            let (at, size) = it.place(window, look::width("m", BODY));
            let away = mouse_area(space().width(Length::Fill).height(Length::Fill)).on_press(Message::Choose(Action::Nothing)).on_right_press(Message::Choose(Action::Nothing));
            let menu = container(menu(it)).width(size.width).height(size.height).padding(1).style(look::floating);
            stack![opaque(away), pin(opaque(menu)).x(at.x).y(at.y)].into()
        })
        .into(),
        Some(Front::Question(it)) => {
            let dark = Color { a: 0.4, ..Color::BLACK };
            opaque(container(question(it, app.is_by_key())).center(Length::Fill).padding(16).style(look::filled(dark)))
        }
    }
}

fn menu(menu: &Menu) -> Element<'_, Message> {
    let mut items = Column::new().padding([Menu::PAD, 0.0]);
    for (at, item) in menu.items.iter().enumerate() {
        if item.starts {
            items = items.push(container(look::line_across()).center_y(Menu::LINE));
        }
        items = items.push(one(item, menu.chosen == Some(at)));
    }
    look::scrolling(MENU, items).into()
}

fn one(item: &Item, is_chosen: bool) -> Element<'_, Message> {
    let color = if item.is_off { SUBTLE } else if item.is_dangerous { RED } else { MUTED };
    button(container(look::short(item.label.as_str(), BODY, color)).center_y(Length::Fill))
        .width(Length::Fill)
        .height(Menu::ITEM)
        .padding([0, 12])
        .style(move |_, status| {
            let is_lit = is_chosen || matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style { background: is_lit.then_some(HOVER.into()), ..button::Style::default() }
        })
        .on_press_maybe((!item.is_off).then(|| Message::Choose(item.action.clone())))
        .into()
}

fn question(question: &Question, is_by_key: bool) -> Element<'_, Message> {
    let mut answers = Row::new().spacing(8);
    for (at, (label, kind, action)) in question.answers.iter().enumerate() {
        answers = answers.push(answer(label, *kind, is_by_key && question.chosen == at, action));
    }
    let field: Element<'_, Message> = match &question.field {
        Some(value) => {
            let field = look::entry(ANSWER, "", value, BODY, [5, 8].into(), Some(LINE)).on_input(Message::Answer).on_submit(Message::Answered);
            container(field).padding(iced::Padding { top: 8.0, ..iced::Padding::ZERO }).into()
        }
        None => space().into(),
    };
    let content = column![
        look::words(question.asks.as_str(), TITLE, FG),
        field,
        container(look::words(question.says.as_str(), BODY, MUTED)).padding(iced::Padding { top: 8.0, bottom: 16.0, ..iced::Padding::ZERO }),
        container(answers).align_right(Length::Fill),
    ];
    let shadow = Shadow { color: Color { a: 0.5, ..Color::BLACK }, offset: Vector::new(0.0, 12.0), blur_radius: 32.0 };
    container(content)
        .padding(16)
        .max_width(WIDEST)
        .style(move |theme| container::Style { shadow, ..rounded(ELEVATED, Some(LINE), 8.0)(theme) })
        .into()
}

fn answer<'a>(label: &'a str, kind: Kind, is_focused: bool, action: &Action) -> Element<'a, Message> {
    let message = Message::Choose(action.clone());
    let back = match kind {
        Kind::Plain => return look::push(label, is_focused, message),
        Kind::Main => ACCENT,
        Kind::Danger => RED,
    };
    let control = button(look::words(label, BODY, BG)).padding([5, 11]).on_press(message).style(move |_, status| {
        let color = if status == button::Status::Hovered { Color { a: 0.9, ..back } } else { back };
        button::Style { background: Some(color.into()), border: Border { radius: ROUND.into(), ..Border::default() }, ..button::Style::default() }
    });
    ring(control, ROUND.into(), false, is_focused.then_some(FG))
}

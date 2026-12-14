//! The settings, in the column with the files (`src/components/EditorSettingsForm.vue`).

use iced::widget::{Column, Row, button, column, container, row, slider, space};
use iced::{Alignment, Border, Color, Element, Event, Length, Padding};
use sunday_kit::widgets::ring;

use crate::app::{ACCENT, App, SettingChange as Change, Control, FORM, Message, THEMES, setting_row};
use crate::around::Around;
use crate::look::{self, BODY, ROUND, SMALL, Tool, icon, rounded};
use crate::paint;
use crate::settings::{SCALE_STEP, SCALES, Setting, Switch, Tint};

/// How high a setting is, and how far from the next one.
const HEIGHT: f32 = 24.0;
const GAP: f32 = 8.0;

pub fn view(app: &App) -> Element<'_, Message> {
    let scale = column![name_and("UI scale", look::words(format!("{}%", app.scale_shown()), BODY, paint::muted()).into()), scale(app)];
    let appearance = [
        (Setting::Scale, scale.spacing(2).into()),
        (Setting::Theme, name_and("Theme", theme(app))),
        (Setting::Accent, name_and("Accent", accents(app))),
        (Setting::OwnAccent, name_and("Custom accent", own_accent(app))),
    ];
    let editor = [
        (Setting::FontSize, name_and("Font size", stepper(app, Setting::FontSize, app.settings.font_size))),
        (Setting::TabSize, name_and("Tab size", stepper(app, Setting::TabSize, app.settings.tab_size))),
    ];
    let switches = Switch::ALL.map(|it| (Setting::Is(it), name_and(it.name(), switch(app, it))));
    let form = column![
        look::section("appearance", None, vec![]),
        look::line_across(),
        rows(appearance),
        look::line_across(),
        look::section("editor", None, vec![]),
        look::line_across(),
        rows(editor.into_iter().chain(switches)),
    ];
    look::scrolling(FORM, form).height(Length::Fill).into()
}

fn rows<'a>(all: impl IntoIterator<Item = (Setting, Element<'a, Message>)>) -> Element<'a, Message> {
    let rows = all.into_iter().map(|(setting, content)| container(content).id(setting_row(setting)).into());
    // Beside the bar there is room for the line around what the keyboard is on.
    let pad = Padding { top: 10.0, bottom: 10.0, left: 12.0, right: look::BAR + 8.0 };
    Column::with_children(rows).spacing(GAP).padding(pad).into()
}

fn name_and<'a>(name: &'a str, control: Element<'a, Message>) -> Element<'a, Message> {
    row![look::short_wide(name, BODY, paint::fg()), control].spacing(12).height(HEIGHT).align_y(Alignment::Center).into()
}

fn says(change: Change) -> Message {
    Message::Setting(change)
}

/// The line around what the keyboard is on.
fn ringed<'a>(app: &App, setting: Setting, corner: f32, control: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    ring(control, corner.into(), false, app.is_focused(Control::Setting(setting)).then_some(paint::accent()))
}

fn scale(app: &App) -> Element<'_, Message> {
    const HANDLE: f32 = 6.0;
    let slider = slider(SCALES.0..=SCALES.1, app.scale_shown(), |scale| says(Change::Scaling(scale)))
        .step(SCALE_STEP)
        .on_release(says(Change::Scaled))
        .height(2.0 * HANDLE)
        .style(|_, _| slider::Style {
            rail: slider::Rail { backgrounds: (paint::accent().into(), paint::line().into()), width: 4.0, border: Border { radius: 2.0.into(), ..Border::default() } },
            handle: slider::Handle { shape: slider::HandleShape::Circle { radius: HANDLE }, background: paint::accent().into(), border_width: 0.0, border_color: Color::TRANSPARENT },
        });
    // With the pointer over it, it would take the arrow keys and the wheel from the window.
    let slider = Around::new(slider).without(|event| matches!(event, Event::Keyboard(_) | Event::Mouse(iced::mouse::Event::WheelScrolled { .. })));
    ringed(app, Setting::Scale, HANDLE, slider)
}

fn theme(app: &App) -> Element<'_, Message> {
    let content = row![look::words(app.settings.theme.name(), BODY, paint::fg()), look::icon(icon::OPEN, 12.0, paint::subtle())];
    let button = button(content.spacing(6).align_y(Alignment::Center)).padding([2, 8]).on_press(Message::Press(Control::Setting(Setting::Theme)));
    let button = button.style(|_, status| button::Style {
        background: Some(if status == button::Status::Hovered { paint::hover() } else { paint::elevated() }.into()),
        border: Border { color: paint::line(), width: 1.0, radius: ROUND.into() },
        ..button::Style::default()
    });
    ringed(app, Setting::Theme, ROUND, container(button).id(THEMES))
}

/// The colours that are offered. The one there is has a brighter edge.
fn accents(app: &App) -> Element<'_, Message> {
    const SIZE: f32 = 16.0;
    let one = |tint: Tint| {
        let edge = if app.settings.accent == tint { paint::fg() } else { paint::line() };
        let control = button(space()).width(SIZE).height(SIZE).on_press(says(Change::Accent(tint))).style(move |_, status| button::Style {
            background: Some(Color::from(tint).into()),
            border: Border { color: if status == button::Status::Hovered { paint::fg() } else { edge }, width: 1.5, radius: (SIZE / 2.0).into() },
            ..button::Style::default()
        });
        look::hint(control, tint.to_string())
    };
    ringed(app, Setting::Accent, SIZE / 2.0, Row::with_children(Tint::ALL.map(one)).spacing(6))
}

fn own_accent(app: &App) -> Element<'_, Message> {
    let shown = app.accent.clone().unwrap_or_else(|| app.settings.accent.to_string());
    let line = if app.is_no_accent() { paint::red() } else { paint::line() };
    let field = look::entry(ACCENT, "#rrggbb", &shown, SMALL, [4, 6].into(), Some(line)).width(62);
    let field = field.on_input(|typed| says(Change::Typed(typed))).on_submit(says(Change::Taken));
    let shows = container(space()).width(16).height(16).style(rounded(paint::accent(), Some(paint::line()), ROUND));
    row![shows, field].spacing(6).align_y(Alignment::Center).into()
}

fn stepper(app: &App, setting: Setting, value: u8) -> Element<'_, Message> {
    let tool = |drawing, back| {
        let step = app.settings.can_step(setting, back).then(|| says(Change::Step { setting, back }));
        let color = if step.is_some() { paint::muted() } else { paint::line() };
        look::plain_tool(drawing, Tool::Bare, color, false, step)
    };
    let value = container(look::words(value.to_string(), BODY, paint::fg())).center_x(24);
    let content = row![tool(icon::LESS, true), value, tool(icon::ADD, false)].spacing(2).align_y(Alignment::Center);
    ringed(app, setting, ROUND, container(content).padding([1, 3]).style(rounded(paint::elevated(), Some(paint::line()), ROUND)))
}

fn switch(app: &App, switch: Switch) -> Element<'_, Message> {
    const SIZE: (f32, f32) = (28.0, 16.0);
    const KNOB: f32 = 12.0;
    const PAD: f32 = (SIZE.1 - KNOB) / 2.0;
    let (is_on, setting) = (app.settings.is(switch), Setting::Is(switch));
    let knob = container(space()).width(KNOB).height(KNOB).style(rounded(paint::bg(), None, KNOB / 2.0));
    let before = if is_on { SIZE.0 - 2.0 * PAD - KNOB } else { 0.0 };
    let control = button(row![space().width(before), knob]).width(SIZE.0).height(SIZE.1).padding(PAD).on_press(Message::Press(Control::Setting(setting)));
    let control = control.style(move |_, _| button::Style {
        background: Some(if is_on { paint::accent() } else { paint::active() }.into()),
        border: Border { radius: (SIZE.1 / 2.0).into(), ..Border::default() },
        ..button::Style::default()
    });
    ringed(app, setting, SIZE.1 / 2.0, control)
}

//! Rebase's own look: the colours, the type scale and the small parts of its design system, as
//! the app in this repository has them (`src/style.css`, `src/components/ui/`). And the editor
//! that is set up with them (`src/cm/theme.ts`).

use std::sync::Once;

use iced::advanced::widget::Id;
use iced::font::Weight;
use iced::border::Radius;
use iced::widget::text::{IntoFragment, LineHeight, Wrapping};
use iced::widget::{Row, Text, button, container, row, scrollable, space, svg, text, text_input, tooltip};
use iced::{Alignment, Border, Color, Element, Font, Length, Padding, Theme, color, theme};
use iced_code_editor::{CodeEditor, FoldMarkers, IndentStyle, Style, from_iced_theme, register_syntax_theme};
use sunday_kit::style::{FALLBACK, face};
use sunday_kit::terminal::{Look, Typeface};
use sunday_kit::widgets::ring;

use crate::paint;
use crate::settings::Switch;

pub const MONO: &str = "JetBrains Mono";
pub const FONT: Font = Font::with_name(MONO);
pub const FONTS: [&[u8]; 3] = [
    include_bytes!("../fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../fonts/JetBrainsMono-Italic.ttf"),
    include_bytes!("../fonts/JetBrainsMono-SemiBold.ttf"),
];

/// What a terminal is drawn with: the app's palette for it (`src/components/Terminal.vue`).
pub fn terminal() -> Look {
    let [regular, ..] = FONTS;
    let size = f32::from(paint::now().font_size);
    Look {
        typeface: Typeface::new(MONO, ttf_parser::Face::parse(regular, 0).expect("the embedded fonts are whole")),
        bold: Weight::Semibold,
        fallback: Some(Typeface::new(FALLBACK, face(FALLBACK))),
        size,
        // What the font itself asks for.
        line_height: (size * 1.32).round(),
        margin: 8.0,
        foreground: paint::fg(),
        background: paint::bg(),
        cursor: paint::accent(),
        selection: Color { a: 0.2, ..paint::accent() },
        found: Color { a: 0.33, ..color!(0xe0af68) },
        found_here: Color { a: 0.33, ..color!(0x7aa2f7) },
        ansi: [
            paint::hover(), paint::red(), paint::green(), paint::yellow(), paint::accent(), color!(0xbb9af7), color!(0x7dcfff), paint::fg(),
            paint::subtle(), color!(0xff899d), color!(0xb9f27c), color!(0xff9e64), color!(0xa9c1ff), color!(0xd4b8ff), color!(0xa4daff), Color::WHITE,
        ],
    }
}

/// A step of the type scale.
#[derive(Debug, Clone, Copy)]
pub struct Type {
    pub size: f32,
    pub height: f32,
}

/// Badges and figures.
pub const MICRO: Type = Type { size: 9.0, height: 12.0 };
/// Labels in capitals, and what belongs to something else.
pub const SMALL: Type = Type { size: 11.0, height: 15.0 };
/// Nearly everything.
pub const BODY: Type = Type { size: 12.5, height: 18.0 };
pub const TITLE: Type = Type { size: 13.0, height: 20.0 };
/// The name in the empty middle.
pub const NAME: Type = Type { size: 18.0, height: 25.0 };

/// How far apart the letters of a label in capitals are, for each pixel of their size.
const TRACKING: f32 = 0.1;
pub const ROUND: f32 = 4.0;

/// The icons, from Heroicons (icons/LICENSE).
pub mod icon {
    macro_rules! icons {
        ($($name:ident = $file:literal)*) => { $(pub const $name: &[u8] = include_bytes!(concat!("../icons/", $file, ".svg"));)* };
    }
    icons! {
        ADD = "plus" BOTTOM = "chevron-double-down" CLEAR = "trash" PREVIOUS = "chevron-up" NEW_TERMINAL = "terminal"
        NEW_FILE = "document-plus" NEW_FOLDER = "folder-plus"
        PREVIEW = "eye" SOURCE = "code" PICTURE = "photo" LARGER = "arrows-out" SMALLER = "arrows-in"
        BELL = "bell" DONE = "check-circle" CAREFUL = "exclamation-triangle" WRONG = "exclamation-circle"
        AGAIN = "arrow-path" UP = "arrow-up" CHARGING = "bolt" OPEN = "chevron-down" CLOSED = "chevron-right" CLOSE = "close"
        BRANCH = "branch" EDIT = "pencil-square" PROJECT = "viewfinder-circle" PROJECTS = "beaker"
        FILE = "document" FILES = "files" FOLD_LEFT = "fold-left" FOLD_RIGHT = "fold-right" FOLDER = "folder"
        FOLDER_OPEN = "folder-open" HOME = "home" SEARCH = "search" SERVERS = "servers"
        SETTINGS = "cog-6-tooth" LESS = "minus" TERMINAL = "terminal-outline" THERMOMETER = "thermometer"
    }
}

pub fn theme() -> Theme {
    let palette = theme::Palette { background: paint::bg(), text: paint::fg(), primary: paint::accent(), success: paint::green(), warning: paint::yellow(), danger: paint::red() };
    Theme::custom(paint::now().theme.name(), palette)
}

/// Rebase's own, and Sunday's for what those have no shape for.
fn fonts() -> impl Iterator<Item = &'static [u8]> {
    let others = sunday_kit::style::FONTS.into_iter().filter(|(family, ..)| *family == FALLBACK);
    FONTS.into_iter().chain(others.map(|(_, _, bytes)| bytes))
}

pub fn settings() -> iced::Settings {
    iced::Settings { fonts: fonts().map(Into::into).collect(), default_font: FONT, ..iced::Settings::default() }
}

/// iced loads a program's fonts with its first window. An editor measures its font when it is
/// made, so without this it could go by the width of another one.
pub fn load_fonts() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let mut system = iced::advanced::graphics::text::font_system().write().expect("the font system");
        for font in fonts() {
            system.load_font(font.into());
        }
    });
}

const CODE: &str = "rebase";
const SELECTION: Color = color!(0x1f3a5f);

/// The colours around the code, and the name of those in it.
pub fn editor_style() -> Style {
    Style {
        background: paint::bg(),
        text_color: paint::fg(),
        gutter_background: paint::bg(),
        gutter_border: paint::bg(),
        line_number_color: paint::subtle(),
        scrollbar_background: Color::TRANSPARENT,
        scroller_color: paint::active(),
        current_line_highlight: if paint::now().is(Switch::ActiveLine) { paint::active() } else { Color::TRANSPARENT },
        whitespace_color: paint::line(),
        indent_guide_color: paint::line(),
        search_match_color: color!(0x3b4261),
        search_match_current_color: Color { a: 0.5, ..paint::yellow() },
        selection_color: SELECTION,
        bracket_match_color: color!(0x2a3950),
        syntax_theme_name: Some(CODE),
        ..from_iced_theme(&theme())
    }
}

/// An editor set up as Rebase's is, with what the person set.
pub fn editor(text: &str, syntax: &str) -> CodeEditor {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| register_syntax_theme(CODE, include_str!("../themes/rebase.tmTheme")).expect("it comes with the program"));
    load_fonts();
    let mut editor = CodeEditor::new(text, syntax);
    editor.set_font(FONT);
    // Always on: a very long line is then read by scrolling down, like many lines.
    editor.set_wrap_enabled(true);
    editor.set_show_whitespace(false);
    // Rebase has none, and on long lines they take minutes (docs/editor.md).
    editor.set_bracket_pair_colorization_enabled(false);
    // The window has one for everything.
    editor.set_command_palette_enabled(false);
    dress(&mut editor);
    editor
}

/// Gives an editor what is set now.
pub fn dress(editor: &mut CodeEditor) {
    let settings = paint::now();
    let size = f32::from(settings.font_size);
    editor.set_theme(editor_style());
    editor.set_font_size(size, false);
    // Whole pixels, so that rows are exactly where they belong also millions of pixels down:
    // rounding makes them jump by one there.
    editor.set_line_height((size * 1.4).round());
    editor.set_tab_width(settings.tab_size.into());
    editor.set_indent_style(if settings.is(Switch::Tabs) { IndentStyle::Tab } else { IndentStyle::Spaces(settings.tab_size) });
    editor.set_line_numbers_enabled(settings.is(Switch::LineNumbers));
    editor.set_fold_markers(if settings.is(Switch::Folding) { FoldMarkers::Always } else { FoldMarkers::Never });
    editor.set_bracket_match_highlight_enabled(settings.is(Switch::Brackets));
    editor.set_auto_close_brackets(settings.is(Switch::ClosesBrackets));
}

pub fn words<'a>(content: impl IntoFragment<'a>, style: Type, color: Color) -> Text<'a> {
    text(content).size(style.size).line_height(LineHeight::Absolute(style.height.into())).font(FONT).color(color)
}

/// How wide a letter is for each pixel of its size. They are all the same.
pub const LETTER: f32 = 0.6;

/// How wide words are on one line.
pub fn width(content: &str, style: Type) -> f32 {
    content.chars().count() as f32 * style.size * LETTER
}

/// As much of a name as fits in this width, with a mark if that isn't all.
pub fn fitted(content: &str, style: Type, room: f32) -> String {
    // A little more is no reason to leave out a letter.
    let fits = (room / (style.size * LETTER) + 0.1) as usize;
    if content.chars().count() <= fits {
        return content.to_owned();
    }
    content.chars().take(fits.saturating_sub(1)).chain(std::iter::once('…')).collect()
}

/// The same for a path, of which the end says the most.
pub fn fitted_path(content: &str, style: Type, room: f32) -> String {
    let (fits, count) = ((room / (style.size * LETTER) + 0.1) as usize, content.chars().count());
    if count <= fits {
        return content.to_owned();
    }
    std::iter::once('…').chain(content.chars().skip(count + 1 - fits.max(1))).collect()
}

/// Words on one line. What doesn't fit is cut off.
pub fn short<'a, M: 'a>(content: impl IntoFragment<'a>, style: Type, color: Color) -> Element<'a, M> {
    container(words(content, style, color).wrapping(Wrapping::None)).clip(true).into()
}

/// The same, pushing what comes after it to the end of the line.
pub fn short_wide<'a, M: 'a>(content: impl IntoFragment<'a>, style: Type, color: Color) -> Element<'a, M> {
    container(words(content, style, color).wrapping(Wrapping::None)).width(Length::Fill).clip(true).into()
}

/// A label in capitals, with more room between the letters. iced can't space letters, so each
/// is a text of its own: for a word or two.
pub fn capitals<'a, M: 'a>(label: &str, style: Type, color: Color) -> Element<'a, M> {
    let letters = label.to_uppercase().chars().map(|letter| words(letter.to_string(), style, color).into()).collect();
    Row::from_vec(letters).spacing(style.size * TRACKING).into()
}

pub fn icon<'a>(drawing: &'static [u8], size: f32, color: Color) -> svg::Svg<'a> {
    icon_that_lights(drawing, size, color, color)
}

/// An icon that has another colour under the pointer.
fn icon_that_lights<'a>(drawing: &'static [u8], size: f32, color: Color, over: Color) -> svg::Svg<'a> {
    svg(svg::Handle::from_memory(drawing)).width(size).height(size).style(move |_, status| svg::Style {
        color: Some(match status {
            svg::Status::Idle => color,
            svg::Status::Hovered => over,
        }),
    })
}

pub fn filled(color: Color) -> impl Fn(&Theme) -> container::Style {
    rounded(color, None, 0.0)
}

pub fn rounded(color: Color, line: Option<Color>, radius: f32) -> impl Fn(&Theme) -> container::Style {
    let border = line.map_or(Border::default(), |color| Border { color, width: 1.0, ..Border::default() });
    move |_| container::Style { background: Some(color.into()), border: Border { radius: radius.into(), ..border }, ..container::Style::default() }
}

/// What lies over the window: menus, and words about what is under the pointer. It has no shadow:
/// without a GPU, iced draws the whole shadow again whenever a part of the window is drawn again,
/// and what is around it gets darker each time.
pub fn floating(theme: &Theme) -> container::Style {
    rounded(paint::elevated(), Some(paint::line()), 6.0)(theme)
}

/// What the rest of the window waits for. Without a shadow too.
pub fn raised(theme: &Theme) -> container::Style {
    rounded(paint::elevated(), Some(paint::line()), 8.0)(theme)
}

pub fn line_across<'a, M: 'a>() -> Element<'a, M> {
    container(space().width(Length::Fill).height(1)).style(filled(paint::line())).into()
}

/// A round mark that says with its colour how something is.
pub fn dot<'a, M: 'a>(size: f32, color: Color) -> Element<'a, M> {
    container(space().width(size).height(size)).style(rounded(color, None, size / 2.0)).into()
}

/// Shows words while the pointer rests on something.
pub fn hint<'a, M: 'a>(on: impl Into<Element<'a, M>>, says: impl IntoFragment<'a>) -> Element<'a, M> {
    const WIDEST: f32 = 420.0;
    let says = container(words(says, SMALL, paint::muted()).wrapping(Wrapping::WordOrGlyph)).max_width(WIDEST).padding([4, 8]).style(floating);
    tooltip(on, says, tooltip::Position::Bottom).gap(4).into()
}

/// The sizes of buttons with only an icon. With one the pointer makes a chip of it; a bare one
/// only lights up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    /// 14 pixels.
    Small,
    /// 16 pixels.
    Medium,
    /// 14 pixels, bare.
    Bare,
}

pub fn tool<'a, M: Clone + 'a>(drawing: &'static [u8], does: &'a str, tool: Tool, color: Color, focused: bool, message: Option<M>) -> Element<'a, M> {
    hint(plain_tool(drawing, tool, color, focused, message), does)
}

/// The same without words, where what is around it has some.
pub fn plain_tool<'a, M: Clone + 'a>(drawing: &'static [u8], tool: Tool, color: Color, focused: bool, message: Option<M>) -> Element<'a, M> {
    let (size, pad) = match tool {
        Tool::Small => (14.0, 4.0),
        Tool::Medium => (16.0, 4.0),
        Tool::Bare => (14.0, 2.0),
    };
    let over = if color == paint::subtle() { paint::fg() } else { color };
    let is_bare = tool == Tool::Bare;
    let control = button(icon_that_lights(drawing, size, color, over))
        .padding(pad)
        .style(move |_, status| {
            let background = (status == button::Status::Hovered && !is_bare).then_some(paint::hover().into());
            button::Style { background, border: Border { radius: ROUND.into(), ..Border::default() }, ..button::Style::default() }
        })
        .on_press_maybe(message);
    ring(control, ROUND.into(), false, focused.then_some(paint::accent()))
}

/// One of the things that a column can show. The one that does has a line below it.
pub fn part<'a, M: Clone + 'a>(drawing: &'static [u8], name: &'a str, height: f32, is_shown: bool, focused: bool, message: M) -> Element<'a, M> {
    const WIDTH: f32 = 26.0;
    const LINE_HEIGHT: f32 = 2.0;
    let color = if is_shown { paint::fg() } else { paint::subtle() };
    let drawing = container(icon_that_lights(drawing, 18.0, color, if is_shown { paint::fg() } else { paint::muted() })).center(Length::Fill);
    let line = container(space().width(Length::Fill).height(LINE_HEIGHT)).style(filled(if is_shown { paint::accent() } else { Color::TRANSPARENT }));
    let control = button(iced::widget::column![drawing, line]).width(WIDTH).height(height).padding(0).on_press(message).style(|_, _| button::Style::default());
    hint(ring(control, ROUND.into(), true, focused.then_some(paint::accent())), name)
}

/// Part of a list that can be pressed, as wide as the list.
pub fn row_button<'a, M: Clone + 'a>(content: impl Into<Element<'a, M>>, height: f32, pad: Padding, is_active: bool, focused: bool, message: M) -> Element<'a, M> {
    let control = button(container(content).center_y(Length::Fill).clip(true))
        .width(Length::Fill)
        .height(height)
        .padding(pad)
        .style(move |_, status| {
            let background = match status {
                _ if is_active => Some(paint::active()),
                button::Status::Hovered | button::Status::Pressed => Some(paint::hover()),
                button::Status::Active | button::Status::Disabled => None,
            };
            button::Style { background: background.map(Into::into), ..button::Style::default() }
        })
        .on_press(message);
    ring(control, Radius::default(), true, focused.then_some(paint::accent()))
}

/// The head of a list: its name, and what can be done with it.
pub fn section<'a, M: 'a>(name: &str, drawing: Option<&'static [u8]>, tools: Vec<Element<'a, M>>) -> Element<'a, M> {
    const HEIGHT: f32 = 29.0;
    let mut content = Row::new().spacing(6).align_y(Alignment::Center);
    if let Some(drawing) = drawing {
        content = content.push(icon(drawing, 16.0, paint::subtle()));
    }
    let content = content.push(capitals(name, SMALL, paint::subtle()));
    let tools = Row::from_vec(tools).spacing(4).align_y(Alignment::Center);
    container(row![content, space().width(Length::Fill), tools].align_y(Alignment::Center)).padding([0, 10]).center_y(HEIGHT).into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Warning,
    Danger,
}

/// A word or a number in a small box.
pub fn badge<'a, M: 'a>(says: impl IntoFragment<'a>, tone: Tone) -> Element<'a, M> {
    let (color, back) = match tone {
        Tone::Plain => (paint::muted(), paint::line()),
        Tone::Warning => (paint::yellow(), Color { a: 0.2, ..paint::yellow() }),
        Tone::Danger => (paint::red(), Color { a: 0.2, ..paint::red() }),
    };
    container(words(says, MICRO, color)).padding([0, 4]).style(rounded(back, None, ROUND)).into()
}

/// A field to type into. `pad` leaves room for an icon at the start.
pub fn entry<'a, M: Clone + 'a>(id: &'static str, hint: &str, value: &str, style: Type, pad: Padding, line: Option<Color>) -> text_input::TextInput<'a, M> {
    text_input(hint, value)
        .id(id)
        .size(style.size)
        .font(FONT)
        .line_height(LineHeight::Absolute(style.height.into()))
        .padding(pad)
        .style(move |_, status| {
            let color = match (line, status) {
                (Some(line), _) if line == paint::red() => line,
                (_, text_input::Status::Focused { .. }) => paint::accent(),
                (Some(line), _) => line,
                (None, _) => Color::TRANSPARENT,
            };
            text_input::Style {
                background: if line.is_some() { paint::elevated() } else { paint::hover() }.into(),
                border: Border { color, width: 1.0, radius: ROUND.into() },
                icon: paint::subtle(),
                placeholder: paint::subtle(),
                value: if line.is_some() { paint::fg() } else { paint::muted() },
                selection: Color { a: 0.35, ..paint::accent() },
            }
        })
}

/// A field that is a part of something else and has no line of its own.
pub fn bare_entry<'a, M: Clone + 'a>(id: &'static str, hint: &str, value: &str, style: Type, pad: Padding) -> text_input::TextInput<'a, M> {
    entry(id, hint, value, style, pad, None).style(|_, _| text_input::Style {
        background: Color::TRANSPARENT.into(),
        border: Border::default(),
        icon: paint::subtle(),
        placeholder: paint::subtle(),
        value: paint::fg(),
        selection: Color { a: 0.35, ..paint::accent() },
    })
}

/// The width of the bar beside something that is more than fits.
pub const BAR: f32 = 10.0;

/// Something that may be more than fits. The bar shows only when it is.
pub fn scrolling<'a, M: 'a>(id: impl Into<Id>, content: impl Into<Element<'a, M>>) -> scrollable::Scrollable<'a, M> {
    scrolled(content, scrollable::Direction::Vertical(bar())).id(id)
}

/// Something that may be wider than there is room for.
pub fn sideways<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> scrollable::Scrollable<'a, M> {
    scrolled(content, scrollable::Direction::Horizontal(bar())).width(Length::Fill)
}

pub fn bar() -> scrollable::Scrollbar {
    scrollable::Scrollbar::new().width(BAR).scroller_width(BAR)
}

fn scrolled<'a, M: 'a>(content: impl Into<Element<'a, M>>, direction: scrollable::Direction) -> scrollable::Scrollable<'a, M> {
    scrollable(content).direction(direction).style(|theme, status| {
        let (is_vertical_held, is_horizontal_held) = match status {
            scrollable::Status::Hovered { is_vertical_scrollbar_hovered: vertical, is_horizontal_scrollbar_hovered: horizontal, .. } => (vertical, horizontal),
            scrollable::Status::Dragged { is_vertical_scrollbar_dragged: vertical, is_horizontal_scrollbar_dragged: horizontal, .. } => (vertical, horizontal),
            scrollable::Status::Active { .. } => (false, false),
        };
        let mut style = scrollable::default(theme, status);
        for (rail, is_held) in [(&mut style.vertical_rail, is_vertical_held), (&mut style.horizontal_rail, is_horizontal_held)] {
            rail.background = None;
            rail.scroller = scrollable::Scroller {
                background: if is_held { paint::subtle() } else { paint::active() }.into(),
                border: Border { radius: (BAR / 2.0).into(), ..Border::default() },
            };
        }
        style.gap = None;
        style
    })
}

/// A line over the text that says what is special about it.
pub fn banner<'a, M: 'a>(says: impl IntoFragment<'a>, color: Color, actions: Vec<Element<'a, M>>) -> Element<'a, M> {
    let says = words(says, SMALL, color).width(Length::Fill).wrapping(Wrapping::WordOrGlyph);
    let content = row![says].extend(actions).spacing(10).align_y(Alignment::Center);
    iced::widget::column![container(content).padding([5, 10]).width(Length::Fill).style(filled(paint::surface())), line_across()].into()
}

/// The button with words that does what most people want.
pub fn main_push<'a, M: Clone + 'a>(label: &'a str, color: Color, focused: bool, message: M) -> Element<'a, M> {
    let control = button(words(label, BODY, paint::bg()).wrapping(Wrapping::None)).padding([5, 11]).on_press(message).style(move |_, status| {
        let color = if status == button::Status::Hovered { Color { a: 0.9, ..color } } else { color };
        button::Style { background: Some(color.into()), border: Border { radius: ROUND.into(), ..Border::default() }, ..button::Style::default() }
    });
    ring(control, ROUND.into(), false, focused.then_some(paint::fg()))
}

/// A button with words.
pub fn push<'a, M: Clone + 'a>(label: &'a str, focused: bool, message: M) -> Element<'a, M> {
    let control = button(words(label, BODY, paint::muted()).wrapping(Wrapping::None)).padding([4, 10]).on_press(message).style(|_, status| button::Style {
        background: (status == button::Status::Hovered).then_some(paint::hover().into()),
        border: Border { color: paint::line(), width: 1.0, radius: ROUND.into() },
        ..button::Style::default()
    });
    ring(control, ROUND.into(), false, focused.then_some(paint::accent()))
}

/// A button with a word that is on or off.
pub fn toggle<'a, M: Clone + 'a>(label: &'a str, does: &'a str, is_on: bool, message: M) -> Element<'a, M> {
    let control = button(words(label, MICRO, if is_on { paint::accent() } else { paint::subtle() })).padding([2, 6]).on_press(message).style(move |_, _| button::Style {
        background: is_on.then_some(Color { a: 0.1, ..paint::accent() }.into()),
        border: Border { radius: ROUND.into(), ..Border::default() },
        ..button::Style::default()
    });
    hint(control, does)
}

/// A size as a person would say it.
pub fn bytes(count: u64) -> String {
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
    fn names_are_shortened_to_their_room() {
        for (name, room, shown) in [("large.php", 67.5, "large.php"), ("large.php", 60.0, "large.p…"), ("日本語.txt", 30.0, "日本語…"), ("a", 0.0, "…")] {
            assert_eq!(fitted(name, BODY, room), shown);
        }
        for (room, shown) in [(62.4, "src/a.rs"), (54.6, "…c/a.rs"), (0.0, "…")] {
            assert_eq!(fitted_path("src/a.rs", BODY, room), shown);
        }
    }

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

//! Sunday's dark colours and fonts for the surroundings, and for the code as much of
//! Rebase's own palette (src/cm/theme.ts) as iced-code-editor has settings for.

use iced::{Color, Font, Theme, color, theme};
use iced_code_editor::{CodeEditor, IndentStyle, Style, TokenColors, from_iced_theme};

pub const MONO: Font = Font::with_name("Atkinson Hyperlegible Mono");
pub const SANS: Font = Font::with_name("Atkinson Hyperlegible Next");
pub const FONTS: [&[u8]; 2] = [
    include_bytes!("../fonts/AtkinsonHyperlegibleMono-Regular.ttf"),
    include_bytes!("../fonts/AtkinsonHyperlegibleNext-Regular.ttf"),
];

/// iced loads a program's fonts when its first window opens. An editor measures its font
/// when it is made, so without this it would go by the width of another font.
pub fn load_fonts() {
    let mut system = iced::advanced::graphics::text::font_system().write().expect("the font system");
    for font in FONTS {
        system.load_font(font.into());
    }
}

pub const MUTED: Color = color!(0xa9b1b8);

pub fn theme() -> Theme {
    Theme::custom(
        "Rebase",
        theme::Palette {
            background: color!(0x111417),
            text: color!(0xf1f4f6),
            primary: color!(0x8cc8f5),
            success: color!(0x9ece6a),
            warning: color!(0xff9e64),
            danger: color!(0xf7768e),
        },
    )
}

pub fn style() -> Style {
    Style {
        selection_color: color!(0x1f3a5f),
        syntax_theme_name: Some("base16-ocean.dark"),
        token_colors: TokenColors {
            key: Some(color!(0x73daca)),
            string: Some(color!(0x9ece6a)),
            number: Some(color!(0xff9e64)),
            literal: Some(color!(0xff9e64)),
            comment: Some(color!(0x7d8995)),
            punctuation: Some(color!(0x8b98a5)),
        },
        ..from_iced_theme(&theme())
    }
}

/// An editor set up the way Rebase's is by default (defaultEditorSettings).
pub fn editor(text: &str, syntax: &str) -> CodeEditor {
    let mut editor = CodeEditor::new(text, syntax);
    editor.set_theme(style());
    editor.set_font(MONO);
    editor.set_font_size(15.0, false);
    // 1.4 times the font size, as in Rebase. Whole pixels, so that rows are exactly where they
    // belong also millions of pixels down: rounding makes them jump by one there.
    editor.set_line_height(21.0);
    // Always on: a very long line is then read by scrolling down, like many lines.
    editor.set_wrap_enabled(true);
    editor.set_show_whitespace(false);
    // Rebase has none, and on long lines they take minutes (README.md).
    editor.set_bracket_pair_colorization_enabled(false);
    editor.set_indent_style(IndentStyle::Spaces(2));
    editor
}

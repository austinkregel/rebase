//! Sunday's dark colours and fonts, and Rebase's own palette for code (src/cm/theme.ts).

use std::borrow::Cow;
use std::sync::Arc;

use anyhow::Result;
use gpui::{App, AppContext, Context, Entity, SharedString, Window, px, rgb};
use gpui_component::highlighter::HighlightTheme;
use gpui_component::input::{CursorBlink, EditorState, TabSize};
use gpui_component::{Theme, ThemeMode};

pub const MONO: &str = "Atkinson Hyperlegible Mono";
pub const SANS: &str = "Atkinson Hyperlegible Next";
const FONTS: [&[u8]; 2] = [
    include_bytes!("../../editor-test/fonts/AtkinsonHyperlegibleMono-Regular.ttf"),
    include_bytes!("../../editor-test/fonts/AtkinsonHyperlegibleNext-Regular.ttf"),
];

const CODE: &str = r##"{
    "name": "Rebase", "appearance": "dark",
    "style": {
        "editor.background": "#111417", "editor.foreground": "#f1f4f6",
        "editor.active_line.background": "#1a1f24",
        "editor.line_number": "#7d8995", "editor.active_line_number": "#f1f4f6",
        "syntax": {
            "comment": { "color": "#7d8995", "font_style": "italic" },
            "comment.doc": { "color": "#7d8995", "font_style": "italic" },
            "keyword": { "color": "#bb9af7" }, "preproc": { "color": "#bb9af7" },
            "string": { "color": "#9ece6a" },
            "number": { "color": "#ff9e64" }, "boolean": { "color": "#ff9e64" }, "constant": { "color": "#ff9e64" },
            "function": { "color": "#7aa2f7" }, "title": { "color": "#7aa2f7" },
            "type": { "color": "#2ac3de" }, "constructor": { "color": "#2ac3de" }, "tag": { "color": "#2ac3de" },
            "property": { "color": "#73daca" }, "attribute": { "color": "#73daca" },
            "punctuation": { "color": "#8b98a5" }, "operator": { "color": "#8b98a5" }
        }
    }
}"##;

pub fn init(cx: &mut App) -> Result<()> {
    cx.text_system().add_fonts(FONTS.map(Cow::Borrowed).into())?;
    gpui_component::init(cx);
    let code: HighlightTheme = serde_json::from_str(CODE)?;
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        theme.background = rgb(0x111417).into();
        theme.foreground = rgb(0xf1f4f6).into();
        theme.caret = rgb(0x8cc8f5).into();
        theme.selection = rgb(0x1f3a5f).into();
        theme.font_family = SANS.into();
        theme.mono_font_family = MONO.into();
        theme.mono_font_size = px(15.);
        theme.highlight_theme = Arc::new(code);
        theme.cursor_blink = CursorBlink::steady(); // so that being idle means that all is done
    });
    languages();
    Ok(())
}

/// gpui-component has no Vue for tree-sitter. Its HTML is the nearest: it colours the
/// template, and JavaScript and CSS inside.
#[cfg(feature = "tree-sitter")]
fn languages() {
    use gpui_component::highlighter::LanguageRegistry;
    let registry = LanguageRegistry::singleton();
    let html = registry.language("html").expect("built with tree-sitter-languages");
    registry.register("vue", &html);
}

#[cfg(not(feature = "tree-sitter"))]
fn languages() {}

/// An editor set up the way Rebase's is by default (defaultEditorSettings).
pub fn editor(text: impl Into<SharedString>, language: &str, window: &mut Window, cx: &mut App) -> Entity<EditorState> {
    let (text, language) = (text.into(), language.to_owned());
    cx.new(|cx: &mut Context<EditorState>| {
        EditorState::new(window, cx)
            .language(language)
            .soft_wrap(false)
            .tab_size(TabSize { tab_size: 2, hard_tabs: false })
            .default_value(text)
    })
}

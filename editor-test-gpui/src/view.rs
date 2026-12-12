//! The editor, filling a window.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use gpui::{
    App, AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Window, WindowOptions, div,
};
use gpui_component::input::{Editor, EditorState};
use gpui_component::{ActiveTheme, Root};

use crate::{files, look};

pub struct View {
    pub editor: Entity<EditorState>,
}

impl Render for View {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(Editor::new(&self.editor).appearance(false).bordered(false).h_full())
    }
}

impl View {
    pub fn open(text: String, path: &Path, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let editor = look::editor(text, &files::syntax(path), window, cx);
        cx.new(|_| View { editor })
    }
}

pub fn read(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).with_context(|| path.display().to_string())
}

pub fn run(path: PathBuf) -> Result<()> {
    let text = read(&path)?;
    gpui_platform::application().run(move |cx| {
        look::init(cx).expect("the fonts and colours");
        let window = cx.open_window(WindowOptions::default(), move |window, cx| {
            let view = View::open(text, &path, window, cx);
            view.read(cx).editor.clone().update(cx, |editor, cx| editor.focus(window, cx));
            cx.new(|cx| Root::new(view, window, cx))
        });
        cx.spawn(async move |_| {
            window.await.expect("a window");
        })
        .detach();
    });
    Ok(())
}

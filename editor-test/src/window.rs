//! The editor in a window, with a tab for each file.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::widget::{button, column, container, row, text};
use iced::{Element, Fill, Task};
use iced_code_editor::{CodeEditor, Message as EditorMessage};

use crate::{files, look};

struct Tab {
    path: PathBuf,
    editor: CodeEditor,
}

struct Window {
    tabs: Vec<Tab>,
    current: usize,
    /// How long the editor took over its last message that changed something.
    last: Duration,
    note: String,
}

#[derive(Debug, Clone)]
enum Message {
    Editor(usize, EditorMessage),
    Tab(usize),
}

pub fn run(paths: Vec<PathBuf>) -> Result<(), Box<dyn std::error::Error>> {
    // Read before there is a window, so that a wrong name is an error here.
    let texts: Vec<(PathBuf, String)> = paths
        .into_iter()
        .map(|path| match std::fs::read_to_string(&path) {
            Ok(text) => Ok((path, text)),
            Err(e) => Err(format!("{}: {e}", path.display())),
        })
        .collect::<Result<_, _>>()?;
    let start = move || {
        let tabs: Vec<Tab> = texts
            .iter()
            .map(|(path, text)| Tab { path: path.clone(), editor: look::editor(text, &files::syntax(path)) })
            .collect();
        tabs[0].editor.request_focus();
        Window { tabs, current: 0, last: Duration::ZERO, note: String::new() }
    };
    iced::application(start, Window::update, Window::view)
        .title("Editor test")
        .theme(|_: &Window| look::theme())
        .settings(iced::Settings {
            default_font: look::SANS,
            ..iced::Settings::default()
        })
        .run()?;
    Ok(())
}

impl Window {
    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Tab(i) => {
                self.tabs[self.current].editor.lose_focus();
                self.current = i;
                self.tabs[i].editor.request_focus();
                Task::none()
            }
            Message::Editor(i, EditorMessage::WriteRequested) => {
                // Only the request is tried here: nothing is written.
                self.note = format!("{} asked to be saved ({} bytes)", name(&self.tabs[i]), self.tabs[i].editor.content().len());
                Task::none()
            }
            Message::Editor(i, message) => {
                let start = Instant::now();
                let task = self.tabs[i].editor.update(&message);
                if !matches!(message, EditorMessage::Tick) {
                    self.last = start.elapsed();
                }
                task.map(move |m| Message::Editor(i, m))
            }
        }
    }

    fn view(&self) -> Element<'_, Message> {
        let tabs = row(self.tabs.iter().enumerate().map(|(i, tab)| {
            let label = if tab.editor.is_modified() { format!("{} •", name(tab)) } else { name(tab) };
            button(text(label).size(14))
                .padding([6, 12])
                .style(if i == self.current { button::primary } else { button::text })
                .on_press(Message::Tab(i))
                .into()
        }))
        .spacing(4);
        let tab = &self.tabs[self.current];
        let (line, column) = tab.editor.cursor_position();
        let status = format!(
            "{}   Line {}, column {}   Last change took {:.1} ms   {}",
            tab.editor.syntax_name(),
            line + 1,
            column + 1,
            self.last.as_secs_f64() * 1000.0,
            self.note
        );
        let i = self.current;
        column![
            container(tabs).padding(6),
            container(tab.editor.view().map(move |m| Message::Editor(i, m))).height(Fill),
            container(text(status).size(14).color(look::MUTED)).padding([6, 12]),
        ]
        .into()
    }
}

fn name(tab: &Tab) -> String {
    tab.path.file_name().unwrap_or(tab.path.as_os_str()).to_string_lossy().into_owned()
}

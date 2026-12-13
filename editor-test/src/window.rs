//! The editor in a window, with a tab for each file.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::widget::{Space, button, column, container, row, stack, text};
use iced::{Center, Element, Fill, Right, Task};
use iced_code_editor::Message as EditorMessage;

use crate::bar::{Bar, Moved};
use crate::document::{Document, HEAD, Piece, Position, Request, WHOLE};
use crate::source::{self, NotSaved, Read, Saved, Source};
use crate::{files, look};

/// After this long without moving the scrollbar, the text there is read.
const PAUSE: Duration = Duration::from_millis(150);

struct Tab {
    source: Source,
    document: Document,
    /// Where the scrollbar was dragged to, until the text there is shown.
    dragged: Option<f64>,
    is_dragging: bool,
    /// Counts the moves, to notice a pause.
    moves: usize,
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
    Read(usize, Request, Result<Read, String>),
    Save(usize),
    Saved(usize, String, Result<Saved, NotSaved>),
    DropChanges(usize),
    Bar(usize, Moved),
    BarPaused(usize, usize),
    LoadWhole(usize),
    Stop(usize),
    TryAgain(usize),
}

/// Opens a file: reads its start, or all of it when it is small.
pub fn open(source: &Source) -> Result<Document, String> {
    let mut start = source.read(&[Piece::File(0..HEAD)])?;
    if start.size <= WHOLE && start.size > HEAD {
        start = source.read(&[Piece::File(0..WHOLE)])?;
    }
    Document::open(start, &files::syntax(&source.path)).map_err(|e| format!("{}: {e}", source.path.display()))
}

pub fn run(paths: Vec<PathBuf>, delay: Duration) -> Result<(), Box<dyn std::error::Error>> {
    // Before there is a window, so that a wrong name is an error here. And once more inside,
    // because iced can ask for the start again.
    for path in &paths {
        open(&Source { path: path.clone(), delay: Duration::ZERO })?;
    }
    let start = move || {
        let tabs: Vec<Tab> = paths
            .iter()
            .filter_map(|path| {
                let source = Source { path: path.clone(), delay };
                let document = open(&source).inspect_err(|e| eprintln!("{e}")).ok()?;
                Some(Tab { source, document, dragged: None, is_dragging: false, moves: 0 })
            })
            .collect();
        let mut window = Window { tabs, current: 0, last: Duration::ZERO, note: String::new() };
        let reads = (0..window.tabs.len()).map(|i| window.read(i)).collect::<Vec<_>>();
        let focus = window.focus(0);
        (window, Task::batch(reads.into_iter().chain([focus])))
    };
    iced::application(start, Window::update, Window::view)
        .title("Editor test")
        .theme(|_: &Window| look::theme())
        .settings(iced::Settings { default_font: look::SANS, ..iced::Settings::default() })
        .run()?;
    Ok(())
}

impl Window {
    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Tab(i) => {
                self.tabs[self.current].document.editor.lose_focus();
                self.current = i;
                self.focus(i)
            }
            Message::Editor(i, EditorMessage::WriteRequested) | Message::Save(i) => {
                let tab = &mut self.tabs[i];
                let Some(patch) = tab.document.save() else { return Task::none() };
                let what = format!("{} with {} of new text", name(tab), count(patch.size(), "byte"));
                let save = tab.source.clone().save(patch);
                Task::perform(save, move |saved| Message::Saved(i, what.clone(), saved))
            }
            Message::Saved(i, what, saved) => {
                if saved.is_ok() {
                    self.note = format!("Saved {what}");
                }
                self.tabs[i].document.saved(saved);
                self.read(i)
            }
            Message::DropChanges(i) => {
                self.tabs[i].document.drop_changes();
                self.read(i)
            }
            Message::Editor(i, message) => {
                let start = Instant::now();
                let task = self.tabs[i].document.update(&message);
                if !matches!(message, EditorMessage::Tick) {
                    self.last = start.elapsed();
                }
                Task::batch([task.map(move |m| Message::Editor(i, m)), self.read(i)])
            }
            Message::Read(i, request, read) => {
                let start = Instant::now();
                let tab = &mut self.tabs[i];
                tab.document.received(&request, read);
                if !tab.is_dragging && !tab.document.is_going() {
                    tab.dragged = None;
                }
                self.last = start.elapsed();
                self.read(i)
            }
            Message::Bar(i, Moved::To(at)) => {
                let tab = &mut self.tabs[i];
                tab.dragged = Some(at);
                tab.is_dragging = true;
                tab.moves += 1;
                if tab.document.show_if_loaded(at) {
                    return self.read(i);
                }
                let moves = tab.moves;
                Task::perform(source::pause(PAUSE), move |()| Message::BarPaused(i, moves))
            }
            Message::BarPaused(i, moves) => {
                let tab = &mut self.tabs[i];
                if tab.is_dragging
                    && tab.moves == moves
                    && let Some(at) = tab.dragged
                {
                    tab.document.jump(at);
                }
                self.read(i)
            }
            Message::Bar(i, Moved::Released) => {
                let tab = &mut self.tabs[i];
                tab.is_dragging = false;
                if let Some(at) = tab.dragged {
                    tab.document.jump(at);
                }
                if !tab.document.is_going() {
                    tab.dragged = None;
                }
                self.read(i)
            }
            Message::LoadWhole(i) => {
                self.tabs[i].document.load_whole();
                self.read(i)
            }
            Message::Stop(i) => {
                let tab = &mut self.tabs[i];
                tab.document.stop();
                tab.dragged = None;
                self.read(i)
            }
            Message::TryAgain(i) => {
                self.tabs[i].document.try_again();
                self.read(i)
            }
        }
    }

    /// Gives a tab's editor the keyboard, as a click into it would.
    fn focus(&mut self, i: usize) -> Task<Message> {
        let Some(tab) = self.tabs.get_mut(i) else { return Task::none() };
        tab.document.editor.request_focus();
        tab.document.update(&EditorMessage::CanvasFocusGained).map(move |m| Message::Editor(i, m))
    }

    /// Starts reading whatever the document needs now.
    fn read(&mut self, i: usize) -> Task<Message> {
        let Tab { source, document, .. } = &mut self.tabs[i];
        let reads = std::iter::from_fn(|| document.next_read()).map(|request| {
            let read = source.clone().fetch(request.pieces.clone());
            Task::perform(read, move |read| Message::Read(i, request.clone(), read))
        });
        Task::batch(reads.collect::<Vec<_>>())
    }

    fn view(&self) -> Element<'_, Message> {
        let tabs = row(self.tabs.iter().enumerate().map(|(i, tab)| {
            let label = if tab.document.is_modified() { format!("{} •", name(tab)) } else { name(tab) };
            button(text(label).size(14))
                .padding([6, 12])
                .style(if i == self.current { button::primary } else { button::text })
                .on_press(Message::Tab(i))
                .into()
        }))
        .spacing(4);
        let i = self.current;
        let Some(tab) = self.tabs.get(i) else { return text("No file could be opened").into() };
        let editor = tab.document.editor.view().map(move |m| Message::Editor(i, m));
        // Every layer keeps its place, so that the editor keeps its state.
        let bar = if tab.document.is_large() {
            let Position { view, size } = tab.document.position();
            let seen = view.end - view.start;
            let at = tab.dragged.unwrap_or(view.start as f64 / size.saturating_sub(seen).max(1) as f64);
            let bar = Bar { at: at.min(1.0), shown: seen as f64 / size as f64, style: look::style() };
            bar.view(move |moved| Message::Bar(i, moved))
        } else {
            Space::new().into()
        };
        column![
            container(tabs).padding(6),
            about(i, &tab.document).unwrap_or_else(|| Space::new().into()),
            container(stack![editor, container(bar).width(Fill).align_x(Right)]).height(Fill),
            container(text(self.status(tab)).size(14).color(look::MUTED)).padding([6, 12]),
        ]
        .into()
    }

    fn status(&self, tab: &Tab) -> String {
        let editor = &tab.document.editor;
        let line = editor.first_line_number().map(|first| format!("Line {}", first + editor.cursor_position().0));
        let column = tab.document.column().map(|column| format!("column {}", column + 1));
        let place = line.into_iter().chain(column).collect::<Vec<_>>().join(", ");
        let mut status = format!("{}   {place}", editor.syntax_name());
        if tab.document.is_large() {
            let Position { view, size } = tab.document.position();
            let loaded = tab.document.loaded();
            let at = tab.dragged.unwrap_or(view.start as f64 / size as f64);
            status += &format!("   {:.1} % of the file   {} loaded", at * 100.0, megabytes(loaded.end - loaded.start));
            if tab.document.is_going() {
                status += "   Loading…";
            }
        }
        if tab.document.is_saving() {
            status += "   Saving…";
        }
        format!("{status}   Last change took {:.1} ms   {}", self.last.as_secs_f64() * 1000.0, self.note)
    }
}

/// The line above the text: what is special about this file, and what to do about it.
fn about(i: usize, document: &Document) -> Option<Element<'_, Message>> {
    let load_whole = document.can_load_whole().then_some(("Load whole file", Message::LoadWhole(i)));
    let (says, action) = if document.is_stale() {
        let says = "Something else changed the file. Your changes don't fit it any more and can't be saved.";
        (says.into(), Some(("Drop them and read the file again", Message::DropChanges(i))))
    } else if let Some(error) = &document.save_error {
        (format!("Not saved: {error}"), Some(("Try again", Message::Save(i))))
    } else if let Some(error) = &document.error {
        (error.clone(), Some(("Try again", Message::TryAgain(i))))
    } else if let Some(at) = document.loading() {
        (format!("Loading the whole file: {:.0} %", at * 100.0), Some(("Stop", Message::Stop(i))))
    } else if let Some(number) = document.looking_for() {
        (format!("Looking for line {number}"), Some(("Stop", Message::Stop(i))))
    } else if !document.note.is_empty() {
        (document.note.clone(), None)
    } else if document.is_not_utf8() {
        ("Not all of the file is UTF-8 text (shown as \u{FFFD}), so it can't be edited".into(), None)
    } else if !document.is_in_parts() {
        return None;
    } else if document.selects_all_loaded() {
        ("Only the part that is loaded is selected".into(), load_whole)
    } else if document.editor.is_search_open() {
        ("Search only covers the part that is loaded".into(), load_whole)
    } else {
        (format!("{} in all, loaded in parts", megabytes(document.position().size)), load_whole)
    };
    let mut line = row![text(says).size(14).width(Fill)].spacing(12).align_y(Center).height(32);
    if let Some((label, message)) = action {
        line = line.push(button(text(label).size(14)).padding([4, 10]).style(button::secondary).on_press(message));
    }
    Some(container(line).padding([2, 12]).width(Fill).into())
}

fn count(number: usize, what: &str) -> String {
    format!("{number} {what}{}", if number == 1 { "" } else { "s" })
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / f64::from(1 << 20))
}

fn name(tab: &Tab) -> String {
    let path = &tab.source.path;
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

//! Times the editor on one file: real key and mouse events go through iced's own event
//! handling, layout and drawing, without a window. Times are for one processor core.
//!
//! The times are from an event until the editor has handed over what to draw. "paint" is
//! iced making a whole 2256×1504 picture of it, shaping the text included: in software
//! (tiny-skia), or with the GPU (wgpu) and then copying the picture back.

use std::collections::VecDeque;
use std::error::Error;
use std::path::Path;
use std::time::{Duration, Instant};

use futures::executor::block_on;
use futures::{FutureExt, StreamExt};
use iced::advanced::clipboard::{Clipboard, Kind};
use iced::advanced::renderer::{self, Headless};
use iced::advanced::widget::operation::{Operation, Outcome};
use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{self, Key, Location, Modifiers};
use iced::window::RedrawRequest;
use iced::{Element, Event, Point, Renderer, Size, Task, Theme, mouse, window};
use iced_code_editor::{CodeEditor, Message};
use iced_runtime::user_interface::{Cache, State, UserInterface};
use iced_runtime::{Action, clipboard, task};

use crate::{files, look};

const SCALE: f32 = 1.5;
const SCREEN: Size<u32> = Size::new(2256, 1504); // the Framework 13's
const SIZE: Size = Size::new(2256.0 / SCALE, 1504.0 / SCALE);
/// More rounds of messages than this from one event would mean that they never end.
const MOST_ROUNDS: usize = 50;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Default)]
struct Copied(Option<String>);

impl Clipboard for Copied {
    fn read(&self, _: Kind) -> Option<String> {
        self.0.clone()
    }
    fn write(&mut self, _: Kind, contents: String) {
        self.0 = Some(contents);
    }
}

struct Bench {
    editor: CodeEditor,
    renderer: Renderer,
    cache: Option<Cache>,
    clipboard: Copied,
    /// The editor wants another frame at once: it is still colouring.
    busy: bool,
}

fn element(editor: &CodeEditor) -> Element<'_, Message, Theme, Renderer> {
    editor.view()
}

impl Bench {
    /// Sends events and goes on until the editor has drawn what they led to.
    fn send(&mut self, events: &[Event]) -> Result<Duration> {
        let start = Instant::now();
        let cursor = mouse::Cursor::Available(Point::new(400.0, 300.0));
        let mut events = events.to_vec();
        let mut messages = Vec::new();
        for _ in 0..MOST_ROUNDS {
            let drawing = events.is_empty();
            if drawing {
                events.push(Event::Window(window::Event::RedrawRequested(Instant::now())));
            }
            let mut ui = UserInterface::build(element(&self.editor), SIZE, self.cache.take().unwrap_or_default(), &mut self.renderer);
            let (state, _) = ui.update(&events, cursor, &mut self.renderer, &mut self.clipboard, &mut messages);
            events.clear();
            if drawing && messages.is_empty() {
                ui.draw(&mut self.renderer, &look::theme(), &renderer::Style { text_color: look::theme().palette().text }, cursor);
                self.busy = matches!(state, State::Updated { redraw_request: RedrawRequest::NextFrame, .. });
                self.cache = Some(ui.into_cache());
                return Ok(start.elapsed());
            }
            self.cache = Some(ui.into_cache());
            let mut waiting: VecDeque<Message> = messages.drain(..).collect();
            for _ in 0..MOST_ROUNDS {
                let Some(message) = waiting.pop_front() else { break };
                let task = self.editor.update(&message);
                self.carry_out(task, &mut waiting)?;
            }
            if !waiting.is_empty() {
                return Err("the editor's messages don't end".into());
            }
        }
        Err("the editor keeps sending messages instead of drawing".into())
    }

    /// Does what iced would with a task's actions.
    fn carry_out(&mut self, task: Task<Message>, waiting: &mut VecDeque<Message>) -> Result<()> {
        let Some(mut actions) = task::into_stream(task) else { return Ok(()) };
        loop {
            match actions.next().now_or_never() {
                Some(None) => return Ok(()),
                None => return Err("a task waits for something".into()),
                Some(Some(Action::Output(message))) => waiting.push_back(message),
                Some(Some(Action::Widget(operation))) => {
                    let mut ui = UserInterface::build(element(&self.editor), SIZE, self.cache.take().unwrap_or_default(), &mut self.renderer);
                    let mut next: Option<Box<dyn Operation>> = Some(operation);
                    while let Some(mut operation) = next.take() {
                        ui.operate(&self.renderer, operation.as_mut());
                        if let Outcome::Chain(then) = operation.finish() {
                            next = Some(then);
                        }
                    }
                    self.cache = Some(ui.into_cache());
                }
                Some(Some(Action::Clipboard(clipboard::Action::Read { channel, .. }))) => {
                    let _ = channel.send(self.clipboard.0.clone());
                }
                Some(Some(Action::Clipboard(clipboard::Action::Write { contents, .. }))) => self.clipboard.0 = Some(contents),
                Some(Some(other)) => return Err(format!("no way to do {other:?} here").into()),
            }
        }
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) -> Result<Duration> {
        let text = match &key {
            Key::Character(c) if !modifiers.command() => Some(c.clone()),
            _ => None,
        };
        self.send(&[
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)),
            Event::Keyboard(keyboard::Event::KeyPressed {
                modified_key: key.clone(),
                key,
                physical_key: Physical::Code(Code::KeyA),
                location: Location::Standard,
                modifiers,
                text,
                repeat: false,
            }),
        ])
    }

    fn named(&mut self, key: Named, modifiers: Modifiers) -> Result<Duration> {
        self.key(Key::Named(key), modifiers)
    }

    fn character(&mut self, c: char, modifiers: Modifiers) -> Result<Duration> {
        self.key(Key::Character(c.to_string().into()), modifiers)
    }

    fn click(&mut self) -> Result<Duration> {
        self.send(&[
            Event::Mouse(mouse::Event::CursorMoved { position: Point::new(400.0, 300.0) }),
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ])
    }

    /// Draws frames for as long as the editor asks for another: how many, how long in all,
    /// and the longest.
    fn settle(&mut self) -> Result<(usize, Duration, Duration)> {
        let (mut frames, mut all, mut longest) = (0, Duration::ZERO, Duration::ZERO);
        loop {
            // It notices while drawing that it isn't done, and says so in the next frame.
            let took = self.send(&[])?;
            if !self.busy {
                return Ok((frames, all, longest));
            }
            frames += 1;
            all += took;
            longest = longest.max(took);
        }
    }

    fn paint(&mut self) -> Duration {
        let start = Instant::now();
        self.renderer.screenshot(SCREEN, SCALE, look::theme().palette().background);
        start.elapsed()
    }

    /// Does something many times: the usual and the longest time to drawn, and to paint.
    fn many(&mut self, name: &str, times: usize, mut step: impl FnMut(&mut Self, usize) -> Result<Duration>) -> Result<()> {
        let mut drawn = Vec::with_capacity(times);
        let mut painted = Vec::new();
        for i in 0..times {
            drawn.push(step(self, i)?);
            if i % 10 == 0 {
                painted.push(self.paint());
            }
        }
        drawn.sort();
        painted.sort();
        println!(
            "{name:<28} {:>9.2} {:>9.2} {:>9.2}   paint {:>7.1}",
            ms(drawn[times / 2]),
            ms(drawn[times * 95 / 100]),
            ms(drawn[times - 1]),
            ms(painted[painted.len() / 2])
        );
        Ok(())
    }

    fn jump(&mut self, name: &str, key: Named) -> Result<()> {
        let first = self.named(key, Modifiers::CTRL)?;
        let (frames, all, longest) = self.settle()?;
        println!("{name:<28} {:>9.2}   then {frames} frames to colour, {:.0} ms in all, the longest {:.1} ms", ms(first), ms(all), ms(longest));
        Ok(())
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn memory() -> Result<u64> {
    let status = std::fs::read_to_string("/proc/self/status")?;
    let line = status.lines().find(|l| l.starts_with("VmRSS:")).ok_or("no VmRSS")?;
    Ok(line.split_whitespace().nth(1).ok_or("no size")?.parse::<u64>()? / 1024)
}

pub fn run(path: &Path, backend: &str) -> Result<()> {
    let text = String::from_utf8(std::fs::read(path)?)?;
    let lines = text.lines().count();
    let before = memory()?;

    let start = Instant::now();
    let editor = look::editor(&text, &files::syntax(path));
    let opened = start.elapsed();
    println!("{}: {} bytes, {lines} lines, {}", path.display(), text.len(), editor.syntax_name());
    println!("{:<28} {}", "saves what it opened", if editor.content() == text { "yes" } else { "NO, IT CHANGES THE FILE" });

    let renderer = block_on(<Renderer as Headless>::new(look::SANS, 16.0.into(), Some(backend))).ok_or_else(|| format!("no {backend} renderer here"))?;
    println!("{:<28} {}", "painted with", renderer.name());
    let mut bench = Bench { editor, renderer, cache: None, clipboard: Copied::default(), busy: false };

    println!("{:<28} {:>9.2}", "open", ms(opened));
    println!("{:<28} {:>9.2}", "first frame", ms(bench.send(&[])?));
    bench.settle()?;
    bench.click()?;
    println!("{:<28} {:>9} {:>9} {:>9}   ms", "", "usual", "95 %", "longest");

    let plain = Modifiers::empty();
    bench.many("page down", 50, |b, _| b.named(Named::PageDown, plain))?;
    bench.settle()?;
    bench.named(Named::End, plain)?;
    let typed = "let total = 12; ";
    bench.many("type near the top", 200, |b, i| b.character(typed.as_bytes()[i % typed.len()].into(), plain))?;
    bench.many("new line and back", 50, |b, i| b.named(if i % 2 == 0 { Named::Enter } else { Named::Backspace }, plain))?;
    bench.jump("to the end", Named::End)?;
    bench.many("type at the end", 200, |b, i| b.character(typed.as_bytes()[i % typed.len()].into(), plain))?;
    bench.many("page up", 50, |b, _| b.named(Named::PageUp, plain))?;
    println!("{:<28} {:>9} MB more than before it was opened", "memory, all coloured", memory()?.saturating_sub(before));

    bench.jump("to the start", Named::Home)?;
    bench.named(Named::End, plain)?;
    let edit = bench.character('/', plain)?;
    bench.settle()?;
    println!("{:<28} {:>9.2}", "type on the first line", ms(edit));
    bench.jump("to the end again", Named::End)?;

    println!("{:<28} {:>9.2}", "open search", ms(bench.character('f', Modifiers::CTRL)?));
    let start = Instant::now();
    let task = bench.editor.update(&Message::SearchQueryChanged("order".into()));
    let mut waiting = VecDeque::new();
    bench.carry_out(task, &mut waiting)?;
    bench.send(&[])?;
    println!("{:<28} {:>9.2}", "search \"order\"", ms(start.elapsed()));
    bench.named(Named::Escape, plain)?;
    bench.click()?;

    println!("{:<28} {:>9.2}", "select all", ms(bench.character('a', Modifiers::CTRL)?));
    println!("{:<28} {:>9.2}", "copy", ms(bench.character('c', Modifiers::CTRL)?));
    let was = bench.editor.content();
    println!("{:<28} {:>9.2}", "delete all", ms(bench.named(Named::Delete, plain)?));
    let left = bench.editor.content();
    println!("{:<28} {}", "nothing is left then", if left.is_empty() { "yes".into() } else { format!("NO: {:?}", &left[..left.len().min(40)]) });
    println!("{:<28} {:>9.2}", "undo that", ms(bench.character('z', Modifiers::CTRL)?));
    println!("{:<28} {}", "undo gives it all back", if bench.editor.content() == was { "yes" } else { "NO" });
    Ok(())
}

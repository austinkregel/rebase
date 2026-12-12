//! Times the editor on one file, like ../editor-test/src/measure.rs: real key events go
//! through gpui's own event handling, layout and drawing, without a window. Background work
//! runs on real threads, as it does in a window.
//!
//! The times are from an event until the editor has handed over what to draw. "paint" is
//! gpui making a whole picture of it with the GPU and copying the picture back.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail, ensure};
use criterion::Criterion;
use criterion::measurement::WallTime;
use gpui::{
    AppContext, BenchAppContext, BenchMeasurement, BenchWindowContext, Entity, Keystroke, OperatingSystem, bench_platform, px, size,
};
use gpui_component::Root;
use gpui_component::input::EditorState;

use crate::look;
use crate::view::{View, read};

const SIZE: (f32, f32) = (2256.0 / 1.5, 1504.0 / 1.5); // the Framework 13's, at 150 %
/// Longer than the 150 ms that the highlighters wait after a key before they start.
const QUIET: Duration = Duration::from_millis(400);

pub struct Bench<'a, 'b> {
    window: BenchWindowContext<'a, 'b>,
    editor: Entity<EditorState>,
}

struct Settled {
    /// Until the last background work was done.
    busy: Duration,
    /// The longest that the editor couldn't have answered a key.
    longest: Duration,
}

/// gpui only gives a window without a screen, but with real threads, to a benchmark.
pub fn run(path: PathBuf, go: impl Fn(&mut Bench, &Path) -> Result<()>) -> Result<()> {
    let mut criterion = Criterion::default().with_measurement(BenchMeasurement::new(WallTime));
    criterion.bench_function("editor", |bencher| {
        let platform =
            bench_platform(Some(Box::new(gpui_platform::current_headless_renderer)), gpui_platform::bench_text_system());
        let cx = BenchAppContext::new(platform, None, bencher);
        match start(cx, &path, &go) {
            Ok(()) => std::process::exit(0), // once is enough
            Err(e) => {
                eprintln!("{e:#}");
                std::process::exit(1)
            }
        }
    });
    Ok(())
}

fn start(mut cx: BenchAppContext, path: &Path, go: &impl Fn(&mut Bench, &Path) -> Result<()>) -> Result<()> {
    let text = read(path)?;
    cx.update(look::init)?;
    let mut window = cx.add_empty_window();
    window.simulate_resize(size(px(SIZE.0), px(SIZE.1)));

    let before = memory()?;
    let start = Instant::now();
    let editor = window.update(|window, cx| {
        let view = View::open(text.clone(), path, window, cx);
        let editor = view.read(cx).editor.clone();
        window.replace_root(cx, |window, cx| Root::new(view, window, cx));
        editor
    });
    let opened = start.elapsed();
    let mut bench = Bench { window, editor };
    let first = bench.draw();
    let settled = bench.settle();
    println!("{}: {} bytes, {} lines", path.display(), text.len(), text.lines().count());
    println!("{:<28} {}", "saves what it opened", if bench.text() == text { "yes" } else { "NO, IT CHANGES THE FILE" });
    println!("{:<28} {:>9.2}", "open", ms(opened));
    println!("{:<28} {:>9.2}", "first frame", ms(first));
    println!("{:<28} {:>9.2}   the longest it held up keys {:.1} ms", "then busy for", ms(settled.busy), ms(settled.longest));
    println!("{:<28} {:>9} MB more than before", "memory", memory()?.saturating_sub(before));
    let editor = bench.editor.clone();
    bench.window.update(|window, cx| editor.update(cx, |editor, cx| editor.focus(window, cx)));
    bench.draw();
    go(&mut bench, path)
}

impl Bench<'_, '_> {
    fn draw(&mut self) -> Duration {
        let start = Instant::now();
        self.window.update(|window, cx| window.draw(cx).clear(cx));
        start.elapsed()
    }

    /// Presses a key and draws what it led to.
    fn key(&mut self, key: &str) -> Result<Duration> {
        let key = Keystroke::parse_with_os(key, OperatingSystem::Linux)?;
        let start = Instant::now();
        let handled = self.window.update(|window, cx| window.dispatch_keystroke(key.clone(), cx));
        self.draw();
        let took = start.elapsed();
        ensure!(handled, "nothing happened on {key:?}");
        Ok(took)
    }

    /// Does what background work has led to, if anything, and draws it.
    fn turn(&mut self) -> Duration {
        let dispatcher = self.window.app_context().foreground_executor().dispatcher().clone();
        let start = Instant::now();
        if !dispatcher.as_threaded().expect("bench_platform's").run_ready_main_tasks() {
            return Duration::ZERO;
        }
        self.draw();
        start.elapsed()
    }

    /// Waits until the editor has nothing left to do.
    fn settle(&mut self) -> Settled {
        let dispatcher = self.window.app_context().foreground_executor().dispatcher().clone();
        let start = Instant::now();
        let (mut last, mut longest) = (start, Duration::ZERO);
        while last.elapsed() < QUIET {
            let took = self.turn();
            longest = longest.max(took);
            let state = dispatcher.as_threaded().expect("bench_platform's").debug_state();
            if !took.is_zero() || !state.contains("inflight: 0,") {
                last = Instant::now();
            } else {
                std::thread::sleep(Duration::from_micros(200));
            }
        }
        Settled { busy: last - start, longest }
    }

    fn text(&self) -> String {
        self.window.read_entity(&self.editor, |editor, _| editor.text().to_string())
    }

    fn scroll(&self) -> f64 {
        self.window.read_entity(&self.editor, |editor, _| editor.scroll_y_f64())
    }

    fn paint(&mut self) -> Result<Duration> {
        let start = Instant::now();
        self.window.update(|window, _| window.render_to_image())?;
        Ok(start.elapsed())
    }

    /// Presses keys one after another: the usual and the longest time to drawn, and to paint.
    fn many(&mut self, name: &str, times: usize, key: impl Fn(usize) -> String) -> Result<()> {
        let mut drawn = Vec::with_capacity(times);
        let mut painted = Vec::new();
        let mut held_up = Duration::ZERO;
        for i in 0..times {
            drawn.push(self.key(&key(i))?);
            if i % 10 == 0 {
                painted.push(self.paint()?);
            }
            held_up = held_up.max(self.turn());
        }
        let settled = self.settle();
        drawn.sort();
        painted.sort();
        println!(
            "{name:<28} {:>9.2} {:>9.2} {:>9.2}   paint {:>7.1}   background {:>7.1}, busy for {:.0} after",
            ms(drawn[times / 2]),
            ms(drawn[times * 95 / 100]),
            ms(drawn[times - 1]),
            ms(painted[painted.len() / 2]),
            ms(held_up.max(settled.longest)),
            ms(settled.busy)
        );
        Ok(())
    }

    fn one(&mut self, name: &str, key: &str) -> Result<()> {
        let first = self.key(key)?;
        let settled = self.settle();
        println!(
            "{name:<28} {:>9.2}   then busy for {:.0} ms, the longest it held up keys {:.1} ms",
            ms(first),
            ms(settled.busy),
            ms(settled.longest)
        );
        Ok(())
    }

    fn press(&mut self, keys: &[String]) -> Result<()> {
        keys.iter().try_for_each(|key| self.key(key).map(drop))
    }

    pub fn print(&mut self, keys: &[String]) -> Result<()> {
        self.press(keys)?;
        println!("{:?}", self.text());
        Ok(())
    }

    pub fn picture(&mut self, png: &Path, keys: &[String]) -> Result<()> {
        self.press(keys)?;
        self.settle();
        self.draw();
        self.window.update(|window, _| window.render_to_image())?.save(png).context("saving the picture")
    }
}

fn typed(i: usize) -> String {
    let typed = "let total = 12; ";
    match typed.as_bytes()[i % typed.len()] {
        b' ' => "space".into(),
        c => char::from(c).to_string(),
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn memory() -> Result<u64> {
    let status = std::fs::read_to_string("/proc/self/status")?;
    let line = status.lines().find(|l| l.starts_with("VmRSS:")).context("no VmRSS")?;
    Ok(line.split_whitespace().nth(1).context("no size")?.parse::<u64>()? / 1024)
}

pub fn measure(bench: &mut Bench, _: &Path) -> Result<()> {
    println!("{:<28} {:>9} {:>9} {:>9}   ms", "", "usual", "95 %", "longest");
    bench.many("page down", 50, |_| "pagedown".into())?;
    bench.key("end")?;
    let before = bench.text();
    bench.many("type near the top", 200, typed)?;
    if bench.text().len() != before.len() + 200 {
        bail!("typing 200 characters added {}", bench.text().len() - before.len());
    }
    bench.many("new line and back", 50, |i| if i % 2 == 0 { "enter" } else { "backspace" }.into())?;
    bench.one("to the end", "ctrl-end")?;
    bench.many("type at the end", 200, typed)?;
    bench.many("page up", 50, |_| "pageup".into())?;
    bench.one("to the start", "ctrl-home")?;
    bench.key("end")?;
    bench.one("type on the first line", "/")?;
    bench.one("to the end again", "ctrl-end")?;

    let at = bench.scroll();
    bench.one("open search", "ctrl-f")?;
    for key in ["o", "r", "d", "e", "r"] {
        bench.one(&format!("search, typing \"{key}\""), key)?;
    }
    let found = bench.window.read_entity(&bench.editor, |editor, _| editor.search_session().matcher.len());
    println!("{:<28} {found:>9}", "found");
    bench.one("close search", "escape")?;
    println!("{:<28} {}", "search kept its place", if bench.scroll() == at { "yes".into() } else { format!("NO: {at} became {}", bench.scroll()) });

    let editor = bench.editor.clone();
    bench.window.update(|window, cx| editor.update(cx, |editor, cx| editor.focus(window, cx)));
    bench.draw();
    bench.one("select all", "ctrl-a")?;
    bench.one("copy", "ctrl-c")?;
    let was = bench.text();
    bench.one("delete all", "delete")?;
    let left = bench.text();
    println!("{:<28} {}", "nothing is left then", if left.is_empty() { "yes".into() } else { format!("NO: {:?}", &left[..left.len().min(40)]) });
    bench.one("undo that", "ctrl-z")?;
    println!("{:<28} {}", "undo gives it all back", if bench.text() == was { "yes" } else { "NO" });
    println!("{:<28} {:>9} MB in all", "memory at the end", memory()?);
    Ok(())
}

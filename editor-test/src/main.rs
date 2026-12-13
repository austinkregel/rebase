//! Tries iced-code-editor as the editor of a native Rebase. See README.md.

mod bar;
mod document;
mod files;
mod look;
mod measure;
mod source;
mod window;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

const USAGE: &str = "editor-test FILE...            opens the files in a window
editor-test --slow MS FILE...  the same, with reads that take that much longer
editor-test --measure FILE     times the editor on a file, without a window
editor-test --measure-gpu FILE the same, painting with the GPU
editor-test --measure-parts FILE     times reading a file of over 2 MB in parts
editor-test --make-files DIR   writes the large made-up files";

fn main() -> ExitCode {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    look::load_fonts();
    let result = match args.iter().map(|a| a.to_str()).collect::<Vec<_>>()[..] {
        [Some("--measure"), _] => measure::run(&args[1], "tiny-skia"),
        [Some("--measure-gpu"), _] => measure::run(&args[1], "wgpu"),
        [Some("--measure-parts"), _] => measure::run_in_parts(&args[1], "wgpu"),
        [Some("--make-files"), _] => files::make(&args[1]).map_err(Into::into),
        [Some("--slow"), Some(time), _, ..] => match time.parse() {
            Ok(time) => window::run(args[2..].to_vec(), Duration::from_millis(time)),
            Err(_) => Err(USAGE.into()),
        },
        [] => Err(USAGE.into()),
        [Some(first), ..] if first.starts_with("--") => Err(USAGE.into()),
        _ => window::run(args, Duration::ZERO),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

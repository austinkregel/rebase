//! Tries iced-code-editor as the editor of a native Rebase. See README.md.

mod files;
mod look;
mod measure;
mod window;

use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "editor-test FILE...            opens the files in a window
editor-test --measure FILE     times the editor on a file, without a window
editor-test --measure-gpu FILE the same, painting with the GPU
editor-test --make-files DIR   writes the large made-up files";

fn main() -> ExitCode {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    look::load_fonts();
    let result = match args.iter().map(|a| a.to_str()).collect::<Vec<_>>()[..] {
        [Some("--measure"), _] => measure::run(&args[1], "tiny-skia"),
        [Some("--measure-gpu"), _] => measure::run(&args[1], "wgpu"),
        [Some("--make-files"), _] => files::make(&args[1]).map_err(Into::into),
        [] => Err(USAGE.into()),
        [Some(first), ..] if first.starts_with("--") => Err(USAGE.into()),
        _ => window::run(args),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

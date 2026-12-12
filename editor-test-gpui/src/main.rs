//! Tries gpui-component's editor as the editor of a native Rebase. See README.md.

#[path = "../../editor-test/src/files.rs"]
#[allow(dead_code)]
mod files;
mod look;
mod measure;
mod view;

use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "editor-test-gpui FILE                        opens the file in a window
editor-test-gpui --measure FILE              times the editor on a file, without a window
editor-test-gpui --picture FILE PNG KEY...   presses keys (such as ctrl-end), then saves a picture
editor-test-gpui --keys FILE KEY...          presses keys, then prints what would be saved";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match &args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--measure", file] => measure::run(file.into(), measure::measure),
        ["--picture", file, png, keys @ ..] => {
            let (png, keys) = (PathBuf::from(png), keys.iter().map(|k| k.to_string()).collect::<Vec<_>>());
            measure::run(file.into(), move |bench, _| bench.picture(&png, &keys))
        }
        ["--keys", file, keys @ ..] => {
            let keys: Vec<String> = keys.iter().map(|k| k.to_string()).collect();
            measure::run(file.into(), move |bench, _| bench.print(&keys))
        }
        [file] if !file.starts_with("--") => view::run(file.into()),
        _ => Err(anyhow::anyhow!(USAGE)),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e:#}");
            ExitCode::FAILURE
        }
    }
}

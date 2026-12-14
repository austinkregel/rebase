//! Times Rebase's editor on a file, without a window. See docs/editor.md.

mod bench;
mod files;
mod source;

use std::path::PathBuf;
use std::process::ExitCode;

use rebase::look;

const USAGE: &str = "measure FILE               times the editor on a file
measure --parts FILE       times reading a file of over 2 MB in parts
measure --make-files DIR   writes the large made-up files";

fn main() -> ExitCode {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    look::load_fonts();
    let result = match args.iter().map(|a| a.to_str()).collect::<Vec<_>>()[..] {
        [Some("--parts"), _] => bench::run_in_parts(&args[1]),
        [Some("--make-files"), _] => files::make(&args[1]).map_err(Into::into),
        [Some(first)] if first.starts_with("--") => Err(USAGE.into()),
        [_] => bench::run(&args[0]),
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

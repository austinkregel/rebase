//! Rebase's parts. `main.rs` starts the program, and `examples/measure` times the editor with
//! the same code.
//!
//! Exactly one renderer is built in: `gpu` or `software` (Cargo.toml).

#[cfg(not(any(feature = "gpu", feature = "software")))]
compile_error!("build with exactly one renderer: --features gpu or --features software");
#[cfg(all(feature = "gpu", feature = "software"))]
compile_error!("build with exactly one renderer, not both: gpu and software are exclusive");

pub mod app;
pub mod apart;
pub mod around;
pub mod bar;
pub mod connection;
pub mod document;
pub mod files;
pub mod front;
pub mod git;
pub mod input;
pub mod keeps;
pub mod kept;
pub mod layout;
pub mod look;
pub mod machines;
pub mod middle;
pub mod notifications;
pub mod paint;
pub mod palette;
pub mod panes;
pub mod paths;
pub mod projects;
pub mod settings;
pub mod tabs;
pub mod terminals;
pub mod view;
pub mod viewers;

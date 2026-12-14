//! rebase: files, terminals and code on your own machines, in one window under Sunday.
//!
//! Environment, the same as Sunday's own programs have (README.md):
//!   SUNDAY_SERVER_URL  required; the compute-agent-server the machines are connected to.
//!   STATE_DIRECTORY    required; where Sunday keeps the sign-in, and this its layout.
//!   SUNDAY_UI_SCALE    required; logical-to-physical scale.
//!   SUNDAY_UNSAVED_FD  set by Sunday, which wants to know what closing this would lose.
//!   SUNDAY_RUN         set by Sunday, whose notices about the battery show then.
//!   RUST_LOG           log filter for env_logger (for example `info`).

use std::cell::Cell;

use rebase::app::App;
use rebase::{look, view};
use sunday_kit::environment::{access, scale};
use sunday_kit::style;
use sunday_kit::unsaved::Teller;

fn main() -> iced::Result {
    env_logger::init();
    // iced makes the window's state once, but doesn't say so.
    let teller = Cell::new(Teller::take());
    let (access, scale) = (access(), scale());
    log::info!("server {}, scale {scale}", access.server.origin());
    iced::application(move || App::new(access.clone(), teller.take(), scale), App::update, view::view)
        .title(|_: &App| String::from("Rebase"))
        .subscription(App::subscription)
        .theme(|_: &App| look::theme())
        .scale_factor(App::scale)
        .settings(look::settings())
        .window(style::window("rebase"))
        .run()
}

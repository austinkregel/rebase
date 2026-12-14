//! rebase: files, terminals and code on your own machines, in one window under Sunday.
//!
//! Environment, the same as Sunday's own programs have (README.md):
//!   SUNDAY_SERVER_URL  required; the compute-agent-server the machines are connected to.
//!   STATE_DIRECTORY    required; where Sunday keeps the sign-in, and this its layout.
//!   SUNDAY_UI_SCALE    required; logical-to-physical scale.
//!   RUST_LOG           log filter for env_logger (for example `info`).

use rebase::app::App;
use rebase::{look, view};
use sunday_kit::environment::{access, scale};
use sunday_kit::style;

fn main() -> iced::Result {
    env_logger::init();
    let (access, scale) = (access(), scale());
    log::info!("server {}, scale {scale}", access.server.origin());
    iced::application(move || App::new(access.clone()), App::update, view::view)
        .title(|_: &App| String::from("Rebase"))
        .subscription(App::subscription)
        .theme(|_: &App| look::theme())
        .scale_factor(move |_| scale)
        .settings(look::settings())
        .window(style::window("rebase"))
        .run()
}

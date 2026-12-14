//! The middle, where files will be open.

use iced::widget::text::Wrapping;
use iced::widget::{Column, center, column, container};
use iced::{Alignment, Element, Length};

use crate::app::{App, Control, Message};
use crate::connection::State;
use crate::files::{Entry, Kind, Tree};
use crate::look::{self, BODY, FG, NAME, SUBTLE, YELLOW};

const WIDEST: f32 = 420.0;

pub fn view(app: &App) -> Element<'_, Message> {
    let mut column = Column::new().height(Length::Fill);
    let banner = match &app.state {
        State::SignedOut => {
            let home = look::push("Go to Home", app.is_focused(Control::SignIn), Message::Press(Control::SignIn));
            Some(look::banner("You're signed out. Sign in on Home, then come back here.", YELLOW, vec![home]))
        }
        State::Lost(why) => {
            let says = format!("Can't reach {}: {why}. Rebase keeps trying.", app.access.server.host());
            Some(look::banner(says, YELLOW, vec![]))
        }
        State::Connecting | State::Connected => None,
    };
    if let Some(banner) = banner {
        column = column.push(banner);
    }
    let (name, color, says) = match app.tree().and_then(Tree::selected) {
        Some((path, entry)) if entry.kind == Kind::File => (entry.name.as_str(), FG, about(path, entry)),
        _ => ("rebase", SUBTLE, "select a file".to_owned()),
    };
    let name = look::words(name, NAME, color).align_x(Alignment::Center).wrapping(Wrapping::WordOrGlyph);
    let says = look::words(says, BODY, SUBTLE).align_x(Alignment::Center).wrapping(Wrapping::WordOrGlyph);
    let content = column![name, container(says).max_width(WIDEST)].spacing(6).align_x(Alignment::Center);
    column.push(center(content).padding(16)).into()
}

fn about(path: &str, entry: &Entry) -> String {
    let link = if entry.is_link { format!("\na link to {}", entry.target) } else { String::new() };
    format!("{path}\n{}{link}\n\nRebase can't open files yet.", bytes(entry.size))
}

/// A size as a person would say it.
fn bytes(count: u64) -> String {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    if count < 1000 {
        return if count == 1 { "1 byte".into() } else { format!("{count} bytes") };
    }
    let mut value = count as f64 / 1000.0;
    let mut unit = 0;
    // 999.95 would be written as 1000.0.
    while value >= 999.95 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_well() {
        for (count, words) in [
            (0, "0 bytes"),
            (1, "1 byte"),
            (999, "999 bytes"),
            (1_000, "1.0 KB"),
            (999_949, "999.9 KB"),
            (999_950, "1.0 MB"),
            (2_345_678_901, "2.3 GB"),
            (u64::MAX, "18446.7 PB"),
        ] {
            assert_eq!(bytes(count), words);
        }
    }
}

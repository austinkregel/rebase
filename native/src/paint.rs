//! The colours of the window, as the theme has them that is set now (`src/services/appearance.ts`).
//!
//! What is set is kept here once more, for this thread: the only one that draws. Everything that
//! is drawn asks for its colours while that is done, so nothing has to be told when they change.

use std::cell::Cell;

use iced::{Color, color};

use crate::settings::{Settings, Theme};

struct Palette {
    bg: Color,
    surface: Color,
    elevated: Color,
    hover: Color,
    active: Color,
    line: Color,
    fg: Color,
    muted: Color,
    subtle: Color,
    green: Color,
    yellow: Color,
    red: Color,
}

const MIDNIGHT: Palette = Palette {
    bg: color!(0x1e1e1e),
    surface: color!(0x262626),
    elevated: color!(0x2d2d2d),
    hover: color!(0x353535),
    active: color!(0x3e3e3e),
    line: color!(0x353535),
    fg: color!(0xe0e0e0),
    muted: color!(0xa3a3a3),
    subtle: color!(0x767676),
    green: color!(0x87a03b),
    yellow: color!(0xf08501),
    red: color!(0xff9200),
};

const DIM: Palette = Palette {
    bg: color!(0x1a1b26),
    surface: color!(0x1f2030),
    elevated: color!(0x24283b),
    hover: color!(0x292e42),
    active: color!(0x2f344d),
    line: color!(0x2f3549),
    fg: color!(0xc0caf5),
    muted: color!(0x9aa5ce),
    subtle: color!(0x565f89),
    green: color!(0x9ece6a),
    yellow: color!(0xe0af68),
    red: color!(0xf7768e),
};

const CONTRAST: Palette = Palette {
    bg: color!(0x05080d),
    surface: color!(0x0a0f16),
    elevated: color!(0x0f151e),
    hover: color!(0x161d28),
    active: color!(0x1d2632),
    line: color!(0x2b3543),
    fg: color!(0xf2f5f9),
    muted: color!(0xb9c2cd),
    subtle: color!(0x6b7682),
    green: color!(0xb9f27c),
    yellow: color!(0xf2c46a),
    red: color!(0xff8aa0),
};

thread_local! {
    static NOW: Cell<Settings> = const { Cell::new(Settings::FIRST) };
}

/// What the window is drawn with.
pub fn now() -> Settings {
    NOW.get()
}

/// From now on it is drawn with this.
pub fn with(settings: Settings) {
    NOW.set(settings);
}

fn palette() -> &'static Palette {
    match now().theme {
        Theme::Midnight => &MIDNIGHT,
        Theme::Dim => &DIM,
        Theme::Contrast => &CONTRAST,
    }
}

macro_rules! colours {
    ($($(#[$about:meta])* $name:ident)*) => { $($(#[$about])* pub fn $name() -> Color { palette().$name })* };
}

colours! {
    bg surface elevated hover active line fg muted subtle green
    /// A warning.
    yellow
    /// Something wrong.
    red
}

/// The one colour that is the person's own. It stays when the theme changes.
pub fn accent() -> Color {
    now().accent.into()
}

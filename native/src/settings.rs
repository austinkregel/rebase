//! What somebody set for this device: how the window looks, and how texts are edited. With what
//! the app has for it today (`src/services/appearance.ts`, `src/cm/setup.ts`).

use std::fmt;
use std::path::Path;

use iced::Color;
use serde::{Deserialize, Serialize};

use crate::kept::{self, Problem};

const FILE: &str = "settings.json";

/// The sizes of the window that can be chosen, in percent.
pub const SCALES: (u8, u8) = (80, 150);
pub const SCALE_STEP: u8 = 5;
/// The same for the letters in texts and terminals, in pixels.
const SIZES: (u8, u8) = (9, 28);
/// And for how many columns a tab is wide.
const TABS: (u8, u8) = (1, 8);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Midnight,
    Dim,
    Contrast,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::Midnight, Theme::Dim, Theme::Contrast];

    pub fn name(self) -> &'static str {
        match self {
            Theme::Midnight => "Midnight",
            Theme::Dim => "Dim",
            Theme::Contrast => "High contrast",
        }
    }
}

/// A colour that somebody chose, written as `#f2778a`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct Tint(u32);

impl Tint {
    /// Those that are offered.
    pub const ALL: [Tint; 6] = [Tint(0xf2778a), Tint(0x87a03b), Tint(0xf08501), Tint(0xff9200), Tint(0x48ba7d), Tint(0x2d97de)];

    /// The one that is written like this, also without its `#`.
    pub fn read(written: &str) -> Option<Tint> {
        let digits = written.trim();
        let digits = digits.strip_prefix('#').unwrap_or(digits);
        let is_one = digits.len() == 6 && digits.bytes().all(|it| it.is_ascii_hexdigit());
        is_one.then(|| Tint(u32::from_str_radix(digits, 16).expect("six digits")))
    }
}

impl fmt::Display for Tint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:06x}", self.0)
    }
}

impl From<Tint> for Color {
    fn from(Tint(it): Tint) -> Color {
        let [_, red, green, blue] = it.to_be_bytes();
        Color::from_rgb8(red, green, blue)
    }
}

impl From<Tint> for String {
    fn from(tint: Tint) -> String {
        tint.to_string()
    }
}

impl TryFrom<String> for Tint {
    type Error = String;

    fn try_from(written: String) -> Result<Tint, String> {
        Tint::read(&written).ok_or_else(|| format!("{written:?} is no colour"))
    }
}

/// What is on or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    LineNumbers,
    ActiveLine,
    Folding,
    Brackets,
    ClosesBrackets,
    Tabs,
}

impl Switch {
    pub const ALL: [Switch; 6] = [Switch::LineNumbers, Switch::ActiveLine, Switch::Folding, Switch::Brackets, Switch::ClosesBrackets, Switch::Tabs];

    pub fn name(self) -> &'static str {
        match self {
            Switch::LineNumbers => "Line numbers",
            Switch::ActiveLine => "Highlight active line",
            Switch::Folding => "Code folding gutter",
            Switch::Brackets => "Bracket matching",
            Switch::ClosesBrackets => "Auto-close brackets",
            Switch::Tabs => "Indent with tabs",
        }
    }
}

/// Everything that can be set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    Scale,
    Theme,
    Accent,
    /// The same, for a colour that isn't offered.
    OwnAccent,
    FontSize,
    TabSize,
    Is(Switch),
}

impl Setting {
    /// In the order they are shown in.
    pub fn all() -> impl Iterator<Item = Setting> {
        use Setting::{Accent, FontSize, OwnAccent, Scale, TabSize, Theme};
        [Scale, Theme, Accent, OwnAccent, FontSize, TabSize].into_iter().chain(Switch::ALL.map(Setting::Is))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// In percent of what the device has.
    pub scale: u8,
    pub theme: Theme,
    pub accent: Tint,
    pub font_size: u8,
    pub tab_size: u8,
    line_numbers: bool,
    active_line: bool,
    folding: bool,
    brackets: bool,
    closes_brackets: bool,
    tabs: bool,
}

impl Settings {
    pub const FIRST: Settings = Settings {
        scale: 100,
        theme: Theme::Midnight,
        accent: Tint::ALL[0],
        font_size: 13,
        tab_size: 2,
        line_numbers: true,
        active_line: true,
        folding: true,
        brackets: true,
        closes_brackets: true,
        tabs: false,
    };

    /// What was set last, and what is wrong if that can't be read.
    pub fn load(folder: &Path) -> (Settings, Option<String>) {
        match kept::load::<Settings>(folder, FILE) {
            Ok(settings) => (settings.unwrap_or_default().within(), None),
            Err(Problem::Damaged) => (Settings::FIRST, Some("They were damaged, so everything is as it was at first.".into())),
            Err(Problem::Unread(why)) => (Settings::FIRST, Some(why)),
        }
    }

    pub fn save(&self, folder: &Path) -> Result<(), String> {
        kept::save(folder, FILE, self).map_err(|e| e.to_string())
    }

    /// The file can be changed by hand, and a window that nobody can read has no way back.
    fn within(self) -> Settings {
        let scale = self.scale.clamp(SCALES.0, SCALES.1);
        Settings {
            scale: scale - scale % SCALE_STEP,
            font_size: self.font_size.clamp(SIZES.0, SIZES.1),
            tab_size: self.tab_size.clamp(TABS.0, TABS.1),
            ..self
        }
    }

    pub fn is(&self, switch: Switch) -> bool {
        match switch {
            Switch::LineNumbers => self.line_numbers,
            Switch::ActiveLine => self.active_line,
            Switch::Folding => self.folding,
            Switch::Brackets => self.brackets,
            Switch::ClosesBrackets => self.closes_brackets,
            Switch::Tabs => self.tabs,
        }
    }

    pub fn turn(&mut self, switch: Switch) {
        let it = match switch {
            Switch::LineNumbers => &mut self.line_numbers,
            Switch::ActiveLine => &mut self.active_line,
            Switch::Folding => &mut self.folding,
            Switch::Brackets => &mut self.brackets,
            Switch::ClosesBrackets => &mut self.closes_brackets,
            Switch::Tabs => &mut self.tabs,
        };
        *it = !*it;
    }

    /// Sets the next value, or the one before. After the last one nothing changes.
    pub fn step(&mut self, setting: Setting, back: bool) {
        fn beside<T: Copy + PartialEq>(all: &[T], now: T, back: bool) -> T {
            let last = all.len() - 1;
            all[match (all.iter().position(|it| *it == now), back) {
                (Some(at), true) => at.saturating_sub(1),
                (Some(at), false) => (at + 1).min(last),
                // Somebody's own.
                (None, true) => last,
                (None, false) => 0,
            }]
        }
        let by = |value: u8, step: u8| if back { value - step } else { value + step };
        match setting {
            Setting::Scale => self.scale = by(self.scale, SCALE_STEP),
            Setting::Theme => self.theme = beside(&Theme::ALL, self.theme, back),
            Setting::Accent => self.accent = beside(&Tint::ALL, self.accent, back),
            Setting::FontSize => self.font_size = by(self.font_size, 1),
            Setting::TabSize => self.tab_size = by(self.tab_size, 1),
            Setting::OwnAccent | Setting::Is(_) => {}
        }
        *self = self.within();
    }

    /// Whether there is another value on that side.
    pub fn can_step(&self, setting: Setting, back: bool) -> bool {
        let mut next = *self;
        next.step(setting, back);
        next != *self
    }
}

impl Default for Settings {
    fn default() -> Settings {
        Settings::FIRST
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use sunday_kit::testing::temporary_directory;

    use super::*;

    #[test]
    fn what_is_set_comes_back() {
        let folder = temporary_directory("settings");
        assert_eq!(Settings::load(&folder), (Settings::FIRST, None));
        let mut settings = Settings { theme: Theme::Contrast, accent: Tint::read("ABCDEF").expect("a colour"), ..Settings::FIRST };
        Switch::ALL.into_iter().for_each(|it| settings.turn(it));
        settings.save(&folder).expect("it can be saved");
        assert_eq!(Settings::load(&folder), (settings, None));
        assert!(Switch::ALL.into_iter().all(|it| settings.is(it) != Settings::FIRST.is(it)));
    }

    #[test]
    fn a_file_changed_by_hand_is_still_one() {
        let folder = temporary_directory("settings-by-hand");
        let load = |content: &str| {
            fs::write(folder.join(FILE), content).expect("it can be written");
            Settings::load(&folder)
        };
        let (settings, problem) = load(r##"{"scale": 3, "font_size": 200, "tab_size": 0, "accent": "#48ba7d"}"##);
        assert_eq!((settings.scale, settings.font_size, settings.tab_size, problem), (80, 28, 1, None));
        assert_eq!((settings.accent, settings.theme), (Tint::ALL[4], Theme::Midnight), "what isn't there is as at first");
        assert_eq!(load(r#"{"scale": 113}"#).0.scale, 110);
        for damaged in [r#"{"theme": "pink"}"#, r#"{"accent": "pink"}"#, "{"] {
            let (settings, problem) = load(damaged);
            assert!(settings == Settings::FIRST && problem.is_some(), "{damaged}");
        }
    }

    #[test]
    fn a_colour_is_read_once_it_is_whole() {
        let cases = [("#F2778A", Some("#f2778a")), (" 00ff00 ", Some("#00ff00")), ("#f27", None), ("#f2778", None), ("##f2778", None), ("#ggffaa", None), ("+12345", None), ("ééé", None)];
        for (written, read) in cases {
            assert_eq!(Tint::read(written).map(|it| it.to_string()).as_deref(), read, "{written}");
        }
        assert_eq!(Color::from(Tint(0xff8000)), Color::from_rgb8(255, 128, 0));
    }

    #[test]
    fn steps_end_at_the_last_one() {
        let all = |setting, back| {
            let mut settings = Settings::FIRST;
            let mut count = 0;
            while settings.can_step(setting, back) {
                settings.step(setting, back);
                count += 1;
            }
            (settings, count)
        };
        assert_eq!((all(Setting::Scale, true).0.scale, all(Setting::Scale, false).0.scale), SCALES);
        assert_eq!((all(Setting::FontSize, true).0.font_size, all(Setting::FontSize, false).0.font_size), SIZES);
        assert_eq!((all(Setting::TabSize, true).0.tab_size, all(Setting::TabSize, false).0.tab_size), TABS);
        assert_eq!(all(Setting::Theme, false), (Settings { theme: Theme::Contrast, ..Settings::FIRST }, 2));
        assert_eq!((all(Setting::Accent, false).1, all(Setting::Accent, true).1), (5, 0));
        let mut own = Settings { accent: Tint(0), ..Settings::FIRST };
        own.step(Setting::Accent, true);
        assert_eq!(own.accent, Tint::ALL[5]);
    }
}

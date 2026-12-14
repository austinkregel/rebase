//! The settings: their form in the column with the files, and what follows when one changes.

use iced::advanced::widget::Id;
use iced::{Point, Rectangle, Task};

use super::{App, Control, Message};
use crate::around::{self, place_of};
use crate::files::Towards;
use crate::front::{Action, Front, Item, Menu};
use crate::layout::Part;
use crate::notifications::Level;
use crate::paint;
use crate::settings::{Setting, Settings, Theme, Tint};

/// The form, which can be scrolled.
pub const FORM: &str = "settings";
/// The button that says which theme there is.
pub const THEMES: &str = "themes";

#[derive(Debug, Clone)]
pub enum Change {
    /// The pointer moves the slider for the scale, and lets go of it.
    Scaling(u8),
    Scaled,
    /// To the next value, or the one before.
    Step { setting: Setting, back: bool },
    Accent(Tint),
    /// What is typed for the accent, and Enter there.
    Typed(String),
    Taken,
    /// The button for the themes is here.
    Themes(Rectangle),
}

/// The part of the form that is about this.
pub fn row(setting: Setting) -> Id {
    let at = Setting::all().position(|it| it == setting).expect("it is one of them");
    Id::from(format!("setting {at}"))
}

impl App {
    /// Pixels of the screen to one of the design's.
    pub fn scale(&self) -> f32 {
        self.device_scale * f32::from(self.settings.scale) / 100.0
    }

    /// What the slider for the scale shows, also while it is moved. The window only follows once
    /// it is let go: the slider would run away from the pointer.
    pub fn scale_shown(&self) -> u8 {
        self.scaling.unwrap_or(self.settings.scale)
    }

    /// Whether what was typed for the accent isn't a colour.
    pub fn is_no_accent(&self) -> bool {
        self.is_bad_accent && self.accent.as_deref().is_some_and(|typed| Tint::read(typed).is_none())
    }

    pub(super) fn change_setting(&mut self, change: Change) {
        match change {
            Change::Scaling(scale) => {
                self.focus = Some(Control::Setting(Setting::Scale));
                self.scaling = Some(scale);
            }
            Change::Scaled => {
                if let Some(scale) = self.scaling.take() {
                    self.set(|settings| settings.scale = scale);
                }
            }
            Change::Step { setting, back } => {
                self.focus = Some(Control::Setting(setting));
                self.set(|settings| settings.step(setting, back));
            }
            Change::Accent(accent) => {
                self.focus = Some(Control::Setting(Setting::Accent));
                self.set(|settings| settings.accent = accent);
            }
            Change::Typed(typed) => {
                self.focus = Some(Control::Setting(Setting::OwnAccent));
                // It shows as soon as it is one.
                if let Some(accent) = Tint::read(&typed) {
                    self.set(|settings| settings.accent = accent);
                }
                self.accent = Some(typed);
            }
            Change::Taken => {
                self.is_bad_accent = self.accent.as_deref().is_some_and(|typed| Tint::read(typed).is_none());
                if !self.is_bad_accent {
                    self.accent = None;
                }
            }
            Change::Themes(button) => {
                const BELOW: f32 = 2.0;
                let items = Theme::ALL.map(|it| Item::new(it.name(), Action::Theme(it))).to_vec();
                let mut menu = Menu::new(Point::new(button.x, button.y + button.height + BELOW), items);
                menu.chosen = Theme::ALL.iter().position(|it| *it == self.settings.theme);
                self.front = Some(Front::Menu(menu));
            }
        }
    }

    /// Changes what is set, and all that is drawn with it.
    pub(super) fn set(&mut self, change: impl FnOnce(&mut Settings)) {
        let before = self.settings;
        change(&mut self.settings);
        if self.settings == before {
            return;
        }
        paint::with(self.settings);
        self.middle.dress();
        if let Err(why) = self.settings.save(&self.access.state_directory) {
            log::error!("the settings can't be saved: {why}");
            self.tell(Level::Error, "Your settings can't be remembered", why, "Rebase");
        }
    }

    /// A button of the form, or Enter on it.
    pub(super) fn press_setting(&mut self, setting: Setting) -> Task<Message> {
        match setting {
            Setting::Theme => return place_of(THEMES).map(|button| Message::Setting(Change::Themes(button))),
            Setting::Is(switch) => self.set(|settings| settings.turn(switch)),
            Setting::Scale | Setting::Accent | Setting::OwnAccent | Setting::FontSize | Setting::TabSize => {}
        }
        Task::none()
    }

    /// The arrow keys: between the settings, and to another value.
    pub(super) fn step_setting(&mut self, setting: Setting, towards: Towards) {
        let all: Vec<Setting> = Setting::all().collect();
        let at = all.iter().position(|it| *it == setting).expect("it is one of them");
        let to = match towards {
            Towards::In | Towards::Out => {
                self.set(|settings| settings.step(setting, towards == Towards::Out));
                return;
            }
            Towards::Up => at.saturating_sub(1),
            Towards::Down => (at + 1).min(all.len() - 1),
            Towards::First => 0,
            Towards::Last => all.len() - 1,
        };
        self.focus = Some(Control::Setting(all[to]));
    }

    /// Keeps the keyboard in the form only as long as it shows, and what is typed there only as
    /// long as the keyboard is.
    pub(super) fn settle_settings(&mut self) {
        if matches!(self.focus, Some(Control::Setting(_))) && self.layout.part != Part::Settings {
            self.focus = Some(Control::Part(self.layout.part));
        }
        if self.focus != Some(Control::Setting(Setting::OwnAccent)) {
            (self.accent, self.is_bad_accent) = (None, false);
        }
    }

    /// Scrolls to what the keyboard is on now.
    pub(super) fn show_setting(&self, before: Option<Control>) -> Task<Message> {
        match self.focus {
            Some(Control::Setting(setting)) if self.by_key && before != self.focus => around::show(FORM, row(setting)),
            _ => Task::none(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{app, connected, key, next, told, typed, with_files};
    use crate::input::Key;
    use crate::layout::Side;
    use crate::settings::Switch;

    fn send(app: &mut App, change: Change) {
        let _ = app.update(Message::Setting(change));
    }

    fn show(app: &mut App) {
        let _ = app.update(Message::Press(Control::Part(Part::Settings)));
    }

    #[test]
    fn what_is_set_is_used_and_remembered() {
        let (mut app, _mailbox) = with_files("settings-used");
        let editor = |app: &App| {
            let editor = &app.middle.shown().and_then(|(_, tab)| tab.text()).expect("a text").editor;
            (editor.font_size(), editor.line_height(), editor.tab_width(), editor.auto_close_brackets())
        };
        let before = paint::bg();
        assert_eq!(editor(&app), (13.0, 18.0, 2, true));
        show(&mut app);
        send(&mut app, Change::Step { setting: Setting::FontSize, back: false });
        send(&mut app, Change::Step { setting: Setting::TabSize, back: false });
        let _ = app.update(Message::Press(Control::Setting(Setting::Is(Switch::ClosesBrackets))));
        let _ = app.update(Message::Choose(Action::Theme(Theme::Dim)));
        assert_eq!(editor(&app), (14.0, 20.0, 3, false));
        assert_ne!(paint::bg(), before);

        let next = App::new(app.access.clone(), None, 1.0);
        assert_eq!((next.settings, next.layout.part), (app.settings, Part::Settings));
        assert_eq!((next.settings.font_size, next.settings.theme, next.settings.is(Switch::ClosesBrackets)), (14, Theme::Dim, false));
    }

    #[test]
    fn changes_stay_when_the_text_gets_another_look() {
        let (mut app, _mailbox) = with_files("settings-keep");
        typed(&mut app, "more ");
        let text = |app: &App| app.middle.shown().and_then(|(_, tab)| tab.text()).expect("a text").editor.content();
        let before = text(&app);
        for setting in Setting::all() {
            send(&mut app, Change::Step { setting, back: false });
            let _ = app.update(Message::Press(Control::Setting(setting)));
        }
        assert_eq!(text(&app), before);
        assert_eq!(app.middle.unsaved().count(), 1);
    }

    #[test]
    fn the_window_waits_for_the_slider() {
        let (mut app, _mailbox) = app("settings-scale");
        app.device_scale = 1.5;
        for scale in [105, 120] {
            send(&mut app, Change::Scaling(scale));
            assert_eq!((app.scale_shown(), app.scale()), (scale, 1.5));
        }
        send(&mut app, Change::Scaled);
        assert_eq!((app.scale_shown(), app.scale()), (120, 1.8));
    }

    #[test]
    fn an_own_colour_can_be_typed() {
        let (mut app, _mailbox) = app("settings-accent");
        show(&mut app);
        let own = Some(Control::Setting(Setting::OwnAccent));
        send(&mut app, Change::Typed("#00ff0".into()));
        assert_eq!((app.settings.accent, app.focus, app.is_no_accent()), (Tint::ALL[0], own, false), "it isn't done");
        send(&mut app, Change::Taken);
        assert!(app.is_no_accent(), "it can be corrected");
        send(&mut app, Change::Typed("#00ff00".into()));
        assert!(!app.is_no_accent() && app.settings.accent.to_string() == "#00ff00" && paint::accent() == iced::color!(0x00ff00));
        // What was begun is given up elsewhere, and with Escape.
        for leave in [Key::Tab { back: false }, Key::Escape] {
            app.focus = own;
            send(&mut app, Change::Typed("#12".into()));
            key(&mut app, leave);
            assert_eq!((app.accent.as_deref(), app.settings.accent.to_string().as_str()), (None, "#00ff00"));
        }
    }

    #[test]
    fn the_keyboard_reaches_every_setting() {
        let (mut app, mailbox) = app("settings-keys");
        connected(&mut app);
        show(&mut app);
        for setting in Setting::all() {
            key(&mut app, Key::Tab { back: false });
            assert_eq!(app.focus, Some(Control::Setting(setting)));
        }
        key(&mut app, Key::Tab { back: false });
        assert_eq!(app.focus, Some(Control::Fold(Side::Tools)));
        key(&mut app, Key::Tab { back: true });
        assert!(!app.settings.is(Switch::Tabs));
        key(&mut app, Key::Enter);
        assert!(app.settings.is(Switch::Tabs));
        key(&mut app, Key::Towards(Towards::First));
        key(&mut app, Key::Towards(Towards::Out));
        assert_eq!(app.settings.scale, 95);
        key(&mut app, Key::Towards(Towards::Down));
        key(&mut app, Key::Towards(Towards::In));
        assert_eq!((app.focus, app.settings.theme), (Some(Control::Setting(Setting::Theme)), Theme::Dim));
        // The list begins with the one there is.
        send(&mut app, Change::Themes(Rectangle::default()));
        key(&mut app, Key::Towards(Towards::Down));
        key(&mut app, Key::Enter);
        assert_eq!((app.front.is_none(), app.settings.theme), (true, Theme::Contrast));
        assert!(next(&mailbox).is_none(), "no machine is asked for anything");
        // With another part it is on that.
        app.show_part(Part::Projects);
        app.settle_settings();
        assert_eq!(app.focus, Some(Control::Part(Part::Projects)));
    }

    #[test]
    fn settings_that_are_lost_are_said() {
        let (mut first, _mailbox) = app("settings-lost");
        let folder = first.access.state_directory.clone();
        std::fs::write(folder.join("settings.json"), "{").expect("it can be written");
        let app = App::new(first.access.clone(), None, 1.0);
        assert!(app.settings == Settings::FIRST && told(&app).starts_with("Your settings can't be read"));
        std::fs::create_dir(folder.join("settings.json")).expect("it can be made");
        send(&mut first, Change::Step { setting: Setting::FontSize, back: true });
        assert!(told(&first).starts_with("Your settings can't be remembered") && first.settings.font_size == 12);
    }
}

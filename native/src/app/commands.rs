//! What the command palette offers: everything that can be done now. Each is something that the
//! window does anyway, for a button, a menu or keys.

use iced::widget::pane_grid::Direction;
use iced_code_editor::Message as EditorMessage;

use super::*;
use crate::palette::{Command as Entry, Palette};
use crate::settings::Theme;

impl App {
    pub(super) fn open_palette(&mut self) {
        self.front = Some(Front::Palette(Palette::new(self.commands())));
    }

    fn commands(&self) -> Vec<Entry> {
        let mut all = Vec::new();
        let mut add = |group, name: &str, action| all.push(Entry { group, name: name.to_owned(), keys: String::new(), action });
        self.commands_for_files(&mut add);
        self.commands_for_tabs(&mut add);
        self.commands_for_terminals(&mut add);
        self.commands_for_projects(&mut add);
        self.commands_for_the_window(&mut add);
        let is_in_terminal = self.is_in_terminal();
        for entry in &mut all {
            if let Action::Shortcut(shortcut) = entry.action {
                entry.keys = input::keys(shortcut, is_in_terminal).to_owned();
            }
        }
        // The editor has its own commands, with their keys. The window can need the same keys.
        if let Some((_, tab)) = self.middle.shown()
            && let Some(text) = tab.text()
        {
            let own = text.editor.commands().into_iter().filter(|it| !matches!(it.message, EditorMessage::WriteRequested));
            all.extend(own.map(|it| {
                let keys = if input::is_for_the_window(&it.shortcut) { String::new() } else { it.shortcut };
                Entry { group: "Editor", keys, action: Action::Edit(it.label.clone()), name: it.label }
            }));
        }
        all
    }

    fn commands_for_files(&self, add: &mut impl FnMut(&'static str, &str, Action)) {
        if self.middle.shown().is_some_and(|(_, tab)| tab.is_modified()) {
            add("File", "Save", Action::Shortcut(Shortcut::Save));
        }
        if self.middle.unsaved().next().is_some() {
            add("File", "Save All", Action::SaveAll);
        }
        if let Some((_, tab)) = self.middle.shown() {
            add("File", "Copy Path", Action::Copy(tab.path.clone()));
        }
        let Some(tree) = self.tree() else { return };
        if self.is_there() && tree.root().is_some() {
            add("File", "New File", Action::Press(Control::NewFile));
            add("File", "New Folder", Action::Press(Control::NewFolder));
        }
        if let Some((path, entry)) = tree.selected().filter(|_| self.is_there()) {
            add("File", &format!("Rename {}", entry.name), Action::Name(Named::Rename { path: path.to_owned() }));
            add("File", &format!("Delete {}", entry.name), Action::Delete(path.to_owned()));
        }
        if self.layout.part == Part::Files {
            add("File", "Go to Folder…", Action::Press(Control::Path));
        }
        add("File", "Read Folders Again", Action::Press(Control::Refresh));
    }

    fn commands_for_tabs(&self, add: &mut impl FnMut(&'static str, &str, Action)) {
        let Some(shown) = self.middle.panes.shown() else { return };
        add("Tab", "Close", Action::Shortcut(Shortcut::Close));
        let all: Vec<TabId> = self.middle.panes.in_order().into_iter().flat_map(|pane| self.middle.panes.group(pane).tabs.clone()).collect();
        if all.len() > 1 {
            add("Tab", "Close Others", Action::Close(all.iter().copied().filter(|id| *id != shown).collect()));
            add("Tab", "Close All", Action::Close(all));
            add("Tab", "Next", Action::Shortcut(Shortcut::Turn { back: false }));
            add("Tab", "Previous", Action::Shortcut(Shortcut::Turn { back: true }));
        }
        if self.middle.panes.can_split(shown) {
            add("Tab", "Split Right", Action::Shortcut(Shortcut::Split(Direction::Right)));
            add("Tab", "Split Down", Action::Shortcut(Shortcut::Split(Direction::Down)));
        }
        if let Some((_, tab)) = self.middle.shown().filter(|(_, tab)| tab.has_preview()) {
            add("Tab", if tab.preview.is_some() { "View Source" } else { "View Preview" }, Action::Shortcut(Shortcut::Preview));
        }
    }

    fn commands_for_terminals(&self, add: &mut impl FnMut(&'static str, &str, Action)) {
        if self.is_there() || self.is_in_terminal() {
            add("Terminal", "New Terminal", Action::Shortcut(Shortcut::Terminal));
        }
        if let Some(machine) = self.machine().filter(|_| self.is_there()) {
            add("Terminal", "New Terminal As…", Action::Terminal { machine: machine.to_owned(), folder: None, user: None });
        }
        if self.middle.shown_terminal().is_some() {
            add("Terminal", "Find in Terminal", Action::Shortcut(Shortcut::Find));
            add("Terminal", "Clear Terminal", Action::Shortcut(Shortcut::Clear));
        }
        for (id, _) in self.middle.terminals() {
            add("Terminal", &format!("Show {}", self.middle.name(id)), Action::Show(id));
        }
    }

    fn commands_for_projects(&self, add: &mut impl FnMut(&'static str, &str, Action)) {
        if self.machine().is_some() {
            add("Project", "New Project…", Action::Press(Control::NewProject));
        }
        if let Some(open) = self.open_one() {
            add("Project", &format!("Leave {}", open.name), Action::Press(Control::LeaveProject));
            add("Project", &format!("Rename {}", open.name), Action::Press(Control::RenameProject));
        }
        for it in self.projects.all().iter().filter(|it| Some(&it.id) != self.layout.project.as_ref()) {
            add("Project", &format!("Open {}", it.name), Action::Project(Does::Open(it.id.clone())));
        }
    }

    fn commands_for_the_window(&self, add: &mut impl FnMut(&'static str, &str, Action)) {
        add("View", "Toggle Servers Sidebar", Action::Shortcut(Shortcut::Fold(Side::Machines)));
        add("View", "Toggle Files Sidebar", Action::Shortcut(Shortcut::Fold(Side::Files)));
        add("View", "Toggle Tools Sidebar", Action::Shortcut(Shortcut::Fold(Side::Tools)));
        for part in self.parts() {
            let name = match part {
                Part::Files => "Show Files",
                Part::Projects => "Show Projects",
                Part::Project => "Show Project",
                Part::Settings => "Show Settings",
            };
            add("View", name, Action::Press(Control::Part(part)));
        }
        for theme in Theme::ALL.into_iter().filter(|it| *it != self.settings.theme) {
            add("View", &format!("Use Theme {}", theme.name()), Action::Theme(theme));
        }
        add("View", "Next Part of the Window", Action::Shortcut(Shortcut::Region { back: false }));
        add("View", "Previous Part of the Window", Action::Shortcut(Shortcut::Region { back: true }));
        add("View", "Show Notifications", Action::Press(Control::Bell));
        if !self.notifications.all().is_empty() {
            add("View", "Clear Notifications", Action::ClearNotifications);
        }
        if self.has_git() {
            add("Git", "Ask Git Again", Action::Press(Control::Git));
        }
        add("Server", "Filter Servers", Action::Press(Control::Search));
        for it in self.machines.found("") {
            add("Server", &format!("Show {}", it.name()), Action::Machine(it.id().to_owned()));
        }
        add("Sunday", "Show Home", Action::Press(Control::Home));
    }
}

#[cfg(test)]
mod tests {
    use iced::advanced::renderer::Headless;
    use iced::advanced::widget::operation::{Operation, Outcome, focusable};
    use iced::futures::executor::block_on;
    use iced::futures::{FutureExt, StreamExt};
    use iced::{Font, Pixels, Renderer, Size};
    use iced_runtime::user_interface::{Cache, UserInterface};
    use sunday_kit::link::Mailbox;

    use super::*;
    use crate::app::tests::{app, connected, key, next, typed, with_files};
    use crate::connection;

    fn open(app: &mut App) -> &Palette {
        let _ = app.update(Message::Shortcut(Shortcut::Palette, Reach::Everywhere));
        let Some(Front::Palette(palette)) = &app.front else { panic!("the palette") };
        palette
    }

    fn names(app: &mut App) -> Vec<String> {
        let names = open(app).found().map(|it| format!("{}: {} {}", it.group, it.name, it.keys).trim().to_owned()).collect();
        key(app, Key::Escape);
        names
    }

    /// Types this in the palette, and Enter.
    fn run(app: &mut App, wanted: &str) {
        open(app);
        let _ = app.update(Message::Wanted(wanted.into()));
        let _ = app.update(Message::Answered);
        assert!(!matches!(app.front, Some(Front::Palette(_))), "{wanted}");
    }

    fn saved(mailbox: &Mailbox<connection::Command>) -> Vec<String> {
        let path = |command| if let connection::Command::Patch { path, .. } = command { Some(path) } else { None };
        std::iter::from_fn(|| next(mailbox)).filter_map(path).collect()
    }

    #[test]
    fn it_offers_what_can_be_done_now() {
        let (mut app, _mailbox) = app("palette-offers");
        assert!(names(&mut app).contains(&"View: Toggle Servers Sidebar Ctrl+B".into()));
        connected(&mut app);
        let before = names(&mut app);
        assert!(before.contains(&"Server: Show den".into()) && !before.iter().any(|it| it.starts_with("File: ") || it.starts_with("Tab: ")), "{before:?}");
        let (mut app, _mailbox) = with_files("palette-files");
        let all = names(&mut app);
        for name in ["File: New File", "Tab: Close Ctrl+W", "Tab: Split Right Ctrl+\\", "Editor: Fold All Ctrl+K", "Editor: Unfold All", "Terminal: New Terminal Ctrl+`"] {
            assert!(all.iter().any(|it| it == name), "{name} in {all:?}");
        }
        assert!(!all.iter().any(|it| it.contains("Save")), "there is nothing to save");
        typed(&mut app, "more ");
        let all = names(&mut app);
        assert!(all.contains(&"File: Save Ctrl+S".into()) && all.contains(&"File: Save All".into()) && all.contains(&"Editor: Undo Ctrl+Z".into()));
    }

    #[test]
    fn what_is_chosen_is_done() {
        let (mut app, mailbox) = with_files("palette-does");
        typed(&mut app, "more ");
        run(&mut app, "save all");
        assert_eq!(saved(&mailbox), ["/b.txt"]);
        assert!(app.middle.is_typing(), "the keyboard is where it was");
        let text = |app: &App| app.middle.shown().and_then(|(_, tab)| tab.text()).expect("a text").editor.content();
        let now = text(&app);
        run(&mut app, "undo");
        assert_ne!(text(&app), now);
        run(&mut app, "tab previous");
        assert_eq!(app.middle.shown().map(|(_, tab)| tab.name()), Some("a.txt"));
        run(&mut app, "show attic");
        assert_eq!(app.machine(), Some("a"));
        // A column that is needed for it opens.
        run(&mut app, "show den");
        run(&mut app, "toggle files");
        assert!(!app.layout.is_open(Side::Files));
        run(&mut app, "new folder");
        assert!(app.layout.is_open(Side::Files) && app.focus == Some(Control::Name));
    }

    #[test]
    fn the_keyboard_is_the_palettes_while_it_is_open() {
        let (mut app, _mailbox) = with_files("palette-keys");
        let count = open(&mut app).found().len();
        assert!(app.keyboard() == Some(Control::Palette) && !app.middle.is_typing());
        let chosen = |app: &App| if let Some(Front::Palette(palette)) = &app.front { palette.chosen } else { panic!("it is open") };
        key(&mut app, Key::Towards(Towards::Down));
        key(&mut app, Key::Page { back: false });
        assert_eq!(chosen(&app), Palette::SHOWN.min(count - 1));
        let _ = app.update(Message::Shortcut(Shortcut::Close, Reach::NotInTerminals));
        assert_eq!(app.middle.panes.in_order().len(), 1, "nothing else is done meanwhile");
        // The same keys close it. With nothing found Enter does nothing.
        let _ = app.update(Message::Wanted("qqq".into()));
        let _ = app.update(Message::Answered);
        assert!(app.front.is_some());
        let _ = app.update(Message::Shortcut(Shortcut::Palette, Reach::Everywhere));
        assert!(app.front.is_none() && app.middle.is_typing());
        // A question isn't passed by.
        typed(&mut app, "more ");
        let _ = app.update(Message::Shortcut(Shortcut::Close, Reach::NotInTerminals));
        let _ = app.update(Message::Shortcut(Shortcut::Palette, Reach::Everywhere));
        assert!(matches!(app.front, Some(Front::Question(_))));
    }

    /// A window that isn't drawn, for which field has the keyboard.
    struct Window {
        app: App,
        renderer: Renderer,
        cache: Option<Cache>,
    }

    impl Window {
        fn operate(&mut self, operation: &mut dyn Operation) {
            let view = crate::view::view(&self.app);
            let mut ui = UserInterface::build(view, Size::new(1280.0, 720.0), self.cache.take().unwrap_or_default(), &mut self.renderer);
            ui.operate(&self.renderer, operation);
            self.cache = Some(ui.into_cache());
        }

        fn update(&mut self, message: Message) {
            let Some(mut actions) = iced_runtime::task::into_stream(self.app.update(message)) else { return };
            while let Some(Some(action)) = actions.next().now_or_never() {
                let iced_runtime::Action::Widget(operation) = action else { continue };
                let mut next = Some(operation);
                while let Some(mut operation) = next.take() {
                    self.operate(operation.as_mut());
                    if let Outcome::Chain(then) = operation.finish() {
                        next = Some(then);
                    }
                }
            }
        }

        /// The field that has the keyboard.
        fn field(&mut self) -> Option<iced::advanced::widget::Id> {
            let mut finds = focusable::find_focused();
            self.operate(&mut iced::advanced::widget::operation::black_box(&mut finds));
            if let Outcome::Some(id) = finds.finish() { Some(id) } else { None }
        }
    }

    #[test]
    fn a_command_can_give_the_keyboard_to_a_field() {
        let (app, _mailbox) = with_files("palette-fields");
        let renderer = block_on(<Renderer as Headless>::new(Font::default(), Pixels(13.0), None)).expect("a renderer");
        let mut window = Window { app, renderer, cache: None };
        let mut run = |wanted: &str| {
            window.update(Message::Shortcut(Shortcut::Palette, Reach::Everywhere));
            assert_eq!(window.field(), Some(PALETTE.into()));
            window.update(Message::Wanted(wanted.into()));
            window.update(Message::Answered);
            window.field()
        };
        assert_eq!(run("fold all"), None, "the text has it");
        assert_eq!(run("go to folder"), Some(PATH.into()));
        let find = run("editor find");
        assert!(find.is_some() && find != Some(PALETTE.into()) && find != Some(PATH.into()), "{find:?}");
    }

    /// Each of them, in a window of its own.
    #[test]
    fn every_command_can_be_run() {
        let window = || {
            let (mut app, _) = with_files("palette-every");
            typed(&mut app, "more ");
            app
        };
        let count = open(&mut window()).found().len();
        assert!(count > 40, "{count}");
        for at in 0..count {
            let mut app = window();
            open(&mut app);
            (0..at).for_each(|_| key(&mut app, Key::Towards(Towards::Down)));
            key(&mut app, Key::Enter);
            assert!(!matches!(app.front, Some(Front::Palette(_))));
        }
    }
}

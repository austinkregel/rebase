//! What happened that the person should know. As in today's Rebase
//! (`src/services/notifications.ts`): each shows for a while at the bottom right, and is kept for
//! the list behind the bell.

use std::time::{Duration, Instant, SystemTime};

/// More than this aren't kept.
const MOST: usize = 200;
/// More than this don't show at once. The others wait.
const SHOWN: usize = 4;
/// How often to look whether one has been there long enough.
pub const TICK: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shows {
    No,
    /// As long as there is something to show it to.
    For(Duration),
    /// Until somebody puts it away.
    On,
}

#[derive(Debug, Clone)]
pub struct Notification {
    pub id: u64,
    pub level: Level,
    pub title: String,
    pub body: String,
    /// What it is about.
    pub source: &'static str,
    at: SystemTime,
    is_read: bool,
    shows: Shows,
}

#[derive(Debug, Clone)]
pub enum Message {
    /// Time has passed.
    Tick(Instant),
    /// The pointer is over one, or no longer. One that is being read stays.
    Over(u64, bool),
    /// It is in the list still.
    PutAway(u64),
    Drop(u64),
    Clear,
}

#[derive(Debug, Default)]
pub struct Notifications {
    /// The newest first.
    list: Vec<Notification>,
    /// How many there have been.
    count: u64,
    ticked: Option<Instant>,
    over: Option<u64>,
}

impl Level {
    fn shows(self) -> Shows {
        match self {
            Level::Success => Shows::For(Duration::from_secs(5)),
            Level::Warning => Shows::For(Duration::from_secs(8)),
            Level::Error => Shows::On,
        }
    }
}

impl Notification {
    /// How long ago it was, in a few letters.
    pub fn age(&self, now: SystemTime) -> String {
        // The clock can have been set back since.
        let minutes = now.duration_since(self.at).unwrap_or_default().as_secs() / 60;
        match minutes {
            0 => "now".into(),
            1..60 => format!("{minutes}m"),
            60..1440 => format!("{}h", minutes / 60),
            _ => format!("{}d", minutes / 1440),
        }
    }

    fn is_the_same(&self, other: &Notification) -> bool {
        (self.level, &self.title, &self.body, self.source) == (other.level, &other.title, &other.body, other.source)
    }
}

impl Notifications {
    pub fn tell(&mut self, level: Level, title: String, body: String, source: &'static str) {
        self.count += 1;
        let new = Notification { id: self.count, level, title, body, source, at: SystemTime::now(), is_read: false, shows: level.shows() };
        // What goes wrong again and again is one thing.
        if self.list.first().is_some_and(|last| last.is_the_same(&new)) {
            self.list.remove(0);
        }
        self.list.insert(0, new);
        self.list.truncate(MOST);
    }

    pub fn update(&mut self, message: Message) {
        match message {
            Message::Tick(now) => self.pass(now),
            Message::Over(id, true) => self.over = Some(id),
            Message::Over(id, false) => self.over = self.over.filter(|over| *over != id),
            Message::PutAway(id) => {
                if let Some(it) = self.list.iter_mut().find(|it| it.id == id) {
                    (it.shows, it.is_read) = (Shows::No, true);
                }
            }
            Message::Drop(id) => self.list.retain(|it| it.id != id),
            Message::Clear => self.list.clear(),
        }
    }

    fn pass(&mut self, now: Instant) {
        let passed = self.ticked.map_or(Duration::ZERO, |last| now.saturating_duration_since(last));
        self.ticked = Some(now);
        // Nobody counts while none shows, or while the device sleeps.
        let passed = passed.min(2 * TICK);
        let over = self.over;
        for it in self.list.iter_mut().filter(|it| it.shows != Shows::No).take(SHOWN) {
            if let Shows::For(left) = it.shows
                && over != Some(it.id)
            {
                it.shows = if left > passed { Shows::For(left - passed) } else { Shows::No };
            }
        }
    }

    /// Whether any of those that show is there for a while only.
    pub fn is_counting(&self) -> bool {
        self.showing().any(|it| matches!(it.shows, Shows::For(_)) && self.over != Some(it.id))
    }

    /// Those at the bottom right, the newest first.
    pub fn showing(&self) -> impl Iterator<Item = &Notification> {
        self.list.iter().filter(|it| it.shows != Shows::No).take(SHOWN)
    }

    /// The newest first.
    pub fn all(&self) -> &[Notification] {
        &self.list
    }

    /// The list is open, with all of them.
    pub fn read(&mut self) {
        for it in &mut self.list {
            (it.shows, it.is_read) = (Shows::No, true);
        }
    }

    pub fn unread(&self) -> usize {
        self.list.iter().filter(|it| !it.is_read).count()
    }

    /// How bad the worst is that nobody has read.
    pub fn worst(&self) -> Option<Level> {
        self.list.iter().filter(|it| !it.is_read).map(|it| it.level).max()
    }

    /// The one after this in the list, or before it. The first if this isn't there.
    pub fn beside(&self, id: Option<u64>, back: bool) -> Option<u64> {
        let last = self.list.len().checked_sub(1)?;
        let at = id.and_then(|id| self.list.iter().position(|it| it.id == id));
        let to = match at {
            None => 0,
            Some(at) if back => at.saturating_sub(1),
            Some(at) => last.min(at + 1),
        };
        Some(self.list[to].id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(all: &[(Level, &str)]) -> Notifications {
        let mut notifications = Notifications::default();
        all.iter().for_each(|(level, title)| notifications.tell(*level, (*title).into(), String::new(), "Test"));
        notifications
    }

    fn showing(notifications: &Notifications) -> Vec<&str> {
        notifications.showing().map(|it| it.title.as_str()).collect()
    }

    /// So many seconds go by, in ticks.
    fn wait(notifications: &mut Notifications, now: &mut Instant, seconds: u64) {
        for _ in 0..seconds * 4 {
            *now += TICK;
            notifications.update(Message::Tick(*now));
        }
    }

    #[test]
    fn they_show_for_a_while() {
        let mut all = told(&[(Level::Error, "error"), (Level::Warning, "warning"), (Level::Success, "success")]);
        let mut now = Instant::now();
        all.update(Message::Tick(now));
        wait(&mut all, &mut now, 4);
        assert_eq!(showing(&all), ["success", "warning", "error"]);
        wait(&mut all, &mut now, 1);
        assert_eq!(showing(&all), ["warning", "error"]);
        wait(&mut all, &mut now, 3);
        assert_eq!(showing(&all), ["error"]);
        assert!(!all.is_counting(), "somebody has to put it away");
        assert_eq!((all.all().len(), all.unread()), (3, 3), "all are in the list");
        // The time before it isn't its own.
        now += Duration::from_secs(60);
        all.tell(Level::Success, "late".into(), String::new(), "Test");
        all.update(Message::Tick(now));
        assert_eq!(showing(&all), ["late", "error"]);
        let id = all.all()[1 + 2].id;
        all.update(Message::PutAway(id));
        assert_eq!((showing(&all), all.unread(), all.all().len()), (vec!["late"], 3, 4));
    }

    #[test]
    fn one_that_is_read_stays() {
        let mut all = told(&[(Level::Success, "a")]);
        let (id, mut now) = (all.all()[0].id, Instant::now());
        all.update(Message::Over(id, true));
        assert!(!all.is_counting());
        wait(&mut all, &mut now, 60);
        assert_eq!(showing(&all), ["a"]);
        all.update(Message::Over(id + 1, false));
        all.update(Message::Over(id, false));
        assert!(all.is_counting());
        wait(&mut all, &mut now, 6);
        assert!(showing(&all).is_empty());
    }

    #[test]
    fn the_others_wait() {
        let names: Vec<String> = (0..7).map(|it| it.to_string()).collect();
        let mut all = told(&names.iter().map(|name| (Level::Success, name.as_str())).collect::<Vec<_>>());
        let mut now = Instant::now();
        assert_eq!(showing(&all), ["6", "5", "4", "3"]);
        wait(&mut all, &mut now, 6);
        assert_eq!(showing(&all), ["2", "1", "0"], "their time begins when they show");
        wait(&mut all, &mut now, 6);
        assert!(showing(&all).is_empty() && !all.is_counting());
    }

    #[test]
    fn the_same_again_is_one() {
        let mut all = told(&[(Level::Error, "full"), (Level::Error, "full")]);
        assert_eq!(all.all().len(), 1);
        all.read();
        assert_eq!((all.unread(), all.worst(), showing(&all).len()), (0, None, 0));
        all.tell(Level::Error, "full".into(), String::new(), "Test");
        assert_eq!((all.all().len(), all.unread(), all.worst(), showing(&all).len()), (1, 1, Some(Level::Error), 1));
        all.tell(Level::Success, "done".into(), String::new(), "Test");
        all.tell(Level::Error, "full".into(), String::new(), "Test");
        assert_eq!(all.all().len(), 3, "something else happened between");
        (0..300).for_each(|it| all.tell(Level::Warning, it.to_string(), String::new(), "Test"));
        assert_eq!(all.all().len(), MOST);
        all.update(Message::Clear);
        assert!(all.all().is_empty());
    }

    #[test]
    fn the_keyboard_goes_through_them() {
        let mut all = told(&[(Level::Success, "a"), (Level::Success, "b")]);
        let ids: Vec<u64> = all.all().iter().map(|it| it.id).collect();
        assert_eq!([all.beside(None, true), all.beside(Some(ids[0]), true), all.beside(Some(ids[0]), false), all.beside(Some(ids[1]), false)], [Some(ids[0]), Some(ids[0]), Some(ids[1]), Some(ids[1])]);
        all.update(Message::Drop(ids[0]));
        all.update(Message::Drop(ids[1]));
        assert_eq!(all.beside(Some(ids[1]), false), None);
    }

    #[test]
    fn ages_are_short() {
        let all = told(&[(Level::Success, "a")]);
        let it = &all.all()[0];
        for (seconds, age) in [(0, "now"), (59, "now"), (60, "1m"), (3599, "59m"), (3600, "1h"), (86_399, "23h"), (86_400 * 40, "40d")] {
            assert_eq!(it.age(it.at + Duration::from_secs(seconds)), age);
        }
        assert_eq!(it.age(it.at - Duration::from_secs(500)), "now");
    }
}

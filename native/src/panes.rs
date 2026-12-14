//! How the middle is divided: parts beside and below each other, each with tabs. What is in a tab
//! is `tabs.rs`'s.
//!
//! There is always at least one part. Only when there is no other can it be without tabs.

use std::collections::BTreeMap;

use iced::widget::pane_grid::{self, Axis, Configuration, Direction, Node, Split};
use iced::{Point, Rectangle, Size};
use serde::{Deserialize, Serialize};

pub use iced::widget::pane_grid::Pane;

/// The line between two parts, which can be dragged.
pub const GAP: f32 = 3.0;
/// How narrow and how low a part can be.
pub const LEAST: f32 = 120.0;
/// The line with the tabs.
pub const STRIP: f32 = 35.0;
/// What a tab still needs to be told from others.
const NARROWEST: f32 = 100.0;
/// The button for the tabs that don't fit in the strip.
pub const MORE: f32 = 26.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TabId(pub u64);

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Group {
    pub tabs: Vec<TabId>,
    shown: usize,
}

impl Group {
    pub fn shown(&self) -> Option<TabId> {
        self.tabs.get(self.shown).copied()
    }

    /// How wide each tab is in a strip of this width, going by how wide they would like to be.
    /// They all get narrower when there isn't enough room. Those that still don't fit have no
    /// width at all.
    pub fn widths(&self, wanted: &[f32], room: f32) -> Vec<f32> {
        if wanted.iter().sum::<f32>() <= room {
            return wanted.to_vec();
        }
        // The widest that a tab can be, so that all fit: the narrow ones leave the others more.
        let mut sorted = wanted.to_vec();
        sorted.sort_by(f32::total_cmp);
        let (mut left, mut count) = (room, wanted.len() as f32);
        for width in sorted {
            if width > left / count {
                break;
            }
            left -= width;
            count -= 1.0;
        }
        let widest = left / count;
        if widest >= NARROWEST {
            return wanted.iter().map(|it| it.min(widest)).collect();
        }
        let room = room - MORE;
        let fit = ((room / NARROWEST) as usize).clamp(1, wanted.len());
        let first = (self.shown + 1).saturating_sub(fit);
        let width = |(at, it): (usize, &f32)| if (first..first + fit).contains(&at) { it.min(room / fit as f32).max(0.0) } else { 0.0 };
        wanted.iter().enumerate().map(width).collect()
    }

    fn remove(&mut self, at: usize) {
        self.tabs.remove(at);
        // The next one takes its place, or else the one before it.
        if at < self.shown || self.shown == self.tabs.len() {
            self.shown = self.shown.saturating_sub(1);
        }
    }
}

/// Where a tab goes when it is let go.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Place {
    /// Among the tabs of a part, before the one that is there now.
    Among(Pane, usize),
    /// In a new part on that side of one.
    Beside(Pane, Direction),
}

/// What is remembered between starts. `T` is what a tab is made again from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Saved<T> {
    Tabs { tabs: Vec<T>, shown: usize },
    /// The first of the two is above, or else on the left.
    Split { is_above: bool, ratio: f32, parts: Box<(Saved<T>, Saved<T>)> },
}

impl<T> Default for Saved<T> {
    fn default() -> Self {
        Saved::Tabs { tabs: Vec::new(), shown: 0 }
    }
}

#[derive(Debug)]
pub struct Panes {
    grid: pane_grid::State<Group>,
    /// Where new tabs go, and what the keyboard is for.
    active: Pane,
}

impl Default for Panes {
    fn default() -> Panes {
        let (grid, active) = pane_grid::State::new(Group::default());
        Panes { grid, active }
    }
}

impl Panes {
    pub fn grid(&self) -> &pane_grid::State<Group> {
        &self.grid
    }

    pub fn active(&self) -> Pane {
        self.active
    }

    pub fn group(&self, pane: Pane) -> &Group {
        self.grid.get(pane).expect("panes are only named while they are there")
    }

    fn group_mut(&mut self, pane: Pane) -> &mut Group {
        self.grid.get_mut(pane).expect("panes are only named while they are there")
    }

    pub fn is_empty(&self) -> bool {
        self.grid.iter().all(|(_, group)| group.tabs.is_empty())
    }

    /// The tab that the keyboard is for.
    pub fn shown(&self) -> Option<TabId> {
        self.group(self.active).shown()
    }

    /// Every tab that shows now, and the part it is in.
    pub fn visible(&self) -> Vec<(Pane, TabId)> {
        self.grid.iter().filter_map(|(pane, group)| Some((*pane, group.shown()?))).collect()
    }

    fn find(&self, tab: TabId) -> Option<(Pane, usize)> {
        self.grid.iter().find_map(|(pane, group)| Some((*pane, group.tabs.iter().position(|it| *it == tab)?)))
    }

    pub fn pane_of(&self, tab: TabId) -> Option<Pane> {
        self.find(tab).map(|(pane, _)| pane)
    }

    /// The parts as they follow each other, from the top left.
    pub fn in_order(&self) -> Vec<Pane> {
        fn add(node: &Node, to: &mut Vec<Pane>) {
            match node {
                Node::Split { a, b, .. } => {
                    add(a, to);
                    add(b, to);
                }
                Node::Pane(pane) => to.push(*pane),
            }
        }
        let mut order = Vec::new();
        add(self.grid.layout(), &mut order);
        order
    }

    pub fn activate(&mut self, pane: Pane) {
        if self.grid.get(pane).is_some() {
            self.active = pane;
        }
    }

    /// Adds a tab after the others of the active part, and shows it.
    pub fn add(&mut self, tab: TabId) {
        let end = self.group(self.active).tabs.len();
        self.insert(self.active, end, tab);
    }

    fn insert(&mut self, pane: Pane, at: usize, tab: TabId) {
        let group = self.group_mut(pane);
        let at = at.min(group.tabs.len());
        group.tabs.insert(at, tab);
        group.shown = at;
        self.active = pane;
    }

    pub fn show(&mut self, tab: TabId) {
        let Some((pane, at)) = self.find(tab) else { return };
        self.group_mut(pane).shown = at;
        self.active = pane;
    }

    /// Shows the next tab of the active part, or the one before, and round.
    pub fn turn(&mut self, back: bool) {
        let group = self.group_mut(self.active);
        let count = group.tabs.len();
        if count > 0 {
            group.shown = (group.shown + if back { count - 1 } else { 1 }) % count;
        }
    }

    pub fn close(&mut self, tab: TabId) {
        let Some((pane, at)) = self.find(tab) else { return };
        self.group_mut(pane).remove(at);
        self.close_if_empty(pane);
    }

    fn close_if_empty(&mut self, pane: Pane) {
        if !self.group(pane).tabs.is_empty() {
            return;
        }
        if let Some((_, neighbour)) = self.grid.close(pane)
            && self.active == pane
        {
            self.active = neighbour;
        }
    }

    pub fn move_to(&mut self, tab: TabId, place: Place) {
        let Some((from, was)) = self.find(tab) else { return };
        match place {
            Place::Among(pane, at) => {
                self.group_mut(from).remove(was);
                let at = if pane == from && at > was { at - 1 } else { at };
                self.insert(pane, at, tab);
            }
            // That would be the part that it is in.
            Place::Beside(pane, _) if pane == from && self.group(from).tabs.len() == 1 => return,
            Place::Beside(pane, side) => {
                self.group_mut(from).remove(was);
                let (axis, is_first) = match side {
                    Direction::Left => (Axis::Vertical, true),
                    Direction::Right => (Axis::Vertical, false),
                    Direction::Up => (Axis::Horizontal, true),
                    Direction::Down => (Axis::Horizontal, false),
                };
                let new = Group { tabs: vec![tab], shown: 0 };
                let (new, _) = self.grid.split(axis, pane, new).expect("the part is there");
                if is_first {
                    // A new part comes second.
                    self.grid.swap(pane, new);
                }
                self.active = new;
            }
        }
        if from != self.active {
            self.close_if_empty(from);
        }
    }

    /// Adds a tab in a new part below the active one, and shows it there.
    pub fn add_below(&mut self, tab: TabId) {
        let new = Group { tabs: vec![tab], shown: 0 };
        (self.active, _) = self.grid.split(Axis::Horizontal, self.active, new).expect("the part is there");
    }

    /// Whether a part has another tab that stays when one goes beside it.
    pub fn can_split(&self, tab: TabId) -> bool {
        self.pane_of(tab).is_some_and(|pane| self.group(pane).tabs.len() > 1)
    }

    pub fn resize(&mut self, split: Split, ratio: f32) {
        self.grid.resize(split, ratio);
    }

    /// Where the parts are in a middle of this size.
    pub fn regions(&self, size: Size) -> BTreeMap<Pane, Rectangle> {
        self.grid.layout().pane_regions(GAP, LEAST, size)
    }

    /// Where a tab would go that is let go at `at`, and the place that has to be marked for it.
    /// `widths` says how wide the tabs are in a part of a width.
    pub fn target(&self, at: Point, size: Size, widths: impl Fn(Pane, f32) -> Vec<f32>) -> Option<(Place, Rectangle)> {
        const MARK: f32 = 2.0;
        /// The outer part of a side that splits it, and the rest is for among its tabs.
        const SIDE: f32 = 0.25;
        let (pane, region) = self.regions(size).into_iter().find(|(_, region)| region.contains(at))?;
        let within = Point::new(at.x - region.x, at.y - region.y);
        if within.y < STRIP {
            let mut x = 0.0;
            let mut index = 0;
            for width in widths(pane, region.width) {
                if within.x < x + width / 2.0 {
                    break;
                }
                x += width;
                index += 1;
            }
            let mark = Rectangle { x: region.x + (x - MARK / 2.0).clamp(0.0, region.width - MARK), width: MARK, height: STRIP, ..region };
            return Some((Place::Among(pane, index), mark));
        }
        let below = Rectangle { y: region.y + STRIP, height: region.height - STRIP, ..region };
        let (x, y) = (within.x / below.width, (within.y - STRIP) / below.height);
        let sides = [(Direction::Left, x), (Direction::Right, 1.0 - x), (Direction::Up, y), (Direction::Down, 1.0 - y)];
        let (side, distance) = sides.into_iter().min_by(|a, b| a.1.total_cmp(&b.1)).expect("there are four");
        if distance >= SIDE || (self.group(pane).tabs.is_empty()) {
            return Some((Place::Among(pane, self.group(pane).tabs.len()), below));
        }
        let (width, height) = (region.width / 2.0, region.height / 2.0);
        let mark = match side {
            Direction::Left => Rectangle { width, ..region },
            Direction::Right => Rectangle { x: region.x + width, width, ..region },
            Direction::Up => Rectangle { height, ..region },
            Direction::Down => Rectangle { y: region.y + height, height, ..region },
        };
        Some((Place::Beside(pane, side), mark))
    }

    pub fn save<T>(&self, tab: &impl Fn(TabId) -> Option<T>) -> Saved<T> {
        fn one<T>(panes: &Panes, node: &Node, tab: &impl Fn(TabId) -> Option<T>) -> Saved<T> {
            match node {
                Node::Split { axis, ratio, a, b, .. } => {
                    let parts = Box::new((one(panes, a, tab), one(panes, b, tab)));
                    Saved::Split { is_above: *axis == Axis::Horizontal, ratio: *ratio, parts }
                }
                Node::Pane(pane) => {
                    let group = panes.group(*pane);
                    // Some tabs can't be made again. The others close up.
                    let before = group.tabs[..group.shown.min(group.tabs.len())].iter().filter_map(|it| tab(*it)).count();
                    let tabs: Vec<T> = group.tabs.iter().filter_map(|it| tab(*it)).collect();
                    let shown = before.min(tabs.len().saturating_sub(1));
                    Saved::Tabs { tabs, shown }
                }
            }
        }
        one(self, self.grid.layout(), tab)
    }

    /// Makes the parts again. `tab` makes a tab.
    pub fn load<T>(saved: Saved<T>, tab: &mut impl FnMut(T) -> TabId) -> Panes {
        // A part that has nothing to show any more isn't made.
        fn one<T>(saved: Saved<T>, tab: &mut impl FnMut(T) -> TabId) -> Option<Configuration<Group>> {
            match saved {
                Saved::Tabs { tabs, .. } if tabs.is_empty() => None,
                Saved::Tabs { tabs, shown } => {
                    let shown = shown.min(tabs.len() - 1);
                    Some(Configuration::Pane(Group { tabs: tabs.into_iter().map(&mut *tab).collect(), shown }))
                }
                Saved::Split { is_above, ratio, parts } => match (one(parts.0, tab), one(parts.1, tab)) {
                    (Some(a), Some(b)) => {
                        let axis = if is_above { Axis::Horizontal } else { Axis::Vertical };
                        Some(Configuration::Split { axis, ratio: ratio.clamp(0.0, 1.0), a: Box::new(a), b: Box::new(b) })
                    }
                    (a, b) => a.or(b),
                },
            }
        }
        let Some(configuration) = one(saved, tab) else { return Panes::default() };
        let grid = pane_grid::State::with_configuration(configuration);
        let active = *grid.iter().next().expect("there is one").0;
        let mut panes = Panes { grid, active };
        panes.active = panes.in_order()[0];
        panes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The parts as text: `a|b` beside, `a/b` above each other, `<3>` for the tab that shows and
    /// `*` before the active part.
    fn shown(panes: &Panes) -> String {
        fn one(panes: &Panes, node: &Node) -> String {
            match node {
                Node::Split { axis, a, b, .. } => {
                    format!("({}{}{})", one(panes, a), if *axis == Axis::Vertical { "|" } else { "/" }, one(panes, b))
                }
                Node::Pane(pane) => {
                    let group = panes.group(*pane);
                    let tab = |it: &TabId| if Some(*it) == group.shown() { format!("<{}>", it.0) } else { it.0.to_string() };
                    let tabs = group.tabs.iter().map(tab).collect::<Vec<_>>().join(" ");
                    format!("{}{tabs}", if *pane == panes.active { "*" } else { "" })
                }
            }
        }
        one(panes, panes.grid.layout())
    }

    fn with(count: u64) -> Panes {
        let mut panes = Panes::default();
        (1..=count).for_each(|id| panes.add(TabId(id)));
        panes
    }

    #[test]
    fn tabs_come_and_go() {
        let mut panes = with(4);
        assert_eq!(shown(&panes), "*1 2 3 <4>");
        panes.turn(false);
        assert_eq!(shown(&panes), "*<1> 2 3 4");
        panes.turn(true);
        panes.show(TabId(2));
        panes.close(TabId(1));
        assert_eq!(shown(&panes), "*<2> 3 4", "what shows stays");
        panes.close(TabId(2));
        assert_eq!(shown(&panes), "*<3> 4", "the next one comes");
        panes.show(TabId(4));
        panes.close(TabId(4));
        assert_eq!(shown(&panes), "*<3>", "or else the one before");
        panes.close(TabId(3));
        panes.close(TabId(3));
        panes.turn(false);
        assert_eq!((shown(&panes).as_str(), panes.is_empty(), panes.shown()), ("*", true, None));
        panes.add(TabId(5));
        assert_eq!(shown(&panes), "*<5>");
    }

    #[test]
    fn a_tab_goes_to_each_side_of_a_part() {
        for (side, expected) in [
            (Direction::Left, "(*<2>|1 <3>)"),
            (Direction::Right, "(1 <3>|*<2>)"),
            (Direction::Up, "(*<2>/1 <3>)"),
            (Direction::Down, "(1 <3>/*<2>)"),
        ] {
            let mut panes = with(3);
            panes.move_to(TabId(2), Place::Beside(panes.active(), side));
            assert_eq!(shown(&panes), expected, "{side:?}");
        }
        // The only one stays where it is.
        let mut panes = with(1);
        assert!(!panes.can_split(TabId(1)));
        panes.move_to(TabId(1), Place::Beside(panes.active(), Direction::Right));
        assert_eq!(shown(&panes), "*<1>");
    }

    #[test]
    fn parts_close_with_their_last_tab() {
        let mut panes = with(4);
        let first = panes.active();
        panes.move_to(TabId(4), Place::Beside(first, Direction::Right));
        let right = panes.active();
        panes.move_to(TabId(3), Place::Beside(right, Direction::Down));
        assert_eq!(shown(&panes), "(1 <2>|(<4>/*<3>))");
        assert_eq!(panes.in_order().len(), 3);
        // Its only tab goes beside another part, and back among the first ones.
        panes.move_to(TabId(3), Place::Beside(first, Direction::Up));
        assert_eq!(shown(&panes), "((*<3>/1 <2>)|<4>)");
        panes.move_to(TabId(3), Place::Among(first, 1));
        assert_eq!(shown(&panes), "(*1 <3> 2|<4>)");
        panes.activate(right);
        panes.close(TabId(4));
        assert_eq!(shown(&panes), "*1 <3> 2", "what is left is the active one");
        panes.activate(right);
        assert_eq!(panes.shown(), Some(TabId(3)), "it isn't there any more");
    }

    #[test]
    fn tabs_change_places() {
        let mut panes = with(4);
        let pane = panes.active();
        for (tab, to, expected) in [(1, 4, "*2 3 4 <1>"), (1, 0, "*<1> 2 3 4"), (2, 2, "*1 <2> 3 4"), (2, 1, "*1 <2> 3 4"), (4, 1, "*1 <4> 2 3"), (9, 1, "*1 <4> 2 3")] {
            panes.move_to(TabId(tab), Place::Among(pane, to));
            assert_eq!(shown(&panes), expected, "{tab} to {to}");
        }
    }

    #[test]
    fn where_a_tab_is_let_go() {
        let mut panes = with(3);
        let left = panes.active();
        panes.move_to(TabId(3), Place::Beside(left, Direction::Right));
        let right = panes.active();
        let size = Size::new(1003.0, 600.0);
        let target = |x: f32, y: f32| panes.target(Point::new(x, y), size, |pane, _| vec![100.0; panes.group(pane).tabs.len()]);
        for (x, y, place) in [
            (10.0, 10.0, Place::Among(left, 0)),
            (60.0, 10.0, Place::Among(left, 1)),
            (140.0, 10.0, Place::Among(left, 1)),
            (160.0, 10.0, Place::Among(left, 2)),
            (490.0, 10.0, Place::Among(left, 2)),
            (520.0, 10.0, Place::Among(right, 0)),
            (250.0, 300.0, Place::Among(left, 2)),
            (20.0, 300.0, Place::Beside(left, Direction::Left)),
            (480.0, 300.0, Place::Beside(left, Direction::Right)),
            (250.0, 50.0, Place::Beside(left, Direction::Up)),
            (750.0, 590.0, Place::Beside(right, Direction::Down)),
        ] {
            assert_eq!(target(x, y).expect("a part is there").0, place, "{x}, {y}");
        }
        assert_eq!(target(501.0, 300.0), None, "between two parts");
        assert_eq!(target(750.0, 590.0).unwrap().1, Rectangle { x: 503.0, y: 300.0, width: 500.0, height: 300.0 });
        assert_eq!(target(160.0, 10.0).unwrap().1, Rectangle { x: 199.0, y: 0.0, width: 2.0, height: STRIP });
        // There is nothing to put it beside.
        let empty = Panes::default();
        assert_eq!(empty.target(Point::new(5.0, 300.0), size, |_, _| vec![]).unwrap().0, Place::Among(empty.active(), 0));
    }

    #[test]
    fn tabs_share_the_strip() {
        let widths = |shown, wanted: &[f32], room| Group { tabs: (0..wanted.len() as u64).map(TabId).collect(), shown }.widths(wanted, room);
        assert_eq!(widths(0, &[100.0, 200.0], 300.0), [100.0, 200.0]);
        assert_eq!(widths(0, &[100.0, 300.0, 70.0, 250.0], 570.0), [100.0, 200.0, 70.0, 200.0], "only the wide ones give");
        // Four of them fit, and the one that shows is among them.
        let many = [100.0; 10];
        let room = 4.0 * NARROWEST + MORE;
        let at = |shown| widths(shown, &many, room).iter().map(|it| *it > 0.0).collect::<Vec<_>>();
        assert!(at(0)[..4].iter().all(|it| *it) && !at(0)[4]);
        assert!(at(9)[6..].iter().all(|it| *it) && !at(9)[5]);
        assert!(widths(5, &many, room).iter().sum::<f32>() <= room - MORE);
        assert_eq!(widths(1, &many, 10.0), [0.0; 10], "there is no room at all");
    }

    #[test]
    fn the_next_start_has_the_same_parts() {
        let mut panes = with(5);
        let first = panes.active();
        panes.move_to(TabId(5), Place::Beside(first, Direction::Right));
        panes.move_to(TabId(4), Place::Beside(panes.active(), Direction::Down));
        panes.show(TabId(2));
        let saved = panes.save(&|tab| Some(tab.0));
        let json = serde_json::to_string(&saved).expect("JSON");
        assert!(json.contains(r#"{"split":{"is_above":false,"ratio":0.5,"parts":[{"tabs":{"tabs":[1,2,3],"shown":1}}"#), "{json}");
        let load = |saved: Saved<u64>| Panes::load(saved, &mut |id| TabId(id + 10));
        assert_eq!(shown(&load(serde_json::from_str(&json).expect("it is the same"))), "(*11 <12> 13|(<15>/<14>))");
        // Without some of the tabs.
        let some = |missing: &'static [u64]| load(panes.save(&|tab| (!missing.contains(&tab.0)).then_some(tab.0)));
        assert_eq!(shown(&some(&[1])), "(*<12> 13|(<15>/<14>))");
        assert_eq!(shown(&some(&[2, 3])), "(*<11>|(<15>/<14>))");
        assert_eq!(shown(&some(&[5])), "(*11 <12> 13|<14>)");
        assert_eq!(shown(&some(&[1, 2, 3, 5])), "*<14>");
        assert_eq!(shown(&some(&[1, 2, 3, 4, 5])), "*");
        assert_eq!(shown(&load(Saved::Tabs { tabs: vec![1], shown: 7 })), "*<11>", "also if someone changed the file");
    }
}

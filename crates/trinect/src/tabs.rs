//! The open sessions behind the tab bar, after the fixed Catalog tab, and
//! when the tab numbers of `Ctrl+1` to `Ctrl+9` show.

use std::time::{Duration, Instant};

/// Holding Ctrl this long shows the numbers; quick shortcuts do not flash
/// them.
pub const NUMBERS_AFTER: Duration = Duration::from_millis(300);

/// Stays the same while the tab is open, whatever its position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(test, derive(Default))]
pub struct TabId(u64);

impl TabId {
    /// The number an MCP client names the tab by.
    pub fn number(self) -> u64 {
        self.0
    }
}

#[derive(Debug)]
pub struct Tabs<T> {
    open: Vec<(TabId, T)>,
    /// `None` shows the Catalog.
    active: Option<TabId>,
    next: u64,
}

impl<T> Default for Tabs<T> {
    fn default() -> Self {
        Self { open: Vec::new(), active: None, next: 0 }
    }
}

impl<T> Tabs<T> {
    /// Adds the tab at the end and shows it.
    #[cfg(test)]
    pub fn open(&mut self, session: T) -> TabId {
        self.open_with(|_| session)
    }

    /// As `open`, for a session that needs the id of its own tab.
    pub fn open_with(&mut self, make: impl FnOnce(TabId) -> T) -> TabId {
        let id = TabId(self.next);
        self.next += 1;
        self.open.push((id, make(id)));
        self.active = Some(id);
        id
    }

    pub fn active(&self) -> Option<TabId> {
        self.active
    }

    pub fn show_catalog(&mut self) {
        self.active = None;
    }

    pub fn activate(&mut self, id: TabId) {
        if self.position(id).is_some() {
            self.active = Some(id);
        }
    }

    /// `Ctrl+number`: 1 is the first session; a number past the last does
    /// nothing.
    pub fn activate_number(&mut self, number: usize) -> bool {
        let Some((id, _)) = number.checked_sub(1).and_then(|index| self.open.get(index)) else {
            return false;
        };
        self.active = Some(*id);
        true
    }

    /// Closing the shown tab shows the one that takes its place, or the
    /// previous one when it was the last, or the Catalog when none is left.
    pub fn close(&mut self, id: TabId) -> Option<T> {
        let index = self.position(id)?;
        let (_, session) = self.open.remove(index);
        if self.active == Some(id) {
            self.active = self.open.get(index.min(self.open.len().saturating_sub(1))).map(|(id, _)| *id);
        }
        Some(session)
    }

    pub fn get(&self, id: TabId) -> Option<&T> {
        self.open.iter().find(|(open, _)| *open == id).map(|(_, session)| session)
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut T> {
        self.open.iter_mut().find(|(open, _)| *open == id).map(|(_, session)| session)
    }

    pub fn active_mut(&mut self) -> Option<(TabId, &mut T)> {
        let id = self.active?;
        self.get_mut(id).map(|session| (id, session))
    }

    pub fn iter(&self) -> impl Iterator<Item = (TabId, &T)> {
        self.open.iter().map(|(id, session)| (*id, session))
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (TabId, &mut T)> {
        self.open.iter_mut().map(|(id, session)| (*id, session))
    }

    pub fn len(&self) -> usize {
        self.open.len()
    }

    /// Puts the tab just before `before`, or last when `before` is `None`
    /// or not open; the shown tab stays the same.
    pub fn move_before(&mut self, id: TabId, before: Option<TabId>) {
        if before == Some(id) {
            return;
        }
        let Some(from) = self.position(id) else { return };
        let moved = self.open.remove(from);
        let to = before.and_then(|before| self.position(before)).unwrap_or(self.open.len());
        self.open.insert(to, moved);
    }

    fn position(&self, id: TabId) -> Option<usize> {
        self.open.iter().position(|(open, _)| *open == id)
    }
}

/// Tracks how long Ctrl has been held.
#[derive(Debug, Default)]
pub struct CtrlHold {
    since: Option<Instant>,
}

impl CtrlHold {
    /// Whether the numbers show at `now`, and how long until they do.
    pub fn update(&mut self, held: bool, now: Instant) -> (bool, Option<Duration>) {
        if !held {
            self.since = None;
            return (false, None);
        }
        let since = *self.since.get_or_insert(now);
        let waited = now.saturating_duration_since(since);
        match NUMBERS_AFTER.checked_sub(waited).filter(|left| !left.is_zero()) {
            Some(left) => (false, Some(left)),
            None => (true, None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A session that may lose its connection.
    #[derive(Debug, PartialEq)]
    struct Fake {
        name: &'static str,
        up: bool,
    }

    fn fake(name: &'static str) -> Fake {
        Fake { name, up: true }
    }

    fn names(tabs: &Tabs<Fake>) -> Vec<&'static str> {
        tabs.iter().map(|(_, session)| session.name).collect()
    }

    #[test]
    fn two_sessions_open_switch_and_close() {
        let mut tabs = Tabs::default();
        assert_eq!(tabs.active(), None);
        let first = tabs.open(fake("filial-117"));
        let second = tabs.open(fake("filial-118"));
        assert_eq!(names(&tabs), ["filial-117", "filial-118"]);
        assert_eq!(tabs.active(), Some(second));

        assert!(tabs.activate_number(1));
        assert_eq!(tabs.active(), Some(first));
        assert!(!tabs.activate_number(3));
        assert!(!tabs.activate_number(0));
        assert_eq!(tabs.active(), Some(first));
        tabs.show_catalog();
        assert_eq!(tabs.active(), None);
        tabs.activate(second);
        assert_eq!(tabs.active(), Some(second));

        // Closing the shown tab shows the previous one when it was the last.
        assert_eq!(tabs.close(second).map(|session| session.name), Some("filial-118"));
        assert_eq!(tabs.active(), Some(first));
        assert_eq!(tabs.close(second), None);
        tabs.close(first);
        assert_eq!(tabs.active(), None);
        assert_eq!(tabs.len(), 0);
    }

    #[test]
    fn closing_a_hidden_tab_keeps_the_shown_one() {
        let mut tabs = Tabs::default();
        let first = tabs.open(fake("a"));
        let second = tabs.open(fake("b"));
        let third = tabs.open(fake("c"));
        tabs.activate(first);
        tabs.close(second);
        assert_eq!(tabs.active(), Some(first));
        // The one that takes the place of the closed tab shows next.
        tabs.close(first);
        assert_eq!(tabs.active(), Some(third));
        // The numbers follow the position: `c` is now the first.
        tabs.show_catalog();
        assert!(tabs.activate_number(1));
        assert_eq!(tabs.active(), Some(third));
    }

    #[test]
    fn a_drop_in_one_session_leaves_the_other() {
        let mut tabs = Tabs::default();
        let first = tabs.open(fake("a"));
        let second = tabs.open(fake("b"));
        tabs.get_mut(first).unwrap().up = false;
        tabs.close(first);
        assert_eq!(tabs.active(), Some(second));
        assert_eq!(tabs.active_mut().map(|(_, session)| session.up), Some(true));
        assert_eq!(names(&tabs), ["b"]);
        // A message for the closed session finds nothing.
        assert!(tabs.get_mut(first).is_none());
    }

    #[test]
    fn a_tab_moves_before_another_or_last() {
        let mut tabs = Tabs::default();
        let (a, b, c) = (tabs.open("a"), tabs.open("b"), tabs.open("c"));
        let order = |tabs: &Tabs<&'static str>| tabs.iter().map(|(_, name)| *name).collect::<Vec<&str>>();
        tabs.move_before(c, Some(a));
        assert_eq!(order(&tabs), ["c", "a", "b"]);
        tabs.move_before(c, None);
        assert_eq!(order(&tabs), ["a", "b", "c"]);
        tabs.move_before(a, Some(c));
        assert_eq!(order(&tabs), ["b", "a", "c"]);
        tabs.move_before(b, Some(b));
        assert_eq!(order(&tabs), ["b", "a", "c"]);
        assert_eq!(tabs.active(), Some(c), "moving shows no other tab");
    }

    #[test]
    fn numbers_show_after_holding_ctrl_300_ms() {
        let start = Instant::now();
        let mut hold = CtrlHold::default();
        assert_eq!(hold.update(true, start), (false, Some(NUMBERS_AFTER)));
        let later = start + Duration::from_millis(299);
        assert_eq!(hold.update(true, later), (false, Some(Duration::from_millis(1))));
        assert_eq!(hold.update(true, start + NUMBERS_AFTER), (true, None));
        assert_eq!(hold.update(false, start + NUMBERS_AFTER), (false, None));
        // Pressing again starts the wait over.
        let again = start + Duration::from_secs(1);
        assert_eq!(hold.update(true, again), (false, Some(NUMBERS_AFTER)));
    }
}

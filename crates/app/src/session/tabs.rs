//! The tab state store: the Library tab (always there, always first) followed by the open
//! viewer tabs, and which one is shown. Pure bookkeeping, generic over the tab type so it can
//! be tested without egui; the app stores `ViewerTab`s in it.

/// Which tab is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Active {
    #[default]
    Library,
    /// The viewer tab at this index.
    Viewer(usize),
}

/// The open viewer tabs in display order, plus the active tab.
#[derive(Debug)]
pub struct Tabs<T> {
    tabs: Vec<T>,
    active: Active,
}

impl<T> Default for Tabs<T> {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            active: Active::Library,
        }
    }
}

impl<T> Tabs<T> {
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, T> {
        self.tabs.iter()
    }

    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, T> {
        self.tabs.iter_mut()
    }

    pub fn get(&self, index: usize) -> Option<&T> {
        self.tabs.get(index)
    }

    pub fn get_mut(&mut self, index: usize) -> Option<&mut T> {
        self.tabs.get_mut(index)
    }

    pub fn active(&self) -> Active {
        self.active
    }

    /// Index of the active viewer tab (`None` while the Library is shown).
    pub fn active_index(&self) -> Option<usize> {
        match self.active {
            Active::Viewer(i) => Some(i),
            Active::Library => None,
        }
    }

    pub fn active_tab(&self) -> Option<&T> {
        self.active_index().and_then(|i| self.tabs.get(i))
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut T> {
        self.active_index().and_then(|i| self.tabs.get_mut(i))
    }

    /// Every tab that isn't shown, with its index.
    pub fn background_mut(&mut self) -> impl Iterator<Item = (usize, &mut T)> {
        let active = self.active_index();
        self.tabs
            .iter_mut()
            .enumerate()
            .filter(move |(i, _)| Some(*i) != active)
    }

    pub fn show_library(&mut self) {
        self.active = Active::Library;
    }

    /// Show the viewer tab at `index` (ignored if there is none).
    pub fn activate(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.active = Active::Viewer(index);
        }
    }

    /// The first tab that matches.
    pub fn position(&self, pred: impl FnMut(&T) -> bool) -> Option<usize> {
        self.tabs.iter().position(pred)
    }

    /// Add a tab at the end and show it. Returns its index.
    pub fn push(&mut self, tab: T) -> usize {
        self.tabs.push(tab);
        let i = self.tabs.len() - 1;
        self.active = Active::Viewer(i);
        i
    }

    /// Add a tab right after the one at `index` (at the end if there is none) and show it.
    /// Returns its index.
    pub fn insert_after(&mut self, index: usize, tab: T) -> usize {
        let at = (index + 1).min(self.tabs.len());
        self.tabs.insert(at, tab);
        self.active = Active::Viewer(at);
        at
    }

    /// Close the tab at `index` and return it. Closing the shown tab shows its right
    /// neighbour, or its left one if it was the last, or the Library if it was the only one,
    /// like browsers do.
    pub fn close(&mut self, index: usize) -> Option<T> {
        if index >= self.tabs.len() {
            return None;
        }
        let tab = self.tabs.remove(index);
        if let Active::Viewer(a) = self.active {
            self.active = if a > index {
                Active::Viewer(a - 1)
            } else if a < index {
                Active::Viewer(a)
            } else if self.tabs.is_empty() {
                Active::Library
            } else {
                Active::Viewer(index.min(self.tabs.len() - 1))
            };
        }
        Some(tab)
    }

    /// Close every viewer tab except the one at `index`, which is then shown. Returns the
    /// closed tabs.
    pub fn close_others(&mut self, index: usize) -> Vec<T> {
        if index >= self.tabs.len() {
            return Vec::new();
        }
        let after = self.tabs.split_off(index + 1);
        let mut closed: Vec<T> = self.tabs.drain(..index).collect();
        closed.extend(after);
        self.active = Active::Viewer(0);
        closed
    }

    /// Move the tab at `from` to position `to` (clamped); the shown tab stays shown.
    pub fn move_tab(&mut self, from: usize, to: usize) {
        if from >= self.tabs.len() {
            return;
        }
        let to = to.min(self.tabs.len() - 1);
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        if let Active::Viewer(a) = self.active {
            self.active = Active::Viewer(if a == from {
                to
            } else if from < a && a <= to {
                a - 1
            } else if to <= a && a < from {
                a + 1
            } else {
                a
            });
        }
    }

    /// Show the next tab: Library → first viewer tab → … → last → Library.
    pub fn next(&mut self) {
        self.active = match self.active {
            Active::Library if self.tabs.is_empty() => Active::Library,
            Active::Library => Active::Viewer(0),
            Active::Viewer(i) if i + 1 < self.tabs.len() => Active::Viewer(i + 1),
            Active::Viewer(_) => Active::Library,
        };
    }

    /// Show the previous tab (the reverse of [`Tabs::next`]).
    pub fn previous(&mut self) {
        self.active = match self.active {
            Active::Library if self.tabs.is_empty() => Active::Library,
            Active::Library => Active::Viewer(self.tabs.len() - 1),
            Active::Viewer(0) => Active::Library,
            Active::Viewer(i) => Active::Viewer(i - 1),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tabs(names: &[&'static str]) -> Tabs<&'static str> {
        let mut t = Tabs::default();
        for n in names {
            t.push(*n);
        }
        t
    }

    fn names(t: &Tabs<&'static str>) -> Vec<&'static str> {
        t.iter().copied().collect()
    }

    #[test]
    fn starts_on_the_library_and_push_shows_the_new_tab() {
        let mut t = Tabs::default();
        assert_eq!(t.active(), Active::Library);
        assert_eq!(t.active_tab(), None);
        assert_eq!(t.push("a"), 0);
        assert_eq!(t.push("b"), 1);
        assert_eq!(t.active(), Active::Viewer(1));
        assert_eq!(t.active_tab(), Some(&"b"));
        t.show_library();
        assert_eq!(t.active_tab(), None);
        t.activate(0);
        assert_eq!(t.active_tab(), Some(&"a"));
        t.activate(7);
        assert_eq!(t.active_tab(), Some(&"a"), "no such tab: nothing changes");
    }

    #[test]
    fn next_and_previous_cycle_through_the_library() {
        let mut t = tabs(&["a", "b", "c"]);
        t.show_library();
        let mut seen = Vec::new();
        for _ in 0..5 {
            t.next();
            seen.push(t.active());
        }
        use Active::*;
        assert_eq!(seen, [Viewer(0), Viewer(1), Viewer(2), Library, Viewer(0)]);
        let mut seen = Vec::new();
        for _ in 0..5 {
            t.previous();
            seen.push(t.active());
        }
        assert_eq!(seen, [Library, Viewer(2), Viewer(1), Viewer(0), Library]);

        let mut empty: Tabs<&str> = Tabs::default();
        empty.next();
        assert_eq!(empty.active(), Library);
        empty.previous();
        assert_eq!(empty.active(), Library);
    }

    #[test]
    fn closing_the_shown_tab_shows_a_neighbour() {
        let mut t = tabs(&["a", "b", "c"]);
        t.activate(1);
        assert_eq!(t.close(1), Some("b"));
        assert_eq!(t.active_tab(), Some(&"c"), "the right neighbour");
        assert_eq!(t.close(1), Some("c"));
        assert_eq!(t.active_tab(), Some(&"a"), "the left one when it was the last");
        assert_eq!(t.close(0), Some("a"));
        assert_eq!(t.active(), Active::Library);
        assert_eq!(t.close(0), None);
    }

    #[test]
    fn closing_another_tab_keeps_the_shown_one() {
        let mut t = tabs(&["a", "b", "c", "d"]);
        t.activate(2);
        t.close(0);
        assert_eq!(t.active_tab(), Some(&"c"));
        t.close(2);
        assert_eq!(t.active_tab(), Some(&"c"));
        assert_eq!(names(&t), ["b", "c"]);
        t.show_library();
        t.close(0);
        assert_eq!(
            t.active(),
            Active::Library,
            "closing from the Library stays there"
        );
    }

    #[test]
    fn close_others_keeps_one() {
        let mut t = tabs(&["a", "b", "c", "d"]);
        t.show_library();
        assert_eq!(t.close_others(2), ["a", "b", "d"]);
        assert_eq!(names(&t), ["c"]);
        assert_eq!(t.active_tab(), Some(&"c"));
        assert!(t.close_others(5).is_empty());
    }

    #[test]
    fn insert_after_puts_the_copy_next_to_the_original() {
        let mut t = tabs(&["a", "b", "c"]);
        t.activate(0);
        assert_eq!(t.insert_after(0, "a2"), 1);
        assert_eq!(names(&t), ["a", "a2", "b", "c"]);
        assert_eq!(t.active_tab(), Some(&"a2"));
        assert_eq!(t.insert_after(3, "c2"), 4);
        assert_eq!(names(&t), ["a", "a2", "b", "c", "c2"]);
        assert_eq!(t.insert_after(99, "z"), 5, "past the end: appended");
    }

    #[test]
    fn moving_tabs_keeps_the_shown_one_shown() {
        let mut t = tabs(&["a", "b", "c", "d"]);
        t.activate(1); // b
        t.move_tab(0, 3);
        assert_eq!(names(&t), ["b", "c", "d", "a"]);
        assert_eq!(t.active_tab(), Some(&"b"));
        t.move_tab(3, 0);
        assert_eq!(names(&t), ["a", "b", "c", "d"]);
        assert_eq!(t.active_tab(), Some(&"b"));
        t.move_tab(1, 2);
        assert_eq!(names(&t), ["a", "c", "b", "d"]);
        assert_eq!(t.active_tab(), Some(&"b"), "the moved tab itself");
        t.move_tab(2, 99);
        assert_eq!(names(&t), ["a", "c", "d", "b"], "clamped to the end");
        assert_eq!(t.active_tab(), Some(&"b"));
        t.move_tab(9, 0);
        assert_eq!(names(&t), ["a", "c", "d", "b"]);
    }

    #[test]
    fn background_is_every_tab_but_the_shown_one() {
        let mut t = tabs(&["a", "b", "c"]);
        t.activate(1);
        let bg: Vec<_> = t.background_mut().map(|(i, n)| (i, *n)).collect();
        assert_eq!(bg, [(0, "a"), (2, "c")]);
        t.show_library();
        assert_eq!(t.background_mut().count(), 3);
        assert_eq!(t.position(|n| *n == "c"), Some(2));
    }
}

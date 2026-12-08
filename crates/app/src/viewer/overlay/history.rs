//! Undo/redo by snapshots: before each change the old state is recorded. Drawings are small
//! (a long pen stroke is a few hundred points), so whole copies are simpler than inverse
//! operations and work unchanged when 3.2 makes the state a list of layers.

/// The undo and redo stacks for a value of type `T`.
#[derive(Clone, Debug)]
pub struct History<T> {
    undo: Vec<T>,
    redo: Vec<T>,
    limit: usize,
}

impl<T> History<T> {
    /// Keeps at most `limit` undo steps (the oldest are dropped).
    pub fn new(limit: usize) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            limit: limit.max(1),
        }
    }

    /// The state is about to change from `before`: remember it, and forget what could be
    /// redone.
    pub fn record(&mut self, before: T) {
        self.undo.push(before);
        if self.undo.len() > self.limit {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Go back one step. Returns `false` if there was nothing to undo.
    pub fn undo(&mut self, current: &mut T) -> bool {
        match self.undo.pop() {
            Some(prev) => {
                self.redo.push(std::mem::replace(current, prev));
                true
            }
            None => false,
        }
    }

    /// Go forward again after an undo. Returns `false` if there was nothing to redo.
    pub fn redo(&mut self, current: &mut T) -> bool {
        match self.redo.pop() {
            Some(next) => {
                self.undo.push(std::mem::replace(current, next));
                true
            }
            None => false,
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Apply a change the way the overlay does: record, then modify.
    fn push(h: &mut History<Vec<u32>>, state: &mut Vec<u32>, v: u32) {
        h.record(state.clone());
        state.push(v);
    }

    #[test]
    fn undo_and_redo_walk_the_changes() {
        let mut h = History::new(100);
        let mut s = Vec::new();
        assert!(!h.can_undo() && !h.can_redo());
        assert!(!h.undo(&mut s));
        push(&mut h, &mut s, 1);
        push(&mut h, &mut s, 2);
        push(&mut h, &mut s, 3);
        assert!(h.undo(&mut s));
        assert!(h.undo(&mut s));
        assert_eq!(s, [1]);
        assert!(h.can_redo());
        assert!(h.redo(&mut s));
        assert_eq!(s, [1, 2]);
        assert!(h.undo(&mut s) && h.undo(&mut s));
        assert_eq!(s, Vec::<u32>::new());
        assert!(!h.undo(&mut s), "nothing before the first change");
        assert!(h.redo(&mut s) && h.redo(&mut s) && h.redo(&mut s));
        assert_eq!(s, [1, 2, 3]);
        assert!(!h.redo(&mut s));
    }

    #[test]
    fn a_new_change_drops_the_redo_steps() {
        let mut h = History::new(100);
        let mut s = Vec::new();
        push(&mut h, &mut s, 1);
        push(&mut h, &mut s, 2);
        h.undo(&mut s);
        push(&mut h, &mut s, 7);
        assert!(!h.can_redo());
        assert_eq!(s, [1, 7]);
        h.undo(&mut s);
        assert_eq!(s, [1]);
    }

    #[test]
    fn only_the_last_steps_are_kept() {
        let mut h = History::new(3);
        let mut s = Vec::new();
        for v in 0..10 {
            push(&mut h, &mut s, v);
        }
        while h.undo(&mut s) {}
        assert_eq!(s, (0..7).collect::<Vec<_>>());
    }
}

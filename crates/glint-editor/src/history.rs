use crate::Contents;

/// Most edits kept for undo; older ones are forgotten.
const LIMIT: usize = 200;

/// Undo and redo over whole snapshots of the document's contents. Screenshots carry few
/// annotations, so snapshots stay small and every edit undoes exactly.
#[derive(Debug, Clone, Default)]
pub struct History {
    undo: Vec<Contents>,
    redo: Vec<Contents>,
}

impl History {
    /// Records the contents as they were before an edit.
    pub fn record(&mut self, before: Contents) {
        if self.undo.last() == Some(&before) {
            return;
        }
        self.undo.push(before);
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Forgets the last record, for an edit that turned out to change nothing.
    pub fn discard_last(&mut self) {
        self.undo.pop();
    }

    /// The contents to go back to, given the current ones.
    pub fn undo(&mut self, current: Contents) -> Option<Contents> {
        let previous = self.undo.pop()?;
        self.redo.push(current);
        Some(previous)
    }

    pub fn redo(&mut self, current: Contents) -> Option<Contents> {
        let next = self.redo.pop()?;
        self.undo.push(current);
        Some(next)
    }

    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vello::kurbo::Rect;

    fn cropped(width: f64) -> Contents {
        Contents {
            annotations: Vec::new(),
            crop: Some(Rect::new(0.0, 0.0, width, 10.0)),
        }
    }

    #[test]
    fn undo_and_redo_walk_back_and_forth() {
        let mut history = History::default();
        assert!(!history.can_undo());
        history.record(cropped(1.0));
        history.record(cropped(2.0));
        assert_eq!(history.undo(cropped(3.0)), Some(cropped(2.0)));
        assert_eq!(history.undo(cropped(2.0)), Some(cropped(1.0)));
        assert_eq!(history.undo(cropped(1.0)), None);
        assert!(history.can_redo());
        assert_eq!(history.redo(cropped(1.0)), Some(cropped(2.0)));
        assert_eq!(history.redo(cropped(2.0)), Some(cropped(3.0)));
        assert_eq!(history.redo(cropped(3.0)), None);
    }

    #[test]
    fn a_new_edit_drops_the_redo_branch_and_duplicates_are_skipped() {
        let mut history = History::default();
        history.record(cropped(1.0));
        history.undo(cropped(2.0));
        history.record(cropped(1.0));
        assert!(!history.can_redo());
        history.record(cropped(1.0));
        assert_eq!(history.undo(cropped(5.0)), Some(cropped(1.0)));
        assert!(!history.can_undo());
        history.record(cropped(4.0));
        history.discard_last();
        assert!(!history.can_undo());
    }

    #[test]
    fn keeps_only_the_most_recent_edits() {
        let mut history = History::default();
        for width in 0..LIMIT + 20 {
            history.record(cropped(width as f64));
        }
        let mut steps = 0;
        while history.undo(Contents::default()).is_some() {
            steps += 1;
        }
        assert_eq!(steps, LIMIT);
    }
}

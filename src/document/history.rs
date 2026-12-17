//! Undo and redo. One step is what a single press of Cmd+Z takes back.

use std::ops::Range;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Selection {
    /// Where the selection started.
    pub anchor: usize,
    /// Where the caret is.
    pub head: usize,
}

impl Selection {
    pub fn caret(offset: usize) -> Self {
        Self {
            anchor: offset,
            head: offset,
        }
    }

    pub fn range(self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
}

/// `removed` at `start` was replaced by `inserted`.
#[derive(Clone)]
pub struct Change {
    pub start: usize,
    pub removed: String,
    pub inserted: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// One typed character; a word's worth make one step.
    Type,
    /// One Backspace or Delete; a run of them makes one step.
    Delete,
    /// An input method updating its composing text; always joins.
    Compose,
    /// Paste, cut, newline and the rest, each a step of its own.
    Other,
}

struct Step {
    changes: Vec<Change>,
    before: Selection,
    after: Selection,
    kind: Kind,
}

#[derive(Default)]
pub struct History {
    done: Vec<Step>,
    undone: Vec<Step>,
    /// Whether the last step may still grow.
    open: bool,
}

impl History {
    pub fn record(&mut self, change: Change, before: Selection, after: Selection, kind: Kind) {
        self.undone.clear();
        if self.open
            && let Some(step) = self.done.last_mut()
            && step.takes(&change, kind)
        {
            step.changes.push(change);
            step.after = after;
            return;
        }
        self.done.push(Step {
            changes: vec![change],
            before,
            after,
            kind,
        });
        self.open = true;
    }

    /// Ends the current step.
    pub fn seal(&mut self) {
        self.open = false;
    }

    /// Drops the last step if it inserted and removed nothing overall, as a
    /// cancelled dead key does.
    pub fn forget_if_unchanged(&mut self) {
        let unchanged = self.done.last().is_some_and(|step| {
            step.changes.first().is_some_and(|c| c.removed.is_empty())
                && step
                    .changes
                    .iter()
                    .map(|c| c.inserted.len() as isize - c.removed.len() as isize)
                    .sum::<isize>()
                    == 0
        });
        if unchanged {
            self.done.pop();
        }
        self.open = false;
    }

    pub fn undo(&mut self) -> Option<(Vec<Change>, Selection)> {
        let step = self.done.pop()?;
        let result = (step.changes.clone(), step.before);
        self.undone.push(step);
        self.open = false;
        Some(result)
    }

    pub fn redo(&mut self) -> Option<(Vec<Change>, Selection)> {
        let step = self.undone.pop()?;
        let result = (step.changes.clone(), step.after);
        self.done.push(step);
        self.open = false;
        Some(result)
    }
}

impl Step {
    fn takes(&self, next: &Change, kind: Kind) -> bool {
        let Some(last) = self.changes.last() else {
            return false;
        };
        match kind {
            Kind::Compose => true,
            Kind::Other => false,
            Kind::Type => {
                // A new word after a space starts a new step.
                let new_word = last.inserted.ends_with(char::is_whitespace)
                    && !next.inserted.starts_with(char::is_whitespace);
                self.kind == Kind::Type
                    && next.start == last.start + last.inserted.len()
                    && !new_word
            }
            Kind::Delete => {
                self.kind == Kind::Delete
                    && (next.start == last.start || next.start + next.removed.len() == last.start)
            }
        }
    }
}

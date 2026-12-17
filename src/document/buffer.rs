//! The text being edited, with its selection, undo history and any
//! uncommitted IME input.
//!
//! All offsets are byte offsets into the UTF-8 text unless a name says UTF-16,
//! which is what macOS input methods speak. Only `\n` ends a line.

use std::cell::RefCell;
use std::ops::Range;

use ropey::Rope;
use unicode_segmentation::UnicodeSegmentation;

use super::history::{Change, History, Kind, Selection};
use super::markdown::{Fence, fence_after};

#[derive(Default)]
pub struct Buffer {
    rope: Rope,
    selected: Selection,
    /// Text an input method is still composing, such as a pending dead key.
    marked: Option<Range<usize>>,
    history: History,
    /// Counts changes to the text.
    revision: u64,
    /// The code fence open before each line, worked out as far as asked for.
    fences: RefCell<Vec<Option<Fence>>>,
}

impl Buffer {
    pub fn new(text: &str) -> Self {
        Self {
            rope: Rope::from_str(&unix_newlines(text)),
            ..Self::default()
        }
    }

    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    pub fn len(&self) -> usize {
        self.rope.len_bytes()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn head(&self) -> usize {
        self.selected.head
    }

    pub fn selection(&self) -> Range<usize> {
        self.selected.range()
    }

    pub fn is_reversed(&self) -> bool {
        self.selected.head < self.selected.anchor
    }

    pub fn marked(&self) -> Option<Range<usize>> {
        self.marked.clone()
    }

    pub fn unmark(&mut self) {
        self.marked = None;
        self.history.seal();
    }

    pub fn slice(&self, range: Range<usize>) -> String {
        self.rope
            .slice(self.rope.byte_to_char(range.start)..self.rope.byte_to_char(range.end))
            .to_string()
    }

    pub fn snapshot(&self) -> Rope {
        self.rope.clone()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn byte(&self, offset: usize) -> u8 {
        self.rope.byte(offset)
    }

    /// Moves the caret, keeping the other end of the selection if `extend`.
    pub fn move_to(&mut self, offset: usize, extend: bool) {
        self.selected.head = offset.min(self.len());
        if !extend {
            self.selected.anchor = self.selected.head;
        }
        self.history.seal();
    }

    pub fn select(&mut self, anchor: usize, head: usize) {
        self.move_to(anchor, false);
        self.move_to(head, true);
    }

    pub fn select_all(&mut self) {
        self.select(0, self.len());
    }

    pub fn line_count(&self) -> usize {
        self.rope.len_lines()
    }

    pub fn line_of(&self, offset: usize) -> usize {
        self.rope.byte_to_line(offset)
    }

    /// Where line `index` starts, and its text without the newline.
    pub fn line(&self, index: usize) -> (usize, String) {
        let start = self.rope.line_to_byte(index);
        let mut text = self.rope.line(index).to_string();
        if text.ends_with('\n') {
            text.pop();
        }
        (start, text)
    }

    /// Start of the logical line holding `offset`.
    pub fn line_start(&self, offset: usize) -> usize {
        self.rope.line_to_byte(self.line_of(offset))
    }

    /// End of the logical line holding `offset`, before its newline.
    pub fn line_end(&self, offset: usize) -> usize {
        let line = self.line_of(offset);
        if line + 1 < self.line_count() {
            self.rope.line_to_byte(line + 1) - 1
        } else {
            self.len()
        }
    }

    /// The previous grapheme boundary.
    pub fn previous(&self, offset: usize) -> usize {
        let start = self.line_start(offset);
        if offset == start {
            return offset.saturating_sub(1);
        }
        let head = self.slice(start..offset);
        head.grapheme_indices(true)
            .next_back()
            .map_or(start, |(i, _)| start + i)
    }

    /// The next grapheme boundary.
    pub fn next(&self, offset: usize) -> usize {
        let end = self.line_end(offset);
        if offset >= end {
            return (offset + 1).min(self.len());
        }
        let tail = self.slice(offset..end);
        offset + tail.graphemes(true).next().map_or(0, str::len)
    }

    /// The start of the word before `offset`.
    pub fn previous_word(&self, offset: usize) -> usize {
        let start = self.line_start(offset);
        if offset == start {
            return offset.saturating_sub(1);
        }
        self.slice(start..offset)
            .split_word_bound_indices()
            .rev()
            .find(|(_, word)| is_word(word))
            .map_or(start, |(i, _)| start + i)
    }

    /// The end of the word after `offset`.
    pub fn next_word(&self, offset: usize) -> usize {
        let end = self.line_end(offset);
        if offset >= end {
            return (offset + 1).min(self.len());
        }
        self.slice(offset..end)
            .split_word_bound_indices()
            .find(|(_, word)| is_word(word))
            .map_or(end, |(i, word)| offset + i + word.len())
    }

    /// The word, or run of space or punctuation, around `offset`.
    pub fn word_at(&self, offset: usize) -> Range<usize> {
        let (start, text) = self.line(self.line_of(offset));
        let local = offset - start;
        text.split_word_bound_indices()
            .map(|(i, word)| i..i + word.len())
            .take_while(|range| range.start <= local)
            .last()
            .map_or(offset..offset, |r| start + r.start..start + r.end)
    }

    /// The whole line around `offset`, with its newline.
    pub fn paragraph_at(&self, offset: usize) -> Range<usize> {
        self.line_start(offset)..(self.line_end(offset) + 1).min(self.len())
    }

    /// The code fence that line `index` starts inside, if any.
    pub fn fence_before(&self, index: usize) -> Option<Fence> {
        let mut fences = self.fences.borrow_mut();
        if fences.is_empty() {
            fences.push(None);
        }
        while fences.len() <= index {
            let line = fences.len() - 1;
            let after = fence_after(&self.line(line).1, fences[line]);
            fences.push(after);
        }
        fences[index]
    }

    /// Every change to the text goes through here.
    fn splice(&mut self, range: Range<usize>, text: &str) -> Change {
        let change = Change {
            start: range.start,
            removed: self.slice(range.clone()),
            inserted: text.to_owned(),
        };
        // Lines up to the edited one keep their fence state.
        let line = self.line_of(range.start);
        self.fences.get_mut().truncate(line + 1);
        let start = self.rope.byte_to_char(range.start);
        let end = self.rope.byte_to_char(range.end);
        self.rope.remove(start..end);
        self.rope.insert(start, text);
        self.revision += 1;
        change
    }

    fn edit(&mut self, range: Range<usize>, text: &str, kind: Kind) {
        let before = self.selected;
        let change = self.splice(range, text);
        self.selected = Selection::caret(change.start + text.len());
        self.history.record(change, before, self.selected, kind);
    }

    /// Swaps in a whole new text as one edit, keeping the caret where it was
    /// as far as that goes.
    pub fn replace_all(&mut self, text: &str) {
        let caret = self.head();
        self.replace(Some(0..self.len()), text);
        let mut caret = caret.min(self.len());
        while caret > 0 && !self.rope_is_boundary(caret) {
            caret -= 1;
        }
        self.move_to(caret, false);
    }

    fn rope_is_boundary(&self, offset: usize) -> bool {
        self.rope.char_to_byte(self.rope.byte_to_char(offset)) == offset
    }

    /// Commits `text` over `range`, the composing text, or the selection.
    pub fn replace(&mut self, range: Option<Range<usize>>, text: &str) {
        let composing = self.marked.take();
        let kind = if composing.is_some() {
            Kind::Compose
        } else if range.is_none()
            && self.selection().is_empty()
            && text.graphemes(true).count() == 1
            && text != "\n"
        {
            Kind::Type
        } else {
            Kind::Other
        };
        let range = range.or(composing).unwrap_or_else(|| self.selection());
        self.edit(range, &unix_newlines(text), kind);
        if kind == Kind::Compose {
            self.history.seal();
        }
    }

    /// Puts composing text in the buffer. `selected` is relative to `text`.
    pub fn replace_and_mark(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected_utf16: Option<Range<usize>>,
    ) {
        let composing = self.marked.take();
        let kind = if composing.is_some() {
            Kind::Compose
        } else {
            Kind::Other
        };
        let range = range.or(composing).unwrap_or_else(|| self.selection());
        let start = range.start;
        self.edit(range, text, kind);
        self.marked = (!text.is_empty()).then(|| start..start + text.len());
        let selected = selected_utf16.map_or(text.len()..text.len(), |r| {
            byte_in(text, r.start)..byte_in(text, r.end)
        });
        self.selected = Selection {
            anchor: start + selected.start,
            head: start + selected.end,
        };
        if text.is_empty() {
            self.history.forget_if_unchanged();
        }
    }

    /// Removes the selection, or else from the caret to `target`.
    pub fn delete_to(&mut self, target: usize) {
        let mut range = self.selection();
        let mut kind = Kind::Other;
        if range.is_empty() {
            let head = self.head();
            range = head.min(target)..head.max(target);
            kind = Kind::Delete;
        }
        if !range.is_empty() {
            self.marked = None;
            self.edit(range, "", kind);
        }
    }

    pub fn delete_backward(&mut self) {
        self.delete_to(self.previous(self.head()));
    }

    pub fn delete_forward(&mut self) {
        self.delete_to(self.next(self.head()));
    }

    pub fn undo(&mut self) {
        let Some((changes, selected)) = self.history.undo() else {
            return;
        };
        for change in changes.iter().rev() {
            let range = change.start..change.start + change.inserted.len();
            self.splice(range, &change.removed);
        }
        self.selected = selected;
        self.marked = None;
    }

    pub fn redo(&mut self) {
        let Some((changes, selected)) = self.history.redo() else {
            return;
        };
        for change in &changes {
            let range = change.start..change.start + change.removed.len();
            self.splice(range, &change.inserted);
        }
        self.selected = selected;
        self.marked = None;
    }

    pub fn offset_to_utf16(&self, offset: usize) -> usize {
        self.rope.char_to_utf16_cu(self.rope.byte_to_char(offset))
    }

    pub fn offset_from_utf16(&self, offset: usize) -> usize {
        let offset = offset.min(self.rope.len_utf16_cu());
        self.rope.char_to_byte(self.rope.utf16_cu_to_char(offset))
    }

    pub fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    pub fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }
}

fn unix_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn is_word(segment: &str) -> bool {
    segment.chars().any(char::is_alphanumeric)
}

/// Byte offset in `text` of a UTF-16 offset.
fn byte_in(text: &str, utf16: usize) -> usize {
    let mut units = 0;
    for (i, c) in text.char_indices() {
        if units >= utf16 {
            return i;
        }
        units += c.len_utf16();
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn type_str(b: &mut Buffer, text: &str) {
        for c in text.chars() {
            b.replace(None, &c.to_string());
        }
    }

    #[test]
    fn dead_key_composes_into_one_character() {
        let mut b = Buffer::new("");
        type_str(&mut b, "M");
        b.replace_and_mark(None, "¨", None);
        assert_eq!(b.text(), "M¨");
        assert_eq!(b.marked(), Some(1..3));
        b.replace(None, "ü");
        assert_eq!(b.text(), "Mü");
        assert_eq!(b.marked(), None);
        assert_eq!(b.head(), 3);
        b.undo();
        assert_eq!(b.text(), "M", "the composition is one undo step");
    }

    #[test]
    fn cancelled_composition_leaves_nothing() {
        let mut b = Buffer::new("");
        type_str(&mut b, "a");
        b.replace_and_mark(None, "¨", None);
        b.replace_and_mark(None, "", None);
        assert_eq!(b.text(), "a");
        assert_eq!(b.marked(), None);
        b.undo();
        assert_eq!(b.text(), "");
    }

    #[test]
    fn undo_takes_back_a_word_at_a_time() {
        let mut b = Buffer::new("");
        type_str(&mut b, "one two");
        b.undo();
        assert_eq!(b.text(), "one ");
        b.undo();
        assert_eq!(b.text(), "");
        b.redo();
        b.redo();
        assert_eq!((b.text().as_str(), b.head()), ("one two", 7));
    }

    #[test]
    fn moving_the_caret_ends_an_undo_step() {
        let mut b = Buffer::new("");
        type_str(&mut b, "ab");
        b.move_to(1, false);
        b.move_to(2, false);
        type_str(&mut b, "c");
        b.undo();
        assert_eq!(b.text(), "ab");
    }

    #[test]
    fn a_run_of_backspaces_is_one_step_and_restores_the_caret() {
        let mut b = Buffer::new("hello");
        b.move_to(5, false);
        b.delete_backward();
        b.delete_backward();
        assert_eq!(b.text(), "hel");
        b.undo();
        assert_eq!((b.text().as_str(), b.head()), ("hello", 5));
    }

    #[test]
    fn undo_restores_a_replaced_selection_and_a_new_edit_drops_redo() {
        let mut b = Buffer::new("hello");
        b.select(5, 1);
        b.replace(None, "i");
        assert_eq!(b.text(), "hi");
        b.undo();
        assert_eq!(b.text(), "hello");
        assert_eq!((b.selection(), b.is_reversed()), (1..5, true));
        b.replace(None, "x");
        b.redo();
        assert_eq!(b.text(), "hx");
    }

    #[test]
    fn backspace_removes_a_whole_grapheme() {
        for grapheme in ["e\u{301}", "👩‍👩‍👧", "漢"] {
            let mut b = Buffer::new(&format!("a{grapheme}"));
            b.move_to(b.len(), false);
            b.delete_backward();
            assert_eq!(b.text(), "a", "{grapheme}");
        }
    }

    #[test]
    fn movement_crosses_line_breaks_one_at_a_time() {
        let b = Buffer::new("ab\n\ncd");
        assert_eq!(b.next(2), 3);
        assert_eq!(b.next(3), 4);
        assert_eq!(b.previous(4), 3);
        assert_eq!(b.previous(3), 2);
        assert_eq!(b.previous(0), 0);
        assert_eq!(b.next(b.len()), b.len());
        assert_eq!((b.line_start(1), b.line_end(1)), (0, 2));
        assert_eq!((b.line_start(3), b.line_end(3)), (3, 3));
    }

    #[test]
    fn only_newline_ends_a_line() {
        let b = Buffer::new("a\u{2028}b\u{000C}c\r\nd\re");
        assert_eq!(b.line_count(), 3);
        assert_eq!(b.line(0).1, "a\u{2028}b\u{000C}c");
        assert_eq!(b.line(2), (b.len() - 1, "e".to_owned()));
    }

    #[test]
    fn words_skip_space_and_punctuation() {
        let b = Buffer::new("Hi, don't stop.\nGo");
        assert_eq!(b.next_word(0), 2);
        assert_eq!(b.next_word(2), 9);
        assert_eq!(b.previous_word(15), 10);
        assert_eq!(b.previous_word(10), 4);
        assert_eq!(b.previous_word(16), 15);
        assert_eq!(b.word_at(6), 4..9);
        assert_eq!(b.paragraph_at(6), 0..16);
        assert_eq!(b.paragraph_at(17), 16..18);
    }

    #[test]
    fn fence_state_follows_edits() {
        let mut b = Buffer::new("a\nb\nc");
        assert_eq!(b.fence_before(2), None);
        b.move_to(0, false);
        b.replace(None, "```");
        assert!(b.fence_before(2).is_some());
        b.undo();
        assert_eq!(b.fence_before(2), None);
    }

    #[test]
    fn utf16_offsets_round_trip() {
        let b = Buffer::new("aü😀z");
        for offset in [0, 1, 3, 7, 8] {
            assert_eq!(b.offset_from_utf16(b.offset_to_utf16(offset)), offset);
        }
        assert_eq!(b.offset_to_utf16(7), 4);
    }
}

//! The text being edited, with its selection and any uncommitted IME input.
//!
//! All offsets are byte offsets into the UTF-8 text unless a name says UTF-16,
//! which is what macOS input methods speak.

use std::ops::Range;

use ropey::Rope;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default)]
pub struct Buffer {
    rope: Rope,
    /// Where the selection started.
    anchor: usize,
    /// Where the caret is.
    head: usize,
    /// Text an input method is still composing, such as a pending dead key.
    marked: Option<Range<usize>>,
}

impl Buffer {
    pub fn new(text: &str) -> Self {
        let rope = Rope::from_str(text);
        let end = rope.len_bytes();
        Self {
            rope,
            anchor: end,
            head: end,
            marked: None,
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
        self.head
    }

    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    pub fn is_reversed(&self) -> bool {
        self.head < self.anchor
    }

    pub fn marked(&self) -> Option<Range<usize>> {
        self.marked.clone()
    }

    pub fn unmark(&mut self) {
        self.marked = None;
    }

    pub fn slice(&self, range: Range<usize>) -> String {
        self.rope
            .slice(self.rope.byte_to_char(range.start)..self.rope.byte_to_char(range.end))
            .to_string()
    }

    /// Moves the caret, keeping the other end of the selection if `extend`.
    pub fn move_to(&mut self, offset: usize, extend: bool) {
        self.head = offset.min(self.len());
        if !extend {
            self.anchor = self.head;
        }
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.head = self.len();
    }

    /// Start of the logical line holding `offset`.
    pub fn line_start(&self, offset: usize) -> usize {
        self.rope.line_to_byte(self.rope.byte_to_line(offset))
    }

    /// End of the logical line holding `offset`, before its newline.
    pub fn line_end(&self, offset: usize) -> usize {
        let line = self.rope.byte_to_line(offset);
        if line + 1 < self.rope.len_lines() {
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

    fn splice(&mut self, range: Range<usize>, text: &str) {
        let start = self.rope.byte_to_char(range.start);
        let end = self.rope.byte_to_char(range.end);
        self.rope.remove(start..end);
        self.rope.insert(start, text);
    }

    /// Commits `text` over `range`, the composing text, or the selection.
    pub fn replace(&mut self, range: Option<Range<usize>>, text: &str) {
        let range = range
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection());
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let start = range.start;
        self.splice(range, &text);
        self.marked = None;
        self.move_to(start + text.len(), false);
    }

    /// Puts composing text in the buffer. `selected` is relative to `text`.
    pub fn replace_and_mark(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected_utf16: Option<Range<usize>>,
    ) {
        let range = range
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection());
        let start = range.start;
        self.splice(range, text);
        self.marked = (!text.is_empty()).then(|| start..start + text.len());
        let selected = selected_utf16.map_or(text.len()..text.len(), |r| {
            byte_in(text, r.start)..byte_in(text, r.end)
        });
        self.anchor = start + selected.start;
        self.head = start + selected.end;
    }

    pub fn delete_backward(&mut self) {
        if self.selection().is_empty() {
            self.anchor = self.previous(self.head);
        }
        self.replace(Some(self.selection()), "");
    }

    pub fn delete_forward(&mut self) {
        if self.selection().is_empty() {
            self.anchor = self.next(self.head);
        }
        self.replace(Some(self.selection()), "");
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

    #[test]
    fn dead_key_composes_into_one_character() {
        let mut b = Buffer::new("M");
        b.replace_and_mark(None, "¨", None);
        assert_eq!(b.text(), "M¨");
        assert_eq!(b.marked(), Some(1..3));
        b.replace(None, "ü");
        assert_eq!(b.text(), "Mü");
        assert_eq!(b.marked(), None);
        assert_eq!(b.head(), 3);
    }

    #[test]
    fn cancelled_composition_leaves_nothing() {
        let mut b = Buffer::new("a");
        b.replace_and_mark(None, "¨", None);
        b.replace_and_mark(None, "", None);
        assert_eq!(b.text(), "a");
        assert_eq!(b.marked(), None);
    }

    #[test]
    fn backspace_removes_a_whole_grapheme() {
        for grapheme in ["e\u{301}", "👩‍👩‍👧", "漢"] {
            let mut b = Buffer::new(&format!("a{grapheme}"));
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
    fn utf16_offsets_round_trip() {
        let b = Buffer::new("aü😀z");
        for offset in [0, 1, 3, 7, 8] {
            assert_eq!(b.offset_from_utf16(b.offset_to_utf16(offset)), offset);
        }
        assert_eq!(b.offset_to_utf16(7), 4);
    }

    #[test]
    fn typing_replaces_a_reversed_selection() {
        let mut b = Buffer::new("hello");
        b.move_to(1, true);
        assert!(b.is_reversed());
        b.replace(None, "i\r\n");
        assert_eq!(b.text(), "hi\n");
    }
}

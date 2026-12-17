//! Which lines focus mode keeps bright.

use std::ops::Range;

use super::buffer::Buffer;
use super::markdown::opening_fence;

/// The paragraphs holding the selection, as line numbers. A paragraph is a
/// run of non-blank lines; a fenced code block is one of its own. A caret on
/// a blank line has none.
pub fn lines(buffer: &Buffer) -> Range<usize> {
    let selection = buffer.selection();
    let first = paragraph(buffer, buffer.line_of(selection.start));
    let last = paragraph(buffer, buffer.line_of(selection.end));
    first.start..last.end
}

fn paragraph(buffer: &Buffer, line: usize) -> Range<usize> {
    let fenced =
        |i: usize| buffer.fence_before(i).is_some() || opening_fence(&buffer.line(i).1).is_some();
    let blank = |i: usize| buffer.line(i).1.trim().is_empty();
    let count = buffer.line_count();

    if fenced(line) {
        let mut start = line;
        while buffer.fence_before(start).is_some() {
            start -= 1;
        }
        let mut end = start + 1;
        while end < count && buffer.fence_before(end).is_some() {
            end += 1;
        }
        return start..end;
    }
    if blank(line) {
        return line..line;
    }
    let joins = |i: usize| !blank(i) && !fenced(i);
    let mut start = line;
    while start > 0 && joins(start - 1) {
        start -= 1;
    }
    let mut end = line + 1;
    while end < count && joins(end) {
        end += 1;
    }
    start..end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str, offset: usize) -> Range<usize> {
        let mut buffer = Buffer::new(text);
        buffer.move_to(offset, false);
        lines(&buffer)
    }

    #[test]
    fn a_paragraph_ends_at_blank_lines() {
        let text = "one\ntwo\n\nthree\n";
        assert_eq!(at(text, 0), 0..2);
        assert_eq!(at(text, 5), 0..2);
        assert_eq!(at(text, 8), 2..2, "nothing on a blank line");
        assert_eq!(at(text, 10), 3..4);
    }

    #[test]
    fn a_fence_is_one_paragraph_blank_lines_and_all() {
        let text = "intro\n```\na\n\nb\n```\nafter";
        assert_eq!(at(text, 0), 0..1);
        for needle in ["```\na", "b\n"] {
            assert_eq!(at(text, text.find(needle).unwrap()), 1..6);
        }
        assert_eq!(at(text, 11), 1..6, "the blank line inside");
        assert_eq!(at(text, text.len()), 6..7);
    }

    #[test]
    fn a_selection_keeps_every_paragraph_it_touches() {
        let mut buffer = Buffer::new("a\n\nb\n\nc");
        buffer.select(0, 3);
        assert_eq!(lines(&buffer), 0..3);
    }
}

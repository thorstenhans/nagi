//! Auto-closing pairs: Markdown markers and code fences.

use super::buffer::Buffer;
use super::edit::inside_fence;
use super::markdown::{Fence, closes_fence, code_spans, opening_fence};

/// The text of the caret's line before and after it.
fn around(buffer: &Buffer) -> (String, String) {
    let selection = buffer.selection();
    let start = buffer.line_start(selection.start);
    let end = buffer.line_end(selection.end);
    (
        buffer.slice(start..selection.start),
        buffer.slice(selection.end..end),
    )
}

fn run_at_end(text: &str, c: char) -> usize {
    text.chars().rev().take_while(|&x| x == c).count()
}

fn run_at_start(text: &str, c: char) -> usize {
    text.chars().take_while(|&x| x == c).count()
}

fn is_marker(c: char) -> bool {
    matches!(c, '*' | '_' | '`' | '~')
}

/// Whether the caret sits in an opened and still empty pair of `c`.
fn in_empty_pair(before: &str, after: &str, c: char) -> bool {
    let run = run_at_end(before, c);
    run > 0
        && run_at_start(after, c) == run
        && before[..before.len() - run]
            .chars()
            .next_back()
            .is_none_or(|p| p.is_whitespace() || "([{\"'".contains(p))
}

fn in_code(buffer: &Buffer, before: &str) -> bool {
    let at = buffer.selection().start;
    let line = buffer.line(buffer.line_of(at)).1;
    inside_fence(buffer, at)
        || code_spans(&line)
            .iter()
            .any(|span| span.start < before.len() && before.len() < span.end - 1)
}

/// Types one character the auto-closing way. Returns false, having done
/// nothing, where it should be typed as usual.
pub fn type_char(buffer: &mut Buffer, c: char) -> bool {
    let selection = buffer.selection();
    let (before, after) = around(buffer);

    // A space right inside an empty pair means it was not a pair after all, as
    // at the start of a "* " list item or in "2 * 3".
    if c == ' ' {
        let Some(marker) = before.chars().next_back().filter(|&m| is_marker(m)) else {
            return false;
        };
        if !selection.is_empty() || !in_empty_pair(&before, &after, marker) {
            return false;
        }
        let closing = run_at_start(&after, marker);
        buffer.replace(Some(selection.start..selection.start + closing), " ");
        return true;
    }
    if !is_marker(c) {
        return false;
    }

    // Typing a marker over a selection wraps it, and keeps it selected.
    if !selection.is_empty() {
        if inside_fence(buffer, selection.start) {
            return false;
        }
        let text = buffer.slice(selection.clone());
        buffer.replace(Some(selection.clone()), &format!("{c}{text}{c}"));
        buffer.select(selection.start + 1, selection.start + 1 + text.len());
        return true;
    }

    let previous = before.chars().next_back();
    let next = after.chars().next();

    // Over a closing marker that is already there.
    if next == Some(c)
        && before.contains(c)
        && previous.is_some_and(|p| !p.is_whitespace())
        && !in_empty_pair(&before, &after, c)
    {
        buffer.move_to(selection.start + 1, false);
        return true;
    }
    if inside_fence(buffer, selection.start) || in_code(buffer, &before) {
        return false;
    }

    let both = |buffer: &mut Buffer, opening: &str, closing: &str| {
        let caret = selection.start + opening.len();
        buffer.replace(None, &format!("{opening}{closing}"));
        buffer.move_to(caret, false);
    };
    // Room for a closing marker: nothing that it would stick to.
    let free = next.is_none_or(|n| n.is_whitespace() || ")]}.,;:!?\"'".contains(n));

    // A third tilde or backtick starts a fence, so drop what was added.
    if c == '~' && in_empty_pair(&before, &after, '~') && run_at_end(&before, '~') == 2 {
        let closing = selection.start..selection.start + 2;
        buffer.replace(Some(closing), "~");
        return true;
    }

    // "*|*" grows into "**|**".
    if in_empty_pair(&before, &after, c) && c != '`' {
        both(buffer, &c.to_string(), &c.to_string());
        return true;
    }
    if c == '~' {
        // One tilde means "about"; the second makes strikethrough.
        if run_at_end(&before, '~') == 1 && free {
            both(buffer, "~", "~~");
            return true;
        }
        return false;
    }
    // Not after a word, as in snake_case or 2*3, and a third backtick is the
    // start of a fence.
    let after_word = previous.is_some_and(|p| p.is_alphanumeric() || p == c || p == '\\');
    if free && !after_word {
        both(buffer, &c.to_string(), &c.to_string());
        return true;
    }
    false
}

/// Backspace inside an empty pair takes the partner too.
pub fn delete_pair(buffer: &mut Buffer) -> bool {
    let selection = buffer.selection();
    if !selection.is_empty() {
        return false;
    }
    let (before, after) = around(buffer);
    let Some(marker) = before.chars().next_back().filter(|&m| is_marker(m)) else {
        return false;
    };
    if !in_empty_pair(&before, &after, marker) || inside_fence(buffer, selection.start) {
        return false;
    }
    let at = selection.start;
    buffer.replace(Some(at - 1..at + 1), "");
    buffer.move_to(at - 1, false);
    true
}

/// Return at the end of a line that opens a fence nothing closes: adds the
/// closing fence and leaves the caret on the empty line between.
pub fn close_fence(buffer: &mut Buffer) -> bool {
    let selection = buffer.selection();
    let index = buffer.line_of(selection.start);
    let (start, line) = buffer.line(index);
    if !selection.is_empty()
        || selection.start != start + line.len()
        || buffer.fence_before(index).is_some()
    {
        return false;
    }
    let Some(fence) = opening_fence(&line) else {
        return false;
    };
    if is_closed(buffer, index, fence) {
        return false;
    }
    let indent = &line[..line.len() - line.trim_start_matches(' ').len()];
    let marker: String = line
        .trim_start()
        .chars()
        .take_while(|&c| c == '`' || c == '~')
        .collect();
    let caret = selection.start + 1 + indent.len();
    buffer.replace(None, &format!("\n{indent}\n{indent}{marker}"));
    buffer.move_to(caret, false);
    true
}

/// Whether the fence opened on line `index` already has its closing line.
fn is_closed(buffer: &Buffer, index: usize, fence: Fence) -> bool {
    let count = buffer.line_count();
    // The next fence line either closes this one or starts another block.
    let next = (index + 1..count)
        .map(|i| buffer.line(i).1)
        .find(|l| closes_fence(l, fence) || opening_fence(l).is_some());
    let closes = next.is_some_and(|l| closes_fence(&l, fence));
    // If the document ends inside a block, that line was another block's
    // opening fence.
    let last = buffer.line(count - 1).1;
    let open_at_end = match buffer.fence_before(count - 1) {
        Some(open) => !closes_fence(&last, open),
        None => opening_fence(&last).is_some(),
    };
    closes && !open_at_end
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Types `keys` at the end of `text`, `<` being Backspace and `\n` Return,
    /// and shows the caret as `|`.
    fn typed(text: &str, keys: &str) -> String {
        let mut b = Buffer::new(text);
        b.move_to(b.len(), false);
        for key in keys.chars() {
            match key {
                '<' => {
                    if !delete_pair(&mut b) {
                        b.delete_backward();
                    }
                }
                '\n' => crate::document::edit::smart_return(&mut b),
                c => {
                    if !type_char(&mut b, c) {
                        b.replace(None, &c.to_string());
                    }
                }
            }
        }
        let mut out = b.text();
        out.insert(b.head(), '|');
        out
    }

    #[test]
    fn return_after_three_backticks_and_a_language_closes_the_block() {
        assert_eq!(typed("", "```rust\n"), "```rust\n|\n```");
        assert_eq!(typed("", "```\n"), "```\n|\n```");
        assert_eq!(typed("", "~~~\n"), "~~~\n|\n~~~");
        assert_eq!(
            typed("", "```rust\nlet a = *b;\n"),
            "```rust\nlet a = *b;\n|\n```"
        );
    }

    #[test]
    fn a_closed_block_gets_no_second_closing_fence() {
        let mut b = Buffer::new("```rust\nx\n```\n\nafter");
        b.move_to(7, false);
        crate::document::edit::smart_return(&mut b);
        assert_eq!(b.text(), "```rust\n\nx\n```\n\nafter");

        // A new block above an existing one still gets its own.
        for below in ["```python\ny\n```", "```\ny\n```"] {
            let mut b = Buffer::new(&format!("```rust\n\n{below}"));
            b.move_to(7, false);
            crate::document::edit::smart_return(&mut b);
            assert_eq!(b.text(), format!("```rust\n\n```\n\n{below}"));
        }
    }

    #[test]
    fn markers_open_as_pairs_and_are_typed_over() {
        assert_eq!(typed("", "*"), "*|*");
        assert_eq!(typed("", "**"), "**|**");
        assert_eq!(typed("", "*it*"), "*it*|");
        assert_eq!(typed("", "**bold**"), "**bold**|");
        assert_eq!(typed("", "__bold__"), "__bold__|");
        assert_eq!(typed("", "~~gone~~"), "~~gone~~|");
        assert_eq!(typed("say ", "`foo`"), "say `foo`|");
        assert_eq!(typed("", "`a*b_c`"), "`a*b_c`|");
    }

    #[test]
    fn markers_that_are_not_pairs_stay_single() {
        assert_eq!(typed("", "* item"), "* item|");
        assert_eq!(typed("2 ", "* 3"), "2 * 3|");
        assert_eq!(typed("", "snake_case"), "snake_case|");
        assert_eq!(typed("", "2*3"), "2*3|");
        assert_eq!(typed("", "~5"), "~5|");
        assert_eq!(typed("", r"\*"), r"\*|");
    }

    #[test]
    fn backspace_takes_both_halves_of_an_empty_pair() {
        assert_eq!(typed("", "**<"), "*|*");
        assert_eq!(typed("", "**<<"), "|");
        assert_eq!(typed("", "`<"), "|");
        assert_eq!(typed("", "`a<<"), "|");
    }

    #[test]
    fn a_marker_typed_over_a_selection_wraps_it() {
        let mut b = Buffer::new("a word b");
        b.select(2, 6);
        assert!(type_char(&mut b, '*'));
        assert!(type_char(&mut b, '*'));
        assert_eq!(b.text(), "a **word** b");
        assert_eq!(b.slice(b.selection()), "word");
    }
}

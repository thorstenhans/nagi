//! Markdown-aware editing, ported from omawrite's `Main.qml` and
//! `EditorMutations.js` (MIT, © David Heinemeier Hansson). Each command is a
//! single undo step.

use std::ops::Range;
use std::sync::LazyLock;

use fancy_regex::Regex;

use super::buffer::Buffer;
use super::markdown::{Kind, fence_after, inline_markup};

macro_rules! regex {
    ($pattern:literal) => {{
        static REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).unwrap());
        &*REGEX
    }};
}

fn is_match(regex: &Regex, text: &str) -> bool {
    regex.is_match(text).unwrap_or(false)
}

fn blank(text: &str) -> bool {
    text.trim().is_empty()
}

/// Whether `position` is code within a fence: past the opening run, or before
/// the end of the closing line.
pub fn inside_fence(buffer: &Buffer, position: usize) -> bool {
    let index = buffer.line_of(position);
    let (start, line) = buffer.line(index);
    let before = buffer.fence_before(index);
    let after = fence_after(&line, before);
    match (before, after) {
        (None, Some(fence)) => position - start >= fence.opened_at(&line),
        (Some(_), None) => position - start < line.len(),
        _ => after.is_some(),
    }
}

/// Return: continues a list or quote, or starts a new paragraph.
pub fn smart_return(buffer: &mut Buffer) {
    if !super::pairs::close_fence(buffer) {
        plain_return(buffer);
    }
}

/// [`smart_return`] without closing code fences.
pub fn plain_return(buffer: &mut Buffer) {
    let selection = buffer.selection();
    let line_start = buffer.line_start(selection.start);
    if inside_fence(buffer, selection.start) {
        buffer.replace(None, "\n");
        return;
    }
    let head = buffer.slice(line_start..selection.start);
    let item = regex!(r"^(\s*)([-+*]|\d+[.)]|>+)\s+(.*)$");
    if let Ok(Some(found)) = item.captures(&head) {
        let part = |i| found.get(i).map_or("", |m| m.as_str());
        if part(3).is_empty() {
            // An item left empty ends the list.
            buffer.replace(Some(line_start..selection.end), "\n");
            return;
        }
        let marker = part(2);
        let next = match marker.strip_suffix(['.', ')']) {
            Some(number) => {
                let number = number.parse::<u64>().unwrap_or(0).saturating_add(1);
                format!("{number}{}", &marker[marker.len() - 1..])
            }
            None => marker.to_owned(),
        };
        let text = format!("\n{}{next} ", part(1));
        buffer.replace(None, &text);
        return;
    }
    // A new paragraph stands a blank line apart, unless this line is blank
    // already. The break lands on what the selection leaves behind.
    let rest = buffer.slice(selection.end..buffer.line_end(selection.end));
    let stands_apart = !(blank(&head) && blank(&rest));
    buffer.replace(None, if stands_apart { "\n\n" } else { "\n" });
}

/// Backspace after a paragraph break takes both newlines. Returns false, doing
/// nothing, where a plain Backspace is wanted.
pub fn delete_paragraph_break(buffer: &mut Buffer) -> bool {
    let head = buffer.head();
    if !buffer.selection().is_empty()
        || head < 2
        || buffer.byte(head - 1) != b'\n'
        || buffer.byte(head - 2) != b'\n'
    {
        return false;
    }
    let start = head - 2;
    let line_end = buffer.line_end(head);
    if blank(&buffer.slice(head..line_end)) {
        // On a blank line, both go only while a blank line of the gap would
        // survive them.
        let above = buffer.slice(buffer.line_start(start)..start);
        if blank(&above) || line_end == buffer.len() {
            return false;
        }
        let below = line_end + 1;
        if !blank(&buffer.slice(below..buffer.line_end(below))) {
            return false;
        }
    }
    buffer.replace(Some(start..head), "");
    true
}

/// Tab and Shift+Tab move the list items touched by four spaces. Returns false
/// where the key should do what it usually does.
pub fn indent_list_items(buffer: &mut Buffer, outdent: bool) -> bool {
    let list_item = |line: &str| {
        is_match(regex!(r"^[ \t]*(?:[-+*]|\d+[.)])[ \t]"), line)
            && !is_match(regex!(r"^ {0,3}([-*])([ \t]*\1){2,}[ \t]*$"), line)
    };
    // A tab runs to the next four-column stop.
    let columns = |line: &str| {
        line.chars()
            .take_while(|&c| c == ' ' || c == '\t')
            .fold(0, |column, c| {
                if c == '\t' {
                    column + 4 - column % 4
                } else {
                    column + 1
                }
            })
    };

    let selection = buffer.selection();
    let start = buffer.line_start(selection.start);
    // A selection that ends at the start of a line leaves that line be.
    let end = buffer.line_end(selection.end.saturating_sub(1).max(start));
    let old = buffer.slice(start..end);
    let lines: Vec<&str> = old.split('\n').collect();
    let mut filled = lines.iter().filter(|l| !blank(l)).peekable();
    if !filled.peek().is_some_and(|l| list_item(l))
        || filled
            .clone()
            .any(|l| !l.starts_with(char::is_whitespace) && !list_item(l))
        || inside_fence(buffer, start)
        || inside_fence(buffer, end)
    {
        return false;
    }

    // Every line moves by the same step, keeping the nesting among them.
    let shallowest = filled.map(|l| columns(l)).min().unwrap_or(0).min(4);
    if outdent && shallowest == 0 {
        return true;
    }
    let moved: Vec<String> = lines
        .iter()
        .map(|line| {
            if blank(line) {
                return (*line).to_owned();
            }
            let width = if outdent {
                columns(line) - shallowest
            } else {
                columns(line) + 4
            };
            " ".repeat(width) + line.trim_start_matches([' ', '\t'])
        })
        .collect();
    let new = moved.join("\n");

    // Neither end of the selection leaves its line.
    let first_change = moved[0].len() as isize - lines[0].len() as isize;
    let from = (selection.start as isize + first_change).max(start as isize) as usize;
    let last_start = start + new.len() - moved.last().map_or(0, String::len);
    let shifted = selection.end as isize + new.len() as isize - old.len() as isize;
    let to = from.max(last_start).max(shifted.max(0) as usize);
    let forward = buffer.head() == selection.end;
    buffer.replace(Some(start..end), &new);
    if forward {
        buffer.select(from, to);
    } else {
        buffer.select(to, from);
    }
    true
}

struct Span {
    whole: Range<usize>,
    content: Range<usize>,
    /// Where the visible text ends, before any emphasis closing with it.
    text_end: usize,
}

/// The emphasis of `marker`'s kind around the caret.
fn emphasis_at(buffer: &Buffer, position: usize, marker: &str) -> Option<Span> {
    let index = buffer.line_of(position);
    let (start, line) = buffer.line(index);
    let before = buffer.fence_before(index);
    if before.is_some() || fence_after(&line, before).is_some() {
        return None;
    }
    let kind = match marker {
        "**" => Kind::Bold,
        "~~" => Kind::Strikethrough,
        _ => Kind::Italic,
    };
    let at = position - start;
    let markup = inline_markup(&line);
    let item = markup.iter().find(|item| {
        item.kind == kind && at >= item.markers[0].start && at <= item.markers[1].end
    })?;
    let mut text_end = item.content.end;
    while let Some(nested) = markup.iter().find(|nested| {
        let closing = &nested.markers[1];
        closing.start >= item.content.start && !closing.is_empty() && closing.end == text_end
    }) {
        text_end = nested.markers[1].start;
    }
    Some(Span {
        whole: start + item.markers[0].start..start + item.markers[1].end,
        content: start + item.content.start..start + item.content.end,
        text_end: start + text_end,
    })
}

/// Bold, italic or strikethrough: takes the marker off where it is already,
/// wraps the selection otherwise. With nothing selected inside a span, the end
/// of its text steps past the closing marker and back.
pub fn toggle_wrap(buffer: &mut Buffer, marker: &str) {
    let selection = buffer.selection();
    if selection.is_empty()
        && let Some(span) = emphasis_at(buffer, selection.start, marker)
    {
        let at = selection.start;
        if at == span.whole.end {
            buffer.move_to(span.text_end, false);
        } else if at >= span.text_end {
            buffer.move_to(span.whole.end, false);
        } else {
            let content = buffer.slice(span.content.clone());
            let caret = span.whole.start + at.saturating_sub(span.content.start);
            buffer.replace(Some(span.whole), &content);
            buffer.move_to(caret, false);
        }
        return;
    }

    // Markers never cross lines, so the selected lines are enough to look at.
    let base = buffer.line_start(selection.start);
    let region = buffer.slice(base..buffer.line_end(selection.end));
    let text = region.as_bytes();
    let (start, end) = (selection.start - base, selection.end - base);
    let size = marker.len();
    let mark = marker.as_bytes()[0];
    // A marker only counts as a whole run, so the "*" of "**" is not italic;
    // "***" holds both.
    let holds = |run: usize| run == size || (mark == b'*' && run == 3);
    let back = |to: usize, from: usize| {
        text[from..to]
            .iter()
            .rev()
            .take_while(|&&b| b == mark)
            .count()
    };
    let ahead = |from: usize, to: usize| text[from..to].iter().take_while(|&&b| b == mark).count();
    let has_marker = |part: &[u8]| part.split(|&b| b != mark).any(|run| holds(run.len()));
    let selected = &region[start..end];
    let len = text.len();

    if holds(back(start, 0)) && holds(ahead(end, len)) && !has_marker(selected.as_bytes()) {
        // The markers sit just outside the selection.
        let from = selection.start - size;
        buffer.replace(Some(from..selection.end + size), selected);
        buffer.select(from, from + selected.len());
    } else if selected.len() >= 2 * size
        && holds(ahead(start, end))
        && holds(back(end, start))
        && !has_marker(&selected.as_bytes()[size..selected.len() - size])
        && (start == 0 || text[start - 1] != mark)
        && text.get(end) != Some(&mark)
    {
        // The markers are selected along with the text.
        let inner = &selected[size..selected.len() - size];
        buffer.replace(Some(selection.clone()), inner);
        buffer.select(selection.start, selection.start + inner.len());
    } else {
        let wrapped = format!("{marker}{selected}{marker}");
        buffer.replace(Some(selection.clone()), &wrapped);
        let from = selection.start + size;
        buffer.select(from, from + selected.len());
    }
}

/// The clipboard's first line, if it is a link worth making.
pub fn link_url(clipboard: &str) -> Option<String> {
    let line = clipboard.trim().lines().next()?.trim();
    let url = if line
        .get(..4)
        .is_some_and(|p| p.eq_ignore_ascii_case("www."))
    {
        format!("https://{line}")
    } else {
        line.to_owned()
    };
    let (scheme, rest) = url.split_once(':')?;
    let usable = match scheme.to_ascii_lowercase().as_str() {
        "mailto" => !rest.is_empty(),
        "http" | "https" | "ftp" => rest.strip_prefix("//").is_some_and(|rest| {
            let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
            !authority.is_empty() && !authority.contains(char::is_whitespace)
        }),
        _ => false,
    };
    usable.then_some(url)
}

fn escape(text: &str, special: [char; 2]) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c == '\\' || special.contains(&c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn markdown_link(label: &str, url: &str) -> String {
    format!(
        "[{}]({})",
        escape(label, ['[', ']']),
        escape(url, ['(', ')'])
    )
}

/// Cmd+K: a link around the selection, using the clipboard's URL if it has
/// one, with whatever is still missing selected.
pub fn insert_link(buffer: &mut Buffer, clipboard: &str) {
    let selection = buffer.selection();
    let selected = buffer.slice(selection.clone());
    let url = link_url(clipboard);
    let label = if selected.is_empty() {
        "link text"
    } else {
        &selected
    };
    let link = markdown_link(label, url.as_deref().unwrap_or("https://"));
    let label_len = escape(label, ['[', ']']).len();
    buffer.replace(Some(selection.clone()), &link);
    let at = selection.start;
    if selected.is_empty() {
        buffer.select(at + 1, at + 1 + label_len);
    } else if url.is_none() {
        buffer.select(at + label_len + 3, at + link.len() - 1);
    }
}

/// Pastes, turning a URL pasted over a selection into a link.
pub fn paste(buffer: &mut Buffer, clipboard: &str) {
    let selection = buffer.selection();
    if !selection.is_empty()
        && let Some(url) = link_url(clipboard)
    {
        let selected = buffer.slice(selection.clone());
        let text = selected.trim();
        if !text.is_empty() {
            let leading = &selected[..selected.len() - selected.trim_start().len()];
            let trailing = &selected[selected.trim_end().len()..];
            let link = markdown_link(text, &url);
            buffer.replace(Some(selection), &format!("{leading}{link}{trailing}"));
            return;
        }
    }
    // Never joined to typing, however short.
    buffer.replace(Some(selection), clipboard);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(text: &str, caret: usize) -> Buffer {
        let mut buffer = Buffer::new(text);
        buffer.move_to(caret, false);
        buffer
    }

    fn selected(text: &str, anchor: usize, head: usize) -> Buffer {
        let mut buffer = Buffer::new(text);
        buffer.select(anchor, head);
        buffer
    }

    fn returned(mut buffer: Buffer) -> String {
        smart_return(&mut buffer);
        buffer.text()
    }

    fn backspace(buffer: &mut Buffer) {
        if !delete_paragraph_break(buffer) {
            buffer.delete_backward();
        }
    }

    #[test]
    fn return_ends_a_paragraph_with_a_blank_line() {
        assert_eq!(returned(load("one\n\ntwo", 8)), "one\n\ntwo\n\n");
        assert_eq!(returned(load("one\n\ntwo", 4)), "one\n\n\ntwo");
        assert_eq!(returned(load("", 0)), "\n");
        assert_eq!(returned(load("one\n  \ntwo", 5)), "one\n \n \ntwo");
        assert_eq!(returned(selected("one\n\ntwo", 7, 4)), "one\n\n\no");
    }

    #[test]
    fn return_carries_a_list_down_and_ends_it_when_empty() {
        let mut buffer = load("- item", 6);
        smart_return(&mut buffer);
        assert_eq!(buffer.text(), "- item\n- ");
        smart_return(&mut buffer);
        assert_eq!(buffer.text(), "- item\n\n");
        assert_eq!(returned(selected("- item", 6, 2)), "\n");
        assert_eq!(returned(selected("- item\nsecond", 2, 13)), "\n");
        assert_eq!(returned(selected("- item\nsecond", 4, 13)), "- it\n- ");
        assert_eq!(returned(load("9) a", 4)), "9) a\n10) ");
        assert_eq!(returned(load("> a", 3)), "> a\n> ");
        assert_eq!(returned(load("\u{a0}- a", 5)), "\u{a0}- a\n\u{a0}- ");
    }

    #[test]
    fn return_in_a_fence_is_one_line() {
        let mut buffer = load("```\ncode\n```", 8);
        smart_return(&mut buffer);
        assert_eq!(buffer.text(), "```\ncode\n\n```");
        smart_return(&mut buffer);
        assert_eq!(buffer.text(), "```\ncode\n\n\n```");
        let fenced = Buffer::new("````md\ncode\n````");
        assert!(!inside_fence(&fenced, 3));
        assert!(inside_fence(&fenced, 4));
    }

    #[test]
    fn backspace_closes_a_paragraph_break_in_one_press() {
        let mut buffer = load("one\n\ntwo", 5);
        backspace(&mut buffer);
        assert_eq!((buffer.text().as_str(), buffer.head()), ("onetwo", 3));

        for (text, caret, after) in [
            ("one\n\ntwo", 3, "one\n\ntwo"),
            ("one\n\ntwo", 4, "one\n\ntwo"),
            ("one\n  \ntwo", 4, "one\n  \ntwo"),
            ("two", 0, "two"),
        ] {
            let mut buffer = load(text, caret);
            smart_return(&mut buffer);
            backspace(&mut buffer);
            assert_eq!(buffer.text(), after, "{text:?} at {caret}");
        }
    }

    #[test]
    fn each_return_on_a_blank_line_is_worth_one_backspace() {
        for (text, caret) in [("one\n\ntwo", 4), ("", 0), ("   ", 3)] {
            let mut buffer = load(text, caret);
            smart_return(&mut buffer);
            smart_return(&mut buffer);
            backspace(&mut buffer);
            backspace(&mut buffer);
            assert_eq!(buffer.text(), text);
        }
        let mut buffer = load("one\n", 4);
        smart_return(&mut buffer);
        backspace(&mut buffer);
        assert_eq!(buffer.text(), "one\n");
        let mut buffer = load("one\n  \n\ntwo", 8);
        backspace(&mut buffer);
        assert_eq!((buffer.text().as_str(), buffer.head()), ("one\n  two", 6));
    }

    fn tabbed(mut buffer: Buffer, outdent: bool) -> String {
        indent_list_items(&mut buffer, outdent);
        buffer.text()
    }

    #[test]
    fn tab_nests_an_item_and_shift_tab_lifts_it() {
        let mut buffer = load("- one\n- two", 11);
        assert!(indent_list_items(&mut buffer, false));
        assert_eq!(
            (buffer.text().as_str(), buffer.head()),
            ("- one\n    - two", 15)
        );
        indent_list_items(&mut buffer, true);
        assert_eq!(
            (buffer.text().as_str(), buffer.head()),
            ("- one\n- two", 11)
        );
        indent_list_items(&mut buffer, false);
        buffer.undo();
        assert_eq!(buffer.text(), "- one\n- two");

        assert_eq!(tabbed(load("10. a\n- b", 9), false), "10. a\n    - b");
        assert_eq!(
            tabbed(load("1. a\n    - b\n        - c", 24), true),
            "1. a\n    - b\n    - c"
        );
        assert_eq!(tabbed(load("- a", 3), false), "    - a");
        assert_eq!(tabbed(load("- a", 3), true), "- a");
        assert_eq!(tabbed(load("- a\n\t- b", 8), true), "- a\n- b");
    }

    #[test]
    fn tab_moves_a_selection_of_items_together() {
        let mut buffer = selected("- a\n- b\n    - c\n- d", 16, 4);
        indent_list_items(&mut buffer, false);
        assert_eq!(buffer.text(), "- a\n    - b\n        - c\n- d");
        assert_eq!((buffer.selection(), buffer.head()), (8..24, 8));

        assert_eq!(
            tabbed(selected("- a\n  - b\n    - c", 6, 17), true),
            "- a\n- b\n  - c"
        );
        assert_eq!(
            tabbed(selected("- a\n    - b\n  - c", 6, 17), true),
            "- a\n  - b\n- c"
        );
        let mut buffer = selected("    - a\n    - b", 0, 10);
        indent_list_items(&mut buffer, true);
        assert_eq!(buffer.text(), "- a\n- b");
        assert_eq!((buffer.selection(), buffer.head()), (0..4, 4));
        assert_eq!(
            tabbed(selected("- a\n \t- b\n    - c", 4, 15), true),
            "- a\n- b\n- c"
        );
        assert_eq!(
            tabbed(selected("- a\n- b\n  more", 4, 14), false),
            "- a\n    - b\n      more"
        );
        assert_eq!(
            tabbed(selected("- a\n- b\n  ```\n  code\n  ```", 4, 26), false),
            "- a\n    - b\n      ```\n      code\n      ```"
        );
    }

    #[test]
    fn tab_leaves_everything_else_alone() {
        for (text, anchor, head) in [
            ("plain", 5, 5),
            ("\n- a", 0, 0),
            ("- a\n* * *", 9, 9),
            ("```\n- a\n```", 7, 7),
            ("- a\n- b\n\nParagraph", 4, 18),
            ("  ```\n  - x\n  ```", 0, 17),
            ("- a\n  ```\n  - x\n  ```", 0, 14),
        ] {
            let mut buffer = selected(text, anchor, head);
            assert!(!indent_list_items(&mut buffer, false), "{text:?}");
            assert_eq!(buffer.text(), text);
        }
    }

    fn type_str(buffer: &mut Buffer, text: &str) {
        for c in text.chars() {
            buffer.replace(None, &c.to_string());
        }
    }

    #[test]
    fn toggle_at_the_caret_opens_and_closes_emphasis() {
        for marker in ["**", "*"] {
            let mut buffer = load("a ", 2);
            toggle_wrap(&mut buffer, marker);
            type_str(&mut buffer, "hi");
            toggle_wrap(&mut buffer, marker);
            type_str(&mut buffer, " more");
            assert_eq!(buffer.text(), format!("a {marker}hi{marker} more"));
        }
        let mut buffer = load("a **hi**", 8);
        toggle_wrap(&mut buffer, "**");
        type_str(&mut buffer, "!");
        assert_eq!(buffer.text(), "a **hi!**");

        let mut buffer = load("a **hello** b", 6);
        toggle_wrap(&mut buffer, "**");
        assert_eq!((buffer.text().as_str(), buffer.head()), ("a hello b", 4));

        // At the end of nested emphasis it steps out rather than unwrapping.
        for (text, caret, out) in [("***hello***", 8, 11), ("**~~*hello*~~**", 10, 15)] {
            let mut buffer = load(text, caret);
            toggle_wrap(&mut buffer, "**");
            assert_eq!((buffer.text().as_str(), buffer.head()), (text, out));
        }
        let mut buffer = load("**value_**", 7);
        toggle_wrap(&mut buffer, "**");
        assert_eq!(buffer.text(), "value_");
    }

    #[test]
    fn toggle_around_a_selection() {
        for (text, from, to, marker, after) in [
            ("a word b", 2, 6, "**", "a **word** b"),
            ("a **word** b", 4, 8, "**", "a word b"),
            ("a **word** b", 2, 10, "**", "a word b"),
            ("a ~~word~~ b", 4, 8, "~~", "a word b"),
            ("Hello****.", 7, 7, "**", "Hello."),
            ("**word**", 2, 6, "*", "***word***"),
            ("***word***", 3, 7, "*", "**word**"),
            ("***word***", 3, 7, "**", "*word*"),
            ("**word**", 1, 7, "*", "***word***"),
            ("**a** and **b**", 0, 15, "**", "****a** and **b****"),
            ("*a **b** c*", 1, 10, "*", "a **b** c"),
        ] {
            let mut buffer = selected(text, from, to);
            toggle_wrap(&mut buffer, marker);
            assert_eq!(buffer.text(), after, "{text:?} {from}..{to} {marker}");
        }
    }

    #[test]
    fn links_are_web_or_mail_addresses() {
        assert_eq!(
            link_url("www.example.com/path").as_deref(),
            Some("https://www.example.com/path")
        );
        assert_eq!(
            link_url(" mailto:writer@example.com\nmore").as_deref(),
            Some("mailto:writer@example.com")
        );
        for other in ["example.com", "file:///tmp/private", "https://", "", "ü:x"] {
            assert_eq!(link_url(other), None, "{other:?}");
        }
    }

    #[test]
    fn a_url_pasted_over_a_selection_makes_a_link() {
        let mut buffer = selected("see the [docs] now", 4, 15);
        paste(&mut buffer, "https://e.com/a(b)");
        assert_eq!(
            buffer.text(),
            r"see [the \[docs\]](https://e.com/a\(b\)) now"
        );
        let mut buffer = selected("abc", 0, 3);
        paste(&mut buffer, "plain");
        assert_eq!(buffer.text(), "plain");
        let mut buffer = load("", 0);
        paste(&mut buffer, "https://e.com");
        assert_eq!(buffer.text(), "https://e.com");
    }

    #[test]
    fn insert_link_selects_what_is_still_missing() {
        let pick = |b: &Buffer| b.slice(b.selection());
        let mut buffer = load("", 0);
        insert_link(&mut buffer, "");
        assert_eq!(buffer.text(), "[link text](https://)");
        assert_eq!(pick(&buffer), "link text");
        let mut buffer = selected("docs", 0, 4);
        insert_link(&mut buffer, "");
        assert_eq!(pick(&buffer), "https://");
        let mut buffer = selected("docs", 0, 4);
        insert_link(&mut buffer, "https://e.com");
        assert_eq!(buffer.text(), "[docs](https://e.com)");
        assert!(buffer.selection().is_empty());
    }
}

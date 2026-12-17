//! Markdown styling one line at a time, ported from omawrite's
//! `markdownhighlighter.cpp` (MIT, © David Heinemeier Hansson).
//!
//! All ranges are byte ranges within the line.

use std::ops::Range;
use std::sync::LazyLock;

use fancy_regex::{Captures, Regex};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Bold,
    Italic,
    Strikethrough,
    Link,
}

/// Emphasis or a link: what it styles and the two markers around that.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Inline {
    pub kind: Kind,
    pub content: Range<usize>,
    pub markers: [Range<usize>; 2],
    /// Where a link points.
    pub destination: Option<Range<usize>>,
}

/// An open code fence.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Fence {
    length: usize,
    marker: char,
}

impl Fence {
    /// Where on the line that opened it the code may begin.
    pub fn opened_at(self, line: &str) -> usize {
        line.len() - line.trim_start_matches(' ').len() + self.length
    }
}

macro_rules! regex {
    ($pattern:literal) => {{
        static REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).unwrap());
        &*REGEX
    }};
}

fn matches<'t>(regex: &Regex, text: &'t str) -> impl Iterator<Item = Captures<'t, str>> {
    // An error here means a pathological line hit the backtracking limit;
    // the line is then left unstyled from that point.
    regex.captures_iter(text).map_while(Result::ok)
}

fn group(captures: &Captures<str>, index: usize) -> Range<usize> {
    captures.get(index).map_or(0..0, |m| m.range())
}

/// Three or more backticks or tildes, indented at most three spaces. A
/// backtick fence's info string may not hold a backtick.
pub fn opening_fence(line: &str) -> Option<Fence> {
    let rest = line.trim_start_matches(' ');
    if line.len() - rest.len() > 3 {
        return None;
    }
    let marker = rest.chars().next().filter(|&c| c == '`' || c == '~')?;
    let length = rest.len() - rest.trim_start_matches(marker).len();
    if length < 3 || (marker == '`' && rest[length..].contains('`')) {
        return None;
    }
    Some(Fence { length, marker })
}

/// At least as many of the same character as opened it, and nothing after.
pub fn closes_fence(line: &str, fence: Fence) -> bool {
    let rest = line.trim_start_matches(' ');
    let after = rest.trim_start_matches(fence.marker);
    line.len() - rest.len() <= 3
        && rest.len() - after.len() >= fence.length
        && after.trim().is_empty()
}

/// The fence open after `line`, given the one open before it.
pub fn fence_after(line: &str, before: Option<Fence>) -> Option<Fence> {
    match before {
        Some(fence) => (!closes_fence(line, fence)).then_some(fence),
        None => opening_fence(line),
    }
}

/// A line of three or more `-`, `*` or `_` is a rule, not emphasis.
fn is_thematic_break(text: &str) -> bool {
    let rule = regex!(r"^\s{0,3}([-*_])(?:\s*\1){2,}\s*$");
    rule.is_match(text).unwrap_or(false)
}

fn escaped(text: &str, position: usize) -> bool {
    let backslashes = text[..position]
        .bytes()
        .rev()
        .take_while(|&b| b == b'\\')
        .count();
    backslashes % 2 != 0
}

pub fn code_spans(text: &str) -> Vec<Range<usize>> {
    let find = |from: usize| text[from..].find('`').map(|i| from + i);
    let mut spans = Vec::new();
    let mut from = find(0);
    while let Some(open) = from {
        if escaped(text, open) {
            from = find(open + 1);
            continue;
        }
        // Backslashes are literal inside code, so any backtick closes it.
        let Some(close) = find(open + 1) else { break };
        if close == open + 1 {
            from = Some(close);
            continue;
        }
        spans.push(open..close + 1);
        from = find(close + 1);
    }
    spans
}

pub fn inline_markup(text: &str) -> Vec<Inline> {
    let mut markup = Vec::new();
    if !text.contains(['*', '_', '[', '~']) || is_thematic_break(text) {
        return markup;
    }
    let code = code_spans(text);
    // Markup whose markers are escaped or land in code is dropped; markup
    // that merely wraps a code span still applies.
    let append = |markup: &mut Vec<Inline>, item: Inline| {
        let literal = item.markers.iter().any(|marker| {
            escaped(text, marker.start)
                || code
                    .iter()
                    .any(|span| marker.start < span.end && span.start < marker.end)
        });
        if !literal {
            markup.push(item);
        }
        !literal
    };

    // "***word***" is bold and italic at once. Its runs are then masked so
    // the patterns below do not split them again.
    let mut remaining = text.to_owned();
    if text.contains("***") {
        let both = regex!(r"(?<!\*)\*\*\*(?![\s*])(.*?[^\s*])\*\*\*(?!\*)");
        for found in matches(both, text) {
            let Range { start, end } = group(&found, 0);
            let bold = Inline {
                kind: Kind::Bold,
                content: start + 2..end - 2,
                markers: [start..start + 2, end - 2..end],
                destination: None,
            };
            if !append(&mut markup, bold) {
                continue;
            }
            markup.push(Inline {
                kind: Kind::Italic,
                content: group(&found, 1),
                markers: [start + 2..start + 3, end - 3..end - 2],
                destination: None,
            });
            for run in [start..start + 3, end - 3..end] {
                remaining.replace_range(run, "\u{1}\u{1}\u{1}");
            }
        }
    }

    let emphasis = |markup: &mut Vec<Inline>, regex: &Regex, kind, size: usize| {
        for found in matches(regex, &remaining) {
            let Range { start, end } = group(&found, 0);
            let content = if found.get(1).is_some() { 1 } else { 2 };
            append(
                markup,
                Inline {
                    kind,
                    content: group(&found, content),
                    markers: [start..start + size, end - size..end],
                    destination: None,
                },
            );
        }
    };
    // Underscores only delimit at a word boundary; asterisks anywhere, though
    // not next to whitespace.
    emphasis(
        &mut markup,
        regex!(r"\*\*(.+?)\*\*|(?<!\w)__(.+?)__(?!\w)"),
        Kind::Bold,
        2,
    );
    emphasis(
        &mut markup,
        regex!(r"(?<!\*)\*(?![\s*])([^*\n]*[^\s*])\*(?!\*)|(?<!\w)_([^_\n]+)_(?!\w)"),
        Kind::Italic,
        1,
    );
    emphasis(
        &mut markup,
        regex!(r"(?<!~)~~(?![\s~])(.*?[^\s~])~~(?!~)"),
        Kind::Strikethrough,
        2,
    );

    if remaining.contains("](") {
        let link = regex!(r"\[([^\]]+)\]\(((?:\\.|\([^()]*\)|[^()])+)\)");
        for found in matches(link, &remaining) {
            let whole = group(&found, 0);
            let content = group(&found, 1);
            append(
                &mut markup,
                Inline {
                    kind: Kind::Link,
                    markers: [whole.start..whole.start + 1, content.end..whole.end],
                    content,
                    destination: Some(group(&found, 2)),
                },
            );
        }
    }
    markup
}

/// The destination of the link whose text holds `position`.
pub fn link_url_at(text: &str, position: usize) -> Option<String> {
    let item = inline_markup(text)
        .into_iter()
        .find(|item| item.kind == Kind::Link && item.content.contains(&position))?;
    let punctuation = regex!(r"\\([!-/:-@\[-`{-~])");
    Some(
        punctuation
            .replace_all(&text[item.destination?], "$1")
            .into_owned(),
    )
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Ink {
    #[default]
    Text,
    /// Markup that recedes: `#`, `>`, list markers, revealed delimiters.
    Marker,
    Link,
    Quote,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Style {
    pub ink: Ink,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// Sits on the code panel.
    pub code: bool,
}

/// Which way a hidden marker faces, which decides where a click beside it
/// puts the caret.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Opening,
    Closing,
}

pub struct Styled {
    /// One style per byte of the line.
    pub styles: Vec<Style>,
    /// Markers not to draw, in order and not overlapping.
    pub hidden: Vec<(Range<usize>, Side)>,
}

/// Styles a line. `caret` is its position if it is on this line; the markers
/// of any span it touches stay visible.
pub fn style_line(text: &str, fence: Option<Fence>, caret: Option<usize>) -> Styled {
    let mut styles = vec![Style::default(); text.len()];
    let paint = |styles: &mut [Style], range: Range<usize>, change: fn(&mut Style)| {
        styles[range].iter_mut().for_each(change);
    };
    let marker: fn(&mut Style) = |s| s.ink = Ink::Marker;
    let mut hidden = Vec::new();

    // A fenced run is literal from its opening line through its closing one.
    let delimiter = match fence {
        Some(open) => closes_fence(text, open),
        None => opening_fence(text).is_some(),
    };
    if fence.is_some() || delimiter {
        paint(&mut styles, 0..text.len(), |s| s.code = true);
        if delimiter {
            paint(&mut styles, 0..text.len(), marker);
        }
        return Styled { styles, hidden };
    }

    let first = text.trim_start().chars().next();
    if text.starts_with('#')
        && let Ok(Some(found)) = regex!(r"^(#{1,6})(\s+)(.*)$").captures(text)
    {
        paint(&mut styles, 0..group(&found, 2).end, marker);
        paint(&mut styles, group(&found, 3), |s| s.bold = true);
    } else {
        if first == Some('>')
            && let Ok(Some(found)) = regex!(r"^(\s*>+\s?)(.*)$").captures(text)
        {
            paint(&mut styles, group(&found, 1), marker);
            paint(&mut styles, group(&found, 2), |s| {
                s.ink = Ink::Quote;
                s.italic = true;
            });
        }
        if first.is_some_and(|c| "-+*".contains(c) || c.is_numeric())
            && let Ok(Some(found)) = regex!(r"^(\s*(?:[-+*]|\d+[.)])\s+)(.*)$").captures(text)
        {
            paint(&mut styles, group(&found, 1), marker);
        }
        if is_thematic_break(text) {
            paint(&mut styles, 0..text.len(), marker);
        }
    }

    let code = code_spans(text);
    for span in &code {
        paint(&mut styles, span.clone(), |s| {
            s.code = true;
            s.ink = Ink::Text;
        });
    }

    // Outer markup first, so what it encloses has the last word.
    let mut markup = inline_markup(text);
    markup.sort_by_key(|item| std::cmp::Reverse(item.content.len()));
    for item in &markup {
        for i in item.content.clone() {
            let inside_code = code.iter().any(|span| span.contains(&i));
            let style = &mut styles[i];
            match item.kind {
                Kind::Strikethrough => style.strike = true,
                _ if inside_code => {}
                Kind::Bold => style.bold = true,
                Kind::Italic => style.italic = true,
                Kind::Link => {
                    style.ink = Ink::Link;
                    style.underline = true;
                }
            }
        }
    }

    // Last, so no enclosing style shows a marker that should be hidden.
    for item in &markup {
        let [open, close] = &item.markers;
        if caret.is_some_and(|c| c >= open.start && c <= close.end) {
            paint(&mut styles, open.clone(), marker);
            paint(&mut styles, close.clone(), marker);
        } else {
            hidden.push((open.clone(), Side::Opening));
            hidden.push((close.clone(), Side::Closing));
        }
    }
    hidden.sort_by_key(|(range, _)| range.start);
    hidden.dedup_by(|next, kept| {
        let joins = next.1 == kept.1 && next.0.start <= kept.0.end;
        if joins {
            kept.0.end = kept.0.end.max(next.0.end);
        }
        joins
    });

    Styled { styles, hidden }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str) -> Vec<(Kind, Range<usize>)> {
        inline_markup(text)
            .into_iter()
            .map(|i| (i.kind, i.content))
            .collect()
    }

    fn styled(text: &str) -> Styled {
        style_line(text, None, None)
    }

    fn hidden_bytes(text: &str) -> Vec<usize> {
        styled(text).hidden.into_iter().flat_map(|h| h.0).collect()
    }

    use Kind::{Bold, Italic, Link, Strikethrough};

    #[test]
    fn finds_inline_ranges() {
        let markup = inline_markup("**bold** and *italic* and [site](https://example.com)");
        assert_eq!(markup.len(), 3);
        assert_eq!(markup[0].content, 2..6);
        assert_eq!(markup[2].content.len(), 4);
        assert_eq!(markup[2].markers[0].len(), 1);
    }

    #[test]
    fn strikethrough_needs_exactly_two_tildes_outside_code() {
        assert_eq!(kinds("a ~~gone~~ b"), [(Strikethrough, 4..8)]);
        for literal in ["`~~x~~`", "a ~~ b ~~ c", "~~~x~~~"] {
            assert!(inline_markup(literal).is_empty(), "{literal}");
        }
    }

    #[test]
    fn link_url_only_over_the_link_text() {
        let text = "Read [site](https://example.com/docs) now";
        let start = text.find("site").unwrap();
        for at in [start, start + 3] {
            assert_eq!(
                link_url_at(text, at).as_deref(),
                Some("https://example.com/docs")
            );
        }
        assert_eq!(link_url_at(text, start - 1), None);
        assert_eq!(link_url_at(text, text.find("https").unwrap()), None);
        assert_eq!(
            link_url_at(r"[wiki](https://example.com/a\(b\))", 1).as_deref(),
            Some("https://example.com/a(b)")
        );
        assert_eq!(link_url_at("[a](b(c))", 1).as_deref(), Some("b(c)"));
        assert_eq!(link_url_at("[a](b) and (c)", 1).as_deref(), Some("b"));
    }

    #[test]
    fn code_is_literal_but_may_be_wrapped() {
        for literal in [
            "see `default_line_height` and `file_name`",
            "a_b `c_d`",
            "`_private_`",
            "`a * b * c`",
            "`[not](a link)`",
            "`a **b** [c](d)` and `e`",
            "_a `b_ c` d_",
        ] {
            assert!(inline_markup(literal).is_empty(), "{literal}");
        }
        let bold = inline_markup("**`file_name` only**");
        assert_eq!((bold[0].kind, bold[0].content.clone()), (Bold, 2..18));
        assert_eq!(bold[0].markers[1].start, 18);
        assert_eq!(kinds("_a `b` c_"), [(Italic, 1..8)]);
        assert_eq!(kinds("[see `code`](url)"), [(Link, 1..11)]);
        assert_eq!(kinds("*`code`*"), [(Italic, 1..7)]);
        assert_eq!(
            kinds("`code_span` then *real* emphasis"),
            [(Italic, 18..22)]
        );
    }

    #[test]
    fn underscores_inside_words_are_literal() {
        assert!(inline_markup("snake_case_name and default_line_height").is_empty());
        assert!(inline_markup("a__b__c").is_empty());
        assert_eq!(kinds("say __bold__ here"), [(Bold, 6..10)]);
        let found = kinds("_italic_, **bold** and mid*word*");
        assert_eq!(found[0].0, Bold);
        assert_eq!(found[1], (Italic, 1..7));
        assert_eq!(found[2].1.len(), 4);
    }

    #[test]
    fn asterisks_beside_space_are_literal() {
        let bullet = inline_markup("* first *important* point");
        assert_eq!(bullet.len(), 1);
        assert_eq!(bullet[0].content, 9..18);
        assert_eq!(bullet[0].markers, [8..9, 18..19]);
        assert!(inline_markup("2 * 3 * 4").is_empty());
        assert_eq!(kinds("*a*"), [(Italic, 1..2)]);
        assert_eq!(kinds("*longer text*"), [(Italic, 1..12)]);
    }

    #[test]
    fn escapes() {
        for literal in ["\\*not\\* here", "\\[x](y)", "\\~~not~~"] {
            assert!(inline_markup(literal).is_empty(), "{literal}");
        }
        assert_eq!(inline_markup("\\\\*yes*").len(), 1);
        assert_eq!(kinds(r"\` *italic* \`").len(), 1);
        assert!(code_spans(r"\` *italic* \`").is_empty());
        let mixed = r"\` *italic* `*literal*`";
        assert_eq!(inline_markup(mixed).len(), 1);
        assert_eq!(&mixed[code_spans(mixed)[0].clone()], "`*literal*`");
        assert!(inline_markup(r"\\`*literal*`").is_empty());
        assert_eq!(code_spans(r"\\`*literal*`").len(), 1);
        assert_eq!(kinds(r"`code\` *italic*")[0].0, Italic);
    }

    #[test]
    fn bold_italic_runs() {
        assert_eq!(kinds("a ***word*** b"), [(Bold, 4..10), (Italic, 5..9)]);
        let s = styled("a ***word*** b");
        assert!(s.styles[5].italic && s.styles[5].bold);
        assert_eq!(hidden_bytes("a ***word*** b"), [2, 3, 4, 9, 10, 11]);
    }

    #[test]
    fn markers_nested_in_markup_stay_hidden() {
        assert_eq!(hidden_bytes("[**a**](u)"), [0, 1, 2, 4, 5, 6, 7, 8, 9]);
        let link = styled("[**a**](u)").styles[3];
        assert!(link.bold && link.underline);
        assert_eq!(hidden_bytes("*a __b__ c*"), [0, 3, 4, 6, 7, 10]);
        let both = styled("*a __b__ c*").styles[5];
        assert!(both.bold && both.italic);
    }

    #[test]
    fn enclosed_code_keeps_its_own_styling() {
        for text in ["*a `code` b*", "**a `code` b**", "[a `code` b](u)"] {
            let s = styled(text);
            let start = text.find('`').unwrap();
            for style in &s.styles[start..start + 6] {
                assert!(style.code && !style.italic && !style.bold && !style.underline);
            }
            assert!(!s.styles[text.find('a').unwrap()].code);
        }
    }

    #[test]
    fn inline_styles_merge_with_the_block() {
        let heading = styled("# head *it* [l](u) `c`");
        assert!(heading.styles[8].italic && heading.styles[8].bold);
        assert!(heading.styles[13].bold && heading.styles[20].bold);
        let quote = styled("> quote **b**");
        assert!(quote.styles[10].bold);
        assert_eq!(quote.styles[10].ink, Ink::Quote);
        assert_eq!(quote.styles[3].ink, Ink::Quote);
        assert_eq!(quote.styles[0].ink, Ink::Marker);
    }

    #[test]
    fn rules_are_not_emphasis() {
        for rule in ["*****", "___", "* * *"] {
            let s = styled(rule);
            assert!(s.hidden.is_empty(), "{rule}");
            assert!(s.styles.iter().all(|s| !s.bold && s.ink == Ink::Marker));
        }
    }

    #[test]
    fn markers_show_while_the_caret_touches_the_span() {
        let text = "a **b** c";
        for caret in 0..=text.len() {
            let hidden = !style_line(text, None, Some(caret)).hidden.is_empty();
            assert_eq!(hidden, !(2..=7).contains(&caret), "caret {caret}");
        }
    }

    fn fences(lines: &[&str]) -> Vec<bool> {
        let mut fence = None;
        lines
            .iter()
            .map(|line| {
                fence = fence_after(line, fence);
                fence.is_some()
            })
            .collect()
    }

    #[test]
    fn fences_open_and_close_as_in_markdown() {
        assert_eq!(
            fences(&[
                "```inline``` and _it_",
                "````md",
                "```",
                "code",
                "````",
                "x"
            ]),
            [false, true, true, true, false, false]
        );
        // Backticks do not close a tilde fence.
        assert_eq!(
            fences(&["~~~js", "*code*", "```", "~~~", "after"]),
            [true, true, true, false, false]
        );
        assert!(opening_fence("```ruby").is_some());
        assert!(opening_fence("    ```").is_none());
        assert!(!closes_fence("``` text", opening_fence("```").unwrap()));
    }

    #[test]
    fn fenced_lines_are_literal() {
        let fence = opening_fence("```");
        let s = style_line("snake_case = *value*", fence, None);
        assert!(s.hidden.is_empty());
        assert!(
            s.styles
                .iter()
                .all(|s| s.code && !s.italic && s.ink == Ink::Text)
        );
    }
}

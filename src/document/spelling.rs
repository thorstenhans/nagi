//! Which parts of a line are prose, and so worth spell checking.

use std::sync::LazyLock;

use fancy_regex::Regex;

use super::markdown::{Kind, code_spans, inline_markup};

/// Bare web addresses and mail addresses.
static ADDRESS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:\b[a-z][a-z0-9+.-]*://|\bwww\.|\bmailto:)\S+|\S+@\S+\.\w+").unwrap()
});

/// The line with code, addresses and markup blanked out. Every other byte
/// stays where it was, so offsets carry over.
pub fn prose(line: &str) -> String {
    let mut blanked = code_spans(line);
    for item in inline_markup(line) {
        if item.kind == Kind::Link {
            blanked.extend(item.destination.clone());
        }
        blanked.extend(item.markers.iter().cloned());
    }
    blanked.extend(
        ADDRESS
            .find_iter(line)
            .map_while(Result::ok)
            .map(|m| m.range()),
    );
    line.char_indices()
        .flat_map(|(i, c)| {
            let hide = blanked.iter().any(|r| r.contains(&i));
            // One space per byte.
            let (c, times) = if hide { (' ', c.len_utf8()) } else { (c, 1) };
            std::iter::repeat_n(c, times)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_only_prose_in_place() {
        for (line, words) in [
            ("a `codez` b", vec!["a", "b"]),
            (
                "see [the docz](http://x.yz/qq) now",
                vec!["see", "the", "docz", "now"],
            ),
            ("**bold** _it_", vec!["bold", "it"]),
            (
                "go to https://exmpl.com/pth or www.qq.de",
                vec!["go", "to", "or"],
            ),
            ("mail me@exmpl.org today", vec!["mail", "today"]),
            ("Grüße `ü` ok", vec!["Grüße", "ok"]),
        ] {
            let shown = prose(line);
            assert_eq!(shown.len(), line.len(), "{line}");
            assert_eq!(
                shown.split_whitespace().collect::<Vec<_>>(),
                words,
                "{line}"
            );
        }
    }
}

//! Offsets in a source line against offsets in the line as drawn, which lacks
//! the hidden markers.

use std::ops::Range;

use crate::document::markdown::Side;

#[derive(Default)]
pub struct DisplayMap {
    /// In order and not overlapping.
    hidden: Vec<(Range<usize>, Side)>,
    source_len: usize,
    display_len: usize,
}

impl DisplayMap {
    pub fn new(source_len: usize, hidden: Vec<(Range<usize>, Side)>) -> Self {
        let cut: usize = hidden.iter().map(|(range, _)| range.len()).sum();
        Self {
            hidden,
            source_len,
            display_len: source_len - cut,
        }
    }

    pub fn source_len(&self) -> usize {
        self.source_len
    }

    pub fn visible(&self, source: &str) -> String {
        let mut out = String::with_capacity(self.display_len);
        let mut from = 0;
        for (range, _) in &self.hidden {
            out.push_str(&source[from..range.start]);
            from = range.end;
        }
        out.push_str(&source[from..]);
        out
    }

    /// The source byte drawn at byte `display`.
    pub fn to_source_byte(&self, display: usize) -> usize {
        let mut source = display;
        for (range, _) in &self.hidden {
            if source < range.start {
                break;
            }
            source += range.len();
        }
        source
    }

    /// Offsets inside a hidden marker collapse to where it was.
    pub fn to_display(&self, source: usize) -> usize {
        let cut: usize = self
            .hidden
            .iter()
            .map(|(range, _)| source.min(range.end).saturating_sub(range.start))
            .sum();
        source - cut
    }

    /// Where a marker is hidden, one place on screen is two in the source;
    /// this picks the one inside the marked text. The ends of the line stay
    /// the ends.
    pub fn to_source(&self, display: usize) -> usize {
        if display == 0 {
            return 0;
        }
        if display >= self.display_len {
            return self.source_len;
        }
        let mut cut = 0;
        for (range, side) in &self.hidden {
            let at = range.start - cut;
            if display < at || (display == at && *side == Side::Closing) {
                break;
            }
            cut += range.len();
        }
        display + cut
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::markdown::style_line;

    fn map(text: &str) -> DisplayMap {
        DisplayMap::new(text.len(), style_line(text, None, None).hidden)
    }

    #[test]
    fn drops_markers() {
        let text = "a **bold** [x](url) b";
        assert_eq!(map(text).visible(text), "a bold x b");
    }

    #[test]
    fn a_click_beside_a_hidden_marker_lands_inside_the_text() {
        let m = map("a **bold** b");
        assert_eq!(m.to_source(2), 4, "before the b");
        assert_eq!(m.to_source(6), 8, "after the d");
        assert_eq!(m.to_source(7), 11);
    }

    #[test]
    fn every_offset_round_trips() {
        for text in [
            "",
            "plain",
            "**b**",
            "*a __b__ c*",
            "[**a**](u)",
            "***x*** and ~~y~~",
            "ü **漢字** 👩‍👩‍👧 *é*",
            "a **b** **c**",
        ] {
            let m = map(text);
            let shown = m.visible(text);
            let mut last = 0;
            for d in (0..=shown.len()).filter(|&d| shown.is_char_boundary(d)) {
                let source = m.to_source(d);
                assert!(text.is_char_boundary(source), "{text:?} {d}");
                assert_eq!(m.to_display(source), d, "{text:?} {d}");
                assert!(source >= last, "{text:?} {d}");
                last = source;
            }
            for s in 0..=text.len() {
                assert!(m.to_display(s) <= shown.len(), "{text:?} {s}");
            }
        }
    }
}

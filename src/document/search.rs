//! Find, ignoring case and any accents the query leaves out, ported from
//! omawrite (MIT).

use std::ops::Range;

use unicode_normalization::char::decompose_canonical;
use unicode_script::{Script, UnicodeScript};

pub struct Pattern {
    folded: Vec<char>,
    /// The query's accented letters, which the text must match as written.
    exact: Vec<(usize, char)>,
}

fn lower(c: char) -> char {
    // Keeps one character for one character.
    match c {
        'ς' => 'σ',
        _ => c.to_lowercase().next().unwrap_or(c),
    }
}

/// Lower case and, for Latin and Greek, without accents. Other scripts keep
/// their marks, which there tell letters apart.
fn fold(c: char) -> char {
    let c = lower(c);
    let mut base = None;
    decompose_canonical(c, |part| {
        base.get_or_insert(part);
    });
    let base = lower(base.unwrap_or(c));
    if !matches!(base.script(), Script::Latin | Script::Greek) {
        return c;
    }
    // A stroke or a missing dot is part of the letter, so does not decompose.
    match base {
        'ł' => 'l',
        'đ' => 'd',
        'ø' => 'o',
        'ħ' => 'h',
        'ı' => 'i',
        _ => base,
    }
}

/// Romanian is written with ș and ț, though much text has the older ş and ţ.
fn comma_below(c: char) -> char {
    match c {
        'ş' => 'ș',
        'ţ' => 'ț',
        _ => c,
    }
}

impl Pattern {
    /// `None` for an empty query.
    pub fn new(query: &str) -> Option<Self> {
        let folded: Vec<char> = query.chars().map(fold).collect();
        let exact = query
            .chars()
            .map(lower)
            .enumerate()
            .filter(|&(i, c)| folded[i] != c)
            .map(|(i, c)| (i, comma_below(c)))
            .collect();
        (!folded.is_empty()).then_some(Self { folded, exact })
    }

    /// Byte ranges of the matches, none overlapping.
    pub fn find(&self, text: &str) -> Vec<Range<usize>> {
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let folded: Vec<char> = chars.iter().map(|&(_, c)| fold(c)).collect();
        let size = self.folded.len();
        let mut matches = Vec::new();
        let mut from = 0;
        while from + size <= folded.len() {
            let hit = folded[from..from + size] == self.folded[..]
                && self
                    .exact
                    .iter()
                    .all(|&(i, c)| comma_below(lower(chars[from + i].1)) == c);
            if hit {
                let end = chars.get(from + size).map_or(text.len(), |c| c.0);
                matches.push(chars[from].0..end);
                from += size;
            } else {
                from += 1;
            }
        }
        matches
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Matches as UTF-16 offsets, as omawrite's tests give them.
    fn find(text: &str, query: &str) -> Vec<usize> {
        Pattern::new(query)
            .unwrap()
            .find(text)
            .into_iter()
            .map(|m| text[..m.start].encode_utf16().count())
            .collect()
    }

    #[test]
    fn plain_letters_find_accented_forms() {
        for (text, query, at) in [
            ("Țară și ŞTIRI", "tara", 0),
            ("Țară și ŞTIRI", "si", 5),
            ("Țară și ŞTIRI", "stiri", 8),
            ("în câmp", "in camp", 0),
            ("élève, Łódź, Straße", "eleve", 0),
            ("élève, Łódź, Straße", "lodz", 7),
        ] {
            assert_eq!(find(text, query), [at], "{query}");
        }
    }

    #[test]
    fn accents_in_the_query_must_match() {
        assert_eq!(find("tara țară", "țară"), [5]);
        assert_eq!(find("tara Ţară", "țară"), [5]);
        assert_eq!(find("mama mamă", "mamă"), [5]);
    }

    #[test]
    fn other_scripts_keep_their_marks() {
        assert_eq!(find("й и", "и"), [2]);
        assert_eq!(find("が か", "か"), [2]);
        assert_eq!(find("한 하", "하"), [2]);
        assert_eq!(find("x 𐐀𐐁", "𐐨𐐩"), [2]);
        assert_eq!(find("x 𐐨𐐩", "𐐀𐐁"), [2]);
    }

    #[test]
    fn matches_do_not_overlap() {
        assert_eq!(find("aaa", "aa"), [0]);
        assert_eq!(find("tțara", "țara"), [1]);
        assert!(Pattern::new("").is_none());
    }
}

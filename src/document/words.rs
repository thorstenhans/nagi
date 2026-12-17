//! Word count and reading time, the count ported from omawrite (MIT).

use unicode_script::{Script, UnicodeScript};

/// Silent reading speed used for the estimate.
const WORDS_PER_MINUTE: usize = 230;

enum CharKind {
    Other,
    /// An apostrophe or hyphen, which may sit inside a word.
    Joiner,
    Word,
    /// Written without spaces, so each character counts.
    Cjk,
    /// A combining mark, which changes nothing.
    Mark,
}

fn classify(c: char) -> CharKind {
    if c == '\'' || c == '-' {
        return CharKind::Joiner;
    }
    if !c.is_alphanumeric() {
        return if c.script() == Script::Inherited {
            CharKind::Mark
        } else {
            CharKind::Other
        };
    }
    // Characters shared between scripts that Han and kana text uses.
    let shared_cjk = matches!(
        u32::from(c),
        0x3006
            | 0x3031..=0x3035
            | 0x303C
            | 0x30FC
            | 0x3192..=0x3195
            | 0x3220..=0x3229
            | 0x3280..=0x3289
            | 0xFF70
            | 0xFF9E
            | 0xFF9F
            | 0x1D360..=0x1D371
    );
    match c.script() {
        Script::Han | Script::Hiragana | Script::Katakana => CharKind::Cjk,
        _ if shared_cjk => CharKind::Cjk,
        _ => CharKind::Word,
    }
}

pub fn count(chars: impl IntoIterator<Item = char>) -> usize {
    let mut count = 0;
    let mut in_word = false;
    let mut joined = false;
    for c in chars {
        match classify(c) {
            CharKind::Word => {
                count += usize::from(!in_word);
                in_word = true;
                joined = false;
            }
            // One joiner keeps the word going; two end it.
            CharKind::Joiner if in_word && !joined => joined = true,
            CharKind::Cjk => {
                count += 1;
                in_word = false;
                joined = false;
            }
            CharKind::Mark => {}
            CharKind::Joiner | CharKind::Other => {
                in_word = false;
                joined = false;
            }
        }
    }
    count
}

/// A name to offer for saving, taken from the first line.
pub fn suggested_file_name(first_line: &str) -> String {
    let cleaned: String = first_line
        .trim()
        .chars()
        .map(|c| {
            if c == '/' || c == ':' || c.is_control() {
                '-'
            } else {
                c
            }
        })
        .take(120)
        .collect();
    // Heading marks make poor file names, and a leading dot hides a file.
    // Nor should a sentence's full stop double the one before the extension.
    let name = cleaned
        .trim_start_matches(['#', '.', ' '])
        .trim_end_matches(['.', ' ']);
    let name = if name.is_empty() { "Untitled" } else { name };
    if name.to_ascii_lowercase().ends_with(".md") {
        name.to_owned()
    } else {
        format!("{name}.md")
    }
}

/// Whole minutes, rounded up; nothing takes no time.
pub fn reading_minutes(words: usize) -> usize {
    words.div_ceil(WORDS_PER_MINUTE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_words() {
        for (text, words) in [
            ("one two-three don't 42", 4),
            ("你好世界", 4),
            ("你好 世界", 4),
            ("中文 iPad AI", 4),
            ("foo中bar", 3),
            ("日本語テスト", 6),
            ("你好，世界。", 4),
            ("コーヒー", 4),
            ("か\u{3099}", 1),
            ("𠀀𠀁 foo", 3),
            ("안녕하세요 세계", 2),
            ("foo--bar foo- -bar a'-b", 6),
            ("foo-中bar", 3),
            ("ｺｰﾋｰ", 4),
            ("〆〼", 2),
            ("cafe\u{301}s", 1),
            ("", 0),
        ] {
            assert_eq!(count(text.chars()), words, "{text:?}");
        }
    }

    #[test]
    fn suggests_safe_names() {
        for (line, name) in [
            ("My first draft", "My first draft.md"),
            ("A/B", "A-B.md"),
            ("", "Untitled.md"),
            ("..", "Untitled.md"),
            ("# Heading: two", "Heading- two.md"),
            ("Already.md", "Already.md"),
            ("A whole sentence.", "A whole sentence.md"),
        ] {
            assert_eq!(suggested_file_name(line), name, "{line:?}");
        }
    }

    #[test]
    fn reading_time_rounds_up() {
        for (words, minutes) in [(0, 0), (1, 1), (230, 1), (231, 2), (1248, 6)] {
            assert_eq!(reading_minutes(words), minutes);
        }
    }
}

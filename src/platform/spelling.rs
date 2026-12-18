//! macOS's spell checker. Everything here must run on the main thread.

use std::ops::Range;

use objc2_app_kit::NSSpellChecker;
use objc2_foundation::{NSRange, NSString};

/// The language setting that has macOS work it out from the text.
pub const AUTOMATIC: &str = "auto";

/// Sets the checker up for `language` and returns what to pass to it.
fn prepare(checker: &NSSpellChecker, language: &str) -> Option<objc2::rc::Retained<NSString>> {
    let automatic = language == AUTOMATIC;
    checker.setAutomaticallyIdentifiesLanguages(automatic);
    (!automatic).then(|| NSString::from_str(language))
}

/// The byte offset in `text` of a UTF-16 offset, which Cocoa counts in.
fn byte_at(text: &str, utf16: usize) -> usize {
    let mut units = 0;
    for (i, c) in text.char_indices() {
        if units >= utf16 {
            return i;
        }
        units += c.len_utf16();
    }
    text.len()
}

/// Byte ranges of the words in `text` that are spelled wrong.
pub fn misspelled(text: &str, language: &str) -> Vec<Range<usize>> {
    let checker = NSSpellChecker::sharedSpellChecker();
    let language = prepare(&checker, language);
    let string = NSString::from_str(text);
    let length = string.length();
    let mut found = Vec::new();
    let mut from = 0;
    while from < length {
        // SAFETY: the start is within the string, and no word count is asked for.
        let range = unsafe {
            checker.checkSpellingOfString_startingAt_language_wrap_inSpellDocumentWithTag_wordCount(
                &string,
                from as isize,
                language.as_deref(),
                false,
                0,
                std::ptr::null_mut(),
            )
        };
        if range.length == 0 || range.location >= length || range.location < from {
            break;
        }
        from = range.location + range.length;
        found.push(byte_at(text, range.location)..byte_at(text, from));
    }
    found
}

/// Corrections for the word at `range` of `text`, best first.
pub fn guesses(text: &str, range: Range<usize>, language: &str) -> Vec<String> {
    let checker = NSSpellChecker::sharedSpellChecker();
    let language = prepare(&checker, language);
    let start = text[..range.start].encode_utf16().count();
    let length = text[range].encode_utf16().count();
    checker
        .guessesForWordRange_inString_language_inSpellDocumentWithTag(
            NSRange::new(start, length),
            &NSString::from_str(text),
            language.as_deref(),
            0,
        )
        .map(|words| words.iter().map(|w| w.to_string()).collect())
        .unwrap_or_default()
}

/// Adds the word to the dictionary every app on this Mac shares.
pub fn learn(word: &str) {
    NSSpellChecker::sharedSpellChecker().learnWord(&NSString::from_str(word));
}

/// Accepts the word until Nagi quits.
pub fn ignore(word: &str) {
    NSSpellChecker::sharedSpellChecker()
        .ignoreWord_inSpellDocumentWithTag(&NSString::from_str(word), 0);
}

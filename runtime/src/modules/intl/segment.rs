//! Intl.Segmenter's boundaries: UAX #29 graphemes, words and sentences, from unicode-segmentation.
//!
//! The JS side never asks for a whole string at once. It asks for the segments that start at one
//! offset, and gets back a batch of them, cut from a window of the string: the iterator stays
//! lazy, and a long string costs one pass however it is walked.
//!
//! A window is not the whole text, so the boundaries near its end are not final yet: a word can go
//! on past the window ("a'" + "b" is one word), and a sentence break can depend on a lowercase
//! letter far ahead (UAX #29 rule SB8). So a window that does not reach the end of the string
//! gives back all but its last two segments. Every rule that looks ahead stops at the next
//! character that could start a new segment, and the last two segments hold at least one such
//! character past every boundary kept, so the boundaries kept are the ones the whole string would
//! have. A window with fewer than three segments doubles until it has them or reaches the end.
//!
//! Starting a window at a boundary is starting the text over: the rules that look back (the
//! regional-indicator pairs, the emoji ZWJ sequences, the MidLetter and MidNum rules) never look
//! back across a boundary they themselves allowed.

use quickjs_oxide::engine::api::core::JsString;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Granularity {
    Grapheme,
    Word,
    Sentence,
}

impl Granularity {
    pub(super) fn parse(name: &str) -> Option<Self> {
        match name {
            "grapheme" => Some(Self::Grapheme),
            "word" => Some(Self::Word),
            "sentence" => Some(Self::Sentence),
            _ => None,
        }
    }
}

/// One segment: where it ends, in UTF-16 code units from the start of the string, and whether it
/// is word-like (always false outside word granularity).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct End {
    pub end: usize,
    pub word_like: bool,
}

/// The first window, in code units. Small enough that the first segment of a long string comes
/// back quickly, large enough that a batch carries many segments.
const WINDOW: usize = 2048;

fn is_high_surrogate(unit: u16) -> bool {
    (0xd800..=0xdbff).contains(&unit)
}

/// Units as text; a lone surrogate becomes U+FFFD, which is one UTF-16 unit as well, so the
/// offsets on both sides stay the same.
fn decode(units: impl Iterator<Item = u16>) -> String {
    char::decode_utf16(units)
        .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// ICU calls a word segment word-like when it holds a letter, a number, kana or an ideograph;
/// those are all alphanumeric.
fn word_like(segment: &str) -> bool {
    segment.chars().any(char::is_alphanumeric)
}

/// The segments of one piece of text, as (end in UTF-16 units, word-like) relative to its start.
fn segments_of(text: &str, granularity: Granularity) -> Vec<End> {
    let mut out = Vec::new();
    let mut at = 0;
    let mut push = |segment: &str, word: bool| {
        at += segment.encode_utf16().count();
        out.push(End {
            end: at,
            word_like: word,
        });
    };
    match granularity {
        Granularity::Grapheme => text.graphemes(true).for_each(|g| push(g, false)),
        Granularity::Word => text
            .split_word_bounds()
            .for_each(|word| push(word, word_like(word))),
        Granularity::Sentence => text.split_sentence_bounds().for_each(|s| push(s, false)),
    }
    out
}

/// The segments that start at `start`, as many as one window settles; never empty while
/// `start` is short of the end.
pub(super) fn batch(text: &JsString, granularity: Granularity, start: usize) -> Vec<End> {
    let text = text.linearize();
    let length = text.len();
    if start >= length {
        return Vec::new();
    }
    let mut window = WINDOW;
    loop {
        let mut end = start.saturating_add(window).min(length);
        let whole = end == length;
        // Never cut a surrogate pair in two.
        if !whole && text.code_unit_at(end - 1).is_some_and(is_high_surrogate) {
            end -= 1;
        }
        let piece = decode(text.sub_string(start, end).utf16_units());
        let mut found = segments_of(&piece, granularity);
        if whole || found.len() >= 3 {
            if !whole {
                found.truncate(found.len() - 2);
            }
            for segment in &mut found {
                segment.end += start;
            }
            return found;
        }
        window = window.saturating_mul(2);
    }
}

/// The segment that holds the code unit at `index`: its start and its end. Walks from the start of
/// the string, since only the start is a boundary known in advance.
pub(super) fn containing(
    text: &JsString,
    granularity: Granularity,
    index: usize,
) -> Option<(usize, End)> {
    let length = text.len();
    if index >= length {
        return None;
    }
    let mut start = 0;
    loop {
        let found = batch(text, granularity, start);
        for segment in found {
            if index < segment.end {
                return Some((start, segment));
            }
            start = segment.end;
        }
        if start >= length {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &str, granularity: Granularity) -> Vec<End> {
        let js = JsString::try_from_utf8(text).expect("text");
        let mut out = Vec::new();
        let mut start = 0;
        loop {
            let found = batch(&js, granularity, start);
            if found.is_empty() {
                return out;
            }
            start = found.last().expect("one").end;
            out.extend(found);
        }
    }

    /// Batches over windows give the boundaries one pass over the whole string gives.
    #[test]
    fn windows_agree_with_one_pass() {
        let unit = "Hello, it's 3.14 now. 👨‍👩‍👧‍👦🇨🇳🇺🇸 e\u{301}t\u{e9} 한국어. Mr. Smith  etc. ok? \
                    a'b U.S.A. 1,000.5 \r\n 中文字。";
        let mut text = String::new();
        for count in 0..400 {
            text.push_str(unit);
            // Shift the alignment against the window so cuts fall everywhere.
            for _ in 0..(count % 7) {
                text.push('x');
            }
        }
        for granularity in [
            Granularity::Grapheme,
            Granularity::Word,
            Granularity::Sentence,
        ] {
            assert_eq!(
                all(&text, granularity),
                segments_of(&text, granularity),
                "{granularity:?}"
            );
        }
    }

    /// One sentence longer than the window still comes back whole.
    #[test]
    fn a_segment_longer_than_the_window() {
        let text = "a ".repeat(5000) + "end. Next";
        let found = all(&text, Granularity::Sentence);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].end, 10004 + 1);
    }

    #[test]
    fn containing_finds_the_segment() {
        let js = JsString::try_from_utf8(&"ab ".repeat(3000)).expect("text");
        let (start, end) = containing(&js, Granularity::Word, 7000).expect("in range");
        assert_eq!((start, end.end, end.word_like), (6999, 7000 + 1, true));
        assert!(containing(&js, Granularity::Word, 9000).is_none());
    }
}

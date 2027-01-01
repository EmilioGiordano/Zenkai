use std::borrow::Cow;

use crate::{text_limit::text_length, types::CompatibilityVersion};

// What a character cut in two leaves on each side. A text here cannot hold the halves Excel gives,
// and this one counts as one of them does.
const HALF: &str = "\u{FFFD}";

// Follows each character that takes two units in a text for SEARCH. No file can hold it in a text.
const SECOND_UNIT: char = '\u{FFFF}';

pub(super) fn counted_length(text: &str, version: CompatibilityVersion) -> usize {
    match version {
        CompatibilityVersion::Version1 => text_length(text),
        CompatibilityVersion::Version2 => text.chars().count(),
    }
}

/// How many places `c` takes.
pub(super) fn counted_width(c: char, version: CompatibilityVersion) -> usize {
    match version {
        CompatibilityVersion::Version1 => c.len_utf16(),
        CompatibilityVersion::Version2 => 1,
    }
}

// The text on both sides of a place, each with `half` at the end it was cut at.
struct Split<'t> {
    before: &'t str,
    half: &'static str,
    after: &'t str,
}

fn split_at_units(text: &str, units: usize) -> Split<'_> {
    let whole = |at: usize| Split {
        before: &text[..at],
        half: "",
        after: &text[at..],
    };
    let near = units.min(text.len());
    if text.as_bytes()[..near].is_ascii() {
        return whole(near);
    }
    let mut unit = 0;
    for (at, c) in text.char_indices() {
        if unit == units {
            return whole(at);
        }
        unit += c.len_utf16();
        if unit > units {
            return Split {
                before: &text[..at],
                half: HALF,
                after: &text[at + c.len_utf8()..],
            };
        }
    }
    whole(text.len())
}

/// The `count` UTF-16 units of `text` after the first `start`, or those there are, and the bytes
/// walked to find them.
pub(super) fn units_between(text: &str, start: usize, count: usize) -> (String, usize) {
    let first = split_at_units(text, start);
    if count == 0 {
        return (String::new(), first.before.len());
    }
    let last = split_at_units(first.after, count - usize::from(!first.half.is_empty()));
    let units = [first.half, last.before, last.half].concat();
    (units, text.len() - last.after.len())
}

/// `text` with `new` in the place of the `count` UTF-16 units after the first `start`.
pub(super) fn with_units_replaced(text: &str, start: usize, count: usize, new: &str) -> String {
    let first = split_at_units(text, start);
    let last = split_at_units(text, start.saturating_add(count));
    [first.before, first.half, new, last.half, last.after].concat()
}

/// A text or a pattern for SEARCH, where each character takes as many places as UTF-16 units.
/// Deliberate: in Excel a `?` stands for one unit in both versions, so an emoji takes two.
pub(super) fn with_second_units(text: &str) -> Cow<'_, str> {
    // Only a character of four bytes takes two units, and no other one has such a byte.
    if text.bytes().all(|byte| byte < 0xF0) {
        return Cow::Borrowed(text);
    }
    let mut spread = String::with_capacity(text.len() * 2);
    for c in text.chars() {
        spread.push(c);
        if c.len_utf16() == 2 {
            spread.push(SECOND_UNIT);
        }
    }
    Cow::Owned(spread)
}

/// The byte of a text of [with_second_units] where its place `position`, from 1, starts.
pub(super) fn byte_of_position(
    spread: &str,
    position: usize,
    version: CompatibilityVersion,
) -> Option<usize> {
    spread
        .char_indices()
        .filter(|(_, c)| version == CompatibilityVersion::Version1 || *c != SECOND_UNIT)
        .nth(position.saturating_sub(1))
        .map(|(at, _)| at)
}

/// The place, from 1, of the character at a byte of a text of [with_second_units].
pub(super) fn position_of_byte(spread: &str, at: usize, version: CompatibilityVersion) -> usize {
    let (before, rest) = spread.split_at(at);
    let units = before.chars().count() + 1;
    match version {
        CompatibilityVersion::Version1 => units,
        CompatibilityVersion::Version2 => {
            let halves = before.matches(SECOND_UNIT).count();
            units - halves - usize::from(rest.starts_with(SECOND_UNIT))
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn texts_up_to(length: usize) -> Vec<String> {
        let mut texts = vec![String::new()];
        let mut last = texts.clone();
        for _ in 0..length {
            last = last
                .iter()
                .flat_map(|text| ["a", "é", "😀"].map(|c| format!("{text}{c}")))
                .collect();
            texts.extend(last.iter().cloned());
        }
        texts
    }

    fn places() -> impl Iterator<Item = (usize, usize)> {
        let counts = || (0..10).chain([usize::MAX]);
        counts().flat_map(move |start| counts().map(move |count| (start, count)))
    }

    #[test]
    fn units_are_cut_as_in_utf16() {
        for text in texts_up_to(4) {
            let units: Vec<u16> = text.encode_utf16().collect();
            for (start, count) in places() {
                let from = start.min(units.len());
                let to = start.saturating_add(count).min(units.len());
                let (taken, walked) = units_between(&text, start, count);
                let expected = String::from_utf16_lossy(&units[from..to]);
                assert_eq!(taken, expected, "{text}, {start}, {count}");
                assert_eq!(text_length(&taken), to - from);
                assert!(walked <= text.len());

                let replaced = with_units_replaced(&text, start, count, "xy");
                let before = String::from_utf16_lossy(&units[..from]);
                let after = String::from_utf16_lossy(&units[to..]);
                assert_eq!(replaced, format!("{before}xy{after}"));
            }
        }
    }

    #[test]
    fn every_place_of_a_spread_text_is_found_again() {
        for text in texts_up_to(4) {
            let spread = with_second_units(&text);
            for version in [
                CompatibilityVersion::Version1,
                CompatibilityVersion::Version2,
            ] {
                let length = counted_length(&text, version);
                for position in 1..=length {
                    let at = byte_of_position(&spread, position, version).unwrap();
                    assert_eq!(position_of_byte(&spread, at, version), position, "{text}");
                }
                assert_eq!(byte_of_position(&spread, length + 1, version), None);
            }
        }
    }
}

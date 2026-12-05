// Excel's Convert Text to Columns, step 2: how one cell's text is cut into pieces.

use zenkai_types::MAX_COLS;

// A sheet has no column for a piece past this many, so a line is never cut further.
pub(crate) const MAX_PIECES: usize = MAX_COLS as usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delimiter {
    Tab,
    Semicolon,
    Comma,
    Space,
    Other(char),
}

impl Delimiter {
    fn char(self) -> char {
        match self {
            Delimiter::Tab => '\t',
            Delimiter::Semicolon => ';',
            Delimiter::Comma => ',',
            Delimiter::Space => ' ',
            Delimiter::Other(c) => c,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Consecutive {
    EachSplits,
    TreatedAsOne,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Qualifier {
    DoubleQuote,
    SingleQuote,
    None,
}

impl Qualifier {
    fn char(self) -> Option<char> {
        match self {
            Qualifier::DoubleQuote => Some('"'),
            Qualifier::SingleQuote => Some('\''),
            Qualifier::None => None,
        }
    }
}

// Break lines of a fixed-width split, in characters from the start of the text: sorted, each
// once, none at 0, and never more than a sheet has columns for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Breaks(Vec<u32>);

impl Breaks {
    pub fn new(positions: impl IntoIterator<Item = u32>) -> Breaks {
        let mut positions: Vec<u32> = positions.into_iter().filter(|at| *at > 0).collect();
        positions.sort_unstable();
        positions.dedup();
        positions.truncate(MAX_PIECES - 1);
        Breaks(positions)
    }

    pub fn positions(&self) -> &[u32] {
        &self.0
    }
}

// Whether the spaces around a piece belong to it. Excel trims them from the fields of a
// fixed-width record, which are padded to line up, but keeps them in a delimited one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spaces {
    Kept,
    Trimmed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Split {
    Delimited {
        delimiters: Vec<Delimiter>,
        consecutive: Consecutive,
        qualifier: Qualifier,
    },
    FixedWidth(Breaks),
}

// Excel's wizard opens on Delimited, with Tab checked and `"` as the text qualifier.
impl Default for Split {
    fn default() -> Split {
        Split::Delimited {
            delimiters: vec![Delimiter::Tab],
            consecutive: Consecutive::EachSplits,
            qualifier: Qualifier::DoubleQuote,
        }
    }
}

impl Split {
    pub fn spaces(&self) -> Spaces {
        match self {
            Split::Delimited { .. } => Spaces::Kept,
            Split::FixedWidth(_) => Spaces::Trimmed,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the text splits into more pieces than a sheet has columns")]
pub(crate) struct TooManyPieces;

pub(crate) fn split_line(line: &str, split: &Split) -> Result<Vec<String>, TooManyPieces> {
    match split {
        Split::Delimited {
            delimiters,
            consecutive,
            qualifier,
        } => {
            let delimiters: Vec<char> = delimiters.iter().map(|d| d.char()).collect();
            split_delimited(line, &delimiters, *consecutive, qualifier.char())
        }
        Split::FixedWidth(breaks) => Ok(split_fixed(line, breaks)),
    }
}

// A qualifier opens a quoted piece only as the piece's first character; inside it a doubled
// qualifier is one literal qualifier and delimiters do not split. The qualifiers are not kept.
fn split_delimited(
    line: &str,
    delimiters: &[char],
    consecutive: Consecutive,
    qualifier: Option<char>,
) -> Result<Vec<String>, TooManyPieces> {
    let mut pieces = Vec::new();
    let mut piece = String::new();
    let mut chars = line.chars().peekable();
    let mut at_start = true;
    let mut quoted = false;
    let mut after_delimiter = false;
    while let Some(c) = chars.next() {
        if quoted {
            if Some(c) == qualifier {
                if chars.next_if_eq(&c).is_some() {
                    piece.push(c);
                } else {
                    quoted = false;
                }
            } else {
                piece.push(c);
            }
            continue;
        }
        if delimiters.contains(&c) {
            if after_delimiter && consecutive == Consecutive::TreatedAsOne {
                continue;
            }
            if pieces.len() + 1 >= MAX_PIECES {
                return Err(TooManyPieces);
            }
            pieces.push(std::mem::take(&mut piece));
            at_start = true;
            after_delimiter = true;
            continue;
        }
        after_delimiter = false;
        if at_start && Some(c) == qualifier {
            quoted = true;
        } else {
            piece.push(c);
        }
        at_start = false;
    }
    pieces.push(piece);
    Ok(pieces)
}

// A record shorter than a break line gives empty pieces past its end. The line is cut at
// the byte offsets of the break characters, so nothing but the pieces is allocated.
fn split_fixed(line: &str, breaks: &Breaks) -> Vec<String> {
    let mut offsets = line.char_indices().map(|(at, _)| at);
    let mut pieces = Vec::with_capacity(breaks.positions().len() + 1);
    let mut start = 0;
    let mut chars_passed: u32 = 0;
    for at in breaks.positions() {
        let skipped = usize::try_from(at - chars_passed).unwrap_or(usize::MAX);
        let end = offsets.nth(skipped).unwrap_or(line.len());
        chars_passed = at.saturating_add(1);
        pieces.push(line[start..end].to_string());
        start = end;
    }
    pieces.push(line[start..].to_string());
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delimited(
        delimiters: &[Delimiter],
        consecutive: Consecutive,
        qualifier: Qualifier,
    ) -> Split {
        Split::Delimited {
            delimiters: delimiters.to_vec(),
            consecutive,
            qualifier,
        }
    }

    fn pieces(line: &str, split: &Split) -> Vec<String> {
        split_line(line, split).unwrap()
    }

    #[test]
    fn excels_defaults_split_on_tabs_only() {
        let split = Split::default();
        assert_eq!(pieces("a\tb\tc", &split), ["a", "b", "c"]);
        assert_eq!(pieces("a;b,c d", &split), ["a;b,c d"]);
        assert_eq!(split.spaces(), Spaces::Kept);
    }

    #[test]
    fn every_checked_delimiter_splits() {
        let split = delimited(
            &[
                Delimiter::Semicolon,
                Delimiter::Comma,
                Delimiter::Space,
                Delimiter::Other('|'),
            ],
            Consecutive::EachSplits,
            Qualifier::DoubleQuote,
        );
        assert_eq!(pieces("a;b,c d|e\tf", &split), ["a", "b", "c", "d", "e\tf"]);
    }

    #[test]
    fn consecutive_delimiters_give_empty_pieces_unless_treated_as_one() {
        let each = delimited(
            &[Delimiter::Comma],
            Consecutive::EachSplits,
            Qualifier::None,
        );
        assert_eq!(pieces("a,,b,", &each), ["a", "", "b", ""]);
        let one = delimited(
            &[Delimiter::Comma, Delimiter::Space],
            Consecutive::TreatedAsOne,
            Qualifier::None,
        );
        assert_eq!(pieces("a, ,b", &one), ["a", "b"]);
        assert_eq!(pieces(",a", &one), ["", "a"]);
        assert_eq!(pieces("a,,", &one), ["a", ""]);
    }

    #[test]
    fn a_qualified_piece_keeps_its_delimiters_and_loses_its_qualifiers() {
        let split = delimited(
            &[Delimiter::Comma],
            Consecutive::EachSplits,
            Qualifier::DoubleQuote,
        );
        assert_eq!(pieces(r#""a,b",c"#, &split), ["a,b", "c"]);
        assert_eq!(pieces(r#""say ""hi""",x"#, &split), [r#"say "hi""#, "x"]);
        assert_eq!(pieces(r#"a"b,c"#, &split), [r#"a"b"#, "c"]);
        assert_eq!(
            pieces(r#""open,never closed"#, &split),
            ["open,never closed"]
        );
        assert_eq!(pieces(r#""a"b,c"#, &split), ["ab", "c"]);
    }

    #[test]
    fn the_single_quote_and_no_qualifier_choices() {
        let single = delimited(
            &[Delimiter::Comma],
            Consecutive::EachSplits,
            Qualifier::SingleQuote,
        );
        assert_eq!(pieces("'a,b',\"c,d\"", &single), ["a,b", "\"c", "d\""]);
        let none = delimited(
            &[Delimiter::Comma],
            Consecutive::EachSplits,
            Qualifier::None,
        );
        assert_eq!(pieces("\"a,b\"", &none), ["\"a", "b\""]);
    }

    #[test]
    fn no_delimiter_keeps_the_text_whole() {
        let split = delimited(&[], Consecutive::EachSplits, Qualifier::DoubleQuote);
        assert_eq!(pieces("a,b;c", &split), ["a,b;c"]);
    }

    #[test]
    fn fixed_width_cuts_at_each_break_in_characters() {
        let split = Split::FixedWidth(Breaks::new([3, 8]));
        assert_eq!(pieces("0071234 xyz", &split), ["007", "1234 ", "xyz"]);
        assert_eq!(pieces("ñañaña", &split), ["ñañ", "aña", ""]);
        assert_eq!(pieces("ab", &split), ["ab", "", ""]);
        assert_eq!(split.spaces(), Spaces::Trimmed);
        let far = Split::FixedWidth(Breaks::new([2, u32::MAX]));
        assert_eq!(pieces("abc", &far), ["ab", "c", ""]);
    }

    #[test]
    fn breaks_are_sorted_once_each_and_never_at_the_start() {
        assert_eq!(Breaks::new([8, 0, 3, 8]).positions(), [3, 8]);
        assert_eq!(Breaks::new(1..=20_000).positions().len(), MAX_PIECES - 1);
    }

    #[test]
    fn a_line_with_more_pieces_than_columns_is_refused() {
        let split = delimited(
            &[Delimiter::Comma],
            Consecutive::EachSplits,
            Qualifier::None,
        );
        let widest = ",".repeat(MAX_PIECES - 1);
        assert_eq!(split_line(&widest, &split).unwrap().len(), MAX_PIECES);
        let past = ",".repeat(MAX_PIECES);
        assert_eq!(split_line(&past, &split), Err(TooManyPieces));
    }
}

#[cfg(test)]
mod no_panic {
    use proptest::prelude::*;

    use super::*;

    fn split() -> impl Strategy<Value = Split> {
        prop_oneof![
            (
                prop::collection::vec(
                    prop_oneof![
                        Just(Delimiter::Tab),
                        Just(Delimiter::Comma),
                        Just(Delimiter::Space),
                        any::<char>().prop_map(Delimiter::Other),
                    ],
                    0..3
                ),
                any::<bool>(),
                prop_oneof![
                    Just(Qualifier::DoubleQuote),
                    Just(Qualifier::SingleQuote),
                    Just(Qualifier::None)
                ],
            )
                .prop_map(|(delimiters, one, qualifier)| Split::Delimited {
                    delimiters,
                    consecutive: if one {
                        Consecutive::TreatedAsOne
                    } else {
                        Consecutive::EachSplits
                    },
                    qualifier,
                }),
            prop::collection::vec(0u32..40, 0..5).prop_map(|at| Split::FixedWidth(Breaks::new(at))),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 2_000, ..ProptestConfig::default() })]

        #[test]
        fn any_line_splits_without_panicking(line in prop_oneof![any::<String>(), "[a\",; '\t]{0,30}"], split in split()) {
            let pieces = split_line(&line, &split).unwrap();
            prop_assert!(!pieces.is_empty());
            if let Split::FixedWidth(_) = split {
                prop_assert_eq!(pieces.concat(), line);
            }
        }
    }
}

use super::{Case, Extent};

// Excel's limit on the characters in one cell.
pub const MAX_CELL_CHARS: usize = 32_767;

// Search text is literal: Excel's `*`, `?` and `~` wildcards are not reproduced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Matcher {
    query: String,
    case: Case,
    extent: Extent,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Rewrite {
    Unchanged,
    Text(String),
    // Past the characters a cell holds: the cell is skipped, not cut short.
    TooLong,
}

// Case is compared one character at a time, so a character whose lower case has another
// length never shifts where a match starts or ends.
fn same_ignoring_case(text: char, query: char) -> bool {
    text == query
        || if text.is_ascii() && query.is_ascii() {
            text.eq_ignore_ascii_case(&query)
        } else {
            text.to_lowercase().eq(query.to_lowercase())
        }
}

impl Matcher {
    pub fn new(query: &str, case: Case, extent: Extent) -> Option<Matcher> {
        (!query.is_empty()).then(|| Matcher {
            query: query.to_string(),
            case,
            extent,
        })
    }

    pub fn finds(&self, text: &str) -> bool {
        match self.extent {
            Extent::Part => self.next_match(text, 0).is_some(),
            Extent::Whole => self.match_len(text) == Some(text.len()),
        }
    }

    // The byte length of a match at the very start of `text`.
    fn match_len(&self, text: &str) -> Option<usize> {
        match self.case {
            Case::Match => text.starts_with(&self.query).then_some(self.query.len()),
            Case::Ignore => {
                let mut chars = text.chars();
                let mut len = 0;
                for query in self.query.chars() {
                    let found = chars.next()?;
                    if !same_ignoring_case(found, query) {
                        return None;
                    }
                    len += found.len_utf8();
                }
                Some(len)
            }
        }
    }

    // The first match starting at byte `from` or later, as its start and byte length.
    fn next_match(&self, text: &str, from: usize) -> Option<(usize, usize)> {
        let rest = &text[from..];
        match self.case {
            Case::Match => rest
                .find(&self.query)
                .map(|at| (from + at, self.query.len())),
            Case::Ignore => rest
                .char_indices()
                .find_map(|(at, _)| self.match_len(&rest[at..]).map(|len| (from + at, len))),
        }
    }

    pub fn rewrite(&self, text: &str, with: &str) -> Rewrite {
        let replaced = match self.extent {
            Extent::Whole if self.finds(text) => with.to_string(),
            Extent::Whole => return Rewrite::Unchanged,
            Extent::Part => {
                let mut out = String::new();
                let mut last = 0;
                while let Some((at, len)) = self.next_match(text, last) {
                    out.push_str(&text[last..at]);
                    out.push_str(with);
                    last = at + len;
                    // A char is at most 4 bytes: past this the text is too long whatever it holds.
                    if out.len() > MAX_CELL_CHARS * 4 {
                        return Rewrite::TooLong;
                    }
                }
                if last == 0 {
                    return Rewrite::Unchanged;
                }
                out.push_str(&text[last..]);
                out
            }
        };
        if replaced == text {
            Rewrite::Unchanged
        } else if replaced.chars().count() > MAX_CELL_CHARS {
            Rewrite::TooLong
        } else {
            Rewrite::Text(replaced)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_CELL_CHARS, Matcher, Rewrite};
    use crate::find::{Case, Extent};

    fn rewrite(query: &str, case: Case, extent: Extent, text: &str, with: &str) -> Rewrite {
        Matcher::new(query, case, extent)
            .unwrap()
            .rewrite(text, with)
    }

    fn text(value: &str) -> Rewrite {
        Rewrite::Text(value.to_string())
    }

    #[test]
    fn replaces_every_occurrence_ignoring_case() {
        let ignore = |query: &str, cell: &str, with: &str| {
            rewrite(query, Case::Ignore, Extent::Part, cell, with)
        };
        // U+0130 grows and U+212A shrinks when lowercased; their sum hides the shift.
        assert_eq!(
            ignore("ab", "\u{130}\u{212A}ab", "x"),
            text("\u{130}\u{212A}x")
        );
        assert_eq!(
            ignore("total", "Total total TOTAL", "Sum"),
            text("Sum Sum Sum")
        );
        assert_eq!(ignore("a1", "=SUM(A1)", "B2"), text("=SUM(B2)"));
        assert_eq!(ignore("ú", "Ñandú", "u"), text("Ñandu"));
        // Matched outside ASCII too, which the old exact-match fallback left behind.
        assert_eq!(ignore("Ñ", "\u{130}ñu", "N"), text("\u{130}Nu"));
        assert_eq!(ignore("k", "\u{212A}m", "x"), text("xm"));
    }

    #[test]
    fn an_empty_query_matches_nothing() {
        assert!(Matcher::new("", Case::Ignore, Extent::Part).is_none());
    }

    #[test]
    fn match_case_tells_upper_from_lower_case() {
        let ignoring = Matcher::new("north", Case::Ignore, Extent::Part).unwrap();
        let matching = Matcher::new("north", Case::Match, Extent::Part).unwrap();
        assert!(ignoring.finds("North lead"));
        assert!(!matching.finds("North lead"));
        assert!(matching.finds("far north"));
    }

    #[test]
    fn match_entire_cell_contents_needs_the_whole_text() {
        let whole = Matcher::new("north", Case::Ignore, Extent::Whole).unwrap();
        assert!(whole.finds("NORTH"));
        assert!(!whole.finds("North lead"));
        assert!(!whole.finds(""));
        let exact = Matcher::new("north", Case::Match, Extent::Whole).unwrap();
        assert!(!exact.finds("North"));
        assert!(exact.finds("north"));
    }

    #[test]
    fn a_replace_follows_the_same_options_and_says_when_nothing_changes() {
        let (ignore, matching) = (Case::Ignore, Case::Match);
        assert_eq!(
            rewrite("north", ignore, Extent::Part, "North and NORTH", "Upper"),
            text("Upper and Upper")
        );
        assert_eq!(
            rewrite("North", matching, Extent::Part, "North and NORTH", "Upper"),
            text("Upper and NORTH")
        );
        assert_eq!(
            rewrite("north", ignore, Extent::Whole, "North", "Upper"),
            text("Upper")
        );
        let whole_miss = rewrite("north", ignore, Extent::Whole, "North lead", "Upper");
        assert_eq!(whole_miss, Rewrite::Unchanged);
        assert_eq!(
            rewrite("north", ignore, Extent::Part, "north", "north"),
            Rewrite::Unchanged
        );
        assert_eq!(
            rewrite("north", ignore, Extent::Part, "south", "Upper"),
            Rewrite::Unchanged
        );
    }

    #[test]
    fn a_replace_past_the_cell_limit_is_too_long() {
        let with = "x".repeat(MAX_CELL_CHARS / 2 + 1);
        let fits = rewrite("a", Case::Ignore, Extent::Part, "a", &with);
        assert!(matches!(fits, Rewrite::Text(_)));
        let over = rewrite("a", Case::Ignore, Extent::Part, "aa", &with);
        assert_eq!(over, Rewrite::TooLong);
        let many = rewrite("a", Case::Match, Extent::Part, &"a".repeat(1_000), &with);
        assert_eq!(many, Rewrite::TooLong);
    }
}

#[cfg(test)]
mod no_panic {
    use proptest::prelude::*;

    use crate::find::{Case, Extent};

    proptest! {
        #![proptest_config(ProptestConfig { cases: 2_000, ..ProptestConfig::default() })]

        #[test]
        fn replace_accepts_any_text(text in any::<String>(), query in ".{1,4}", with in ".{0,4}") {
            for case in [Case::Ignore, Case::Match] {
                for extent in [Extent::Part, Extent::Whole] {
                    if let Some(matcher) = super::Matcher::new(&query, case, extent) {
                        let found = matcher.finds(&text);
                        let rewritten = matcher.rewrite(&text, &with);
                        prop_assert!(found || rewritten == super::Rewrite::Unchanged);
                    }
                }
            }
        }
    }
}

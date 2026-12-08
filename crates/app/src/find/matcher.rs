use super::{Case, Extent};

// Search text is literal: Excel's `*`, `?` and `~` wildcards are not reproduced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Matcher {
    query: String,
    folded: String,
    case: Case,
    extent: Extent,
}

impl Matcher {
    pub fn new(query: &str, case: Case, extent: Extent) -> Option<Matcher> {
        (!query.is_empty()).then(|| Matcher {
            query: query.to_string(),
            folded: query.to_lowercase(),
            case,
            extent,
        })
    }

    pub fn finds(&self, text: &str) -> bool {
        match (self.case, self.extent) {
            (Case::Match, Extent::Part) => text.contains(&self.query),
            (Case::Match, Extent::Whole) => text == self.query,
            (Case::Ignore, Extent::Part) => text.to_lowercase().contains(&self.folded),
            (Case::Ignore, Extent::Whole) => text.to_lowercase() == self.folded,
        }
    }

    // The text with every occurrence replaced, or None when the replace would change nothing.
    pub fn replaced(&self, text: &str, with: &str) -> Option<String> {
        if !self.finds(text) {
            return None;
        }
        let replaced = match (self.case, self.extent) {
            (_, Extent::Whole) => with.to_string(),
            (Case::Match, Extent::Part) => text.replace(&self.query, with),
            (Case::Ignore, Extent::Part) => replace_ignoring_case(text, &self.query, with),
        };
        (replaced != text).then_some(replaced)
    }
}

fn replace_ignoring_case(text: &str, query: &str, replacement: &str) -> String {
    let lower_text = text.to_lowercase();
    let lower_query = query.to_lowercase();
    // Lowercasing can change a character's byte length outside ASCII, which would shift
    // match offsets (even when the totals happen to agree); fall back to an exact match.
    let same_widths = |s: &str| {
        s.chars()
            .all(|c| c.to_lowercase().map(char::len_utf8).sum::<usize>() == c.len_utf8())
    };
    if !same_widths(text) || !same_widths(query) {
        return text.replace(query, replacement);
    }
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (at, _) in lower_text.match_indices(&lower_query) {
        out.push_str(&text[last..at]);
        out.push_str(replacement);
        last = at + query.len();
    }
    out.push_str(&text[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::{Matcher, replace_ignoring_case};
    use crate::find::{Case, Extent};

    #[test]
    fn replaces_every_occurrence_ignoring_case() {
        // U+0130 grows and U+212A shrinks when lowercased; their sum hides the shift.
        assert_eq!(
            replace_ignoring_case("\u{130}\u{212A}ab", "ab", "x"),
            "\u{130}\u{212A}x"
        );
        assert_eq!(
            replace_ignoring_case("Total total TOTAL", "total", "Sum"),
            "Sum Sum Sum"
        );
        assert_eq!(replace_ignoring_case("=SUM(A1)", "a1", "B2"), "=SUM(B2)");
        assert_eq!(replace_ignoring_case("Ñandú", "ú", "u"), "Ñandu");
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
        let ignoring = Matcher::new("north", Case::Ignore, Extent::Part).unwrap();
        assert_eq!(
            ignoring.replaced("North and NORTH", "Upper").as_deref(),
            Some("Upper and Upper")
        );
        let matching = Matcher::new("North", Case::Match, Extent::Part).unwrap();
        assert_eq!(
            matching.replaced("North and NORTH", "Upper").as_deref(),
            Some("Upper and NORTH")
        );
        let whole = Matcher::new("north", Case::Ignore, Extent::Whole).unwrap();
        assert_eq!(whole.replaced("North", "Upper").as_deref(), Some("Upper"));
        assert_eq!(whole.replaced("North lead", "Upper"), None);
        assert_eq!(ignoring.replaced("north", "north"), None);
        assert_eq!(ignoring.replaced("south", "Upper"), None);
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
            let _ = super::replace_ignoring_case(&text, &query, &with);
            for case in [Case::Ignore, Case::Match] {
                for extent in [Extent::Part, Extent::Whole] {
                    if let Some(matcher) = super::Matcher::new(&query, case, extent) {
                        let _ = matcher.replaced(&text, &with);
                    }
                }
            }
        }
    }
}

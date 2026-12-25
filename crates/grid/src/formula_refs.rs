use zenkai_types::{CellPos, Range};

// Characters after which Excel's point mode lets arrows or clicks insert a reference.
const INSERT_AFTER: &[char] = &[
    '=', '+', '-', '*', '/', '^', '(', ',', ';', ':', '<', '>', '&',
];

pub fn accepts_reference(text: &str, caret: usize) -> bool {
    text.starts_with('=')
        && caret == text.len()
        && text
            .trim_end()
            .chars()
            .last()
            .is_some_and(|c| INSERT_AFTER.contains(&c))
}

pub fn reference_text(anchor: CellPos, corner: CellPos) -> String {
    let range = Range::new(anchor, corner);
    range.to_string()
}

// Byte after the string literal, quoted sheet name or bracketed table reference that opens
// at `open`; nothing inside them is a cell reference. None while it is still open.
fn enclosed_end(text: &str, open: usize) -> Option<usize> {
    if text.as_bytes()[open] == b'[' {
        brackets_end(text, open)
    } else {
        quoted_end(text, open)
    }
}

// A doubled quote does not close the text.
fn quoted_end(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let quote = bytes[open];
    let mut i = open + 1;
    while i < bytes.len() {
        if bytes[i] != quote {
            i += 1;
        } else if bytes.get(i + 1) == Some(&quote) {
            i += 2;
        } else {
            return Some(i + 1);
        }
    }
    None
}

// In a table reference an apostrophe escapes the next character: `Sales['# Items]`.
fn brackets_end(text: &str, open: usize) -> Option<usize> {
    let mut depth = 0;
    let mut chars = text[open..].char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '\'' => {
                chars.next();
            }
            '[' => depth += 1,
            ']' if depth == 1 => return Some(open + at + 1),
            ']' => depth -= 1,
            _ => {}
        }
    }
    None
}

fn is_enclosed_at(text: &str, caret: usize) -> bool {
    let mut from = 0;
    while let Some(at) = text[from..].find(['"', '\'', '[']) {
        let open = from + at;
        if caret <= open {
            return false;
        }
        match enclosed_end(text, open) {
            Some(end) if end <= caret => from = end,
            _ => return true,
        }
    }
    false
}

// Same-sheet A1 references in a formula, in order, for colouring them on the grid.
// Text inside string literals and sheet-qualified references are skipped.
pub fn references(formula: &str) -> Vec<Range> {
    if !formula.starts_with('=') {
        return Vec::new();
    }
    let bytes = formula.as_bytes();
    let token_end = |start: usize| {
        bytes[start..]
            .iter()
            .position(|c| !(c.is_ascii_alphanumeric() || matches!(c, b'$' | b':')))
            .map_or(bytes.len(), |length| start + length)
    };
    let mut found = Vec::new();
    let mut i = 1;
    while i < bytes.len() {
        let b = bytes[i];
        if matches!(b, b'"' | b'\'' | b'[') {
            match enclosed_end(formula, i) {
                Some(end) => i = end,
                None => break,
            }
            continue;
        }
        let previous = bytes[i - 1];
        // Both ends of `Sheet2!B2:C3` are on the other sheet.
        if previous == b'!' && (b == b'$' || b.is_ascii_alphanumeric()) {
            i = token_end(i);
            continue;
        }
        let starts_token = !(previous.is_ascii_alphanumeric()
            || matches!(previous, b'_' | b'.' | b'!' | b'$' | b'\''));
        if !starts_token || !(b == b'$' || b.is_ascii_alphabetic()) {
            i += 1;
            continue;
        }
        let end = token_end(i);
        let token = &formula[i..end];
        let followed_by_call = bytes.get(end) == Some(&b'(') || bytes.get(end) == Some(&b'!');
        if !followed_by_call && let Some(range) = Range::parse_a1(token) {
            found.push(range);
        }
        i = end.max(i + 1);
    }
    found
}

// Excel's F4 while editing a formula: the reference at `caret` (both ends of a range)
// cycles A1 → $A$1 → A$1 → $A1 → A1. Returns the new text and caret.
pub fn cycle_reference(text: &str, caret: usize) -> Option<(String, usize)> {
    if !text.starts_with('=') || caret > text.len() || !text.is_char_boundary(caret) {
        return None;
    }
    if is_enclosed_at(text, caret) {
        return None;
    }
    let is_ref_char = |c: char| c.is_ascii_alphanumeric() || c == '$';
    let is_span_char = |c: char| is_ref_char(c) || c == ':';
    let start = text[..caret]
        .char_indices()
        .rev()
        .find(|(_, c)| !is_span_char(*c))
        .map_or(0, |(at, c)| at + c.len_utf8());
    let end = text[caret..]
        .find(|c: char| !is_span_char(c))
        .map_or(text.len(), |at| caret + at);
    // A function name ("LOG10(") or a sheet name ("Q1!A1") is not a cell reference.
    if text[end..].starts_with(['(', '!']) {
        return None;
    }
    let span = &text[start..end];
    let parts: Vec<(&str, &str, bool, bool)> = span
        .split(':')
        .map(parse_reference)
        .collect::<Option<Vec<_>>>()?;
    if parts.len() > 2 {
        return None;
    }
    // Every end takes the next state of the first one, as Excel does for a range.
    let (_, _, col_fixed, row_fixed) = parts[0];
    let (col_fixed, row_fixed) = match (col_fixed, row_fixed) {
        (false, false) => (true, true),
        (true, true) => (false, true),
        (false, true) => (true, false),
        (true, false) => (false, false),
    };
    let dollar = |fixed: bool| if fixed { "$" } else { "" };
    let next = parts
        .iter()
        .map(|(col, row, _, _)| format!("{}{col}{}{row}", dollar(col_fixed), dollar(row_fixed)))
        .collect::<Vec<_>>()
        .join(":");
    let mut out = String::with_capacity(text.len() + 4);
    out.push_str(&text[..start]);
    out.push_str(&next);
    out.push_str(&text[end..]);
    Some((out, start + next.len()))
}

// "$A$1" → ("A", "1", true, true), within Excel's grid (XFD1048576).
fn parse_reference(token: &str) -> Option<(&str, &str, bool, bool)> {
    let (col_fixed, rest) = match token.strip_prefix('$') {
        Some(rest) => (true, rest),
        None => (false, token),
    };
    let letters = rest.chars().take_while(char::is_ascii_alphabetic).count();
    // Checked before the column is computed: a long name like "INDIRECT" would overflow.
    if !(1..=3).contains(&letters) {
        return None;
    }
    let (col, rest) = rest.split_at(letters);
    let (row_fixed, row) = match rest.strip_prefix('$') {
        Some(row) => (true, row),
        None => (false, rest),
    };
    let col_number = col.chars().try_fold(0u32, |n, c| {
        Some(n * 26 + u32::from(c.to_ascii_uppercase() as u8 - b'A' + 1))
    })?;
    let row_number: u32 = row.parse().ok()?;
    let valid = (1..=3).contains(&col.len())
        && row.chars().all(|c| c.is_ascii_digit())
        && !row.starts_with('0')
        && (1..=16_384).contains(&col_number)
        && (1..=1_048_576).contains(&row_number);
    valid.then_some((col, row, col_fixed, row_fixed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(formula: &str) -> Vec<String> {
        references(formula)
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[test]
    fn finds_references_but_not_functions_strings_or_other_sheets() {
        assert_eq!(texts("=SUM(A1:B3)+$C$4*d5"), ["A1:B3", "C4", "D5"]);
        assert_eq!(texts("=\"A1\"&B2"), ["B2"]);
        assert_eq!(texts("=Sheet2!A1+A2"), ["A2"]);
        assert_eq!(texts("=LOG10(100)"), Vec::<String>::new());
        assert!(texts("A1").is_empty());
    }

    #[test]
    fn a_quoted_sheet_name_holds_no_references() {
        assert_eq!(texts("='x A1'!B2+C3"), ["C3"]);
        assert_eq!(texts("='it''s A1'!B2+C3"), ["C3"]);
        assert_eq!(texts("='a\"b A1'!B2+C3"), ["C3"]);
        assert_eq!(texts("=\"it's \"&C3"), ["C3"]);
        assert_eq!(texts("=C3+'x A1"), ["C3"]);
    }

    #[test]
    fn a_table_reference_holds_no_references_and_hides_none_after_it() {
        assert_eq!(texts("=SUM(Sales['# Items])+B2"), ["B2"]);
        assert_eq!(texts("=SUM(Sales[[A1]:[it''s '] D4]])+B2"), ["B2"]);
        assert_eq!(texts("=B2+Sales[A1"), ["B2"]);
    }

    #[test]
    fn a_range_on_another_sheet_is_skipped_whole() {
        for formula in [
            "=Sheet2!B2:C3+D4",
            "=Sheet2!$B$2:$C$3+D4",
            "='x A1'!B2:C3+D4",
            "=[Book1.xlsx]Sheet2!B2:C3+D4",
            "=Sheet2!B2:Sheet2!C3+D4",
            "=SUM(Sheet1:Sheet3!B2:C3)+D4",
            "=Sheet2!B2:INDEX(D4,1)",
            "=#REF!+D4",
        ] {
            assert_eq!(texts(formula), ["D4"], "{formula}");
        }
        assert_eq!(texts("=B2:C3+Sheet2!B2:C3"), ["B2:C3"]);
    }

    #[test]
    fn point_mode_only_after_an_operator_at_the_end() {
        assert!(accepts_reference("=", 1));
        assert!(accepts_reference("=SUM(", 5));
        assert!(accepts_reference("=A1+", 4));
        assert!(!accepts_reference("=A1", 3));
        assert!(!accepts_reference("=A1+", 2));
        assert!(!accepts_reference("A1+", 3));
    }
}

#[cfg(test)]
mod cycle_tests {
    use super::cycle_reference;

    #[test]
    fn f4_cycles_like_excel() {
        let mut text = "=SUM(A1)".to_string();
        let mut seen = Vec::new();
        let mut caret = 6;
        for _ in 0..4 {
            let (next, at) = cycle_reference(&text, caret).unwrap();
            text = next;
            caret = at;
            seen.push(text.clone());
        }
        assert_eq!(seen, ["=SUM($A$1)", "=SUM(A$1)", "=SUM($A1)", "=SUM(A1)"]);
        assert_eq!(cycle_reference("=B12+1", 4).unwrap().0, "=$B$12+1");
        assert_eq!(cycle_reference("=SUM(", 5), None);
        assert_eq!(cycle_reference("A1", 2), None);
        assert_eq!(cycle_reference("=ñA1", 5).unwrap().0, "=ñ$A$1");
        assert_eq!(cycle_reference("=é", 3), None);
        assert_eq!(
            cycle_reference("=SUM(A1:B2)", 9).unwrap().0,
            "=SUM($A$1:$B$2)"
        );
        assert_eq!(cycle_reference("=LOG10(2)", 6), None);
        assert_eq!(cycle_reference("=\"A1\"", 4), None);
        assert_eq!(cycle_reference("=ZZZ1", 5), None);
        assert_eq!(cycle_reference("=Q1!A1", 3), None);
        assert_eq!(cycle_reference("=INDIRECT", 9), None);
        assert_eq!(cycle_reference("=AAAAAAAAAA1", 12), None);
        assert_eq!(cycle_reference("=a1", 3).unwrap().0, "=$a$1");
        assert_eq!(cycle_reference("=$A$1:B2", 8).unwrap().0, "=A$1:B$2");
        assert_eq!(cycle_reference("=A1", 1).unwrap().0, "=$A$1");
    }

    #[test]
    fn f4_leaves_a_quoted_sheet_name_alone() {
        for text in ["='x A1'!B2", "='it''s A1'!B2", "='a\"b A1'!B2", "='x A1"] {
            let name_end = text.rfind('\'').filter(|at| *at > 1).unwrap_or(text.len());
            for caret in 2..=name_end {
                assert_eq!(cycle_reference(text, caret), None, "{text} at {caret}");
            }
        }
    }

    #[test]
    fn f4_cycles_both_ends_of_a_range_on_another_sheet() {
        let text = "=Sheet2!B2:C3";
        for caret in 8..=text.len() {
            assert_eq!(
                cycle_reference(text, caret).unwrap().0,
                "=Sheet2!$B$2:$C$3",
                "caret at {caret}"
            );
        }
    }

    #[test]
    fn f4_cycles_the_reference_after_a_table_reference() {
        let text = "=SUM(Sales['# Items])+B2";
        assert_eq!(
            cycle_reference(text, text.len()).unwrap().0,
            "=SUM(Sales['# Items])+$B$2"
        );
        assert_eq!(cycle_reference("=Sales[A1]", 9), None);
    }

    #[test]
    fn f4_cycles_the_reference_after_a_quoted_text() {
        assert_eq!(cycle_reference("='x A1'!B2", 10).unwrap().0, "='x A1'!$B$2");
        assert_eq!(cycle_reference("='a\"b'!B2", 9).unwrap().0, "='a\"b'!$B$2");
        assert_eq!(
            cycle_reference("=\"it's \"&B2", 11).unwrap().0,
            "=\"it's \"&$B$2"
        );
    }
}

// Whatever the user types, editing helpers must never panic.
#[cfg(test)]
mod no_panic {
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig { cases: 2_000, ..ProptestConfig::default() })]

        #[test]
        fn reference_helpers_accept_any_text(
            text in prop_oneof![any::<String>(), "=[A-Za-z$0-9:!(),.\"'#\\[\\]ñé +-]{0,24}"],
            caret in 0usize..40,
        ) {
            let caret = caret.min(text.len());
            let _ = super::cycle_reference(&text, caret);
            let _ = super::references(&text);
            let _ = crate::autocomplete::token_at(&text, caret);
        }
    }
}

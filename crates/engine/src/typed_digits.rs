// Excel keeps the first 15 digits of a typed number and reads the rest as zeros, without
// rounding, so `1.004999999999999` is entered as 1.00499999999999.

use crate::text_convert::TargetFormat;
use crate::workbook::Workbook;

const MAX_DIGITS: usize = 15;

impl Workbook {
    // `None` when typing `text` enters no number past 15 digits.
    pub(crate) fn cut_typed_digits(&self, text: &str, target: TargetFormat) -> Option<String> {
        if target == TargetFormat::Text {
            return None;
        }
        let is_formula = self.is_formula(text);
        let cut = if is_formula {
            cut_formula(text)
        } else {
            let mut cut = String::with_capacity(text.len());
            push_number(text, &mut cut);
            cut
        };
        let enters_number = || is_formula || self.model.get_model().entered_number(text).is_some();
        (cut != text && enters_number()).then_some(cut)
    }

    pub(crate) fn is_formula(&self, text: &str) -> bool {
        let model = self.model.get_model();
        model.formula_without_prefix(text).is_some()
    }
}

// Copies the number, with zeros for the digits past the first 15 that count.
fn push_number(number: &str, out: &mut String) {
    let mut kept = 0;
    let mut exponent = false;
    for c in number.chars() {
        exponent |= matches!(c, 'e' | 'E');
        if exponent || !c.is_ascii_digit() || (kept == 0 && c == '0') {
            out.push(c);
        } else {
            out.push(if kept < MAX_DIGITS { c } else { '0' });
            kept += 1;
        }
    }
}

// Cuts the numbers of a formula and leaves its texts, quoted sheet names, table columns and
// names as they are.
fn cut_formula(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let length = match first {
            '"' | '\'' => quoted_length(rest, first),
            '[' => bracketed_length(rest),
            '0'..='9' | '.' => number_length(rest),
            c if is_name_char(c) => rest.find(|c| !is_name_char(c)).unwrap_or(rest.len()),
            c => c.len_utf8(),
        };
        let (token, after) = rest.split_at(length);
        if matches!(first, '0'..='9' | '.') {
            push_number(token, &mut out);
        } else {
            out.push_str(token);
        }
        rest = after;
    }
    out
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '.' | '$' | '\\' | '?')
}

// A doubled quote inside is read as two texts in a row, which copies the same.
fn quoted_length(text: &str, quote: char) -> usize {
    text[1..].find(quote).map_or(text.len(), |end| end + 2)
}

// An apostrophe inside brackets escapes the character after it.
fn bracketed_length(text: &str) -> usize {
    let mut depth = 0;
    let mut escaped = false;
    for (at, c) in text.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\'' => escaped = true,
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return at + 1;
                }
            }
            _ => {}
        }
    }
    text.len()
}

fn number_length(text: &str) -> usize {
    let digits = |from: usize| {
        text[from..]
            .find(|c: char| !c.is_ascii_digit())
            .map_or(text.len(), |end| from + end)
    };
    let mut end = digits(0);
    if text[end..].starts_with('.') {
        end = digits(end + 1);
    }
    if let Some(exponent) = text[end..].strip_prefix(['e', 'E']) {
        let sign = usize::from(exponent.starts_with(['+', '-']));
        let last = digits(end + 1 + sign);
        if last > end + 1 + sign {
            end = last;
        }
    }
    end
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn number(text: &str) -> String {
        let mut out = String::new();
        push_number(text, &mut out);
        out
    }

    #[test]
    fn the_digits_past_fifteen_are_zeros() {
        for (typed, entered) in [
            ("1.004999999999999", "1.004999999999990"),
            ("123456789012345", "123456789012345"),
            ("1234567890123456", "1234567890123450"),
            ("-1,234,567,890,123,456", "-1,234,567,890,123,450"),
            ("0.001234567890123456", "0.001234567890123450"),
            ("1.2345678901234567E+20", "1.2345678901234500E+20"),
            ("99.99999999999999999%", "99.99999999999990000%"),
        ] {
            assert_eq!(number(typed), entered);
        }
    }

    #[test]
    fn only_the_numbers_of_a_formula_are_cut() {
        for (typed, entered) in [
            ("=ROUND(1.004999999999999,2)", "=ROUND(1.004999999999990,2)"),
            ("={1234567890123456,2}", "={1234567890123450,2}"),
            ("=.1234567890123456+1", "=.1234567890123450+1"),
            ("=1E-1234567890123456789", "=1E-1234567890123456789"),
        ] {
            assert_eq!(cut_formula(typed), entered);
        }
        for kept in [
            "=\"1234567890123456\"&\"a\"\"1234567890123456\"",
            "='1234567890123456'!A1",
            "=T[1234567890123456]",
            "=T[[#This Row],[a'] 1234567890123456]]",
            "=a_1234567890123456+$A$1",
            "=\"1234567890123456",
            "=T[1234567890123456",
        ] {
            assert_eq!(cut_formula(kept), kept);
        }
    }

    proptest! {
        #[test]
        fn any_text_keeps_its_length_and_cuts_once(text in "\\PC*") {
            let cut = cut_formula(&text);
            prop_assert_eq!(cut.len(), text.len());
            prop_assert_eq!(cut_formula(&cut), cut);
        }

        #[test]
        fn a_number_up_to_fifteen_digits_is_kept(value in -999_999_999_999_999i64..=999_999_999_999_999) {
            let text = value.to_string();
            prop_assert_eq!(number(&text), text);
        }
    }
}

use crate::expressions::utils::{is_valid_row, number_to_column, parse_reference_a1};

const LEFT_THE_SHEET: &str = "#REF!";
const MAX_FORMULA_CHARS: usize = 8_192;
// A small file can have a million cells share one long formula, and each gets a copy.
const MAX_SHARED_TEXT_BYTES: usize = 256 * 1024 * 1024;

/// The copies a workbook makes of its shared formulas that do not parse.
pub struct SharedTexts {
    left: usize,
}

impl Default for SharedTexts {
    fn default() -> SharedTexts {
        SharedTexts {
            left: MAX_SHARED_TEXT_BYTES,
        }
    }
}

impl SharedTexts {
    /// `shifted_text`, or why the file is refused: a longer formula would not be read again once
    /// saved.
    pub fn shifted(&mut self, formula: &str, rows: i32, columns: i32) -> Result<String, String> {
        let text = shifted_text(formula, rows, columns);
        self.left = self
            .left
            .checked_sub(formula.len().max(text.len()))
            .ok_or("its shared formulas that could not be read take too much memory")?;
        if text.chars().count() > MAX_FORMULA_CHARS {
            return Err(format!(
                "a shared formula has more than {MAX_FORMULA_CHARS} characters in one of its cells"
            ));
        }
        Ok(text)
    }
}

/// The A1 text of a formula that does not parse as the cell `rows` down and `columns` to the right
/// would hold it. What is in quotes or brackets stays, and so does a name before `(`, `!` or `[`.
fn shifted_text(formula: &str, rows: i32, columns: i32) -> String {
    let chars: Vec<char> = formula.chars().collect();
    let mut out = String::with_capacity(formula.len());
    let mut at = 0;
    while at < chars.len() {
        let end = match chars[at] {
            quote @ ('"' | '\'') => end_of_quoted(&chars, at, quote),
            '[' => end_of_brackets(&chars, at),
            c if in_word(c) => {
                let end = end_of_word(&chars, at);
                if let Some((moved, end)) = moved_reference(&chars, at, end, rows, columns) {
                    out.push_str(&moved);
                    at = end;
                    continue;
                }
                end
            }
            _ => at + 1,
        };
        out.extend(&chars[at..end]);
        at = end;
    }
    out
}

// A doubled quote reads as the end of one text and the start of another.
fn end_of_quoted(chars: &[char], start: usize, quote: char) -> usize {
    let inside = &chars[start + 1..];
    match inside.iter().position(|c| *c == quote) {
        Some(length) => start + length + 2,
        None => chars.len(),
    }
}

// Inside brackets an apostrophe escapes the character after it.
fn end_of_brackets(chars: &[char], start: usize) -> usize {
    let mut depth = 0;
    let mut at = start;
    while at < chars.len() {
        match chars[at] {
            '\'' => at += 1,
            '[' => depth += 1,
            ']' => depth -= 1,
            _ => {}
        }
        at += 1;
        if depth == 0 {
            break;
        }
    }
    at.min(chars.len())
}

fn in_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '$' | '_' | '.' | '\\' | '?')
}

fn end_of_word(chars: &[char], start: usize) -> usize {
    let length = chars[start..].iter().position(|c| !in_word(*c));
    length.map_or(chars.len(), |length| start + length)
}

fn names_something(chars: &[char], end: usize) -> bool {
    matches!(chars.get(end), Some('(' | '!' | '['))
}

// The reference in `start..end`, or the whole columns or rows it starts, once moved, and where
// what was read ends.
fn moved_reference(
    chars: &[char],
    start: usize,
    end: usize,
    rows: i32,
    columns: i32,
) -> Option<(String, usize)> {
    if names_something(chars, end) {
        return None;
    }
    let last_end = match chars.get(end) {
        Some(':') => end_of_word(chars, end + 1),
        _ => end,
    };
    // The sheets of `Q1:Q4!A1`, but not the first cell of `S!A1:S!B2`.
    let after_sheet = start > 0 && chars[start - 1] == '!';
    if last_end > end && chars.get(last_end) == Some(&'!') && !after_sheet {
        return Some((chars[start..last_end].iter().collect(), last_end));
    }
    let word: String = chars[start..end].iter().collect();
    if let Some(moved) = moved_cell(&word, rows, columns) {
        return Some((moved, end));
    }
    if last_end == end || names_something(chars, last_end) {
        return None;
    }
    let last: String = chars[end + 1..last_end].iter().collect();
    let moved = match (moved_column(&word, columns), moved_column(&last, columns)) {
        (Some(first), Some(last)) => (first, last),
        _ => (moved_row(&word, rows)?, moved_row(&last, rows)?),
    };
    let text = match moved {
        (Moved::To(first), Moved::To(last)) => format!("{first}:{last}"),
        _ => LEFT_THE_SHEET.to_string(),
    };
    Some((text, last_end))
}

fn moved_cell(word: &str, rows: i32, columns: i32) -> Option<String> {
    let cell = parse_reference_a1(&word.to_ascii_uppercase())?;
    let row = if cell.absolute_row {
        cell.row
    } else {
        cell.row + rows
    };
    let column = if cell.absolute_column {
        cell.column
    } else {
        cell.column + columns
    };
    let Some(name) = number_to_column(column).filter(|_| is_valid_row(row)) else {
        return Some(LEFT_THE_SHEET.to_string());
    };
    let dollar = |absolute| if absolute { "$" } else { "" };
    Some(format!(
        "{}{name}{}{row}",
        dollar(cell.absolute_column),
        dollar(cell.absolute_row)
    ))
}

enum Moved {
    To(String),
    OffTheSheet,
}

fn moved_column(word: &str, columns: i32) -> Option<Moved> {
    // Row 1 makes a whole reference of the column.
    let column = parse_reference_a1(&format!("{}1", word.to_ascii_uppercase()))
        .filter(|_| word.chars().all(|c| c == '$' || c.is_ascii_alphabetic()))
        .filter(|cell| !cell.absolute_row)?;
    if column.absolute_column {
        return Some(Moved::To(word.to_string()));
    }
    Some(number_to_column(column.column + columns).map_or(Moved::OffTheSheet, Moved::To))
}

fn moved_row(word: &str, rows: i32) -> Option<Moved> {
    let digits = word.strip_prefix('$').unwrap_or(word);
    let row = digits
        .parse::<i32>()
        .ok()
        .filter(|row| is_valid_row(*row) && digits.bytes().all(|b| b.is_ascii_digit()))?;
    if digits.len() < word.len() {
        return Some(Moved::To(word.to_string()));
    }
    Some(if is_valid_row(row + rows) {
        Moved::To((row + rows).to_string())
    } else {
        Moved::OffTheSheet
    })
}

#[cfg(test)]
mod tests {
    use super::{shifted_text, SharedTexts};

    #[test]
    fn relative_references_move_and_the_rest_stays() {
        for (formula, expected) in [
            ("A2+Missing[Qty]", "B4+Missing[Qty]"),
            ("$A2+A$2+$A$2+a2", "$A4+B$2+$A$2+B4"),
            ("SUM((A1,B2:C3))", "SUM((B3,C4:D5))"),
            (
                "SUM(B:C)+SUM(2:$5)+SUM($B:C)",
                "SUM(C:D)+SUM(4:$5)+SUM($B:D)",
            ),
            ("LOG10(A1)+LOG10", "LOG10(B3)+LOH12"),
            (r#""A1"&"say ""A1"" "&A1"#, r#""A1"&"say ""A1"" "&B3"#),
            (
                "'A1''s A1'!A1+Q1!A1+[1]Q1!A1",
                "'A1''s A1'!B3+Q1!B3+[1]Q1!B3",
            ),
            (
                "SUM(Q1:Q4!B2)+SUM(Jan:Dec!B2:C2)",
                "SUM(Q1:Q4!C4)+SUM(Jan:Dec!C4:D4)",
            ),
            ("SUM(S!A1:S!B2)", "SUM(S!B3:S!C4)"),
            ("T1[[#All],[A1']]]+A1", "T1[[#All],[A1']]]+B3"),
            ("A1.B1+_A1+x.A1+1E5+Año1", "A1.B1+_A1+x.A1+1E5+Año1"),
            ("A1#+@A1+-A1%", "B3#+@B3+-B3%"),
            ("XFE1+A1048577+A0", "XFE1+A1048577+A0"),
            ("\"A1", "\"A1"),
            ("[A1", "[A1"),
            ("A1:", "B3:"),
            ("", ""),
        ] {
            assert_eq!(shifted_text(formula, 2, 1), expected, "{formula}");
        }
    }

    #[test]
    fn copies_past_the_limits_are_refused() {
        let mut texts = SharedTexts { left: 10 };
        assert_eq!(texts.shifted("A1+", 9, 0).as_deref(), Ok("A10+"));
        assert_eq!(texts.shifted("$A$1+", 9, 0).as_deref(), Ok("$A$1+"));
        assert!(texts.shifted("A1", 0, 0).is_err());

        let long = format!("{}(", "A1+".repeat(2_700));
        let mut texts = SharedTexts::default();
        assert!(texts.shifted(&long, 0, 0).is_ok());
        assert!(texts.shifted(&long, 99, 0).is_err());
    }

    #[test]
    fn a_reference_off_the_sheet_is_an_error() {
        for (formula, rows, columns, expected) in [
            ("A1+B2", -1, 0, "#REF!+B1"),
            ("XFD1048576", 0, 1, "#REF!"),
            ("XFD1048576", 1, 0, "#REF!"),
            ("SUM(A:B)", 0, -1, "SUM(#REF!)"),
            ("SUM(1:2)", -1, 0, "SUM(#REF!)"),
        ] {
            assert_eq!(shifted_text(formula, rows, columns), expected, "{formula}");
        }
    }
}

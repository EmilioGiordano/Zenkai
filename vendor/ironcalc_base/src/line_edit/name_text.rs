//! The references in the text of a defined name, read without parsing it: a name can hold
//! what the parser does not take, as a list of areas or `$A$1:INDEX($A:$A,3)`.

use crate::expressions::utils::quote_name;

/// A reference as the name writes it, by its place in the text.
pub(super) struct Written {
    /// The sheet it names, without quotes.
    pub(super) sheet: Option<String>,
    pub(super) start: usize,
    /// Where the cells start, after the sheet. Nothing is there in `Sheet1!#REF!`.
    pub(super) cells: usize,
    pub(super) end: usize,
}

#[derive(Default)]
pub(super) struct NameText {
    /// The references to this workbook, in order.
    pub(super) references: Vec<Written>,
    /// Whether the name calls a function.
    pub(super) calls: bool,
    /// Whether it holds a `#REF!`.
    pub(super) lost: bool,
}

// What the text holds right before the place being read.
#[derive(PartialEq)]
enum Before {
    Word,
    WordAndColon,
    Bracket,
    Other,
}

pub(super) const LOST: &str = "#REF!";

pub(super) fn is_in_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '.' | '\\' | '?' | '$')
}

pub(super) fn word(text: &str) -> &str {
    let end = text.find(|c: char| !is_in_word(c)).unwrap_or(text.len());
    &text[..end]
}

// The length of what the quote at the start of `text` opens. A doubled quote closes nothing.
pub(super) fn quoted(text: &str, quote: char) -> Option<usize> {
    let mut at = 1;
    loop {
        at += text.get(at..)?.find(quote)? + 1;
        if !text[at..].starts_with(quote) {
            return Some(at);
        }
        at += 1;
    }
}

// The length of what the bracket at the start of `text` opens. A `'` escapes what follows it.
pub(super) fn bracketed(text: &str) -> Option<usize> {
    let mut depth = 0;
    let mut chars = text.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at + 1);
                }
            }
            '\'' => {
                chars.next();
            }
            _ => {}
        }
    }
    None
}

// Whether a word reads as `$A$1`, or as the `$A` or `$1` a range of whole lines ends with.
fn is_end(word: &str) -> bool {
    let word = word.strip_prefix('$').unwrap_or(word);
    let letters = word.bytes().take_while(u8::is_ascii_alphabetic).count();
    let row = match &word[letters..] {
        row if letters == 0 => row,
        row => row.strip_prefix('$').unwrap_or(row),
    };
    letters <= 3 && letters + row.len() > 0 && row.bytes().all(|byte| byte.is_ascii_digit())
}

// The length of the cell or the range at the start of `text`, 0 if there is none.
fn cells(text: &str) -> usize {
    let first = word(text);
    if !is_end(first) {
        return 0;
    }
    let Some(rest) = text[first.len()..].strip_prefix(':') else {
        return first.len();
    };
    let last = word(rest);
    // `$A$1:INDEX(...)` and `$A$1:Sheet1!$B$2` join two references instead.
    if is_end(last) && !rest[last.len()..].starts_with(['(', '!']) {
        first.len() + 1 + last.len()
    } else {
        first.len()
    }
}

impl NameText {
    /// `None` for a text that cannot be read for sure: one that leaves something open, or
    /// that names several sheets as `Sheet1:Sheet3!$A$1` does.
    pub(super) fn read(text: &str) -> Option<NameText> {
        let mut read = NameText::default();
        let mut before = Before::Other;
        let mut at = 0;
        while let Some(c) = text[at..].chars().next() {
            let rest = &text[at..];
            if c != '\'' && !is_in_word(c) {
                (at, before) = match c {
                    '"' => (at + quoted(rest, c)?, Before::Other),
                    '[' => (at + bracketed(rest)?, Before::Bracket),
                    ':' if before == Before::Word => (at + 1, Before::WordAndColon),
                    '#' if rest.starts_with(LOST) => {
                        read.lost = true;
                        // `#REF!$A$1` names cells of a deleted sheet, so none that move.
                        let after = at + LOST.len();
                        (after + cells(&text[after..]), Before::Other)
                    }
                    '(' => {
                        read.calls |= text[..at].ends_with(is_in_word);
                        (at + 1, Before::Other)
                    }
                    _ => (at + c.len_utf8(), Before::Other),
                };
                continue;
            }
            let is_quoted = c == '\'';
            let name = match is_quoted {
                true => &rest[..quoted(rest, c)?],
                false => word(rest),
            };
            if rest[name.len()..].starts_with('!') {
                let sheet = match is_quoted {
                    true => name[1..name.len() - 1].replace("''", "'"),
                    false => name.to_string(),
                };
                let external = before == Before::Bracket || is_of_another_workbook(&sheet);
                if !external && (before == Before::WordAndColon || sheet.contains(':')) {
                    return None;
                }
                let start = at;
                let first = at + name.len() + 1;
                at = first + cells(&text[first..]);
                before = Before::Other;
                if !external {
                    read.references.push(Written {
                        sheet: Some(sheet),
                        start,
                        cells: first,
                        end: at,
                    });
                }
                continue;
            }
            if is_quoted {
                return None;
            }
            let length = cells(rest);
            if length > 0 {
                read.references.push(Written {
                    sheet: None,
                    start: at,
                    cells: at,
                    end: at + length,
                });
            }
            // A sheet can be called as a cell is, as in `Q1:Q4!$A$1`, but holds no `$` there.
            before = match name.contains('$') {
                true => Before::Other,
                false => Before::Word,
            };
            at += length.max(name.len());
        }
        Some(read)
    }
}

/// Whether a name that does not parse reads a cell that is gone. Inside a function that may
/// not be what it gives.
pub(crate) fn reads_lost_cells(formula: &str) -> bool {
    NameText::read(formula).is_some_and(|name| name.lost && !name.calls)
}

/// Whether the sheet of a reference is one of another workbook, as `[1]Sheet1`: no sheet of this
/// one has a bracket in its name.
pub(crate) fn is_of_another_workbook(sheet: &str) -> bool {
    sheet.contains('[')
}

/// Whether the text of a name reads another workbook, as `[1]Sheet1!$A$1`, `'[1]My Sheet'!$A$1`
/// and `[1]!Rate` do.
pub(crate) fn reads_another_workbook(formula: &str) -> bool {
    let mut at = 0;
    while let Some(c) = formula[at..].chars().next() {
        let rest = &formula[at..];
        let table = word(rest).len();
        let length = match c {
            '"' | '\'' => quoted(rest, c),
            _ if rest[table..].starts_with('[') => {
                bracketed(&rest[table..]).map(|brackets| table + brackets)
            }
            _ => Some(table.max(c.len_utf8())),
        };
        let Some(length) = length else {
            return false;
        };
        let after = &rest[length..];
        let is_link = match c {
            '\'' => is_of_another_workbook(&rest[..length]) && after.starts_with('!'),
            '[' => after.starts_with(|c| c == '!' || is_in_word(c)),
            _ => false,
        };
        if is_link {
            return true;
        }
        at += length;
    }
    false
}

/// Whether the text of a name may read another name, as `Rate*2` and `Sheet1!Rate` do.
pub(crate) fn may_read_a_name(formula: &str) -> bool {
    let mut at = 0;
    while let Some(c) = formula[at..].chars().next() {
        let rest = &formula[at..];
        let length = match c {
            '"' | '\'' => quoted(rest, c),
            '[' => bracketed(rest),
            '#' => Some(1 + word(&rest[1..]).len()),
            _ => Some(word(rest).len().max(c.len_utf8())),
        };
        let Some(length) = length else {
            return false;
        };
        let read = &rest[..length];
        let is_cell = read.contains('$') || is_end(read) && read.contains(char::is_numeric);
        let is_line = formula[..at].ends_with(':') || rest[length..].starts_with(':');
        let is_name = (c.is_alphabetic() || matches!(c, '_' | '\\'))
            && !is_cell
            && !is_line
            && !rest[length..].starts_with(['(', '!', '[']);
        if is_name {
            return true;
        }
        at += length;
    }
    false
}

fn names_sheet(reference: &Written, sheet: &str) -> bool {
    let named = reference.sheet.as_ref();
    named.is_some_and(|named| named.to_uppercase() == sheet.to_uppercase())
}

/// The formula of a rule or a validation, or of a name that does not parse, once a sheet is
/// called `new`, `None` when it stays as it is.
pub fn with_sheet_renamed(formula: &str, old: &str, new: &str) -> Option<String> {
    let mut renamed = String::new();
    let mut copied = 0;
    for reference in NameText::read(formula)?.references {
        if !names_sheet(&reference, old) {
            continue;
        }
        renamed.push_str(&formula[copied..reference.start]);
        renamed.push_str(&quote_name(new));
        renamed.push('!');
        copied = reference.cells;
    }
    if copied == 0 {
        return None;
    }
    renamed.push_str(&formula[copied..]);
    Some(renamed)
}

/// The formula of a name, a rule or a validation once `sheet` is deleted, `None` when it does
/// not name it.
pub fn with_sheet_lost(formula: &str, sheet: &str) -> Option<String> {
    let mut left = String::new();
    let mut copied = 0;
    for reference in NameText::read(formula)?.references {
        if !names_sheet(&reference, sheet) {
            continue;
        }
        left.push_str(&formula[copied..reference.start]);
        left.push_str(LOST);
        // The sheet goes with whatever it was followed by: `Sheet1!#REF!`, `Sheet1!Total`.
        // A word before a `!` is the next reference instead.
        let after = &formula[reference.end..];
        let name = word(after).len();
        copied = reference.end
            + match after.starts_with(LOST) {
                true => LOST.len(),
                false if after[name..].starts_with('!') => 0,
                false => name,
            };
    }
    if copied == 0 {
        return None;
    }
    left.push_str(&formula[copied..]);
    Some(left)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_reads_another_workbook_only_through_a_link() {
        for link in [
            "[1]Sheet1!$A$1",
            "'[1]My Sheet'!$A$1",
            "'[12]It''s'!$A$1:$B$2",
            "[1]!Rate",
            "SUM(Sales[Qty],[1]Jan:Mar!$A$1)",
            "\"a\"&[1]Sheet1!$A$1",
        ] {
            assert!(reads_another_workbook(link), "{link}");
        }
        for own in [
            "Sheet1!$A$1",
            "'My Sheet'!$A$1",
            "\"[1]Sheet1!$A$1\"",
            "Sales[Qty]*2",
            "Sales[[#Data],[Qty]]",
            "SUM([Qty])",
            "[1",
            "'[1]Sheet1",
            "",
        ] {
            assert!(!reads_another_workbook(own), "{own}");
        }
    }

    #[test]
    fn a_name_that_may_read_another_is_told_from_one_that_reads_cells() {
        for reads in ["Rate", "Rate*2", "SUM(Sheet1!$A$1,Tax)", "'My Sheet'!Rate"] {
            assert!(may_read_a_name(reads), "{reads}");
        }
        for own in [
            "Sheet1!$A$1",
            "Sheet1!A1*2",
            "'My Sheet'!$A:$B",
            "Sheet1!A:B",
            "Sheet1!#REF!",
            "#REF!",
            "#NAME?",
            "SUM(Sales[Qty])*1E5",
            "\"Rate\"",
            "'Rate",
            "",
        ] {
            assert!(!may_read_a_name(own), "{own}");
        }
    }

    #[test]
    fn references_to_a_deleted_sheet_become_errors() {
        for (before, after) in [
            ("Data!$A$1", "#REF!"),
            ("data!$A:$A", "#REF!"),
            ("Data!#REF!", "#REF!"),
            ("Data!Total*2", "#REF!*2"),
            ("Data!Data!A1", "#REF!#REF!"),
            ("Data!Other!A1", "#REF!Other!A1"),
            ("Data!A1Data!A1", "#REF!A1Data!A1"),
            ("Data!$A$1,Other!$B$1,Data!$B$2", "#REF!,Other!$B$1,#REF!"),
            ("Data!$A$1:INDEX(Data!$A:$A,3)", "#REF!:INDEX(#REF!,3)"),
            (
                "IF(Data!A1>0,\"Data!A1\",$A$1)",
                "IF(#REF!>0,\"Data!A1\",$A$1)",
            ),
        ] {
            assert_eq!(with_sheet_lost(before, "Data").as_deref(), Some(after));
        }
        assert_eq!(
            with_sheet_lost("SUM('It''s here'!A1)", "It's here").as_deref(),
            Some("SUM(#REF!)")
        );
        for kept in ["Other!$A$1", "[1]Data!$A$1", "\"Data!$A$1\"", "$A$1", ""] {
            assert_eq!(with_sheet_lost(kept, "Data"), None, "{kept}");
        }
    }
}

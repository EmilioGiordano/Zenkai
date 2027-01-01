//! The references in the text of a defined name, read without parsing it: a name can hold
//! what the parser does not take, as a list of areas or `$A$1:INDEX($A:$A,3)`.

use std::borrow::Cow;

use crate::expressions::utils::{quote_name, quote_sheets};
use crate::language::{errors_of_every_language, Errors};

/// A reference as the name writes it, by its place in the text.
pub(super) struct Written {
    /// The sheet it names, without quotes.
    pub(super) sheet: Option<String>,
    /// The last sheet of one over several, whose first is `sheet`.
    last_sheet: Option<String>,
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
    // Each with the place where the word starts.
    Word(usize),
    WordAndColon(usize),
    Bracket,
    Other,
}

pub(super) const LOST: &str = "#REF!";

// Excel quotes a sheet name with a symbol such as an emoji, other writers do not, and no
// operator is outside ASCII.
pub(super) fn is_in_word(c: char) -> bool {
    match c.is_ascii() {
        true => c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '\\' | '?' | '$'),
        false => !hides_an_edge(c),
    }
}

// Beside a sheet name without quotes, these leave in doubt where the name starts or ends.
fn hides_an_edge(c: char) -> bool {
    matches!(c, '~' | '`' | '|')
        || !c.is_ascii()
            && (c.is_whitespace()
                || c.is_control()
                || matches!(
                    c,
                    '\u{AD}' | '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{2060}' | '\u{FEFF}'
                ))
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

// The length of the error at the start of `text`, 0 if there is none. No sheet follows a `#`, so a
// word there with a `!` is an error too, as the `#FIELD!` no language here has.
pub(super) fn error_literal(text: &str) -> usize {
    let known = errors_of_every_language()
        .flat_map(Errors::texts)
        .filter(|error| text.starts_with(error))
        .map(str::len)
        .max();
    known.unwrap_or_else(|| {
        let Some(after) = text.strip_prefix('#') else {
            return 0;
        };
        let name = word(after).len();
        match name > 0 && after[name..].starts_with('!') {
            true => 1 + name + 1,
            false => 0,
        }
    })
}

fn is_lost(error: &str) -> bool {
    errors_of_every_language().any(|errors| errors.r#ref == error)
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
    /// `None` for a text that cannot be read for sure: one that leaves something open, that
    /// names several sheets as `Sheet1:Sheet3!$A$1` does, or where a sheet name has no clear
    /// start or end.
    pub(super) fn read(text: &str) -> Option<NameText> {
        let is_of_one = |reference: &Written| reference.last_sheet.is_none();
        NameText::read_with_several_sheets(text)
            .filter(|read| read.references.iter().all(is_of_one))
    }

    // As `read`, with the references over several sheets.
    fn read_with_several_sheets(text: &str) -> Option<NameText> {
        let mut read = NameText::default();
        let mut before = Before::Other;
        let mut at = 0;
        while let Some(c) = text[at..].chars().next() {
            let rest = &text[at..];
            if c != '\'' && !is_in_word(c) {
                (at, before) = match c {
                    '"' => (at + quoted(rest, c)?, Before::Other),
                    '[' => (at + bracketed(rest)?, Before::Bracket),
                    ':' => match before {
                        Before::Word(start) => (at + 1, Before::WordAndColon(start)),
                        _ => (at + 1, Before::Other),
                    },
                    '#' => {
                        let error = error_literal(rest);
                        let after = at + error.max(1);
                        // `#REF!$A$1` names cells of a deleted sheet, so none that move.
                        let gone = match is_lost(&rest[..error]) {
                            true => {
                                read.lost = true;
                                cells(&text[after..])
                            }
                            false => 0,
                        };
                        (after + gone, Before::Other)
                    }
                    '(' => {
                        read.calls |= text[..at].ends_with(is_in_word);
                        (at + 1, Before::Other)
                    }
                    '!' if before != Before::Bracket => return None,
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
                if !is_quoted && text[..at].ends_with(hides_an_edge) {
                    return None;
                }
                let sheet = match is_quoted {
                    true => name[1..name.len() - 1].replace("''", "'"),
                    false => name.to_string(),
                };
                let external = before == Before::Bracket || is_of_another_workbook(&sheet);
                let (sheet, last_sheet, start) = match before {
                    _ if external => (sheet, None, at),
                    Before::WordAndColon(start) => {
                        let has_no_clear_start =
                            |c: char| matches!(c, '!' | ']' | '\'') || hides_an_edge(c);
                        if is_quoted || text[..start].ends_with(has_no_clear_start) {
                            return None;
                        }
                        // A first sheet called like a cell, as `Q1`, was read as one.
                        while read
                            .references
                            .last()
                            .is_some_and(|read| read.start >= start)
                        {
                            read.references.pop();
                        }
                        (text[start..at - 1].to_string(), Some(sheet), start)
                    }
                    _ => match sheet.split_once(':') {
                        Some((first, last)) => (first.to_string(), Some(last.to_string()), at),
                        None => (sheet, None, at),
                    },
                };
                let first = at + name.len() + 1;
                at = first + cells(&text[first..]);
                before = Before::Other;
                if !external {
                    read.references.push(Written {
                        sheet: Some(sheet),
                        last_sheet,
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
                    last_sheet: None,
                    start: at,
                    cells: at,
                    end: at + length,
                });
            }
            // A sheet can be called as a cell is, as in `Q1:Q4!$A$1`, but holds no `$` there.
            before = match name.contains('$') {
                true => Before::Other,
                false => Before::Word(at),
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

/// Whether a name that is no formula here reads several sheets or areas at once, as
/// `Sheet1:Sheet3!$A$1` and `Sheet1!$A$1,Sheet1!$C$1` do. One that cannot be read for sure counts.
pub(crate) fn reads_several_at_once(formula: &str) -> bool {
    NameText::read(formula).is_none_or(|name| {
        let of_a_sheet = name.references.iter().filter(|read| read.sheet.is_some());
        !name.lost && of_a_sheet.count() > 1
    })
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
        let starts_a_name = match c.is_ascii() {
            true => c.is_ascii_alphabetic() || matches!(c, '_' | '\\'),
            false => is_in_word(c),
        };
        let is_name =
            starts_a_name && !is_cell && !is_line && !rest[length..].starts_with(['(', '!', '[']);
        if is_name {
            return true;
        }
        at += length;
    }
    false
}

/// The functions that a text calls, by the name it has for them. `None` when it leaves something
/// open, as they are not known for sure then.
pub(crate) fn called_functions(formula: &str) -> Option<Vec<&str>> {
    let mut called = Vec::new();
    let mut at = 0;
    while let Some(c) = formula[at..].chars().next() {
        let rest = &formula[at..];
        let name = word(rest);
        let length = match c {
            '"' | '\'' => quoted(rest, c)?,
            '[' => bracketed(rest)?,
            _ => name.len().max(c.len_utf8()),
        };
        if !name.is_empty() && rest[name.len()..].starts_with('(') {
            called.push(name);
        }
        at += length;
    }
    Some(called)
}

fn names_sheet(reference: &Written, sheet: &str) -> bool {
    let named = reference.sheet.as_ref();
    named.is_some_and(|named| named.to_uppercase() == sheet.to_uppercase())
}

/// The formula of a rule or a validation, or of a name that does not parse, once a sheet is
/// called `new`, `None` when it stays as it is.
pub fn with_sheet_renamed(formula: &str, old: &str, new: &str) -> Option<String> {
    with_sheet_renamed_among(formula, old, new, &[])
}

/// As [with_sheet_renamed], also at either end of a reference over several sheets, for a formula
/// of a workbook with `sheets`.
pub(crate) fn with_sheet_renamed_among(
    formula: &str,
    old: &str,
    new: &str,
    sheets: &[String],
) -> Option<String> {
    let old = old.to_uppercase();
    let new_name = |sheet: &str| (sheet.to_uppercase() == old).then_some(new);
    let is_sheet = |name: &str| is_listed(name, sheets);
    match with_sheets_renamed_among(formula, new_name, is_sheet)? {
        Cow::Owned(renamed) => Some(renamed),
        Cow::Borrowed(_) => None,
    }
}

fn is_listed(name: &str, sheets: &[String]) -> bool {
    let name = name.to_uppercase();
    sheets.iter().any(|sheet| sheet.to_uppercase() == name)
}

/// The formula once every sheet `new_name` gives a name for has it, all at once, so two sheets
/// can swap theirs. Borrowed when it stays as it is, `None` when it cannot be read for sure, as
/// one that names them in a reference over several sheets.
pub fn with_sheets_renamed<'f, 'n>(
    formula: &'f str,
    new_name: impl Fn(&str) -> Option<&'n str>,
) -> Option<Cow<'f, str>> {
    with_sheets_renamed_among(formula, new_name, |_| false)
}

/// As [with_sheets_renamed], also at the ends of the references over several sheets. `is_sheet`
/// tells them from a range as `total:Sheet2!A1`, which starts at the cell of a name.
pub fn with_sheets_renamed_among<'f, 'n>(
    formula: &'f str,
    new_name: impl Fn(&str) -> Option<&'n str>,
    is_sheet: impl Fn(&str) -> bool,
) -> Option<Cow<'f, str>> {
    let mut renamed = String::new();
    let mut copied = 0;
    for reference in NameText::read_with_several_sheets(formula)?.references {
        let Some(sheet) = reference.sheet.as_deref() else {
            continue;
        };
        let new = match reference.last_sheet.as_deref() {
            None => new_name(sheet).map(quote_name),
            Some(last) => match (new_name(sheet), new_name(last)) {
                (None, None) => None,
                _ if !is_sheet(sheet) => return None,
                (new_first, new_last) => Some(quote_sheets(
                    new_first.unwrap_or(sheet),
                    new_last.unwrap_or(last),
                )),
            },
        };
        let Some(new) = new else {
            continue;
        };
        renamed.push_str(&formula[copied..reference.start]);
        renamed.push_str(&new);
        renamed.push('!');
        copied = reference.cells;
    }
    if copied == 0 {
        return Some(Cow::Borrowed(formula));
    }
    renamed.push_str(&formula[copied..]);
    Some(Cow::Owned(renamed))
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
        // The sheet goes with what followed it: `Sheet1!#REF!`, `Sheet1!Total`, `Sheet1!Sales[Qty]`.
        // A word before a `!` is the next reference instead.
        let after = &formula[reference.end..];
        let name = word(after).len();
        // A short name of a table, as `Tax`, was read as cells.
        let is_named = reference.end + name > reference.cells;
        let columns = match is_named && after[name..].starts_with('[') {
            true => bracketed(&after[name..])?,
            false => 0,
        };
        // In `Sheet1!Sales[1]Sheet1!A1` the brackets are of the next reference, and tell that it
        // reads another workbook.
        let is_of_next =
            after[name + columns..].starts_with(|c| matches!(c, '\'' | '!') || is_in_word(c));
        copied = reference.end
            + match after.starts_with(LOST) {
                true => LOST.len(),
                false if after[name..].starts_with('!') => 0,
                false if is_of_next => name,
                false => name + columns,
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
    fn two_sheets_swap_their_names_at_once() {
        let swapped = |sheet: &str| match sheet {
            "Data" => Some("My sheet"),
            "My sheet" => Some("Data"),
            _ => None,
        };
        let renamed = with_sheets_renamed("Data!A1+'My sheet'!B2+Other!C3", swapped);
        assert_eq!(renamed.as_deref(), Some("'My sheet'!A1+Data!B2+Other!C3"));
        assert!(matches!(
            with_sheets_renamed("Other!A1", swapped),
            Some(Cow::Borrowed("Other!A1"))
        ));
        assert_eq!(with_sheets_renamed("Data:Other!A1", swapped), None);
    }

    #[test]
    fn the_ends_of_a_reference_over_several_sheets_take_their_new_names() {
        let sheets = ["Main", "Costs", "Q1", "Q4", "It's"].map(str::to_string);
        for (before, old, new, after) in [
            (
                "SUM(Main:Costs!$A$1)*2",
                "main",
                "Fresh",
                "SUM(Fresh:Costs!$A$1)*2",
            ),
            (
                "Main:Costs!$A:$B",
                "Costs",
                "Fresh one",
                "'Main:Fresh one'!$A:$B",
            ),
            ("'Main:It''s'!A1", "It's", "Fresh", "Main:Fresh!A1"),
            ("Q1:Q4!$A$1", "Q4", "Q5", "'Q1:Q5'!$A$1"),
            ("$A$1+Q1:Costs!B1", "Q1", "Fresh", "$A$1+Fresh:Costs!B1"),
            (
                "Main!A1,Main:Costs!A1,Costs!A1",
                "Costs",
                "Fresh",
                "Main!A1,Main:Fresh!A1,Fresh!A1",
            ),
            ("Main:Main!A1", "Main", "Fresh", "Fresh:Fresh!A1"),
        ] {
            let renamed = with_sheet_renamed_among(before, old, new, &sheets);
            assert_eq!(renamed.as_deref(), Some(after), "{before}");
        }
        for stays in [
            // The name `total` is the start of a range, and the next three are not read for sure.
            "total:Costs!A1",
            "Main!total:Costs!A1",
            "[1]Main:Costs!A1",
            "Main:'Costs'!A1",
            "Main:Q4!A1",
            "\"Main:Costs!A1\"",
        ] {
            let renamed = with_sheet_renamed_among(stays, "Costs", "Fresh", &sheets);
            assert_eq!(renamed, None, "{stays}");
        }
    }

    #[test]
    fn a_name_without_quotes_takes_the_symbols_beside_it() {
        for name in ["Data😀", "Cafe\u{301}", "Año👩\u{200D}💻2", "a€b"] {
            let renamed = with_sheet_renamed(&format!("SUM({name}!$A$1)*2"), name, "New");
            assert_eq!(renamed.as_deref(), Some("SUM(New!$A$1)*2"), "{name}");
        }
        let to_new = |sheet: &str| (sheet == "Data").then_some("New");
        for other in [
            "Data😀!$A$1",
            "Sales📈Data!A1",
            "Data\u{301}!A1",
            "€Data!A1",
        ] {
            let read = with_sheets_renamed(other, to_new);
            assert!(matches!(read, Some(Cow::Borrowed(_))), "{other}");
            assert_eq!(with_sheet_lost(other, "Data"), None, "{other}");
        }
        let quoted = with_sheets_renamed("1+\u{A0}'Data'!A1", to_new);
        assert_eq!(quoted.as_deref(), Some("1+\u{A0}New!A1"));
    }

    #[test]
    fn no_error_is_read_as_a_sheet() {
        let to_new = |_: &str| Some("New");
        let of_languages = errors_of_every_language().flat_map(Errors::texts);
        for error in of_languages.chain(["#FIELD!", "#BLOCKED!"]) {
            let text = format!("IF(Data!$A$1,{error},{error}/Data!B2)");
            let expected = format!("IF(New!$A$1,{error},{error}/New!B2)");
            let renamed = with_sheets_renamed(&text, to_new);
            assert_eq!(renamed.as_deref(), Some(expected.as_str()), "{error}");
        }
        for (text, expected) in [
            ("#REF!A1+Data!A1", "#REF!A1+New!A1"),
            ("#REF!$A$1:$B$2+Data!A1", "#REF!$A$1:$B$2+New!A1"),
            ("Data!A1#/Data!B1", "New!A1#/New!B1"),
        ] {
            let renamed = with_sheets_renamed(text, to_new);
            assert_eq!(renamed.as_deref(), Some(expected));
        }
        assert_eq!(with_sheet_lost("#VALUE!+1", "Value"), None);
        assert!(NameText::read("#REF!A1").unwrap().references.is_empty());
        assert!(reads_lost_cells("#REF!A1"));
        assert!(!reads_lost_cells("#VALUE!"));
    }

    #[test]
    fn a_name_without_a_clear_edge_is_not_read() {
        for text in [
            "My\u{A0}Data!A1",
            "\u{200B}Data!A1",
            "Data\u{FEFF}!$A$1",
            "Data !$A$1",
            "A~Data!A1",
            "Excel|Data!A1",
        ] {
            assert_eq!(with_sheets_renamed(text, |_| None), None, "{text}");
        }
        let external = with_sheets_renamed("[1]!Total+Data!A1", |_| Some("New"));
        assert_eq!(external.as_deref(), Some("[1]!Total+New!A1"));
    }

    #[test]
    fn the_functions_a_text_calls_are_found() {
        for (text, called) in [
            (
                "SUM(D1:D2 D2:D3)+_xll.MY.ADDIN(1)",
                vec!["SUM", "_xll.MY.ADDIN"],
            ),
            ("'My (Sheet'!A1+(B1)+\"F(1)\"", vec![]),
            ("Book.xlam!Mine(Año(2))", vec!["Mine", "Año"]),
            ("Sales[Net (total)]+ABS(1)", vec!["ABS"]),
            ("", vec![]),
        ] {
            assert_eq!(called_functions(text), Some(called), "{text}");
        }
        for open in ["SUM(\"A1)", "SUM('My Sheet!A1)", "SUM(Sales[Net)"] {
            assert_eq!(called_functions(open), None, "{open}");
        }
    }

    #[test]
    fn a_name_reads_another_workbook_only_through_a_link() {
        for link in [
            "[1]Sheet1!$A$1",
            "'[1]My Sheet'!$A$1",
            "'[12]It''s'!$A$1:$B$2",
            "[1]!Rate",
            "SUM(Sales[Qty],[1]Jan:Mar!$A$1)",
            "\"a\"&[1]Sheet1!$A$1",
            "[1]😀Data!$A$1",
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
    fn a_name_of_several_sheets_or_areas_is_told_from_one_that_is_broken() {
        for several in [
            "Sheet1:Sheet3!$A$1",
            "'Sheet1:My Sheet'!$A$1:$B$2",
            "Q1:Q4!$A$1",
            "SUM(Jan:Dec!$A$1)*2",
            "Sheet1!$A$1,Sheet1!$C$1:$C$2",
            "Sheet1!$A$1:$B$2 Sheet1!$B$1:$C$2",
            "INDEX((Sheet1!$A$1,Sheet2!$A$1),1,1,2)",
        ] {
            assert!(reads_several_at_once(several), "{several}");
        }
        for other in [
            "SUM(Sheet1!$A$1",
            "'My Sheet'!$A$1:$B$2",
            "$A$1*2",
            "nothing+1",
            "Sheet1!#REF!,Sheet1!$C$1",
            "#REF!,Sheet1!$C$1,Sheet1!$D$1",
            "",
        ] {
            assert!(!reads_several_at_once(other), "{other}");
        }
    }

    #[test]
    fn a_name_that_may_read_another_is_told_from_one_that_reads_cells() {
        for reads in [
            "Rate",
            "Rate*2",
            "SUM(Sheet1!$A$1,Tax)",
            "'My Sheet'!Rate",
            "😀Rate",
            "Data😀!Rate",
        ] {
            assert!(may_read_a_name(reads), "{reads}");
        }
        for own in [
            "Sheet1!$A$1",
            "Sheet1!A1*2",
            "'My Sheet'!$A:$B",
            "Sheet1!A:B",
            "Data😀!$A$1",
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
            ("SUM(Data!Sales[[#All],[Qty]])*2", "SUM(#REF!)*2"),
            ("SUM(Data!Tax[Qty])", "SUM(#REF!)"),
            ("Data!A1[1]Data!A1", "#REF![1]Data!A1"),
            ("Data![1]Data!A1", "#REF![1]Data!A1"),
            ("Data!Sales[1]Data!A1", "#REF![1]Data!A1"),
            ("Data!Sales[1]'Data'!A1", "#REF![1]'Data'!A1"),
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

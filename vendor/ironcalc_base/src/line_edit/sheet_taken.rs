//! What a sheet that is deleted or moved leaves of the references in a formula.

use std::{collections::HashMap, slice};

use super::name_text::{bracketed, is_in_word, word, NameText, LOST};
use crate::expressions::utils::{quote_name, quote_sheets};

/// A sheet that is deleted, or moved among the others.
#[derive(Clone, Debug)]
pub struct SheetTaken<'a> {
    // All of them by name, in their order before.
    sheets: &'a [String],
    by_name: HashMap<&'a str, usize>,
    // By the name in upper case, which two sheets of a file can share: the first has it.
    places: HashMap<String, usize>,
    sheet: usize,
    // In upper case.
    name: String,
    // `None` for a deletion.
    to: Option<usize>,
}

/// What is left of a reference over several sheets.
#[derive(Debug, PartialEq)]
pub(crate) enum EndsLeft<'a> {
    Several(&'a str, &'a str),
    One(&'a str),
    Nothing,
}

impl<'a> SheetTaken<'a> {
    pub fn deleted(sheets: &'a [String], sheet: usize) -> SheetTaken<'a> {
        SheetTaken::new(sheets, sheet, None)
    }

    pub fn moved(sheets: &'a [String], sheet: usize, to: usize) -> SheetTaken<'a> {
        SheetTaken::new(sheets, sheet, Some(to))
    }

    fn new(sheets: &'a [String], sheet: usize, to: Option<usize>) -> SheetTaken<'a> {
        let mut places = HashMap::with_capacity(sheets.len());
        for (place, name) in sheets.iter().enumerate() {
            places.entry(name.to_uppercase()).or_insert(place);
        }
        SheetTaken {
            sheets,
            by_name: sheets.iter().map(String::as_str).zip(0..).collect(),
            places,
            sheet,
            name: sheets
                .get(sheet)
                .map_or_else(String::new, |name| name.to_uppercase()),
            to,
        }
    }

    pub fn is_deletion(&self) -> bool {
        self.to.is_none()
    }

    /// The names of all of them before.
    pub fn sheet_names(&self) -> impl Iterator<Item = &'a str> {
        self.sheets.iter().map(String::as_str)
    }

    /// Its name before, as it is spelled.
    pub fn sheet_name(&self) -> &'a str {
        self.sheets.get(self.sheet).map_or("", String::as_str)
    }

    // As the parser finds a sheet: the one spelled so, else the first in any case.
    fn place(&self, name: &str) -> Option<usize> {
        let exact = self.by_name.get(name);
        exact
            .or_else(|| self.places.get(&name.to_uppercase()))
            .copied()
    }

    // Asked of every reference, so it makes no copy of the name of another sheet.
    pub(crate) fn is_named(&self, name: &str) -> bool {
        name.chars()
            .flat_map(char::to_uppercase)
            .eq(self.name.chars())
            && self.place(name) == Some(self.sheet)
    }

    // Whether the sheet leaves the span it ends, whose other end is at `other`.
    fn leaves(&self, other: usize) -> bool {
        self.to.is_none_or(|to| {
            let other_without_it = other - usize::from(self.sheet < other);
            (self.sheet < other) != (to <= other_without_it)
        })
    }

    /// The ends of a reference from the sheet `first` to `last`, `None` when they stay. As in
    /// Excel, the next sheet inside takes the place of one that is deleted or that goes past the
    /// other end.
    pub(crate) fn ends_left(&self, first: &str, last: &str) -> Option<EndsLeft<'a>> {
        if !self.is_named(first) && !self.is_named(last) {
            return None;
        }
        let (first, last) = (self.place(first)?, self.place(last)?);
        if first == last {
            return self.is_deletion().then_some(EndsLeft::Nothing);
        }
        let other = if first == self.sheet { last } else { first };
        if !self.leaves(other) {
            return None;
        }
        let inside = if self.sheet < other {
            self.sheet + 1
        } else {
            self.sheet - 1
        };
        let name = |place: usize| self.sheets.get(place).map(String::as_str);
        Some(if inside == other {
            EndsLeft::One(name(other)?)
        } else if first == self.sheet {
            EndsLeft::Several(name(inside)?, name(last)?)
        } else {
            EndsLeft::Several(name(first)?, name(inside)?)
        })
    }

    /// The formula of a name, a rule or a validation once the sheet is taken, `None` when it
    /// stays as it is or cannot be read for sure.
    pub fn in_formula(&self, formula: &str) -> Option<String> {
        let mut left = String::new();
        let mut copied = 0;
        for reference in NameText::read_with_several_sheets(formula)?.references {
            let Some(sheet) = reference.sheet.as_deref() else {
                continue;
            };
            let sheets = match reference.last_sheet.as_deref() {
                None if self.is_deletion() && self.is_named(sheet) => None,
                None => continue,
                Some(last) => match self.ends_left(sheet, last) {
                    Some(EndsLeft::Several(first, last)) => Some(quote_sheets(first, last)),
                    Some(EndsLeft::One(sheet)) => Some(quote_name(sheet)),
                    Some(EndsLeft::Nothing) => None,
                    // A range as `total:Sheet2!A1`, which starts at the cell of a name.
                    None if self.is_deletion() && (self.is_named(sheet) || self.is_named(last)) => {
                        return None;
                    }
                    None => continue,
                },
            };
            // What goes with a lost sheet may reach into the next reference: `One!One:Two!A1`.
            left.push_str(formula.get(copied..reference.start)?);
            copied = match sheets {
                Some(sheets) => {
                    left.push_str(&sheets);
                    left.push('!');
                    reference.cells
                }
                None => {
                    left.push_str(LOST);
                    end_of_lost(formula, reference.cells, reference.end)?
                }
            };
        }
        if copied == 0 {
            return None;
        }
        left.push_str(&formula[copied..]);
        Some(left)
    }
}

/// The first and the last sheet of each reference over several in a formula, `None` when it cannot
/// be read for sure.
pub fn ends_over_several_sheets(formula: &str) -> Option<Vec<(String, String)>> {
    let references = NameText::read_with_several_sheets(formula)?.references;
    let ends = references
        .into_iter()
        .filter_map(|read| read.sheet.zip(read.last_sheet));
    Some(ends.collect())
}

/// The formula of a name, a rule or a validation once `sheet` is deleted, `None` when it does
/// not name it or what is left of a reference over several sheets is not known.
pub fn with_sheet_lost(formula: &str, sheet: &str) -> Option<String> {
    SheetTaken::deleted(slice::from_ref(&sheet.to_string()), 0).in_formula(formula)
}

// Where a reference to a lost sheet ends, whose cells go from `cells` to `end`. The sheet goes
// with what followed it: `Sheet1!#REF!`, `Sheet1!Total`, `Sheet1!Sales[Qty]`. A word before a `!`
// is the next reference instead.
fn end_of_lost(formula: &str, cells: usize, end: usize) -> Option<usize> {
    let after = &formula[end..];
    let name = word(after).len();
    // A short name of a table, as `Tax`, was read as cells.
    let is_named = end + name > cells;
    let columns = match is_named && after[name..].starts_with('[') {
        true => bracketed(&after[name..])?,
        false => 0,
    };
    // In `Sheet1!Sales[1]Sheet1!A1` the brackets are of the next reference, and tell that it
    // reads another workbook.
    let is_of_next =
        after[name + columns..].starts_with(|c| matches!(c, '\'' | '!') || is_in_word(c));
    Some(
        end + match after.starts_with(LOST) {
            true => LOST.len(),
            false if after[name..].starts_with('!') => 0,
            false if is_of_next => name,
            false => name + columns,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheets() -> Vec<String> {
        ["One", "Two", "My Sheet", "Four", "Q1"]
            .map(str::to_string)
            .to_vec()
    }

    #[test]
    fn the_next_sheet_inside_takes_the_place_of_an_end_that_is_deleted() {
        let sheets = sheets();
        for (sheet, before, after) in [
            (0, "SUM(One:Four!$A$1)*2", Some("SUM(Two:Four!$A$1)*2")),
            (3, "one:four!$A:$B", Some("'One:My Sheet'!$A:$B")),
            (2, "'One:My Sheet'!A1", Some("One:Two!A1")),
            (0, "One:Two!A1", Some("Two!A1")),
            (3, "'My Sheet:Four'!A1", Some("'My Sheet'!A1")),
            // From a later sheet to an earlier one, as another program may write it.
            (3, "Four:One!A1", Some("'My Sheet:One'!A1")),
            (1, "Two:Two!A1*2", Some("#REF!*2")),
            (1, "Two!A1+One:Two!B2", Some("#REF!+One!B2")),
            (1, "Two!A1+One:Four!B2", Some("#REF!+One:Four!B2")),
            (4, "One:Four!A1", None),
            (1, "Two!A1+total:Two!A1", None),
            (1, "\"One:Two!A1\"", None),
            (1, "[1]One:Two!A1", None),
        ] {
            let left = SheetTaken::deleted(&sheets, sheet).in_formula(before);
            assert_eq!(left.as_deref(), after, "{before} without {sheet}");
        }
    }

    #[test]
    fn a_sheet_is_found_by_its_name_in_any_case() {
        let sheets = ["Straße", "Año", "Last"].map(str::to_string);
        for (before, after) in [
            ("'STRASSE:Last'!A1", Some("Año:Last!A1")),
            ("straße:last!A1", Some("Año:Last!A1")),
            ("Stra:Last!A1", None),
            ("AÑO:Last!A1", None),
        ] {
            let left = SheetTaken::deleted(&sheets, 0).in_formula(before);
            assert_eq!(left.as_deref(), after, "{before}");
        }
    }

    #[test]
    fn of_two_names_alike_in_upper_case_the_one_spelled_so_is_meant() {
        let sheets = ["Straße", "STRASSE", "Last"].map(str::to_string);
        for (sheet, before, after) in [
            (0, "Straße:Last!A1", Some("STRASSE:Last!A1")),
            (0, "STRASSE:Last!A1", None),
            (0, "strasse:Last!A1", Some("STRASSE:Last!A1")),
            (1, "STRASSE:Last!A1", Some("Last!A1")),
            (1, "Straße:Last!A1", None),
            (1, "strasse:Last!A1", None),
            (1, "STRASSE!A1", Some("#REF!")),
            (1, "Straße!A1", None),
        ] {
            let left = SheetTaken::deleted(&sheets, sheet).in_formula(before);
            assert_eq!(left.as_deref(), after, "{before} without {sheet}");
        }
    }

    #[test]
    fn an_end_that_moves_past_the_other_gives_way_as_one_that_is_deleted() {
        let sheets = sheets();
        for (sheet, to, before, after) in [
            (3, 0, "One:Four!A1", Some("'One:My Sheet'!A1")),
            (0, 3, "One:Four!A1+One!A1", Some("Two:Four!A1+One!A1")),
            (0, 4, "One:Four!A1", Some("Two:Four!A1")),
            (1, 0, "One:Two!A1", Some("One!A1")),
            (0, 1, "One:Two!A1", Some("Two!A1")),
            (3, 0, "Four:One!A1", Some("'My Sheet:One'!A1")),
            (3, 1, "One:Four!A1", None),
            (3, 4, "One:Four!A1", None),
            (0, 2, "One:Four!A1", None),
            (1, 4, "One:Four!A1", None),
            (4, 1, "One:Four!A1", None),
            (1, 0, "Two:Two!A1", None),
            (1, 0, "total:Two!A1", None),
        ] {
            let left = SheetTaken::moved(&sheets, sheet, to).in_formula(before);
            assert_eq!(left.as_deref(), after, "{before}, {sheet} to {to}");
        }
    }
}

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;

use gpui_kit::SharedString;
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, GoToTarget, parse_go_to};

use super::Found;
use super::scan::{Cancelled, checkpoint};

// One line of the Find All list, read off the UI thread so drawing it reads memory only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResultRow {
    pub found: Found,
    pub name: Option<SharedString>,
    pub value: SharedString,
    // Only for a cell that holds a formula.
    pub formula: Option<SharedString>,
}

// Excel's Cell column: the address with both parts absolute, as `$B$4`.
pub fn absolute(pos: CellPos) -> String {
    let plain = pos.to_string();
    let digits = plain
        .find(|c: char| c.is_ascii_digit())
        .unwrap_or(plain.len());
    format!("${}${}", &plain[..digits], &plain[digits..])
}

// Names that point at a single cell, by that cell; the first one listed wins.
fn cell_names(workbook: &Workbook) -> HashMap<Found, SharedString> {
    let sheets = workbook.sheets();
    let mut names = HashMap::new();
    for defined in workbook.defined_names() {
        let target = parse_go_to(defined.refers_to.trim_start_matches('='));
        let Some(GoToTarget::Cells {
            sheet: Some(sheet),
            range,
        }) = target
        else {
            continue;
        };
        let Some(info) = sheets.iter().find(|info| info.name == sheet) else {
            continue;
        };
        if range.start == range.end {
            let found = Found {
                sheet: info.id,
                pos: range.start,
            };
            names
                .entry(found)
                .or_insert_with(|| SharedString::from(defined.name));
        }
    }
    names
}

pub fn result_rows(
    workbook: &Workbook,
    matches: &[Found],
    cancel: &AtomicBool,
) -> Result<Vec<ResultRow>, Cancelled> {
    let names = cell_names(workbook);
    let mut rows = Vec::with_capacity(matches.len());
    for (index, &found) in matches.iter().enumerate() {
        checkpoint(index, cancel)?;
        let input = workbook.input(found.sheet, found.pos);
        rows.push(ResultRow {
            found,
            name: names.get(&found).cloned(),
            value: workbook.cell(found.sheet, found.pos).text.into(),
            formula: input.starts_with('=').then(|| input.into()),
        });
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use zenkai_engine::{Engine, Workbook};
    use zenkai_types::{CellPos, SheetId};

    use super::{absolute, result_rows};
    use crate::find::Found;

    #[test]
    fn a_row_holds_the_shown_value_the_formula_and_an_absolute_address() {
        let mut book = Workbook::new_empty().unwrap();
        let rows = vec![vec!["North".to_string(), "=1+2".to_string()]];
        book.set_inputs(SheetId(0), CellPos::default(), &rows)
            .unwrap();
        let at = |a1: &str| Found {
            sheet: SheetId(0),
            pos: CellPos::parse_a1(a1).unwrap(),
        };
        let found = result_rows(&book, &[at("A1"), at("B1")], &AtomicBool::new(false)).unwrap();
        assert_eq!(found[0].value.as_ref(), "North");
        assert_eq!(found[0].formula, None);
        assert_eq!(found[1].value.as_ref(), "3");
        assert_eq!(found[1].formula.as_ref().map(|f| f.as_ref()), Some("=1+2"));
        assert_eq!(absolute(CellPos::parse_a1("AB12").unwrap()), "$AB$12");
    }

    #[test]
    fn a_raised_cancel_stops_the_rows() {
        let book = Workbook::new_empty().unwrap();
        let found = Found {
            sheet: SheetId(0),
            pos: CellPos::default(),
        };
        assert!(result_rows(&book, &[found], &AtomicBool::new(true)).is_err());
    }
}

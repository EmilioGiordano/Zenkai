use std::collections::HashMap;
use std::sync::atomic::AtomicBool;

use gpui_kit::SharedString;
use zenkai_engine::find::{Cancelled, checkpoint};
use zenkai_engine::{Engine, Workbook, with_large_stack};
use zenkai_types::{CellPos, DefinedName, GoToTarget, SheetId, SheetInfo, parse_go_to};

use super::{Found, MAX_MATCHES};

// A row shows this many characters of a value or formula at most: a cell can hold 32,767, and
// 100,000 such rows kept whole would take gigabytes.
const SHOWN_CHARS: usize = 256;

// The list holds at most a value and a formula of SHOWN_CHARS characters, four bytes each, for
// MAX_MATCHES rows: that stays under 256 MiB. Raising either constant must revisit this bound.
const _: () = assert!(MAX_MATCHES * 2 * SHOWN_CHARS * 4 <= 256 * 1024 * 1024);

// One line of the Find All list, read off the UI thread so drawing it reads memory only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResultRow {
    pub found: Found,
    pub sheet: SharedString,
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

// The text as a row shows it, cut with an ellipsis past `SHOWN_CHARS`.
fn shown(text: &str) -> SharedString {
    match text.char_indices().nth(SHOWN_CHARS) {
        None => SharedString::from(text.to_string()),
        Some((cut, _)) => {
            let kept = text[..cut]
                .char_indices()
                .nth(SHOWN_CHARS - 1)
                .map_or(cut, |(at, _)| at);
            SharedString::from(format!("{}…", &text[..kept]))
        }
    }
}

// Names that point at a single cell, by that cell; the first one listed wins. `sheets` is keyed
// by lowercase name, because Excel sheet names are case-insensitive.
fn cell_names(
    defined: Vec<DefinedName>,
    sheets: &HashMap<String, SheetId>,
    cancel: &AtomicBool,
) -> Result<HashMap<Found, SharedString>, Cancelled> {
    let mut names = HashMap::new();
    for (index, defined) in defined.into_iter().enumerate() {
        checkpoint(index, cancel)?;
        let target = parse_go_to(defined.refers_to.trim_start_matches('='));
        let Some(GoToTarget::Cells {
            sheet: Some(sheet),
            range,
        }) = target
        else {
            continue;
        };
        let Some(&sheet) = sheets.get(&sheet.to_lowercase()) else {
            continue;
        };
        if range.start == range.end {
            let found = Found {
                sheet,
                pos: range.start,
            };
            names
                .entry(found)
                .or_insert_with(|| SharedString::from(defined.name));
        }
    }
    Ok(names)
}

pub fn result_rows(
    workbook: &Workbook,
    matches: &[Found],
    cancel: &AtomicBool,
) -> Result<Vec<ResultRow>, Cancelled> {
    with_large_stack(|| read_rows(workbook, matches, cancel))
}

fn read_rows(
    workbook: &Workbook,
    matches: &[Found],
    cancel: &AtomicBool,
) -> Result<Vec<ResultRow>, Cancelled> {
    let infos: Vec<SheetInfo> = workbook.sheets();
    let ids: HashMap<String, SheetId> = infos
        .iter()
        .map(|info| (info.name.to_lowercase(), info.id))
        .collect();
    let sheet_names: HashMap<SheetId, SharedString> = infos
        .iter()
        .map(|info| (info.id, SharedString::from(info.name.clone())))
        .collect();
    let names = cell_names(workbook.defined_names(), &ids, cancel)?;
    let mut rows = Vec::with_capacity(matches.len());
    for (index, &found) in matches.iter().enumerate() {
        checkpoint(index, cancel)?;
        // The engine hands back whole strings; only the cut copy outlives this row.
        let input = workbook.input(found.sheet, found.pos);
        rows.push(ResultRow {
            found,
            sheet: sheet_names.get(&found.sheet).cloned().unwrap_or_default(),
            name: names.get(&found).cloned(),
            value: shown(&workbook.cell(found.sheet, found.pos).text),
            formula: input.starts_with('=').then(|| shown(&input)),
        });
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::atomic::AtomicBool;

    use zenkai_engine::{Engine, Workbook};
    use zenkai_types::{CellPos, DefinedName, SheetId};

    use super::{SHOWN_CHARS, absolute, cell_names, result_rows};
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
        assert_eq!(found[0].sheet.as_ref(), book.sheets()[0].name);
        assert_eq!(found[1].value.as_ref(), "3");
        assert_eq!(found[1].formula.as_ref().map(|f| f.as_ref()), Some("=1+2"));
        assert_eq!(absolute(CellPos::parse_a1("AB12").unwrap()), "$AB$12");
    }

    #[test]
    fn a_long_value_is_kept_cut_with_an_ellipsis() {
        let mut book = Workbook::new_empty().unwrap();
        let long = "ñ".repeat(32_767);
        let formula = format!("=\"{}\"", "a".repeat(1_000));
        let rows = vec![vec![long, formula]];
        book.set_inputs(SheetId(0), CellPos::default(), &rows)
            .unwrap();
        let at = |a1: &str| Found {
            sheet: SheetId(0),
            pos: CellPos::parse_a1(a1).unwrap(),
        };
        let found = result_rows(&book, &[at("A1"), at("B1")], &AtomicBool::new(false)).unwrap();
        assert_eq!(found[0].value.chars().count(), SHOWN_CHARS);
        assert!(found[0].value.ends_with('…'));
        let formula = found[1].formula.as_ref().unwrap();
        assert_eq!(formula.chars().count(), SHOWN_CHARS);
        assert!(formula.starts_with("=\"aaa"));
    }

    #[test]
    fn a_name_finds_its_sheet_whatever_the_case() {
        let sheets = HashMap::from([("sheet2".to_string(), SheetId(1))]);
        let defined = vec![DefinedName {
            name: "Local".to_string(),
            scope: None,
            refers_to: "='SHEET2'!$A$1".to_string(),
        }];
        let names = cell_names(defined, &sheets, &AtomicBool::new(false)).unwrap();
        let found = Found {
            sheet: SheetId(1),
            pos: CellPos::parse_a1("A1").unwrap(),
        };
        assert_eq!(names.get(&found).map(|name| name.as_ref()), Some("Local"));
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

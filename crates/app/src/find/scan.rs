use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};

use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, RowIdx, SheetId};

use super::{Direction, Found, LookIn, MAX_MATCHES, Matches, Search, SearchOrder};

const CHECK_EVERY: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cancelled;

pub(super) fn checkpoint(index: usize, cancel: &AtomicBool) -> Result<(), Cancelled> {
    if index.is_multiple_of(CHECK_EVERY) && cancel.load(Ordering::Relaxed) {
        Err(Cancelled)
    } else {
        Ok(())
    }
}

// Rows the user hid or a filter hides: a Values search skips them, a Formulas search does not.
fn hidden_rows(workbook: &Workbook, sheet: SheetId) -> HashSet<RowIdx> {
    workbook
        .sizes(sheet)
        .rows
        .into_iter()
        .filter(|(_, height)| *height <= 0.0)
        .map(|(row, _)| row)
        .collect()
}

// Every cell of the sheet holding something, by row, with the text `look_in` compares. The
// cost follows the filled cells, never the area up to the sheet's end.
pub(super) fn each_cell(
    workbook: &Workbook,
    sheet: SheetId,
    look_in: LookIn,
    cancel: &AtomicBool,
    mut visit: impl FnMut(CellPos, &str),
) -> Result<(), Cancelled> {
    match look_in {
        LookIn::Formulas => {
            for (index, pos) in workbook.filled_cells(sheet).into_iter().enumerate() {
                checkpoint(index, cancel)?;
                visit(pos, &workbook.input(sheet, pos));
            }
        }
        LookIn::Values => {
            let shown = match workbook.shown_cells(sheet) {
                Ok(shown) => shown,
                Err(error) => {
                    tracing::debug!(%error, "a sheet that is gone has nothing to search");
                    return Ok(());
                }
            };
            let hidden = hidden_rows(workbook, sheet);
            for (index, (pos, text)) in shown.cells.iter().enumerate() {
                checkpoint(index, cancel)?;
                if !hidden.contains(&pos.row) {
                    visit(*pos, text);
                }
            }
        }
    }
    Ok(())
}

// The matches in the order Find Next visits them: sheet by sheet in tab order, then by rows or
// by columns. Stops one past `MAX_MATCHES`, so a full list is told from a cut one.
pub fn search(
    workbook: &Workbook,
    search: &Search,
    cancel: &AtomicBool,
) -> Result<Matches, Cancelled> {
    let mut found = Vec::new();
    for &sheet in search.scope.sheets() {
        let mut on_sheet = Vec::new();
        each_cell(workbook, sheet, search.look_in, cancel, |pos, text| {
            if search.scope.covers(pos) && search.matcher.finds(text) {
                on_sheet.push(pos);
            }
        })?;
        if search.order == SearchOrder::ByColumns {
            on_sheet.sort_unstable_by_key(|pos| SearchOrder::ByColumns.key(*pos));
        }
        found.extend(on_sheet.into_iter().map(|pos| Found { sheet, pos }));
        if found.len() > MAX_MATCHES {
            break;
        }
    }
    let more = found.len() > MAX_MATCHES;
    found.truncate(MAX_MATCHES);
    Ok(Matches { found, more })
}

// The index of the first match after `from` (or before it, going back), wrapping around.
// `matches` must be in the order `search` gives, with `sheets` the scope's tab order.
pub fn next_index(
    matches: &[Found],
    sheets: &[SheetId],
    order: SearchOrder,
    from: Found,
    direction: Direction,
) -> Option<usize> {
    let last = matches.len().checked_sub(1)?;
    let key = |found: &Found| {
        (
            sheets.iter().position(|sheet| *sheet == found.sheet),
            order.key(found.pos),
        )
    };
    let from_key = key(&from);
    if from_key.0.is_none() {
        return Some(match direction {
            Direction::Next => 0,
            Direction::Previous => last,
        });
    }
    Some(match direction {
        Direction::Next => {
            let after = matches.partition_point(|found| key(found) <= from_key);
            if after > last { 0 } else { after }
        }
        Direction::Previous => {
            let before = matches.partition_point(|found| key(found) < from_key);
            before.checked_sub(1).unwrap_or(last)
        }
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use zenkai_engine::{Engine, Workbook};
    use zenkai_types::{CellPos, Range, SheetId};

    use super::{Cancelled, next_index, search};
    use crate::find::{
        Case, Direction, Extent, Found, LookIn, MAX_MATCHES, Matcher, Scope, Search, SearchOrder,
    };

    const SHEET: SheetId = SheetId(0);

    fn book(rows: &[&[&str]]) -> Workbook {
        let mut book = Workbook::new_empty().unwrap();
        let rows: Vec<Vec<String>> = rows
            .iter()
            .map(|row| row.iter().map(ToString::to_string).collect())
            .collect();
        book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
        book
    }

    fn find(book: &Workbook, query: &str, look_in: LookIn, order: SearchOrder) -> Vec<String> {
        let search_for = Search {
            matcher: Matcher::new(query, Case::Ignore, Extent::Part).unwrap(),
            look_in,
            order,
            scope: Scope::Sheets(vec![SHEET]),
        };
        search(book, &search_for, &AtomicBool::new(false))
            .unwrap()
            .found
            .iter()
            .map(|found| found.pos.to_string())
            .collect()
    }

    #[test]
    fn formulas_look_at_the_input_and_values_at_what_the_cell_shows() {
        let book = book(&[&["=SUM(1,2)", "apple"], &["3", "Apple pie"]]);
        let rows = SearchOrder::ByRows;
        assert_eq!(find(&book, "sum(", LookIn::Formulas, rows), ["A1"]);
        assert!(find(&book, "sum(", LookIn::Values, rows).is_empty());
        assert_eq!(find(&book, "3", LookIn::Values, rows), ["A1", "A2"]);
        assert_eq!(find(&book, "3", LookIn::Formulas, rows), ["A2"]);
        assert_eq!(find(&book, "APPLE", LookIn::Formulas, rows), ["B1", "B2"]);
    }

    #[test]
    fn by_columns_goes_down_each_column_before_the_next() {
        let book = book(&[&["x1", "x2"], &["x3", "x4"]]);
        assert_eq!(
            find(&book, "x", LookIn::Formulas, SearchOrder::ByRows),
            ["A1", "B1", "A2", "B2"]
        );
        assert_eq!(
            find(&book, "x", LookIn::Formulas, SearchOrder::ByColumns),
            ["A1", "A2", "B1", "B2"]
        );
    }

    #[test]
    fn values_skip_hidden_rows_and_formulas_do_not() {
        let mut book = book(&[&["north"], &["north"], &["north"]]);
        book.set_rows_hidden(SHEET, Range::parse_a1("A2").unwrap(), true)
            .unwrap();
        let rows = SearchOrder::ByRows;
        assert_eq!(find(&book, "north", LookIn::Values, rows), ["A1", "A3"]);
        assert_eq!(
            find(&book, "north", LookIn::Formulas, rows),
            ["A1", "A2", "A3"]
        );
    }

    #[test]
    fn a_selection_keeps_the_search_inside_it() {
        let book = book(&[&["north", "north"], &["north", "north"]]);
        let search_for = Search {
            matcher: Matcher::new("north", Case::Ignore, Extent::Part).unwrap(),
            look_in: LookIn::Formulas,
            order: SearchOrder::ByRows,
            scope: Scope::Selection(SHEET, vec![Range::parse_a1("B1:B2").unwrap()]),
        };
        let found: Vec<String> = search(&book, &search_for, &AtomicBool::new(false))
            .unwrap()
            .found
            .iter()
            .map(|found| found.pos.to_string())
            .collect();
        assert_eq!(found, ["B1", "B2"]);
    }

    #[test]
    fn a_workbook_search_goes_sheet_by_sheet_in_the_order_given() {
        let mut book = book(&[&["north"]]);
        let second = book.add_sheet().unwrap();
        book.set_input(second, CellPos::parse_a1("C3").unwrap(), "North")
            .unwrap();
        let search_for = Search {
            matcher: Matcher::new("north", Case::Ignore, Extent::Part).unwrap(),
            look_in: LookIn::Formulas,
            order: SearchOrder::ByRows,
            scope: Scope::Sheets(vec![second, SHEET]),
        };
        let found = search(&book, &search_for, &AtomicBool::new(false))
            .unwrap()
            .found;
        assert_eq!(
            found,
            [
                Found {
                    sheet: second,
                    pos: CellPos::parse_a1("C3").unwrap()
                },
                Found {
                    sheet: SHEET,
                    pos: CellPos::parse_a1("A1").unwrap()
                },
            ]
        );
    }

    #[test]
    fn a_raised_cancel_stops_the_search() {
        let book = book(&[&["north"]]);
        let search_for = Search {
            matcher: Matcher::new("north", Case::Ignore, Extent::Part).unwrap(),
            look_in: LookIn::Formulas,
            order: SearchOrder::ByRows,
            scope: Scope::Sheets(vec![SHEET]),
        };
        assert_eq!(
            search(&book, &search_for, &AtomicBool::new(true)),
            Err(Cancelled)
        );
    }

    #[test]
    fn the_next_match_crosses_sheets_and_wraps() {
        let (one, two) = (SheetId(1), SheetId(0));
        let at = |sheet, a1: &str| Found {
            sheet,
            pos: CellPos::parse_a1(a1).unwrap(),
        };
        let matches = [at(one, "B2"), at(two, "A1"), at(two, "C9")];
        let sheets = [one, two];
        let rows = SearchOrder::ByRows;
        let next = |from, direction| next_index(&matches, &sheets, rows, from, direction);
        assert_eq!(next(at(one, "A1"), Direction::Next), Some(0));
        assert_eq!(next(at(one, "B2"), Direction::Next), Some(1));
        assert_eq!(next(at(two, "C9"), Direction::Next), Some(0));
        assert_eq!(next(at(two, "A1"), Direction::Previous), Some(0));
        assert_eq!(next(at(one, "A1"), Direction::Previous), Some(2));
        assert_eq!(next(at(SheetId(7), "A1"), Direction::Next), Some(0));
        assert_eq!(
            next_index(&[], &sheets, rows, at(one, "A1"), Direction::Next),
            None
        );
    }

    #[test]
    fn exactly_the_cap_is_not_more_and_one_past_it_is() {
        let search_for = Search {
            matcher: Matcher::new("a", Case::Ignore, Extent::Part).unwrap(),
            look_in: LookIn::Formulas,
            order: SearchOrder::ByRows,
            scope: Scope::Sheets(vec![SHEET]),
        };
        let mut book = Workbook::new_empty().unwrap();
        let rows = vec![vec!["a".to_string()]; MAX_MATCHES];
        book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
        let full = search(&book, &search_for, &AtomicBool::new(false)).unwrap();
        assert_eq!((full.found.len(), full.more), (MAX_MATCHES, false));
        let past = CellPos::parse_a1("B1").unwrap();
        book.set_input(SHEET, past, "a").unwrap();
        let cut = search(&book, &search_for, &AtomicBool::new(false)).unwrap();
        assert_eq!((cut.found.len(), cut.more), (MAX_MATCHES, true));
    }
}

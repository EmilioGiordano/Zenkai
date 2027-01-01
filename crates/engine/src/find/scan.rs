use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};

use ironcalc::base::with_large_stack;
use zenkai_types::{CellPos, ColIdx, Language, Range, RowIdx, SheetId};

use super::text::{CellText, TextReader};
use super::{Found, LookIn, MAX_MATCHES, Matches, Scope, Search, SearchOrder};
use crate::auto_filter::worksheet;
use crate::error::EngineError;
use crate::model::{for_each_within, position};
use crate::range_set::RangeSet;
use crate::row_split::over_listed_rows;
use crate::workbook::{Engine, Workbook, row_i32};

pub(super) const CHECK_EVERY: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cancelled;

pub fn checkpoint(index: usize, cancel: &AtomicBool) -> Result<(), Cancelled> {
    if index.is_multiple_of(CHECK_EVERY) && cancel.load(Ordering::Relaxed) {
        Err(Cancelled)
    } else {
        Ok(())
    }
}

// Rows the user hid or a filter hides: a Values search skips them all.
fn hidden_rows(workbook: &Workbook, sheet: SheetId) -> HashSet<RowIdx> {
    workbook
        .sizes(sheet)
        .rows
        .into_iter()
        .filter(|(_, height)| *height <= 0.0)
        .map(|(row, _)| row)
        .collect()
}

fn whole_sheet() -> Range {
    Range::new(CellPos::default(), CellPos::new(RowIdx::LAST, ColIdx::LAST))
}

// The rows of `area` that have cells and that no filter hides. Excel's Find and Replace leave
// a filtered-out row alone and read one hidden by hand; both are deliberate.
fn rows_within(workbook: &Workbook, sheet: SheetId, area: Range) -> Result<Vec<i32>, EngineError> {
    let ws = worksheet(workbook.model.get_model(), sheet)?;
    let filtered = workbook.skipped_rows(sheet, area)?;
    let (first, last) = (row_i32(area.start.row), row_i32(area.end.row));
    let read = |row: &i32| {
        filtered.is_empty() || u32::try_from(*row - 1).is_ok_and(|row| !filtered.contains(&row))
    };
    let store = &ws.sheet_data;
    // Whichever is shorter, the rows of the area or those of the sheet.
    Ok(
        if usize::try_from(area.rows()).is_ok_and(|rows| rows < store.row_count()) {
            (first..=last)
                .filter(|row| store.has_row(*row))
                .filter(read)
                .collect()
        } else {
            store
                .rows()
                .filter(|row| (first..=last).contains(row))
                .filter(read)
                .collect()
        },
    )
}

// What `pick` takes from the cells of `sheet` in the scope, by row. The cost follows the filled
// rows of the scope, never the area up to the sheet's end; a cell outside it is not read.
pub(super) fn pick_cells<T: Send>(
    workbook: &Workbook,
    sheet: SheetId,
    scope: &Scope,
    language: Language,
    cancel: &AtomicBool,
    pick: impl Fn(&CellText<'_>) -> Option<T> + Sync,
) -> Result<Vec<(CellPos, T)>, Cancelled> {
    let areas = match scope {
        Scope::Selection(_, areas) => RangeSet::of(areas.iter().copied()),
        Scope::Sheets(_) => RangeSet::of([whole_sheet()]),
    };
    let Some(hull) = areas.hull() else {
        return Ok(Vec::new());
    };
    let rows = rows_within(workbook, sheet, hull);
    let (Ok(rows), Ok(ws)) = (rows, worksheet(workbook.model.get_model(), sheet)) else {
        tracing::debug!(
            sheet = sheet.0,
            "a sheet that is gone has nothing to search"
        );
        return Ok(Vec::new());
    };
    let one_area = areas.len() == 1;
    let reader = TextReader::new(workbook, sheet, language);
    let shares = over_listed_rows(&rows, |rows| {
        let mut picked = Vec::new();
        for (index, &row) in rows.iter().enumerate() {
            checkpoint(index, cancel)?;
            let at = position(row, 1).row;
            let in_row = Range::new(
                CellPos::new(at, hull.start.col),
                CellPos::new(at, hull.end.col),
            );
            for_each_within(&ws.sheet_data, in_row, |row, col, cell| {
                let pos = position(row, col);
                if (one_area || areas.contains(pos))
                    && let Some(taken) = reader.read(row, col, cell).as_ref().and_then(&pick)
                {
                    picked.push((pos, taken));
                }
            });
        }
        Ok(picked)
    });
    let mut picked = Vec::new();
    for share in shares {
        picked.extend(share?);
    }
    picked.sort_unstable_by_key(|(pos, _)| (pos.row, pos.col));
    Ok(picked)
}

fn shown_matches(
    workbook: &Workbook,
    sheet: SheetId,
    search: &Search,
    cancel: &AtomicBool,
) -> Result<Vec<CellPos>, Cancelled> {
    let shown = match workbook.shown_cells(sheet) {
        Ok(shown) => shown,
        Err(error) => {
            tracing::debug!(%error, "a sheet that is gone has nothing to search");
            return Ok(Vec::new());
        }
    };
    let hidden = hidden_rows(workbook, sheet);
    let mut found = Vec::new();
    for (index, (pos, text)) in shown.cells.iter().enumerate() {
        checkpoint(index, cancel)?;
        if !hidden.contains(&pos.row) && search.scope.covers(*pos) && search.matcher.finds(text) {
            found.push(*pos);
        }
    }
    Ok(found)
}

// The matches in the order Find Next visits them: sheet by sheet in tab order, then by rows or
// by columns. Stops one past `MAX_MATCHES`, so a full list is told from a cut one.
pub fn search(
    workbook: &Workbook,
    search: &Search,
    cancel: &AtomicBool,
) -> Result<Matches, Cancelled> {
    with_large_stack(|| search_sheets(workbook, search, cancel))
}

fn search_sheets(
    workbook: &Workbook,
    search: &Search,
    cancel: &AtomicBool,
) -> Result<Matches, Cancelled> {
    let mut found = Vec::new();
    for &sheet in search.scope.sheets() {
        let mut on_sheet = match search.look_in {
            LookIn::Formulas => pick_cells(
                workbook,
                sheet,
                &search.scope,
                search.language,
                cancel,
                |cell| search.matcher.finds(&cell.text).then_some(()),
            )?
            .into_iter()
            .map(|(pos, ())| pos)
            .collect(),
            LookIn::Values => shown_matches(workbook, sheet, search, cancel)?,
        };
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

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use zenkai_types::{CellPos, Language, Range, SheetId};

    use super::{Cancelled, search};
    use crate::find::{
        Case, Extent, Found, LookIn, MAX_MATCHES, Matcher, Scope, Search, SearchOrder,
    };
    use crate::workbook::{Engine, Workbook};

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
            language: Language::English,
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
            language: Language::English,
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
            language: Language::English,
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
            language: Language::English,
            scope: Scope::Sheets(vec![SHEET]),
        };
        assert_eq!(
            search(&book, &search_for, &AtomicBool::new(true)),
            Err(Cancelled)
        );
    }

    #[test]
    fn exactly_the_cap_is_not_more_and_one_past_it_is() {
        let search_for = Search {
            matcher: Matcher::new("a", Case::Ignore, Extent::Part).unwrap(),
            look_in: LookIn::Formulas,
            order: SearchOrder::ByRows,
            language: Language::English,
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

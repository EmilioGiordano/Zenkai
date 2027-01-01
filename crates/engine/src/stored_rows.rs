use std::ops::RangeInclusive;

use ironcalc::base::cell_store::CellStore;
use zenkai_types::{CellPos, ColIdx, Contents, Range, RowIdx, SheetId};

use crate::auto_filter::worksheet;
use crate::error::EngineError;
use crate::model::{any_content_within, position};
use crate::workbook::{Workbook, col_i32, contents_of, row_i32};

// The rows of a sheet for a caller that walks many of them and lets go of the workbook on the
// way. Every row asked for costs a search of its place, also one that stores nothing.
pub struct StoredRows<'a> {
    cells: &'a CellStore,
}

impl Workbook {
    pub fn stored_rows(&self, sheet: SheetId) -> Result<StoredRows<'_>, EngineError> {
        let cells = &worksheet(self.model.get_model(), sheet)?.sheet_data;
        Ok(StoredRows { cells })
    }

    // Looks only at stored cells, up to the first one with contents. Unlike
    // `filled_cells_within`, an empty text that a formula spills counts.
    pub fn any_contents_within(&self, sheet: SheetId, range: Range) -> Result<bool, EngineError> {
        let cells = &worksheet(self.model.get_model(), sheet)?.sheet_data;
        Ok(any_content_within(cells, range))
    }

    // `None` when `used_end` would have to walk the whole sheet.
    pub fn used_end_if_known(&self, sheet: SheetId) -> Option<CellPos> {
        self.model.used_end_if_known(sheet)
    }
}

impl StoredRows<'_> {
    pub fn last_row(&self) -> Option<RowIdx> {
        self.cells.last_row().map(|row| position(row, 1).row)
    }

    pub fn last_column(&self, row: RowIdx) -> Option<ColIdx> {
        let row = row_i32(row);
        let (column, _) = self.cells.row_cells(row).last()?;
        Some(position(row, column).col)
    }

    // In column order. A cell that only keeps a style is visited as empty. Gives how many
    // places and cells it looked at, those outside `columns` included.
    pub fn visit(
        &self,
        row: RowIdx,
        columns: RangeInclusive<ColIdx>,
        mut visit: impl FnMut(Contents),
    ) -> usize {
        let row = row_i32(row);
        let width = (columns.start().get()..=columns.end().get()).len();
        let stored = self.cells.row_len(row);
        let columns = col_i32(*columns.start())..=col_i32(*columns.end());
        if width < stored {
            columns
                .filter_map(|column| self.cells.get(row, column))
                .for_each(|cell| visit(contents_of(cell)));
        } else {
            self.cells
                .row_cells(row)
                .filter(|(column, _)| columns.contains(column))
                .for_each(|(_, cell)| visit(contents_of(cell)));
        }
        width.min(stored)
    }
}

#[cfg(test)]
mod tests {
    use zenkai_types::{CellPos, ColIdx, Contents, Range, RowIdx, SheetId, StyleChange};

    use crate::error::EngineError;
    use crate::workbook::{Engine, Workbook};

    const SHEET: SheetId = SheetId(0);

    fn visited(book: &Workbook, row: u32, columns: (u16, u16)) -> Vec<Contents> {
        let [first, last] = [columns.0, columns.1].map(|col| ColIdx::clamped(i64::from(col)));
        let mut seen = Vec::new();
        book.stored_rows(SHEET).unwrap().visit(
            RowIdx::clamped(i64::from(row)),
            first..=last,
            |contents| seen.push(contents),
        );
        seen
    }

    #[test]
    fn a_row_gives_the_same_contents_as_its_cells_one_by_one() {
        let mut book = Workbook::new_empty().unwrap();
        for (cell, text) in [
            ("A2", "3"),
            ("B2", "text"),
            ("D2", "=A2*2"),
            ("E2", "=1/0"),
            ("F2", "TRUE"),
            ("H2", "=SEQUENCE(1,3)"),
            ("A5", "9"),
        ] {
            book.set_input(SHEET, CellPos::parse_a1(cell).unwrap(), text)
                .unwrap();
        }
        let contents = book.contents(SHEET).unwrap();
        for row in 0..6 {
            for first in 0..12 {
                for last in first..12 {
                    let one_by_one: Vec<Contents> = (first..=last)
                        .map(|col| {
                            contents(CellPos::new(
                                RowIdx::clamped(i64::from(row)),
                                ColIdx::clamped(i64::from(col)),
                            ))
                        })
                        .filter(|contents| contents.is_filled())
                        .collect();
                    let filled: Vec<Contents> = visited(&book, row, (first, last))
                        .into_iter()
                        .filter(|contents| contents.is_filled())
                        .collect();
                    assert_eq!(filled, one_by_one, "row {row}, columns {first} to {last}");
                }
            }
        }
    }

    #[test]
    fn a_cell_with_only_a_style_is_visited_as_empty() {
        let mut book = Workbook::new_empty().unwrap();
        let styled = Range::parse_a1("B1:C1").unwrap();
        book.apply_style(SHEET, styled, StyleChange::Bold(true))
            .unwrap();
        assert_eq!(visited(&book, 0, (0, 9)), [Contents::Empty; 2]);
    }

    #[test]
    fn cells_looked_at_and_not_found_are_counted() {
        let mut book = Workbook::new_empty().unwrap();
        let row = vec![(1..=5).map(|n| n.to_string()).collect()];
        book.set_inputs(SHEET, CellPos::default(), &row).unwrap();
        let rows = book.stored_rows(SHEET).unwrap();
        let look = |row: i64, first, last| {
            let columns = ColIdx::clamped(first)..=ColIdx::clamped(last);
            rows.visit(RowIdx::clamped(row), columns, |_| {})
        };
        assert_eq!(look(0, 10, 11), 2);
        assert_eq!(look(0, 10, 99), 5);
        assert_eq!(look(1, 0, 99), 0);
    }

    #[test]
    fn the_last_row_and_the_last_column_of_each_give_the_used_end() {
        let at = |a1: &str| CellPos::parse_a1(a1).unwrap();
        let mut book = Workbook::new_empty().unwrap();
        assert_eq!(book.stored_rows(SHEET).unwrap().last_row(), None);
        for cell in ["D2", "B2", "A5"] {
            book.set_input(SHEET, at(cell), "1").unwrap();
        }
        let rows = book.stored_rows(SHEET).unwrap();
        assert_eq!(rows.last_row(), Some(at("A5").row));
        assert_eq!(rows.last_column(at("A2").row), Some(at("D2").col));
        assert_eq!(rows.last_column(at("A3").row), None);
        assert_eq!(book.used_end(SHEET), at("D5"));
        assert_eq!(book.used_end_if_known(SHEET), Some(at("D5")));
    }

    #[test]
    fn a_range_has_contents_when_one_cell_does_even_an_empty_text() {
        let at = |a1: &str| CellPos::parse_a1(a1).unwrap();
        let range = |a1: &str| Range::parse_a1(a1).unwrap();
        let mut book = Workbook::new_empty().unwrap();
        for (cell, text) in [("B900000", "1"), ("C2", "=\"\""), ("D2", "'")] {
            book.set_input(SHEET, at(cell), text).unwrap();
        }
        book.set_input(SHEET, at("E1"), "=G1:G3&\"\"").unwrap();
        book.apply_style(SHEET, range("F1:F9"), StyleChange::Bold(true))
            .unwrap();
        let filled = |cells: &str| book.any_contents_within(SHEET, range(cells)).unwrap();
        assert!(filled("B1:B1048576"));
        assert!(!filled("B1:B899999"));
        assert!(filled("C1:C3"));
        assert!(filled("D1:D3"));
        assert!(filled("E2:E3"), "the cells the formula spills on");
        assert!(!filled("F1:F1048576"));
        assert!(!filled("G1:XFD1048576"));
        assert!(filled("A1:XFD1048576"));
    }

    #[test]
    fn a_missing_sheet_is_an_error() {
        let book = Workbook::new_empty().unwrap();
        assert!(matches!(
            book.stored_rows(SheetId(9)),
            Err(EngineError::UnknownSheet(SheetId(9)))
        ));
        assert!(matches!(
            book.any_contents_within(SheetId(9), Range::single(CellPos::default())),
            Err(EngineError::UnknownSheet(SheetId(9)))
        ));
    }
}

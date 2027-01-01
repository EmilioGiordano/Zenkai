use ironcalc::base::with_large_stack;
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

use crate::workbook::{Workbook, col_i32, row_i32};

fn cell_pos(row: i32, col: i32) -> Option<CellPos> {
    let row = u32::try_from(row.checked_sub(1)?).ok()?;
    let col = u16::try_from(col.checked_sub(1)?).ok()?;
    Some(CellPos::new(RowIdx::new(row)?, ColIdx::new(col)?))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DirectDependents {
    pub cells: Vec<CellPos>,
    // The lookup stopped at its bound, so some dependents are missing from `cells`.
    pub truncated: bool,
}

impl Workbook {
    pub(crate) fn direct_precedents(&self, sheet: SheetId, pos: CellPos) -> Vec<(SheetId, Range)> {
        self.model
            .direct_precedents(sheet.0, row_i32(pos.row), col_i32(pos.col))
            .into_iter()
            .filter_map(|(target_sheet, r1, c1, r2, c2)| {
                let start = cell_pos(r1, c1)?;
                let end = cell_pos(r2, c2)?;
                Some((SheetId(target_sheet), Range::new(start, end)))
            })
            .collect()
    }

    pub(crate) fn direct_dependents(&self, sheet: SheetId, pos: CellPos) -> DirectDependents {
        let (row, col) = (row_i32(pos.row), col_i32(pos.col));
        let found = with_large_stack(|| self.model.direct_dependents_on_sheet(sheet.0, row, col));
        DirectDependents {
            cells: found
                .cells
                .into_iter()
                .filter_map(|(row, col)| cell_pos(row, col))
                .collect(),
            truncated: found.truncated,
        }
    }
}

#[cfg(test)]
mod tests {
    use zenkai_types::{CellPos, Range, SheetId};

    use crate::trace::DirectDependents;
    use crate::workbook::{Engine, Workbook};

    const SHEET1: SheetId = SheetId(0);
    const SHEET2: SheetId = SheetId(1);

    fn pos(a1: &str) -> CellPos {
        CellPos::parse_a1(a1).unwrap()
    }

    fn range(a1: &str) -> Range {
        Range::parse_a1(a1).unwrap()
    }

    fn three_level_book() -> Workbook {
        let mut book = Workbook::new_empty().unwrap();
        let sheet2 = book.add_sheet().unwrap();
        assert_eq!(sheet2, SHEET2);
        book.set_input(SHEET1, pos("A1"), "10").unwrap();
        book.set_input(SHEET2, pos("A1"), "5").unwrap();
        book.set_input(SHEET1, pos("B1"), "=A1*2").unwrap();
        book.set_input(SHEET1, pos("C1"), "=B1+Sheet2!A1").unwrap();
        book.set_input(SHEET1, pos("D1"), "=SUM(B1:C1)").unwrap();
        book
    }

    #[test]
    fn three_level_model_precedents_and_dependents() {
        let book = three_level_book();
        assert_eq!(
            book.direct_precedents(SHEET1, pos("D1")),
            vec![(SHEET1, range("B1:C1"))]
        );
        assert_eq!(
            book.direct_precedents(SHEET1, pos("C1")),
            vec![(SHEET1, range("B1:B1")), (SHEET2, range("A1:A1"))]
        );
        assert_eq!(
            book.direct_dependents(SHEET1, pos("B1")),
            DirectDependents {
                cells: vec![pos("C1"), pos("D1")],
                truncated: false,
            }
        );
        assert!(book.direct_precedents(SHEET1, pos("A1")).is_empty());
        assert_eq!(
            book.direct_dependents(SHEET1, pos("D1")),
            DirectDependents::default()
        );
    }

    #[test]
    fn precedents_preserve_left_to_right_order_and_deduplicate() {
        let mut book = Workbook::new_empty().unwrap();
        book.add_sheet().unwrap();
        book.set_input(SHEET1, pos("E1"), "=Sheet2!B2+A1+Sheet2!C3:D4+A1")
            .unwrap();
        assert_eq!(
            book.direct_precedents(SHEET1, pos("E1")),
            vec![
                (SHEET2, range("B2:B2")),
                (SHEET1, range("A1:A1")),
                (SHEET2, range("C3:D4")),
            ]
        );
    }

    #[test]
    fn dependents_are_returned_in_row_order_on_active_sheet_only() {
        let mut book = Workbook::new_empty().unwrap();
        book.add_sheet().unwrap();
        book.set_input(SHEET1, pos("A1"), "1").unwrap();
        book.set_input(SHEET1, pos("A5"), "=A1+1").unwrap();
        book.set_input(SHEET1, pos("C2"), "=A1*3").unwrap();
        book.set_input(SHEET1, pos("B2"), "=SUM(A1:A3)").unwrap();
        book.set_input(SHEET2, pos("B1"), "=Sheet1!A1").unwrap();
        assert_eq!(
            book.direct_dependents(SHEET1, pos("A1")).cells,
            vec![pos("B2"), pos("C2"), pos("A5")]
        );
    }

    #[test]
    fn defined_name_references_are_resolved_for_precedents_and_dependents() {
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SHEET1, pos("A1"), "2").unwrap();
        book.set_input(SHEET1, pos("A2"), "4").unwrap();
        book.model
            .new_defined_name("Inputs", None, "Sheet1!$A$1:$A$2")
            .unwrap();
        book.set_input(SHEET1, pos("B1"), "=SUM(Inputs)").unwrap();
        assert_eq!(
            book.direct_precedents(SHEET1, pos("B1")),
            vec![(SHEET1, range("A1:A2"))]
        );
        assert_eq!(
            book.direct_dependents(SHEET1, pos("A2")).cells,
            vec![pos("B1")]
        );
    }

    #[test]
    fn circular_references_and_constant_formulas_are_handled() {
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SHEET1, pos("A1"), "=B1+1").unwrap();
        book.set_input(SHEET1, pos("B1"), "=A1+1").unwrap();
        book.set_input(SHEET1, pos("C1"), "=1+2").unwrap();
        assert_eq!(
            book.direct_dependents(SHEET1, pos("A1")).cells,
            vec![pos("B1")]
        );
        assert!(book.direct_precedents(SHEET1, pos("C1")).is_empty());
        assert!(book.direct_precedents(SheetId(9), pos("A1")).is_empty());
        assert_eq!(
            book.direct_dependents(SheetId(9), pos("A1")),
            DirectDependents::default()
        );
    }
}

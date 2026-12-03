use std::collections::HashMap;

use zenkai_engine::{DirectDependents, Engine, Workbook};
use zenkai_types::{CellPos, ColIdx, Range, SheetId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceSelection {
    pub sheet: SheetId,
    pub ranges: Vec<Range>,
    // The lookup stopped at its bound: some dependents are not in `ranges`.
    pub truncated: bool,
}

pub fn precedents(workbook: &Workbook, sheet: SheetId, active: CellPos) -> Option<TraceSelection> {
    let refs = workbook.direct_precedents(sheet, active);
    let &(target_sheet, _) = refs.first()?;
    let ranges: Vec<Range> = refs
        .into_iter()
        .filter(|(ref_sheet, _)| *ref_sheet == target_sheet)
        .map(|(_, range)| range)
        .collect();
    Some(TraceSelection {
        sheet: target_sheet,
        ranges,
        truncated: false,
    })
}

// Found even with no dependents when the lookup was cut short, so the user hears that.
pub fn dependents(workbook: &Workbook, sheet: SheetId, active: CellPos) -> Option<TraceSelection> {
    dependents_selection(sheet, workbook.direct_dependents(sheet, active))
}

fn dependents_selection(sheet: SheetId, found: DirectDependents) -> Option<TraceSelection> {
    let ranges = coalesce_cells(&found.cells);
    if ranges.is_empty() && !found.truncated {
        return None;
    }
    Some(TraceSelection {
        sheet,
        ranges,
        truncated: found.truncated,
    })
}

// Merges row-sorted cells into disjoint rectangles while keeping `cells[0]` as the start
// of the first range so the active cell lands on the first dependent in row order.
pub fn coalesce_cells(cells: &[CellPos]) -> Vec<Range> {
    let mut runs: Vec<Range> = Vec::new();
    for &cell in cells {
        if let Some(last) = runs.last_mut()
            && last.end.row == cell.row
            && last.end.col.get().checked_add(1) == Some(cell.col.get())
        {
            last.end.col = cell.col;
            continue;
        }
        runs.push(Range::single(cell));
    }
    let mut ranges: Vec<Range> = Vec::new();
    let mut open: HashMap<(ColIdx, ColIdx), usize> = HashMap::new();
    for run in runs {
        let span = (run.start.col, run.end.col);
        if let Some(&index) = open.get(&span)
            && ranges[index].end.row.get().checked_add(1) == Some(run.start.row.get())
        {
            ranges[index].end.row = run.end.row;
            continue;
        }
        let index = ranges.len();
        ranges.push(run);
        open.insert(span, index);
    }
    ranges
}

#[cfg(test)]
mod tests {
    use zenkai_engine::{DirectDependents, Engine, Workbook};
    use zenkai_types::{CellPos, Range, SheetId};

    use super::{TraceSelection, coalesce_cells, dependents, dependents_selection, precedents};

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
        book.add_sheet().unwrap();
        book.set_input(SHEET1, pos("A1"), "10").unwrap();
        book.set_input(SHEET2, pos("A1"), "5").unwrap();
        book.set_input(SHEET1, pos("B1"), "=A1*2").unwrap();
        book.set_input(SHEET1, pos("C1"), "=B1+Sheet2!A1").unwrap();
        book.set_input(SHEET1, pos("D1"), "=SUM(B1:C1)").unwrap();
        book
    }

    #[test]
    fn precedents_and_dependents_select_the_expected_targets() {
        let book = three_level_book();
        assert_eq!(
            precedents(&book, SHEET1, pos("D1")),
            Some(TraceSelection {
                sheet: SHEET1,
                ranges: vec![range("B1:C1")],
                truncated: false,
            })
        );
        assert_eq!(
            precedents(&book, SHEET1, pos("C1")),
            Some(TraceSelection {
                sheet: SHEET1,
                ranges: vec![range("B1:B1")],
                truncated: false,
            })
        );
        assert_eq!(
            dependents(&book, SHEET1, pos("B1")),
            Some(TraceSelection {
                sheet: SHEET1,
                ranges: vec![range("C1:D1")],
                truncated: false,
            })
        );
        assert_eq!(precedents(&book, SHEET1, pos("A1")), None);
        assert_eq!(dependents(&book, SHEET1, pos("D1")), None);
    }

    #[test]
    fn first_precedent_on_another_sheet_switches_to_that_sheet_and_selects_all_refs_on_it() {
        let mut book = Workbook::new_empty().unwrap();
        book.add_sheet().unwrap();
        book.set_input(SHEET1, pos("E1"), "=Sheet2!B2+A1+Sheet2!C3:D4")
            .unwrap();
        assert_eq!(
            precedents(&book, SHEET1, pos("E1")),
            Some(TraceSelection {
                sheet: SHEET2,
                ranges: vec![range("B2:B2"), range("C3:D4")],
                truncated: false,
            })
        );
    }

    #[test]
    fn coalesce_cells_merges_blocks_while_keeping_first_cell_active() {
        assert_eq!(
            coalesce_cells(&[pos("B2"), pos("C2"), pos("B3"), pos("C3"), pos("A5")]),
            vec![range("B2:C3"), range("A5:A5")]
        );
    }

    #[test]
    fn a_truncated_lookup_is_reported_with_or_without_dependents() {
        let cut = DirectDependents {
            cells: vec![pos("B2"), pos("C2")],
            truncated: true,
        };
        assert_eq!(
            dependents_selection(SHEET1, cut),
            Some(TraceSelection {
                sheet: SHEET1,
                ranges: vec![range("B2:C2")],
                truncated: true,
            })
        );
        let empty_cut = DirectDependents {
            cells: Vec::new(),
            truncated: true,
        };
        assert_eq!(
            dependents_selection(SHEET1, empty_cut),
            Some(TraceSelection {
                sheet: SHEET1,
                ranges: Vec::new(),
                truncated: true,
            })
        );
        assert_eq!(
            dependents_selection(SHEET1, DirectDependents::default()),
            None
        );
    }
}

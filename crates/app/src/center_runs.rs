use std::collections::HashMap;

use zenkai_engine::{Engine, Workbook};
use zenkai_grid::{GridCell, RunCell, RunsWindow, StartedRun, window_runs};
use zenkai_types::{CellPos, HAlign, Range, SheetId};

use crate::document::{contents_of, read_cell};

// The runs that reach into `window`. `cells` is what `read_cells` read over `ranges`, so a
// probe inside them never reads the workbook again; outside them an empty cell costs only
// its alignment, and only a filled one is read in full.
pub fn center_runs_for(
    workbook: &Workbook,
    sheet: SheetId,
    window: &RunsWindow,
    ranges: &[Range],
    cells: &HashMap<CellPos, GridCell>,
    formulas: bool,
) -> Vec<StartedRun> {
    // A run that reaches the screen has a cell with the alignment on it, and `read_cells`
    // keeps those even when they are blank.
    if !cells
        .values()
        .any(|cell| cell.style.align == HAlign::CenterContinuous)
    {
        return Vec::new();
    }
    let Some(contents) = contents_of(workbook, sheet) else {
        return Vec::new();
    };
    let filled = |pos: CellPos| contents(pos).is_filled();
    let probe = |pos: CellPos| {
        let filled = filled(pos);
        if ranges.iter().any(|range| range.contains(pos)) {
            run_cell(cells.get(&pos), filled)
        } else if filled {
            run_cell(read_cell(workbook, sheet, pos, formulas).as_ref(), filled)
        } else {
            RunCell {
                align: workbook.h_align(sheet, pos),
                ..RunCell::BLANK
            }
        }
    };
    window_runs(window, &filled, &probe)
        .into_iter()
        .filter_map(|run| {
            let start = CellPos::new(run.row, run.start);
            let starter = match cells.get(&start) {
                Some(cell) => cell.clone(),
                None => read_cell(workbook, sheet, start, formulas)?,
            };
            Some(StartedRun { run, starter })
        })
        .collect()
}

fn run_cell(cell: Option<&GridCell>, filled: bool) -> RunCell {
    cell.map_or(RunCell::BLANK, |cell| RunCell {
        align: cell.style.align,
        wrap: cell.style.wrap,
        filled,
        shows: !cell.text.is_empty(),
    })
}

#[cfg(test)]
mod tests {
    use zenkai_engine::{Engine, Workbook};
    use zenkai_grid::RunsWindow;
    use zenkai_types::{CellPos, ColIdx, HAlign, Range, RowIdx, SheetId, StyleChange, WorkbookId};

    use super::center_runs_for;
    use crate::document::{Document, read_cells};
    use crate::spaces::SpaceId;

    const SHEET: SheetId = SheetId(0);

    fn at(col: i64) -> CellPos {
        CellPos::new(RowIdx::clamped(1), ColIdx::clamped(col))
    }

    fn titled(last: i64) -> Workbook {
        let mut workbook = Workbook::new_empty().unwrap();
        workbook
            .set_input(SHEET, at(1), "Quarterly results")
            .unwrap();
        workbook
            .apply_style(
                SHEET,
                Range::new(at(1), at(last)),
                StyleChange::Align(HAlign::CenterContinuous),
            )
            .unwrap();
        workbook
    }

    fn window(frozen_cols: u16, left: i64, right: i64) -> RunsWindow {
        RunsWindow {
            rows: vec![RowIdx::clamped(1)],
            frozen_cols,
            scroll_left: ColIdx::clamped(left),
            scroll_right: ColIdx::clamped(right),
        }
    }

    #[test]
    fn a_run_starting_off_screen_carries_its_text_into_view() {
        let workbook = titled(6);
        let shown = [Range::new(at(4), at(6))];
        let cells = read_cells(&workbook, SHEET, &shown, false);
        assert!(!cells.contains_key(&at(1)));
        let runs = center_runs_for(&workbook, SHEET, &window(0, 4, 6), &shown, &cells, false);
        assert_eq!(runs.len(), 1);
        assert_eq!((runs[0].run.start, runs[0].run.end), (at(1).col, at(6).col));
        assert_eq!(runs[0].starter.text.as_ref(), "Quarterly results");
    }

    #[test]
    fn a_run_over_a_whole_row_reaches_the_same_columns_wherever_the_sheet_is_scrolled() {
        let row = Range::new(at(0), at(i64::from(ColIdx::LAST.get())));
        let mut workbook = titled(1);
        workbook
            .apply_style(SHEET, row, StyleChange::Align(HAlign::CenterContinuous))
            .unwrap();
        let document = Document::new(WorkbookId(0), SpaceId(0), 1, workbook, None, Vec::new());
        let run_at = |left: i64| {
            let shown = [Range::new(at(left), at(left + 6))];
            let cells = document.cells(&shown, false).unwrap();
            let workbook = document.workbook().unwrap();
            let window = window(0, left, left + 6);
            let runs = center_runs_for(&workbook, SHEET, &window, &shown, &cells, false);
            assert_eq!(runs.len(), 1);
            (runs[0].run.start, runs[0].run.end)
        };
        assert_eq!(run_at(0).0, at(1).col);
        assert_eq!(run_at(5), run_at(0));
    }

    #[test]
    fn a_frozen_pane_cuts_the_run_at_the_freeze_line() {
        let workbook = titled(6);
        let shown = [Range::new(at(0), at(2)), Range::new(at(10), at(14))];
        let cells = read_cells(&workbook, SHEET, &shown, false);
        let runs = center_runs_for(&workbook, SHEET, &window(3, 10, 14), &shown, &cells, false);
        assert_eq!(runs.len(), 1);
        assert_eq!((runs[0].run.start, runs[0].run.end), (at(1).col, at(2).col));
    }

    #[test]
    fn a_screen_without_the_alignment_builds_no_runs() {
        let mut workbook = Workbook::new_empty().unwrap();
        workbook
            .set_input(SHEET, at(1), "Quarterly results")
            .unwrap();
        let shown = [Range::new(at(0), at(6))];
        let cells = read_cells(&workbook, SHEET, &shown, false);
        let runs = center_runs_for(&workbook, SHEET, &window(0, 0, 6), &shown, &cells, false);
        assert!(runs.is_empty());
    }
}

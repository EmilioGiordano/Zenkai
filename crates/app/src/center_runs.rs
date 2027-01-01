use std::collections::HashMap;

use zenkai_engine::Workbook;
use zenkai_grid::{GridCell, RunCell, RunsWindow, StartedRun, window_runs};
use zenkai_types::{CellPos, ColIdx, HAlign, Range, SheetId};

use crate::document::{contents_of, read_cell};

// The runs that reach into `window`. `cells` is what `read_cells` read over `ranges`, so a
// probe inside them never reads the workbook again; outside them the workbook tells how far the
// empty cells go, and only a filled one is read in full.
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
    let is_read = |pos: CellPos| ranges.iter().any(|range| range.contains(pos));
    let probe = |pos: CellPos| {
        let filled = filled(pos);
        if is_read(pos) {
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
    let blanks = |from: CellPos, to: ColIdx| {
        let mut reached = None;
        let mut next = from;
        loop {
            let (stretch, edge) = if is_read(next) {
                (probe(next).follows().then_some(next.col), next.col)
            } else {
                let edge = unread_edge(ranges, next, to);
                let align = HAlign::CenterContinuous;
                (workbook.last_blank_aligned(sheet, next, edge, align), edge)
            };
            reached = stretch.or(reached);
            if stretch != Some(edge) || edge == to {
                return reached;
            }
            next.col = edge.offset(if to > edge { 1 } else { -1 });
        }
    };
    window_runs(window, &filled, &probe, &blanks)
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

// The last column from `from` towards `to` that is in none of the `ranges`. The cells read show
// what the rules give them, which the workbook does not tell of an empty cell.
fn unread_edge(ranges: &[Range], from: CellPos, to: ColIdx) -> ColIdx {
    let on_row = ranges
        .iter()
        .filter(|range| (range.start.row..=range.end.row).contains(&from.row));
    match to >= from.col {
        true => on_row
            .filter(|range| range.start.col > from.col)
            .map(|range| range.start.col.offset(-1))
            .fold(to, Ord::min),
        false => on_row
            .filter(|range| range.end.col < from.col)
            .map(|range| range.end.col.offset(1))
            .fold(to, Ord::max),
    }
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
    use std::collections::BTreeSet;

    use proptest::prelude::*;
    use zenkai_engine::{Engine, Workbook};
    use zenkai_grid::RunsWindow;
    use zenkai_types::{CellPos, ColIdx, HAlign, Range, RowIdx, SheetId, StyleChange, WorkbookId};

    use super::center_runs_for;
    use crate::document::{Document, contents_of, read_cell, read_cells};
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

    #[test]
    fn a_cell_on_screen_joins_a_run_as_the_rules_align_it() {
        let run_end = |workbook: &Workbook, seen: HAlign| {
            // The columns from 5 to 7 are hidden.
            let shown = [Range::new(at(3), at(4)), Range::new(at(8), at(9))];
            let mut cells = read_cells(workbook, SHEET, &shown, false);
            // A blank cell without the alignment is not read, so it is put there as the rules show it.
            let mut ruled = cells[&at(9)].clone();
            ruled.style.align = seen;
            cells.insert(at(8), ruled);
            let runs = center_runs_for(workbook, SHEET, &window(0, 3, 9), &shown, &cells, false);
            assert_eq!(runs.len(), 1);
            assert_eq!(runs[0].run.start, at(1).col);
            runs[0].run.end
        };
        let mut workbook = titled(12);
        assert_eq!(run_end(&workbook, HAlign::CenterContinuous), at(12).col);
        assert_eq!(run_end(&workbook, HAlign::Left), at(7).col);
        let align = StyleChange::Align(HAlign::Left);
        workbook
            .apply_style(SHEET, Range::single(at(8)), align)
            .unwrap();
        assert_eq!(run_end(&workbook, HAlign::CenterContinuous), at(12).col);
    }

    const ROWS: i64 = 6;
    // A run is cut at 512 columns, as the grid does.
    const LONGEST: i64 = 512;

    #[derive(Clone, Debug)]
    enum Step {
        Align {
            rows: (i64, i64),
            cols: (i64, i64),
            align: HAlign,
        },
        Wrap(i64, i64),
        Type(i64, i64, &'static str),
    }

    fn steps() -> impl Strategy<Value = Vec<Step>> {
        let last_row = i64::from(RowIdx::LAST.get());
        let last_col = i64::from(ColIdx::LAST.get());
        let row = || 0..ROWS;
        // Near the edges of the screen, or as far as a run goes.
        let col = || prop_oneof![3 => 0..90i64, 1 => 0..1_200i64];
        let rows = prop_oneof![row().prop_map(|row| (row, row)), Just((0, last_row))];
        let cols = prop_oneof![(col(), col()), Just((0, last_col))];
        let align = prop_oneof![
            4 => Just(HAlign::CenterContinuous),
            1 => Just(HAlign::General),
            1 => Just(HAlign::Left),
        ];
        let text = prop_oneof![Just("title"), Just("7"), Just("=\"\"")];
        let step = prop_oneof![
            4 => (rows, cols, align).prop_map(|(rows, cols, align)| Step::Align { rows, cols, align }),
            1 => (row(), col()).prop_map(|(row, col)| Step::Wrap(row, col)),
            6 => (row(), col(), text).prop_map(|(row, col, text)| Step::Type(row, col, text)),
        ];
        prop::collection::vec(step, 1..24)
    }

    fn cell(row: i64, col: i64) -> CellPos {
        CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col))
    }

    fn built(steps: &[Step]) -> Workbook {
        let mut workbook = Workbook::new_empty().unwrap();
        for step in steps {
            match *step {
                Step::Align { rows, cols, align } => {
                    let range = Range::new(cell(rows.0, cols.0), cell(rows.1, cols.1));
                    let align = StyleChange::Align(align);
                    workbook.apply_style(SHEET, range, align).unwrap();
                }
                Step::Wrap(row, col) => {
                    let range = Range::single(cell(row, col));
                    let wrap = StyleChange::Wrap(true);
                    workbook.apply_style(SHEET, range, wrap).unwrap();
                }
                Step::Type(row, col, text) => {
                    workbook.set_input(SHEET, cell(row, col), text).unwrap();
                }
            }
        }
        workbook
    }

    // The run each column of a pane is in, if any, found by walking back from the column one
    // cell at a time. The pane goes from `floor` to `ceiling`.
    fn walked(
        workbook: &Workbook,
        row: i64,
        (floor, ceiling): (i64, i64),
        shown: (i64, i64),
    ) -> BTreeSet<(i64, i64, i64)> {
        let contents = contents_of(workbook, SHEET).unwrap();
        let joins = |col: i64| {
            let at = cell(row, col);
            !contents(at).is_filled() && workbook.h_align(SHEET, at) == HAlign::CenterContinuous
        };
        let starts = |col: i64| {
            contents(cell(row, col)).is_filled()
                && read_cell(workbook, SHEET, cell(row, col), false).is_some_and(|read| {
                    read.style.align == HAlign::CenterContinuous
                        && !read.style.wrap
                        && !read.text.is_empty()
                })
        };
        let mut runs = BTreeSet::new();
        for col in shown.0..=shown.1 {
            let mut before = (floor.max(col - LONGEST + 1)..=col).rev();
            let Some(start) = before
                .find(|&col| !joins(col))
                .filter(|&start| starts(start))
            else {
                continue;
            };
            let limit = ceiling.min(start + LONGEST - 1);
            let past = (start + 1..=limit).find(|&col| !joins(col));
            runs.insert((row, start, past.map_or(limit, |past| past - 1)));
        }
        runs
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(48))]

        #[test]
        fn the_runs_are_those_found_cell_by_cell(
            steps in steps(),
            frozen in prop_oneof![Just(0i64), 1..4i64],
            left in prop_oneof![4i64..60, 60i64..1_100],
            hidden in prop::option::of((1i64..10, 1i64..5)),
        ) {
            let right = left + 20;
            let workbook = built(&steps);
            let rows = (0, ROWS - 1);
            let columns = |first: i64, last: i64| {
                Range::new(cell(rows.0, first), cell(rows.1, last))
            };
            let mut read = match hidden {
                Some((at, count)) => vec![
                    columns(left, left + at - 1),
                    columns(left + at + count, right),
                ],
                None => vec![columns(left, right)],
            };
            if frozen > 0 {
                read.push(columns(0, frozen - 1));
            }
            let mut expected = BTreeSet::new();
            for row in rows.0..=rows.1 {
                if frozen > 0 {
                    let pane = (0, frozen - 1);
                    expected.extend(walked(&workbook, row, pane, pane));
                }
                let pane = (frozen, i64::from(ColIdx::LAST.get()));
                expected.extend(walked(&workbook, row, pane, (left, right)));
            }
            let window = RunsWindow {
                rows: (rows.0..=rows.1).map(RowIdx::clamped).collect(),
                frozen_cols: u16::try_from(frozen).unwrap(),
                scroll_left: ColIdx::clamped(left),
                scroll_right: ColIdx::clamped(right),
            };

            let document = Document::new(WorkbookId(0), SpaceId(0), 1, workbook, None, Vec::new());
            let cells = document.cells(&read, false).unwrap();
            let workbook = document.workbook().unwrap();
            let found = center_runs_for(&workbook, SHEET, &window, &read, &cells, false);
            let found: BTreeSet<_> = found
                .iter()
                .map(|started| {
                    let run = started.run;
                    let cols = (i64::from(run.start.get()), i64::from(run.end.get()));
                    (i64::from(run.row.get()), cols.0, cols.1)
                })
                .collect();
            // Nothing is drawn for a run with none of its columns on screen.
            let is_read = |&(_, start, end): &(i64, i64, i64)| {
                read.iter().any(|range| (start..=end).any(|col| range.contains(cell(0, col))))
            };
            let found: BTreeSet<_> = found.into_iter().filter(is_read).collect();
            let expected: BTreeSet<_> = expected.into_iter().filter(is_read).collect();
            prop_assert_eq!(found, expected);
        }
    }
}

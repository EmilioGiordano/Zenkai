use zenkai_grid::Layout;
use zenkai_types::{CellPos, ColIdx, LineAxis, MAX_COLS, MAX_ROWS, Range, RowIdx};

use crate::line_size::Lines;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyScope {
    Plain,
    VisibleOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    pub source: Range,
    pub row_offset: u32,
    pub col_offset: u16,
}

// The rows and columns a copy takes, as runs of consecutive lines; they paste next to each
// other with no gap where a hidden line was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopyShape {
    rows: Vec<(RowIdx, RowIdx)>,
    cols: Vec<(ColIdx, ColIdx)>,
}

impl CopyShape {
    // The one place that says which hidden lines a copy leaves out. Excel's plain copy takes
    // manually hidden lines and skips rows a filter hides, which `leaving_out_rows` removes.
    pub fn of(range: Range, scope: CopyScope, layout: &Layout) -> CopyShape {
        CopyShape {
            rows: row_runs(range.start.row, range.end.row, scope, layout),
            cols: col_runs(range.start.col, range.end.col, scope, layout),
        }
    }

    // Several whole rows or whole columns, already merged and in sheet order: they paste
    // next to each other with no gap where one area ended.
    pub fn of_lines(
        axis: LineAxis,
        runs: &[Lines],
        scope: CopyScope,
        layout: &Layout,
    ) -> CopyShape {
        match axis {
            LineAxis::Column => CopyShape {
                rows: row_runs(RowIdx::default(), RowIdx::LAST, scope, layout),
                cols: runs
                    .iter()
                    .flat_map(|run| {
                        let first = ColIdx::clamped(i64::from(run.first));
                        let last = ColIdx::clamped(i64::from(run.last));
                        col_runs(first, last, scope, layout)
                    })
                    .collect(),
            },
            LineAxis::Row => CopyShape {
                rows: runs
                    .iter()
                    .flat_map(|run| {
                        let first = RowIdx::clamped(i64::from(run.first));
                        let last = RowIdx::clamped(i64::from(run.last));
                        row_runs(first, last, scope, layout)
                    })
                    .collect(),
                cols: col_runs(ColIdx::default(), ColIdx::LAST, scope, layout),
            },
        }
    }

    pub fn whole(range: Range) -> CopyShape {
        CopyShape {
            rows: vec![(range.start.row, range.end.row)],
            cols: vec![(range.start.col, range.end.col)],
        }
    }

    // What of the shape lies inside the used area; the lines past it hold nothing to copy.
    pub fn within(&self, end: CellPos) -> CopyShape {
        CopyShape {
            rows: self
                .rows
                .iter()
                .filter(|(first, _)| *first <= end.row)
                .map(|(first, last)| (*first, (*last).min(end.row)))
                .collect(),
            cols: self
                .cols
                .iter()
                .filter(|(first, _)| *first <= end.col)
                .map(|(first, last)| (*first, (*last).min(end.col)))
                .collect(),
        }
    }

    // Where a copy of `range` lands, of which `used` holds the cells inside the used area. Whole
    // lines that leave hidden cells out are no longer as long as the sheet: they end where their
    // values do.
    pub fn landing(&self, range: Range, used: &CopyShape) -> CopyShape {
        let shorter_cols = range.rows() == MAX_ROWS && self.row_count() < MAX_ROWS;
        let shorter_rows = range.cols() == MAX_COLS && self.col_count() < MAX_COLS;
        CopyShape {
            rows: if shorter_cols { &used.rows } else { &self.rows }.clone(),
            cols: if shorter_rows { &used.cols } else { &self.cols }.clone(),
        }
    }

    // Rows the filter hides stay out of a copy and a cut, as in Excel. Both lists are sorted,
    // so one pass over them is enough however many runs there are.
    pub fn leaving_out_rows(&self, hidden: &[(RowIdx, RowIdx)]) -> CopyShape {
        let mut rows = Vec::with_capacity(self.rows.len());
        let mut earliest = 0;
        for &(first, last) in &self.rows {
            while hidden.get(earliest).is_some_and(|(_, to)| *to < first) {
                earliest += 1;
            }
            let mut start = first;
            let mut covered = false;
            for &(from, to) in hidden[earliest..]
                .iter()
                .take_while(|(from, _)| *from <= last)
            {
                if from > start {
                    rows.push((start, from.offset(-1)));
                }
                if to >= last {
                    covered = true;
                    break;
                }
                start = start.max(to.offset(1));
            }
            if !covered {
                rows.push((start, last));
            }
        }
        CopyShape {
            rows,
            cols: self.cols.clone(),
        }
    }

    pub fn first_cell(&self) -> Option<CellPos> {
        let (row, _) = self.rows.first()?;
        let (col, _) = self.cols.first()?;
        Some(CellPos::new(*row, *col))
    }

    // The number of rectangles `blocks` would build, known without building them.
    pub fn touches(&self, range: Range) -> bool {
        let rows = self
            .rows
            .iter()
            .any(|(first, last)| *first <= range.end.row && range.start.row <= *last);
        let cols = self
            .cols
            .iter()
            .any(|(first, last)| *first <= range.end.col && range.start.col <= *last);
        rows && cols
    }

    // What `block_count` would be without the hidden lines, known without collecting a run for
    // each of them. The rows a filter hides are hidden in the layout too.
    pub fn shown_block_count(
        &self,
        scope: CopyScope,
        layout: &Layout,
        filtered_out: &[(RowIdx, RowIdx)],
    ) -> u64 {
        let rows = self.rows.iter().map(|&(first, last)| match scope {
            CopyScope::Plain => runs_left(first, last, filtered_out),
            CopyScope::VisibleOnly => layout.shown_row_run_count(first, last),
        });
        let cols = self.cols.iter().map(|&(first, last)| match scope {
            CopyScope::Plain => 1,
            CopyScope::VisibleOnly => layout.shown_col_run_count(first, last),
        });
        rows.sum::<usize>() as u64 * cols.sum::<usize>() as u64
    }

    pub fn block_count(&self) -> u64 {
        self.rows.len() as u64 * self.cols.len() as u64
    }

    pub fn cell_count(&self) -> u64 {
        u64::from(self.row_count()) * u64::from(self.col_count())
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty() || self.cols.is_empty()
    }

    pub fn row_count(&self) -> u32 {
        self.rows
            .iter()
            .map(|(first, last)| last.get() - first.get() + 1)
            .sum()
    }

    pub fn col_count(&self) -> u16 {
        self.cols
            .iter()
            .map(|(first, last)| last.get() - first.get() + 1)
            .sum()
    }

    pub fn rows(&self) -> impl Iterator<Item = RowIdx> + '_ {
        self.rows.iter().flat_map(|(first, last)| {
            (first.get()..=last.get()).map(|row| RowIdx::clamped(row.into()))
        })
    }

    pub fn cols(&self) -> impl Iterator<Item = ColIdx> + '_ {
        self.cols.iter().flat_map(|(first, last)| {
            (first.get()..=last.get()).map(|col| ColIdx::clamped(col.into()))
        })
    }

    pub fn blocks(&self) -> Vec<Block> {
        let mut blocks = Vec::new();
        let mut row_offset = 0;
        for (first_row, last_row) in &self.rows {
            let mut col_offset = 0;
            for (first_col, last_col) in &self.cols {
                blocks.push(Block {
                    source: Range::new(
                        CellPos::new(*first_row, *first_col),
                        CellPos::new(*last_row, *last_col),
                    ),
                    row_offset,
                    col_offset,
                });
                col_offset += last_col.get() - first_col.get() + 1;
            }
            row_offset += last_row.get() - first_row.get() + 1;
        }
        blocks
    }
}

// The runs of `first` to `last` once `hidden`, sorted and with a gap between its runs, is out.
fn runs_left(first: RowIdx, last: RowIdx, hidden: &[(RowIdx, RowIdx)]) -> usize {
    let from = hidden.partition_point(|(_, end)| *end < first);
    let to = hidden.partition_point(|(start, _)| *start <= last);
    let inside = hidden.get(from..to).unwrap_or_default();
    let at_the_start = inside.first().is_some_and(|(start, _)| *start <= first);
    let at_the_end = inside.last().is_some_and(|(_, end)| *end >= last);
    inside.len() + 1 - usize::from(at_the_start) - usize::from(at_the_end)
}

fn row_runs(
    first: RowIdx,
    last: RowIdx,
    scope: CopyScope,
    layout: &Layout,
) -> Vec<(RowIdx, RowIdx)> {
    match scope {
        CopyScope::Plain => vec![(first, last)],
        CopyScope::VisibleOnly => layout.shown_row_runs(first, last),
    }
}

fn col_runs(
    first: ColIdx,
    last: ColIdx,
    scope: CopyScope,
    layout: &Layout,
) -> Vec<(ColIdx, ColIdx)> {
    match scope {
        CopyScope::Plain => vec![(first, last)],
        CopyScope::VisibleOnly => layout.shown_col_runs(first, last),
    }
}

// Select Visible Cells Only marks the current selection; the workspace clears the mark
// whenever the selection changes, even to the same cells.
#[derive(Debug, Default)]
pub struct VisibleMark(bool);

impl VisibleMark {
    pub fn set(&mut self) {
        self.0 = true;
    }

    pub fn clear(&mut self) {
        self.0 = false;
    }

    pub fn copy_scope(&self) -> CopyScope {
        if self.0 {
            CopyScope::VisibleOnly
        } else {
            CopyScope::Plain
        }
    }
}

#[cfg(test)]
pub fn layout_hiding(rows: &[u32], cols: &[u16]) -> Layout {
    use zenkai_types::{ColumnSpan, SheetSizes};
    Layout::from_sizes(&SheetSizes {
        columns: cols
            .iter()
            .map(|col| ColumnSpan {
                first: ColIdx::clamped(i64::from(*col)),
                last: ColIdx::clamped(i64::from(*col)),
                width: 0.0,
            })
            .collect(),
        rows: rows
            .iter()
            .map(|row| (RowIdx::clamped(i64::from(*row)), 0.0))
            .collect(),
        ..SheetSizes::default()
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn range(text: &str) -> Range {
        Range::parse_a1(text).unwrap()
    }

    fn row_numbers(shape: &CopyShape) -> Vec<u32> {
        shape.rows().map(|row| row.get() + 1).collect()
    }

    fn col_numbers(shape: &CopyShape) -> Vec<u16> {
        shape.cols().map(|col| col.get() + 1).collect()
    }

    #[test]
    fn hidden_rows_in_the_middle_leave_seven_of_ten() {
        let layout = layout_hiding(&[2, 3, 4], &[]);
        let shape = CopyShape::of(range("A1:A10"), CopyScope::VisibleOnly, &layout);
        assert_eq!(shape.row_count(), 7);
        assert_eq!(row_numbers(&shape), vec![1, 2, 6, 7, 8, 9, 10]);
        assert_eq!(shape.col_count(), 1);
    }

    #[test]
    fn hidden_rows_at_the_edges_are_dropped() {
        let layout = layout_hiding(&[0, 1, 9], &[]);
        let shape = CopyShape::of(range("A1:A10"), CopyScope::VisibleOnly, &layout);
        assert_eq!(row_numbers(&shape), vec![3, 4, 5, 6, 7, 8, 9]);
        assert_eq!(shape.blocks().len(), 1);
    }

    #[test]
    fn hidden_columns_are_dropped() {
        let layout = layout_hiding(&[], &[1, 3]);
        let shape = CopyShape::of(range("A1:E2"), CopyScope::VisibleOnly, &layout);
        assert_eq!(col_numbers(&shape), vec![1, 3, 5]);
        assert_eq!(shape.row_count(), 2);
        assert_eq!(shape.col_count(), 3);
    }

    #[test]
    fn rows_and_columns_hidden_together_leave_one_block_per_pair_of_runs() {
        let layout = layout_hiding(&[1], &[1]);
        let shape = CopyShape::of(range("A1:C3"), CopyScope::VisibleOnly, &layout);
        let blocks: Vec<(Range, u32, u16)> = shape
            .blocks()
            .into_iter()
            .map(|block| (block.source, block.row_offset, block.col_offset))
            .collect();
        assert_eq!(
            blocks,
            vec![
                (range("A1"), 0, 0),
                (range("C1"), 0, 1),
                (range("A3"), 1, 0),
                (range("C3"), 1, 1),
            ]
        );
    }

    #[test]
    fn every_row_hidden_leaves_nothing() {
        let layout = layout_hiding(&[0, 1, 2], &[]);
        let shape = CopyShape::of(range("A1:B3"), CopyScope::VisibleOnly, &layout);
        assert!(shape.is_empty());
        assert_eq!(shape.row_count(), 0);
    }

    #[test]
    fn every_column_hidden_leaves_nothing() {
        let layout = layout_hiding(&[], &[0, 1]);
        let shape = CopyShape::of(range("A1:B3"), CopyScope::VisibleOnly, &layout);
        assert!(shape.is_empty());
        assert_eq!(shape.col_count(), 0);
    }

    #[test]
    fn nothing_hidden_is_the_whole_selection_as_one_block() {
        let layout = layout_hiding(&[], &[]);
        let selection = range("B2:D5");
        let shape = CopyShape::of(selection, CopyScope::VisibleOnly, &layout);
        assert_eq!(
            shape.blocks(),
            vec![Block {
                source: selection,
                row_offset: 0,
                col_offset: 0
            }]
        );
        assert_eq!(shape, CopyShape::of(selection, CopyScope::Plain, &layout));
    }

    #[test]
    fn a_plain_copy_takes_manually_hidden_lines() {
        let layout = layout_hiding(&[2, 3, 4], &[1]);
        let shape = CopyShape::of(range("A1:C10"), CopyScope::Plain, &layout);
        assert_eq!(shape.row_count(), 10);
        assert_eq!(shape.col_count(), 3);
        assert_eq!(shape.blocks().len(), 1);
    }

    #[test]
    fn a_plain_copy_leaves_out_the_rows_a_filter_hides() {
        let layout = layout_hiding(&[], &[]);
        let shape = CopyShape::of(range("A1:B10"), CopyScope::Plain, &layout);
        let hidden = [
            (RowIdx::clamped(2), RowIdx::clamped(4)),
            (RowIdx::clamped(7), RowIdx::clamped(9)),
        ];
        let kept = shape.leaving_out_rows(&hidden);
        assert_eq!(row_numbers(&kept), vec![1, 2, 6, 7]);
        assert_eq!(kept.blocks().len(), 2);
        assert_eq!(kept.col_count(), 2);
    }

    #[test]
    fn a_filter_hiding_the_edges_leaves_one_block() {
        let layout = layout_hiding(&[], &[]);
        let shape = CopyShape::of(range("A1:A10"), CopyScope::Plain, &layout);
        let kept = shape.leaving_out_rows(&[(RowIdx::clamped(0), RowIdx::clamped(2))]);
        assert_eq!(row_numbers(&kept), vec![4, 5, 6, 7, 8, 9, 10]);
        assert_eq!(kept.blocks().len(), 1);
        let none = shape.leaving_out_rows(&[(RowIdx::clamped(0), RowIdx::clamped(9))]);
        assert!(none.is_empty());
    }

    #[test]
    fn a_hidden_run_spanning_several_row_runs_and_a_run_inside_one_are_both_left_out() {
        let layout = layout_hiding(&[4, 5], &[]);
        let shape = CopyShape::of(range("A1:A12"), CopyScope::VisibleOnly, &layout);
        let hidden = [
            (RowIdx::clamped(1), RowIdx::clamped(6)),
            (RowIdx::clamped(8), RowIdx::clamped(8)),
            (RowIdx::clamped(10), RowIdx::clamped(30)),
        ];
        assert_eq!(
            row_numbers(&shape.leaving_out_rows(&hidden)),
            vec![1, 8, 10]
        );
    }

    #[test]
    fn a_filter_that_hides_nothing_in_the_selection_changes_nothing() {
        let layout = layout_hiding(&[], &[]);
        let shape = CopyShape::of(range("A1:A5"), CopyScope::Plain, &layout);
        assert_eq!(
            shape.leaving_out_rows(&[(RowIdx::clamped(20), RowIdx::clamped(30))]),
            shape
        );
        assert_eq!(shape.leaving_out_rows(&[]), shape);
    }

    #[test]
    fn within_cuts_runs_at_the_end_of_the_used_area() {
        let layout = layout_hiding(&[2], &[]);
        let shape = CopyShape::of(range("A1:C10"), CopyScope::VisibleOnly, &layout);
        let used = shape.within(CellPos::parse_a1("B5").unwrap());
        assert_eq!(row_numbers(&used), vec![1, 2, 4, 5]);
        assert_eq!(col_numbers(&used), vec![1, 2]);
        assert_eq!(used.cell_count(), 8);
        assert_eq!(
            shape.within(CellPos::parse_a1("A1").unwrap()).cell_count(),
            1
        );
    }

    #[test]
    fn within_is_empty_when_the_shape_starts_past_the_used_area() {
        let shape = CopyShape::whole(range("D4:E6"));
        assert!(shape.within(CellPos::parse_a1("C9").unwrap()).is_empty());
        assert!(shape.within(CellPos::parse_a1("E3").unwrap()).is_empty());
    }

    #[test]
    fn a_marked_selection_copies_the_visible_cells_until_the_mark_clears() {
        let mut mark = VisibleMark::default();
        assert_eq!(mark.copy_scope(), CopyScope::Plain);
        mark.set();
        assert_eq!(mark.copy_scope(), CopyScope::VisibleOnly);
        mark.clear();
        assert_eq!(mark.copy_scope(), CopyScope::Plain);
    }

    #[test]
    fn block_count_is_the_product_of_the_runs_without_building_blocks() {
        let hidden_rows: Vec<u32> = (0..40_000).filter(|row| row % 2 == 1).collect();
        let hidden_cols: Vec<u16> = (0..200).filter(|col| col % 2 == 1).collect();
        let layout = layout_hiding(&hidden_rows, &hidden_cols);
        let shape = CopyShape::of(range("A1:GR40000"), CopyScope::VisibleOnly, &layout);
        assert_eq!(shape.block_count(), 20_000 * 100);
        assert_eq!(shape.row_count(), 20_000);
        assert_eq!(shape.col_count(), 100);
    }

    proptest! {
        #[test]
        fn the_runs_are_counted_as_they_would_be_collected(
            hidden_rows in prop::collection::btree_set(0..14_u32, 0..14),
            hidden_cols in prop::collection::btree_set(0..6_u16, 0..6),
            filtered in prop::collection::btree_set(0..14_u32, 0..14),
            rows in (0..12_i64, 0..12_i64),
            cols in (0..6_i64, 0..6_i64),
        ) {
            let filtered: Vec<u32> = filtered.intersection(&hidden_rows).copied().collect();
            let filtered_out: Vec<(RowIdx, RowIdx)> = filtered
                .chunk_by(|row, next| row + 1 == *next)
                .map(|run| (run[0], run[run.len() - 1]))
                .map(|(first, last)| (RowIdx::clamped(first.into()), RowIdx::clamped(last.into())))
                .collect();
            let hidden_rows: Vec<u32> = hidden_rows.into_iter().collect();
            let hidden_cols: Vec<u16> = hidden_cols.into_iter().collect();
            let layout = layout_hiding(&hidden_rows, &hidden_cols);
            let corner = |row, col| CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col));
            let selected = Range::new(corner(rows.0, cols.0), corner(rows.1, cols.1));
            for scope in [CopyScope::Plain, CopyScope::VisibleOnly] {
                let collected =
                    CopyShape::of(selected, scope, &layout).leaving_out_rows(&filtered_out);
                let counted =
                    CopyShape::whole(selected).shown_block_count(scope, &layout, &filtered_out);
                prop_assert_eq!(counted, collected.block_count());
            }
        }
    }

    #[test]
    fn several_whole_columns_paste_side_by_side_without_the_gap_between_them() {
        let layout = layout_hiding(&[], &[]);
        let runs = [
            Lines::of(LineAxis::Column, range("B1:C1048576")),
            Lines::of(LineAxis::Column, range("F1:F1048576")),
        ];
        let shape = CopyShape::of_lines(LineAxis::Column, &runs, CopyScope::Plain, &layout);
        assert_eq!(col_numbers(&shape), vec![2, 3, 6]);
        assert_eq!(shape.row_count(), 1_048_576);
        assert_eq!(shape.block_count(), 2);
        let offsets: Vec<(Range, u32, u16)> = shape
            .blocks()
            .into_iter()
            .map(|block| (block.source, block.row_offset, block.col_offset))
            .collect();
        assert_eq!(
            offsets,
            vec![(range("B1:C1048576"), 0, 0), (range("F1:F1048576"), 0, 2)]
        );
    }

    #[test]
    fn several_whole_rows_stack_and_visible_only_leaves_hidden_lines_out() {
        let layout = layout_hiding(&[2], &[1]);
        let runs = [
            Lines::of(LineAxis::Row, range("A2:XFD4")),
            Lines::of(LineAxis::Row, range("A8:XFD8")),
        ];
        let plain = CopyShape::of_lines(LineAxis::Row, &runs, CopyScope::Plain, &layout);
        assert_eq!(row_numbers(&plain), vec![2, 3, 4, 8]);
        assert_eq!(plain.col_count(), 16_384);
        let visible = CopyShape::of_lines(LineAxis::Row, &runs, CopyScope::VisibleOnly, &layout);
        assert_eq!(row_numbers(&visible), vec![2, 4, 8]);
        assert_eq!(visible.col_count(), 16_383);
    }

    #[test]
    fn the_first_cell_is_the_first_visible_one() {
        let layout = layout_hiding(&[0, 1], &[0]);
        let shape = CopyShape::of(range("A1:C5"), CopyScope::VisibleOnly, &layout);
        assert_eq!(shape.first_cell(), CellPos::parse_a1("B3"));
        let hidden = layout_hiding(&[0, 1, 2, 3, 4], &[]);
        let shape = CopyShape::of(range("A1:C5"), CopyScope::VisibleOnly, &hidden);
        assert_eq!(shape.first_cell(), None);
    }
}

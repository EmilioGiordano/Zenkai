use std::collections::BTreeMap;

use zenkai_types::{
    ColIdx, DEFAULT_COL_WIDTH, DEFAULT_ROW_HEIGHT, MAX_COLS, MAX_ROWS, RowIdx, SheetSizes,
};

// Enough for any real window; a size that is tiny but positive must not make a viewport
// fill with millions of lines.
const MAX_SHOWN_LINES: usize = 4096;

// Hidden lines are stored as maximal runs (start to end), so skipping one is a lookup
// instead of a walk over every hidden index.
#[derive(Clone, Debug)]
struct Lines {
    sizes: BTreeMap<u32, f32>,
    hidden: BTreeMap<u32, u32>,
    // The runs of `hidden` in order; stale until `recount` runs after a change to `hidden`.
    counted: Vec<CountedRun>,
    default: f32,
    count: u32,
}

// A hidden run with the hidden lines before it, so counting the shown lines up to any index
// is a binary search instead of a walk over every run.
#[derive(Clone, Copy, Debug)]
struct CountedRun {
    start: u32,
    end: u32,
    hidden_before: u32,
}

impl Lines {
    fn new(default: f32, count: u32) -> Lines {
        Lines {
            sizes: BTreeMap::new(),
            hidden: BTreeMap::new(),
            counted: Vec::new(),
            default,
            count,
        }
    }

    fn recount(&mut self) {
        self.counted.clear();
        self.counted.reserve(self.hidden.len());
        let mut hidden_before = 0;
        for (&start, &end) in &self.hidden {
            self.counted.push(CountedRun {
                start,
                end,
                hidden_before,
            });
            hidden_before += end - start + 1;
        }
    }

    // How many shown lines come before `index`, which may be `count`.
    fn shown_count_before(&self, index: u32) -> u32 {
        let earlier = self.counted.partition_point(|run| run.start < index);
        let hidden = earlier
            .checked_sub(1)
            .and_then(|at| self.counted.get(at))
            .map_or(0, |run| {
                run.hidden_before + run.end.min(index - 1) - run.start + 1
            });
        index - hidden
    }

    // The shown line that has `ordinal` shown lines before it.
    fn nth_shown(&self, ordinal: u32) -> Option<u32> {
        let wholly_before = self
            .counted
            .partition_point(|run| run.start - run.hidden_before <= ordinal);
        let hidden = wholly_before
            .checked_sub(1)
            .and_then(|at| self.counted.get(at))
            .map_or(0, |run| run.hidden_before + run.end - run.start + 1);
        let index = ordinal.checked_add(hidden)?;
        (index < self.count).then_some(index)
    }

    fn run_containing(&self, index: u32) -> Option<(u32, u32)> {
        let (&start, &end) = self.hidden.range(..=index).next_back()?;
        (end >= index).then_some((start, end))
    }

    fn size(&self, index: u32) -> f32 {
        if self.run_containing(index).is_some() {
            return 0.0;
        }
        self.sizes.get(&index).copied().unwrap_or(self.default)
    }

    // A file can carry negative or non-finite sizes; they hide the line like a zero does.
    fn set(&mut self, index: u32, size: f32) {
        if is_shown(size) {
            self.show(index);
            self.sizes.insert(index, size);
        } else {
            self.hide_range(index, index);
        }
    }

    // A drag calls this every frame; only a change of the hidden set pays for a recount.
    fn resize(&mut self, index: u32, size: f32) {
        let was_hidden = self.run_containing(index).is_some();
        self.set(index, size);
        if was_hidden != !is_shown(size) {
            self.recount();
        }
    }

    fn hide_range(&mut self, first: u32, last: u32) {
        if first > last {
            return;
        }
        let last_run = self.hidden.last_key_value().map(copied_run);
        if last_run.is_none_or(|(_, prev_end)| prev_end.saturating_add(1) < first) {
            remove_sizes_in(&mut self.sizes, first, last);
            self.hidden.insert(first, last);
            return;
        }
        if let Some((prev_start, prev_end)) = last_run
            && first >= prev_start
        {
            if prev_end < last {
                remove_sizes_in(&mut self.sizes, prev_end + 1, last);
                self.hidden.insert(prev_start, last);
            }
            return;
        }
        let mut start = first;
        let mut end = last;
        let before = self.hidden.range(..=first).next_back().map(copied_run);
        if let Some((run_start, run_end)) = before
            && run_end >= first.saturating_sub(1)
        {
            if run_end >= last {
                return;
            }
            start = run_start;
        }
        remove_sizes_in(&mut self.sizes, first, last);
        let upper = last.saturating_add(1);
        while let Some((next_start, next_end)) =
            self.hidden.range(first..=upper).next().map(copied_run)
        {
            self.hidden.remove(&next_start);
            end = end.max(next_end);
        }
        self.hidden.insert(start, end);
    }

    fn show(&mut self, index: u32) {
        let Some((start, end)) = self.run_containing(index) else {
            return;
        };
        self.hidden.remove(&start);
        if start < index {
            self.hidden.insert(start, index - 1);
        }
        if index < end {
            self.hidden.insert(index + 1, end);
        }
    }

    fn next_shown(&self, from: u32) -> Option<u32> {
        let index = self.run_containing(from).map_or(from, |(_, end)| end + 1);
        (index < self.count).then_some(index)
    }

    fn prev_shown(&self, from: u32) -> Option<u32> {
        match self.run_containing(from) {
            Some((start, _)) => start.checked_sub(1),
            None => Some(from),
        }
    }

    fn shown_filling(&self, first: u32, extent: f32) -> Vec<u32> {
        let mut shown = Vec::new();
        let mut filled = 0.0;
        let mut next = first;
        while filled < extent
            && shown.len() < MAX_SHOWN_LINES
            && let Some(index) = self.next_shown(next)
        {
            filled += self.size(index);
            shown.push(index);
            next = index + 1;
        }
        shown
    }

    // Maximal runs of lines that take space between `first` and `last`, both included.
    fn shown_runs(&self, first: u32, last: u32) -> Vec<(u32, u32)> {
        let mut runs = Vec::new();
        let mut next = first;
        while next <= last
            && let Some(start) = self.next_shown(next)
            && start <= last
        {
            let run_end = self
                .hidden
                .range(start..)
                .next()
                .map_or(last, |(&hidden_start, _)| (hidden_start - 1).min(last));
            runs.push((start, run_end));
            next = run_end + 1;
        }
        runs
    }

    // How many runs `shown_runs` would give, by binary search.
    fn shown_run_count(&self, first: u32, last: u32) -> usize {
        let from = self.counted.partition_point(|run| run.end < first);
        let to = self.counted.partition_point(|run| run.start <= last);
        let inside = self.counted.get(from..to).unwrap_or_default();
        let at_the_start = inside.first().is_some_and(|run| run.start <= first);
        let at_the_end = inside.last().is_some_and(|run| run.end >= last);
        inside.len() + 1 - usize::from(at_the_start) - usize::from(at_the_end)
    }

    fn shown_after(&self, last: u32, count: u32) -> Vec<u32> {
        let mut shown = Vec::new();
        let mut next = last + 1;
        while shown.len() < count as usize
            && let Some(index) = self.next_shown(next)
        {
            shown.push(index);
            next = index + 1;
        }
        shown
    }

    fn shown_before(&self, first: u32, count: u32, floor: u32) -> Vec<u32> {
        let mut shown = Vec::new();
        let mut upper = first;
        while shown.len() < count as usize
            && let Some(before) = upper.checked_sub(1)
            && let Some(index) = self.prev_shown(before)
            && index >= floor
        {
            shown.push(index);
            upper = index;
        }
        shown.reverse();
        shown
    }

    // The first line to scroll to so that `last` ends inside `extent`, never before `floor`.
    fn first_ending_at(&self, last: u32, extent: f32, floor: u32) -> u32 {
        let mut first = last;
        let mut filled = self.size(last);
        let mut steps = 0;
        while steps < MAX_SHOWN_LINES
            && let Some(before) = first.checked_sub(1)
            && let Some(index) = self.prev_shown(before)
            && index >= floor
            && filled + self.size(index) <= extent
        {
            filled += self.size(index);
            first = index;
            steps += 1;
        }
        first
    }

    fn index_at(&self, first: u32, offset: f32) -> u32 {
        let mut edge = 0.0;
        let mut index = first;
        loop {
            let Some(shown) = self.next_shown(index) else {
                return self.count - 1;
            };
            edge += self.size(shown);
            if offset < edge || shown == self.count - 1 {
                return shown;
            }
            index = shown + 1;
        }
    }
}

#[derive(Clone, Debug)]
pub struct Layout {
    columns: Lines,
    rows: Lines,
}

impl Default for Layout {
    fn default() -> Layout {
        Layout {
            columns: Lines::new(DEFAULT_COL_WIDTH, u32::from(MAX_COLS)),
            rows: Lines::new(DEFAULT_ROW_HEIGHT, MAX_ROWS),
        }
    }
}

impl Layout {
    pub fn from_sizes(sizes: &SheetSizes) -> Layout {
        let mut layout = Layout::default();
        // A file can carry a default that is negative or not a number.
        let usable = |size: &f32| is_shown(*size);
        if let Some(width) = sizes.default_column_width.filter(usable) {
            layout.columns.default = width;
        }
        if let Some(height) = sizes.default_row_height.filter(usable) {
            layout.rows.default = height;
        }
        for span in &sizes.columns {
            let first = u32::from(span.first.get());
            let last = u32::from(span.last.get());
            if is_shown(span.width) {
                for col in first..=last {
                    layout.columns.set(col, span.width);
                }
            } else {
                layout.columns.hide_range(first, last);
            }
        }
        let mut hidden_run: Option<(u32, u32)> = None;
        for &(row, height) in &sizes.rows {
            let index = row.get();
            if is_shown(height) {
                if let Some((first, last)) = hidden_run.take() {
                    layout.rows.hide_range(first, last);
                }
                layout.rows.set(index, height);
            } else if let Some((first, last)) = hidden_run {
                if last.checked_add(1) == Some(index) {
                    hidden_run = Some((first, index));
                } else if index.checked_add(1) == Some(first) {
                    hidden_run = Some((index, last));
                } else if !(first..=last).contains(&index) {
                    layout.rows.hide_range(first, last);
                    hidden_run = Some((index, index));
                }
            } else {
                hidden_run = Some((index, index));
            }
        }
        if let Some((first, last)) = hidden_run {
            layout.rows.hide_range(first, last);
        }
        layout.columns.recount();
        layout.rows.recount();
        layout
    }

    pub fn col_width(&self, col: ColIdx) -> f32 {
        self.columns.size(u32::from(col.get()))
    }

    pub fn row_height(&self, row: RowIdx) -> f32 {
        self.rows.size(row.get())
    }

    pub fn shown_cols(&self, left: ColIdx, width: f32) -> Vec<ColIdx> {
        let shown = self.columns.shown_filling(u32::from(left.get()), width);
        shown.into_iter().map(col_of).collect()
    }

    pub fn shown_rows(&self, top: RowIdx, height: f32) -> Vec<RowIdx> {
        let shown = self.rows.shown_filling(top.get(), height);
        shown.into_iter().map(row_of).collect()
    }

    pub fn shown_row_runs(&self, first: RowIdx, last: RowIdx) -> Vec<(RowIdx, RowIdx)> {
        let runs = self.rows.shown_runs(first.get(), last.get());
        runs.into_iter()
            .map(|(start, end)| (row_of(start), row_of(end)))
            .collect()
    }

    pub fn shown_col_runs(&self, first: ColIdx, last: ColIdx) -> Vec<(ColIdx, ColIdx)> {
        let runs = self
            .columns
            .shown_runs(u32::from(first.get()), u32::from(last.get()));
        runs.into_iter()
            .map(|(start, end)| (col_of(start), col_of(end)))
            .collect()
    }

    pub fn shown_row_run_count(&self, first: RowIdx, last: RowIdx) -> usize {
        self.rows.shown_run_count(first.get(), last.get())
    }

    pub fn shown_col_run_count(&self, first: ColIdx, last: ColIdx) -> usize {
        self.columns
            .shown_run_count(u32::from(first.get()), u32::from(last.get()))
    }

    pub fn cols_before(&self, col: ColIdx, count: u32, floor: ColIdx) -> Vec<ColIdx> {
        let shown = self
            .columns
            .shown_before(u32::from(col.get()), count, u32::from(floor.get()));
        shown.into_iter().map(col_of).collect()
    }

    pub fn rows_before(&self, row: RowIdx, count: u32, floor: RowIdx) -> Vec<RowIdx> {
        let shown = self.rows.shown_before(row.get(), count, floor.get());
        shown.into_iter().map(row_of).collect()
    }

    pub fn col_ending_at(&self, last: ColIdx, width: f32, floor: ColIdx) -> ColIdx {
        let first =
            self.columns
                .first_ending_at(u32::from(last.get()), width, u32::from(floor.get()));
        col_of(first)
    }

    pub fn row_ending_at(&self, last: RowIdx, height: f32, floor: RowIdx) -> RowIdx {
        row_of(self.rows.first_ending_at(last.get(), height, floor.get()))
    }

    pub fn cols_after(&self, col: ColIdx, count: u32) -> Vec<ColIdx> {
        let shown = self.columns.shown_after(u32::from(col.get()), count);
        shown.into_iter().map(col_of).collect()
    }

    // The first line that takes space at or after the given one, so a scroll origin never
    // rests inside a hidden run.
    pub fn row_from(&self, row: RowIdx) -> RowIdx {
        self.rows.next_shown(row.get()).map_or(row, row_of)
    }

    pub fn col_from(&self, col: ColIdx) -> ColIdx {
        self.columns
            .next_shown(u32::from(col.get()))
            .map_or(col, col_of)
    }

    pub fn rows_after(&self, row: RowIdx, count: u32) -> Vec<RowIdx> {
        let shown = self.rows.shown_after(row.get(), count);
        shown.into_iter().map(row_of).collect()
    }

    pub fn col_at(&self, left: ColIdx, x: f32) -> ColIdx {
        col_of(self.columns.index_at(u32::from(left.get()), x))
    }

    pub fn row_at(&self, top: RowIdx, y: f32) -> RowIdx {
        row_of(self.rows.index_at(top.get(), y))
    }

    pub fn set_col_width(&mut self, col: ColIdx, width: f32) {
        self.columns.resize(u32::from(col.get()), width);
    }

    pub fn set_row_height(&mut self, row: RowIdx, height: f32) {
        self.rows.resize(row.get(), height);
    }

    // Scroll positions count shown lines only, so hidden ones take no room on a scrollbar.
    pub fn row_ordinal(&self, row: RowIdx) -> u32 {
        self.rows.shown_count_before(row.get())
    }

    pub fn shown_rows_through(&self, row: RowIdx) -> u32 {
        self.rows.shown_count_before(row.get() + 1)
    }

    pub fn row_at_ordinal(&self, ordinal: u32) -> Option<RowIdx> {
        self.rows.nth_shown(ordinal).map(row_of)
    }

    pub fn col_ordinal(&self, col: ColIdx) -> u32 {
        self.columns.shown_count_before(u32::from(col.get()))
    }

    pub fn shown_cols_through(&self, col: ColIdx) -> u32 {
        self.columns.shown_count_before(u32::from(col.get()) + 1)
    }

    pub fn col_at_ordinal(&self, ordinal: u32) -> Option<ColIdx> {
        self.columns.nth_shown(ordinal).map(col_of)
    }
}

fn is_shown(size: f32) -> bool {
    size.is_finite() && size > 0.0
}

fn copied_run((&start, &end): (&u32, &u32)) -> (u32, u32) {
    (start, end)
}

fn remove_sizes_in(sizes: &mut BTreeMap<u32, f32>, first: u32, last: u32) {
    while let Some(index) = sizes.range(first..=last).next().map(|(&index, _)| index) {
        sizes.remove(&index);
    }
}

fn col_of(index: u32) -> ColIdx {
    ColIdx::clamped(i64::from(index))
}

fn row_of(index: u32) -> RowIdx {
    RowIdx::clamped(i64::from(index))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use zenkai_types::ColumnSpan;

    use super::*;

    #[test]
    fn resizing_a_shown_line_leaves_the_hidden_counts_alone() {
        let mut layout = Layout::default();
        let hidden = RowIdx::new(3).unwrap();
        let shown = RowIdx::new(10).unwrap();
        layout.set_row_height(hidden, 0.0);
        layout.rows.counted.clear();
        layout.set_row_height(shown, 30.0);
        layout.set_row_height(hidden, 0.0);
        assert!(layout.rows.counted.is_empty());
        layout.set_row_height(RowIdx::new(5).unwrap(), 0.0);
        assert_eq!(layout.rows.counted.len(), 2);
        assert_eq!(layout.row_ordinal(shown), 8);
        layout.rows.counted.clear();
        layout.set_row_height(hidden, 20.0);
        assert_eq!(layout.rows.counted.len(), 1);
    }

    #[test]
    fn hit_test_respects_custom_widths() {
        let sizes = SheetSizes {
            columns: vec![ColumnSpan {
                first: ColIdx::new(1).unwrap(),
                last: ColIdx::new(2).unwrap(),
                width: 100.0,
            }],
            rows: vec![(RowIdx::new(0).unwrap(), 40.0)],
            ..SheetSizes::default()
        };
        let layout = Layout::from_sizes(&sizes);
        let left = ColIdx::new(0).unwrap();
        assert_eq!(layout.col_at(left, 63.0).get(), 0);
        assert_eq!(layout.col_at(left, 65.0).get(), 1);
        assert_eq!(layout.col_at(left, 263.0).get(), 2);
        assert_eq!(layout.col_at(left, 265.0).get(), 3);
        let top = RowIdx::new(0).unwrap();
        assert_eq!(layout.row_at(top, 39.0).get(), 0);
        assert_eq!(layout.row_at(top, 41.0).get(), 1);
        assert_eq!(layout.shown_rows(top, 100.0).len(), 4);
    }

    #[test]
    fn a_sheet_default_sets_every_line_without_an_entry() {
        let sizes = SheetSizes {
            columns: vec![ColumnSpan {
                first: ColIdx::new(1).unwrap(),
                last: ColIdx::new(1).unwrap(),
                width: 100.0,
            }],
            rows: vec![(RowIdx::new(1).unwrap(), 0.0)],
            default_column_width: Some(145.0),
            default_row_height: Some(30.0),
        };
        let layout = Layout::from_sizes(&sizes);
        assert_eq!(layout.col_width(ColIdx::new(0).unwrap()), 145.0);
        assert_eq!(layout.col_width(ColIdx::new(1).unwrap()), 100.0);
        assert_eq!(layout.row_height(RowIdx::new(0).unwrap()), 30.0);
        assert_eq!(layout.row_height(RowIdx::new(1).unwrap()), 0.0);
        let top = RowIdx::new(0).unwrap();
        assert_eq!(layout.row_at(top, 31.0).get(), 2);
    }

    #[test]
    fn a_default_that_is_not_a_size_is_ignored() {
        for bad in [0.0, -3.0, f32::NAN, f32::INFINITY] {
            let layout = Layout::from_sizes(&SheetSizes {
                default_column_width: Some(bad),
                default_row_height: Some(bad),
                ..SheetSizes::default()
            });
            assert_eq!(layout.col_width(ColIdx::new(0).unwrap()), DEFAULT_COL_WIDTH);
            assert_eq!(
                layout.row_height(RowIdx::new(0).unwrap()),
                DEFAULT_ROW_HEIGHT
            );
        }
    }

    fn rows_hidden(first: u32, last: u32) -> Layout {
        let mut layout = Layout::default();
        for row in first..=last {
            layout.set_row_height(row_of(row), 0.0);
        }
        layout
    }

    #[test]
    fn a_huge_hidden_span_does_not_count_as_visible_rows() {
        let layout = rows_hidden(2, 1_000_000);
        let shown = layout.shown_rows(RowIdx::default(), 800.0);
        assert!(shown.len() <= 800 / DEFAULT_ROW_HEIGHT as usize + 1);
        assert_eq!(shown[..3], [0, 1, 1_000_001].map(row_of));
    }

    #[test]
    fn a_huge_hidden_span_does_not_count_as_visible_cols() {
        let mut layout = Layout::default();
        for col in 1..16_000 {
            layout.set_col_width(col_of(col), 0.0);
        }
        let shown = layout.shown_cols(ColIdx::default(), 1000.0);
        assert!(shown.len() <= 1000 / DEFAULT_COL_WIDTH as usize + 1);
        assert_eq!(shown[..2], [0, 16_000].map(col_of));
    }

    #[test]
    fn negative_and_non_finite_sizes_hide_the_line() {
        let mut layout = Layout::default();
        layout.set_row_height(row_of(3), -5.0);
        layout.set_row_height(row_of(4), f32::NAN);
        layout.set_col_width(col_of(1), f32::NEG_INFINITY);
        assert_eq!(layout.row_height(row_of(3)), 0.0);
        assert_eq!(layout.row_height(row_of(4)), 0.0);
        let rows = layout.shown_rows(RowIdx::default(), 1.0e9);
        assert!(rows.len() <= MAX_SHOWN_LINES);
        assert!(!rows.contains(&row_of(3)) && !rows.contains(&row_of(4)));
        assert!(
            !layout
                .shown_cols(ColIdx::default(), 100.0)
                .contains(&col_of(1))
        );
    }

    #[test]
    fn tiny_positive_sizes_cannot_fill_the_sheet() {
        let mut layout = Layout::default();
        for row in 0..10_000 {
            layout.set_row_height(row_of(row), 1.0e-30);
        }
        let rows = layout.shown_rows(RowIdx::default(), 800.0);
        assert_eq!(rows.len(), MAX_SHOWN_LINES);
    }

    #[test]
    fn a_hidden_run_is_one_entry_and_skipping_it_is_a_lookup() {
        let layout = rows_hidden(2, 1_000_000);
        assert_eq!(layout.rows.hidden.len(), 1);
        let mut total = 0u64;
        for from in 2..20_000 {
            total += u64::from(layout.rows.next_shown(from).unwrap());
            total += u64::from(layout.rows.prev_shown(from).unwrap());
        }
        assert_eq!(total, 19_998 * 1_000_002);
    }

    #[test]
    fn showing_a_line_splits_its_hidden_run() {
        let mut layout = rows_hidden(2, 10);
        layout.set_row_height(row_of(5), 30.0);
        assert_eq!(layout.rows.hidden.len(), 2);
        assert_eq!(layout.row_height(row_of(5)), 30.0);
        assert_eq!(layout.row_height(row_of(4)), 0.0);
        assert_eq!(layout.row_height(row_of(6)), 0.0);
        layout.set_row_height(row_of(5), 0.0);
        assert_eq!(layout.rows.hidden.len(), 1);
    }

    #[test]
    fn rows_hidden_to_the_end_leave_nothing_to_show() {
        let layout = rows_hidden(5, MAX_ROWS - 1);
        assert!(layout.shown_rows(row_of(5), 800.0).is_empty());
    }

    fn rows(first: u32, last: u32) -> (RowIdx, RowIdx) {
        (row_of(first), row_of(last))
    }

    #[test]
    fn shown_runs_split_around_hidden_rows() {
        let mut layout = rows_hidden(2, 4);
        layout.set_row_height(row_of(7), 0.0);
        let runs = layout.shown_row_runs(row_of(0), row_of(9));
        assert_eq!(runs, vec![rows(0, 1), rows(5, 6), rows(8, 9)]);
        assert_eq!(layout.shown_row_run_count(row_of(0), row_of(9)), 3);
        assert_eq!(layout.shown_row_run_count(row_of(3), row_of(7)), 1);
        assert_eq!(layout.shown_row_run_count(row_of(2), row_of(4)), 0);
    }

    #[test]
    fn shown_runs_start_and_end_inside_hidden_rows() {
        let layout = rows_hidden(0, 2);
        assert_eq!(
            layout.shown_row_runs(row_of(1), row_of(5)),
            vec![rows(3, 5)]
        );
        let layout = rows_hidden(4, 9);
        assert_eq!(
            layout.shown_row_runs(row_of(2), row_of(6)),
            vec![rows(2, 3)]
        );
    }

    #[test]
    fn shown_runs_are_empty_when_every_row_is_hidden() {
        let layout = rows_hidden(0, 9);
        assert!(layout.shown_row_runs(row_of(2), row_of(6)).is_empty());
    }

    #[test]
    fn shown_runs_of_visible_rows_are_one_run() {
        let layout = Layout::default();
        assert_eq!(
            layout.shown_row_runs(row_of(3), row_of(8)),
            vec![rows(3, 8)]
        );
    }

    #[test]
    fn shown_runs_skip_a_huge_hidden_span_in_one_step() {
        let layout = rows_hidden(2, 1_000_000);
        assert_eq!(
            layout.shown_row_runs(RowIdx::default(), RowIdx::LAST),
            vec![rows(0, 1), rows(1_000_001, MAX_ROWS - 1)]
        );
    }

    #[test]
    fn shown_col_runs_split_around_hidden_columns() {
        let mut layout = Layout::default();
        layout.set_col_width(ColIdx::clamped(1), 0.0);
        layout.set_col_width(ColIdx::clamped(2), 0.0);
        let runs = layout.shown_col_runs(ColIdx::clamped(0), ColIdx::clamped(4));
        assert_eq!(
            runs,
            vec![
                (ColIdx::clamped(0), ColIdx::clamped(0)),
                (ColIdx::clamped(3), ColIdx::clamped(4))
            ]
        );
    }

    #[test]
    fn hit_testing_skips_a_huge_hidden_span() {
        let layout = rows_hidden(2, 1_000_000);
        let top = RowIdx::default();
        assert_eq!(layout.row_at(top, 3.0), row_of(0));
        assert_eq!(
            layout.row_at(top, DEFAULT_ROW_HEIGHT * 2.5),
            row_of(1_000_001)
        );
    }

    #[test]
    fn rows_before_and_after_skip_hidden_rows() {
        let layout = rows_hidden(2, 1_000_000);
        let after = layout.rows_after(row_of(1), 2);
        assert_eq!(after, [1_000_001, 1_000_002].map(row_of));
        let before = layout.rows_before(row_of(1_000_002), 3, RowIdx::default());
        assert_eq!(before, [0, 1, 1_000_001].map(row_of));
        let floored = layout.rows_before(row_of(1_000_002), 3, row_of(1));
        assert_eq!(floored, [1, 1_000_001].map(row_of));
    }

    #[test]
    fn scrolling_to_a_far_column_fits_wide_columns_and_skips_hidden_ones() {
        let mut layout = Layout::default();
        for col in 10..=30 {
            layout.set_col_width(col_of(col), 120.0);
        }
        for col in 12..=14 {
            layout.set_col_width(col_of(col), 0.0);
        }
        let width = 500.0;
        let target = col_of(31);
        let left = layout.col_ending_at(target, width, ColIdx::default());
        let shown = layout.shown_cols(left, width);
        assert!(shown.contains(&target));
        assert!(!shown.contains(&col_of(13)));
        let fitted: f32 = (left.get()..=target.get())
            .map(|col| layout.col_width(col_of(u32::from(col))))
            .sum();
        assert!(fitted <= width);
        let wider = layout.col_ending_at(target, width + 120.0, ColIdx::default());
        assert!(wider < left);
    }

    #[test]
    fn scrolling_to_a_column_never_passes_the_floor() {
        let layout = Layout::default();
        let floor = col_of(3);
        assert_eq!(layout.col_ending_at(col_of(5), 10_000.0, floor), floor);
        assert_eq!(layout.col_ending_at(col_of(5), 1.0, floor), col_of(5));
    }

    #[test]
    fn scrolling_to_a_far_row_fits_tall_rows_and_skips_hidden_ones() {
        let mut layout = rows_hidden(40, 60);
        for row in 30..=70 {
            if !(40..=60).contains(&row) {
                layout.set_row_height(row_of(row), 50.0);
            }
        }
        let height = 300.0;
        let target = row_of(70);
        let top = layout.row_ending_at(target, height, RowIdx::default());
        let shown = layout.shown_rows(top, height);
        assert!(shown.contains(&target));
        assert!(!shown.contains(&row_of(45)));
        let fitted: f32 = shown.iter().map(|row| layout.row_height(*row)).sum();
        assert!(fitted <= height);
    }

    fn set_single(lines: &mut Lines, index: u32, size: f32) {
        if size.is_finite() && size > 0.0 {
            lines.show(index);
            lines.sizes.insert(index, size);
        } else {
            lines.sizes.remove(&index);
            if lines.run_containing(index).is_some() {
                return;
            }
            let mut start = index;
            let mut end = index;
            if let Some(before) = index.checked_sub(1)
                && let Some((run_start, _)) = lines.run_containing(before)
            {
                start = run_start;
            }
            if let Some(run_end) = lines.hidden.remove(&(index + 1)) {
                end = run_end;
            }
            lines.hidden.insert(start, end);
        }
    }

    fn from_sizes_row_by_row(sizes: &SheetSizes) -> Layout {
        let mut layout = Layout::default();
        let usable = |size: &f32| size.is_finite() && *size > 0.0;
        if let Some(width) = sizes.default_column_width.filter(usable) {
            layout.columns.default = width;
        }
        if let Some(height) = sizes.default_row_height.filter(usable) {
            layout.rows.default = height;
        }
        for span in &sizes.columns {
            for col in span.first.get()..=span.last.get() {
                set_single(&mut layout.columns, u32::from(col), span.width);
            }
        }
        for &(row, height) in &sizes.rows {
            set_single(&mut layout.rows, row.get(), height);
        }
        layout
    }

    fn assert_lines_invariants(lines: &Lines) {
        let mut prev_end: Option<u32> = None;
        for (&start, &end) in &lines.hidden {
            assert!(start <= end, "inverted run ({start}, {end})");
            if let Some(prev) = prev_end {
                assert!(
                    prev + 1 < start,
                    "adjacent or overlapping runs ending at {prev} and starting at {start}"
                );
            }
            assert!(
                lines.sizes.range(start..=end).next().is_none(),
                "custom size inside hidden run ({start}, {end})"
            );
            prev_end = Some(end);
        }
    }

    #[test]
    fn from_sizes_handles_custom_sizes_around_and_inside_hidden_runs() {
        let sizes = SheetSizes {
            columns: vec![
                ColumnSpan {
                    first: col_of(1),
                    last: col_of(6),
                    width: 90.0,
                },
                ColumnSpan {
                    first: col_of(2),
                    last: col_of(4),
                    width: 0.0,
                },
                ColumnSpan {
                    first: col_of(3),
                    last: col_of(3),
                    width: 110.0,
                },
            ],
            rows: vec![
                (row_of(1), 35.0),
                (row_of(3), 40.0),
                (row_of(2), 0.0),
                (row_of(3), -1.0),
                (row_of(4), f32::NAN),
                (row_of(8), 0.0),
                (row_of(7), 0.0),
                (row_of(5), 0.0),
                (row_of(6), 0.0),
                (row_of(5), 50.0),
                (row_of(9), 28.0),
            ],
            default_column_width: Some(72.0),
            default_row_height: Some(22.0),
        };
        let fast = Layout::from_sizes(&sizes);
        let slow = from_sizes_row_by_row(&sizes);
        assert_lines_invariants(&fast.rows);
        assert_lines_invariants(&fast.columns);
        assert_eq!(fast.rows.hidden, slow.rows.hidden);
        assert_eq!(fast.rows.sizes, slow.rows.sizes);
        assert_eq!(fast.columns.hidden, slow.columns.hidden);
        assert_eq!(fast.columns.sizes, slow.columns.sizes);
        assert_eq!(fast.row_height(row_of(1)), 35.0);
        assert_eq!(fast.row_height(row_of(3)), 0.0);
        assert_eq!(fast.row_height(row_of(5)), 50.0);
        assert_eq!(fast.row_height(row_of(7)), 0.0);
        assert_eq!(fast.row_height(row_of(9)), 28.0);
        assert_eq!(fast.col_width(col_of(1)), 90.0);
        assert_eq!(fast.col_width(col_of(2)), 0.0);
        assert_eq!(fast.col_width(col_of(3)), 110.0);
        assert_eq!(fast.col_width(col_of(4)), 0.0);
        assert_eq!(fast.col_width(col_of(5)), 90.0);
    }

    #[test]
    fn million_rows_hidden_in_alternating_runs_stores_one_entry_per_run() {
        let run_count = 47_655usize;
        let mut rows = Vec::with_capacity(949_800);
        let mut cursor = 1u32;
        for run in 0..run_count {
            let len = if run < 44_355 { 20 } else { 19 };
            for offset in 0..len {
                rows.push((row_of(cursor + offset), 0.0));
            }
            cursor += len + 1;
        }
        assert_eq!(rows.len(), 949_800);
        assert!(cursor <= 1_000_000);

        let layout = Layout::from_sizes(&SheetSizes {
            rows,
            ..SheetSizes::default()
        });
        assert_eq!(layout.rows.hidden.len(), run_count);
        assert_lines_invariants(&layout.rows);

        let shown = layout.shown_row_runs(row_of(0), row_of(999_999));
        assert_eq!(shown.len(), run_count + 1);
        let visible_rows: u32 = shown.iter().map(|(a, b)| b.get() - a.get() + 1).sum();
        assert_eq!(visible_rows, 50_200);
        assert_eq!(layout.row_height(row_of(0)), DEFAULT_ROW_HEIGHT);
        assert_eq!(layout.row_height(row_of(1)), 0.0);
        assert_eq!(layout.row_height(row_of(20)), 0.0);
        assert_eq!(layout.row_height(row_of(21)), DEFAULT_ROW_HEIGHT);
        assert_eq!(layout.row_from(row_of(1)), row_of(21));
        assert_eq!(layout.rows_after(row_of(0), 2), [21, 42].map(row_of));
    }

    #[derive(Clone, Debug)]
    enum RowChunk {
        Single(u32, f32),
        AscendingHidden(u32, u32, f32),
        DescendingHidden(u32, u32, f32),
    }

    fn line_size() -> impl Strategy<Value = f32> {
        prop_oneof![
            5 => Just(0.0),
            1 => Just(-4.0),
            1 => Just(f32::NAN),
            1 => Just(f32::INFINITY),
            1 => Just(f32::NEG_INFINITY),
            2 => Just(12.0),
            2 => Just(28.0),
            2 => Just(64.0),
        ]
    }

    fn hidden_size() -> impl Strategy<Value = f32> {
        prop_oneof![
            4 => Just(0.0),
            1 => Just(-2.0),
            1 => Just(f32::NAN),
            1 => Just(f32::INFINITY),
        ]
    }

    fn optional_default() -> impl Strategy<Value = Option<f32>> {
        prop_oneof![
            2 => Just(None),
            2 => Just(Some(24.0)),
            1 => Just(Some(50.0)),
            1 => Just(Some(0.0)),
            1 => Just(Some(-1.0)),
            1 => Just(Some(f32::NAN)),
        ]
    }

    fn row_chunk() -> impl Strategy<Value = RowChunk> {
        prop_oneof![
            3 => (0u32..48, line_size()).prop_map(|(row, size)| RowChunk::Single(row, size)),
            3 => (0u32..48, 1u32..10, hidden_size())
                .prop_map(|(start, len, size)| RowChunk::AscendingHidden(start, len, size)),
            1 => (0u32..48, 1u32..10, hidden_size())
                .prop_map(|(start, len, size)| RowChunk::DescendingHidden(start, len, size)),
        ]
    }

    fn column_span() -> impl Strategy<Value = ColumnSpan> {
        (0u16..24, 0u16..24, line_size()).prop_map(|(a, b, width)| ColumnSpan {
            first: col_of(u32::from(a)),
            last: col_of(u32::from(b)),
            width,
        })
    }

    fn expand_rows(chunks: &[RowChunk]) -> Vec<(RowIdx, f32)> {
        let mut rows = Vec::new();
        for chunk in chunks {
            match *chunk {
                RowChunk::Single(row, size) => rows.push((row_of(row), size)),
                RowChunk::AscendingHidden(start, len, size) => {
                    let end = (start + len - 1).min(47);
                    for row in start..=end {
                        rows.push((row_of(row), size));
                    }
                }
                RowChunk::DescendingHidden(start, len, size) => {
                    let end = (start + len - 1).min(47);
                    for row in (start..=end).rev() {
                        rows.push((row_of(row), size));
                    }
                }
            }
        }
        rows
    }

    #[test]
    fn ordinals_count_only_shown_lines_across_a_million_rows() {
        let run_count = 47_655u32;
        let rows = (0..run_count)
            .flat_map(|run| (1..=20).map(move |offset| (row_of(run * 21 + offset), 0.0)))
            .collect();
        let layout = Layout::from_sizes(&SheetSizes {
            rows,
            ..SheetSizes::default()
        });
        let last_hidden = run_count * 21 - 1;
        assert_eq!(layout.row_ordinal(row_of(0)), 0);
        assert_eq!(layout.row_ordinal(row_of(21)), 1);
        assert_eq!(layout.row_ordinal(row_of(30)), 2);
        assert_eq!(layout.row_at_ordinal(2), Some(row_of(42)));
        assert_eq!(
            layout.shown_rows_through(RowIdx::LAST),
            MAX_ROWS - run_count * 20
        );
        assert_eq!(
            layout.row_at_ordinal(run_count),
            Some(row_of(last_hidden + 1))
        );
        assert_eq!(layout.row_at_ordinal(MAX_ROWS - run_count * 20), None);
    }

    #[test]
    fn rows_hidden_to_the_end_have_no_ordinal_past_the_last_shown_row() {
        let layout = rows_hidden(5, MAX_ROWS - 1);
        assert_eq!(layout.shown_rows_through(RowIdx::LAST), 5);
        assert_eq!(layout.row_at_ordinal(4), Some(row_of(4)));
        assert_eq!(layout.row_at_ordinal(5), None);
        assert_eq!(layout.row_ordinal(RowIdx::LAST), 5);
    }

    const ORDINAL_SPAN: u32 = 64;

    fn sized_line() -> impl Strategy<Value = (u32, f32)> {
        (0..ORDINAL_SPAN - 4, line_size())
    }

    // Counts by asking every line its size, which reads `hidden` and never the counted runs.
    fn assert_ordinals_match_a_naive_count(
        size_of: impl Fn(u32) -> f32,
        ordinal: impl Fn(u32) -> u32,
        through: impl Fn(u32) -> u32,
        at_ordinal: impl Fn(u32) -> Option<u32>,
    ) -> Result<(), TestCaseError> {
        let mut shown = Vec::new();
        for index in 0..ORDINAL_SPAN {
            prop_assert_eq!(ordinal(index), shown.len() as u32);
            if size_of(index) > 0.0 {
                shown.push(index);
            }
            prop_assert_eq!(through(index), shown.len() as u32);
        }
        for (nth, index) in (0u32..).zip(&shown) {
            prop_assert_eq!(at_ordinal(nth), Some(*index));
        }
        let past = shown.len() as u32;
        prop_assert_eq!(at_ordinal(past), Some(ORDINAL_SPAN));
        Ok(())
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

        #[test]
        fn ordinals_match_a_naive_count_over_random_hidden_lines(
            edits in prop::collection::vec(sized_line(), 0..48),
            row_chunks in prop::collection::vec(row_chunk(), 0..32),
            columns in prop::collection::vec(column_span(), 0..24),
        ) {
            let mut stepped = Layout::default();
            for &(index, size) in &edits {
                stepped.set_row_height(row_of(index), size);
                stepped.set_col_width(col_of(index), size);
            }
            let built = Layout::from_sizes(&SheetSizes {
                rows: expand_rows(&row_chunks),
                columns,
                ..SheetSizes::default()
            });
            for layout in [&stepped, &built] {
                assert_ordinals_match_a_naive_count(
                    |index| layout.row_height(row_of(index)),
                    |index| layout.row_ordinal(row_of(index)),
                    |index| layout.shown_rows_through(row_of(index)),
                    |ordinal| layout.row_at_ordinal(ordinal).map(|row| row.get()),
                )?;
                assert_ordinals_match_a_naive_count(
                    |index| layout.col_width(col_of(index)),
                    |index| layout.col_ordinal(col_of(index)),
                    |index| layout.shown_cols_through(col_of(index)),
                    |ordinal| {
                        layout
                            .col_at_ordinal(ordinal)
                            .map(|col| u32::from(col.get()))
                    },
                )?;
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

        #[test]
        fn from_sizes_matches_row_by_row_for_every_query(
            default_column_width in optional_default(),
            default_row_height in optional_default(),
            columns in prop::collection::vec(column_span(), 0..24),
            row_chunks in prop::collection::vec(row_chunk(), 0..32),
        ) {
            let sizes = SheetSizes {
                columns,
                rows: expand_rows(&row_chunks),
                default_column_width,
                default_row_height,
            };
            let fast = Layout::from_sizes(&sizes);
            let slow = from_sizes_row_by_row(&sizes);

            assert_lines_invariants(&fast.rows);
            assert_lines_invariants(&fast.columns);
            prop_assert_eq!(fast.rows.default, slow.rows.default);
            prop_assert_eq!(fast.columns.default, slow.columns.default);
            prop_assert_eq!(&fast.rows.hidden, &slow.rows.hidden);
            prop_assert_eq!(&fast.rows.sizes, &slow.rows.sizes);
            prop_assert_eq!(&fast.columns.hidden, &slow.columns.hidden);
            prop_assert_eq!(&fast.columns.sizes, &slow.columns.sizes);

            for index in 0..52u32 {
                let row = row_of(index);
                prop_assert_eq!(fast.row_height(row), slow.row_height(row));
                prop_assert_eq!(fast.row_from(row), slow.row_from(row));
                prop_assert_eq!(
                    fast.rows.run_containing(index),
                    slow.rows.run_containing(index)
                );
                prop_assert_eq!(fast.rows.next_shown(index), slow.rows.next_shown(index));
                prop_assert_eq!(fast.rows.prev_shown(index), slow.rows.prev_shown(index));
                for extent in [0.0, 15.0, 75.0, 250.0] {
                    prop_assert_eq!(
                        fast.shown_rows(row, extent),
                        slow.shown_rows(row, extent)
                    );
                    prop_assert_eq!(fast.row_at(row, extent), slow.row_at(row, extent));
                    prop_assert_eq!(
                        fast.row_ending_at(row, extent, row_of(0)),
                        slow.row_ending_at(row, extent, row_of(0))
                    );
                    prop_assert_eq!(
                        fast.row_ending_at(row, extent, row_of(index / 2)),
                        slow.row_ending_at(row, extent, row_of(index / 2))
                    );
                }
                for count in [0, 1, 5] {
                    prop_assert_eq!(
                        fast.rows_after(row, count),
                        slow.rows_after(row, count)
                    );
                    prop_assert_eq!(
                        fast.rows_before(row, count, row_of(0)),
                        slow.rows_before(row, count, row_of(0))
                    );
                    prop_assert_eq!(
                        fast.rows_before(row, count, row_of(index / 2)),
                        slow.rows_before(row, count, row_of(index / 2))
                    );
                }
            }
            for (first, last) in [(0, 51), (0, 10), (5, 25), (12, 47), (20, 20)] {
                prop_assert_eq!(
                    fast.shown_row_runs(row_of(first), row_of(last)),
                    slow.shown_row_runs(row_of(first), row_of(last))
                );
            }

            for index in 0..28u32 {
                let col = col_of(index);
                prop_assert_eq!(fast.col_width(col), slow.col_width(col));
                prop_assert_eq!(fast.col_from(col), slow.col_from(col));
                prop_assert_eq!(
                    fast.columns.run_containing(index),
                    slow.columns.run_containing(index)
                );
                prop_assert_eq!(
                    fast.columns.next_shown(index),
                    slow.columns.next_shown(index)
                );
                prop_assert_eq!(
                    fast.columns.prev_shown(index),
                    slow.columns.prev_shown(index)
                );
                for extent in [0.0, 20.0, 150.0, 400.0] {
                    prop_assert_eq!(
                        fast.shown_cols(col, extent),
                        slow.shown_cols(col, extent)
                    );
                    prop_assert_eq!(fast.col_at(col, extent), slow.col_at(col, extent));
                    prop_assert_eq!(
                        fast.col_ending_at(col, extent, col_of(0)),
                        slow.col_ending_at(col, extent, col_of(0))
                    );
                    prop_assert_eq!(
                        fast.col_ending_at(col, extent, col_of(index / 2)),
                        slow.col_ending_at(col, extent, col_of(index / 2))
                    );
                }
                for count in [0, 1, 5] {
                    prop_assert_eq!(
                        fast.cols_after(col, count),
                        slow.cols_after(col, count)
                    );
                    prop_assert_eq!(
                        fast.cols_before(col, count, col_of(0)),
                        slow.cols_before(col, count, col_of(0))
                    );
                    prop_assert_eq!(
                        fast.cols_before(col, count, col_of(index / 2)),
                        slow.cols_before(col, count, col_of(index / 2))
                    );
                }
            }
            for (first, last) in [(0, 27), (0, 8), (4, 18), (10, 23), (12, 12)] {
                prop_assert_eq!(
                    fast.shown_col_runs(col_of(first), col_of(last)),
                    slow.shown_col_runs(col_of(first), col_of(last))
                );
            }
        }
    }
}

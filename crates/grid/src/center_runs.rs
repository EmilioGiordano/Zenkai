use std::collections::HashMap;

use zenkai_types::{CellPos, ColIdx, HAlign, RowIdx};

use crate::grid::GridCell;
use crate::layout::Layout;

// A title spans a few hundred columns at most. A longer run is cut here and painted as if
// it ended at the cap, so a file styled across every column costs a bounded scan.
pub const MAX_RUN_COLS: u16 = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunCell {
    pub align: HAlign,
    pub wrap: bool,
    pub filled: bool,
    pub shows: bool,
}

impl RunCell {
    pub const BLANK: RunCell = RunCell {
        align: HAlign::General,
        wrap: false,
        filled: false,
        shows: false,
    };

    // Whether a run of a cell before this one goes on through it.
    pub fn follows(self) -> bool {
        self.align == HAlign::CenterContinuous && !self.filled
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CenterRun {
    pub row: RowIdx,
    pub start: ColIdx,
    pub end: ColIdx,
}

impl CenterRun {
    pub fn contains(self, pos: CellPos) -> bool {
        pos.row == self.row && pos.col >= self.start && pos.col <= self.end
    }
}

// A run with its first cell as it was read when the run was built, so painting never needs
// that cell in the cache: it is off screen whenever the run starts left of the view.
#[derive(Clone, Debug, PartialEq)]
pub struct StartedRun {
    pub run: CenterRun,
    pub starter: GridCell,
}

#[derive(Clone, Debug)]
pub struct RunsWindow {
    pub rows: Vec<RowIdx>,
    pub frozen_cols: u16,
    pub scroll_left: ColIdx,
    pub scroll_right: ColIdx,
}

// The columns one side of the freeze line holds (`floor..=ceiling`) and the part of them
// on screen (`first..=last`). A run never leaves its pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pane {
    floor: u32,
    ceiling: u32,
    first: u32,
    last: u32,
}

impl RunsWindow {
    fn panes(&self) -> Vec<Pane> {
        let freeze = u32::from(self.frozen_cols);
        let mut panes = Vec::with_capacity(2);
        if freeze > 0 {
            panes.push(Pane {
                floor: 0,
                ceiling: freeze - 1,
                first: 0,
                last: freeze - 1,
            });
        }
        let first = u32::from(self.scroll_left.get()).max(freeze);
        let last = u32::from(self.scroll_right.get());
        if first <= last {
            panes.push(Pane {
                floor: freeze,
                ceiling: u32::from(ColIdx::LAST.get()),
                first,
                last,
            });
        }
        panes
    }
}

fn col_of(index: u32) -> ColIdx {
    ColIdx::clamped(i64::from(index))
}

fn starter(cell: &RunCell) -> bool {
    cell.align == HAlign::CenterContinuous && cell.filled && cell.shows && !cell.wrap
}

// Every run of the window's rows that reaches into view, with its full extent. `filled` is
// the cheap probe and is always asked first; `cell` is asked only when the answer needs
// the alignment. `blanks` tells the last column, from a cell towards another column of its
// row, up to which every cell is empty and has the alignment. It is asked once for each run and
// once for what reaches the pane from before the screen, up to `MAX_RUN_COLS` columns away, so
// cells are read one by one only on screen.
pub fn window_runs(
    window: &RunsWindow,
    filled: &impl Fn(CellPos) -> bool,
    cell: &impl Fn(CellPos) -> RunCell,
    blanks: &impl Fn(CellPos, ColIdx) -> Option<ColIdx>,
) -> Vec<CenterRun> {
    let panes = window.panes();
    let mut runs = Vec::new();
    for row in &window.rows {
        let row_filled = |col: ColIdx| filled(CellPos::new(*row, col));
        let row_cell = |col: ColIdx| cell(CellPos::new(*row, col));
        let row_blanks = |from: ColIdx, to: ColIdx| blanks(CellPos::new(*row, from), to);
        for pane in &panes {
            runs.extend(pane_runs(*row, *pane, &row_filled, &row_cell, &row_blanks));
        }
    }
    runs
}

fn pane_runs(
    row: RowIdx,
    pane: Pane,
    filled: &impl Fn(ColIdx) -> bool,
    cell: &impl Fn(ColIdx) -> RunCell,
    blanks: &impl Fn(ColIdx, ColIdx) -> Option<ColIdx>,
) -> Vec<CenterRun> {
    let mut runs = Vec::new();
    let mut next = pane.first;
    if let Some(start) = reaching_start(pane, filled, cell, blanks) {
        let end = run_end(start, pane.first, pane.ceiling, blanks);
        runs.push(CenterRun {
            row,
            start: col_of(start),
            end: col_of(end),
        });
        next = end + 1;
    }
    while next <= pane.last {
        if filled(col_of(next)) && starter(&cell(col_of(next))) {
            let end = run_end(next, next, pane.ceiling, blanks);
            runs.push(CenterRun {
                row,
                start: col_of(next),
                end: col_of(end),
            });
            next = end + 1;
        } else {
            next += 1;
        }
    }
    runs
}

// The first column of a run that starts left of the screen and reaches into it. A starter
// further left than the cap would be cut before the screen, so the look-back stops there.
fn reaching_start(
    pane: Pane,
    filled: &impl Fn(ColIdx) -> bool,
    cell: &impl Fn(ColIdx) -> RunCell,
    blanks: &impl Fn(ColIdx, ColIdx) -> Option<ColIdx>,
) -> Option<u32> {
    if pane.first <= pane.floor {
        return None;
    }
    let reach = pane
        .first
        .saturating_sub(u32::from(MAX_RUN_COLS) - 1)
        .max(pane.floor);
    let farthest = u32::from(blanks(col_of(pane.first), col_of(reach))?.get());
    let start = farthest.checked_sub(1).filter(|start| *start >= reach)?;
    let col = col_of(start);
    (filled(col) && starter(&cell(col))).then_some(start)
}

// The last column of the run starting at `start`, given that `start..=known` belong to it.
fn run_end(
    start: u32,
    known: u32,
    ceiling: u32,
    blanks: &impl Fn(ColIdx, ColIdx) -> Option<ColIdx>,
) -> u32 {
    let limit = (start + u32::from(MAX_RUN_COLS) - 1).min(ceiling);
    if known >= limit {
        return known;
    }
    blanks(col_of(known + 1), col_of(limit)).map_or(known, |end| u32::from(end.get()))
}

// What paint reads of a run: its first cell and the widths of its columns, laid out when
// the runs or the column widths change, so no frame walks the run.
#[derive(Clone, Debug)]
pub struct LaidRun {
    pub run: CenterRun,
    pub starter: GridCell,
    before: Vec<f32>,
    width: f32,
}

impl LaidRun {
    fn new(started: StartedRun, layout: &Layout) -> LaidRun {
        let mut laid = LaidRun {
            run: started.run,
            starter: started.starter,
            before: Vec::new(),
            width: 0.0,
        };
        laid.lay_out(layout);
        laid
    }

    fn lay_out(&mut self, layout: &Layout) {
        self.before.clear();
        let mut width = 0.0;
        for col in self.run.start.get()..=self.run.end.get() {
            self.before.push(width);
            width += layout.col_width(col_of(u32::from(col)));
        }
        self.width = width;
    }

    // Unzoomed width of the run's columns left of `col`.
    pub fn width_before(&self, col: ColIdx) -> f32 {
        let index = usize::from(col.get().saturating_sub(self.run.start.get()));
        self.before.get(index).copied().unwrap_or(self.width)
    }

    pub fn width(&self) -> f32 {
        self.width
    }
}

#[derive(Clone, Debug, Default)]
pub struct RunRows {
    rows: HashMap<RowIdx, Vec<LaidRun>>,
}

impl RunRows {
    pub fn new(runs: Vec<StartedRun>, layout: &Layout) -> RunRows {
        let mut rows: HashMap<RowIdx, Vec<LaidRun>> = HashMap::new();
        for started in runs {
            rows.entry(started.run.row)
                .or_default()
                .push(LaidRun::new(started, layout));
        }
        RunRows { rows }
    }

    pub fn lay_out(&mut self, layout: &Layout) {
        for laid in self.rows.values_mut().flatten() {
            laid.lay_out(layout);
        }
    }

    pub fn covers(&self, pos: CellPos) -> bool {
        self.rows
            .get(&pos.row)
            .is_some_and(|runs| runs.iter().any(|laid| laid.run.contains(pos)))
    }

    pub fn rows(&self) -> impl Iterator<Item = (&RowIdx, &Vec<LaidRun>)> {
        self.rows.iter()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::{
        CenterRun, LaidRun, MAX_RUN_COLS, Pane, RunCell, RunRows, RunsWindow, StartedRun,
        pane_runs, window_runs,
    };
    use crate::grid::GridCell;
    use crate::layout::Layout;
    use zenkai_types::{CellPos, CellStyle, ColIdx, HAlign, RowIdx, ValueKind};

    fn row() -> RowIdx {
        RowIdx::clamped(1)
    }

    fn col(n: u16) -> ColIdx {
        ColIdx::clamped(i64::from(n))
    }

    fn text() -> RunCell {
        RunCell {
            align: HAlign::CenterContinuous,
            wrap: false,
            filled: true,
            shows: true,
        }
    }

    fn empty() -> RunCell {
        RunCell {
            align: HAlign::CenterContinuous,
            wrap: false,
            filled: false,
            shows: false,
        }
    }

    fn general_empty() -> RunCell {
        RunCell::BLANK
    }

    fn general_text() -> RunCell {
        RunCell {
            align: HAlign::General,
            wrap: false,
            filled: true,
            shows: true,
        }
    }

    fn wrapped() -> RunCell {
        RunCell {
            align: HAlign::CenterContinuous,
            wrap: true,
            filled: true,
            shows: true,
        }
    }

    fn formula_empty() -> RunCell {
        RunCell {
            align: HAlign::CenterContinuous,
            wrap: false,
            filled: true,
            shows: false,
        }
    }

    fn cells(slots: &[RunCell]) -> Vec<RunCell> {
        let mut all = vec![general_empty(); 8];
        for (index, cell) in slots.iter().enumerate() {
            all[index + 1] = *cell;
        }
        all
    }

    fn one_by_one(cell: &impl Fn(ColIdx) -> RunCell, from: ColIdx, to: ColIdx) -> Option<ColIdx> {
        let step = if to >= from { 1 } else { -1 };
        let mut reached = None;
        let mut next = from;
        while cell(next).follows() {
            reached = Some(next);
            if next == to {
                break;
            }
            next = next.offset(step);
        }
        reached
    }

    fn whole_row(first: u16, last: u16) -> Pane {
        Pane {
            floor: 0,
            ceiling: 7,
            first: u32::from(first),
            last: u32::from(last),
        }
    }

    fn runs(slots: &[RunCell], lo: u16, hi: u16) -> Vec<(u16, u16)> {
        let all = cells(slots);
        let at = |c: ColIdx| all[usize::from(c.get())];
        let blanks = |from, to| one_by_one(&at, from, to);
        pane_runs(row(), whole_row(lo, hi), &|c| at(c).filled, &at, &blanks)
            .iter()
            .map(|run| (run.start.get(), run.end.get()))
            .collect()
    }

    fn window(frozen_cols: u16, left: u16, right: u16) -> RunsWindow {
        RunsWindow {
            rows: vec![row()],
            frozen_cols,
            scroll_left: col(left),
            scroll_right: col(right),
        }
    }

    // Every column of the sheet styled with the alignment, with text only at `texts`.
    fn hostile(texts: &[u16]) -> impl Fn(CellPos) -> RunCell + '_ {
        move |pos: CellPos| {
            if texts.contains(&pos.col.get()) {
                text()
            } else {
                empty()
            }
        }
    }

    fn blanks_of(
        cell: &impl Fn(CellPos) -> RunCell,
    ) -> impl Fn(CellPos, ColIdx) -> Option<ColIdx> + '_ {
        move |from, to| one_by_one(&|col| cell(CellPos::new(from.row, col)), from.col, to)
    }

    #[test]
    fn a_basic_run_covers_the_text_and_the_empty_cells_after_it() {
        assert_eq!(runs(&[text(), empty(), empty(), empty()], 1, 5), [(1, 4)]);
    }

    #[test]
    fn a_filled_cell_ends_the_run_and_starts_a_second_one() {
        assert_eq!(
            runs(&[text(), empty(), text(), empty()], 1, 5),
            [(1, 2), (3, 4)]
        );
    }

    #[test]
    fn a_different_alignment_ends_the_run_and_leaves_no_run_after_it() {
        assert_eq!(
            runs(&[text(), empty(), general_empty(), empty()], 1, 5),
            [(1, 2)]
        );
    }

    #[test]
    fn empty_cells_left_of_the_text_do_not_join() {
        assert_eq!(runs(&[empty(), text(), empty()], 0, 4), [(2, 3)]);
    }

    #[test]
    fn a_formula_showing_nothing_ends_the_run() {
        assert_eq!(runs(&[text(), formula_empty()], 1, 3), [(1, 1)]);
    }

    #[test]
    fn wrapped_text_does_not_span() {
        assert_eq!(runs(&[wrapped(), empty()], 1, 3), []);
    }

    #[test]
    fn showing_numbers_errors_and_bools_start_runs_like_text() {
        assert_eq!(runs(&[text(), empty()], 1, 3), [(1, 2)]);
    }

    #[test]
    fn neighbours_that_catch_a_spill_are_not_run_members() {
        assert_eq!(
            runs(&[general_empty(), text(), empty(), general_empty()], 0, 4),
            [(2, 3)]
        );
    }

    #[test]
    fn a_content_neighbour_that_cuts_a_spill_ends_the_run() {
        assert_eq!(runs(&[text(), empty(), general_text()], 1, 4), [(1, 2)]);
    }

    #[test]
    fn an_empty_run_draws_nothing() {
        assert_eq!(runs(&[empty(), empty(), empty()], 1, 4), []);
    }

    #[test]
    fn a_run_starting_off_screen_reaches_into_view() {
        assert_eq!(runs(&[text(), empty(), empty(), empty()], 3, 5), [(1, 4)]);
    }

    #[test]
    fn content_left_of_viewport_without_the_alignment_breaks_the_reach() {
        assert_eq!(runs(&[general_text(), empty(), empty(), empty()], 3, 5), []);
    }

    #[test]
    fn a_general_empty_cell_between_the_text_and_the_screen_breaks_the_reach() {
        assert_eq!(runs(&[text(), general_empty(), empty(), empty()], 3, 5), []);
    }

    #[test]
    fn a_run_extends_past_the_right_edge() {
        assert_eq!(runs(&[text(), empty(), empty(), empty()], 1, 2), [(1, 4)]);
    }

    #[test]
    fn a_run_does_not_cross_the_freeze_line() {
        let cell = hostile(&[1]);
        let filled = |pos: CellPos| cell(pos).filled;
        let blanks = blanks_of(&cell);
        let found = window_runs(&window(3, 10, 12), &filled, &cell, &blanks);
        assert_eq!(
            found,
            [CenterRun {
                row: row(),
                start: col(1),
                end: col(2),
            }]
        );
    }

    #[test]
    fn a_row_styled_across_every_column_gives_a_run_cut_at_the_cap() {
        let cell = hostile(&[0, 8_000]);
        let filled = |pos: CellPos| cell(pos).filled;
        let blanks = blanks_of(&cell);
        let ends = |left: u16, right: u16| -> Vec<(u16, u16)> {
            window_runs(&window(0, left, right), &filled, &cell, &blanks)
                .iter()
                .map(|run| (run.start.get(), run.end.get()))
                .collect()
        };
        assert_eq!(ends(0, 40), [(0, MAX_RUN_COLS - 1)]);
        assert_eq!(ends(8_000, 8_040), [(8_000, 8_000 + MAX_RUN_COLS - 1)]);
        assert_eq!(ends(8_100, 8_140), [(8_000, 8_000 + MAX_RUN_COLS - 1)]);
        assert_eq!(ends(MAX_RUN_COLS + 10, MAX_RUN_COLS + 50), []);
    }

    #[test]
    fn cells_off_screen_are_asked_for_all_at_once_on_a_fully_styled_row() {
        let texts = [8_000];
        let styled = hostile(&texts);
        let probes = Cell::new(0usize);
        let filled = |pos: CellPos| {
            probes.set(probes.get() + 1);
            styled(pos).filled
        };
        let cell = |pos: CellPos| {
            probes.set(probes.get() + 1);
            styled(pos)
        };
        let asked = Cell::new(0usize);
        let stretch = blanks_of(&styled);
        let blanks = |from: CellPos, to: ColIdx| {
            asked.set(asked.get() + 1);
            assert!(from.col.get().abs_diff(to.get()) < MAX_RUN_COLS);
            stretch(from, to)
        };
        window_runs(&window(0, 8_200, 8_240), &filled, &cell, &blanks);
        let shown = 41;
        assert!(probes.get() <= shown * 2, "{} probes", probes.get());
        assert_eq!(asked.get(), 2);
    }

    #[test]
    fn frozen_columns_and_a_far_scroll_scan_only_the_two_panes() {
        let styled = hostile(&[]);
        let probed = Cell::new((u16::MAX, 0u16, 0usize));
        let note = |pos: CellPos| {
            let (low, high, count) = probed.get();
            let at = pos.col.get();
            let low = if at >= 2 { low.min(at) } else { low };
            probed.set((low, high.max(at), count + 1));
        };
        let filled = |pos: CellPos| {
            note(pos);
            styled(pos).filled
        };
        let cell = |pos: CellPos| {
            note(pos);
            styled(pos)
        };
        let blanks = blanks_of(&cell);
        let found = window_runs(&window(2, 10_000, 10_030), &filled, &cell, &blanks);
        assert!(found.is_empty());
        let (low, high, count) = probed.get();
        assert!(low > 10_000 - MAX_RUN_COLS, "probed column {low}");
        assert!(high <= 10_030 + MAX_RUN_COLS, "probed column {high}");
        assert!(
            count <= 2 + 31 + usize::from(MAX_RUN_COLS) * 2,
            "{count} probes"
        );
    }

    fn starter() -> GridCell {
        GridCell {
            text: "Quarterly results".into(),
            kind: ValueKind::Text,
            style: CellStyle {
                align: HAlign::CenterContinuous,
                ..CellStyle::default()
            },
            number_as_text: false,
        }
    }

    fn started(start: u16, end: u16) -> StartedRun {
        StartedRun {
            run: CenterRun {
                row: row(),
                start: col(start),
                end: col(end),
            },
            starter: starter(),
        }
    }

    #[test]
    fn a_laid_run_knows_its_widths_without_walking_the_layout_again() {
        let mut layout = Layout::default();
        for c in 1..=6 {
            layout.set_col_width(col(c), 100.0);
        }
        layout.set_col_width(col(3), 0.0);
        let laid = LaidRun::new(started(1, 6), &layout);
        assert_eq!(laid.width(), 500.0);
        assert_eq!(laid.width_before(col(1)), 0.0);
        assert_eq!(laid.width_before(col(4)), 200.0);
        assert_eq!(laid.width_before(col(6)), 400.0);
    }

    #[test]
    fn resizing_a_column_lays_the_runs_out_again() {
        let mut layout = Layout::default();
        for c in 1..=6 {
            layout.set_col_width(col(c), 100.0);
        }
        let mut rows = RunRows::new(vec![started(1, 6)], &layout);
        layout.set_col_width(col(2), 40.0);
        rows.lay_out(&layout);
        let (_, laid) = rows.rows().next().unwrap();
        assert_eq!(laid[0].width(), 540.0);
        assert_eq!(laid[0].width_before(col(4)), 240.0);
    }

    #[test]
    fn the_run_map_covers_every_column_of_a_run_and_nothing_else() {
        let rows = RunRows::new(vec![started(1, 3)], &Layout::default());
        let at = |r: i64, c: u16| CellPos::new(RowIdx::clamped(r), col(c));
        assert!(rows.covers(at(1, 1)));
        assert!(rows.covers(at(1, 3)));
        assert!(!rows.covers(at(1, 4)));
        assert!(!rows.covers(at(2, 2)));
    }
}

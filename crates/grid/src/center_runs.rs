use zenkai_types::{CellPos, ColIdx, HAlign, RowIdx};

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

fn follower(cell: &RunCell) -> bool {
    cell.align == HAlign::CenterContinuous && !cell.filled
}

fn starter(cell: &RunCell) -> bool {
    cell.align == HAlign::CenterContinuous && cell.filled && cell.shows && !cell.wrap
}

// Every run of the window's rows that reaches into view, with its full extent. `filled` is
// the cheap probe and is always asked first; `cell` is asked only when the answer needs
// the alignment. Each pane is scanned on its own, so the work follows the screen plus at
// most `MAX_RUN_COLS` columns on each side.
pub fn window_runs(
    window: &RunsWindow,
    filled: &impl Fn(CellPos) -> bool,
    cell: &impl Fn(CellPos) -> RunCell,
) -> Vec<CenterRun> {
    let panes = window.panes();
    let mut runs = Vec::new();
    for row in &window.rows {
        let row_filled = |col: ColIdx| filled(CellPos::new(*row, col));
        let row_cell = |col: ColIdx| cell(CellPos::new(*row, col));
        for pane in &panes {
            runs.extend(pane_runs(*row, *pane, &row_filled, &row_cell));
        }
    }
    runs
}

fn pane_runs(
    row: RowIdx,
    pane: Pane,
    filled: &impl Fn(ColIdx) -> bool,
    cell: &impl Fn(ColIdx) -> RunCell,
) -> Vec<CenterRun> {
    let mut runs = Vec::new();
    let mut next = pane.first;
    if let Some(start) = reaching_start(pane, filled, cell) {
        let end = run_end(start, pane.first, pane.ceiling, filled, cell);
        runs.push(CenterRun {
            row,
            start: col_of(start),
            end: col_of(end),
        });
        next = end + 1;
    }
    while next <= pane.last {
        if filled(col_of(next)) && starter(&cell(col_of(next))) {
            let end = run_end(next, next, pane.ceiling, filled, cell);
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
) -> Option<u32> {
    let first = col_of(pane.first);
    if pane.first <= pane.floor || filled(first) || !follower(&cell(first)) {
        return None;
    }
    let reach = pane
        .first
        .saturating_sub(u32::from(MAX_RUN_COLS) - 1)
        .max(pane.floor);
    let start = (reach..pane.first).rev().find(|col| filled(col_of(*col)))?;
    let joined = starter(&cell(col_of(start)))
        && (start + 1..pane.first)
            .rev()
            .all(|col| follower(&cell(col_of(col))));
    joined.then_some(start)
}

// The last column of the run starting at `start`, given that `start..=known` belong to it.
fn run_end(
    start: u32,
    known: u32,
    ceiling: u32,
    filled: &impl Fn(ColIdx) -> bool,
    cell: &impl Fn(ColIdx) -> RunCell,
) -> u32 {
    let limit = (start + u32::from(MAX_RUN_COLS) - 1).min(ceiling);
    let mut end = known;
    while end < limit {
        let next = col_of(end + 1);
        if filled(next) || !follower(&cell(next)) {
            break;
        }
        end += 1;
    }
    end
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::{CenterRun, MAX_RUN_COLS, Pane, RunCell, RunsWindow, pane_runs, window_runs};
    use zenkai_types::{CellPos, ColIdx, HAlign, RowIdx};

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
        pane_runs(row(), whole_row(lo, hi), &|c| at(c).filled, &at)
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
        let found = window_runs(&window(3, 10, 12), &filled, &cell);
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
        let ends = |left: u16, right: u16| -> Vec<(u16, u16)> {
            window_runs(&window(0, left, right), &filled, &cell)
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
    fn probes_stay_within_the_screen_and_the_cap_on_a_fully_styled_row() {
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
        window_runs(&window(0, 8_200, 8_240), &filled, &cell);
        let shown = 41;
        let cap = usize::from(MAX_RUN_COLS);
        assert!(
            probes.get() <= shown * 2 + cap * 4,
            "{} probes",
            probes.get()
        );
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
        let found = window_runs(&window(2, 10_000, 10_030), &filled, &cell);
        assert!(found.is_empty());
        let (low, high, count) = probed.get();
        assert!(low > 10_000 - MAX_RUN_COLS, "probed column {low}");
        assert!(high <= 10_030 + MAX_RUN_COLS, "probed column {high}");
        assert!(
            count <= 2 + 31 + usize::from(MAX_RUN_COLS) * 2,
            "{count} probes"
        );
    }
}

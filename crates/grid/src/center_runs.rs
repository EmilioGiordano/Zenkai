use zenkai_types::{CellPos, ColIdx, HAlign, RowIdx};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunCell {
    pub align: HAlign,
    pub wrap: bool,
    pub filled: bool,
    pub shows: bool,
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

    pub fn split_at(self, col: ColIdx) -> (Option<CenterRun>, Option<CenterRun>) {
        if col <= self.start {
            return (None, Some(self));
        }
        if col > self.end {
            return (Some(self), None);
        }
        (
            Some(CenterRun {
                row: self.row,
                start: self.start,
                end: col.offset(-1),
            }),
            Some(CenterRun {
                row: self.row,
                start: col,
                end: self.end,
            }),
        )
    }
}

fn follower(cell: &RunCell) -> bool {
    cell.align == HAlign::CenterContinuous && !cell.filled
}

fn starter(cell: &RunCell) -> bool {
    cell.align == HAlign::CenterContinuous && cell.filled && cell.shows && !cell.wrap
}

// The runs of one row that reach into `lo..=hi`, with their full extent: a run that
// starts off screen still centres on the whole run, so the start can sit left of `lo`
// and the end right of `hi`. A run never crosses the freeze line, so a caller with
// frozen columns splits the runs there.
pub fn center_runs(
    row: RowIdx,
    lo: ColIdx,
    hi: ColIdx,
    cell: &impl Fn(ColIdx) -> RunCell,
) -> Vec<CenterRun> {
    let mut runs = Vec::new();
    let mut edge = u32::from(lo.get());
    if lo.get() > 0 && follower(&cell(lo)) {
        let mut start = u32::from(lo.get()) - 1;
        while follower(&cell(ColIdx::clamped(start as i64))) && start > 0 {
            start -= 1;
        }
        let found = ColIdx::clamped(start as i64);
        if starter(&cell(found)) {
            let end = extend(found, cell);
            edge = u32::from(end.get()) + 1;
            runs.push(CenterRun {
                row,
                start: found,
                end,
            });
        }
    }
    let mut current = edge.max(u32::from(lo.get()));
    while current <= u32::from(hi.get()) {
        let at = ColIdx::clamped(current as i64);
        if starter(&cell(at)) {
            let end = extend(at, cell);
            runs.push(CenterRun {
                row,
                start: at,
                end,
            });
            current = u32::from(end.get()) + 1;
            if current > u32::from(ColIdx::LAST.get()) {
                break;
            }
        } else {
            current += 1;
        }
    }
    runs
}

fn extend(from: ColIdx, cell: &impl Fn(ColIdx) -> RunCell) -> ColIdx {
    let mut end = u32::from(from.get());
    while end < u32::from(ColIdx::LAST.get()) {
        let next = ColIdx::clamped(end as i64 + 1);
        if !follower(&cell(next)) {
            break;
        }
        end += 1;
    }
    ColIdx::clamped(end as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        RunCell {
            align: HAlign::General,
            wrap: false,
            filled: false,
            shows: false,
        }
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

    fn runs(slots: &[RunCell], lo: u16, hi: u16) -> Vec<(u16, u16)> {
        let all = cells(slots);
        center_runs(row(), col(lo), col(hi), &|c| all[usize::from(c.get())])
            .iter()
            .map(|run| (run.start.get(), run.end.get()))
            .collect()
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
    fn a_run_extends_past_the_right_edge() {
        assert_eq!(runs(&[text(), empty(), empty(), empty()], 1, 2), [(1, 4)]);
    }

    #[test]
    fn splitting_at_the_freeze_line_cuts_the_run_in_two() {
        let run = CenterRun {
            row: row(),
            start: col(1),
            end: col(4),
        };
        let (left, right) = run.split_at(col(3));
        assert_eq!(
            left.map(|run| (run.start.get(), run.end.get())),
            Some((1, 2))
        );
        assert_eq!(
            right.map(|run| (run.start.get(), run.end.get())),
            Some((3, 4))
        );
    }

    #[test]
    fn splitting_outside_the_run_leaves_it_whole() {
        let run = CenterRun {
            row: row(),
            start: col(1),
            end: col(4),
        };
        let (left, right) = run.split_at(col(6));
        assert_eq!(
            left.map(|run| (run.start.get(), run.end.get())),
            Some((1, 4))
        );
        assert_eq!(right, None);
    }
}

use crate::{
    constants::{LAST_COLUMN, LAST_ROW},
    expressions::types::Area,
};

/// What a cut does to the cells a formula or a name reads.
#[derive(Debug, PartialEq)]
pub(crate) enum AfterCut {
    Stays,
    Moves,
    Becomes(Area),
    Lost,
}

// The rows or the columns of an area.
#[derive(Clone, Copy, PartialEq)]
struct Lines {
    first: i32,
    last: i32,
}

impl Lines {
    fn rows(area: &Area) -> Lines {
        Lines {
            first: area.row,
            last: area.row + area.height - 1,
        }
    }

    fn columns(area: &Area) -> Lines {
        Lines {
            first: area.column,
            last: area.column + area.width - 1,
        }
    }

    fn holds(self, other: Lines) -> bool {
        self.first <= other.first && other.last <= self.last
    }

    fn meets(self, other: Lines) -> bool {
        self.first <= other.last && other.first <= self.last
    }

    // The lines around those that stay and those that move, once `cut`, which holds the first or
    // the last of them, moves by `delta`. `None` when it lands past the others without touching
    // them: Excel then leaves the range as it was.
    fn following(self, cut: Lines, delta: i32) -> Option<Lines> {
        let kept = self.without(cut)?;
        if cut.first <= self.first {
            (cut.first + delta <= self.last).then_some(Lines {
                first: (self.first + delta).min(kept.first),
                last: (cut.last + delta).max(kept.last),
            })
        } else {
            (self.first <= cut.last + delta).then_some(Lines {
                first: (cut.first + delta).min(kept.first),
                last: (self.last + delta).max(kept.last),
            })
        }
    }

    // The lines left without `gone`, which holds the first or the last of them.
    fn without(self, gone: Lines) -> Option<Lines> {
        if gone.first <= self.first {
            Some(Lines {
                first: gone.last + 1,
                last: self.last,
            })
        } else if self.last <= gone.last {
            Some(Lines {
                first: self.first,
                last: gone.first - 1,
            })
        } else {
            None
        }
    }

    // The lines left when `target` covers one end and runs past it. As in Excel, a target that
    // stops right at the end takes nothing away.
    fn not_covered_by(self, target: Lines) -> Option<Lines> {
        let runs_past = target.first < self.first || self.last < target.last;
        runs_past.then(|| self.without(target)).flatten()
    }
}

fn holds(area: &Area, read: &Area) -> bool {
    area.sheet == read.sheet
        && Lines::rows(area).holds(Lines::rows(read))
        && Lines::columns(area).holds(Lines::columns(read))
}

fn meets(area: &Area, read: &Area) -> bool {
    area.sheet == read.sheet
        && Lines::rows(area).meets(Lines::rows(read))
        && Lines::columns(area).meets(Lines::columns(read))
}

/// Where the cells of `read` are once a cut moves `cut` onto `target`, as Excel 2021 has it. A
/// range changes only when it loses or moves a whole edge, and along that edge's own direction.
pub(crate) fn after_cut(read: &Area, cut: &Area, target: &Area) -> AfterCut {
    if holds(cut, read) {
        return AfterCut::Moves;
    }
    let (rows, columns) = (Lines::rows(read), Lines::columns(read));
    let (new_rows, new_columns) = if meets(cut, read) {
        let leaves_sheet = cut.sheet != target.sheet;
        let row_delta = target.row - cut.row;
        let column_delta = target.column - cut.column;
        let (cut_rows, cut_columns) = (Lines::rows(cut), Lines::columns(cut));
        let is_whole = |lines: Lines, end: i32| {
            lines
                == Lines {
                    first: 1,
                    last: end,
                }
        };
        // `1:3` and `A:B` keep all the columns or rows they read.
        let follows_rows = (leaves_sheet || column_delta == 0)
            && cut_columns.holds(columns)
            && !is_whole(rows, LAST_ROW);
        let follows_columns = (leaves_sheet || row_delta == 0)
            && cut_rows.holds(rows)
            && !is_whole(columns, LAST_COLUMN);
        let after = |lines: Lines, cut: Lines, delta: i32| {
            if leaves_sheet {
                lines.without(cut)
            } else {
                lines.following(cut, delta)
            }
        };
        (
            follows_rows
                .then(|| after(rows, cut_rows, row_delta))
                .flatten(),
            follows_columns
                .then(|| after(columns, cut_columns, column_delta))
                .flatten(),
        )
    } else if holds(target, read) {
        return AfterCut::Lost;
    } else if meets(target, read) {
        let (over_rows, over_columns) = (Lines::rows(target), Lines::columns(target));
        (
            over_columns
                .holds(columns)
                .then(|| rows.not_covered_by(over_rows))
                .flatten(),
            over_rows
                .holds(rows)
                .then(|| columns.not_covered_by(over_columns))
                .flatten(),
        )
    } else {
        (None, None)
    };
    if new_rows.is_none() && new_columns.is_none() {
        return AfterCut::Stays;
    }
    let (rows, columns) = (new_rows.unwrap_or(rows), new_columns.unwrap_or(columns));
    AfterCut::Becomes(Area {
        sheet: read.sheet,
        row: rows.first,
        column: columns.first,
        width: columns.last - columns.first + 1,
        height: rows.last - rows.first + 1,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::{after_cut, AfterCut};
    use crate::{
        constants::{LAST_COLUMN, LAST_ROW},
        expressions::{types::Area, utils::parse_reference_a1},
    };

    fn area(text: &str) -> Area {
        let (first, last) = text.split_once(':').unwrap_or((text, text));
        let first = parse_reference_a1(first).unwrap();
        let last = parse_reference_a1(last).unwrap();
        Area {
            sheet: 0,
            row: first.row,
            column: first.column,
            width: last.column - first.column + 1,
            height: last.row - first.row + 1,
        }
    }

    fn after(read: &str, cut: &str, target: &str) -> AfterCut {
        after_cut(&area(read), &area(cut), &area(target))
    }

    #[test]
    fn an_edge_that_moves_away_stretches_the_range_on_every_side() {
        for (read, cut, target, expected) in [
            ("C3:C9", "C8:C9", "C11:C12", "C3:C12"),
            ("C3:C9", "C3:C4", "C1:C2", "C1:C9"),
            ("C3:F4", "F1:F9", "H1:H9", "C3:H4"),
            ("C3:F4", "C3:C4", "A3:A4", "A3:F4"),
        ] {
            assert_eq!(
                after(read, cut, target),
                AfterCut::Becomes(area(expected)),
                "{read}"
            );
        }
    }

    #[test]
    fn an_edge_that_moves_inwards_shrinks_the_range_to_the_cells_left() {
        for (read, cut, target, expected) in [
            ("C3:C9", "C3:C4", "C4:C5", "C4:C9"),
            ("C3:C9", "C3:C4", "C7:C8", "C5:C9"),
            ("C3:C9", "C8:C9", "C4:C5", "C3:C7"),
            ("C3:F4", "F3:F4", "D3:D4", "C3:E4"),
        ] {
            assert_eq!(
                after(read, cut, target),
                AfterCut::Becomes(area(expected)),
                "{read}"
            );
        }
    }

    #[test]
    fn a_cut_that_lands_past_the_other_edge_and_on_it_moves_both() {
        for (read, cut, target, expected) in [
            ("C3:C9", "C3:C4", "C9:C10", "C5:C10"),
            ("C3:C9", "C8:C9", "C2:C3", "C2:C7"),
            ("C3:F4", "C3:D4", "F3:G4", "E3:G4"),
        ] {
            assert_eq!(
                after(read, cut, target),
                AfterCut::Becomes(area(expected)),
                "{read}"
            );
        }
    }

    #[test]
    fn a_range_stays_when_its_edge_leaves_past_the_other_or_sideways() {
        for (read, cut, target) in [
            ("C3:C9", "C3:C4", "C20:C21"),
            ("C3:C9", "C3:C4", "D3:D4"),
            ("C3:C9", "C3:C4", "D4:D5"),
            ("C3:C9", "C5:C6", "C20:C21"),
            ("C3:D9", "C3:C4", "C1:C2"),
        ] {
            assert_eq!(after(read, cut, target), AfterCut::Stays, "{read} {target}");
        }
    }

    #[test]
    fn a_target_that_runs_past_an_edge_takes_it() {
        for (read, target, expected) in [
            ("C3:C9", "C1:C4", "C5:C9"),
            ("C3:C9", "B8:D12", "C3:C7"),
            ("C3:F4", "B1:C9", "D3:F4"),
            ("C3:F4", "E3:G4", "C3:D4"),
        ] {
            assert_eq!(
                after(read, "M20:Q30", target),
                AfterCut::Becomes(area(expected)),
                "{target}"
            );
        }
        for target in ["C3:C4", "C8:C9", "C5:C6", "D1:D20"] {
            assert_eq!(after("C3:C9", "M20:Q30", target), AfterCut::Stays);
        }
        assert_eq!(after("C3:C9", "M20:Q30", "C3:C9"), AfterCut::Lost);
    }

    #[test]
    fn whole_rows_and_columns_change_only_across() {
        let (last_row, last_column) = (LAST_ROW, LAST_COLUMN);
        let whole = |row: i32, column: i32, width: i32, height: i32| Area {
            sheet: 0,
            row,
            column,
            width,
            height,
        };
        let rows = whole(1, 1, last_column, 3);
        let columns = whole(1, 1, 2, last_row);
        for (cut, target) in [("A1:A3", "C1:C3"), ("A1:B4", "A6:B9")] {
            for read in [&rows, &columns] {
                assert_eq!(after_cut(read, &area(cut), &area(target)), AfterCut::Stays);
            }
        }
        let third = whole(3, 1, last_column, 1);
        let fifth = whole(5, 1, last_column, 1);
        assert_eq!(
            after_cut(&rows, &third, &fifth),
            AfterCut::Becomes(whole(1, 1, last_column, 5))
        );
    }

    #[test]
    fn a_cut_to_another_sheet_takes_an_edge_with_it() {
        let target = Area {
            sheet: 1,
            ..area("B2:B3")
        };
        let cut = area("A1:A2");
        assert_eq!(after_cut(&area("A1"), &cut, &target), AfterCut::Moves);
        assert_eq!(
            after_cut(&area("A1:A5"), &cut, &target),
            AfterCut::Becomes(area("A3:A5"))
        );
        assert_eq!(after_cut(&area("A1:B5"), &cut, &target), AfterCut::Stays);
        assert_eq!(after_cut(&area("B2"), &cut, &target), AfterCut::Stays);
        let read = Area {
            sheet: 1,
            ..area("B2")
        };
        assert_eq!(after_cut(&read, &cut, &target), AfterCut::Lost);
    }
}

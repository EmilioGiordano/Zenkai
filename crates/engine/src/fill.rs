use zenkai_types::{CellPos, ColIdx, Range, RowIdx};

// What the fill handle does with the source cells. `Auto` is Excel's default for them:
// a series for two or more numbers, dates and text ending in a number, copies for the rest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FillMode {
    #[default]
    Auto,
    Copy,
    Series,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillDirection {
    Down,
    Right,
    Up,
    Left,
}

impl FillDirection {
    // The grid's `target_for` grows a drag by the same rule: the axis the target passes the
    // source by more cells, vertical on a tie.
    pub fn between(source: Range, target: Range) -> Option<FillDirection> {
        let below = i64::from(target.end.row.get()) - i64::from(source.end.row.get());
        let above = i64::from(source.start.row.get()) - i64::from(target.start.row.get());
        let right = i64::from(target.end.col.get()) - i64::from(source.end.col.get());
        let left = i64::from(source.start.col.get()) - i64::from(target.start.col.get());
        let vertical = below.max(above);
        let horizontal = right.max(left);
        if vertical <= 0 && horizontal <= 0 {
            None
        } else if vertical >= horizontal {
            Some(if below > 0 {
                FillDirection::Down
            } else {
                FillDirection::Up
            })
        } else if right > 0 {
            Some(FillDirection::Right)
        } else {
            Some(FillDirection::Left)
        }
    }

    // Down and up fill each source column; right and left each source row.
    pub(crate) fn fills_columns(self) -> bool {
        matches!(self, FillDirection::Down | FillDirection::Up)
    }

    // The cells of `target` past the source in this direction, which the fill writes.
    pub(crate) fn past(self, source: Range, target: Range) -> Range {
        match self {
            FillDirection::Down => Range::new(
                CellPos::new(source.end.row.offset(1), source.start.col),
                CellPos::new(target.end.row, source.end.col),
            ),
            FillDirection::Up => Range::new(
                CellPos::new(target.start.row, source.start.col),
                CellPos::new(source.start.row.offset(-1), source.end.col),
            ),
            FillDirection::Right => Range::new(
                CellPos::new(source.start.row, source.end.col.offset(1)),
                CellPos::new(source.end.row, target.end.col),
            ),
            FillDirection::Left => Range::new(
                CellPos::new(source.start.row, target.start.col),
                CellPos::new(source.end.row, source.start.col.offset(-1)),
            ),
        }
    }
}

// What a plain drag over the source does, and so what the modifier changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillOutlook {
    Series,
    Copies,
    CopiesOnly,
}

impl FillOutlook {
    // The mode a drag with the modifier held gets; with nothing to count the modifier is
    // a no-op, so it copies as well.
    pub fn toggled(self) -> FillMode {
        match self {
            FillOutlook::Series | FillOutlook::CopiesOnly => FillMode::Copy,
            FillOutlook::Copies => FillMode::Series,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilledDown {
    Nothing,
    Filled {
        last: RowIdx,
        stopped_before: Option<RowIdx>,
    },
}

// The rows a double click on the fill handle fills. The neighbour is the column left of the
// source when its cell on the source's bottom row has data, else the column right of it;
// its unbroken run of data from that row down sets the end. A filled cell in a source
// column ends the fill one row above it, so nothing is overwritten.
pub(crate) fn plan_fill_down(
    filled: impl Fn(CellPos) -> bool,
    source: Range,
    last_used: RowIdx,
) -> FilledDown {
    let bottom = source.end.row.get();
    let at = |row: u32, col: ColIdx| CellPos::new(RowIdx::clamped(i64::from(row)), col);
    let left = source.start.col.get().checked_sub(1).and_then(ColIdx::new);
    let right = ColIdx::new(source.end.col.get() + 1);
    let neighbour = [left, right]
        .into_iter()
        .flatten()
        .find(|col| filled(at(bottom, *col)));
    let Some(neighbour) = neighbour else {
        return FilledDown::Nothing;
    };
    let run_end = (bottom + 1..=last_used.get())
        .take_while(|row| filled(at(*row, neighbour)))
        .last();
    let Some(run_end) = run_end else {
        return FilledDown::Nothing;
    };
    let taken = (bottom + 1..=run_end).find(|row| {
        (source.start.col.get()..=source.end.col.get())
            .any(|col| filled(at(*row, ColIdx::clamped(i64::from(col)))))
    });
    match taken {
        Some(row) if row == bottom + 1 => FilledDown::Nothing,
        Some(row) => FilledDown::Filled {
            last: RowIdx::clamped(i64::from(row) - 1),
            stopped_before: Some(RowIdx::clamped(i64::from(row))),
        },
        None => FilledDown::Filled {
            last: RowIdx::clamped(i64::from(run_end)),
            stopped_before: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn at(row: u32, col: u16) -> CellPos {
        CellPos::new(RowIdx::new(row).unwrap(), ColIdx::new(col).unwrap())
    }

    fn plan(filled: &[(u32, u16)], source: Range, last_used: u32) -> FilledDown {
        let filled: HashSet<CellPos> = filled.iter().map(|(row, col)| at(*row, *col)).collect();
        plan_fill_down(
            |pos| filled.contains(&pos),
            source,
            RowIdx::new(last_used).unwrap(),
        )
    }

    fn column(col: u16, rows: std::ops::RangeInclusive<u32>) -> Vec<(u32, u16)> {
        rows.map(|row| (row, col)).collect()
    }

    fn ends_at(last: u32) -> FilledDown {
        FilledDown::Filled {
            last: RowIdx::new(last).unwrap(),
            stopped_before: None,
        }
    }

    #[test]
    fn the_left_neighbour_sets_the_end() {
        let mut filled = column(0, 1..=500);
        filled.push((1, 1));
        let source = Range::single(at(1, 1));
        assert_eq!(plan(&filled, source, 500), ends_at(500));
    }

    #[test]
    fn the_right_neighbour_is_used_when_the_left_is_empty_at_the_bottom_row() {
        let mut filled = column(2, 1..=6);
        filled.push((1, 1));
        let source = Range::single(at(1, 1));
        assert_eq!(plan(&filled, source, 6), ends_at(6));
    }

    #[test]
    fn the_left_neighbour_wins_when_both_have_data() {
        let mut filled = column(0, 1..=3);
        filled.extend(column(2, 1..=9));
        let source = Range::single(at(1, 1));
        assert_eq!(plan(&filled, source, 9), ends_at(3));
    }

    #[test]
    fn a_gap_ends_the_run() {
        let mut filled = column(0, 1..=3);
        filled.extend(column(0, 5..=6));
        let source = Range::single(at(1, 1));
        assert_eq!(plan(&filled, source, 6), ends_at(3));
    }

    #[test]
    fn a_filled_cell_in_the_fill_column_stops_the_fill_above_it() {
        let mut filled = column(0, 1..=6);
        filled.push((5, 1));
        let source = Range::single(at(1, 1));
        assert_eq!(
            plan(&filled, source, 6),
            FilledDown::Filled {
                last: RowIdx::new(4).unwrap(),
                stopped_before: Some(RowIdx::new(5).unwrap()),
            }
        );
    }

    #[test]
    fn the_cell_below_being_filled_leaves_nothing_to_do() {
        let mut filled = column(0, 1..=6);
        filled.push((2, 1));
        let source = Range::single(at(1, 1));
        assert_eq!(plan(&filled, source, 6), FilledDown::Nothing);
    }

    #[test]
    fn no_neighbour_data_leaves_nothing_to_do() {
        let source = Range::single(at(1, 1));
        assert_eq!(plan(&[(1, 1)], source, 1), FilledDown::Nothing);
        assert_eq!(plan(&column(0, 2..=9), source, 9), FilledDown::Nothing);
    }

    #[test]
    fn a_neighbour_that_ends_on_the_source_row_leaves_nothing_to_do() {
        let source = Range::single(at(1, 1));
        assert_eq!(plan(&column(0, 1..=1), source, 1), FilledDown::Nothing);
    }

    #[test]
    fn several_columns_use_the_columns_around_the_selection() {
        let mut filled = column(0, 1..=4);
        filled.extend([(1, 1), (1, 2)]);
        let source = Range::new(at(1, 1), at(1, 2));
        assert_eq!(plan(&filled, source, 4), ends_at(4));
        let mut filled = column(3, 1..=4);
        filled.extend([(1, 1), (1, 2)]);
        assert_eq!(plan(&filled, source, 4), ends_at(4));
    }

    #[test]
    fn any_source_column_with_data_stops_the_fill() {
        let mut filled = column(0, 1..=6);
        filled.extend([(1, 1), (1, 2), (4, 2)]);
        let source = Range::new(at(1, 1), at(1, 2));
        assert_eq!(
            plan(&filled, source, 6),
            FilledDown::Filled {
                last: RowIdx::new(3).unwrap(),
                stopped_before: Some(RowIdx::new(4).unwrap()),
            }
        );
    }

    #[test]
    fn a_source_in_the_first_column_has_no_left_neighbour() {
        let mut filled = column(1, 0..=3);
        filled.push((0, 0));
        let source = Range::single(at(0, 0));
        assert_eq!(plan(&filled, source, 3), ends_at(3));
    }

    #[test]
    fn the_modifier_flips_the_default_and_copies_when_there_is_nothing_to_count() {
        assert_eq!(FillOutlook::Series.toggled(), FillMode::Copy);
        assert_eq!(FillOutlook::Copies.toggled(), FillMode::Series);
        assert_eq!(FillOutlook::CopiesOnly.toggled(), FillMode::Copy);
    }

    #[test]
    fn the_direction_follows_the_edge_the_target_passes() {
        let source = Range::new(at(1, 1), at(2, 2));
        let down = Range::new(at(1, 1), at(5, 2));
        let right = Range::new(at(1, 1), at(2, 6));
        assert_eq!(
            FillDirection::between(source, down),
            Some(FillDirection::Down)
        );
        assert_eq!(
            FillDirection::between(source, right),
            Some(FillDirection::Right)
        );
        assert_eq!(FillDirection::between(source, source), None);
    }

    #[test]
    fn a_target_grown_above_or_left_fills_up_or_left() {
        let source = Range::new(at(4, 4), at(5, 5));
        let up = Range::new(at(1, 4), at(5, 5));
        let left = Range::new(at(4, 1), at(5, 5));
        assert_eq!(FillDirection::between(source, up), Some(FillDirection::Up));
        assert_eq!(
            FillDirection::between(source, left),
            Some(FillDirection::Left)
        );
        assert_eq!(
            FillDirection::Up.past(source, up),
            Range::new(at(1, 4), at(3, 5))
        );
        assert_eq!(
            FillDirection::Left.past(source, left),
            Range::new(at(4, 1), at(5, 3))
        );
    }

    #[test]
    fn a_diagonal_target_fills_along_the_axis_it_passes_most_and_down_or_up_on_a_tie() {
        let source = Range::new(at(4, 4), at(5, 5));
        let more_right = Range::new(at(4, 4), at(7, 9));
        let more_down = Range::new(at(4, 4), at(9, 7));
        let tie_down_right = Range::new(at(4, 4), at(8, 8));
        let more_left = Range::new(at(2, 0), at(5, 5));
        let tie_up_left = Range::new(at(1, 1), at(5, 5));
        assert_eq!(
            FillDirection::between(source, more_right),
            Some(FillDirection::Right)
        );
        assert_eq!(
            FillDirection::between(source, more_down),
            Some(FillDirection::Down)
        );
        assert_eq!(
            FillDirection::between(source, tie_down_right),
            Some(FillDirection::Down)
        );
        assert_eq!(
            FillDirection::between(source, more_left),
            Some(FillDirection::Left)
        );
        assert_eq!(
            FillDirection::between(source, tie_up_left),
            Some(FillDirection::Up)
        );
    }

    #[test]
    fn the_cells_past_the_source_down_or_right_exclude_the_source() {
        let source = Range::new(at(1, 1), at(2, 2));
        let down = Range::new(at(1, 1), at(5, 2));
        let right = Range::new(at(1, 1), at(2, 6));
        assert_eq!(
            FillDirection::Down.past(source, down),
            Range::new(at(3, 1), at(5, 2))
        );
        assert_eq!(
            FillDirection::Right.past(source, right),
            Range::new(at(1, 3), at(2, 6))
        );
    }
}

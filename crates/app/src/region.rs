use std::cell::Cell;

use zenkai_types::{CellPos, ColIdx, MAX_COLS, MAX_ROWS, Range, RowIdx};

// Generous for a data block, small enough that the scan never stalls the UI thread.
pub(crate) const MAX_REGION_CELLS: u64 = 2_000_000;

// The scan on a worker reads cells, not area: a dense table costs about one read per row,
// so this covers a full sheet of data and still ends on a hostile sparse one.
pub(crate) const MAX_REGION_PROBES: u64 = 40_000_000;

struct Limits {
    last: CellPos,
    cells: u64,
    probes: u64,
}

struct Grown {
    range: Range,
    complete: bool,
}

/// Excel's current region: the block around `active` bounded by empty rows and columns
/// (diagonal neighbours count, as in Excel). It stops growing past `MAX_REGION_CELLS`, so it
/// is for the UI thread; a table that large goes through `used_region`.
pub fn current_region(active: CellPos, filled: impl Fn(CellPos) -> bool) -> Range {
    let sheet_end = CellPos::new(
        RowIdx::clamped(i64::from(MAX_ROWS) - 1),
        ColIdx::clamped(i64::from(MAX_COLS) - 1),
    );
    let limits = Limits {
        last: sheet_end,
        cells: MAX_REGION_CELLS,
        probes: u64::MAX,
    };
    grow(active, &limits, filled).range
}

/// The same region without a size cap, read only inside the used area (`used_end` is its
/// last cell) and limited by the number of cells read instead. `None` when the scan hit
/// that limit, so a caller never acts on a region that stopped short.
pub fn used_region(
    active: CellPos,
    used_end: CellPos,
    filled: impl Fn(CellPos) -> bool,
) -> Option<Range> {
    let limits = Limits {
        last: used_end,
        cells: u64::MAX,
        probes: MAX_REGION_PROBES,
    };
    let grown = grow(active, &limits, filled);
    grown.complete.then_some(grown.range)
}

/// Whether the cell or any of its eight neighbours has contents, which is what makes a
/// current region more than the cell itself.
pub fn any_filled_around(active: CellPos, filled: impl Fn(CellPos) -> bool) -> bool {
    let (row, col) = (i64::from(active.row.get()), i64::from(active.col.get()));
    (row - 1..=row + 1).any(|r| {
        (col - 1..=col + 1).any(|c| {
            (0..i64::from(MAX_ROWS)).contains(&r)
                && (0..i64::from(MAX_COLS)).contains(&c)
                && filled(CellPos::new(RowIdx::clamped(r), ColIdx::clamped(c)))
        })
    })
}

fn grow(active: CellPos, limits: &Limits, filled: impl Fn(CellPos) -> bool) -> Grown {
    let (mut top, mut left) = (i64::from(active.row.get()), i64::from(active.col.get()));
    let (mut bottom, mut right) = (top, left);
    let last_row = i64::from(limits.last.row.get());
    let last_col = i64::from(limits.last.col.get());
    let probes = Cell::new(0_u64);
    let at = |row: i64, col: i64| CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col));
    let probe = |pos: CellPos| {
        probes.set(probes.get() + 1);
        filled(pos)
    };
    let any_in_row = |row: i64, from: i64, to: i64| {
        (0..=last_row).contains(&row)
            && (from.max(0)..=to.min(last_col)).any(|col| probe(at(row, col)))
    };
    let any_in_col = |col: i64, from: i64, to: i64| {
        (0..=last_col).contains(&col)
            && (from.max(0)..=to.min(last_row)).any(|row| probe(at(row, col)))
    };
    // Checked at every step, so even one dense edge cannot run past the limits.
    let within = |top: i64, left: i64, bottom: i64, right: i64| {
        ((bottom - top + 1) as u64) * ((right - left + 1) as u64) <= limits.cells
            && probes.get() <= limits.probes
    };
    loop {
        let mut grew = false;
        // Each edge runs to its end before the others are checked, so a tall block costs
        // one pass per edge rather than one pass per row.
        while within(top, left, bottom, right) && any_in_row(top - 1, left - 1, right + 1) {
            top -= 1;
            grew = true;
        }
        while within(top, left, bottom, right) && any_in_row(bottom + 1, left - 1, right + 1) {
            bottom += 1;
            grew = true;
        }
        while within(top, left, bottom, right) && any_in_col(left - 1, top - 1, bottom + 1) {
            left -= 1;
            grew = true;
        }
        while within(top, left, bottom, right) && any_in_col(right + 1, top - 1, bottom + 1) {
            right += 1;
            grew = true;
        }
        if !grew || !within(top, left, bottom, right) {
            break;
        }
    }
    Grown {
        range: Range::new(at(top, left), at(bottom, right)),
        complete: within(top, left, bottom, right),
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_REGION_CELLS, any_filled_around, current_region, used_region};
    use zenkai_types::{CellPos, ColIdx, MAX_COLS, MAX_ROWS, Range, RowIdx};

    fn pos(a1: &str) -> CellPos {
        CellPos::parse_a1(a1).unwrap()
    }

    #[test]
    fn grows_to_the_block_including_diagonals() {
        let filled = ["B2", "C2", "B3", "C3", "D4", "F9"].map(pos);
        let region = current_region(pos("B2"), |p| filled.contains(&p));
        assert_eq!(region, Range::new(pos("B2"), pos("D4")));
    }

    #[test]
    fn an_isolated_empty_cell_is_its_own_region() {
        let region = current_region(pos("H8"), |_| false);
        assert_eq!(region, Range::single(pos("H8")));
    }

    #[test]
    fn a_block_in_the_top_left_corner_stops_at_the_sheet_edge() {
        let filled = ["A1", "B1", "A2", "B2"].map(pos);
        let region = current_region(pos("A1"), |p| filled.contains(&p));
        assert_eq!(region, Range::new(pos("A1"), pos("B2")));
    }

    #[test]
    fn a_block_in_the_last_row_and_column_stops_at_the_sheet_edge() {
        let last = CellPos::new(
            RowIdx::clamped(i64::from(MAX_ROWS) - 1),
            ColIdx::clamped(i64::from(MAX_COLS) - 1),
        );
        let above = CellPos::new(RowIdx::clamped(i64::from(MAX_ROWS) - 2), last.col);
        let filled = [last, above];
        let region = current_region(last, |p| filled.contains(&p));
        assert_eq!(region, Range::new(above, last));
    }

    #[test]
    fn a_fully_filled_sheet_stops_growing_at_the_cap() {
        let region = current_region(pos("A1"), |_| true);
        assert!(region.cell_count() <= MAX_REGION_CELLS + u64::from(MAX_ROWS));
        assert!(region.cell_count() < u64::from(MAX_ROWS) * u64::from(MAX_COLS));
    }

    // The shape of the sales sheet of issue 459: past 1M rows the old area cap stopped the
    // scan after the first column, whatever the types of the columns were.
    const TABLE_ROWS: u32 = 1_000_001;
    const TABLE_COLS: u16 = 8;

    fn in_table(p: CellPos) -> bool {
        p.row.get() < TABLE_ROWS && p.col.get() < TABLE_COLS
    }

    fn table_end() -> CellPos {
        CellPos::new(
            RowIdx::clamped(i64::from(TABLE_ROWS) - 1),
            ColIdx::clamped(i64::from(TABLE_COLS) - 1),
        )
    }

    #[test]
    fn a_table_past_the_area_cap_is_cut_by_the_ui_thread_scan() {
        let region = current_region(pos("A1"), in_table);
        assert!(region.cols() < TABLE_COLS);
    }

    #[test]
    fn a_table_past_the_area_cap_is_whole_from_any_of_its_columns() {
        for start in ["A1", "D1", "H1", "D500000", "H1000001"] {
            let region = used_region(pos(start), table_end(), in_table);
            assert_eq!(
                region,
                Some(Range::new(pos("A1"), table_end())),
                "from {start}"
            );
        }
    }

    #[test]
    fn a_cell_outside_the_used_area_has_no_region() {
        let region = used_region(pos("K20"), table_end(), in_table);
        assert_eq!(region, Some(Range::single(pos("K20"))));
    }

    #[test]
    fn a_scan_past_the_probe_limit_gives_no_region() {
        // A staircase makes every pass of the scan grow by one row and one column.
        let stairs = |p: CellPos| p.row.get() == u32::from(p.col.get());
        let end = CellPos::new(RowIdx::clamped(19_999), ColIdx::clamped(19_999));
        assert_eq!(used_region(pos("A1"), end, stairs), None);
    }

    #[test]
    fn a_cell_is_filled_around_when_it_or_a_neighbour_has_contents() {
        let filled = ["B2", "H8"].map(pos);
        let around = |a1: &str| any_filled_around(pos(a1), |p| filled.contains(&p));
        assert!(around("B2"));
        assert!(around("A1"));
        assert!(around("C3"));
        assert!(!around("D4"));
        assert!(!around("F20"));
    }
}

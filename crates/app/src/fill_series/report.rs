use zenkai_engine::{SeriesIn, SeriesReach, SeriesRefusal};
use zenkai_i18n::{number, t};
use zenkai_types::{CellPos, Range};

use super::state::{FieldError, FocusTarget, Kind, StopError};

#[derive(Clone, Copy)]
enum KindOfSeed {
    Empty,
    Error,
    Text,
    Formula,
}

// Validation runs on OK only, never on every keystroke.
pub fn field_text(error: FieldError) -> (String, FocusTarget) {
    match error {
        FieldError::Step => (t!("series.e_step").to_string(), FocusTarget::Step),
        FieldError::Stop(StopError::NotNumber) => {
            (t!("series.e_stop").to_string(), FocusTarget::Stop)
        }
        FieldError::Stop(StopError::NotDate) => {
            (t!("series.e_stop_date").to_string(), FocusTarget::Stop)
        }
    }
}

// First failure wins, in the order Validation.html draws: Step, Stop, seed,
// single cell, unreachable, ahead, edge, limit. AutoFill shows no Stop value,
// so its limit message points at the Type group instead.
pub fn engine_refusal_text(
    refusal: &SeriesRefusal,
    kind: Kind,
    step_text: &str,
    stop_text: &str,
) -> (String, FocusTarget) {
    match refusal {
        SeriesRefusal::StopNeeded => (t!("series.e_stop_needed").to_string(), FocusTarget::Stop),
        SeriesRefusal::Unreachable => (
            t!("series.e_unreachable", step = step_text, stop = stop_text),
            FocusTarget::Stop,
        ),
        SeriesRefusal::SeedEmpty(cell) => seed_text(KindOfSeed::Empty, *cell, ""),
        SeriesRefusal::SeedError { cell, error } => seed_text(KindOfSeed::Error, *cell, error),
        SeriesRefusal::SeedText(cell) => seed_text(KindOfSeed::Text, *cell, ""),
        SeriesRefusal::SeedFormula(cell) => seed_text(KindOfSeed::Formula, *cell, ""),
        SeriesRefusal::TooManyCells if kind == Kind::AutoFill => {
            (t!("series.e_too_many_auto").to_string(), FocusTarget::Kind)
        }
        SeriesRefusal::TooManyCells => (t!("series.e_too_many").to_string(), FocusTarget::Stop),
        SeriesRefusal::PastSheetEdge => (t!("series.e_edge").to_string(), FocusTarget::Stop),
        SeriesRefusal::Merged(range) => (
            t!("series.e_merged_ahead", range = range),
            FocusTarget::Stop,
        ),
        SeriesRefusal::Array(range) => {
            (t!("series.e_array_ahead", range = range), FocusTarget::Stop)
        }
    }
}

fn seed_text(kind: KindOfSeed, cell: CellPos, error: &str) -> (String, FocusTarget) {
    match kind {
        KindOfSeed::Empty => (t!("series.e_seed_empty", cell = cell), FocusTarget::Axis),
        KindOfSeed::Error => (
            t!("series.e_seed_error", cell = cell, error = error),
            FocusTarget::Axis,
        ),
        KindOfSeed::Text => (t!("series.e_seed_text", cell = cell), FocusTarget::Kind),
        KindOfSeed::Formula => (t!("series.e_seed_formula", cell = cell), FocusTarget::Kind),
    }
}

pub fn result_text(reach: SeriesReach, series_in: SeriesIn) -> String {
    let row = number(u64::from(reach.last.row.get()) + 1);
    let column = reach.last.col.letters();
    let lines = u64::from(reach.lines);
    match (series_in, reach.lines > 1, reach.stopped) {
        (SeriesIn::Columns, true, _) => t!("series.n_done_columns", count = lines, row = row),
        (SeriesIn::Rows, true, _) => t!("series.n_done_rows", count = lines, column = column),
        (SeriesIn::Columns, false, true) => t!("series.n_stop_down", row = row),
        (SeriesIn::Columns, false, false) => t!("series.n_done_down", row = row),
        (SeriesIn::Rows, false, true) => t!("series.n_stop_right", column = column),
        (SeriesIn::Rows, false, false) => t!("series.n_done_right", column = column),
    }
}

pub fn busy_text(done: u64, total: u64) -> String {
    t!(
        "series.busy_progress",
        done = number(done),
        total = number(total)
    )
}

#[cfg(test)]
mod tests {
    use zenkai_engine::{SeriesIn, SeriesReach, SeriesRefusal};
    use zenkai_types::{CellPos, ColIdx, Range, RowIdx};

    use super::{FocusTarget, Kind, engine_refusal_text, result_text};
    use zenkai_i18n::t;

    fn at(row: i64, col: i64) -> CellPos {
        CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col))
    }

    fn reach(lines: u32, last: CellPos, stopped: bool) -> SeriesReach {
        SeriesReach {
            lines,
            last,
            stopped,
        }
    }

    #[test]
    fn the_replace_warning_counts_cells_in_the_written_range() {
        let range = Range::new(at(1, 0), at(5, 0));
        assert_eq!(
            t!("series.c_count", count = 1u64, range = range),
            "1 cell in A2:A6 already contains data."
        );
        assert_eq!(
            t!("series.c_count", count = 3u64, range = range),
            "3 cells in A2:A6 already contain data."
        );
        assert_eq!(
            t!("series.c_count", count = 12_400u64, range = range),
            "12,400 cells in A2:A6 already contain data."
        );
    }

    #[test]
    fn a_single_series_names_where_it_ended_and_whether_it_reached_the_stop_value() {
        let down = |stopped| result_text(reach(1, at(4, 0), stopped), SeriesIn::Columns);
        assert_eq!(down(false), "Filled down to row 5.");
        assert_eq!(
            down(true),
            "Filled down to row 5. The series reached its Stop value."
        );
        let right = |stopped| result_text(reach(1, at(0, 3), stopped), SeriesIn::Rows);
        assert_eq!(right(false), "Filled right to column D.");
        assert_eq!(
            right(true),
            "Filled right to column D. The series reached its Stop value."
        );
    }

    #[test]
    fn several_series_are_counted_and_the_longest_is_named() {
        assert_eq!(
            result_text(reach(3, at(4, 2), false), SeriesIn::Columns),
            "Filled 3 columns, the longest down to row 5."
        );
        assert_eq!(
            result_text(reach(2, at(1, 3), true), SeriesIn::Rows),
            "Filled 2 rows, the longest right to column D."
        );
    }

    #[test]
    fn the_cell_limit_points_at_the_type_group_under_autofill() {
        let limit = |kind| engine_refusal_text(&SeriesRefusal::TooManyCells, kind, "1", "");
        let (message, target) = limit(Kind::Linear);
        assert_eq!(
            message,
            "The series would change more than 1,000,000 cells. Use a smaller Stop value."
        );
        assert_eq!(target, FocusTarget::Stop);
        let (message, target) = limit(Kind::AutoFill);
        assert!(message.starts_with("AutoFill would change more than 1,000,000 cells."));
        assert_eq!(target, FocusTarget::Kind);
    }

    #[test]
    fn a_stop_the_step_never_reaches_names_both_texts() {
        let (message, target) =
            engine_refusal_text(&SeriesRefusal::Unreachable, Kind::Linear, "-1", "10");
        assert_eq!(
            message,
            "With a Step value of -1 the series never reaches the Stop value 10. Change the Step value or the Stop value."
        );
        assert_eq!(target, FocusTarget::Stop);
    }
}

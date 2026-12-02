use zenkai_engine::SeriesRefusal;
use zenkai_i18n::{number, t};
use zenkai_types::{CellPos, Range};

use super::state::{FieldError, FocusTarget, StopError};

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

pub fn stop_needed_message() -> String {
    t!("series.e_stop_needed").to_string()
}

// First failure wins, in the order Validation.html draws: Step, Stop, seed,
// single cell, unreachable, ahead, edge, limit.
pub fn engine_refusal_text(
    refusal: &SeriesRefusal,
    step_text: &str,
    stop_text: &str,
) -> (String, FocusTarget) {
    match refusal {
        SeriesRefusal::StopNeeded => (stop_needed_message(), FocusTarget::Stop),
        SeriesRefusal::Unreachable => (
            t!("series.e_unreachable", step = step_text, stop = stop_text),
            FocusTarget::Stop,
        ),
        SeriesRefusal::SeedEmpty(cell) => seed_text(KindOfSeed::Empty, *cell, ""),
        SeriesRefusal::SeedError { cell, error } => seed_text(KindOfSeed::Error, *cell, error),
        SeriesRefusal::SeedText(cell) => seed_text(KindOfSeed::Text, *cell, ""),
        SeriesRefusal::SeedFormula(cell) => seed_text(KindOfSeed::Formula, *cell, ""),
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

pub fn seed_text(kind: KindOfSeed, cell: CellPos, error: &str) -> (String, FocusTarget) {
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

#[derive(Clone, Copy)]
pub enum KindOfSeed {
    Empty,
    Error,
    Text,
    Formula,
}

pub fn warning_body() -> String {
    t!("series.c_body").to_string()
}

pub fn warning_count(count: u64, range: Range) -> String {
    t!("series.c_count", count = count, range = range)
}

pub fn warning_undo() -> String {
    t!("series.c_undo").to_string()
}

pub fn result_down(row: u32, stopped: bool) -> String {
    if stopped {
        t!("series.n_stop_down", row = number(u64::from(row)))
    } else {
        t!("series.n_done_down", row = number(u64::from(row)))
    }
}

pub fn result_right(column: String, stopped: bool) -> String {
    if stopped {
        t!("series.n_stop_right", column = column)
    } else {
        t!("series.n_done_right", column = column)
    }
}

pub fn result_columns(count: u32, row: u32) -> String {
    t!(
        "series.n_done_columns",
        count = u64::from(count),
        row = number(u64::from(row))
    )
}

pub fn result_rows(count: u32, column: String) -> String {
    t!(
        "series.n_done_rows",
        count = u64::from(count),
        column = column
    )
}

pub fn cancelled_text() -> String {
    t!("series.n_cancelled").to_string()
}

pub fn merged_text(range: Range) -> String {
    t!("series.n_merged", range = range)
}

pub fn array_text(range: Range) -> String {
    t!("series.n_array", range = range)
}

pub fn busy_text(done: u64, total: u64) -> String {
    t!(
        "series.busy_progress",
        done = number(done),
        total = number(total)
    )
}

pub fn busy_hint() -> String {
    t!("series.busy_hint").to_string()
}

#[cfg(test)]
mod tests {
    use zenkai_types::{CellPos, ColIdx, Range, RowIdx};

    use super::{warning_count, warning_undo};

    fn range() -> Range {
        Range::new(
            CellPos::new(RowIdx::clamped(1), ColIdx::clamped(0)),
            CellPos::new(RowIdx::clamped(5), ColIdx::clamped(0)),
        )
    }

    #[test]
    fn the_replace_warning_counts_cells_in_the_written_range() {
        let one = warning_count(1, range());
        assert!(one.contains('1'), "{one}");
        assert!(one.contains("A2:A6"), "{one}");
        let many = warning_count(3, range());
        assert!(many.contains('3'), "{many}");
    }

    #[test]
    fn the_replace_warning_names_one_undo_step() {
        assert!(warning_undo().contains("Ctrl+Z"));
    }
}

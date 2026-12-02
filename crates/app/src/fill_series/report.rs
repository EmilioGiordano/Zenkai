use zenkai_engine::SeriesRefusal;
use zenkai_i18n::{number, t};
use zenkai_types::{CellPos, Range};

use super::state::{FocusTarget, StopError};

// Validation runs on OK only, never on every keystroke.
pub fn field_message(step_invalid: bool, stop: Result<(), StopError>) -> Option<String> {
    if step_invalid {
        return Some(t!("series.e_step").into_owned());
    }
    match stop {
        Ok(()) => None,
        Err(StopError::NotNumber) => Some(t!("series.e_stop").into_owned()),
        Err(StopError::NotDate) => Some(t!("series.e_stop_date").into_owned()),
    }
}

pub fn stop_needed_message() -> String {
    t!("series.e_stop_needed").into_owned()
}

// First failure wins, in the order Validation.html draws: Step, Stop, seed,
// single cell, unreachable, ahead, edge, limit. Unreachable needs the typed
// Step and Stop texts, so the caller builds it with unreachable_text.
pub fn engine_refusal_text(refusal: &SeriesRefusal) -> Option<(String, FocusTarget)> {
    let refusal = match refusal {
        SeriesRefusal::StopNeeded => (stop_needed_message(), FocusTarget::Stop),
        SeriesRefusal::Unreachable => return None,
        SeriesRefusal::SeedEmpty(cell) => (
            t!("series.e_seed_empty", cell = cell).into_owned(),
            FocusTarget::Axis,
        ),
        SeriesRefusal::SeedError { cell, error } => (
            t!("series.e_seed_error", cell = cell, error = error).into_owned(),
            FocusTarget::Axis,
        ),
        SeriesRefusal::SeedText(cell) => (
            t!("series.e_seed_text", cell = cell).into_owned(),
            FocusTarget::Kind,
        ),
        SeriesRefusal::SeedFormula(cell) => (
            t!("series.e_seed_formula", cell = cell).into_owned(),
            FocusTarget::Kind,
        ),
        SeriesRefusal::TooManyCells => (t!("series.e_too_many").into_owned(), FocusTarget::Stop),
        SeriesRefusal::PastSheetEdge => (t!("series.e_edge").into_owned(), FocusTarget::Stop),
        SeriesRefusal::Merged(range) => (
            t!("series.e_merged_ahead", range = range).into_owned(),
            FocusTarget::Stop,
        ),
        SeriesRefusal::Array(range) => (
            t!("series.e_array_ahead", range = range).into_owned(),
            FocusTarget::Stop,
        ),
    };
    Some(refusal)
}

pub fn unreachable_text(step_text: &str, stop_text: &str) -> String {
    t!("series.e_unreachable", step = step_text, stop = stop_text).into_owned()
}

pub fn seed_text(kind: KindOfSeed, cell: CellPos, error: &str) -> (String, FocusTarget) {
    match kind {
        KindOfSeed::Empty => (
            t!("series.e_seed_empty", cell = cell).into_owned(),
            FocusTarget::Axis,
        ),
        KindOfSeed::Error => (
            t!("series.e_seed_error", cell = cell, error = error).into_owned(),
            FocusTarget::Axis,
        ),
        KindOfSeed::Text => (
            t!("series.e_seed_text", cell = cell).into_owned(),
            FocusTarget::Kind,
        ),
        KindOfSeed::Formula => (
            t!("series.e_seed_formula", cell = cell).into_owned(),
            FocusTarget::Kind,
        ),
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
    t!("series.c_body").into_owned()
}

pub fn warning_count(count: u64, range: Range) -> String {
    t!("series.c_count", count = count, range = range).into_owned()
}

pub fn warning_undo() -> String {
    t!("series.c_undo").into_owned()
}

pub fn result_down(row: u32, stopped: bool) -> String {
    if stopped {
        t!("series.n_stop_down", row = number(u64::from(row))).into_owned()
    } else {
        t!("series.n_done_down", row = number(u64::from(row))).into_owned()
    }
}

pub fn result_right(column: String, stopped: bool) -> String {
    if stopped {
        t!("series.n_stop_right", column = column).into_owned()
    } else {
        t!("series.n_done_right", column = column).into_owned()
    }
}

pub fn result_columns(count: u32, row: u32) -> String {
    t!(
        "series.n_done_columns",
        count = u64::from(count),
        row = number(u64::from(row))
    )
    .into_owned()
}

pub fn result_rows(count: u32, column: String) -> String {
    t!(
        "series.n_done_rows",
        count = u64::from(count),
        column = column
    )
    .into_owned()
}

pub fn cancelled_text() -> String {
    t!("series.n_cancelled").into_owned()
}

pub fn merged_text(range: Range) -> String {
    t!("series.n_merged", range = range).into_owned()
}

pub fn array_text(range: Range) -> String {
    t!("series.n_array", range = range).into_owned()
}

pub fn busy_text(done: u64, total: u64) -> String {
    t!(
        "series.busy_progress",
        done = number(done),
        total = number(total)
    )
    .into_owned()
}

pub fn busy_hint() -> String {
    t!("series.busy_hint").into_owned()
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

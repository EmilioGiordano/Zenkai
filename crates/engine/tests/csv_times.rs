// Issue 799: a time written in a General csv column opens as a time, not as text.
#![allow(clippy::unwrap_used)]

use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, ColIdx, RowIdx, SheetId, ValueKind};

fn pos(row: i64, col: i64) -> CellPos {
    CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col))
}

#[test]
fn a_time_in_a_general_csv_column_opens_as_a_time() {
    let rows = vec![
        vec!["Name".to_string(), "Time".to_string()],
        vec!["a".to_string(), String::new()],
        vec!["b".to_string(), "9:00".to_string()],
    ];
    let book = Workbook::from_inputs_with_text(&rows, |_| false).unwrap();
    let view = book.cell(SheetId(0), pos(2, 1));
    assert_eq!(
        view.kind,
        ValueKind::Number,
        "9:00 opened as {:?}",
        view.kind
    );
    assert_eq!(view.number, Some(0.375));
    assert_eq!(view.text, "9:00");
}

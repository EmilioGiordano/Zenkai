// Issue 799: a time written in a General csv column opens as a time, not as text.
#![allow(clippy::unwrap_used)]

use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, CellView, SheetId, ValueKind};

fn opened(field: &str, is_text: bool) -> CellView {
    let rows = [vec![field.to_string()]];
    let book = Workbook::from_inputs_with_text(&rows, |_| is_text).unwrap();
    book.cell(SheetId(0), CellPos::default())
}

#[test]
fn a_time_in_a_general_csv_column_opens_as_a_time() {
    for (field, seconds, shown) in [
        ("9:00", 32_400.0, "9:00"),
        ("09:00", 32_400.0, "9:00"),
        ("9:00:30", 32_430.0, "9:00:30"),
        ("9:00 am", 32_400.0, "9:00 AM"),
        ("9:00:30 PM", 75_630.0, "9:00:30 PM"),
    ] {
        let view = opened(field, false);
        assert_eq!(view.kind, ValueKind::Number, "{field}");
        assert_eq!(view.number, Some(seconds / 86_400.0), "{field}");
        assert_eq!(view.text, shown, "{field}");
    }
}

#[test]
fn a_time_in_a_text_column_stays_text() {
    let view = opened("9:00", true);
    assert_eq!(view.kind, ValueKind::Text);
    assert_eq!(view.text, "9:00");
}

// What Excel makes of these in a csv is not measured yet.
#[test]
fn clock_forms_other_than_a_time_of_day_stay_text() {
    for field in ["25:30", "10:", "10:75", "10:30.5"] {
        let view = opened(field, false);
        assert_eq!(view.kind, ValueKind::Text, "{field}");
        assert_eq!(view.text, field);
    }
}

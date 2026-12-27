// Issues 799 and 811: a time in a General csv column, alone or with its date, opens as Excel
// opens it, not as text.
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

const AUGUST_10: f64 = 46_244.0;

fn assert_opens_as(field: &str, value: f64, shown: &str) {
    let view = opened(field, false);
    let number = view.number.unwrap_or_else(|| panic!("{field} is text"));
    assert!((number - value).abs() < 1e-9, "{field}: {number}");
    assert_eq!(view.text, shown, "{field}");
}

#[test]
fn a_date_with_a_time_opens_as_both() {
    let half_past_ten = 10.5 / 24.0;
    let with_seconds = 37_815.0 / 86_400.0;
    for (field, time, shown) in [
        ("8/10/2026 10:30", half_past_ten, "8/10/2026 10:30"),
        ("8/10/2026 10:30:15", with_seconds, "8/10/2026 10:30"),
        ("8/10/2026 10:30 PM", 22.5 / 24.0, "8/10/2026 22:30"),
        ("8/10/2026 9:05", 32_700.0 / 86_400.0, "8/10/2026 9:05"),
        ("8/10/26 10:30", half_past_ten, "8/10/2026 10:30"),
        ("8-10-2026 10:30", half_past_ten, "8/10/2026 10:30"),
        ("2026-08-10 10:30", half_past_ten, "8/10/2026 10:30"),
        ("2026-08-10 10:30:15", with_seconds, "8/10/2026 10:30"),
        ("2026/08/10 10:30", half_past_ten, "8/10/2026 10:30"),
        ("8/10/2026  10:30", half_past_ten, "8/10/2026 10:30"),
        ("10:30 8/10/2026", half_past_ten, "8/10/2026 10:30"),
        ("8/10/2026 0:00", 0.0, "8/10/2026 0:00"),
        ("8/10/2026 24:00", 1.0, "46245"),
        ("8/10/2026 25:30", 25.5 / 24.0, "46245.0625"),
    ] {
        assert_opens_as(field, AUGUST_10 + time, shown);
    }
}

#[test]
fn hours_past_a_day_open_as_a_duration() {
    for (field, hours, shown) in [
        ("26:15", 26.25, "26:15:00"),
        ("26:15:30", 26.0 + 930.0 / 3_600.0, "26:15:30"),
        ("100:00", 100.0, "100:00:00"),
    ] {
        assert_opens_as(field, hours / 24.0, shown);
    }
}

#[test]
fn what_excel_opens_as_text_stays_text() {
    for field in [
        "8/10/2026 10:30PM",
        "2026-08-10T10:30:15",
        "2026-08-10T10:30:15Z",
        " 8/10/2026 10:30",
        "13/45/2026 10:30",
        "08.10.2026 10:30",
        "8/10/2026 10:30 p. m.",
    ] {
        let view = opened(field, false);
        assert_eq!(view.kind, ValueKind::Text, "{field}");
        assert_eq!(view.text, field);
    }
    assert_eq!(opened("8/10/2026 10:30", true).kind, ValueKind::Text);
}

// Excel makes numbers of some of these, most without a format a date or a time shows in.
#[test]
fn other_clock_forms_stay_text() {
    for field in [
        "10:",
        "10:75",
        "10:30.5",
        "8/10/2026 10:60",
        "2026-08-10 10:30:15.250",
        "8/10 10:30",
        "1900-01-01 08:30:00",
    ] {
        let view = opened(field, false);
        assert_eq!(view.kind, ValueKind::Text, "{field}");
        assert_eq!(view.text, field);
    }
}

// Issue 747: a criterion reads the text of a cell as a number, a date or a time, and still
// matches the same text whatever is read in it.
#![allow(clippy::unwrap_used)]

use proptest::prelude::*;
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, SheetId, ValueKind};

const SHEET: SheetId = SheetId(0);

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn book_of(cells: &[(&str, String)]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (a1, input) in cells {
        book.set_input(SHEET, at(a1), input).unwrap();
    }
    book
}

// How many times `text` is found by itself, by COUNTIF and by DCOUNTA.
fn found_by_itself(text: &str) -> [Option<f64>; 2] {
    let book = book_of(&[
        ("A1", "Field".to_string()),
        ("B1", "Field".to_string()),
        ("A2", format!("'{text}")),
        ("B2", format!("'{text}")),
        ("C1", "=COUNTIF(A2,A2)".to_string()),
        ("C2", "=DCOUNTA(A1:A2,A1,B1:B2)".to_string()),
    ]);
    assert_eq!(book.cell(SHEET, at("A2")).kind, ValueKind::Text, "{text:?}");
    ["C1", "C2"].map(|a1| book.cell(SHEET, at(a1)).number)
}

// Excel looks for the boolean or the error these name, not for their text, and wildcards and
// operators ask for something else than the text itself.
fn asks_for_itself(text: &str) -> bool {
    let bare = text.trim();
    !bare.is_empty()
        && !bare.starts_with(['=', '<', '>', '#'])
        && !text.contains(['*', '?'])
        && !["true", "false"].contains(&bare.to_lowercase().as_str())
}

// Rust reads these as numbers, and Excel as texts.
#[test]
fn a_criterion_written_nan_or_inf_is_a_text() {
    for (criterion, longer) in [("Nan", "Nancy"), ("inf", "Infrastructure")] {
        let book = book_of(&[
            ("A1", "Field".to_string()),
            ("B1", "Field".to_string()),
            ("A2", longer.to_string()),
            ("A3", criterion.to_string()),
            ("A4", "Alba".to_string()),
            ("B2", criterion.to_string()),
            ("C1", "=DCOUNTA(A1:A4,A1,B1:B2)".to_string()),
            ("C2", format!("=COUNTIF(A2:A4,\">{criterion}\")")),
        ]);
        let number = |a1| book.cell(SHEET, at(a1)).number;
        assert_eq!(number("C1"), Some(2.0), "{criterion}");
        assert_eq!(number("C2"), Some(1.0), "{criterion}");
    }
}

#[test]
fn a_text_is_found_by_itself_whatever_is_read_in_it() {
    for text in [
        "10:30 ",
        " 10:30",
        "\t10:30",
        "10:30\u{a0}",
        " 5",
        "5 ",
        "5/3/2026",
        " 5/3/2026 ",
        "5/3/2026 10:30",
        "1,000",
        "50%",
        "inf",
        "NaN",
        "1e999",
        " word",
    ] {
        assert_eq!(found_by_itself(text), [Some(1.0); 2], "{text:?}");
    }
}

#[test]
fn spaces_around_a_time_do_not_change_it() {
    let texts = ["10:30", "10:30 ", " 10:30", "\t10:30", "10:30\u{a0}"];
    for criterion in texts {
        let mut cells = vec![("B1", format!("'{criterion}"))];
        for (a1, text) in ["A1", "A2", "A3", "A4", "A5"].into_iter().zip(texts) {
            cells.push((a1, format!("'{text}")));
        }
        cells.push(("A6", "=TIME(10,30,0)".to_string()));
        cells.push(("C1", "=COUNTIF(A1:A6,B1)".to_string()));
        let book = book_of(&cells);
        assert_eq!(
            book.cell(SHEET, at("C1")).number,
            Some(6.0),
            "{criterion:?}"
        );
    }
}

// `5/3/2026` is 5 March for one user and 3 May for another, so neither number finds it.
#[test]
fn a_date_that_reads_two_ways_is_found_only_by_the_same_text() {
    for text in ["5/3/2026", "05-03-2026", "5.3.26", "5/3/2026 0:00"] {
        for day in [
            "=DATE(2026,3,5)",
            "=DATE(2026,5,3)",
            "'3-May-2026",
            "'5/3/26",
        ] {
            let book = book_of(&[
                ("A1", format!("'{text}")),
                ("B1", day.to_string()),
                ("C1", "=COUNTIF(A1,B1)".to_string()),
            ]);
            assert_eq!(book.cell(SHEET, at("C1")).number, Some(0.0), "{text} {day}");
        }
        assert_eq!(found_by_itself(text), [Some(1.0); 2], "{text}");
    }
    for (text, day) in [
        ("5/13/2026", "=DATE(2026,5,13)"),
        ("5/5/2026", "=DATE(2026,5,5)"),
        ("2026-05-03", "=DATE(2026,5,3)"),
        ("5/13/2026 10:30", "=DATE(2026,5,13)+TIME(10,30,0)"),
    ] {
        let book = book_of(&[
            ("A1", format!("'{text}")),
            ("B1", day.to_string()),
            ("C1", "=COUNTIF(A1,B1)".to_string()),
        ]);
        assert_eq!(book.cell(SHEET, at("C1")).number, Some(1.0), "{text}");
    }
}

#[test]
fn codes_that_look_like_one_date_are_counted_apart() {
    let codes = ["1.2.20", "1/2/20", "01-02-2020"];
    let mut cells = Vec::new();
    for ((code, a1), b1) in codes.iter().zip(["A1", "A2", "A3"]).zip(["B1", "B2", "B3"]) {
        cells.push((a1, format!("'{code}")));
        cells.push((b1, format!("=COUNTIF(A$1:A$3,{a1})")));
    }
    let book = book_of(&cells);
    for b1 in ["B1", "B2", "B3"] {
        assert_eq!(book.cell(SHEET, at(b1)).number, Some(1.0), "{b1}");
    }
}

fn any_text() -> impl Strategy<Value = String> {
    prop_oneof![
        "\\PC{1,12}",
        "[0-9:./,% apmAPMe\t\u{a0}+-]{1,16}",
        "[ \t]{0,2}[0-9]{1,2}[/.:-][0-9]{1,2}([/.:-][0-9]{2,4})?( [0-9]{1,2}:[0-9]{2})?[ \u{a0}]{0,2}",
    ]
    .prop_filter("asks for something else", |text| asks_for_itself(text))
}

proptest! {
    #[test]
    fn any_text_is_found_by_itself(text in any_text()) {
        prop_assert_eq!(found_by_itself(&text), [Some(1.0); 2]);
    }
}

// Every time a cell, TEXT or HOUR, MINUTE and SECOND shows comes from the serial rounded to its
// nearest whole second, the day included.
#![allow(clippy::unwrap_used)]

use proptest::prelude::*;
use zenkai_engine::{DateSystem, Engine, Workbook, format_preview};
use zenkai_types::{CellPos, Language, Range, SheetId};

const SHEET: SheetId = SheetId(0);
const DAY_SECONDS: i64 = 86_400;
const LAST_DAY: i64 = 2_958_465;

const FORMATS: [&str; 5] = ["h:mm", "h:mm:ss", "d h:mm", "[h]:mm", "[m]"];

// Shown by Excel 16 in cells with each format, and by HOUR, MINUTE and SECOND.
const EXCEL_VALUES: [(f64, [&str; 5], [&str; 3]); 5] = [
    (
        44_730.992_361_111_1,
        ["23:49", "23:49:00", "18 23:49", "1073543:49", "64412629"],
        ["23", "49", "0"],
    ),
    (
        0.5 + 59.4 / 86_400.0,
        ["12:00", "12:00:59", "0 12:00", "12:00", "720"],
        ["12", "0", "59"],
    ),
    (
        0.5 + 59.6 / 86_400.0,
        ["12:01", "12:01:00", "0 12:01", "12:01", "721"],
        ["12", "1", "0"],
    ),
    (
        44_731.0 - 0.6 / 86_400.0,
        ["23:59", "23:59:59", "18 23:59", "1073543:59", "64412639"],
        ["23", "59", "59"],
    ),
    (
        44_731.0 - 0.4 / 86_400.0,
        ["0:00", "0:00:00", "19 0:00", "1073544:00", "64412640"],
        ["0", "0", "0"],
    ),
];

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn shown(book: &Workbook, a1: &str) -> String {
    book.cell(SHEET, pos(a1)).text
}

fn preview(value: f64, code: &str, days: DateSystem) -> String {
    format_preview(value, code, days, Language::English).unwrap()
}

// A1 holds the value, row 2 TEXT with each format and row 3 HOUR, MINUTE and SECOND.
fn book_with(value: f64, codes: &[&str]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, pos("A1"), &value.to_string())
        .unwrap();
    for (column, code) in ('A'..).zip(codes) {
        let formula = format!("=TEXT(A1,\"{code}\")");
        book.set_input(SHEET, pos(&format!("{column}2")), &formula)
            .unwrap();
    }
    for (column, function) in ('A'..).zip(["HOUR", "MINUTE", "SECOND"]) {
        let formula = format!("={function}(A1)");
        book.set_input(SHEET, pos(&format!("{column}3")), &formula)
            .unwrap();
    }
    book
}

fn parts(book: &Workbook) -> [String; 3] {
    ["A3", "B3", "C3"].map(|a1| shown(book, a1))
}

#[test]
fn a_time_reads_as_excel_shows_it_in_cells_and_functions() {
    for (value, texts, functions) in EXCEL_VALUES {
        let mut book = book_with(value, &FORMATS);
        assert_eq!(parts(&book), functions, "{value}");
        for ((column, code), text) in ('A'..).zip(FORMATS).zip(texts) {
            assert_eq!(shown(&book, &format!("{column}2")), text, "{value} {code}");
            book.set_number_format(SHEET, Range::single(pos("A1")), code)
                .unwrap();
            assert_eq!(shown(&book, "A1"), text, "{value} {code}");
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn every_format_and_function_agrees_with_the_nearest_second(
        day in 1..2_957_000_i64,
        second in prop_oneof![0..DAY_SECONDS, Just(0), Just(DAY_SECONDS - 1), (1..1440_i64).prop_map(|m| m * 60)],
        off in -0.49..0.49_f64,
    ) {
        let value = day as f64 + (second as f64 + off) / DAY_SECONDS as f64;
        let (hour, minute, rest) = (second / 3600, second / 60 % 60, second % 60);
        let total = day * DAY_SECONDS + second;
        let half = if hour < 12 { "AM" } else { "PM" };
        let clock = format!("{hour}:{minute:02}:{rest:02}");
        let expected = [
            ("h:mm", format!("{hour}:{minute:02}")),
            ("h:mm:ss", clock.clone()),
            ("h:mm AM/PM", format!("{}:{minute:02} {half}", (hour + 11) % 12 + 1)),
            ("[h]:mm:ss", format!("{}:{minute:02}:{rest:02}", total / 3600)),
            ("[m]", (total / 60).to_string()),
            ("[s]", total.to_string()),
        ];
        let codes = expected.each_ref().map(|(code, _)| *code);
        let book = book_with(value, &codes);
        for (column, (code, text)) in ('A'..).zip(&expected) {
            prop_assert_eq!(&shown(&book, &format!("{column}2")), text, "{} {}", value, code);
        }
        prop_assert_eq!(parts(&book), [hour, minute, rest].map(|part| part.to_string()));
        for days in [DateSystem::Date1900, DateSystem::Date1904] {
            for (code, text) in &expected {
                prop_assert_eq!(&preview(value, code, days), text, "{} {}", value, code);
            }
            let date = preview(day as f64, "ddd yyyy-mm-dd", days);
            prop_assert_eq!(
                preview(value, "ddd yyyy-mm-dd h:mm:ss", days),
                format!("{date} {clock}")
            );
        }
    }

    #[test]
    fn no_part_of_a_time_reads_60(
        half_seconds in 0..=(LAST_DAY + 1) * DAY_SECONDS * 2,
        nudge in prop_oneof![Just(0.0), -1e-3..1e-3_f64],
    ) {
        let value = ((half_seconds as f64 / 2.0 + nudge) / DAY_SECONDS as f64)
            .clamp(0.0, 2_958_465.999_999_999);
        let read = preview(value, "h m s", DateSystem::Date1900);
        let read: Vec<i64> = read.split(' ').map(|part| part.parse().unwrap()).collect();
        prop_assert!(read[0] < 24 && read[1] < 60 && read[2] < 60, "{value} {read:?}");
        let seconds = read[0] * 3600 + read[1] * 60 + read[2];
        let total: i64 = preview(value, "[s]", DateSystem::Date1900).parse().unwrap();
        prop_assert_eq!(total % DAY_SECONDS, seconds);
        let [hour, minute, second] = parts(&book_with(value, &[]));
        prop_assert_eq!([hour, minute, second], [read[0], read[1], read[2]].map(|n| n.to_string()));
    }
}

#[test]
fn the_last_half_second_of_9999_does_not_round_past_the_last_date() {
    for (days, last) in [
        (DateSystem::Date1900, 2_958_465.999_999),
        (DateSystem::Date1904, 2_957_003.999_999),
    ] {
        assert_eq!(
            preview(last, "yyyy-mm-dd h:mm:ss", days),
            "9999-12-31 23:59:59"
        );
        assert_eq!(
            preview(last, "yyyy-mm-dd h:mm:ss.0", days),
            "9999-12-31 23:59:59.9"
        );
    }
    assert_eq!(
        parts(&book_with(2_958_465.999_999, &[])),
        ["23", "59", "59"]
    );
}

#[test]
fn a_negative_time_of_the_1904_system_rounds_its_size() {
    let shown = |code| preview(-(0.5 + 59.6 / 86_400.0), code, DateSystem::Date1904);
    assert_eq!(shown("h:mm"), "-12:01");
    assert_eq!(shown("[m]"), "-721");
}

// Excel was not measured here: a format without a time keeps the day the serial starts with.
#[test]
fn a_date_without_a_time_keeps_its_own_day() {
    let value = 44_731.0 - 0.4 / 86_400.0;
    assert_eq!(
        preview(value, "yyyy-mm-dd", DateSystem::Date1900),
        "2022-06-18"
    );
}

#[test]
fn a_serial_past_every_date_does_not_panic() {
    for value in [2_958_466.0, 1e15, 1e300, -1e300, -0.3] {
        for days in [DateSystem::Date1900, DateSystem::Date1904] {
            for code in ["h:mm:ss", "[s]", "ss.000", "d h:mm"] {
                let _ = format_preview(value, code, days, Language::English);
            }
        }
    }
}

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
            prop_assert_eq!(&preview(value, "ddd yyyy-mm-dd", days), &date);
            prop_assert_eq!(
                preview(value, "ddd yyyy-mm-dd h:mm:ss", days),
                format!("{date} {clock}")
            );
        }
    }

    #[test]
    fn no_part_of_a_time_reads_60(
        half_seconds in 0..(LAST_DAY + 1) * DAY_SECONDS * 2 - 1,
        nudge in prop_oneof![Just(0.0), -1e-3..1e-3_f64],
    ) {
        let value = ((half_seconds as f64 / 2.0 + nudge) / DAY_SECONDS as f64)
            .max(0.0);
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

// Excel 16 shows #### for a time that rounds past 31 December 9999 and gives errors for its parts.
#[test]
fn a_time_that_rounds_past_the_last_day_of_9999_is_out_of_range() {
    for (last, days) in [
        (2_958_465.0, DateSystem::Date1900),
        (2_957_003.0, DateSystem::Date1904),
    ] {
        let kept = last + 1.0 - 0.6 / 86_400.0;
        assert_eq!(
            preview(kept, "yyyy-mm-dd h:mm:ss", days),
            "9999-12-31 23:59:59"
        );
        for code in ["yyyy-mm-dd", "d h:mm", "h:mm:ss", "[h]:mm"] {
            let shown = format_preview(last + 0.999_999, code, days, Language::English);
            assert!(shown.is_err(), "{code}");
        }
    }
    let book = book_with(2_958_465.999_999, &["h:mm"]);
    assert_eq!(parts(&book), ["#NUM!"; 3]);
    assert_eq!(shown(&book, "A2"), "#VALUE!");
}

#[test]
fn a_negative_time_of_the_1904_system_rounds_its_size() {
    let shown = |code| preview(-(0.5 + 59.6 / 86_400.0), code, DateSystem::Date1904);
    assert_eq!(shown("h:mm"), "-12:01");
    assert_eq!(shown("[m]"), "-721");
}

// Shown and computed by Excel 16: the date, then DAY, MONTH, YEAR and WEEKDAY.
#[test]
fn a_date_takes_its_day_from_the_rounded_second() {
    let cases = [
        (44_731.0, 0.4, "19/06/2022", ["19", "6", "2022", "1"]),
        (44_731.0, 0.6, "18/06/2022", ["18", "6", "2022", "7"]),
        (44_562.0, 0.4, "01/01/2022", ["1", "1", "2022", "7"]),
    ];
    for (midnight, before, date, functions) in cases {
        let value = midnight - before / 86_400.0;
        let mut book = book_with(value, &["dd/mm/yyyy"]);
        assert_eq!(shown(&book, "A2"), date, "{value}");
        for (row, (function, expected)) in (4..).zip(
            ["DAY", "MONTH", "YEAR", "WEEKDAY"]
                .into_iter()
                .zip(functions),
        ) {
            let a1 = format!("A{row}");
            book.set_input(SHEET, pos(&a1), &format!("={function}(A1)"))
                .unwrap();
            assert_eq!(shown(&book, &a1), expected, "{function} {value}");
        }
    }
    let new_year = 44_562.0 - 0.4 / 86_400.0;
    assert_eq!(preview(new_year, "mmmm", DateSystem::Date1900), "January");
    let sunday = 44_731.0 - 0.4 / 86_400.0;
    assert_eq!(preview(sunday, "ddd", DateSystem::Date1900), "Sun");
}

// Computed by Excel 2021, where these functions cut the time instead of rounding it.
#[test]
fn a_function_that_counts_days_or_weeks_cuts_the_time() {
    let mut book = book_with(44_731.0 - 0.4 / 86_400.0, &[]);
    for (formula, expected) in [
        ("=WEEKNUM(A1)", "25"),
        ("=EDATE(A1,0)", "44730"),
        ("=DATEDIF(44700,A1,\"d\")", "30"),
    ] {
        book.set_input(SHEET, pos("A4"), formula).unwrap();
        let number = book.cell(SHEET, pos("A4")).number.unwrap();
        assert_eq!(number.to_string(), expected, "{formula}");
    }
}

// Shown by Excel 2021 for [m]; it shows #### for [h]:mm.
#[test]
fn only_elapsed_minutes_go_on_past_the_last_date() {
    for (value, minutes) in [(2_958_466.0, "4260191040"), (3_000_000.0, "4320000000")] {
        assert_eq!(preview(value, "[m]", DateSystem::Date1900), minutes);
        let hours = format_preview(value, "[h]:mm", DateSystem::Date1900, Language::English);
        assert!(hours.is_err(), "{value}");
    }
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

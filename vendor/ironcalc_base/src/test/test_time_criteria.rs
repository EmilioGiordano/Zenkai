#![allow(clippy::unwrap_used)]

use crate::calc_result::CalcResult;
use crate::functions::util::build_criteria;
use crate::locale::get_locale;
use crate::test::util::new_empty_model;
use crate::types::DateSystem;

const HALF_PAST_TEN: f64 = 0.4375;
const NEW_YEAR_2020: f64 = 43_831.0;

fn matches_in(criterion: &str, value: CalcResult, locale: &str, date_system: DateSystem) -> bool {
    let criterion = CalcResult::String(criterion.to_string());
    let matches = build_criteria(&criterion, get_locale(locale).unwrap(), date_system);
    matches(&value)
}

fn matches(criterion: &str, value: f64) -> bool {
    matches_in(
        criterion,
        CalcResult::Number(value),
        "en",
        DateSystem::Date1900,
    )
}

fn matches_text(criterion: &str, text: &str) -> bool {
    let value = CalcResult::String(text.to_string());
    matches_in(criterion, value, "en", DateSystem::Date1900)
}

#[test]
fn every_operator_reads_a_time_and_a_date_with_a_time() {
    for (text, target) in [
        ("10:30", HALF_PAST_TEN),
        ("1/1/2020 10:30", NEW_YEAR_2020 + HALF_PAST_TEN),
    ] {
        let below = target - 0.01;
        let above = target + 0.01;
        for (operator, expected) in [
            ("", [false, true, false]),
            ("=", [false, true, false]),
            ("<>", [true, false, true]),
            ("<", [true, false, false]),
            ("<=", [true, true, false]),
            (">", [false, false, true]),
            (">=", [false, true, true]),
        ] {
            let criterion = format!("{operator}{text}");
            let found = [below, target, above].map(|value| matches(&criterion, value));
            assert_eq!(found, expected, "{criterion}");
        }
    }
}

#[test]
fn a_criterion_reads_the_times_typing_reads() {
    for (text, value) in [
        ("10:30:15", 37_815.0 / 86_400.0),
        ("10:30 PM", 0.9375),
        ("10 PM", 22.0 / 24.0),
        ("12:00 AM", 0.0),
        ("25:30", 1.0625),
        ("24:00", 1.0),
        ("10:30.5", 630.5 / 86_400.0),
        ("10:75", 0.46875),
        ("10:", 10.0 / 24.0),
        ("10:30 AM ", HALF_PAST_TEN),
        ("1/1/2020 25:30", NEW_YEAR_2020 + 1.0625),
        ("10:30 1/1/2020", NEW_YEAR_2020 + HALF_PAST_TEN),
        ("1/1/2020  10:30 PM", NEW_YEAR_2020 + 0.9375),
    ] {
        assert!(matches(text, value), "{text}");
    }
    assert!(!matches("24:00", 0.0));
}

#[test]
fn text_that_is_no_time_is_still_compared_as_text() {
    for text in [
        "10:60:60",
        "25:60",
        "10:75 PM",
        "13:00 PM",
        "10:30,5",
        ":30",
        "-10:30",
        "10:30  PM",
        "1/1/2020 10:75",
        "13/13/2020 10:30",
        "Room 10:30",
    ] {
        assert!(matches_text(text, text), "{text}");
        assert!(!matches_text(&format!("<>{text}"), text), "{text}");
    }
}

// As Excel does: `<>` counts the text that `=` matches too, and no text is less or greater.
#[test]
fn a_text_that_reads_as_the_number_matches_only_by_equality() {
    for (criterion, text) in [
        ("5", "5"),
        ("5", " 5"),
        ("10:30", "10:30"),
        ("10:30", "10:30:00"),
        ("10:30", "10:30 AM"),
        ("10:30", "0.4375"),
        ("9:05", "9:5"),
        ("9:5", "9:05"),
        ("24:00", "24:00"),
        ("25:30", "25:30"),
        ("01/15/2020", "1/15/2020"),
        ("01/15/2020", "43845"),
        ("1/1/2020 10:30", "1/1/2020  10:30:00"),
    ] {
        for (operator, expected) in [
            ("", true),
            ("=", true),
            ("<>", true),
            ("<", false),
            ("<=", false),
            (">", false),
            (">=", false),
        ] {
            let found = matches_text(&format!("{operator}{criterion}"), text);
            assert_eq!(found, expected, "{operator}{criterion} against {text:?}");
        }
    }
    for text in [
        "10:31",
        "9:30",
        "0.4",
        "1/1/2020",
        "Room 10:30",
        "",
        "-",
        ".",
    ] {
        assert!(!matches_text("10:30", text), "{text:?}");
    }
}

#[test]
fn the_date_of_a_time_follows_the_locale_and_the_date_system() {
    let third_of_july = CalcResult::Number(45_110.5);
    assert!(matches_in(
        "3/7/2023 12:00",
        third_of_july.clone(),
        "es",
        DateSystem::Date1900
    ));
    assert!(!matches_in(
        "3/7/2023 12:00",
        third_of_july,
        "en",
        DateSystem::Date1900
    ));
    assert!(matches_in(
        "1/1/2020 12:00",
        CalcResult::Number(42_369.5),
        "en",
        DateSystem::Date1904
    ));
}

#[test]
fn every_function_with_criteria_reads_a_time() {
    let mut model = new_empty_model();
    for (row, time, amount) in [
        (2, "=TIME(9,0,0)", "1"),
        (3, "=TIME(10,30,0)", "2"),
        (4, "=TIME(11,0,0)", "3"),
        (5, "=TIME(12,0,0)", "7"),
    ] {
        model._set(&format!("A{row}"), time);
        model._set(&format!("B{row}"), amount);
    }
    model._set("A1", "Time");
    model._set("B1", "Amount");
    model._set("D1", "Time");
    model._set("D2", ">10:30");
    model._set("E1", "Time");
    model._set("E2", "=\"10:30\"");
    model._set("F1", "Time");
    model._set("F2", "<>10:30");
    let formulas = [
        ("=COUNTIF(A2:A5,\">10:30\")", "2"),
        ("=COUNTIFS(A2:A5,\"10:30\",B2:B5,2)", "1"),
        ("=SUMIF(A2:A5,\">10:30\",B2:B5)", "10"),
        ("=SUMIFS(B2:B5,A2:A5,\"<>10:30\")", "11"),
        ("=AVERAGEIF(A2:A5,\">10:30\",B2:B5)", "5"),
        ("=AVERAGEIFS(B2:B5,A2:A5,\">10:30\")", "5"),
        ("=MAXIFS(B2:B5,A2:A5,\"<=10:30\")", "2"),
        ("=MINIFS(B2:B5,A2:A5,\">=10:30\")", "2"),
        ("=DSUM(A1:B5,B1,D1:D2)", "10"),
        ("=DCOUNT(A1:B5,B1,D1:D2)", "2"),
        ("=DGET(A1:B5,B1,E1:E2)", "2"),
        ("=DSUM(A1:B5,B1,F1:F2)", "11"),
    ];
    for (row, (formula, _)) in (1..).zip(formulas) {
        model._set(&format!("H{row}"), formula);
    }
    model.evaluate();
    for (row, (formula, expected)) in (1..).zip(formulas) {
        assert_eq!(model._get_text(&format!("H{row}")), expected, "{formula}");
    }
}

#[test]
fn the_database_functions_match_the_text_of_a_time_by_equality() {
    let mut model = new_empty_model();
    for (row, time) in [
        (1, "Time"),
        (2, "'10:30"),
        (3, "=TIME(10,30,0)"),
        (4, "'10:30 AM"),
        (5, "noon"),
    ] {
        model._set(&format!("A{row}"), time);
    }
    let criteria = [
        ("'10:30", "3"),
        ("=TIME(10,30,0)", "3"),
        ("<>10:30", "3"),
        (">=10:30", "1"),
    ];
    for (column, (criterion, _)) in ["C", "D", "E", "F"].iter().zip(criteria) {
        model._set(&format!("{column}1"), "Time");
        model._set(&format!("{column}2"), criterion);
        model._set(
            &format!("{column}3"),
            &format!("=DCOUNTA(A1:A5,A1,{column}1:{column}2)"),
        );
    }
    model.evaluate();
    for (column, (criterion, expected)) in ["C", "D", "E", "F"].iter().zip(criteria) {
        assert_eq!(
            model._get_text(&format!("{column}3")),
            expected,
            "{criterion}"
        );
    }
}

#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;
use crate::Model;

const NEW_YEAR_2020: f64 = 43_831.0;

// A1 holds `text` as a text.
fn with_text(text: &str) -> Model<'static> {
    let mut model = new_empty_model();
    model._set("A1", &format!("'{text}"));
    model
}

fn value_of(model: &mut Model, formula: &str) -> String {
    model._set("B1", formula);
    model.evaluate();
    model._get_text("B1")
}

// The answers here are those of Excel 2021.
#[test]
fn arithmetic_reads_a_time_held_as_text() {
    for (text, days) in [
        ("12:30", 12.5 / 24.0),
        ("12:30  ", 12.5 / 24.0),
        ("12:60", 13.0 / 24.0),
        ("9:05:30", 32_730.0 / 86_400.0),
        ("6:45 PM", 0.78125),
        ("24:00", 1.0),
        ("36:00", 1.5),
        ("1/1/2020 6:00", NEW_YEAR_2020 + 0.25),
        ("6:00 1/1/2020", NEW_YEAR_2020 + 0.25),
        ("2024-01-10 ", 45_301.0),
    ] {
        let mut model = with_text(text);
        for formula in [
            "=ABS(A1*24-C1*24)<0.000001",
            "=ABS(A1+1-C1-1)<0.000001",
            "=ABS(--A1-C1)<0.000001",
            "=ISTEXT(A1)",
        ] {
            model._set("C1", &days.to_string());
            assert_eq!(value_of(&mut model, formula), "TRUE", "{text} {formula}");
        }
    }
    assert_eq!(value_of(&mut with_text("12:30"), "=A1*24"), "12.5");
}

#[test]
fn a_time_held_as_text_is_read_in_a_range_and_as_an_argument() {
    let mut model = with_text("12:30");
    model._set("A2", "'6:00");
    for (formula, value) in [
        ("=SUMPRODUCT(A1:A2*24)", "18.5"),
        ("=SUMPRODUCT(--A1:A2)*24", "18.5"),
        ("=HOUR(A1)", "12"),
        ("=MINUTE(A1)", "30"),
        ("=\"18:00\"-A2", "0.5"),
        ("=SUM(\"6:00\",1)", "1.25"),
        // In a cell a text is not a number for them, a time or not.
        ("=SUM(A1:A2)", "0"),
        ("=COUNT(A1:A2)", "0"),
    ] {
        assert_eq!(value_of(&mut model, formula), value, "{formula}");
    }
}

#[test]
fn value_reads_the_texts_that_arithmetic_reads() {
    for text in [
        "12:30",
        "12:30  ",
        "9:05:30",
        "6:45 PM",
        "36:00",
        "1/1/2020 6:00",
        "2024-01-10 ",
        " 7.5 ",
        "5%",
        "$1,234.50",
    ] {
        let mut model = with_text(text);
        assert_eq!(value_of(&mut model, "=VALUE(A1)=--A1"), "TRUE", "{text}");
    }
    let mut model = with_text("12:30");
    model._set("A2", "'6:00");
    for (formula, value) in [
        ("=VALUE(A1)*24", "12.5"),
        ("=VALUE(\"1/1/2020 6:00\")", "43831.25"),
        ("=SUMPRODUCT(VALUE(A1:A2))*24", "18.5"),
    ] {
        assert_eq!(value_of(&mut model, formula), value, "{formula}");
    }
}

#[test]
fn value_reads_a_date_with_a_time_and_money_as_the_locale_writes_them() {
    let mut model = Model::new_empty("model", "en-GB", "UTC", "en").unwrap();
    for (formula, value) in [
        ("=VALUE(\"1/2/2020 6:00\")", "43862.25"),
        ("=\"1/2/2020 6:00\"+0", "43862.25"),
        ("=VALUE(\"£5\")", "5"),
    ] {
        assert_eq!(value_of(&mut model, formula), value, "{formula}");
    }
}

#[test]
fn value_does_not_take_a_point_for_the_decimal_mark_of_a_locale_with_a_comma() {
    let mut model = Model::new_empty("model", "de", "UTC", "en").unwrap();
    assert_eq!(value_of(&mut model, "=VALUE(\"1,5\")*2"), "3");
    let same = value_of(&mut model, "=VALUE(\"1.5\")=VALUE(\"1,5\")");
    assert_ne!(same, "TRUE");
}

#[test]
fn a_comparison_and_a_criterion_keep_a_time_as_they_read_it() {
    let mut model = with_text("12:30");
    model._set("A2", "=12.5/24");
    for (formula, value) in [
        // A text is greater than any number when they are compared.
        ("=A1=A2", "FALSE"),
        ("=A1>1000", "TRUE"),
        ("=COUNTIF(A1:A2,\"12:30\")", "2"),
        ("=COUNTIF(A1:A2,\">0\")", "1"),
        ("=MAX(A1:A1)", "0"),
    ] {
        assert_eq!(value_of(&mut model, formula), value, "{formula}");
    }
}

#[test]
fn a_text_that_is_no_time_is_still_no_number() {
    for text in [
        "12:60:60",
        "25:60",
        "13:00 PM",
        "Room 12:30",
        "12:30h",
        ":30",
        "1:2:3:4",
        "32/13/2020 10:30",
        "-12:30",
        "12:30\t",
        "12:30\u{a0}",
    ] {
        let mut model = with_text(text);
        for formula in ["=A1*24", "=VALUE(A1)", "=NUMBERVALUE(A1)"] {
            assert_eq!(value_of(&mut model, formula), "#VALUE!", "{text} {formula}");
        }
    }
}

#[test]
fn value_takes_the_spaces_before_a_time_and_arithmetic_does_not() {
    for (text, number) in [(" 12:30", "0.520833333"), (" 2024-01-10 ", "45301")] {
        let mut model = with_text(text);
        assert_eq!(value_of(&mut model, "=VALUE(A1)"), number, "{text}");
        assert_eq!(value_of(&mut model, "=A1*24"), "#VALUE!", "{text}");
    }
}

#[test]
fn numbervalue_reads_a_date_or_a_time() {
    let mut model = new_empty_model();
    for (formula, value) in [
        ("=NUMBERVALUE(\"12:30\")", "0.520833333"),
        ("=NUMBERVALUE(\"1/1/2020\")", "43831"),
        ("=NUMBERVALUE(\"12:30\",\",\",\".\")", "0.520833333"),
        ("=NUMBERVALUE(\"12:30%\")", "#VALUE!"),
        ("=NUMBERVALUE(\"\")", "0"),
        ("=NUMBERVALUE(Z9)", "0"),
        ("=NUMBERVALUE(\"1,234.5\")", "1234.5"),
    ] {
        assert_eq!(value_of(&mut model, formula), value, "{formula}");
    }
}

#[test]
fn sum_count_and_average_read_a_time_written_as_an_argument() {
    let mut model = new_empty_model();
    for (formula, value) in [
        ("=SUM(\"12:30\")*24", "12.5"),
        ("=COUNT(\"12:30\")", "1"),
        ("=AVERAGE(\"12:30\",\"6:00\")*24", "9.25"),
    ] {
        assert_eq!(value_of(&mut model, formula), value, "{formula}");
    }
}

#[test]
fn a_date_with_a_time_typed_after_a_sign_reads_as_before() {
    let input = "-1/1/2020 10:30";
    assert_eq!(new_empty_model().formula_without_prefix(input), Some(input));
}

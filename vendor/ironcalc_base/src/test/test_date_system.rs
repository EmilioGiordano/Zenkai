#![allow(clippy::unwrap_used)]

use crate::cell::CellValue;
use crate::test::util::new_empty_model;
use crate::types::DateSystem;
use crate::Model;

// Serial 0 of the 1904 system, 1 January 1904, is serial 1462 of the 1900 system.
const SHIFT: f64 = 1_462.0;

// The days the formulas read from B1 to B5, as 1900 serials: 1/31/2020, 2/29/2024, 7/4/1976,
// 12/31/2030 and 2/3/2020.
const DAYS_1900: [f64; 5] = [43_861.0, 45_351.0, 27_945.0, 47_848.0, 43_864.0];

fn value_at(model: &Model, row: usize) -> CellValue {
    model
        .get_cell_value_by_ref(&format!("Sheet1!A{row}"))
        .unwrap()
}

// The same days written as serials of `date_system`, with `formulas` in A1, A2 and so on.
fn evaluated(date_system: DateSystem, formulas: &[&str]) -> Vec<CellValue> {
    let mut model = new_empty_model();
    model.workbook.settings.date_system = date_system;
    let shift = match date_system {
        DateSystem::Date1900 => 0.0,
        DateSystem::Date1904 => SHIFT,
    };
    for (row, day) in (1..).zip(DAYS_1900) {
        model._set(&format!("B{row}"), &(day - shift).to_string());
    }
    for (row, formula) in (1..).zip(formulas) {
        model._set(&format!("A{row}"), formula);
    }
    model.evaluate();
    (1..=formulas.len())
        .map(|row| value_at(&model, row))
        .collect()
}

fn in_both_systems(formulas: &[&str]) -> Vec<(CellValue, CellValue)> {
    let in_1900 = evaluated(DateSystem::Date1900, formulas);
    let in_1904 = evaluated(DateSystem::Date1904, formulas);
    in_1900.into_iter().zip(in_1904).collect()
}

fn is_error(value: &CellValue) -> bool {
    matches!(value, CellValue::String(text) if text.starts_with('#'))
}

// Only the serials change between the systems, so whatever a function says about a day is the
// same in both.
#[test]
fn what_a_function_reads_of_a_day_is_the_same_in_both_systems() {
    let formulas = [
        "=DAY(B1)",
        "=MONTH(B2)",
        "=YEAR(B3)",
        "=WEEKDAY(B1)",
        "=WEEKDAY(B2,2)",
        "=WEEKNUM(B4)",
        "=WEEKNUM(B4,21)",
        "=ISOWEEKNUM(B1)",
        "=DAYS(B2,B1)",
        "=DAYS360(B1,B2)",
        "=DAYS360(B1,B4,TRUE)",
        "=DATEDIF(B3,B2,\"Y\")",
        "=DATEDIF(B3,B2,\"YD\")",
        "=DATEDIF(B3,B2,\"MD\")",
        "=DATEDIF(\"1/1/2020\",B2,\"D\")",
        "=YEARFRAC(B1,B2,1)",
        "=YEARFRAC(B3,B4)",
        "=NETWORKDAYS(B1,B2,B5)",
        "=NETWORKDAYS.INTL(B1,B2,11)",
        "=TEXT(B1,\"yyyy-mm-dd\")",
        "=TEXT(B2,\"dddd\")",
        "=COUNTIF(B1:B4,\">1/1/2000\")",
        "=SUMIF(B1:B4,\"1/31/2020\",B1:B4)-B1",
        "=DAY(DATEVALUE(\"3/15/2021\"))",
        "=YEAR(\"2/29/2024\")",
        "=B2-\"1/31/2020\"",
        "=DATE(2024,2,29)-B2",
        "=COUPDAYS(B1,B4,2,1)",
        "=COUPDAYBS(B1,B4,2)",
        "=COUPDAYSNC(B1,B4,2,0)",
        "=COUPNUM(B1,B4,2)",
        "=PRICE(B1,B4,0.05,0.06,100,2)",
        "=YIELD(B1,B4,0.05,95,100,2)",
        "=DURATION(B1,B4,0.05,0.06,2)",
        "=MDURATION(B1,B4,0.05,0.06,2,1)",
        "=ACCRINT(B3,B1,B2,0.05,1000,2)",
        "=ACCRINTM(B3,B2,0.05,1000)",
        "=DISC(B1,B2,95,100)",
        "=TBILLPRICE(B1,B1+90,0.05)",
        "=AMORLINC(1000,B1,B2,100,1,0.2)",
        "=AMORDEGRC(1000,B1,B2,100,1,0.15)",
    ];
    for (formula, (in_1900, in_1904)) in formulas.iter().zip(in_both_systems(&formulas)) {
        assert!(!is_error(&in_1900), "{formula}: {in_1900:?}");
        assert_eq!(in_1900, in_1904, "{formula}");
    }
}

#[test]
fn xnpv_and_xirr_read_the_same_days_in_both_systems() {
    let formulas = [
        "=XNPV(0.1,{-1000,600,600},B1:B3)",
        "=XIRR({-1000,600,600},B1:B3)",
    ];
    let mut model_1900 = new_empty_model();
    let mut model_1904 = new_empty_model();
    model_1904.workbook.settings.date_system = DateSystem::Date1904;
    for (model, shift) in [(&mut model_1900, 0.0), (&mut model_1904, SHIFT)] {
        for (row, day) in (1..).zip([43_861.0, 44_227.0, 44_592.0]) {
            model._set(&format!("B{row}"), &(day - shift).to_string());
        }
        for (row, formula) in (1..).zip(formulas) {
            model._set(&format!("A{row}"), formula);
        }
        model.evaluate();
    }
    for (row, formula) in (1..).zip(formulas) {
        let in_1900 = value_at(&model_1900, row);
        assert!(!is_error(&in_1900), "{formula}: {in_1900:?}");
        assert_eq!(in_1900, value_at(&model_1904, row), "{formula}");
    }
}

// Serial 0 is 1 January 1904, a valid day; the last serial is 31 December 9999 in each system.
#[test]
fn xnpv_takes_every_day_of_the_workbook_system_and_no_other() {
    let formulas = [
        "=XNPV(0.1,{-1000,1100},{0,365})",
        "=XNPV(0.1,{-1000,1100},{2957003,2957003})",
        "=XNPV(0.1,{-1000,1100},{2957003,2957004})",
        "=XNPV(0.1,{-1000,1100},{-1,365})",
    ];
    let mut model = new_empty_model();
    model.workbook.settings.date_system = DateSystem::Date1904;
    for (row, formula) in (1..).zip(formulas) {
        model._set(&format!("A{row}"), formula);
    }
    model.evaluate();
    assert!(!is_error(&value_at(&model, 1)), "{:?}", value_at(&model, 1));
    assert!(!is_error(&value_at(&model, 2)), "{:?}", value_at(&model, 2));
    assert_eq!(value_at(&model, 3), CellValue::String("#NUM!".to_string()));
    assert_eq!(value_at(&model, 4), CellValue::String("#NUM!".to_string()));
}

// A huge or infinite serial saturates to i64::MAX on the way in; the shift must not overflow.
#[test]
fn a_huge_serial_is_out_of_range_in_the_1904_system() {
    let formulas = ["=YEAR(1E300)", "=TEXT(1E300,\"yyyy\")", "=DAY(B1*1E300)"];
    for (formula, (in_1900, in_1904)) in formulas.iter().zip(in_both_systems(&formulas)) {
        assert!(is_error(&in_1900), "{formula}: {in_1900:?}");
        assert_eq!(in_1900, in_1904, "{formula}");
    }
}

// The odd period bonds read these dates through every coupon helper; whatever they give, a
// price or an error, is the same in both systems.
#[test]
fn an_odd_period_bond_reads_the_same_days_in_both_systems() {
    let formulas = [
        "=ODDFPRICE(B1,B4,B3,B2,0.05,0.06,100,2)",
        "=ODDFYIELD(B1,B4,B3,B2,0.05,95,100,2)",
        "=ODDLPRICE(B2,B4,B1,0.05,0.06,100,2)",
        "=ODDLYIELD(B2,B4,B1,0.05,95,100,2)",
    ];
    for (formula, (in_1900, in_1904)) in formulas.iter().zip(in_both_systems(&formulas)) {
        assert_eq!(in_1900, in_1904, "{formula}");
    }
}

// A function that returns a day returns serials 1462 apart for the same day.
#[test]
fn a_day_a_function_returns_is_the_same_in_both_systems() {
    let formulas = [
        "=DATE(2020,1,31)",
        "=DATE(120,1,31)",
        "=EDATE(B1,1)",
        "=EDATE(B2,-12)",
        "=EOMONTH(B2,12)",
        "=EOMONTH(B1,-1)",
        "=WORKDAY(B1,10,B5)",
        "=WORKDAY.INTL(B1,-5,1)",
        "=DATEVALUE(\"2020-02-29\")",
        "=TODAY()",
        "=\"1/31/2020\"+0",
        "=VALUE(\"7/4/1976\")",
        "=COUPNCD(B1,B4,2)",
        "=COUPPCD(B1,B4,2)",
    ];
    for (formula, (in_1900, in_1904)) in formulas.iter().zip(in_both_systems(&formulas)) {
        match (&in_1900, &in_1904) {
            (CellValue::Number(in_1900), CellValue::Number(in_1904)) => {
                assert_eq!(in_1900 - SHIFT, *in_1904, "{formula}");
            }
            _ => panic!("{formula}: {in_1900:?} and {in_1904:?}"),
        }
    }
}

fn evaluated_1904(formulas: &[&str]) -> Vec<String> {
    let mut model = new_empty_model();
    model.workbook.settings.date_system = DateSystem::Date1904;
    for (row, formula) in (1..).zip(formulas) {
        model._set(&format!("A{row}"), formula);
    }
    model.evaluate();
    (1..=formulas.len())
        .map(|row| match value_at(&model, row) {
            CellValue::Number(number) => number.to_string(),
            CellValue::String(text) => text,
            other => format!("{other:?}"),
        })
        .collect()
}

#[test]
fn serial_0_of_the_1904_system_is_friday_1_january_1904() {
    let rows = [
        ("=DATE(1904,1,1)", "0"),
        ("=DATE(4,1,1)", "0"),
        ("=YEAR(0)&\"-\"&MONTH(0)&\"-\"&DAY(0)", "1904-1-1"),
        ("=WEEKDAY(0)", "6"),
        ("=WEEKNUM(0)", "1"),
        // 1 January 1904 is a Friday, so its ISO week is the last of 1903.
        ("=ISOWEEKNUM(0)", "53"),
        ("=DAY(59)&\"/\"&MONTH(59)", "29/2"),
        ("=DATEVALUE(\"1/1/1904\")", "0"),
        ("=TEXT(0,\"m/d/yyyy\")", "1/1/1904"),
        ("=TEXT(59,\"mmm d yyyy\")", "Feb 29 1904"),
        ("=EOMONTH(0,1)", "59"),
        ("=WORKDAY(0,1)", "3"),
    ];
    let formulas: Vec<&str> = rows.iter().map(|(formula, _)| *formula).collect();
    for ((formula, expected), got) in rows.iter().zip(evaluated_1904(&formulas)) {
        assert_eq!(got, *expected, "{formula}");
    }
}

// Excel's 1904 system has no day before 1 January 1904: a function that would return one
// gives #NUM!, a text naming one is no date, and a negative serial is no day to read.
#[test]
fn the_1904_system_has_no_day_before_its_first() {
    let rows = [
        ("=DATE(1903,12,31)", "#NUM!"),
        ("=DATE(1904,1,0)", "#NUM!"),
        ("=DATE(3,1,1)", "#NUM!"),
        ("=EDATE(0,-1)", "#NUM!"),
        ("=EOMONTH(0,-1)", "#NUM!"),
        ("=WORKDAY(0,-1)", "#NUM!"),
        ("=YEAR(-1)", "#NUM!"),
        ("=WEEKDAY(-1)", "#NUM!"),
        ("=DAYS(0,-1)", "#NUM!"),
        ("=DATEVALUE(\"12/31/1903\")", "#VALUE!"),
        ("=DATEDIF(\"12/31/1903\",0,\"D\")", "#VALUE!"),
        ("=DATE(9999,12,31)", "2957003"),
        ("=DATE(9999,12,32)", "#NUM!"),
    ];
    let formulas: Vec<&str> = rows.iter().map(|(formula, _)| *formula).collect();
    for ((formula, expected), got) in rows.iter().zip(evaluated_1904(&formulas)) {
        assert_eq!(got, *expected, "{formula}");
    }
}

#[test]
fn a_typed_date_gets_the_serial_of_the_workbook_system() {
    let mut model = new_empty_model();
    model.workbook.settings.date_system = DateSystem::Date1904;
    model._set("A1", "1/1/2020");
    model._set("A2", "12/31/1903");
    model._set("A3", "2020-01-01");
    model.evaluate();
    assert_eq!(
        model.get_cell_value_by_ref("Sheet1!A1").unwrap(),
        CellValue::Number(42_369.0)
    );
    assert_eq!(
        model.get_cell_value_by_ref("Sheet1!A2").unwrap(),
        CellValue::String("12/31/1903".to_string())
    );
    assert_eq!(
        model.get_cell_value_by_ref("Sheet1!A3").unwrap(),
        CellValue::Number(42_369.0)
    );
    assert_eq!(model._get_text("A1"), "1/1/2020");
    assert_eq!(model._get_text("A3"), "2020-01-01");
}

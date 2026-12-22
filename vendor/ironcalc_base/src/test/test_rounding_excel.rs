#![allow(clippy::unwrap_used)]
#![allow(clippy::excessive_precision)]

use crate::cell::CellValue;
use crate::test::util::new_empty_model;

// Computed by Excel 16.0 build 14334, to the last bit of the f64.
const EXCEL_VALUES: &[(&str, f64)] = &[
    ("=ROUND(1.005,2)", 1.01),
    ("=ROUND(-1.005,2)", -1.01),
    ("=ROUND(2.675,2)", 2.68),
    ("=ROUND(1.115,2)", 1.12),
    ("=ROUND(0.285,2)", 0.29),
    ("=ROUND(10.235,2)", 10.24),
    ("=ROUND(1234.565,2)", 1234.57),
    ("=ROUND(1234567.895,2)", 1234567.9),
    ("=ROUND(99999999.995,2)", 100000000.0),
    ("=ROUND(1.0049999,2)", 1.0),
    ("=ROUND(1.00499999999999,2)", 1.0),
    ("=ROUND(1.00499999999999,10)", 1.005),
    ("=ROUND(1.00499999999999,15)", 1.00499999999999),
    ("=ROUND(0.285000000000001,15)", 0.285000000000001),
    ("=ROUND(2.5,0)", 3.0),
    ("=ROUND(-2.5,0)", -3.0),
    ("=ROUND(-0.5,0)", -1.0),
    ("=ROUND(-0.5,-1)", 0.0),
    ("=ROUND(1250,-2)", 1300.0),
    ("=ROUND(-1250,-2)", -1300.0),
    ("=ROUND(5,-1)", 10.0),
    ("=ROUND(5,-2)", 0.0),
    ("=ROUND(123456789012345,-1)", 123456789012350.0),
    ("=ROUND(1.005,1.9)", 1.0),
    ("=ROUND(1.005,-0.9)", 1.0),
    ("=ROUND(-1.005,2.9)", -1.01),
    ("=ROUND(1.005*1000,0)", 1005.0),
    ("=ROUND(4.35*100,0)", 435.0),
    ("=ROUND(0.1+0.2,17)", 0.3),
    ("=ROUND(1.5E-10,10)", 2e-10),
    ("=ROUND(1E+300,10)", 1e300),
    ("=ROUND(1E-300,300)", 1e-300),
    ("=ROUND(1E-300,308)", 1e-300),
    ("=ROUND(123.456,400)", 123.456),
    ("=ROUND(123.456,-400)", 0.0),
    ("=ROUND(123456,-308)", 0.0),
    ("=ROUND(1E+15,-2)", 1000000000000000.0),
    ("=ROUNDUP(1.005,2)", 1.01),
    ("=ROUNDUP(1.1,1)", 1.1),
    ("=ROUNDUP(0.25,1)", 0.30000000000000004),
    ("=ROUNDUP(2.675,2)", 2.6799999999999997),
    ("=ROUNDUP(1234567.895,1)", 1234567.9000000001),
    ("=ROUNDUP(-9.995,2)", -10.0),
    ("=ROUNDUP(4.35*100,0)", 435.0),
    ("=ROUNDUP(1.1*3,1)", 3.3),
    ("=ROUNDUP(1-0.9,1)", 0.1),
    ("=ROUNDUP(0,-2)", 0.0),
    ("=ROUNDUP(5,-2)", 100.0),
    ("=ROUNDUP(1E-300,2)", 0.01),
    ("=ROUNDUP(123456,-308)", 1e308),
    ("=ROUNDUP(123.456,400)", 123.456),
    ("=ROUNDDOWN(1.005,3)", 1.005),
    ("=ROUNDDOWN(64.1,1)", 64.1),
    ("=ROUNDDOWN(0.57,2)", 0.57),
    ("=ROUNDDOWN(-1.005,2)", -1.0),
    ("=ROUNDDOWN(1.005*1000,0)", 1005.0),
    ("=ROUNDDOWN(4.35*100,0)", 435.0),
    ("=ROUNDDOWN(1-0.9,1)", 0.1),
    ("=ROUNDDOWN(1E+300,10)", 1e300),
    ("=ROUNDDOWN(123.456,-400)", 0.0),
    ("=TRUNC(1.005,3)", 1.005),
    ("=TRUNC(64.1,1)", 64.1),
    ("=TRUNC(0.57,2)", 0.57),
    ("=TRUNC(-1.005,2)", -1.0),
    ("=TRUNC(1.005*1000,0)", 1005.0),
    ("=TRUNC(2.3*100,0)", 230.0),
    ("=TRUNC(1-0.9,1)", 0.1),
    ("=TRUNC(0.1+0.2,16)", 0.3),
    ("=TRUNC(-2.5,0)", -2.0),
    ("=TRUNC(1E-300,300)", 1e-300),
    ("=TRUNC(123.456,400)", 123.456),
    ("=TRUNC(123.456,-400)", 0.0),
];

fn assert_excel_values(values: &[(&str, f64)]) {
    let mut model = new_empty_model();
    for (index, (formula, _)) in values.iter().enumerate() {
        model._set(&format!("A{}", index + 1), formula);
    }
    model.evaluate();

    let mut mismatches = Vec::new();
    for (index, (formula, expected)) in values.iter().enumerate() {
        let value = model
            .get_cell_value_by_ref(&format!("Sheet1!A{}", index + 1))
            .unwrap();
        if value != CellValue::Number(*expected) {
            mismatches.push(format!("{formula}: {value:?}, Excel {expected:?}"));
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

#[test]
fn rounding_functions_give_the_values_excel_computes() {
    assert_excel_values(EXCEL_VALUES);
}

#[test]
fn rounding_up_past_the_largest_number_is_a_num_error() {
    let mut model = new_empty_model();
    model._set("A1", "=ROUNDUP(123.456,-400)");
    model.evaluate();
    assert_eq!(model._get_text("A1"), *"#NUM!");
}

// Excel reads the binary value here, not its 15 digits.
const BINARY_VALUES: &[(&str, f64)] = &[
    ("=EVEN(1.005*1000)", 1006.0),
    ("=EVEN(0.1*3*10)", 4.0),
    ("=EVEN((0.1+0.7)*10)", 8.0),
    ("=EVEN(-(2.3*100))", -230.0),
    ("=EVEN(-0.5)", -2.0),
    ("=ODD(2.3*100)", 231.0),
    ("=ODD(0.1*3*10)", 5.0),
    ("=ODD(5-1E-15)", 5.0),
    ("=ODD(5+1E-15)", 7.0),
    ("=ODD(-5-1E-15)", -7.0),
    ("=QUOTIENT(2.3*100,1)", 229.0),
    ("=QUOTIENT(1.005*1000,0.1)", 10049.0),
    ("=QUOTIENT(5-1E-15,1)", 4.0),
    ("=QUOTIENT(-(2.3*100),3)", -76.0),
];

const MATH_VALUES: &[(&str, f64)] = &[
    ("=CEILING.MATH(0.1*3*10,1)", 3.0),
    ("=CEILING.MATH(5+1E-15,1)", 5.0),
    ("=CEILING.MATH(-5+1E-14,1)", -4.0),
    ("=CEILING.MATH(1-0.9,0.1)", 0.1),
    ("=FLOOR.MATH(2.3*100,1)", 230.0),
    ("=FLOOR.MATH(5-1E-15,1)", 5.0),
    ("=FLOOR.MATH(5-1E-14,1)", 4.0),
    ("=FLOOR.MATH(4.35*100,0.1)", 435.0),
    ("=FLOOR.MATH(1-0.9,0.1)", 0.1),
    ("=FLOOR.MATH(-(1.005*1000),1)", -1005.0),
];

#[test]
fn even_odd_and_quotient_give_the_values_excel_computes() {
    assert_excel_values(BINARY_VALUES);
}

#[test]
fn ceiling_math_and_floor_math_give_the_values_excel_computes() {
    assert_excel_values(MATH_VALUES);
}

const INT_VALUES: &[(&str, f64)] = &[
    ("=INT(1.005*1000)", 1005.0),
    ("=INT(2.3*100)", 230.0),
    ("=INT(4.35*100)", 435.0),
    ("=INT((0.1+0.7)*10)", 8.0),
    ("=INT(64.1*100)", 6410.0),
    ("=INT(1.1*30)", 33.0),
    ("=INT(1-0.9)", 0.0),
    ("=INT(5-1E-14)", 4.0),
    ("=INT(5-1E-15)", 5.0),
    ("=INT(5+1E-15)", 5.0),
    ("=INT(4.99999999999999)", 4.0),
    ("=INT(-(2.3*100))", -230.0),
    ("=INT(-5-1E-15)", -5.0),
    ("=INT(-5+1E-14)", -5.0),
    ("=INT(-0.5)", -1.0),
    ("=INT(-1E-300)", -1.0),
    ("=INT(123456789.999999)", 123456789.0),
    ("=INT(1E+15-0.1)", 1000000000000000.0),
    ("=INT(1E+300)", 1e300),
    ("=INT(0)", 0.0),
];

#[test]
fn int_gives_the_values_excel_computes() {
    assert_excel_values(INT_VALUES);
}

const MROUND_VALUES: &[(&str, f64)] = &[
    ("=MROUND(1.5-4.5E-15,1)", 2.0),
    ("=MROUND(1.5-5.5E-15,1)", 1.0),
    ("=MROUND(2.5-4.5E-15,1)", 3.0),
    ("=MROUND(2.5-5.5E-15,1)", 2.0),
    ("=MROUND(0.285,0.01)", 0.29),
    ("=MROUND(-0.285,-0.01)", -0.29),
    ("=MROUND(0.15,0.1)", 0.2),
    ("=MROUND(0.3,0.2)", 0.4),
    ("=MROUND(0.35,0.1)", 0.4),
    ("=MROUND(0.7,0.2)", 0.8),
    ("=MROUND(1.005,0.01)", 1.0),
    ("=MROUND(1.255,0.01)", 1.25),
    ("=MROUND(2.675,0.05)", 2.6500000000000004),
    ("=MROUND(4.35,0.1)", 4.3),
    ("=MROUND(6.05,0.1)", 6.0),
    ("=MROUND(8.325,0.01)", 8.32),
    ("=MROUND(2.675,0.01)", 2.68),
    ("=MROUND(1.115,0.01)", 1.12),
    ("=MROUND(1234.565,0.01)", 1234.57),
    ("=MROUND(1.005,0.3)", 0.8999999999999999),
    ("=MROUND(0.35,0.01)", 0.35000000000000003),
    ("=MROUND(10.25,0.2)", 10.200000000000001),
    ("=MROUND(-2.5,-1)", -3.0),
    ("=MROUND(7.5,3)", 9.0),
    ("=MROUND(0.5,1)", 1.0),
    ("=MROUND(0.45,1)", 0.0),
];

#[test]
fn mround_gives_the_values_excel_computes() {
    assert_excel_values(MROUND_VALUES);
}

#![allow(clippy::unwrap_used)]

mod byte_variants;
mod compatibility_version;
mod fn_arraytotext;
mod fn_char_code;
mod fn_clean;
mod fn_left_right_mid_arrays;
mod fn_regex;
mod fn_textbefore;
mod fn_textjoin;
mod fn_textsplit;
mod fn_unicode;

use crate::test::util::new_empty_model;

// ── ASC ───────────────────────────────────────────────────────────────────────

#[test]
fn test_asc_fullwidth() {
    let mut model = new_empty_model();
    // Full-width A (U+FF21) → A (U+0041)
    model._set("A1", "=ASC(\"\u{FF21}\u{FF22}\u{FF23}\")");
    // Full-width space (U+3000) → regular space
    model._set("A2", "=ASC(\"\u{3000}\")");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "ABC");
    assert_eq!(model._get_text("A2"), " ");
}

#[test]
fn test_asc_passthrough() {
    let mut model = new_empty_model();
    model._set("A1", "=ASC(\"hello\")");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "hello");
}

// ── DOLLAR ────────────────────────────────────────────────────────────────────

#[test]
fn test_dollar_basic() {
    let mut model = new_empty_model();
    model._set("A1", "=DOLLAR(1234.567)");
    model._set("A2", "=DOLLAR(1234.567, 0)");
    model._set("A3", "=DOLLAR(-1234.5, 2)");
    model._set("A4", "=DOLLAR(1234.5, -2)");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "$1,234.57");
    assert_eq!(model._get_text("A2"), "$1,235");
    assert_eq!(model._get_text("A3"), "($1,234.50)");
    assert_eq!(model._get_text("A4"), "$1,200");
}

// ── FIXED ─────────────────────────────────────────────────────────────────────

#[test]
fn test_fixed_basic() {
    let mut model = new_empty_model();
    model._set("A1", "=FIXED(1234.567, 2)");
    model._set("A2", "=FIXED(1234.567, 0)");
    model._set("A3", "=FIXED(1234.567, 2, TRUE)");
    model._set("A4", "=FIXED(-1234.5, 2)");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "1,234.57");
    assert_eq!(model._get_text("A2"), "1,235");
    assert_eq!(model._get_text("A3"), "1234.57");
    assert_eq!(model._get_text("A4"), "-1,234.50");
}

// Excel takes up to 127 decimals in FIXED and DOLLAR and gives #VALUE! past them; a file
// asking for billions of decimals used to allocate them.
#[test]
fn test_fixed_and_dollar_decimals_past_127_are_value() {
    let mut model = new_empty_model();
    model._set("A1", "=FIXED(1, 127)");
    model._set("A2", "=FIXED(1, 128)");
    model._set("A3", "=FIXED(1, 1E+300, TRUE)");
    model._set("B1", "=DOLLAR(1, 127)");
    model._set("B2", "=DOLLAR(1, 128)");
    model._set("B3", "=DOLLAR(-1, 1E+300)");
    model.evaluate();
    assert_eq!(model._get_text("A1"), format!("1.{}", "0".repeat(127)));
    assert_eq!(model._get_text("A2"), "#VALUE!");
    assert_eq!(model._get_text("A3"), "#VALUE!");
    assert_eq!(model._get_text("B1"), format!("$1.{}", "0".repeat(127)));
    assert_eq!(model._get_text("B2"), "#VALUE!");
    assert_eq!(model._get_text("B3"), "#VALUE!");
}

// Excel shows 15 significant digits and pads the rest of the decimals with zeros; past 19
// decimals the digits used to overflow into 18446744073709551615.
#[test]
fn test_fixed_pads_decimals_past_15_significant_digits_with_zeros() {
    let mut model = new_empty_model();
    model._set("A1", "=FIXED(1.5, 19)");
    model._set("A2", "=FIXED(1.5, 20)");
    model._set("A3", "=FIXED(1.5, 25)");
    model._set("A4", "=FIXED(1.5, 127)");
    model._set("A5", "=FIXED(1/3, 20)");
    model._set("A6", "=FIXED(123456789012.345678, 10)");
    model._set("A7", "=DOLLAR(-1.5, 25)");
    model._set("A8", "=FIXED(0, 20)");
    model.evaluate();
    assert_eq!(model._get_text("A1"), format!("1.5{}", "0".repeat(18)));
    assert_eq!(model._get_text("A2"), format!("1.5{}", "0".repeat(19)));
    assert_eq!(model._get_text("A3"), format!("1.5{}", "0".repeat(24)));
    assert_eq!(model._get_text("A4"), format!("1.5{}", "0".repeat(126)));
    assert_eq!(model._get_text("A5"), format!("0.{}00000", "3".repeat(15)));
    assert_eq!(model._get_text("A6"), "123,456,789,012.3460000000");
    assert_eq!(model._get_text("A7"), format!("($1.5{})", "0".repeat(24)));
    assert_eq!(model._get_text("A8"), format!("0.{}", "0".repeat(20)));
}

// The most negative decimals a file can give used to overflow when negated.
#[test]
fn test_fixed_and_dollar_with_huge_negative_decimals_round_to_zero() {
    let mut model = new_empty_model();
    model._set("A1", "=FIXED(1234, -2)");
    model._set("A2", "=FIXED(1234, -1E+10)");
    model._set("A3", "=DOLLAR(-1234, -1E+10)");
    model._set("A4", "=FIXED(1234, -400)");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "1,200");
    assert_eq!(model._get_text("A2"), "0");
    assert_eq!(model._get_text("A3"), "($0)");
    assert_eq!(model._get_text("A4"), "0");
}

// Computed by Excel 16.0 build 14334.
#[test]
fn test_fixed_rounds_the_digits_excel_shows() {
    let expected = [
        ("1.005,2", "1.01"),
        ("1.005,1", "1.0"),
        ("2.675,2", "2.68"),
        ("1.115,2", "1.12"),
        ("0.285,2", "0.29"),
        ("0.285,0", "0"),
        ("8.325,2", "8.33"),
        ("33.335,2", "33.34"),
        ("1234.565,2", "1234.57"),
        ("1234.565,-1", "1230"),
        ("6.05,1", "6.1"),
        ("6.05,-1", "10"),
        ("4.35,1", "4.4"),
        ("0.15,1", "0.2"),
        ("0.45,1", "0.5"),
        ("0.5,0", "1"),
        ("-0.285,2", "-0.29"),
        ("-0.285,0", "0"),
        ("-0.285,-1", "0"),
        ("-0.15,1", "-0.2"),
        ("-2.5,0", "-3"),
        ("-2.5,3", "-2.500"),
        ("-2.5,-1", "0"),
        ("2^53,0", "9007199254740990"),
        ("1.7E+307*10,-308", "#VALUE!"),
    ];
    let mut model = new_empty_model();
    for (index, (arguments, _)) in expected.iter().enumerate() {
        model._set(
            &format!("A{}", index + 1),
            &format!("=FIXED({arguments},TRUE)"),
        );
    }
    model._set("B1", "=DOLLAR(1.005,2)");
    model._set("B2", "=DOLLAR(-1.005,2)");
    model.evaluate();
    let mut mismatches = Vec::new();
    for (index, (arguments, text)) in expected.iter().enumerate() {
        let result = model._get_text(&format!("A{}", index + 1));
        if result != *text {
            mismatches.push(format!("FIXED({arguments}): {result}, Excel {text}"));
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    assert_eq!(model._get_text("B1"), "$1.01");
    assert_eq!(model._get_text("B2"), "($1.01)");
}

// Excel writes 15 significant digits and pads with zeros at any size. Computed by Excel 16.0
// build 14334.
#[test]
fn test_fixed_writes_the_decimal_digits_at_any_size() {
    let expected = [
        ("FIXED(1E+23,0,TRUE)", format!("1{}", "0".repeat(23))),
        ("FIXED(-1E+23,0,TRUE)", format!("-1{}", "0".repeat(23))),
        ("FIXED(1E+23,0)", format!("100{}", ",000".repeat(7))),
        (
            "FIXED(1.23456789012345E+22,0,TRUE)",
            "12345678901234500000000".to_string(),
        ),
        (
            "FIXED(1/3*1E+20,2,TRUE)",
            "33333333333333300000.00".to_string(),
        ),
        (
            "FIXED(999999999.999999,6,TRUE)",
            "999999999.999999".to_string(),
        ),
        (
            "FIXED(999999999.999999,5,TRUE)",
            "1000000000.00000".to_string(),
        ),
        (
            "FIXED(99999999999999.9,1,TRUE)",
            "99999999999999.9".to_string(),
        ),
        (
            "FIXED(0.999999999999999,15,TRUE)",
            "0.999999999999999".to_string(),
        ),
        (
            "DOLLAR(999999999.999999,6)",
            "$999,999,999.999999".to_string(),
        ),
        ("DOLLAR(-0.001)", "($0.00)".to_string()),
    ];
    let mut model = new_empty_model();
    for (index, (formula, _)) in expected.iter().enumerate() {
        model._set(&format!("A{}", index + 1), &format!("={formula}"));
    }
    model.evaluate();
    let mut mismatches = Vec::new();
    for (index, (formula, text)) in expected.iter().enumerate() {
        let result = model._get_text(&format!("A{}", index + 1));
        if result != *text {
            mismatches.push(format!("{formula}: {result}, Excel {text}"));
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

// Computed by Excel 16.0 build 14334, with a currency of one character less in DOLLAR.
#[test]
fn test_fixed_and_dollar_texts_past_255_characters_are_value() {
    let expected = [
        ("LEN(FIXED(1E+254,0,TRUE))", "255"),
        ("LEN(FIXED(1E+255,0,TRUE))", "#VALUE!"),
        ("LEN(FIXED(1E+150,0))", "201"),
        ("LEN(FIXED(1E+200,0))", "#VALUE!"),
        ("LEN(FIXED(1E+100,127,TRUE))", "229"),
        ("LEN(FIXED(1E+126,127,TRUE))", "255"),
        ("LEN(DOLLAR(1E+150,0))", "202"),
        ("LEN(DOLLAR(1E+200,0))", "#VALUE!"),
        ("FIXED(1.7E+307,-307)", "#VALUE!"),
    ];
    let mut model = new_empty_model();
    for (index, (formula, _)) in expected.iter().enumerate() {
        model._set(&format!("A{}", index + 1), &format!("={formula}"));
    }
    model.evaluate();
    let mut mismatches = Vec::new();
    for (index, (formula, text)) in expected.iter().enumerate() {
        let result = model._get_text(&format!("A{}", index + 1));
        if result != *text {
            mismatches.push(format!("{formula}: {result}, Excel {text}"));
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

// ── NUMBERVALUE ───────────────────────────────────────────────────────────────

#[test]
fn test_numbervalue_basic() {
    let mut model = new_empty_model();
    model._set("A1", "=NUMBERVALUE(\"1234.56\")");
    model._set("A2", "=NUMBERVALUE(\"1.234,56\", \",\", \".\")");
    model._set("A3", "=NUMBERVALUE(\"3.5%\")");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "1234.56");
    assert_eq!(model._get_text("A2"), "1234.56");
    assert_eq!(model._get_text("A3"), "0.035");
}

#[test]
fn test_numbervalue_error() {
    let mut model = new_empty_model();
    model._set("A1", "=NUMBERVALUE(\"abc\")");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "#VALUE!");
}

// ── PROPER ────────────────────────────────────────────────────────────────────

#[test]
fn test_proper_basic() {
    let mut model = new_empty_model();
    model._set("A1", "=PROPER(\"hello world\")");
    model._set("A2", "=PROPER(\"HELLO WORLD\")");
    model._set("A3", "=PROPER(\"it's a test\")");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "Hello World");
    assert_eq!(model._get_text("A2"), "Hello World");
    assert_eq!(model._get_text("A3"), "It'S A Test");
}

// ── TRIM ──────────────────────────────────────────────────────────────────────

#[test]
fn test_trim_collapse_internal_runs() {
    let mut model = new_empty_model();
    // Leading/trailing spaces trimmed AND internal runs collapsed to a single space.
    model._set("A1", "=TRIM(\"  hello   world  \")");
    // Interior-only collapse (ends already correct) — the load-bearing regressions.
    model._set("A2", "=TRIM(\"a    b\")");
    model._set("A3", "=TRIM(\"no  extra\")");
    // No change needed.
    model._set("A4", "=TRIM(\"single\")");
    // All spaces collapse to empty string.
    model._set("A5", "=TRIM(\"   \")");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "hello world");
    assert_eq!(model._get_text("A2"), "a b");
    assert_eq!(model._get_text("A3"), "no extra");
    assert_eq!(model._get_text("A4"), "single");
    assert_eq!(model._get_text("A5"), "");
}

#[test]
fn test_trim_only_ascii_space() {
    let mut model = new_empty_model();
    // Tabs (0x09) must NOT be collapsed or trimmed — TRIM is 0x20-only.
    model._set("A1", "=TRIM(\"a\"&CHAR(9)&CHAR(9)&\"b\")");
    // Non-breaking space (0xA0) must NOT be trimmed.
    model._set("A2", "=TRIM(CHAR(160)&\"x\"&CHAR(160))");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "a\u{9}\u{9}b");
    assert_eq!(model._get_text("A2"), "\u{a0}x\u{a0}");
}

// ── REPLACE ───────────────────────────────────────────────────────────────────

#[test]
fn test_replace_basic() {
    let mut model = new_empty_model();
    model._set("A1", "=REPLACE(\"abcdef\", 2, 3, \"XY\")");
    model._set("A2", "=REPLACE(\"hello\", 1, 0, \"start-\")");
    model._set("A3", "=REPLACE(\"hello\", 6, 0, \"-end\")");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "aXYef");
    assert_eq!(model._get_text("A2"), "start-hello");
    assert_eq!(model._get_text("A3"), "hello-end");
}

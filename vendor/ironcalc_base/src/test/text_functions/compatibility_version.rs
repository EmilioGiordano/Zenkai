#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;
use crate::types::CompatibilityVersion::{self, Version1, Version2};

fn given(version: CompatibilityVersion, formula: &str) -> String {
    let mut model = new_empty_model();
    model.workbook.settings.compatibility_version = version;
    model._set("A1", "a😀b");
    model._set("C1", formula);
    model.evaluate();
    model._get_text("C1")
}

// With `a😀b` in A1. Computed by Excel 16.0 build 14334.
#[test]
fn each_version_counts_an_emoji_as_excel_does() {
    for (formula, first, second) in [
        ("=LEN(A1)", "4", "3"),
        ("=LEN(LEFT(A1,2))", "3", "2"),
        ("=LEN(RIGHT(A1,2))", "3", "2"),
        ("=LEN(MID(A1,2,1))", "1", "1"),
        ("=MID(A1,3,1)=\"b\"", "FALSE", "TRUE"),
        ("=FIND(\"b\",A1)", "4", "3"),
        ("=SEARCH(\"b\",A1)", "4", "3"),
        ("=SEARCH(\"a?b\",A1)", "#VALUE!", "#VALUE!"),
        ("=SEARCH(\"a??b\",A1)", "1", "1"),
        ("=REPLACE(A1,2,1,\"x\")=\"axb\"", "FALSE", "TRUE"),
        ("=LENB(A1)", "4", "4"),
        ("=LENB(LEFTB(A1,2))", "3", "3"),
        ("=LEFT(A1,2)", "a😀", "a😀"),
        ("=LEFT(A1,2)&RIGHT(A1,2)", "a😀😀b", "a😀😀b"),
    ] {
        assert_eq!(given(Version1, formula), first, "{formula}");
        assert_eq!(given(Version2, formula), second, "{formula}");
    }
}

// By what the table above means, not measured one by one.
#[test]
fn a_place_found_is_one_mid_and_replace_take() {
    for version in [Version1, Version2] {
        for (formula, expected) in [
            ("=MID(A1,FIND(\"b\",A1),1)", "b"),
            ("=MID(A1,SEARCH(\"B\",A1),1)", "b"),
            ("=MID(A1,1,LEN(A1))", "a😀b"),
            ("=MID(A1,2,LEN(\"😀\"))", "😀"),
            ("=REPLACE(A1,2,LEN(\"😀\"),\"x\")", "axb"),
            ("=REPLACE(A1,LEN(A1)+1,0,\"c\")", "a😀bc"),
            ("=MID(A1,FIND(\"😀\",A1),9)", "😀b"),
            ("=MID(A1,SEARCH(\"~😀*\",A1),9)", "😀b"),
            ("=FIND(\"a\",A1,2)", "#VALUE!"),
            ("=LEN(MID(A1,1,2))", "2"),
            ("=MID(A1,9,1)", ""),
        ] {
            assert_eq!(given(version, formula), expected, "{version:?} {formula}");
        }
    }
    assert_eq!(given(Version1, "=LEN(REPLACE(A1,2,1,\"x\"))"), "4");
    assert_eq!(given(Version1, "=FIND(\"b\",A1,4)"), "4");
    assert_eq!(given(Version2, "=FIND(\"b\",A1,4)"), "#VALUE!");
    assert_eq!(given(Version1, "=SEARCH(\"?\",A1,3)"), "3");
    assert_eq!(given(Version2, "=SEARCH(\"b\",A1,3)"), "3");
}

#[test]
fn each_text_of_a_range_is_counted() {
    for (version, total) in [(Version1, "7"), (Version2, "5")] {
        let mut model = new_empty_model();
        model.workbook.settings.compatibility_version = version;
        for (cell, text) in [("A1", "a😀b"), ("A2", "é"), ("A3", "😀")] {
            model._set(cell, text);
        }
        model._set("C1", "=SUMPRODUCT(LEN(A1:A3))");
        model.evaluate();
        assert_eq!(model._get_text("C1"), total, "{version:?}");
    }
}

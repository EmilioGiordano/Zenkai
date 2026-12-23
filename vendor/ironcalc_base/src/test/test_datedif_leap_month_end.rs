use crate::test::util::new_empty_model;

// Computed by Excel 16.0 build 14334.
const EXCEL_YD_VALUES: &[(&str, &str, &str)] = &[
    ("2000,1,31", "2026,3,31", "60"),
    ("2000,1,31", "2025,5,1", "91"),
    ("2004,1,30", "2026,3,30", "60"),
    ("1999,12,15", "2026,3,15", "91"),
    ("2001,1,29", "2024,3,29", "59"),
    ("2001,2,28", "2024,3,29", "29"),
    ("2000,2,29", "2026,3,1", "0"),
    ("2000,2,29", "2026,2,28", "365"),
    ("2000,2,29", "2000,2,29", "0"),
    ("1900,1,15", "1901,3,1", "45"),
    ("2099,5,27", "2100,5,10", "349"),
    ("2099,5,27", "2110,5,10", "349"),
];

#[test]
fn test_datedif_yd_gives_the_values_excel_computes() {
    assert_datedif("yd", EXCEL_YD_VALUES);
}

#[test]
fn test_datedif_md_month_end_edge_cases() {
    let mut model = new_empty_model();

    // 31 Jan 2021 → 28 Feb 2021 (non-leap) => 28
    model._set("B1", "=DATEDIF(\"31/1/2021\", \"28/2/2021\", \"MD\")");

    // 31 Jan 2020 → 29 Feb 2020 (leap) => 29
    model._set("B2", "=DATEDIF(\"31/1/2020\", \"29/2/2020\", \"MD\")");

    model.evaluate();

    assert_eq!(model._get_text("B1"), *"28");
    assert_eq!(model._get_text("B2"), *"29");
}

// Computed by Excel 16.0 build 14334.
const EXCEL_MD_VALUES: &[(&str, &str, &str)] = &[
    ("2000,5,31", "2026,3,1", "-2"),
    ("2000,5,31", "2024,3,1", "-1"),
    ("2000,1,31", "2100,3,1", "-2"),
    ("2001,1,30", "2024,3,1", "0"),
    ("2001,1,31", "2026,3,15", "12"),
    ("2001,1,29", "2026,3,1", "0"),
    ("2001,1,30", "2026,2,28", "29"),
    ("2001,12,31", "2024,2,29", "29"),
    ("2000,5,31", "2026,3,30", "27"),
    ("2000,5,31", "2026,3,31", "0"),
    ("2004,1,30", "2025,7,1", "1"),
    ("2000,1,31", "2025,5,1", "0"),
    ("2001,1,30", "2026,1,1", "2"),
    ("2001,1,30", "2026,1,31", "1"),
    ("2000,2,29", "2026,3,1", "0"),
    ("2001,2,28", "2026,3,1", "1"),
    ("1999,12,15", "2026,3,1", "14"),
    ("1900,1,31", "1900,3,1", "-1"),
    ("1900,1,31", "1900,3,2", "0"),
    ("1900,1,30", "1900,2,28", "29"),
    ("1900,1,30", "1900,3,1", "0"),
];

#[test]
fn test_datedif_md_gives_the_values_excel_computes() {
    assert_datedif("md", EXCEL_MD_VALUES);
}

fn assert_datedif(unit: &str, values: &[(&str, &str, &str)]) {
    let mut model = new_empty_model();
    for (index, (start, end, _)) in values.iter().enumerate() {
        model._set(
            &format!("A{}", index + 1),
            &format!("=DATEDIF(DATE({start}),DATE({end}),\"{unit}\")"),
        );
    }
    model.evaluate();

    let mut mismatches = Vec::new();
    for (index, (start, end, expected)) in values.iter().enumerate() {
        let text = model._get_text(&format!("A{}", index + 1));
        if text != *expected {
            mismatches.push(format!("{start} to {end}: {text}, Excel {expected}"));
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

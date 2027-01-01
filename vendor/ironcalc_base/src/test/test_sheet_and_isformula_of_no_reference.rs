#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

// The argument, then ISFORMULA and SHEET of it in Excel 2021. A text or a number names a sheet.
const MEASURED: [(&str, &str, &str); 17] = [
    ("number", "#VALUE!", "#N/A"),
    ("text", "#VALUE!", "1"),
    ("no_sheet", "#VALUE!", "#N/A"),
    ("computed", "#VALUE!", "#N/A"),
    ("constants", "#VALUE!", "#N/A"),
    ("one", "TRUE", "1"),
    ("area", "TRUE", "1"),
    ("dead", "#REF!", "#REF!"),
    ("dead_area", "#REF!", "#REF!"),
    ("unknown", "#NAME?", "#NAME?"),
    ("INDIRECT(\"zz\")", "#REF!", "#REF!"),
    ("IF(TRUE,Sheet1!A1)", "TRUE", "1"),
    ("IF(FALSE,Sheet1!A1)", "#VALUE!", "#N/A"),
    ("IFS(TRUE,Sheet1!A1)", "TRUE", "1"),
    ("SWITCH(1,1,Sheet1!A1)", "TRUE", "1"),
    ("CHOOSE(1,INDEX(Sheet1!A1:A2,1))", "TRUE", "1"),
    ("XLOOKUP(2,Sheet1!A1:A2,Sheet1!A1:A2)", "TRUE", "1"),
];

#[test]
fn isformula_and_sheet_of_what_is_no_reference() {
    let mut model = new_empty_model();
    model._set("A1", "=1+1");
    model.new_sheet();
    for (name, formula) in [
        ("number", "=5"),
        ("text", "=\"Sheet1\""),
        ("no_sheet", "=\"nosheet\""),
        ("computed", "=Sheet1!$A$1+1"),
        ("constants", "={1}"),
        ("one", "Sheet1!$A$1"),
        ("area", "Sheet1!$A$1:$A$2"),
        ("dead", "#REF!"),
        ("dead_area", "Sheet1!#REF!"),
    ] {
        model
            .restore_defined_name(name, None, formula, &[])
            .unwrap();
    }
    for (argument, is_formula, sheet) in MEASURED {
        model._set("Sheet2!B1", &format!("=ISFORMULA({argument})"));
        model._set("Sheet2!D1", &format!("=SHEET({argument})"));
        model.evaluate();
        assert_eq!(model._get_text("Sheet2!B1"), is_formula, "{argument}");
        assert_eq!(model._get_text("Sheet2!D1"), sheet, "{argument}");
    }
}

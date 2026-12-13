#![allow(clippy::unwrap_used)]

use crate::types::{SheetState, Table, TableStyleInfo};
use crate::{test::util::new_empty_model, Model};

#[test]
fn arguments() {
    let mut model = new_empty_model();
    model._set("A1", "=CELL(\"address\",A1)");
    model._set("A2", "=CELL()");

    model._set("A3", "=INFO(\"recalc\")");
    model._set("A4", "=INFO()");

    model._set("A5", "=N(TRUE)");
    model._set("A6", "=N()");
    model._set("A7", "=N(1, 2)");

    model._set("A8", "=SHEETS()");
    model._set("A9", "=SHEETS(1)");

    model.evaluate();

    assert_eq!(model._get_text("A1"), *"$A$1");
    assert_eq!(model._get_text("A2"), *"#ERROR!");

    assert_eq!(model._get_text("A3"), *"Automatic");
    assert_eq!(model._get_text("A4"), *"#ERROR!");

    assert_eq!(model._get_text("A5"), *"1");
    assert_eq!(model._get_text("A6"), *"#ERROR!");
    assert_eq!(model._get_text("A7"), *"#ERROR!");

    assert_eq!(model._get_text("A8"), *"1");
    assert_eq!(model._get_text("A9"), *"#REF!");
}

#[test]
fn sheet() {
    let mut model = new_empty_model();
    model.add_sheet("Sheet2").unwrap();
    model._set("Sheet2!A1", "Sheet1");
    model._set("A1", "=SHEET(Sheet2!A1)");
    model._set("A2", "=SHEET(\"Sheet2\")");
    model._set("A3", "=SHEET()");
    model._set("A4", "=SHEET(\"Nope\")");
    model._set("A5", "=SHEET(Sheet2!A1:B2)");

    model.evaluate();

    assert_eq!(model._get_text("A1"), *"2");
    assert_eq!(model._get_text("A2"), *"2");
    assert_eq!(model._get_text("A3"), *"1");
    assert_eq!(model._get_text("A4"), *"#N/A");
    assert_eq!(model._get_text("A5"), *"2");
}

#[test]
fn sheets_reference() {
    let mut model = new_empty_model();
    model.add_sheet("Sheet2").unwrap();
    model._set("A1", "=SHEETS(Sheet2!A1)");
    model._set("A2", "=SHEETS(Sheet2!A1:B2)");
    model._set("A3", "=SHEETS(1)");
    model._set("A4", "=SHEETS(#REF!)");
    model._set("A5", "=SHEETS(\"x\")");
    model._set("A6", "=SHEETS(TRUE)");
    model._set("A7", "=SHEETS()");

    model.evaluate();

    assert_eq!(model._get_text("A1"), *"1");
    assert_eq!(model._get_text("A2"), *"1");
    assert_eq!(model._get_text("A3"), *"#REF!");
    assert_eq!(model._get_text("A4"), *"#REF!");
    assert_eq!(model._get_text("A5"), *"#REF!");
    assert_eq!(model._get_text("A6"), *"#REF!");
    assert_eq!(model._get_text("A7"), *"2");
}

#[test]
fn sheets_defined_name_and_table() {
    let mut seed = new_empty_model();
    seed.add_sheet("Sheet2").unwrap();
    seed.workbook.tables.insert(
        "Table1".to_string(),
        Table {
            name: "Table1".to_string(),
            display_name: "Table1".to_string(),
            sheet_name: "Sheet2".to_string(),
            reference: "A1:B2".to_string(),
            totals_row_count: 0,
            header_row_count: 1,
            header_row_dxf_id: None,
            data_dxf_id: None,
            totals_row_dxf_id: None,
            columns: vec![],
            style_info: TableStyleInfo::default(),
            has_filters: false,
        },
    );
    let mut model = Model::from_workbook(seed.workbook, "en").unwrap();
    model
        .new_defined_name("MyName", None, "Sheet2!$A$1")
        .unwrap();
    model
        .new_defined_name("MyRange", None, "Sheet1!$A$1:$B$2")
        .unwrap();
    model._set("A1", "=SHEETS(MyName)");
    model._set("A2", "=SHEETS(Table1)");
    model._set("A3", "=SHEETS(MyRange)");

    model.evaluate();

    assert_eq!(model._get_text("A1"), *"1");
    assert_eq!(model._get_text("A2"), *"1");
    assert_eq!(model._get_text("A3"), *"1");
}

#[test]
fn hidden_sheets_are_counted() {
    let mut model = new_empty_model();
    model.add_sheet("Sheet2").unwrap();
    model.add_sheet("Sheet3").unwrap();
    model.set_sheet_state(1, SheetState::Hidden).unwrap();
    model.set_sheet_state(2, SheetState::VeryHidden).unwrap();
    model._set("A1", "=SHEETS()");
    model._set("A2", "=SHEET(Sheet2!A1)");
    model._set("A3", "=SHEET(Sheet3!A1)");
    model._set("A4", "=SHEETS(Sheet2!A1)");
    model._set("A5", "=SHEETS(Sheet3!A1)");

    model.evaluate();

    assert_eq!(model._get_text("A1"), *"3");
    assert_eq!(model._get_text("A2"), *"2");
    assert_eq!(model._get_text("A3"), *"3");
    assert_eq!(model._get_text("A4"), *"1");
    assert_eq!(model._get_text("A5"), *"1");
}

#[test]
fn info_timezone() {
    let mut model = new_empty_model();
    model._set("A1", "=INFO(\"timezone\")");

    model.evaluate();

    assert_eq!(model._get_text("A1"), *"UTC");

    model.set_timezone("America/Panama").unwrap();

    model.evaluate();

    assert_eq!(model._get_text("A1"), *"America/Panama");
}

#[test]
fn info_timezones() {
    let mut model = new_empty_model();
    model._set("A1", "=INFO(\"timezones\")");
    model._set("B1", "=COUNTA(A:A)");

    model.evaluate();

    assert_ne!(model._get_text("A1"), *"");
    let timezones = model._get_text("B1").parse::<i32>().unwrap();
    assert!(timezones > 400);
}

#[test]
fn cell_filename() {
    // Default workbook name is model
    let mut model = new_empty_model();

    model._set("A1", "=CELL(\"filename\")");

    model.evaluate();

    assert_eq!(model._get_text("A1"), *"[model.xlsx]Sheet1");

    model.workbook.name = "Expenses".to_string();
    model.rename_sheet("Sheet1", "2026").unwrap();

    model.evaluate();

    assert_eq!(model._get_text("A1"), *"[Expenses.xlsx]2026");
}

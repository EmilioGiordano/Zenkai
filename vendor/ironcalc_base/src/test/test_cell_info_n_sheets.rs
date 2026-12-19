#![allow(clippy::unwrap_used)]

use crate::calc_result::Range;
use crate::expressions::parser::static_analysis::add_implicit_intersection;
use crate::expressions::parser::stringify::to_english_string;
use crate::expressions::types::{CellReferenceIndex, CellReferenceRC};
use crate::model::ParsedDefinedName;
use crate::types::{Alignment, HorizontalAlignment, SheetState, Table, TableStyleInfo};
use crate::{test::util::new_empty_model, Model};

// Stores `formula` the way both xlsx importers do: parsed, then given the automatic
// implicit intersections that Excel leaves out of the file.
fn set_as_imported(model: &mut Model<'_>, cell: &str, formula: &str) {
    let reference = model._parse_reference(cell);
    let context = CellReferenceRC {
        sheet: model.workbook.worksheets[reference.sheet as usize].get_name(),
        row: reference.row,
        column: reference.column,
    };
    let mut node = model.parser.parse(formula, &context);
    add_implicit_intersection(&mut node, true);
    model._set(cell, &format!("={}", to_english_string(&node, &context)));
}

fn setup_model_with_prefix(row: i32, text: &str, halign: HorizontalAlignment) -> Model<'_> {
    let mut model = new_empty_model();
    model.set_user_input(0, row, 1, text.to_string()).unwrap();
    let style_base = model.get_style_for_cell(0, row, 1).unwrap();
    let mut style = style_base;
    style.alignment = Some(Alignment {
        horizontal: halign,
        ..Default::default()
    });
    model.set_cell_style(0, row, 1, &style).unwrap();
    // Use a different cell for the CELL formula to preserve the original cell value
    model._set(&format!("B{}", row), &format!("=CELL(\"prefix\", A{row})"));
    model.evaluate();
    model
}

#[test]
fn cell_prefix_left_alignment() {
    let model = setup_model_with_prefix(1, "Hello", HorizontalAlignment::Left);
    assert_eq!(model._get_text("B1"), *"'");
}

#[test]
fn cell_prefix_right_alignment() {
    let model = setup_model_with_prefix(1, "Hello", HorizontalAlignment::Right);
    assert_eq!(model._get_text("B1"), *"\"");
}

#[test]
fn cell_prefix_center_alignment() {
    let model = setup_model_with_prefix(1, "Hello", HorizontalAlignment::Center);
    assert_eq!(model._get_text("B1"), *"^");
}

#[test]
fn cell_prefix_fill_alignment() {
    let model = setup_model_with_prefix(1, "Hello", HorizontalAlignment::Fill);
    assert_eq!(model._get_text("B1"), *"\\");
}

#[test]
fn cell_prefix_general_with_text() {
    let model = setup_model_with_prefix(1, "Hello", HorizontalAlignment::General);
    assert_eq!(model._get_text("B1"), *"'");
}

#[test]
fn cell_prefix_general_with_number() {
    let model = setup_model_with_prefix(1, "42", HorizontalAlignment::General);
    assert_eq!(model._get_text("B1"), *"");
}

#[test]
fn cell_prefix_empty_cell() {
    let mut model = new_empty_model();
    model._set("B1", "=CELL(\"prefix\", A1)");
    model.evaluate();
    assert_eq!(model._get_text("B1"), *"");
}

#[test]
fn cell_prefix_unstyled_text() {
    let mut model = new_empty_model();
    model.set_user_input(0, 1, 1, "Hello".to_string()).unwrap();
    model._set("B1", "=CELL(\"prefix\", A1)");
    model.evaluate();
    assert_eq!(model._get_text("B1"), *"'");
}

#[test]
fn cell_prefix_number_with_explicit_alignment() {
    let model_right = setup_model_with_prefix(1, "42", HorizontalAlignment::Right);
    assert_eq!(model_right._get_text("B1"), *"");

    let model_left = setup_model_with_prefix(1, "42", HorizontalAlignment::Left);
    assert_eq!(model_left._get_text("B1"), *"");
}

#[test]
fn cell_prefix_empty_cell_with_explicit_alignment() {
    let mut model = new_empty_model();
    let mut style = model.get_style_for_cell(0, 1, 1).unwrap();
    style.alignment = Some(Alignment {
        horizontal: HorizontalAlignment::Left,
        ..Default::default()
    });
    model.set_cell_style(0, 1, 1, &style).unwrap();
    model._set("B1", "=CELL(\"prefix\", A1)");
    model.evaluate();
    assert_eq!(model._get_text("B1"), *"");
}

#[test]
fn cell_prefix_other_alignments_with_text() {
    let justify = setup_model_with_prefix(1, "Hello", HorizontalAlignment::Justify);
    assert_eq!(justify._get_text("B1"), *"");

    let distributed = setup_model_with_prefix(1, "Hello", HorizontalAlignment::Distributed);
    assert_eq!(distributed._get_text("B1"), *"");

    let center_cont =
        setup_model_with_prefix(1, "Hello", HorizontalAlignment::CenterContinuous);
    assert_eq!(center_cont._get_text("B1"), *"");
}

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
fn imported_reference_arguments() {
    let mut model = new_empty_model();
    model.add_sheet("Sheet2").unwrap();
    model._set("A1", "Sheet2");
    set_as_imported(&mut model, "B1", "SHEETS(Sheet2!A1:B2)");
    set_as_imported(&mut model, "B2", "SHEET(Sheet2!A1:B2)");
    set_as_imported(&mut model, "B3", "SHEET(CELL(\"contents\",A1))");
    set_as_imported(&mut model, "B4", "SHEET(INDEX(Sheet2!A1:A5,2))");
    set_as_imported(&mut model, "B5", "SHEETS(INDEX(Sheet2!A1:A5,2))");

    model.evaluate();

    assert_eq!(model._get_formula("B1"), *"=SHEETS(Sheet2!A1:B2)");
    assert_eq!(model._get_formula("B2"), *"=SHEET(Sheet2!A1:B2)");
    assert_eq!(model._get_text("B1"), *"1");
    assert_eq!(model._get_text("B2"), *"2");
    assert_eq!(model._get_text("B3"), *"2");
    assert_eq!(model._get_text("B4"), *"2");
    assert_eq!(model._get_text("B5"), *"1");
}

#[test]
fn explicit_intersection_argument() {
    let mut model = new_empty_model();
    model.add_sheet("Sheet2").unwrap();
    model._set("A1", "Sheet2");
    model._set("B1", "=SHEET(@CELL(\"contents\",A1))");
    model._set("B2", "=SHEET(@Sheet2!B1:B5)");
    model._set("B3", "=SHEETS(@Sheet2!B1:B5)");
    model._set("B4", "=SHEETS(@CELL(\"contents\",A1))");
    model._set("B5", "=SHEET(@INDEX(Sheet2!A1:A5,2))");

    model.evaluate();

    assert_eq!(model._get_text("B1"), *"2");
    assert_eq!(model._get_text("B2"), *"2");
    assert_eq!(model._get_text("B3"), *"1");
    assert_eq!(model._get_text("B4"), *"#REF!");
    assert_eq!(model._get_text("B5"), *"2");
}

#[test]
fn sheets_over_a_range_is_not_a_dynamic_array() {
    let mut model = new_empty_model();
    model.add_sheet("Sheet2").unwrap();
    model._set("A1", "=SHEETS(Sheet2!A1:B2)");
    model._set("A2", "=SHEET(Sheet2!A1:B2)");

    model.evaluate();

    assert!(model._get_cell("A1").dynamic_range().is_none());
    assert!(model._get_cell("A2").dynamic_range().is_none());
    assert_eq!(model._get_text("A1"), *"1");
    assert_eq!(model._get_text("A2"), *"2");
}

// The parser has no 3-D references, so the span is injected as an already parsed name.
#[test]
fn sheets_counts_every_sheet_a_span_covers() {
    let mut model = new_empty_model();
    model.add_sheet("Sheet2").unwrap();
    model.add_sheet("Sheet3").unwrap();
    model
        .new_defined_name("Span", None, "Sheet1!$A$1:$B$2")
        .unwrap();
    model
        .new_defined_name("BackwardSpan", None, "Sheet1!$A$1:$B$2")
        .unwrap();
    model._set("A1", "=SHEETS(Span)");
    model._set("A2", "=SHEETS(BackwardSpan)");
    model._set("A3", "=SHEETS(CHOOSE(1,Span))");
    let at = |sheet| CellReferenceIndex {
        sheet,
        row: 1,
        column: 1,
    };
    model.parsed_defined_names.insert(
        (None, "span".to_string()),
        ParsedDefinedName::RangeReference(Range {
            left: at(0),
            right: at(2),
        }),
    );
    model.parsed_defined_names.insert(
        (None, "backwardspan".to_string()),
        ParsedDefinedName::RangeReference(Range {
            left: at(2),
            right: at(1),
        }),
    );

    model.evaluate();

    assert_eq!(model._get_text("A1"), *"3");
    assert_eq!(model._get_text("A2"), *"2");
    assert_eq!(model._get_text("A3"), *"3");
}

#[test]
fn reference_functions_as_argument() {
    let cases = [
        ("SHEET(OFFSET(Sheet2!A1,1,1))", "2"),
        ("SHEETS(OFFSET(Sheet2!A1,1,1,2,2))", "1"),
        ("SHEET(INDIRECT(\"Sheet2!B2\"))", "2"),
        ("SHEETS(INDIRECT(\"Sheet2!A1:B2\"))", "1"),
        ("SHEET(CHOOSE(2,A1,Sheet2!A1:B2))", "2"),
        ("SHEETS(CHOOSE(1,Sheet2!A1:B2))", "1"),
    ];
    let mut model = new_empty_model();
    model.add_sheet("Sheet2").unwrap();
    model._set("A1", "Sheet1");
    for (row, (formula, _)) in cases.iter().enumerate() {
        model._set(&format!("B{}", row + 1), &format!("={formula}"));
        set_as_imported(&mut model, &format!("C{}", row + 1), formula);
    }

    model.evaluate();

    for (row, (formula, expected)) in cases.iter().enumerate() {
        for column in ["B", "C"] {
            let cell = format!("{column}{}", row + 1);
            assert_eq!(model._get_text(&cell), *expected, "{cell}: {formula}");
        }
    }
}

#[test]
fn imported_intersection_over_a_value_is_that_value() {
    let mut model = new_empty_model();
    model._set("A2", "x");
    model._set("C1", "2");
    // An index read from a cell may be 0, a whole column, so the import adds `@` over INDEX.
    set_as_imported(&mut model, "B1", "CHOOSE(1,INDEX(A1:A5,C1))");

    model.evaluate();

    assert_eq!(model._get_text("B1"), *"x");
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

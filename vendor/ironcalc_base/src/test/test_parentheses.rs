#![allow(clippy::unwrap_used)]

use crate::expressions::types::{Area, CellReferenceIndex};
use crate::test::util::new_empty_model;

// Excel keeps every pair of parentheses a formula is written with, needed or not.
#[test]
fn typed_parentheses_read_back_and_evaluate_as_without_them() {
    let mut model = new_empty_model();
    model._set("A1", "3");
    model._set("A2", "4");
    model._set("A3", "5");
    let cases = [
        ("=(A1*2)+1", "7"),
        ("=((1+2))*3", "9"),
        ("=-(1+2)", "-3"),
        ("=(A1)", "3"),
        ("=SUM((A1:A3))", "12"),
        ("=(2)^(3)", "8"),
        ("=1+(3+5)", "9"),
        ("=(1-3)-(3+5)", "-10"),
        ("=(A1>2)+1", "2"),
        ("=(\"a\")&(\"b\")", "ab"),
    ];
    for (index, (formula, _)) in cases.iter().enumerate() {
        model._set(&format!("C{}", index + 1), formula);
    }
    model.evaluate();
    for (index, (formula, value)) in cases.iter().enumerate() {
        let cell = format!("C{}", index + 1);
        assert_eq!(model._get_formula(&cell), *formula);
        assert_eq!(model._get_text(&cell), *value, "{formula}");
    }
}

#[test]
fn formulas_without_parentheses_read_back_unchanged() {
    let mut model = new_empty_model();
    for formula in ["=A1*2+1", "=-A1", "=SUM(A1:A3)", "=A1^2", "=(A1+1)*2"] {
        model._set("C1", formula);
        assert_eq!(model._get_formula("C1"), formula);
    }
}

#[test]
fn a_parenthesized_range_stays_a_range() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("A2", "2");
    model._set("B1", "=(A1:A2)");
    model._set("B3", "=ROWS((A1:A2))");
    model._set("B4", "=ISREF((A1))");
    model._set("B5", "=ROW((A2))");
    model._set("B6", "=SUM((A1:A2),(A1))");
    model.evaluate();
    assert_eq!(model._get_formula("B1"), "=(A1:A2)");
    assert_eq!(model._get_text("B1"), "1");
    assert_eq!(model._get_text("B2"), "2");
    assert_eq!(model._get_text("B3"), "2");
    assert_eq!(model._get_text("B4"), "TRUE");
    assert_eq!(model._get_text("B5"), "2");
    assert_eq!(model._get_text("B6"), "4");
}

// A value read through a reference stays a reference inside parentheses, as in Excel:
// SUM and COUNT skip the TRUE they find in a cell.
#[test]
fn a_parenthesized_reference_is_still_read_as_a_reference() {
    let mut model = new_empty_model();
    model._set("A1", "TRUE");
    model._set("A2", "2");
    model._set("B1", "=SUM((A1),A2)");
    model._set("B2", "=COUNT((A1),A2)");
    model._set("B3", "=SUM(A1,A2)");
    model.evaluate();
    assert_eq!(model._get_text("B1"), "2");
    assert_eq!(model._get_text("B2"), "1");
    assert_eq!(model._get_text("B3"), "2");
}

#[test]
fn let_variables_resolve_inside_parentheses() {
    let mut model = new_empty_model();
    model._set("A1", "=LET(x,2,(x+1)*x)");
    model.evaluate();
    assert_eq!(model._get_formula("A1"), "=LET(x,2,(x+1)*x)");
    assert_eq!(model._get_text("A1"), "6");
}

#[test]
fn inserted_rows_shift_references_and_keep_the_parentheses() {
    let mut model = new_empty_model();
    model._set("A3", "5");
    model._set("B1", "=(A3*2)+1");
    model.evaluate();
    model.insert_rows(0, 2, 1).unwrap();
    model.evaluate();
    assert_eq!(model._get_formula("B1"), "=(A4*2)+1");
    assert_eq!(model._get_text("B1"), "11");
}

#[test]
fn a_filled_formula_keeps_the_parentheses() {
    let mut model = new_empty_model();
    model._set("A1", "=(B1*2)+1");
    model.evaluate();
    assert_eq!(model.extend_to(0, 1, 1, 3, 1).unwrap(), "=(B3*2)+1");
}

// Excel refuses parentheses inside an array constant and around a LAMBDA parameter, while
// parentheses around a whole array constant are an ordinary expression.
#[test]
fn parentheses_where_excel_refuses_them_are_parse_errors() {
    let mut model = new_empty_model();
    model._set("A1", "={(1),2}");
    model._set("A2", "=LAMBDA((x),x)(2)");
    model._set("A3", "=SUM(({1,2}))");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "#ERROR!");
    assert_eq!(model._get_formula("A1"), "={(1),2}");
    assert_eq!(model._get_text("A2"), "#ERROR!");
    assert_eq!(model._get_formula("A3"), "=SUM(({1,2}))");
    assert_eq!(model._get_text("A3"), "3");
    assert!(model
        .new_defined_name("double", None, "=(LAMBDA(x,x*2))")
        .is_err());
}

#[test]
fn a_renamed_sheet_is_renamed_inside_parentheses() {
    let mut model = new_empty_model();
    model.add_sheet("Data").unwrap();
    model._set("A1", "=(Data!A1*2)+1");
    model.rename_sheet("Data", "Input").unwrap();
    assert_eq!(model._get_formula("A1"), "=(Input!A1*2)+1");
}

#[test]
fn a_renamed_defined_name_is_renamed_inside_parentheses() {
    let mut model = new_empty_model();
    model._set("A1", "4");
    model.new_defined_name("rate", None, "Sheet1!$A$1").unwrap();
    model._set("B1", "=(rate*2)+1");
    model
        .update_defined_name("rate", None, "price", None, "Sheet1!$A$1")
        .unwrap();
    model.evaluate();
    assert_eq!(model._get_formula("B1"), "=(price*2)+1");
    assert_eq!(model._get_text("B1"), "9");
}

#[test]
fn a_moved_formula_keeps_the_parentheses() {
    let mut model = new_empty_model();
    let source = CellReferenceIndex {
        sheet: 0,
        row: 1,
        column: 1,
    };
    let target = CellReferenceIndex {
        sheet: 0,
        row: 10,
        column: 10,
    };
    let area = Area {
        sheet: 0,
        row: 1,
        column: 1,
        width: 2,
        height: 2,
    };
    let moved = model
        .move_cell_value_to_area("=(A2*2)+(-B1)", &source, &target, &area)
        .unwrap();
    assert_eq!(moved, "=(J11*2)+(-K10)");
}

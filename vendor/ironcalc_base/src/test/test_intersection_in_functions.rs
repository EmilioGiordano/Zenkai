#![allow(clippy::unwrap_used)]

use crate::{model::Model, test::util::new_empty_model};

// As Excel 2021 shows them. Data has 1 to 30 by rows in A1:C10.
fn model_with_cells() -> Model<'static> {
    let mut model = new_empty_model();
    model.add_sheet("Data").unwrap();
    for row in 0..10 {
        for (column, name) in ["A", "B", "C"].iter().enumerate() {
            let value = row * 3 + column + 1;
            model._set(&format!("Data!{name}{}", row + 1), &value.to_string());
        }
    }
    for (cell, input) in [("A1", "1"), ("A2", "2"), ("A3", "3"), ("B1", "=1+1")] {
        model._set(cell, input);
    }
    for (name, formula) in [
        ("five", "=5"),
        ("bad", "=1/0"),
        ("cell", "=Sheet1!$B$1"),
        ("cells", "=Sheet1!$A$1:$A$3"),
    ] {
        model.new_defined_name(name, None, formula).unwrap();
    }
    model
}

fn check(cases: &[(&str, &str, &str)]) {
    for (cell, formula, expected) in cases {
        let mut model = model_with_cells();
        model._set(cell, formula);
        model.evaluate();
        assert_eq!(model._get_text(cell), *expected, "{cell} {formula}");
    }
}

#[test]
fn an_at_takes_one_value_of_an_array() {
    check(&[
        ("E2", "=CHOOSE(1,@INDEX({1,2;3,4},0,1))", "1"),
        ("E2", "=SUM(CHOOSE(1,@{1,2,3}))", "1"),
        ("E2", "=SUM(IF(TRUE,@{1,2,3}))", "1"),
        ("E2", "=SUM(@{1,2,3})", "1"),
        ("E2", "=ROWS(@{1;2;3})", "1"),
    ]);
}

#[test]
fn an_at_takes_one_cell_of_a_range() {
    check(&[
        ("E2", "=SUM(CHOOSE(1,@A1:A3))", "2"),
        ("E9", "=SUM(CHOOSE(1,@A1:A3))", "#VALUE!"),
        ("E2", "=SUM(CHOOSE(1,@cells))", "2"),
        ("E2", "=SUM(IF(TRUE,@A1:A3))", "2"),
        ("E9", "=SUM(IF(TRUE,@A1:A3))", "#VALUE!"),
        ("E2", "=ROWS(@A1:A3)", "1"),
        ("E9", "=ROWS(@A1:A3)", "#VALUE!"),
        ("E2", "=SUM(INDEX(@A1:A3,1))", "2"),
        ("E9", "=SUM(INDEX(@A1:A3,1))", "#VALUE!"),
        ("E2", "=@Data!A1:A10", "4"),
        ("E2", "=@Data!A1:C10", "#VALUE!"),
        ("E40", "=@Data!A1:C10", "#VALUE!"),
        ("E2", "=@A1:C3", "#VALUE!"),
        ("E40", "=@A1:C3", "#VALUE!"),
    ]);
}

#[test]
fn a_subtotal_takes_the_cell_an_at_leaves_and_no_other_value() {
    check(&[
        ("E2", "=SUBTOTAL(9,@A1:A3)", "2"),
        ("E2", "=SUBTOTAL(9,@INDEX(A1:A3,0))", "2"),
        ("E2", "=SUBTOTAL(9,@cells)", "2"),
        ("E2", "=SUBTOTAL(9,@SUM(A1:A2))", "#VALUE!"),
        ("E2", "=SUBTOTAL(9,@LET(x,A1,x))", "1"),
        ("E2", "=SUBTOTAL(9,A1:A3)", "6"),
        ("E2", "=SUBTOTAL(2,@A1:A3)", "1"),
        ("E9", "=SUBTOTAL(2,@A1:A3)", "#VALUE!"),
        ("E2", "=SUBTOTAL(3,@A1:A3)", "1"),
        ("E9", "=SUBTOTAL(3,@A1:A3)", "#VALUE!"),
        ("E2", "=SUBTOTAL(2,@SUM(A1:A2))", "#VALUE!"),
        ("E2", "=SUBTOTAL(3,@SUM(A1:A2))", "#VALUE!"),
    ]);
}

#[test]
fn formulatext_gives_the_errors_of_excel() {
    check(&[
        ("E2", "=FORMULATEXT(five)", "#VALUE!"),
        ("E2", "=FORMULATEXT(bad)", "#DIV/0!"),
        ("E2", "=FORMULATEXT(cell)", "=1+1"),
        ("E2", "=FORMULATEXT(IF(TRUE,B1))", "=1+1"),
        ("E2", "=FORMULATEXT(CHOOSE(1,B1))", "=1+1"),
        ("E2", "=FORMULATEXT(IF(TRUE,5))", "#VALUE!"),
    ]);
}

#[test]
fn functions_about_a_reference_read_the_cell_an_at_leaves() {
    check(&[
        ("E2", "=CELL(\"row\",@A1:A3)", "2"),
        ("E9", "=CELL(\"row\",@A1:A3)", "#VALUE!"),
        ("E2", "=ISFORMULA(@A1:A3)", "FALSE"),
        ("E9", "=ISFORMULA(@A1:A3)", "#VALUE!"),
        ("E2", "=ISREF(@A1:A3)", "TRUE"),
        ("E9", "=ISREF(@A1:A3)", "FALSE"),
    ]);
}

#[test]
fn let_gives_and_takes_the_cell_and_not_only_its_value() {
    check(&[
        ("E2", "=FORMULATEXT(LET(x,B1,x))", "=1+1"),
        ("E2", "=LET(x,B1,FORMULATEXT(x))", "=1+1"),
        ("E2", "=LET(x,B1,ISFORMULA(x))", "TRUE"),
    ]);
}

#[test]
fn index_takes_one_cell_or_one_value() {
    check(&[
        ("E2", "=INDEX(A1,1)", "1"),
        ("E2", "=INDEX(A1,2)", "#REF!"),
        ("E2", "=INDEX(A1,1,1)", "1"),
        ("E2", "=INDEX(A1,0)", "1"),
        ("E2", "=SHEET(INDEX(A1,1))", "1"),
        ("E2", "=INDEX(5,1)", "5"),
        ("E2", "=INDEX(IF(TRUE,A2),1)", "2"),
    ]);
}

// Not measured in Excel: what Zenkai gave before INDEX read its first argument as a reference.
#[test]
fn an_index_of_several_positions_still_feeds_another() {
    check(&[("E2", "=INDEX(INDEX(Data!A1:B5,{1,2},0),2)", "4")]);
}

#[test]
fn sheet_reads_the_reference_choose_gives() {
    check(&[("E2", "=SHEET(CHOOSE(1,INDEX(Data!A1:A5,2)))", "2")]);
}

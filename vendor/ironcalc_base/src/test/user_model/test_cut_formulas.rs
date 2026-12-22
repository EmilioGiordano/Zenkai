#![allow(clippy::unwrap_used, clippy::panic)]

use crate::cf_types::{CfRule, CfRuleInput};
use crate::expressions::types::Area;
use crate::test::user_model::util::new_empty_user_model;
use crate::types::{ArrayKind, Cell, Dxf};
use crate::{Recalculation, UserModel};

fn cut(
    model: &mut UserModel,
    from: (u32, (i32, i32), (i32, i32)),
    (sheet, row, column): (u32, i32, i32),
) {
    let (source_sheet, (first_row, first_column), (last_row, last_column)) = from;
    model.set_selected_sheet(source_sheet).unwrap();
    model.set_selected_cell(first_row, first_column).unwrap();
    model
        .set_selected_range(first_row, first_column, last_row, last_column)
        .unwrap();
    let copied = model.copy_to_clipboard().unwrap();
    model.set_selected_sheet(sheet).unwrap();
    model.set_selected_cell(row, column).unwrap();
    let range = (first_row, first_column, last_row, last_column);
    model
        .paste_from_clipboard(source_sheet, range, &copied.data, true)
        .unwrap();
}

fn content(model: &UserModel, sheet: u32, row: i32, column: i32) -> String {
    model.get_cell_content(sheet, row, column).unwrap()
}

fn shown(model: &UserModel, row: i32, column: i32) -> String {
    model.get_formatted_cell_value(0, row, column).unwrap()
}

// The numbers 1 to 9 in A1:A9.
fn model_with_numbers<'a>() -> UserModel<'a> {
    let mut model = new_empty_user_model();
    for row in 1..=9 {
        model.set_user_input(0, row, 1, &row.to_string()).unwrap();
    }
    model
}

// Formulas that read A1:A9, before and after it is cut to D11.
const READERS: [(&str, &str); 7] = [
    ("=SUM(LARGE(A1:A9,{1,2}))", "=SUM(LARGE(D11:D19,{1,2}))"),
    ("=SUM(A1:A2,{1;10})", "=SUM(D11:D12,{1;10})"),
    ("=2*50%+A1", "=2*50%+D11"),
    ("=2*-A2", "=2*-D12"),
    ("=IF(A1=1,\"a\"\"b\",FALSE)", "=IF(D11=1,\"a\"\"b\",FALSE)"),
    (
        "=LAMBDA(x,[y],IF(ISOMITTED(y),x,x+y))(A3)",
        "=LAMBDA(x,[y],IF(ISOMITTED(y),x,x+y))(D13)",
    ),
    ("=LET(a,A1,a*2)", "=LET(a,D11,a*2)"),
];

#[test]
fn a_cut_changes_only_the_references_of_the_formulas_that_read_it() {
    let mut model = model_with_numbers();
    for (row, (typed, _)) in (1..).zip(READERS) {
        model.set_user_input(0, row, 6, typed).unwrap();
    }
    let values =
        |model: &UserModel| -> Vec<String> { (1..=7).map(|row| shown(model, row, 6)).collect() };
    let read = values(&model);
    assert_eq!(read[1..4], ["14", "2", "-4"]);

    cut(&mut model, (0, (1, 1), (9, 1)), (0, 11, 4));
    let check = |model: &UserModel, moved: bool| {
        for (row, (typed, after)) in (1..).zip(READERS) {
            let expected = if moved { after } else { typed };
            assert_eq!(content(model, 0, row, 6), expected);
        }
        assert_eq!(values(model), read);
    };
    check(&model, true);
    model.undo().unwrap();
    check(&model, false);
    model.redo().unwrap();
    check(&model, true);
}

#[test]
fn a_cut_leaves_alone_the_formulas_that_do_not_read_it() {
    let mut model = model_with_numbers();
    let typed = [
        "=SUM(LARGE(A1:A9,{1,2}))",
        "=SUM({1,2;3,4})",
        "=SUM({-1.5,TRUE;\"a\"\"b\",3})",
        "=2*50%",
        "=2*-A1",
        "=SUM(A:A)+UNHEARDOF(A1)",
        "=A1+",
    ];
    for (row, typed) in (1..).zip(typed) {
        model.set_user_input(0, row, 6, typed).unwrap();
    }
    model.set_user_input(0, 1, 8, "1").unwrap();
    model.set_user_input(0, 1, 9, "=H1+1").unwrap();
    let cells = |model: &UserModel| -> Vec<Option<Cell>> {
        let worksheet = model.model.workbook.worksheet(0).unwrap();
        (1..=7).map(|row| worksheet.cell(row, 6).cloned()).collect()
    };
    let before = cells(&model);

    cut(&mut model, (0, (1, 8), (1, 8)), (0, 5, 8));

    assert!(cells(&model) == before);
    assert_eq!(content(&model, 0, 1, 9), "=H5+1");
    let step = model.undo_cells().unwrap();
    assert!(step.areas.iter().all(|area| area.column != 6));
    assert!(step
        .areas
        .iter()
        .any(|area| (area.row, area.column) == (1, 9)));
}

#[test]
fn a_cut_recalculates_only_what_reads_it() {
    let mut model = model_with_numbers();
    for (row, typed) in (1..).zip(["=SUM({1,2;3,4})", "=2*50%", "=2*-A1", "=H1+1"]) {
        model.set_user_input(0, row, 6, typed).unwrap();
    }
    model.set_user_input(0, 1, 8, "7").unwrap();

    cut(&mut model, (0, (1, 8), (1, 8)), (0, 5, 8));

    assert_eq!(
        model.get_model().last_recalculation(),
        Recalculation::Incremental
    );
    assert_eq!(content(&model, 0, 4, 6), "=H5+1");
    assert_eq!(shown(&model, 4, 6), "8");
}

#[test]
fn a_cut_keeps_formulas_in_a_locale_with_a_decimal_comma() {
    let mut model = UserModel::new_empty("model", "es", "UTC", "es").unwrap();
    for row in 1..=3 {
        model.set_user_input(0, row, 1, &row.to_string()).unwrap();
    }
    model
        .set_user_input(0, 1, 6, "=SUMA(A1:A3;{1;2,5})*50%")
        .unwrap();
    model
        .set_user_input(0, 2, 6, "=SI(VERDADERO;SUMA({1;2\\3;4};1,5);0)")
        .unwrap();
    let untouched = content(&model, 0, 2, 6);
    assert_eq!(shown(&model, 1, 6), "4,75");
    assert_eq!(shown(&model, 2, 6), "11,5");

    cut(&mut model, (0, (1, 1), (3, 1)), (0, 1, 3));

    assert_eq!(content(&model, 0, 1, 6), "=SUMA(C1:C3;{1;2,5})*50%");
    assert_eq!(content(&model, 0, 2, 6), untouched);
    assert_eq!(shown(&model, 1, 6), "4,75");
    assert_eq!(shown(&model, 2, 6), "11,5");
}

#[test]
fn a_cut_keeps_the_array_formulas_that_read_it() {
    let mut model = model_with_numbers();
    model
        .set_user_array_formula(0, 1, 3, 2, 3, "=A1:A3*{1,2}")
        .unwrap();
    model.set_user_input(0, 5, 3, "=SEQUENCE(A2)").unwrap();
    let check = |model: &UserModel, array: &str, spilled: &str| {
        assert_eq!(content(model, 0, 1, 3), array);
        assert_eq!(content(model, 0, 5, 3), spilled);
        assert_eq!(shown(model, 3, 4), "6");
        assert_eq!(shown(model, 6, 3), "2");
        for (cell, kind, size) in [
            ("C1", ArrayKind::Cse, (2, 3)),
            ("C5", ArrayKind::Dynamic, (1, 2)),
        ] {
            let Cell::ArrayFormula(array) = model.model._get_cell(cell) else {
                panic!("{cell} should hold an array formula");
            };
            assert_eq!((&array.kind, array.r), (&kind, size), "{cell}");
        }
    };
    check(&model, "=A1:A3*{1,2}", "=SEQUENCE(A2)");

    cut(&mut model, (0, (1, 1), (3, 1)), (0, 1, 8));
    check(&model, "=H1:H3*{1,2}", "=SEQUENCE(H2)");
    model.undo().unwrap();
    check(&model, "=A1:A3*{1,2}", "=SEQUENCE(A2)");
    model.redo().unwrap();
    check(&model, "=H1:H3*{1,2}", "=SEQUENCE(H2)");
}

// A file can hold as a plain formula one that typing would make a dynamic array.
#[test]
fn a_cut_keeps_a_plain_formula_plain() {
    let mut model = model_with_numbers();
    // A plain formula holds one value, so the sequence it gives has one.
    model.set_user_input(0, 5, 1, "1").unwrap();
    model.set_user_input(0, 1, 3, "=SEQUENCE(A1)").unwrap();
    let formula = model.model._get_cell("C1").get_formula().unwrap();
    model
        .model
        .workbook
        .worksheet_mut(0)
        .unwrap()
        .set_cell_with_formula(5, 3, formula, 0)
        .unwrap();
    model.model.evaluate_indexed();

    cut(&mut model, (0, (5, 1), (5, 1)), (0, 5, 8));

    assert_eq!(content(&model, 0, 5, 3), "=SEQUENCE(H5)");
    assert!(matches!(
        model.model._get_cell("C5"),
        Cell::CellFormula { .. }
    ));
}

#[test]
fn a_cut_keeps_the_formulas_of_cells_formatted_as_text() {
    let mut model = model_with_numbers();
    model.set_user_input(0, 1, 3, "=A1*2").unwrap();
    model.set_user_input(0, 2, 3, "=2*50%").unwrap();
    let column = Area {
        sheet: 0,
        row: 1,
        column: 3,
        width: 1,
        height: 2,
    };
    model.update_range_style(&column, "num_fmt", "@").unwrap();

    cut(&mut model, (0, (1, 1), (1, 1)), (0, 1, 8));

    assert_eq!(content(&model, 0, 1, 3), "=H1*2");
    assert_eq!(content(&model, 0, 2, 3), "=2*50%");
    assert_eq!(shown(&model, 1, 3), "2");
    for row in 1..=2 {
        assert!(model.model.get_cell_formula(0, row, 3).unwrap().is_some());
        assert_eq!(model.get_cell_style(0, row, 3).unwrap().num_fmt, "@");
    }
}

// A3 lands on A4, outside the cut, reading A3, inside it: moved again it would read itself.
#[test]
fn a_cut_onto_part_of_itself_moves_each_reference_once() {
    let mut model = new_empty_user_model();
    for (row, typed) in [(1, "5"), (2, "=A1"), (3, "=A2")] {
        model.set_user_input(0, row, 1, typed).unwrap();
    }
    let column = |model: &UserModel| -> Vec<String> {
        (1..=4).map(|row| content(model, 0, row, 1)).collect()
    };

    cut(&mut model, (0, (1, 1), (3, 1)), (0, 2, 1));

    assert_eq!(column(&model), ["", "5", "=A2", "=A3"]);
    assert_eq!(shown(&model, 4, 1), "5");
    model.undo().unwrap();
    assert_eq!(column(&model), ["5", "=A1", "=A2", ""]);
    model.redo().unwrap();
    assert_eq!(column(&model), ["", "5", "=A2", "=A3"]);
}

// Deliberate: as in Excel, everything keeps reading the cells it read, wherever they are.
#[test]
fn a_cut_to_another_sheet_is_followed_by_formulas_and_names() {
    let mut model = new_empty_user_model();
    model.new_sheet().unwrap();
    model
        .new_defined_name("Price", None, "Sheet1!$A$1")
        .unwrap();
    for (sheet, column, typed) in [
        (0, 1, "7"),
        (0, 2, "=A1+C1"),
        (0, 3, "1"),
        (0, 4, "=A1*2"),
        (0, 5, "=Price"),
        (1, 1, "=Sheet1!A1"),
    ] {
        model.set_user_input(sheet, 1, column, typed).unwrap();
    }

    cut(&mut model, (0, (1, 1), (1, 2)), (1, 3, 3));

    let check = |model: &UserModel| {
        assert_eq!(content(model, 1, 3, 3), "7");
        assert_eq!(content(model, 1, 3, 4), "=C3+Sheet1!C1");
        assert_eq!(content(model, 1, 1, 1), "=Sheet2!C3");
        assert_eq!(content(model, 0, 1, 4), "=Sheet2!C3*2");
        assert_eq!(model.get_defined_name_list()[0].2, "Sheet2!$C$3");
        assert_eq!(model.get_formatted_cell_value(1, 3, 4).unwrap(), "8");
        assert_eq!(model.get_formatted_cell_value(1, 1, 1).unwrap(), "7");
        assert_eq!(shown(model, 1, 4), "14");
        assert_eq!(shown(model, 1, 5), "7");
    };
    check(&model);
    model.undo().unwrap();
    assert_eq!(content(&model, 0, 1, 2), "=A1+C1");
    assert_eq!(content(&model, 0, 1, 4), "=A1*2");
    assert_eq!(content(&model, 1, 1, 1), "=Sheet1!A1");
    assert_eq!(content(&model, 1, 3, 4), "");
    assert_eq!(model.get_defined_name_list()[0].2, "Sheet1!$A$1");
    assert_eq!(shown(&model, 1, 5), "7");
    model.redo().unwrap();
    check(&model);
}

#[test]
fn a_cut_to_the_same_cell_of_another_sheet_is_followed() {
    let mut model = model_with_numbers();
    model.new_sheet().unwrap();
    model.set_user_input(0, 1, 4, "=A2*2").unwrap();

    cut(&mut model, (0, (2, 1), (2, 1)), (1, 2, 1));

    assert_eq!(content(&model, 0, 1, 4), "=Sheet2!A2*2");
    assert_eq!(shown(&model, 1, 4), "4");
}

#[test]
fn a_cut_changes_a_conditional_format_only_when_its_formula_reads_it() {
    let mut model = model_with_numbers();
    model
        .add_conditional_formatting(
            0,
            "B1:B3",
            CfRuleInput::Formula {
                formula: "=SUM({1,2},$A1)>2*50%".to_string(),
                format: Dxf::default(),
                stop_if_true: false,
            },
        )
        .unwrap();
    model.set_user_input(0, 1, 8, "1").unwrap();
    let rule = |model: &UserModel| {
        let list = model.get_conditional_formatting_list(0).unwrap();
        let CfRule::Formula { formula, .. } = &list[0].cf_rule else {
            panic!("expected a formula rule");
        };
        formula.clone()
    };

    cut(&mut model, (0, (1, 8), (1, 8)), (0, 5, 8));
    assert_eq!(rule(&model), "=SUM({1,2},$A1)>2*50%");
    cut(&mut model, (0, (1, 1), (3, 1)), (0, 1, 4));
    assert_eq!(rule(&model), "=SUM({1,2},$D1)>2*50%");
    model.undo().unwrap();
    assert_eq!(rule(&model), "=SUM({1,2},$A1)>2*50%");
}

#[test]
fn a_cut_can_be_undone_after_the_history_is_read_back() {
    let mut model = model_with_numbers();
    model.set_user_input(0, 1, 6, "=SUM(A1:A9,{1,2})").unwrap();
    cut(&mut model, (0, (1, 1), (9, 1)), (0, 1, 3));

    let bytes = model.to_bytes_with_history().unwrap();
    let mut model = UserModel::from_bytes_with_history(&bytes, "en").unwrap();
    assert_eq!(content(&model, 0, 1, 6), "=SUM(C1:C9,{1,2})");
    model.undo().unwrap();
    assert_eq!(content(&model, 0, 1, 6), "=SUM(A1:A9,{1,2})");
    assert_eq!(shown(&model, 1, 6), "48");
    model.redo().unwrap();
    assert_eq!(content(&model, 0, 1, 6), "=SUM(C1:C9,{1,2})");
    assert_eq!(shown(&model, 1, 6), "48");
}

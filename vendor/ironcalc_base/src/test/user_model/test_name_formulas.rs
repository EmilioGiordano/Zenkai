#![allow(clippy::unwrap_used)]

use crate::test::user_model::util::new_empty_user_model;
use crate::{Recalculation, UserModel};

fn shown(model: &UserModel) -> Vec<String> {
    (1..=3)
        .map(|row| model.get_formatted_cell_value(0, row, 3).unwrap())
        .collect()
}

fn formula_of(model: &UserModel, name: &str) -> String {
    let names = &model.get_model().workbook.defined_names;
    let found = names.iter().find(|defined| defined.name == name).unwrap();
    found.formula.clone()
}

// A1 holds 10 and A2 holds 20; C1:C3 read the names.
fn with_names() -> UserModel<'static> {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "10").unwrap();
    model.set_user_input(0, 2, 1, "20").unwrap();
    model.new_defined_name("rate", None, "=0.5").unwrap();
    model
        .new_defined_name("total", None, "=SUM(Sheet1!$A$1:$A$2)*rate")
        .unwrap();
    for (row, formula) in (1..).zip(["=rate", "=total", "=total+rate"]) {
        model.set_user_input(0, row, 3, formula).unwrap();
    }
    model
}

#[test]
fn adding_editing_and_deleting_a_name_updates_the_cells() {
    let mut model = with_names();
    assert_eq!(shown(&model), ["0.5", "15", "15.5"]);

    model
        .update_defined_name("rate", None, "rate", None, "=2")
        .unwrap();
    assert_eq!(shown(&model), ["2", "60", "62"]);
    model.undo().unwrap();
    assert_eq!(shown(&model), ["0.5", "15", "15.5"]);
    model.redo().unwrap();
    assert_eq!(shown(&model), ["2", "60", "62"]);

    model.delete_defined_name("rate", None).unwrap();
    assert_eq!(shown(&model), ["#NAME?"; 3]);
    model.undo().unwrap();
    assert_eq!(shown(&model), ["2", "60", "62"]);
    assert_eq!(formula_of(&model, "rate"), "=2");
}

#[test]
fn renaming_a_name_renames_it_in_the_cells_and_in_the_names_that_read_it() {
    let mut model = with_names();
    let before = formula_of(&model, "total");
    model
        .update_defined_name("rate", None, "share", None, "=0.5")
        .unwrap();
    assert_eq!(shown(&model), ["0.5", "15", "15.5"]);
    assert_eq!(model.get_cell_content(0, 1, 3).unwrap(), "=share");
    assert_eq!(formula_of(&model, "total"), "=SUM(Sheet1!$A$1:$A$2)*share");
    model.undo().unwrap();
    assert_eq!(shown(&model), ["0.5", "15", "15.5"]);
    assert_eq!(formula_of(&model, "total"), before);
    model.redo().unwrap();
    assert_eq!(shown(&model), ["0.5", "15", "15.5"]);
}

// `lone` reads a name there is none of until `rate` takes it.
#[test]
fn undoing_a_rename_gives_back_the_text_of_every_other_name() {
    let mut model = with_names();
    model.new_defined_name("spaced", None, "=1").unwrap();
    model.new_defined_name("lone", None, "=share+1").unwrap();
    for defined in &mut model.model.workbook.defined_names {
        if defined.name == "spaced" {
            defined.formula = "rate  + 1".to_string();
        }
    }
    model.model.reset_parsed_structures();
    let texts = |model: &UserModel| -> Vec<(String, String)> {
        let names = model.get_model().workbook.defined_names.iter();
        names
            .map(|defined| (defined.name.clone(), defined.formula.clone()))
            .collect()
    };
    let before = texts(&model);
    model
        .update_defined_name("rate", None, "share", None, "=0.5")
        .unwrap();
    let renamed = texts(&model);
    assert_eq!(formula_of(&model, "spaced"), "share+1");
    model.undo().unwrap();
    assert_eq!(texts(&model), before);
    model.redo().unwrap();
    assert_eq!(texts(&model), renamed);
    model.undo().unwrap();
    assert_eq!(texts(&model), before);
}

// The name of the sheet hides the one of the workbook only there, and a name of the workbook
// never reads it.
#[test]
fn a_name_of_a_sheet_is_read_by_the_names_of_that_sheet() {
    let mut model = with_names();
    model.new_defined_name("rate", Some(0), "=3").unwrap();
    model.new_defined_name("own", Some(0), "=rate*10").unwrap();
    model.set_user_input(0, 4, 3, "=own").unwrap();
    assert_eq!(shown(&model), ["3", "15", "18"]);
    assert_eq!(model.get_formatted_cell_value(0, 4, 3).unwrap(), "30");
    model
        .update_defined_name("rate", None, "share", None, "=0.5")
        .unwrap();
    assert_eq!(formula_of(&model, "own"), "=rate*10");
    assert_eq!(shown(&model), ["3", "15", "18"]);
}

#[test]
fn undo_gives_a_decimal_back_in_a_language_that_writes_a_comma() {
    let mut model = UserModel::new_empty("model", "es", "UTC", "es").unwrap();
    model.new_defined_name("tasa", None, "=0,21").unwrap();
    model
        .new_defined_name("suma", None, "=SUMA(1;tasa)")
        .unwrap();
    model.set_user_input(0, 1, 3, "=SUMA(tasa;1)").unwrap();
    model.set_user_input(0, 2, 3, "=suma").unwrap();
    let cells = |model: &UserModel| shown(model)[..2].to_vec();
    assert_eq!(cells(&model), ["1,21", "1,21"]);
    model
        .update_defined_name("tasa", None, "parte", None, "=0,5")
        .unwrap();
    assert_eq!(cells(&model), ["1,5", "1,5"]);
    model.undo().unwrap();
    assert_eq!(cells(&model), ["1,21", "1,21"]);
    model.delete_defined_name("tasa", None).unwrap();
    model.undo().unwrap();
    assert_eq!(cells(&model), ["1,21", "1,21"]);
    assert_eq!(formula_of(&model, "tasa"), "=0.21");
}

#[test]
fn a_formula_follows_the_cells_a_cut_moves() {
    let mut model = with_names();
    let before = formula_of(&model, "total");
    model.set_selected_range(1, 1, 2, 1).unwrap();
    let copied = model.copy_to_clipboard().unwrap();
    model.set_selected_cell(5, 6).unwrap();
    model
        .paste_from_clipboard(0, copied.range, &copied.data, true)
        .unwrap();
    assert_eq!(formula_of(&model, "total"), "=SUM(Sheet1!$F$5:$F$6)*rate");
    assert_eq!(shown(&model), ["0.5", "15", "15.5"]);
    model.undo().unwrap();
    assert_eq!(formula_of(&model, "total"), before);
    assert_eq!(shown(&model), ["0.5", "15", "15.5"]);
}

#[test]
fn a_name_of_the_workbook_calls_the_lambda_of_the_workbook() {
    let mut model = new_empty_user_model();
    for (name, scope, formula) in [
        ("scale", None, "=LAMBDA(x,x*2)"),
        ("scale", Some(0), "=LAMBDA(x,x*3)"),
        ("of_book", None, "=scale(5)"),
        ("of_sheet", Some(0), "=scale(5)+of_book"),
    ] {
        model.new_defined_name(name, scope, formula).unwrap();
    }
    for (row, formula) in (1..).zip(["=scale(5)", "=of_book", "=of_sheet+scale(5)"]) {
        model.set_user_input(0, row, 3, formula).unwrap();
    }
    assert_eq!(shown(&model), ["15", "10", "40"]);
}

// The relative reference reads the row of each cell that uses the name, wherever A1 goes.
#[test]
fn a_cut_moves_the_absolute_references_of_a_name_that_has_a_relative_one_too() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "1").unwrap();
    model.set_user_input(0, 1, 4, "10").unwrap();
    model
        .new_defined_name("right", None, "=Sheet1!B1+Sheet1!$A$1")
        .unwrap();
    model.set_user_input(0, 1, 3, "=right").unwrap();
    let value = |model: &UserModel| model.get_formatted_cell_value(0, 1, 3).unwrap();
    assert_eq!(value(&model), "11");
    model.set_selected_range(1, 1, 1, 1).unwrap();
    let copied = model.copy_to_clipboard().unwrap();
    model.set_selected_cell(5, 6).unwrap();
    model
        .paste_from_clipboard(0, copied.range, &copied.data, true)
        .unwrap();
    let after = "=Sheet1!B1+Sheet1!$F$5";
    assert_eq!(formula_of(&model, "right"), after);
    assert_eq!(value(&model), "11");
    model.undo().unwrap();
    assert_eq!(formula_of(&model, "right"), "=Sheet1!B1+Sheet1!$A$1");
    assert_eq!(value(&model), "11");
    model.redo().unwrap();
    assert_eq!(formula_of(&model, "right"), after);
    assert_eq!(value(&model), "11");
}

#[test]
fn a_formula_that_does_not_tell_which_cells_it_reads_is_refused() {
    let mut model = new_empty_user_model();
    for formula in ["=A1*2", "=SUM($A$1:$A$2)", "=SUM(", "=Nowhere!$A$1+1", ""] {
        assert!(
            model.new_defined_name("name", None, formula).is_err(),
            "{formula}"
        );
    }
}

#[test]
fn functions_that_take_a_reference_find_the_one_a_name_gives() {
    let mut model = with_names();
    model.new_sheet().unwrap();
    model
        .new_defined_name("last", None, "=INDEX(Sheet2!$A:$A,4)")
        .unwrap();
    for (row, formula, value) in [
        (5, "=ROW(last)", "4"),
        (6, "=SHEET(last)", "2"),
        (7, "=SHEETS(last)", "1"),
        (8, "=ROWS(Sheet2!A1:last)", "4"),
    ] {
        model.set_user_input(0, row, 3, formula).unwrap();
        let shown = model.get_formatted_cell_value(0, row, 3).unwrap();
        assert_eq!(shown, value, "{formula}");
    }
}

// Excel saves `=total` as a dynamic array too, as a name may give several cells.
#[test]
fn a_typed_formula_over_a_name_that_gives_one_value_is_recalculated_alone() {
    let mut model = with_names();
    model
        .new_defined_name("both", None, "=Sheet1!$A$1:$A$2*rate")
        .unwrap();
    model.set_user_input(0, 1, 5, "=ROUND(total,0)*2").unwrap();
    model.set_user_input(0, 1, 1, "30").unwrap();
    assert_eq!(shown(&model), ["0.5", "25", "25.5"]);
    assert_eq!(model.get_formatted_cell_value(0, 1, 5).unwrap(), "50");
    assert_eq!(
        model.get_model().last_recalculation(),
        Recalculation::Incremental
    );

    model.set_user_input(0, 1, 7, "=both").unwrap();
    model.set_user_input(0, 2, 1, "40").unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 2, 7).unwrap(), "20");
    assert_eq!(model.get_model().last_recalculation(), Recalculation::Full);

    model
        .update_defined_name("total", None, "total", None, "=Sheet1!$A$1:$A$2*1")
        .unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 1, 5).unwrap(), "60");
    assert_eq!(model.get_formatted_cell_value(0, 2, 5).unwrap(), "80");
}

// In a cell, in the formula of another name and in the one the variable is called like.
#[test]
fn a_variable_called_like_a_name_hides_it() {
    let mut model = with_names();
    for (name, formula) in [
        ("counter", "=LET(counter,1,counter+1)"),
        ("other", "=LET(rate,rate*4,LAMBDA(total,total+rate)(1))"),
    ] {
        model.new_defined_name(name, None, formula).unwrap();
        assert_eq!(formula_of(&model, name), formula);
    }
    for (row, formula) in (1..).zip(["=LET(Rate,2,rate+1)", "=counter", "=other"]) {
        model.set_user_input(0, row, 3, formula).unwrap();
    }
    assert_eq!(shown(&model), ["3", "2", "3"]);
    model
        .update_defined_name("rate", None, "share", None, "=1")
        .unwrap();
    assert_eq!(shown(&model), ["3", "2", "5"]);
    assert_eq!(
        formula_of(&model, "other"),
        "=LET(rate,share*4,LAMBDA(total,total+rate)(1))"
    );
    model.undo().unwrap();
    assert_eq!(shown(&model), ["3", "2", "3"]);
}

#[test]
fn a_name_that_reads_itself_for_the_value_of_a_variable_gives_name() {
    let mut model = with_names();
    model
        .new_defined_name("again", None, "=LET(again,again+1,again)")
        .unwrap();
    model.set_user_input(0, 1, 3, "=again").unwrap();
    assert_eq!(shown(&model)[0], "#NAME?");
}

#[test]
fn a_variable_that_is_called_does_not_call_the_name_called_like_it() {
    let mut model = with_names();
    for (name, formula) in [
        ("twice", "=LET(twice,LAMBDA(x,x*2),twice(4))"),
        ("apply", "=LAMBDA(reader,reader(3))"),
        ("reader", "=apply(LAMBDA(x,x+1))"),
        // The call after the LET is the one of the name.
        ("after", "=LET(after,LAMBDA(x,x),after(1))+after(1)"),
    ] {
        model.new_defined_name(name, None, formula).unwrap();
    }
    for (row, formula) in (1..).zip(["=twice", "=reader", "=after"]) {
        model.set_user_input(0, row, 3, formula).unwrap();
    }
    assert_eq!(shown(&model), ["8", "4", "#NAME?"]);
}

#[test]
fn a_call_to_a_variable_ignores_case_as_the_name_it_hides_does() {
    let mut model = with_names();
    model
        .new_defined_name("Twice", None, "=LAMBDA(x,x*2)")
        .unwrap();
    for (row, formula) in (1..).zip([
        "=LET(Twice,LAMBDA(x,x*3),TWICE(1))",
        "=LAMBDA(twice,Twice(1))(LAMBDA(x,x*5))",
        "=TWICE(1)",
    ]) {
        model.set_user_input(0, row, 3, formula).unwrap();
    }
    assert_eq!(shown(&model), ["3", "5", "2"]);
}

// So a LAMBDA in a LET does not call itself, which would never end.
#[test]
fn the_value_of_a_variable_calls_the_name_the_variable_hides_after_it() {
    let mut model = with_names();
    model
        .new_defined_name("twice", None, "=LAMBDA(x,x*2)")
        .unwrap();
    for (row, formula) in (1..).zip([
        "=LET(twice,LAMBDA(x,twice(x)+1),twice(5))",
        "=LET(own,LAMBDA(x,own(x)),own(1))",
        "=LET(own,LAMBDA(x,x+1),LET(own,LAMBDA(x,own(x)*10),own(1)))",
    ]) {
        model.set_user_input(0, row, 3, formula).unwrap();
    }
    assert_eq!(shown(&model), ["11", "#NAME?", "20"]);
}

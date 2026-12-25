#![allow(clippy::unwrap_used)]

use crate::test::user_model::util::new_empty_user_model;
use crate::test::util::new_empty_model;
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

#[test]
fn a_rename_without_undo_renames_in_the_names_that_read_it_too() {
    let mut model = new_empty_model();
    model._set("A1", "10");
    model.new_defined_name("rate", None, "=0.5").unwrap();
    model
        .new_defined_name("total", None, "=Sheet1!$A$1*rate")
        .unwrap();
    model._set("B1", "=total+rate");
    model
        .update_defined_name("rate", None, "share", None, "=0.25")
        .unwrap();
    model.evaluate();
    assert_eq!(model._get_formula("B1"), "=total+share");
    assert_eq!(
        model.workbook.defined_names[1].formula,
        "=Sheet1!$A$1*share"
    );
    assert_eq!(model._get_text("B1"), "2.75");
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
        (8, "=ROWS(last:Sheet2!A1)", "4"),
    ] {
        model.set_user_input(0, row, 3, formula).unwrap();
        let shown = model.get_formatted_cell_value(0, row, 3).unwrap();
        assert_eq!(shown, value, "{formula}");
    }
}

// A name of cells is read as they are, whether it holds their address or a formula that gives it.
#[test]
fn every_function_that_takes_a_reference_takes_a_name_for_it() {
    let mut model = with_names();
    model.new_sheet().unwrap();
    for (name, formula) in [
        ("cell", "=Sheet1!$A$2"),
        ("picked", "=IF(Sheet1!$A$1>0,Sheet1!$A$2,0)"),
        ("chosen", "=INDEX(Sheet1!$A$1:$B$2,2,1)"),
        ("through", "=chosen"),
        ("column", "=OFFSET(Sheet1!$A$1,0,0,2,1)"),
    ] {
        model.new_defined_name(name, None, formula).unwrap();
    }
    model.set_user_input(0, 3, 1, "=cell+1").unwrap();
    model
        .new_defined_name("computed", None, "=INDEX(Sheet1!$A:$A,3)")
        .unwrap();
    let mut row = 1;
    let mut check = |formula: &str, value: &str| {
        row += 1;
        model.set_user_input(1, row, 5, formula).unwrap();
        let shown = model.get_formatted_cell_value(1, row, 5).unwrap();
        assert_eq!(shown, value, "{formula}");
    };
    for name in ["cell", "picked", "chosen", "through"] {
        for (formula, value) in [
            ("=ROW({})", "2"),
            ("=ROW(@{})", "2"),
            ("=COLUMN({})", "1"),
            ("=ROWS({})&COLUMNS({})", "11"),
            ("=OFFSET({},-1,0)", "10"),
            ("=CELL(\"row\",{})", "2"),
            ("=ISREF({})", "TRUE"),
            ("=AREAS({})", "1"),
            ("=ISFORMULA({})", "FALSE"),
            ("=SUBTOTAL(9,{})", "20"),
            ("=SUBTOTAL(2,{})+SUBTOTAL(3,{})", "2"),
            ("=SUMIF({},\">10\")", "20"),
            ("=SUMIF(Sheet1!A2,\">10\",{})", "20"),
            ("=SUM(SUMIF({},{10,20}))", "20"),
            ("=SUM({}:Sheet1!A1)", "30"),
        ] {
            check(&formula.replace("{}", name), value);
        }
    }
    for (formula, value) in [
        ("=SUM(ROW(column))", "3"),
        ("=ROWS(column)&COLUMNS(column)", "21"),
        ("=SUBTOTAL(9,column)", "30"),
        ("=SUMIF(column,\">10\")", "20"),
        ("=SUMIF(Sheet1!A1:A2,\">10\",column)", "20"),
        ("=ISREF(column)", "TRUE"),
        ("=ISREF(rate)", "FALSE"),
        ("=ROW(rate)", "#VALUE!"),
        ("=ISFORMULA(computed)", "TRUE"),
        ("=FORMULATEXT(computed)", "=cell+1"),
        ("=ROW(INDEX(Sheet1!A1:A5,3))", "3"),
        ("=LET(x,Sheet1!A4,ROW(x))", "4"),
    ] {
        check(formula, value);
    }
}

// The cell with a subtotal is left out of another one, and the one with an error is an area.
#[test]
fn a_function_that_takes_a_reference_gets_the_cell_of_a_name_and_not_its_value() {
    let mut model = with_names();
    model.set_user_input(0, 4, 1, "=SUBTOTAL(9,A1:A2)").unwrap();
    model.set_user_input(0, 5, 1, "=1/0").unwrap();
    for (name, formula) in [
        ("subtotalled", "=Sheet1!$A$4"),
        ("subtotalled_picked", "=INDEX(Sheet1!$A$1:$B$9,4,1)"),
        ("broken", "=Sheet1!$A$5"),
        ("broken_picked", "=INDEX(Sheet1!$A$1:$B$9,5,1)"),
    ] {
        model.new_defined_name(name, None, formula).unwrap();
    }
    for (row, (formula, value)) in (5..).zip([
        ("=SUBTOTAL(9,subtotalled)", "0"),
        ("=SUBTOTAL(9,subtotalled_picked)", "0"),
        ("=SUBTOTAL(2,subtotalled)", "0"),
        ("=SUBTOTAL(2,subtotalled_picked)", "0"),
        ("=SUBTOTAL(3,subtotalled)", "0"),
        ("=SUBTOTAL(3,subtotalled_picked)", "0"),
        ("=AREAS(broken)", "1"),
        ("=AREAS(broken_picked)", "1"),
    ]) {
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

#[test]
fn a_rename_that_a_variable_would_hide_is_refused() {
    type Write = fn(&mut UserModel);
    let captures: [Write; 4] = [
        |model| {
            let formula = "=LET(share,5,share+rate)";
            model.set_user_input(0, 1, 3, formula).unwrap();
        },
        |model| {
            let formula = "=LAMBDA(x,Share,SUM(x,rate))(1,2)";
            model.set_user_input(0, 1, 3, formula).unwrap();
        },
        |model| {
            let formula = "=LET(share,5,x,rate,share+x)";
            model.new_defined_name("later", None, formula).unwrap();
        },
        |model| {
            let formula = "=LAMBDA(share,share+rate)";
            model.new_defined_name("adds", None, formula).unwrap();
        },
    ];
    for (case, write) in captures.into_iter().enumerate() {
        let mut model = with_names();
        write(&mut model);
        let state = |model: &UserModel| {
            let workbook = &model.get_model().workbook;
            (
                shown(model),
                workbook.defined_names.clone(),
                workbook.worksheets[0].shared_formulas.clone(),
                model.undo_depth(),
            )
        };
        let before = state(&model);
        let renamed = model.update_defined_name("rate", None, "share", None, "=0.5");
        assert!(renamed.is_err(), "{case}");
        assert!(state(&model) == before, "{case}");
        model
            .update_defined_name("rate", None, "part", None, "=0.5")
            .unwrap();
    }
}

#[test]
fn a_rename_that_no_variable_hides_is_done() {
    let mut model = with_names();
    // A cell no longer holds the first one, and the other reads the name for the value.
    model
        .set_user_input(0, 1, 3, "=LET(share,5,share+rate)")
        .unwrap();
    model
        .set_user_input(0, 1, 3, "=LET(share,rate,share+1)")
        .unwrap();
    model
        .update_defined_name("rate", None, "share", None, "=0.5")
        .unwrap();
    assert_eq!(
        model.get_cell_content(0, 1, 3).unwrap(),
        "=LET(share,share,share+1)"
    );
    assert_eq!(shown(&model), ["1.5", "15", "15.5"]);
    model.undo().unwrap();
    model.undo().unwrap();
    assert_eq!(
        model.get_cell_content(0, 1, 3).unwrap(),
        "=LET(share,5,share+rate)"
    );
    assert_eq!(shown(&model)[0], "5.5");
}

// The second reads a name there is none of until `rate` takes it.
#[test]
fn undoing_a_rename_gives_back_every_formula_as_it_was() {
    let mut model = with_names();
    model.new_sheet().unwrap();
    let formulas = ["=RATE*2", "=share+1", "=LET(rate,2,rate+1)"];
    for sheet in [0, 1] {
        for (row, formula) in (1..).zip(formulas) {
            model.set_user_input(sheet, row, 3, formula).unwrap();
        }
    }
    let state = |model: &UserModel| {
        let cells = [0, 1].map(|sheet| {
            [1, 2, 3].map(|row| {
                (
                    model.get_cell_content(sheet, row, 3).unwrap(),
                    model.get_formatted_cell_value(sheet, row, 3).unwrap(),
                )
            })
        });
        let sheets = model.get_model().workbook.worksheets.iter();
        let stored: Vec<Vec<String>> = sheets.map(|sheet| sheet.shared_formulas.clone()).collect();
        (cells, stored)
    };
    let before = state(&model);
    model
        .update_defined_name("rate", None, "share", None, "=0.5")
        .unwrap();
    let renamed = state(&model);
    let values = [0, 1, 2].map(|row| renamed.0[1][row].1.clone());
    assert_eq!(values, ["1", "1.5", "3"]);
    for _ in 0..2 {
        model.undo().unwrap();
        assert!(state(&model) == before);
        model.redo().unwrap();
        assert!(state(&model) == renamed);
    }
}

#[test]
fn a_name_that_calls_a_lambda_that_calls_itself_follows_the_edits() {
    const DEPTH: usize = 150;
    let mut model = new_empty_user_model();
    model.model.lambda_use.limits.depth = DEPTH;
    model.set_user_input(0, 1, 1, "5").unwrap();
    model.set_user_input(0, 2, 1, "2").unwrap();
    for (name, formula) in [
        ("weight", "=Sheet1!$A$2*1"),
        ("weighted", "=LAMBDA(n,IF(n=0,0,n*weight+weighted(n-1)))"),
        ("total", "=SUM(weighted(Sheet1!$A$1))"),
        ("own", "=own+1"),
    ] {
        model.new_defined_name(name, None, formula).unwrap();
    }
    for (row, formula) in (1..).zip(["=total", "=SUM(weighted(A1))+weight", "=SUM(own)"]) {
        model.set_user_input(0, row, 3, formula).unwrap();
    }
    assert_eq!(shown(&model), ["30", "32", "#NAME?"]);
    let assert_step = |model: &UserModel, values: [&str; 3]| {
        let last = model.get_model().last_recalculation();
        assert_eq!(last, Recalculation::Incremental, "{values:?}");
        assert_eq!(shown(model), values);
        let mut full = UserModel::from_bytes(&model.to_bytes(), "en").unwrap();
        full.model.lambda_use.limits.depth = DEPTH;
        full.evaluate();
        assert_eq!(shown(&full), values);
    };
    for (row, input, values) in [
        (1, "4", ["20", "22", "#NAME?"]),
        (2, "3", ["30", "33", "#NAME?"]),
        (1, "-1", ["#NUM!", "#NUM!", "#NAME?"]),
    ] {
        model.set_user_input(0, row, 1, input).unwrap();
        assert_step(&model, values);
    }
    model.undo().unwrap();
    assert_step(&model, ["30", "33", "#NAME?"]);
}

// `pick` is read in each call, and what it gave in the one before is gone.
#[test]
fn a_name_that_gives_a_lambda_is_read_in_every_call() {
    let mut model = new_empty_model();
    for (name, formula) in [
        ("pick", "=IF(TRUE,LAMBDA(x,x+1),0)"),
        ("total", "=SUM(MAP({1,2,3},LAMBDA(y,SUM(MAP({1},pick)))))"),
    ] {
        model.new_defined_name(name, None, formula).unwrap();
    }
    model._set("A1", "=total");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "6");
}

// `kept` calls 40 deep, which does not fit inside the 50 of `deep`.
#[test]
fn a_name_refused_inside_a_recursion_is_read_again_outside_it() {
    let mut model = new_empty_model();
    model.lambda_use.limits.depth = 150;
    for (name, formula) in [
        ("down", "=LAMBDA(n,IF(n=0,1,down(n-1)))"),
        ("kept", "=SUM(down(40))"),
        ("deep", "=LAMBDA(n,IF(n=0,kept,deep(n-1)))"),
        ("total", "=IFERROR(deep(50),0)+kept"),
    ] {
        model.new_defined_name(name, None, formula).unwrap();
    }
    model._set("A1", "=deep(50)");
    model._set("A2", "=total");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "#NUM!");
    assert_eq!(model._get_text("A2"), "1");
}

// C1:C3 call `dbl`, itself, through another name and inside of a call.
fn with_a_lambda() -> UserModel<'static> {
    let mut model = new_empty_user_model();
    for (name, formula) in [
        ("dbl", "=LAMBDA(x,x*2)"),
        ("quad", "=LAMBDA(x,dbl(dbl(x)))"),
    ] {
        model.new_defined_name(name, None, formula).unwrap();
    }
    for (row, formula) in (1..).zip(["=dbl(1)+1", "=quad(1)", "=SUM(DBL(dbl(3)),1)"]) {
        model.set_user_input(0, row, 3, formula).unwrap();
    }
    assert_eq!(shown(&model), ["3", "4", "13"]);
    model
}

fn written(model: &UserModel) -> Vec<String> {
    (1..=3)
        .map(|row| model.get_cell_content(0, row, 3).unwrap())
        .collect()
}

#[test]
fn renaming_a_lambda_renames_it_where_it_is_called() {
    let mut model = with_a_lambda();
    model.new_sheet().unwrap();
    model.set_user_input(1, 1, 1, "=dbl(4)").unwrap();
    let before = written(&model);
    model
        .update_defined_name("dbl", None, "twice", None, "=LAMBDA(x,x*2)")
        .unwrap();
    let assert_renamed = |model: &UserModel| {
        assert_eq!(shown(model), ["3", "4", "13"]);
        assert_eq!(
            written(model),
            ["=twice(1)+1", "=quad(1)", "=SUM(twice(twice(3)),1)"]
        );
        assert_eq!(formula_of(model, "quad"), "=LAMBDA(x,twice(twice(x)))");
        assert_eq!(model.get_cell_content(1, 1, 1).unwrap(), "=twice(4)");
        assert_eq!(model.get_formatted_cell_value(1, 1, 1).unwrap(), "8");
    };
    assert_renamed(&model);
    model.undo().unwrap();
    assert_eq!(shown(&model), ["3", "4", "13"]);
    assert_eq!(written(&model), before);
    assert_eq!(formula_of(&model, "quad"), "=LAMBDA(x,dbl(dbl(x)))");
    model.redo().unwrap();
    assert_renamed(&model);
}

#[test]
fn renaming_a_lambda_that_calls_itself_renames_that_call() {
    let mut model = new_empty_user_model();
    let formula = "=LAMBDA(n,IF(n<2,1,n*factorial(n-1)))";
    model.new_defined_name("factorial", None, formula).unwrap();
    model.set_user_input(0, 1, 3, "=factorial(5)").unwrap();
    model
        .update_defined_name("factorial", None, "descending", None, formula)
        .unwrap();
    let renamed = "=LAMBDA(n,IF(n<2,1,n*descending(n-1)))";
    assert_eq!(formula_of(&model, "descending"), renamed);
    assert_eq!(shown(&model)[0], "120");
    model.undo().unwrap();
    assert_eq!(formula_of(&model, "factorial"), formula);
    assert_eq!(shown(&model)[0], "120");
    model.redo().unwrap();
    assert_eq!(formula_of(&model, "descending"), renamed);
    assert_eq!(shown(&model)[0], "120");
}

#[test]
fn renaming_a_lambda_leaves_the_calls_to_a_variable_called_like_it() {
    let mut model = with_a_lambda();
    for (row, formula) in (1..).zip([
        "=LET(dbl,LAMBDA(x,dbl(x)+1),dbl(5))",
        "=LAMBDA(dbl,dbl(1))(LAMBDA(x,x*5))",
        "=LET(dbl,LAMBDA(x,x*3),dbl(1))+dbl(1)",
    ]) {
        model.set_user_input(0, row, 3, formula).unwrap();
    }
    assert_eq!(shown(&model), ["11", "5", "5"]);
    model
        .update_defined_name("dbl", None, "twice", None, "=LAMBDA(x,x*2)")
        .unwrap();
    assert_eq!(shown(&model), ["11", "5", "5"]);
    assert_eq!(
        written(&model),
        [
            "=LET(dbl,LAMBDA(x,twice(x)+1),dbl(5))",
            "=LAMBDA(dbl,dbl(1))(LAMBDA(x,x*5))",
            "=LET(dbl,LAMBDA(x,x*3),dbl(1))+twice(1)",
        ]
    );
}

// A sheet calls its own name before the one of the workbook.
#[test]
fn renaming_a_lambda_renames_only_the_calls_that_reach_it() {
    for (scope, new_sheets) in [
        (None, ["=dbl(1)", "=twice(1)"]),
        (Some(0), ["=twice(1)", "=dbl(1)"]),
    ] {
        let mut model = with_a_lambda();
        model.delete_defined_name("quad", None).unwrap();
        model.new_sheet().unwrap();
        let of_sheet = "=LAMBDA(x,x*3)";
        model.new_defined_name("dbl", Some(0), of_sheet).unwrap();
        for sheet in [0, 1] {
            model.set_user_input(sheet, 1, 1, "=dbl(1)").unwrap();
        }
        let formula = if scope.is_none() {
            "=LAMBDA(x,x*2)"
        } else {
            of_sheet
        };
        model
            .update_defined_name("dbl", scope, "twice", scope, formula)
            .unwrap();
        let cell = |sheet| {
            (
                model.get_cell_content(sheet, 1, 1).unwrap(),
                model.get_formatted_cell_value(sheet, 1, 1).unwrap(),
            )
        };
        assert_eq!([cell(0).0, cell(1).0], new_sheets, "{scope:?}");
        assert_eq!([cell(0).1, cell(1).1], ["3", "2"], "{scope:?}");
    }
}

#[test]
fn a_rename_that_would_make_a_call_reach_something_else_is_refused() {
    for (formula, new_name) in [
        ("=LET(twice,LAMBDA(x,x),twice(1)+dbl(1))", "twice"),
        ("=LAMBDA(twice,dbl(twice))(1)", "twice"),
        ("=dbl(1)", "sum"),
    ] {
        let mut model = with_a_lambda();
        model.set_user_input(0, 1, 3, formula).unwrap();
        let before = (shown(&model), written(&model), model.undo_depth());
        let renamed = model.update_defined_name("dbl", None, new_name, None, "=LAMBDA(x,x*2)");
        assert!(renamed.is_err(), "{formula}");
        let after = (shown(&model), written(&model), model.undo_depth());
        assert_eq!(after, before, "{formula}");
    }
}

// The LAMBDA of the workbook calls the name of the sheet of the cell that uses it.
#[test]
fn a_rename_is_refused_when_a_lambda_calls_another_name_called_like_it() {
    let of_sheet = "=LAMBDA(x,x*3)";
    for (scope, formula) in [(None, "=LAMBDA(x,x*2)"), (Some(0), of_sheet)] {
        let mut model = with_a_lambda();
        model.new_defined_name("dbl", Some(0), of_sheet).unwrap();
        let state = |model: &UserModel| {
            let names = model.get_model().workbook.defined_names.clone();
            (shown(model), written(model), names, model.undo_depth())
        };
        let before = state(&model);
        assert_eq!(before.0, ["4", "9", "28"]);
        let renamed = model.update_defined_name("dbl", scope, "twice", scope, formula);
        assert!(renamed.is_err(), "{scope:?}");
        assert!(state(&model) == before, "{scope:?}");
    }
}

#[test]
fn renaming_a_lambda_of_a_sheet_renames_it_in_the_one_of_the_workbook_that_calls_it() {
    let mut model = new_empty_user_model();
    for (name, scope, formula) in [
        ("dbl", Some(0), "=LAMBDA(x,x*2)"),
        ("quad", None, "=LAMBDA(x,dbl(dbl(x)))"),
    ] {
        model.new_defined_name(name, scope, formula).unwrap();
    }
    model.set_user_input(0, 1, 3, "=quad(1)").unwrap();
    assert_eq!(shown(&model)[0], "4");
    model
        .update_defined_name("dbl", Some(0), "twice", Some(0), "=LAMBDA(x,x*2)")
        .unwrap();
    assert_eq!(formula_of(&model, "quad"), "=LAMBDA(x,twice(twice(x)))");
    assert_eq!(shown(&model)[0], "4");
}

#[test]
fn a_rename_looks_at_the_formula_the_name_gets_and_not_at_the_one_it_loses() {
    let mut model = with_a_lambda();
    model
        .new_defined_name("own", None, "=LAMBDA(x,LET(mine,1,own(x)))")
        .unwrap();
    model
        .update_defined_name("own", None, "mine", None, "=LAMBDA(x,x+1)")
        .unwrap();
    assert_eq!(formula_of(&model, "mine"), "=LAMBDA(x,x+1)");
}

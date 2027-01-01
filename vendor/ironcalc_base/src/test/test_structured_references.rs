#![allow(clippy::unwrap_used)]

use crate::expressions::parser::structured_reference::TableMoves;
use crate::expressions::types::{Area, CellReferenceIndex};
use crate::model::Model;
use crate::types::{DefinedName, Table, TableColumn, TableStyleInfo};
use crate::UserModel;

// Each formula that names the table next to the range it reads, written out. They sit in
// columns D and E of rows 1 to 10.
const PAIRS: [(&str, &str); 10] = [
    ("=SUM(Sales[Qty])", "=SUM($B$2:$B$4)"),
    ("=SUM(Sales[[#Data],[Qty]])", "=SUM($B$2:$B$4)"),
    ("=SUM(Sales[#Data])", "=SUM($A$2:$B$4)"),
    ("=SUM(Sales[#All])", "=SUM($A$1:$B$5)"),
    ("=COUNTA(Sales[#Headers])", "=COUNTA($A$1:$B$1)"),
    ("=COUNTA(Sales[[#Headers],[Qty]])", "=COUNTA($B$1)"),
    ("=SUM(Sales[#Totals])", "=SUM($A$5:$B$5)"),
    ("=SUM(Sales[[#Totals],[Qty]])", "=SUM($B$5)"),
    ("=SUM(Sales[[Item]:[Qty]])", "=SUM($A$2:$B$4)"),
    ("=SUM(Sales)", "=SUM($A$2:$B$4)"),
];

// The same for the row of the formula, in row 3: F and G, H and I, J and K.
const THIS_ROW_PAIRS: [(&str, &str); 3] = [
    ("=Sales[[#This Row],[Qty]]*2", "=$B$3*2"),
    ("=SUM(Sales[#This Row])", "=SUM($A$3:$B$3)"),
    ("=SUM(Sales[[#This Row],[Item]:[Qty]])", "=SUM($A$3:$B$3)"),
];

// The table Sales over A1:B5 of Sheet1: a header row, three rows of data and a totals row.
fn sales_model() -> Model<'static> {
    sales_model_with_totals(1)
}

fn sales_model_with_totals(totals_row_count: u32) -> Model<'static> {
    sales_model_with_rows(totals_row_count, 1)
}

fn sales_model_with_rows(totals_row_count: u32, header_row_count: u32) -> Model<'static> {
    let mut model = Model::new_empty("model", "en", "UTC", "en").unwrap();
    let rows = [
        ("Item", "Qty"),
        ("a", "10"),
        ("b", "12"),
        ("c", "14"),
        ("Total", "36"),
    ];
    for (row, (item, qty)) in (1..).zip(rows) {
        model.set_user_input(0, row, 1, item.to_string()).unwrap();
        model.set_user_input(0, row, 2, qty.to_string()).unwrap();
    }
    let columns = ["Item", "Qty"]
        .iter()
        .zip(1..)
        .map(|(name, id)| TableColumn {
            id,
            name: name.to_string(),
            ..Default::default()
        })
        .collect();
    let mut workbook = model.workbook;
    workbook.tables.insert(
        "Sales".to_string(),
        Table {
            name: "Sales".to_string(),
            display_name: "Sales".to_string(),
            sheet_name: "Sheet1".to_string(),
            reference: "A1:B5".to_string(),
            totals_row_count,
            header_row_count,
            header_row_dxf_id: None,
            data_dxf_id: None,
            totals_row_dxf_id: None,
            columns,
            style_info: TableStyleInfo::default(),
            has_filters: false,
        },
    );
    let mut model = Model::from_workbook(workbook, "en").unwrap();
    for (row, (structured, plain)) in (1..).zip(PAIRS) {
        model
            .set_user_input(0, row, 4, structured.to_string())
            .unwrap();
        model.set_user_input(0, row, 5, plain.to_string()).unwrap();
    }
    for (column, (structured, plain)) in (6..).step_by(2).zip(THIS_ROW_PAIRS) {
        model
            .set_user_input(0, 3, column, structured.to_string())
            .unwrap();
        model
            .set_user_input(0, 3, column + 1, plain.to_string())
            .unwrap();
    }
    model.evaluate();
    model
}

// Every formula that names the table reads what its pair reads, wherever an edit moved them:
// the structured column is `shift` away from D, F, H and J.
fn assert_pairs_agree(model: &Model, sheet: u32, shift: i32, step: &str) {
    for column in [4, 6, 8, 10] {
        let column = column + shift;
        for row in 1..=12 {
            assert_eq!(
                model._get_text_at(sheet, row, column),
                model._get_text_at(sheet, row, column + 1),
                "{step}: row {row}, column {column}"
            );
        }
    }
}

fn assert_written_as_read(model: &Model, sheet: u32, step: &str) {
    for (row, (structured, _)) in (1..).zip(PAIRS) {
        assert_eq!(
            model.get_cell_formula(sheet, row, 4).unwrap().as_deref(),
            Some(structured),
            "{step}: row {row}"
        );
    }
    for (column, (structured, _)) in (6..).step_by(2).zip(THIS_ROW_PAIRS) {
        assert_eq!(
            model.get_cell_formula(sheet, 3, column).unwrap().as_deref(),
            Some(structured),
            "{step}: column {column}"
        );
    }
}

#[test]
fn structured_references_are_written_as_read_and_read_their_ranges() {
    let model = sales_model();
    assert_written_as_read(&model, 0, "typed");
    assert_pairs_agree(&model, 0, 0, "typed");
    let expected = ["36", "36", "36", "72", "2", "1", "36", "36", "36", "36"];
    for (row, value) in (1..).zip(expected) {
        assert_eq!(model._get_text_at(0, row, 4), value, "row {row}");
    }
    assert_eq!(model._get_text("F3"), "24");
    assert_eq!(model._get_text("H3"), "12");
    assert_eq!(model._get_text("J3"), "12");
}

#[test]
fn structured_references_are_stored_as_written() {
    let model = sales_model();
    let mut stored = Model::from_bytes(&model.to_bytes(), "en").unwrap();
    stored.evaluate();
    assert_written_as_read(&stored, 0, "stored");
    assert_pairs_agree(&stored, 0, 0, "stored");
    assert_eq!(stored._get_text("D1"), "36");
}

#[test]
fn an_edit_to_the_table_reaches_its_structured_references() {
    let mut model = sales_model();
    model.set_user_input(0, 3, 2, "20".to_string()).unwrap();
    model.evaluate();
    assert_written_as_read(&model, 0, "edited");
    assert_pairs_agree(&model, 0, 0, "edited");
    assert_eq!(model._get_text("D1"), "44");
    assert_eq!(model._get_text("F3"), "40");
}

// The table does not grow or move with inserted or deleted rows and columns yet, so a formula
// whose cells move is written as the range it read, which moves as any range does.
#[test]
fn inserted_and_deleted_rows_and_columns_move_structured_references_as_their_ranges() {
    type Edit = fn(&mut Model) -> Result<(), String>;
    let edits: [(&str, Edit, i32); 5] = [
        ("insert a row in the data", |m| m.insert_rows(0, 3, 1), 0),
        ("insert a row above", |m| m.insert_rows(0, 1, 1), 0),
        ("delete a row of the data", |m| m.delete_rows(0, 3, 1), 0),
        ("insert a column before", |m| m.insert_columns(0, 1, 1), 1),
        ("move a row down", |m| m.move_rows_action(0, 3, 1, 1), 0),
    ];
    for (step, edit, shift) in edits {
        let mut model = sales_model();
        edit(&mut model).unwrap();
        model.evaluate();
        assert_pairs_agree(&model, 0, shift, step);
    }
}

// Deliberate, as in Excel: a span that names the deleted column at one of its ends is #REF!,
// while the range it read shrinks, as does a reference that names no column.
#[test]
fn deleting_an_end_of_a_span_of_table_columns_gives_ref() {
    for (deleted, at_the_end) in [(1, "=SUM(Sales[Item])"), (2, "=SUM(Sales[Qty])")] {
        let mut model = sales_model();
        model._set("G8", at_the_end);
        let formula = |model: &Model, row, column| model.get_cell_formula(0, row, column).unwrap();
        model.delete_columns(0, deleted, 1).unwrap();
        model.evaluate();
        for (row, column) in [(9, 3), (3, 9), (8, 6)] {
            assert_eq!(formula(&model, row, column).as_deref(), Some("=SUM(#REF!)"));
            assert_eq!(model._get_text_at(0, row, column), "#REF!");
        }
        for (row, column) in [(3, 3), (4, 3), (10, 3), (3, 7)] {
            assert_eq!(
                model._get_text_at(0, row, column),
                model._get_text_at(0, row, column + 1),
                "column {deleted}, row {row}"
            );
        }
    }
}

// As in Excel, a reference keeps its text while the table has the columns it names. Redo does
// the same, for the defined names too.
#[test]
fn deleting_a_column_of_a_carried_table_keeps_references_to_the_others() {
    let mut model = sales_model();
    model.workbook.defined_names.push(DefinedName {
        name: "Items".to_string(),
        formula: "Sales[Item]".to_string(),
        sheet_id: None,
        attributes: Vec::new(),
    });
    let tables = model.workbook.tables.clone();
    let mut user = UserModel::from_model(model);
    let mut moves = TableMoves::default();
    moves.insert("Sales", "A1:A5".to_string());
    moves.set_columns("Sales", vec!["Qty".to_string()]);
    user.carry_tables(moves);
    user.delete_columns(0, 1, 1).unwrap();

    let assert_deleted = |user: &UserModel, step: &str| {
        let model = user.get_model();
        let formula = |row, column| model.get_cell_formula(0, row, column).unwrap().unwrap();
        for (row, (structured, _)) in (1..).zip(PAIRS) {
            if structured == "=SUM(Sales[[Item]:[Qty]])" {
                assert_eq!(formula(row, 3), "=SUM(#REF!)", "{step}");
                assert_eq!(model._get_text_at(0, row, 3), "#REF!", "{step}");
                continue;
            }
            assert_eq!(formula(row, 3), structured, "{step}");
            let plain = model._get_text_at(0, row, 4);
            assert_eq!(model._get_text_at(0, row, 3), plain, "{step}: {structured}");
        }
        assert_eq!(formula(3, 5), "=Sales[[#This Row],[Qty]]*2", "{step}");
        assert_eq!(model._get_text_at(0, 3, 5), "24", "{step}");
        assert_eq!(formula(3, 9), "=SUM(#REF!)", "{step}");
        assert_eq!(model.workbook.defined_names[0].formula, "#REF!", "{step}");
    };
    assert_deleted(&user, "deleted");
    user.undo().unwrap();
    user.set_parser_tables(tables);
    assert_written_as_read(user.get_model(), 0, "undone");
    assert_pairs_agree(user.get_model(), 0, 0, "undone");
    let name = &user.get_model().workbook.defined_names[0];
    assert_eq!(name.formula, "Sales[Item]");
    user.redo().unwrap();
    assert_deleted(&user, "redone");
}

#[test]
fn a_reference_to_missing_totals_is_lost_with_the_column_it_names() {
    let mut model = sales_model_with_totals(0);
    model
        .set_user_input(0, 1, 6, "=SUM(Sales[[#Totals],[Item]])".to_string())
        .unwrap();
    model
        .set_user_input(0, 2, 6, "=SUM(Sales[[#Totals],[Qty]])".to_string())
        .unwrap();
    let mut user = UserModel::from_model(model);
    let mut moves = TableMoves::default();
    moves.insert("Sales", "A1:A5".to_string());
    moves.set_columns("Sales", vec!["Qty".to_string()]);
    user.carry_tables(moves);
    user.delete_columns(0, 1, 1).unwrap();
    for (row, formula) in [(1, "=SUM(#REF!)"), (2, "=SUM(Sales[[#Totals],[Qty]])")] {
        let model = user.get_model();
        let written = model.get_cell_formula(0, row, 5).unwrap();
        assert_eq!(written.as_deref(), Some(formula));
        assert_eq!(model._get_text_at(0, row, 5), "#REF!");
    }
}

#[test]
fn rows_and_columns_away_from_the_table_keep_structured_references() {
    type Edit = fn(&mut Model) -> Result<(), String>;
    let edits: [(&str, Edit); 4] = [
        ("insert a row below", |m| m.insert_rows(0, 20, 1)),
        ("delete a row below", |m| m.delete_rows(0, 20, 1)),
        ("insert a column after", |m| m.insert_columns(0, 20, 1)),
        ("delete a column after", |m| m.delete_columns(0, 20, 1)),
    ];
    for (step, edit) in edits {
        let mut model = sales_model();
        edit(&mut model).unwrap();
        model.evaluate();
        assert_written_as_read(&model, 0, step);
        assert_pairs_agree(&model, 0, 0, step);
    }
}

#[test]
fn renaming_the_sheet_of_the_table_keeps_structured_references() {
    let mut model = sales_model();
    model.rename_sheet("Sheet1", "Data").unwrap();
    model.evaluate();
    assert_written_as_read(&model, 0, "renamed");
    assert_pairs_agree(&model, 0, 0, "renamed");
    assert_eq!(model._get_text("D1"), "36");

    let mut stored = Model::from_bytes(&model.to_bytes(), "en").unwrap();
    stored.evaluate();
    assert_written_as_read(&stored, 0, "renamed and stored");
    assert_pairs_agree(&stored, 0, 0, "renamed and stored");
}

// The table stays with its sheet, so the copy reads its own cells, as it did before.
#[test]
fn a_duplicated_sheet_reads_its_own_cells() {
    let mut model = sales_model();
    model.duplicate_sheet(0).unwrap();
    model.set_user_input(1, 2, 2, "20".to_string()).unwrap();
    model.evaluate();
    assert_eq!(model._get_text_at(0, 1, 4), "36");
    assert_eq!(model._get_text_at(1, 1, 4), "46");
    assert_pairs_agree(&model, 1, 0, "duplicated");
}

#[test]
fn a_structured_reference_into_a_deleted_sheet_is_a_ref_error() {
    let mut model = sales_model();
    model.add_sheet("Other").unwrap();
    model
        .set_user_input(1, 1, 1, "=SUM(Sales[Qty])".to_string())
        .unwrap();
    model.evaluate();
    assert_eq!(model._get_text_at(1, 1, 1), "36");
    model.delete_sheet(0).unwrap();
    assert_eq!(model._get_text_at(0, 1, 1), "#REF!");
}

// Deliberate: as in Excel, [#This Row] is the row of the cell the formula is in, so a copy
// to another row reads that row.
#[test]
fn a_this_row_formula_copied_down_reads_its_own_row() {
    let mut model = sales_model();
    let copied = model.extend_to(0, 3, 6, 4, 6).unwrap();
    assert_eq!(copied, "=Sales[[#This Row],[Qty]]*2");
    model.set_user_input(0, 4, 6, copied).unwrap();
    model.evaluate();
    assert_eq!(model._get_text("F4"), "28");
}

// Deliberate: as in Excel, a copy on another sheet still reads the table, not the cells at
// the same address on its own sheet.
#[test]
fn a_formula_copied_to_another_sheet_still_reads_the_table() {
    let mut model = sales_model();
    model.add_sheet("Other").unwrap();
    let source = CellReferenceIndex {
        sheet: 0,
        row: 1,
        column: 4,
    };
    let target = CellReferenceIndex {
        sheet: 1,
        row: 1,
        column: 4,
    };
    let copied = model
        .extend_copied_value("=SUM(Sales[Qty])", &source, &target)
        .unwrap();
    assert_eq!(copied, "=SUM(Sales[Qty])");
    model.set_user_input(1, 1, 4, copied).unwrap();
    model.evaluate();
    assert_eq!(model._get_text_at(1, 1, 4), "36");
}

fn area(row: i32, column: i32, width: i32, height: i32) -> Area {
    Area {
        sheet: 0,
        row,
        column,
        width,
        height,
    }
}

#[test]
fn a_cut_away_from_the_table_leaves_structured_references_alone() {
    let mut model = sales_model();
    let moved = model
        .move_formulas_reading_cut(&area(20, 20, 2, 2), &area(30, 30, 2, 2))
        .unwrap();
    assert!(moved.is_empty());
}

#[test]
fn a_cut_of_table_cells_writes_the_moved_range() {
    let mut model = sales_model();
    model
        .move_formulas_reading_cut(&area(1, 1, 2, 5), &area(1, 21, 2, 5))
        .unwrap();
    assert_eq!(model._get_formula("D1"), "=SUM($V$2:$V$4)");
    assert_eq!(model._get_formula("E1"), "=SUM($V$2:$V$4)");
}

// The table keeps its cells, so its name still reads what a cut wrote on them.
#[test]
fn a_cut_onto_the_table_leaves_structured_references_alone() {
    let mut model = sales_model();
    model
        .move_formulas_reading_cut(&area(30, 2, 1, 3), &area(2, 2, 1, 3))
        .unwrap();
    assert_eq!(model._get_formula("D1"), "=SUM(Sales[Qty])");
    assert_eq!(model._get_formula("E1"), "=SUM(#REF!)");
}

#[test]
fn a_moved_formula_keeps_its_structured_reference() {
    let mut model = sales_model();
    let source = CellReferenceIndex {
        sheet: 0,
        row: 1,
        column: 4,
    };
    let target = CellReferenceIndex {
        sheet: 0,
        row: 30,
        column: 4,
    };
    let moved = model
        .move_cell_value_to_area("=SUM(Sales[Qty])", &source, &target, &area(1, 4, 1, 1))
        .unwrap();
    assert_eq!(moved, "=SUM(Sales[Qty])");
    // [#This Row] reads the row of its cell, so a moved one keeps reading the row it read.
    let source = CellReferenceIndex {
        sheet: 0,
        row: 3,
        column: 6,
    };
    let target = CellReferenceIndex {
        sheet: 0,
        row: 30,
        column: 6,
    };
    let moved = model
        .move_cell_value_to_area(
            "=Sales[[#This Row],[Qty]]*2",
            &source,
            &target,
            &area(3, 6, 1, 1),
        )
        .unwrap();
    assert_eq!(moved, "=$B3*2");
}

// Deliberate: Excel refuses a table in a conditional format, so its formula stores the
// range the table gave it.
#[test]
fn a_conditional_format_stores_the_range_of_the_table() {
    let mut model = sales_model();
    let stored = model
        .conditional_formatting_formula_to_internal(0, "=SUM(Sales[Qty])>30")
        .unwrap();
    assert_eq!(stored, "=SUM($B$2:$B$4)>30");
}

// Every formula of the first sheet, by its cell.
fn formulas(model: &UserModel) -> Vec<(i32, i32, String)> {
    let model = model.get_model();
    let mut formulas: Vec<_> = model.workbook.worksheets[0]
        .sheet_data
        .iter()
        .filter_map(|(row, column, _)| {
            let formula = model.get_cell_formula(0, row, column).unwrap()?;
            Some((row, column, formula))
        })
        .collect();
    formulas.sort();
    formulas
}

// Deliberate: as in Excel, undoing a row or column edit gives each formula back as it was
// written, and redoing it writes what the edit wrote the first time.
#[test]
fn undo_and_redo_of_row_and_column_edits_restore_structured_references() {
    type Edit = fn(&mut UserModel) -> Result<(), String>;
    let edits: [(&str, Edit); 5] = [
        ("insert a row in the data", |m| m.insert_rows(0, 3, 1)),
        ("delete a row of the data", |m| m.delete_rows(0, 3, 1)),
        ("insert a row above", |m| m.insert_rows(0, 1, 1)),
        ("insert a column in the table", |m| {
            m.insert_columns(0, 2, 1)
        }),
        ("move a row down", |m| m.move_rows_action(0, 3, 1, 1)),
    ];
    for (step, edit) in edits {
        let mut model = UserModel::from_model(sales_model());
        let written = formulas(&model);
        edit(&mut model).unwrap();
        let edited = formulas(&model);
        assert_ne!(edited, written, "{step}: the edit rewrites formulas");
        model.undo().unwrap();
        assert_eq!(formulas(&model), written, "{step}: undone");
        model.redo().unwrap();
        assert_eq!(formulas(&model), edited, "{step}: redone");
        model.undo().unwrap();
        assert_eq!(formulas(&model), written, "{step}: undone again");
    }
}

#[test]
fn names_typed_in_any_case_evaluate_and_are_written_in_the_tables_case() {
    let mut model = sales_model();
    let typed = [
        ("=SUM(sales[qty])", "=SUM(Sales[Qty])", "36"),
        (
            "=SUM(SALES[[#data],[QTY]])",
            "=SUM(Sales[[#Data],[Qty]])",
            "36",
        ),
        ("=sum(sales[#all])", "=SUM(Sales[#All])", "72"),
        ("=ROWS(sales[#headers])", "=ROWS(Sales[#Headers])", "1"),
    ];
    for (row, (input, _, _)) in (20..).zip(typed) {
        model.set_user_input(0, row, 3, input.to_string()).unwrap();
    }
    model.evaluate();
    for (row, (_, written, value)) in (20..).zip(typed) {
        assert_eq!(
            model.get_cell_formula(0, row, 3).unwrap().as_deref(),
            Some(written),
            "row {row}"
        );
        assert_eq!(model._get_text_at(0, row, 3), value, "row {row}");
    }
    let mut stored = Model::from_bytes(&model.to_bytes(), "en").unwrap();
    stored.evaluate();
    for (row, (_, written, value)) in (20..).zip(typed) {
        assert_eq!(
            stored.get_cell_formula(0, row, 3).unwrap().as_deref(),
            Some(written),
            "stored row {row}"
        );
        assert_eq!(stored._get_text_at(0, row, 3), value, "stored row {row}");
    }
}

// Deliberate: as in Excel, a reference to rows the table lacks is #REF! and keeps its text.
#[test]
fn a_reference_to_rows_the_table_lacks_is_a_ref_error_that_keeps_its_text() {
    let mut model = sales_model_with_totals(0);
    let missing = ["=SUM(Sales[#Totals])", "=SUM(Sales[[#Totals],[Qty]])"];
    for (row, formula) in (1..).zip(missing) {
        model
            .set_user_input(0, row, 8, formula.to_string())
            .unwrap();
    }
    model.evaluate();
    let mut stored = Model::from_bytes(&model.to_bytes(), "en").unwrap();
    stored.evaluate();
    for (row, formula) in (1..).zip(missing) {
        for model in [&model, &stored] {
            assert_eq!(model._get_text_at(0, row, 8), "#REF!", "{formula}");
            assert_eq!(
                model.get_cell_formula(0, row, 8).unwrap().as_deref(),
                Some(formula)
            );
        }
    }
}

#[test]
fn a_header_or_totals_reference_to_a_table_without_those_rows_is_a_ref_error() {
    let mut model = sales_model_with_rows(0, 0);
    let missing = [
        "=SUM(Sales[#Headers])",
        "=SUM(Sales[[#Headers],[Qty]])",
        "=SUM(Sales[[#Totals],[Item]:[Qty]])",
    ];
    for (row, formula) in (1..).zip(missing) {
        model
            .set_user_input(0, row, 8, formula.to_string())
            .unwrap();
    }
    model.evaluate();
    for (row, formula) in (1..).zip(missing) {
        assert_eq!(model._get_text_at(0, row, 8), "#REF!", "{formula}");
        assert_eq!(
            model.get_cell_formula(0, row, 8).unwrap().as_deref(),
            Some(formula)
        );
    }
}

#[test]
fn criteria_functions_take_one_cell_of_a_table() {
    let mut model = sales_model();
    for (row, formula) in [
        (
            3,
            "=SUMIF(Sales[[#This Row],[Item]],\"b\",Sales[[#This Row],[Qty]])",
        ),
        (4, "=COUNTIF(Sales[[#Totals],[Qty]],36)"),
    ] {
        model
            .set_user_input(0, row, 13, formula.to_string())
            .unwrap();
    }
    model.evaluate();
    let shown = |row| model.get_formatted_cell_value(0, row, 13).unwrap();
    assert_eq!([shown(3), shown(4)], ["12", "1"]);
}

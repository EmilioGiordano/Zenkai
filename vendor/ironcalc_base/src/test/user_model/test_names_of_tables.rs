#![allow(clippy::unwrap_used)]

// A name that reads a table follows the rule of the formulas of the cells: it keeps its text while
// the table is there, and is written as the cells it reads once the table goes.

use std::collections::HashMap;

use crate::expressions::parser::structured_reference::TableMoves;
use crate::test::util::new_empty_model;
use crate::types::{Table, TableColumn, TableStyleInfo};
use crate::UserModel;

fn tables(name: &str, sheet: &str, reference: &str) -> HashMap<String, Table> {
    let table = Table {
        name: name.to_string(),
        display_name: name.to_string(),
        sheet_name: sheet.to_string(),
        reference: reference.to_string(),
        totals_row_count: 0,
        header_row_count: 1,
        header_row_dxf_id: None,
        data_dxf_id: None,
        totals_row_dxf_id: None,
        columns: vec![
            TableColumn {
                id: 1,
                name: "Item".to_string(),
                ..Default::default()
            },
            TableColumn {
                id: 2,
                name: "Price".to_string(),
                ..Default::default()
            },
        ],
        style_info: TableStyleInfo::default(),
        has_filters: false,
    };
    HashMap::from([(name.to_string(), table)])
}

// Sheet1 holds the table over B5:C7, with prices 100 and 200.
fn with_table_names() -> UserModel<'static> {
    let mut model = new_empty_model();
    model._set("C6", "100");
    model._set("C7", "200");
    model._set("C8", "4000");
    model.workbook.tables = tables("Sales", "Sheet1", "B5:C7");
    model.set_parser_tables(tables("Sales", "Sheet1", "B5:C7"));
    let mut user = UserModel::from_model(model);
    for (name, formula) in [
        ("prices", "=Sales[Price]"),
        ("total", "=SUM(Sales[Price])+Sheet1!$C$8"),
        ("nested", "=total*2"),
        ("rate", "=0.5"),
    ] {
        user.new_defined_name(name, None, formula).unwrap();
    }
    for (row, formula) in (1..).zip(["=SUM(prices)", "=total", "=nested", "=rate"]) {
        user.set_user_input(0, row, 5, formula).unwrap();
    }
    user
}

fn formulas(user: &UserModel) -> [String; 2] {
    ["prices", "total"].map(|name| {
        let names = &user.get_model().workbook.defined_names;
        let name = names.iter().find(|defined| defined.name == name).unwrap();
        name.formula.trim_start_matches('=').to_string()
    })
}

fn shown(user: &UserModel) -> [String; 4] {
    ["E1", "E2", "E3", "E4"].map(|cell| user.get_model()._get_text(cell))
}

const AS_TYPED: [&str; 2] = ["Sales[Price]", "SUM(Sales[Price])+Sheet1!$C$8"];
const VALUES: [&str; 4] = ["300", "4300", "8600", "0.5"];

#[test]
fn a_table_that_goes_leaves_its_cells_in_the_names() {
    let mut user = with_table_names();
    assert_eq!(formulas(&user), AS_TYPED);
    assert_eq!(shown(&user), VALUES);

    user.set_parser_tables_keeping_dropped_reads(HashMap::new());
    assert_eq!(
        formulas(&user),
        ["Sheet1!$C$6:$C$7", "SUM(Sheet1!$C$6:$C$7)+Sheet1!$C$8"]
    );
    assert_eq!(shown(&user), VALUES);
    user.set_user_input(0, 6, 3, "1").unwrap();
    assert_eq!(shown(&user), ["201", "4201", "8402", "0.5"]);
}

// A table called something else is another table to a formula, as is one of another sheet.
#[test]
fn only_the_names_of_the_table_that_goes_change() {
    let mut model = new_empty_model();
    model.new_sheet();
    let mut both = tables("Sales", "Sheet2", "B5:C7");
    both.extend(tables("Costs", "Sheet1", "B5:C7"));
    model.workbook.tables = both.clone();
    model.set_parser_tables(both.clone());
    for (name, scope, formula) in [
        ("sold", None, "=SUM(Sales[Price])"),
        ("both", Some(1), "=SUM(Sales[Price],Costs[Price])"),
        ("headers", None, "=Sales[#Headers]"),
        ("double", None, "=LAMBDA(x,x*SUM(Sales[Price]))"),
        ("spent", None, "=Costs[Price]"),
    ] {
        model.new_defined_name(name, scope, formula).unwrap();
    }
    let mut costs = both;
    costs.remove("Sales");
    costs.extend(tables("Sold", "Sheet2", "B5:C7"));
    model.set_parser_tables_keeping_dropped_reads(costs);
    let written: Vec<&str> = model
        .workbook
        .defined_names
        .iter()
        .map(|name| name.formula.trim_start_matches('='))
        .collect();
    assert_eq!(
        written,
        [
            "SUM(Sheet2!$C$6:$C$7)",
            "SUM(Sheet2!$C$6:$C$7,Costs[Price])",
            "Sheet2!$B$5:$C$5",
            "LAMBDA(x,x*SUM(Sheet2!$C$6:$C$7))",
            "Costs[Price]",
        ]
    );
}

#[test]
fn a_line_edit_that_leaves_the_table_behind_writes_the_moved_cells() {
    type Edit = fn(&mut UserModel) -> Result<(), String>;
    let cases: [(&str, Edit, [&str; 2], [&str; 4]); 4] = [
        (
            "insert a row inside",
            |user| user.insert_rows(0, 7, 1),
            ["Sheet1!$C$6:$C$8", "SUM(Sheet1!$C$6:$C$8)+Sheet1!$C$9"],
            VALUES,
        ),
        (
            "insert a column before",
            |user| user.insert_columns(0, 1, 1),
            ["Sheet1!$D$6:$D$7", "SUM(Sheet1!$D$6:$D$7)+Sheet1!$D$8"],
            VALUES,
        ),
        (
            "delete a row inside",
            |user| user.delete_rows(0, 6, 1),
            ["Sheet1!$C$6:$C$6", "SUM(Sheet1!$C$6:$C$6)+Sheet1!$C$7"],
            ["200", "4200", "8400", "0.5"],
        ),
        (
            "delete the column",
            |user| user.delete_columns(0, 3, 1),
            ["#REF!", "SUM(#REF!)+#REF!"],
            ["#REF!", "#REF!", "#REF!", "0.5"],
        ),
    ];
    for (step, edit, moved, values) in cases {
        let mut user = with_table_names();
        edit(&mut user).unwrap();
        user.set_parser_tables_keeping_dropped_reads(HashMap::new());
        let column = match step {
            "insert a column before" => 6,
            "delete the column" => 4,
            _ => 5,
        };
        let shown_there = |user: &UserModel, column: i32| {
            [1, 2, 3, 4].map(|row| user.get_formatted_cell_value(0, row, column).unwrap())
        };
        assert_eq!(formulas(&user), moved, "{step}");
        assert_eq!(shown_there(&user, column), values, "{step}");

        user.undo().unwrap();
        user.set_parser_tables(tables("Sales", "Sheet1", "B5:C7"));
        assert_eq!(formulas(&user), AS_TYPED, "{step}, undone");
        assert_eq!(shown_there(&user, 5), VALUES, "{step}, undone");

        user.redo().unwrap();
        user.set_parser_tables_keeping_dropped_reads(HashMap::new());
        assert_eq!(formulas(&user), moved, "{step}, done again");
        assert_eq!(shown_there(&user, column), values, "{step}, done again");
    }
}

#[test]
fn a_table_carried_by_a_line_edit_keeps_the_names_as_typed() {
    let mut user = with_table_names();
    let mut moves = TableMoves::default();
    moves.insert("Sales", "B5:C8".to_string());
    user.carry_tables(moves);
    user.insert_rows(0, 6, 1).unwrap();
    assert_eq!(
        formulas(&user),
        ["Sales[Price]", "SUM(Sales[Price])+Sheet1!$C$9"]
    );
    assert_eq!(shown(&user), VALUES);
    user.set_user_input(0, 6, 3, "5").unwrap();
    assert_eq!(shown(&user), ["305", "4305", "8610", "0.5"]);

    user.undo().unwrap();
    user.undo().unwrap();
    user.set_parser_tables(tables("Sales", "Sheet1", "B5:C7"));
    assert_eq!(formulas(&user), AS_TYPED);
    assert_eq!(shown(&user), VALUES);
}

// The text of the name is the same, and so is the one of the cells that use it.
#[test]
fn a_table_that_moves_updates_the_cells_that_use_its_names() {
    let mut user = with_table_names();
    user.set_parser_tables(tables("Sales", "Sheet1", "B5:C8"));
    assert_eq!(formulas(&user), AS_TYPED);
    assert_eq!(shown(&user), ["4300", "8300", "16600", "0.5"]);
}

// The table stays on the sheet it is on, so the copy reads its own cells.
#[test]
fn the_copy_of_a_sheet_reads_its_own_cells_through_its_names() {
    let mut user = with_table_names();
    user.new_defined_name("local", Some(0), "=SUM(Sales[Price])")
        .unwrap();
    user.duplicate_sheet(0).unwrap();
    assert_eq!(formulas(&user), AS_TYPED);
    let copy = user.get_model().workbook.worksheets[1].sheet_id;
    let of_copy: Vec<(String, String)> = user
        .get_model()
        .workbook
        .defined_names
        .iter()
        .filter(|name| name.sheet_id == Some(copy))
        .map(|name| (name.name.clone(), name.formula.replace('=', "")))
        .collect();
    let on_copy = "'Sheet1 (1)'!$C$6:$C$7";
    let expected = [
        ("local", format!("SUM({on_copy})")),
        ("prices", on_copy.to_string()),
        ("total", format!("SUM({on_copy})+'Sheet1 (1)'!$C$8")),
    ];
    assert_eq!(
        of_copy,
        expected.map(|(name, formula)| (name.to_string(), formula))
    );
    user.set_user_input(1, 6, 3, "1").unwrap();
    assert_eq!(user.get_formatted_cell_value(1, 1, 5).unwrap(), "201");
    assert_eq!(user.get_formatted_cell_value(0, 1, 5).unwrap(), "300");
}

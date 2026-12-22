// Spec: formulas and conditional formats follow inserted and deleted rows and columns as in Excel. The
// expected texts and values are the ones Excel 16 gives for the same workbook.
#![allow(clippy::unwrap_used)]

use ironcalc::base::UserModel;
use ironcalc::base::cf_types::{CfRule, CfRuleInput, ValueOperator};
use ironcalc::base::expressions::types::Area;
use ironcalc::base::types::{Cell, Dxf};

const FORMULAS: [&str; 7] = [
    "=A2",
    "=SUM(A2:A5)",
    "=SUM(A1:A5)",
    "=SUM(A4:A5)",
    "=SUM($A$2:$A$5)",
    "=ROWS(A2:A5)",
    "=SUM(A2:A3)",
];

fn book() -> UserModel<'static> {
    let mut model = UserModel::new_empty("lines", "en", "UTC", "en").unwrap();
    for row in 1..=6 {
        model.set_user_input(0, row, 1, &row.to_string()).unwrap();
    }
    for (column, formula) in (3..).zip(FORMULAS) {
        model.set_user_input(0, 1, column, formula).unwrap();
    }
    model
        .add_conditional_formatting(
            0,
            "A2:A6",
            CfRuleInput::CellIs {
                operator: ValueOperator::GreaterThan,
                formula: "=3".to_string(),
                formula2: None,
                format: Dxf::default(),
                stop_if_true: false,
            },
        )
        .unwrap();
    model
        .add_conditional_formatting(
            0,
            "K2:K6",
            CfRuleInput::Formula {
                formula: "=$A2>3".to_string(),
                format: Dxf::default(),
                stop_if_true: false,
            },
        )
        .unwrap();
    model
}

fn formulas(model: &UserModel) -> Vec<String> {
    (3..10)
        .map(|column| model.get_cell_content(0, 1, column).unwrap())
        .collect()
}

fn rules(model: &UserModel) -> Vec<(String, String)> {
    model.get_model().workbook.worksheets[0]
        .conditional_formatting
        .iter()
        .map(|rule| {
            let formula = match &rule.cf_rule {
                CfRule::CellIs { formula, .. } | CfRule::Formula { formula, .. } => formula,
                other => panic!("{other:?}"),
            };
            (rule.range.clone(), formula.clone())
        })
        .collect()
}

fn ranges(first: &str, second: &str, formula: &str) -> Vec<(String, String)> {
    vec![
        (first.to_string(), "=3".to_string()),
        (second.to_string(), formula.to_string()),
    ]
}

fn assert_edit(
    edit: impl Fn(&mut UserModel) -> Result<(), String>,
    expected: [&str; 7],
    expected_rules: Vec<(String, String)>,
) {
    let mut model = book();
    let rules_before = rules(&model);
    edit(&mut model).unwrap();
    assert_eq!(formulas(&model), expected);
    assert_eq!(rules(&model), expected_rules);
    model.undo().unwrap();
    assert_eq!(formulas(&model), FORMULAS);
    assert_eq!(rules(&model), rules_before);
    model.redo().unwrap();
    assert_eq!(formulas(&model), expected);
    assert_eq!(rules(&model), expected_rules);
}

#[test]
fn inserting_rows_shifts_and_widens_ranges_and_rules() {
    assert_edit(
        |m| m.insert_rows(0, 2, 1),
        [
            "=A3",
            "=SUM(A3:A6)",
            "=SUM(A1:A6)",
            "=SUM(A5:A6)",
            "=SUM($A$3:$A$6)",
            "=ROWS(A3:A6)",
            "=SUM(A3:A4)",
        ],
        ranges("A3:A7", "K3:K7", "=$A3>3"),
    );
    assert_edit(
        |m| m.insert_rows(0, 3, 1),
        [
            "=A2",
            "=SUM(A2:A6)",
            "=SUM(A1:A6)",
            "=SUM(A5:A6)",
            "=SUM($A$2:$A$6)",
            "=ROWS(A2:A6)",
            "=SUM(A2:A4)",
        ],
        ranges("A2:A7", "K2:K7", "=$A2>3"),
    );
}

#[test]
fn deleting_an_edge_of_a_range_shrinks_it() {
    assert_edit(
        |m| m.delete_rows(0, 2, 1),
        [
            "=#REF!",
            "=SUM(A2:A4)",
            "=SUM(A1:A4)",
            "=SUM(A3:A4)",
            "=SUM($A$2:$A$4)",
            "=ROWS(A2:A4)",
            "=SUM(A2:A2)",
        ],
        ranges("A2:A5", "K2:K5", "=$A2>3"),
    );
    assert_edit(
        |m| m.delete_rows(0, 5, 1),
        [
            "=A2",
            "=SUM(A2:A4)",
            "=SUM(A1:A4)",
            "=SUM(A4:A4)",
            "=SUM($A$2:$A$4)",
            "=ROWS(A2:A4)",
            "=SUM(A2:A3)",
        ],
        ranges("A2:A5", "K2:K5", "=$A2>3"),
    );
    assert_edit(
        |m| m.delete_rows(0, 2, 2),
        [
            "=#REF!",
            "=SUM(A2:A3)",
            "=SUM(A1:A3)",
            "=SUM(A2:A3)",
            "=SUM($A$2:$A$3)",
            "=ROWS(A2:A3)",
            "=SUM(#REF!)",
        ],
        ranges("A2:A4", "K2:K4", "=$A2>3"),
    );
}

#[test]
fn deleting_every_row_of_a_range_loses_it_and_its_rules() {
    assert_edit(
        |m| m.delete_rows(0, 2, 5),
        [
            "=#REF!",
            "=SUM(#REF!)",
            "=SUM(A1:A1)",
            "=SUM(#REF!)",
            "=SUM(#REF!)",
            "=ROWS(#REF!)",
            "=SUM(#REF!)",
        ],
        Vec::new(),
    );
}

#[test]
fn a_shrunk_range_sums_the_cells_left() {
    let mut model = book();
    model.delete_rows(0, 2, 1).unwrap();
    assert_eq!(
        model.get_formatted_cell_value(0, 1, 4),
        Ok("12".to_string())
    );
}

#[test]
fn a_text_formatted_column_keeps_its_numbers_and_formulas_when_rows_move() {
    let mut model = UserModel::new_empty("text", "en", "UTC", "en").unwrap();
    model
        .set_user_input(0, 5, 1, "0.30000000000000004")
        .unwrap();
    model.set_user_input(0, 5, 2, "12").unwrap();
    model.set_user_input(0, 5, 3, "=B5*2").unwrap();
    let area = Area {
        sheet: 0,
        row: 1,
        column: 2,
        width: 2,
        height: 1_048_576,
    };
    model.update_range_style(&area, "num_fmt", "@").unwrap();
    model.insert_rows(0, 2, 1).unwrap();
    let data = &model.get_model().workbook.worksheets[0].sheet_data;
    assert!(
        matches!(data.get(6, 1), Some(Cell::NumberCell { v, .. }) if v.to_bits() == (0.1f64 + 0.2).to_bits())
    );
    assert!(matches!(data.get(6, 2), Some(Cell::NumberCell { v, .. }) if *v == 12.0));
    assert!(matches!(data.get(6, 3), Some(Cell::CellFormula { .. })));
    assert_eq!(model.get_cell_content(0, 6, 3), Ok("=B6*2".to_string()));
}

fn column_book() -> UserModel<'static> {
    let mut model = UserModel::new_empty("lines", "en", "UTC", "en").unwrap();
    for column in 2..=6 {
        model
            .set_user_input(0, 1, column, &column.to_string())
            .unwrap();
    }
    model.set_user_input(0, 3, 1, "=SUM(B1:F1)").unwrap();
    model.set_user_input(0, 4, 1, "=SUM(B:F)").unwrap();
    model
        .add_conditional_formatting(
            0,
            "B1:F1",
            CfRuleInput::CellIs {
                operator: ValueOperator::GreaterThan,
                formula: "=3".to_string(),
                formula2: None,
                format: Dxf::default(),
                stop_if_true: false,
            },
        )
        .unwrap();
    model
}

#[test]
fn ranges_and_rules_follow_inserted_and_deleted_columns() {
    type Edit = fn(&mut UserModel) -> Result<(), String>;
    let cases: [(Edit, [&str; 2], &[&str]); 5] = [
        (
            |m| m.delete_columns(0, 2, 1),
            ["=SUM(B1:E1)", "=SUM(B:E)"],
            &["B1:E1"],
        ),
        (
            |m| m.delete_columns(0, 6, 1),
            ["=SUM(B1:E1)", "=SUM(B:E)"],
            &["B1:E1"],
        ),
        (
            |m| m.delete_columns(0, 2, 5),
            ["=SUM(#REF!)", "=SUM(#REF!)"],
            &[],
        ),
        (
            |m| m.insert_columns(0, 2, 1),
            ["=SUM(C1:G1)", "=SUM(C:G)"],
            &["C1:G1"],
        ),
        (
            |m| m.insert_columns(0, 3, 1),
            ["=SUM(B1:G1)", "=SUM(B:G)"],
            &["B1:G1"],
        ),
    ];
    let state = |model: &UserModel| {
        let formulas = [3, 4].map(|row| model.get_cell_content(0, row, 1).unwrap());
        let ranges: Vec<String> = rules(model).into_iter().map(|(range, _)| range).collect();
        (formulas, ranges)
    };
    for (edit, formulas, ranges) in cases {
        let mut model = column_book();
        let before = state(&model);
        let expected = (
            formulas.map(str::to_string),
            ranges.iter().map(|range| (*range).to_string()).collect(),
        );
        edit(&mut model).unwrap();
        assert_eq!(state(&model), expected);
        model.undo().unwrap();
        assert_eq!(state(&model), before);
        model.redo().unwrap();
        assert_eq!(state(&model), expected);
    }
}

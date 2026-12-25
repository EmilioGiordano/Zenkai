// Spec: a range that ends where INDEX points, such as `A$1:INDEX(A:A,n)`, is evaluated again only
// after an edit it can read, with the same results as evaluating the whole workbook. Most of the
// formulas here are of that kind, each compared after every edit, undo and move of its cells.
#![allow(clippy::unwrap_used)]

use std::cell::Cell;

use ironcalc::base::expressions::types::Area;
use ironcalc::base::{Model, Recalculation, UserModel};
use proptest::prelude::*;
use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};
use zenkai_engine::run_with_engine_stack;

const ROWS: i32 = 12;
const VALUE_COLUMNS: i32 = 3;
const COLUMNS: i32 = 6;
const SHEETS: u32 = 2;

#[derive(Clone, Debug)]
enum Op {
    Set(u32, i32, i32, String),
    Clear(i32, i32, i32, i32),
    // The formula of a cell shared over the rows below it.
    Fill(i32, i32, i32),
    InsertRows(u32, i32, i32),
    DeleteRows(u32, i32, i32),
    InsertColumn(u32, i32),
    DeleteColumn(u32, i32),
    HideRows(u32, i32, i32, bool),
    // The rows from the first one, each sent where its key sorts it.
    Sort(i32, Vec<u8>),
    Define(&'static str),
    Undo,
    Redo,
}

fn letter(column: i32) -> char {
    char::from(b'A' + u8::try_from(column - 1).unwrap())
}

fn reference() -> impl Strategy<Value = String> {
    (1..=ROWS, 1..=COLUMNS, 0..4u8).prop_map(|(row, column, fixed)| {
        let dollar = |bit: u8| if fixed & bit == bit { "$" } else { "" };
        format!("{}{}{}{row}", dollar(1), letter(column), dollar(2))
    })
}

// What INDEX looks in.
fn area() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => (reference(), reference()).prop_map(|(a, b)| format!("{a}:{b}")),
        2 => (1..=COLUMNS).prop_map(|c| format!("{0}:{0}", letter(c))),
        1 => (1..=COLUMNS).prop_map(|c| format!("${0}:${0}", letter(c))),
        1 => reference(),
    ]
}

fn position() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => (0..=6i32).prop_map(|n| n.to_string()),
        2 => reference(),
        1 => Just("ROW()".to_string()),
        1 => Just("COUNT($A:$A)".to_string()),
        1 => reference().prop_map(|a| format!("MATCH({a},$A$1:$A$12,0)")),
    ]
}

fn index() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => (area(), position()).prop_map(|(a, n)| format!("INDEX({a},{n})")),
        1 => (area(), position(), 0..3i32).prop_map(|(a, n, c)| format!("INDEX({a},{n},{c})")),
    ]
}

fn range() -> impl Strategy<Value = String> {
    prop_oneof![
        5 => (reference(), index()).prop_map(|(a, i)| format!("{a}:{i}")),
        2 => (index(), reference()).prop_map(|(i, a)| format!("{i}:{a}")),
        2 => (index(), index()).prop_map(|(a, b)| format!("{a}:{b}")),
        1 => (reference(), reference(), position())
            .prop_map(|(a, b, n)| format!("Sheet2!{a}:INDEX(Sheet2!{b}:$F$12,{n})")),
        // The end is on the sheet of the formula.
        1 => (reference(), index()).prop_map(|(a, i)| format!("Sheet2!{a}:{i}")),
        1 => (reference(), reference()).prop_map(|(a, b)| format!("{a}:({b})")),
        // Followed at every edit.
        1 => (reference(), 0..3i32).prop_map(|(a, n)| format!("{a}:OFFSET({a},{n},1)")),
        1 => reference().prop_map(|a| format!("{a}:cell")),
        1 => Just("filled".to_string()),
    ]
}

fn formula() -> impl Strategy<Value = String> {
    (range(), reference(), 0..14u8).prop_map(|(range, cell, kind)| match kind {
        0..=3 => format!("=SUM({range})"),
        4 => format!("=COUNT({range})+{cell}"),
        5 => format!("=COUNTIF({range},\">\"&{cell})"),
        6 => format!("=COUNTIFS({range},\">2\",$B$1:$B$3,\"<5\")"),
        7 => format!("=SUMIF({range},\">2\",$B$1:$B$4)"),
        8 => format!("=SUMIF($A$1:$A$4,\">2\",{range})"),
        9 => format!("=SUBTOTAL(109,{range})"),
        10 => format!("=SUMPRODUCT(({range}={cell})*1)"),
        11 => format!("=LET(x,{range},SUM(x)+COUNTIF(x,{cell}))"),
        12 => format!("=MAX({range})-IF({cell}>3,MIN({range}),0)"),
        _ => format!("=IFERROR(VLOOKUP({cell},{range},1,FALSE),-1)"),
    })
}

fn input() -> impl Strategy<Value = String> {
    prop_oneof![
        4 => (0..9i32).prop_map(|n| n.to_string()),
        1 => Just("x".to_string()),
        1 => Just(String::new()),
        1 => Just("=1/0".to_string()),
        2 => (reference(), reference()).prop_map(|(a, b)| format!("={a}+{b}")),
        9 => formula(),
    ]
}

fn op() -> impl Strategy<Value = Op> {
    let sheet = || (0..4u32).prop_map(|sheet| sheet / 3);
    let row = || 1..=ROWS;
    prop_oneof![
        8 => (row(), VALUE_COLUMNS + 1..=COLUMNS + 2, formula())
            .prop_map(|(r, c, text)| Op::Set(0, r, c, text)),
        8 => (sheet(), row(), 1..=COLUMNS, input()).prop_map(|(s, r, c, t)| Op::Set(s, r, c, t)),
        6 => (sheet(), row(), 1..=COLUMNS + 2, 0..9i32)
            .prop_map(|(s, r, c, n)| Op::Set(s, r, c, n.to_string())),
        1 => (row(), 1..=COLUMNS, 1..4i32, 1..3i32).prop_map(|(r, c, h, w)| Op::Clear(r, c, h, w)),
        3 => (1..=4i32, VALUE_COLUMNS + 1..=COLUMNS + 2, 4..=20i32)
            .prop_map(|(r, c, rows)| Op::Fill(r, c, rows)),
        1 => (sheet(), row(), 1..3i32).prop_map(|(s, r, n)| Op::InsertRows(s, r, n)),
        1 => (sheet(), row(), 1..3i32).prop_map(|(s, r, n)| Op::DeleteRows(s, r, n)),
        1 => (sheet(), 1..=COLUMNS).prop_map(|(s, c)| Op::InsertColumn(s, c)),
        1 => (sheet(), 1..=COLUMNS).prop_map(|(s, c)| Op::DeleteColumn(s, c)),
        2 => (sheet(), row(), 0..3i32, any::<bool>())
            .prop_map(|(s, r, more, hidden)| Op::HideRows(s, r, r + more, hidden)),
        2 => (1..=4i32, prop::collection::vec(0..5u8, 2..8)).prop_map(|(r, k)| Op::Sort(r, k)),
        1 => prop::sample::select(vec![
            "=Sheet1!$A$1:INDEX(Sheet1!$A:$A,COUNT(Sheet1!$A:$A))",
            "=Sheet1!$A$2:INDEX(Sheet1!$A$1:$C$9,3,2)",
            "=INDEX(Sheet2!$A$1:$C$9,2,1):Sheet2!$B$4",
            "=Sheet1!A1:INDEX(Sheet1!$B$1:$B$9,4)",
        ])
        .prop_map(Op::Define),
        3 => Just(Op::Undo),
        1 => Just(Op::Redo),
    ]
}

fn define(model: &mut UserModel, name: &str, formula: &str) -> Result<(), String> {
    let names = model.get_defined_name_list();
    if names.iter().any(|(defined, _, _)| defined == name) {
        model.update_defined_name(name, None, name, None, formula)
    } else {
        model.new_defined_name(name, None, formula)
    }
}

fn apply(model: &mut UserModel, op: &Op) -> Result<(), String> {
    let area = |row, column, height, width| Area {
        sheet: 0,
        row,
        column,
        width,
        height,
    };
    match op {
        Op::Set(sheet, row, column, text) => model.set_user_input(*sheet, *row, *column, text),
        Op::Clear(row, column, height, width) => {
            model.range_clear_contents(&area(*row, *column, *height, *width))
        }
        Op::Fill(row, column, rows) => {
            // As the fill handle does with a formula the cells cannot share.
            let shared = model.fill_formula((*row, *column), &area(row + 1, *column, *rows, 1));
            if shared? {
                Ok(())
            } else {
                model.auto_fill_rows(&area(*row, *column, 1, 1), row + rows)
            }
        }
        Op::InsertRows(sheet, row, count) => model.insert_rows(*sheet, *row, *count),
        Op::DeleteRows(sheet, row, count) => model.delete_rows(*sheet, *row, *count),
        Op::InsertColumn(sheet, column) => model.insert_columns(*sheet, *column, 1),
        Op::DeleteColumn(sheet, column) => model.delete_columns(*sheet, *column, 1),
        Op::HideRows(sheet, first, last, hidden) => {
            model.set_rows_hidden(*sheet, *first, *last, *hidden)
        }
        Op::Sort(first, keys) => {
            let rows = *first..*first + i32::try_from(keys.len()).unwrap();
            let mut sorted: Vec<(u8, i32)> = keys.iter().copied().zip(rows.clone()).collect();
            sorted.sort_unstable();
            let moves: Vec<(i32, i32)> = sorted.iter().map(|(_, row)| *row).zip(rows).collect();
            let height = i32::try_from(moves.len()).unwrap();
            model.reorder_rows(&area(*first, 1, height, COLUMNS), &moves)
        }
        Op::Define(formula) => define(model, "filled", formula),
        Op::Undo => model.undo(),
        Op::Redo => model.redo(),
    }
}

fn workbook() -> UserModel<'static> {
    let mut model = Model::new_empty("book", "en", "UTC", "en").unwrap();
    model.new_sheet();
    model.new_defined_name("cell", None, "Sheet1!$C$3").unwrap();
    model
        .new_defined_name("filled", None, "Sheet1!$A$1:INDEX(Sheet1!$A:$A,4)")
        .unwrap();
    for sheet in 0..SHEETS {
        for row in 1..=ROWS {
            for column in 1..=VALUE_COLUMNS {
                let value = (row * 7 + column * 3) % 11;
                model
                    .set_user_input(sheet, row, column, value.to_string())
                    .unwrap();
            }
        }
    }
    model.evaluate();
    UserModel::from_model(model)
}

fn compare(model: &UserModel, op: &Op) -> Result<(), TestCaseError> {
    let mut fresh = UserModel::from_bytes(&model.to_bytes(), "en").unwrap();
    fresh.evaluate();
    prop_assert_eq!(fresh.get_model().last_recalculation(), Recalculation::Full);
    let sheets = model.get_model().workbook.worksheets.iter();
    for (sheet, (kept, full)) in (0u32..).zip(sheets.zip(&fresh.get_model().workbook.worksheets)) {
        for (row, column, cell) in full.sheet_data.iter() {
            prop_assert_eq!(
                kept.sheet_data.get(row, column),
                Some(cell),
                "sheet {}, row {}, column {}, {:?} after {:?}",
                sheet,
                row,
                column,
                fresh.get_cell_content(sheet, row, column),
                op
            );
        }
    }
    Ok(())
}

// Six tests, each with its own seed, so that they run at the same time.
#[test]
fn ranges_to_index_match_a_full_evaluation_1() {
    check_random_edits(1);
}

#[test]
fn ranges_to_index_match_a_full_evaluation_2() {
    check_random_edits(2);
}

#[test]
fn ranges_to_index_match_a_full_evaluation_3() {
    check_random_edits(3);
}

#[test]
fn ranges_to_index_match_a_full_evaluation_4() {
    check_random_edits(4);
}

#[test]
fn ranges_to_index_match_a_full_evaluation_5() {
    check_random_edits(5);
}

#[test]
fn ranges_to_index_match_a_full_evaluation_6() {
    check_random_edits(6);
}

// Formulas that read one another nest deeper than the stack of a test holds in an unoptimized
// build.
fn check_random_edits(seed: u8) {
    run_with_engine_stack(move || {
        compare_random_edits(seed);
        Ok(())
    })
    .unwrap();
}

fn compare_random_edits(seed: u8) {
    let config = Config {
        cases: 250,
        failure_persistence: None,
        ..Config::default()
    };
    let rng = TestRng::from_seed(RngAlgorithm::ChaCha, &[seed; 32]);
    let mut runner = TestRunner::new_with_rng(config, rng);
    let (steps, incremental) = (Cell::new(0u32), Cell::new(0u32));
    let result = runner.run(&prop::collection::vec(op(), 2..20), |ops| {
        let mut model = workbook();
        for op in &ops {
            let before = model.get_model().full_evaluations();
            // One refused, such as a write over a part of an array, changes nothing.
            let _refused = apply(&mut model, op);
            steps.set(steps.get() + 1);
            if model.get_model().full_evaluations() == before {
                incremental.set(incremental.get() + 1);
            }
            compare(&model, op)?;
        }
        Ok(())
    });
    if let Err(failure) = result {
        panic!("{failure}");
    }
    assert!(
        incremental.get() * 2 > steps.get(),
        "only {} of {} steps were incremental",
        incremental.get(),
        steps.get()
    );
}

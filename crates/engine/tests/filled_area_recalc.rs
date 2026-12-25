// Spec: a formula filled over many cells is recalculated as one area. Whatever is edited,
// inserted, undone or filled again around it, every cell holds what evaluating the whole
// workbook gives.
#![allow(clippy::unwrap_used)]

use std::cell::Cell as Counter;

use ironcalc::base::cf_types::{CfRuleInput, ValueOperator};
use ironcalc::base::expressions::types::Area;
use ironcalc::base::types::{Color, Dxf, Fill};
use ironcalc::base::{Model, Recalculation, UserModel};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};
use zenkai_engine::run_with_engine_stack;

const ROWS: i32 = 420;
// A to D hold values; the fills go to the columns after them.
const VALUE_COLUMNS: i32 = 4;
const COLUMNS: i32 = 8;

#[derive(Clone, Copy, Debug)]
enum Toward {
    Down,
    Up,
    Right,
}

#[derive(Clone, Debug)]
struct Filled {
    formula: String,
    first: (i32, i32),
    size: (i32, i32),
    toward: Toward,
    with_style: bool,
}

#[derive(Clone, Debug)]
enum Op {
    Fill(Filled),
    // Filled and filled again, or filled and moved, with one evaluation at the end.
    Group(Filled, Box<Op>),
    Set(u32, i32, i32, String),
    Clear(i32, i32, i32, i32),
    InsertRows(u32, i32, i32),
    DeleteRows(u32, i32, i32),
    InsertColumns(i32),
    DeleteColumns(i32),
    HideRows(i32, i32, bool),
    Name(i32),
    Rule,
    Undo,
    Redo,
    Reopen,
}

fn letter(column: i32) -> char {
    char::from(b'A' + u8::try_from(column - 1).unwrap())
}

// Near the top, so that a fill below keeps it in the sheet.
fn cell() -> impl Strategy<Value = String> {
    (1..=12i32, 1..=COLUMNS, 0..6u8).prop_map(|(row, column, fixed)| {
        let (dollar_column, dollar_row) = match fixed {
            0 => ("$", "$"),
            1 => ("$", ""),
            2 => ("", "$"),
            _ => ("", ""),
        };
        format!("{dollar_column}{}{dollar_row}{row}", letter(column))
    })
}

fn formula() -> impl Strategy<Value = String> {
    (cell(), cell(), 0..32u8).prop_map(|(a, b, kind)| match kind {
        0..=5 => format!("={a}*2"),
        6..=8 => format!("={a}+{b}"),
        9 => format!("=IF({a}>3,{b},1)"),
        10 => format!("=SUM({a}:{b})"),
        11 => format!("=SUM($A$1:{a})"),
        12 => format!("=SUM(A:A)+{a}"),
        13 => format!("=SUBTOTAL(109,{a}:{b})"),
        14 => format!("=COUNTIF($A$1:$A$60,{a})"),
        15 => format!("=VLOOKUP({a},$A$1:$D$40,2,FALSE)"),
        16 => format!("=NOW()-NOW()+{a}"),
        17 => format!("=named+{a}"),
        18 => format!("=OFFSET({a},1,0)"),
        19 => format!("=Sheet2!{a}+{b}"),
        20 => "=ROW()".to_string(),
        21 => "=7".to_string(),
        // Stored as a dynamic array that gives one value.
        22 => format!("=SUM(ABS({a}:{b}))"),
        // Reads past the one cell of its range to add.
        23 => format!("=SUMIF({a}:{b},\">3\",{b})"),
        24 => format!("=LET(x,{a},x+SUM({a}:{b}))"),
        // The range in the condition outgrows the one it is compared with.
        25 => format!("=COUNTIF($A$1:$A$60,\">\"&SUM($D$1:{a}))"),
        26 => format!("=SUMIFS($B$1:$B$60,$A$1:$A$60,\"<\"&SUM({a}:$D$90))"),
        27 => format!("=MINIFS($B$1:$B$60,$A$1:$A$60,\">\"&COUNT({a}:$D$1))"),
        28 => format!("=SUM({a}:INDEX($A$1:$D$90,ROW(),2))"),
        29 => format!("=SUM(Sheet2!{a}:INDEX(Sheet2!$A$1:$D$90,COUNT({b})+1,2))"),
        // Each cell reads the one above it, whatever column it is filled in.
        _ => "above".to_string(),
    })
}

fn filled() -> impl Strategy<Value = Filled> {
    (
        formula(),
        (2..=60i32, VALUE_COLUMNS + 1..=COLUMNS),
        (200..=350i32, 1..=2i32),
        prop::sample::select(vec![
            Toward::Down,
            Toward::Down,
            Toward::Down,
            Toward::Up,
            Toward::Right,
        ]),
        any::<bool>(),
    )
        .prop_map(|(formula, first, size, toward, with_style)| Filled {
            formula,
            first,
            size,
            toward,
            with_style,
        })
}

fn input() -> impl Strategy<Value = String> {
    prop_oneof![
        6 => (0..9i32).prop_map(|n| n.to_string()),
        1 => Just("x".to_string()),
        3 => formula().prop_map(|text| text.replace("above", "=E9")),
        1 => (VALUE_COLUMNS + 1..=COLUMNS)
            .prop_map(|column| format!("=SUM({0}:{0})", letter(column))),
        1 => (1..=ROWS, 1..=COLUMNS).prop_map(|(row, column)| format!("={}{row}", letter(column))),
        1 => Just("=SEQUENCE(3)".to_string()),
    ]
}

fn edit() -> impl Strategy<Value = Op> {
    prop_oneof![
        8 => (0..5u32, 1..=ROWS, 1..=COLUMNS, input())
            .prop_map(|(sheet, row, column, text)| Op::Set(sheet / 4, row, column, text)),
        2 => (1..=ROWS, 1..=COLUMNS, 1..=300i32, 1..=2i32)
            .prop_map(|(row, column, rows, columns)| Op::Clear(row, column, rows, columns)),
        3 => (0..4u32, 1..=ROWS, 1..=3i32).prop_map(|(s, at, n)| Op::InsertRows(s / 3, at, n)),
        3 => (0..4u32, 1..=ROWS, 1..=3i32).prop_map(|(s, at, n)| Op::DeleteRows(s / 3, at, n)),
        1 => (1..=COLUMNS).prop_map(Op::InsertColumns),
        1 => (1..=COLUMNS).prop_map(Op::DeleteColumns),
        2 => (1..=ROWS, 0..60i32, any::<bool>())
            .prop_map(|(first, more, hidden)| Op::HideRows(first, first + more, hidden)),
        1 => (1..=9i32).prop_map(Op::Name),
        1 => Just(Op::Rule),
    ]
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        6 => filled().prop_map(Op::Fill),
        1 => (filled(), filled())
            .prop_map(|(first, second)| Op::Group(first, Box::new(Op::Fill(second)))),
        1 => (filled(), edit()).prop_map(|(first, second)| Op::Group(first, Box::new(second))),
        8 => edit(),
        5 => Just(Op::Undo),
        3 => Just(Op::Redo),
        1 => Just(Op::Reopen),
    ]
}

fn fill(model: &mut UserModel, filled: &Filled) -> Result<(), String> {
    let (row, column) = filled.first;
    let (height, width) = filled.size;
    let source = match filled.toward {
        Toward::Down => (row - 1, column),
        Toward::Up => (row + height, column),
        Toward::Right => (row, column - 1),
    };
    let formula = match filled.formula.as_str() {
        "above" if source.0 == 1 => "=1".to_string(),
        "above" => format!("={}{}+1", letter(source.1), source.0 - 1),
        formula => formula.to_string(),
    };
    model.set_user_input(0, source.0, source.1, &formula)?;
    let target = Area {
        sheet: 0,
        row,
        column,
        width,
        height,
    };
    // A refusal, such as an array in the way or a reference out of the sheet, writes nothing.
    if filled.with_style {
        model.fill_formula_and_style(source, &target)?;
    } else {
        model.fill_formula(source, &target)?;
    }
    Ok(())
}

fn red() -> Dxf {
    Dxf {
        fill: Some(Fill {
            color: Color::Rgb("#FF0000".to_string()),
        }),
        ..Dxf::default()
    }
}

fn rule() -> CfRuleInput {
    CfRuleInput::CellIs {
        operator: ValueOperator::GreaterThan,
        formula: "$E$30".to_string(),
        formula2: None,
        format: red(),
        stop_if_true: false,
    }
}

// An edit the model refuses changes nothing, which the comparison after it checks.
fn apply(model: &mut UserModel<'static>, op: &Op) -> Result<(), String> {
    match op {
        Op::Fill(filled) => fill(model, filled),
        Op::Group(filled, then) => {
            model.begin_edit_group()?;
            let done = fill(model, filled).and_then(|()| apply(model, then));
            model.end_edit_group()?;
            done
        }
        Op::Set(sheet, row, column, text) => model.set_user_input(*sheet, *row, *column, text),
        Op::Clear(row, column, height, width) => model.range_clear_contents(&Area {
            sheet: 0,
            row: *row,
            column: *column,
            width: *width,
            height: *height,
        }),
        Op::InsertRows(sheet, at, count) => model.insert_rows(*sheet, *at, *count),
        Op::DeleteRows(sheet, at, count) => model.delete_rows(*sheet, *at, *count),
        Op::InsertColumns(at) => model.insert_columns(0, *at, 1),
        Op::DeleteColumns(at) => model.delete_columns(0, *at, 1),
        Op::HideRows(first, last, hidden) => model.set_rows_hidden(0, *first, *last, *hidden),
        Op::Name(row) => {
            let (named, scope) = ("named", None);
            let new = format!("Sheet1!$A${row}");
            model.update_defined_name(named, scope, named, scope, &new)
        }
        Op::Rule => model.add_conditional_formatting(0, "C5:F300", rule()),
        Op::Undo => model.undo(),
        Op::Redo => model.redo(),
        Op::Reopen => {
            *model = UserModel::from_bytes_with_history(&model.to_bytes_with_history()?, "en")?;
            model.evaluate();
            Ok(())
        }
    }
}

fn workbook() -> UserModel<'static> {
    let mut model = Model::new_empty("book", "en", "UTC", "en").unwrap();
    model.new_sheet();
    model
        .new_defined_name("named", None, "Sheet1!$A$2")
        .unwrap();
    for row in 1..=ROWS {
        for column in 1..=VALUE_COLUMNS {
            let value = (row * 7 + column * 3) % 11;
            model
                .set_user_input(0, row, column, value.to_string())
                .unwrap();
        }
    }
    for row in 1..=20 {
        model
            .set_user_input(1, row, 1, format!("=Sheet1!E{row}+1"))
            .unwrap();
    }
    model.evaluate();
    UserModel::from_model(model)
}

fn compare(model: &UserModel) -> Result<(), TestCaseError> {
    let mut fresh = UserModel::from_bytes(&model.to_bytes(), "en").unwrap();
    fresh.evaluate();
    prop_assert_eq!(fresh.get_model().last_recalculation(), Recalculation::Full);
    let sheets = model.get_model().workbook.worksheets.iter();
    for (sheet, (kept, full)) in (0u32..).zip(sheets.zip(&fresh.get_model().workbook.worksheets)) {
        if kept.sheet_data == full.sheet_data {
            continue;
        }
        for (row, column, cell) in full.sheet_data.iter() {
            prop_assert_eq!(
                kept.sheet_data.get(row, column),
                Some(cell),
                "sheet {}, row {}, column {}, {:?}",
                sheet,
                row,
                column,
                fresh.get_cell_content(sheet, row, column)
            );
        }
        prop_assert!(false, "sheet {} has cells the other lacks", sheet);
    }
    let style = |model: &UserModel, row, column| {
        let style = model
            .get_model()
            .get_extended_style_for_cell(0, row, column);
        format!("{:?}", style.unwrap())
    };
    for row in (1..=ROWS).step_by(23) {
        for column in 1..=COLUMNS {
            prop_assert_eq!(style(model, row, column), style(&fresh, row, column));
        }
    }
    Ok(())
}

// A formula can read one after another every cell of a fill, which an unoptimized build
// evaluates deeper than the stack of a test holds.
#[test]
fn a_filled_area_holds_what_a_full_evaluation_gives_after_any_edit() {
    run_with_engine_stack(|| {
        check_random_edits();
        Ok(())
    })
    .unwrap();
}

// Values 1 to 100 in A and B, nothing in D.
fn hundred_values() -> UserModel<'static> {
    let mut model = Model::new_empty("book", "en", "UTC", "en").unwrap();
    for row in 1..=100 {
        for column in 1..=2 {
            model
                .set_user_input(0, row, column, row.to_string())
                .unwrap();
        }
    }
    model.evaluate();
    UserModel::from_model(model)
}

#[test]
fn a_condition_over_a_range_that_grows_past_the_others_is_recalculated() {
    for formula in [
        "=COUNTIF($A$1:$A$100,\">\"&SUM($D$1:$D1))",
        "=COUNTIFS($A$1:$A$100,\">\"&SUM($D$1:$D1))",
        "=SUMIF($A$1:$A$100,\">\"&SUM($D$1:$D1))",
        "=SUMIF($A$1:$A$100,\">\"&SUM($D$1:$D1),$B$1:$B$100)",
        "=SUMIFS($B$1:$B$100,$A$1:$A$100,\">\"&SUM($D$1:$D1))",
        "=AVERAGEIF($A$1:$A$100,\">\"&SUM($D$1:$D1))",
        "=AVERAGEIFS($B$1:$B$100,$A$1:$A$100,\">\"&SUM($D$1:$D1))",
        "=MINIFS($B$1:$B$100,$A$1:$A$100,\">\"&SUM($D$1:$D1))",
        "=MAXIFS($B$1:$B$100,$A$1:$A$100,\"<=\"&SUM($D$1:$D1))",
    ] {
        let mut model = hundred_values();
        model.set_user_input(0, 1, 7, formula).unwrap();
        let target = Area {
            sheet: 0,
            row: 2,
            column: 7,
            width: 1,
            height: 399,
        };
        assert!(model.fill_formula((1, 7), &target).unwrap());
        let shown = |model: &UserModel| -> Vec<String> {
            (1..=400)
                .map(|row| model.get_formatted_cell_value(0, row, 7).unwrap())
                .collect()
        };
        let before = shown(&model);
        model.set_user_input(0, 200, 4, "50").unwrap();
        let mut fresh = UserModel::from_bytes(&model.to_bytes(), "en").unwrap();
        fresh.evaluate();
        let expected = shown(&fresh);
        assert_eq!(expected[198], before[198], "{formula}");
        assert_ne!(expected[199], before[199], "{formula}");
        assert_eq!(shown(&model), expected, "{formula}");
    }
}

#[test]
fn a_rule_over_a_range_that_grows_past_the_others_is_evaluated_again() {
    let mut model = hundred_values();
    let rule = CfRuleInput::Formula {
        formula: "=COUNTIF($A$1:$A$100,\">\"&SUM($D$1:$D1))=50".to_string(),
        format: red(),
        stop_if_true: false,
    };
    model
        .add_conditional_formatting(0, "G1:G400", rule)
        .unwrap();
    model.set_user_input(0, 200, 4, "50").unwrap();
    let mut fresh = UserModel::from_bytes(&model.to_bytes(), "en").unwrap();
    fresh.evaluate();
    let styles = |model: &UserModel| -> Vec<String> {
        (1..=400)
            .map(|row| {
                let style = model.get_model().get_extended_style_for_cell(0, row, 7);
                format!("{:?}", style.unwrap())
            })
            .collect()
    };
    let expected = styles(&fresh);
    assert_ne!(expected[198], expected[199]);
    assert_eq!(styles(&model), expected);
}

fn check_random_edits() {
    let incremental = Counter::new(0);
    let cases = 96;
    let config = Config {
        cases,
        source_file: Some(file!()),
        max_shrink_iters: 400,
        ..Config::default()
    };
    TestRunner::new(config)
        .run(&prop::collection::vec(op(), 3..14), |ops| {
            let mut model = workbook();
            for op in &ops {
                let before = model.get_model().full_evaluations();
                let _refused = apply(&mut model, op);
                let filled = matches!(op, Op::Fill(_) | Op::Group(..));
                if filled && model.get_model().full_evaluations() == before {
                    incremental.set(incremental.get() + 1);
                }
                compare(&model)?;
            }
            Ok(())
        })
        .unwrap();
    assert!(
        incremental.get() > cases,
        "only {} fills evaluated what they reach",
        incremental.get()
    );
}

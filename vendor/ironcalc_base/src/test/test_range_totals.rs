#![allow(clippy::unwrap_used)]

use crate::cell::CellValue;
use crate::cf_types::CfRuleInput;
use crate::types::{Color, Dxf, Fill};
use crate::{Recalculation, UserModel};

const ROWS: i32 = 1300;
const COLUMNS: i32 = 7;

struct Random(u64);

impl Random {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % bound
    }

    fn row(&mut self) -> i32 {
        self.below(ROWS as usize) as i32 + 1
    }
}

// Cycles, spills and errors take about one cell per workbook, or no total would be a number.
fn data(random: &mut Random) -> String {
    match random.below(8000) {
        0 => format!("=C{}", random.below(40) + 1),
        1 => "=SEQUENCE(2)".to_string(),
        // Read as an infinite number once and as #NUM! from then on.
        2 => "=1E308*F1*10".to_string(),
        3..=99 => "x".to_string(),
        100..=199 => "TRUE".to_string(),
        200..=299 => "-0".to_string(),
        300..=599 => format!("=F{}*0.1", random.below(9) + 1),
        600..=1200 => String::new(),
        _ => format!(
            "{}.{}",
            random.below(20000) as i32 - 10000,
            random.below(999)
        ),
    }
}

fn total(random: &mut Random) -> String {
    let functions = ["SUM", "AVERAGE", "MIN", "MAX", "COUNT", "COUNTA"];
    let function = functions[random.below(functions.len())];
    let first = [1, 1, 100][random.below(3)];
    let last = 1150 + random.below(150) as i32;
    let columns = [("A", "A"), ("B", "B"), ("A", "B")][random.below(3)];
    let (left, right) = columns;
    match random.below(6) {
        0 => format!("={function}({left}:{right})"),
        1 => format!("={function}(0,{left}{first}:{right}{last},F2)"),
        2 => format!("=F1/{function}(${left}${first}:{right}{last})"),
        _ => format!("={function}(${left}${first}:{right}{last})"),
    }
}

fn set_both(models: &mut [UserModel; 2], row: i32, column: i32, value: &str) {
    for model in models {
        // Refused over part of an array, in both alike.
        let _ = model.set_user_input(0, row, column, value);
    }
}

fn cells(model: &UserModel) -> Vec<String> {
    let mut cells = Vec::new();
    for row in 1..=ROWS + 5 {
        for column in 1..=COLUMNS {
            let value = model
                .get_model()
                .get_cell_value_by_index(0, row, column)
                .unwrap();
            cells.push(match value {
                CellValue::Number(number) => {
                    format!("R{row}C{column} {number} {:x}", number.to_bits())
                }
                other => format!("R{row}C{column} {other:?}"),
            });
        }
    }
    cells
}

fn assert_same(models: &[UserModel; 2], after: &str) {
    let [shared, read] = models;
    for (shared, read) in cells(shared).iter().zip(cells(read)) {
        assert_eq!(*shared, read, "{after}");
    }
    for row in 1..=40 {
        let [shared, read] = models.each_ref().map(|model| {
            model
                .get_model()
                .get_extended_style_for_cell(0, row, 6)
                .unwrap()
                .style
        });
        assert_eq!(shared, read, "style of F{row} {after}");
    }
}

fn models() -> [UserModel<'static>; 2] {
    let mut models = [(); 2].map(|_| UserModel::new_empty("model", "en", "UTC", "en").unwrap());
    models[1].model.range_totals.set_enabled(false);
    models
}

fn above_average() -> CfRuleInput {
    CfRuleInput::Formula {
        formula: "=F1>AVERAGE($F$1:$F$1100)+SUM(A:A)*0".to_string(),
        format: Dxf {
            fill: Some(Fill {
                color: Color::Rgb("#FF0000".to_string()),
            }),
            ..Dxf::default()
        },
        stop_if_true: false,
    }
}

#[test]
fn shared_totals_match_reading_every_cell() {
    for seed in 0..10 {
        let mut random = Random(seed);
        let mut models = models();
        models.iter_mut().for_each(UserModel::pause_evaluation);
        for row in 1..=ROWS {
            for column in 1..=2 {
                let value = data(&mut random);
                set_both(&mut models, row, column, &value);
            }
        }
        for row in 1..=40 {
            for column in 3..=5 {
                set_both(&mut models, row, column, &total(&mut random));
            }
            set_both(&mut models, row, 6, &format!("{row}.3"));
        }
        for row in 1000..=1100 {
            set_both(&mut models, row, 7, &format!("=SUM($A$2:A{row})"));
        }
        for model in &mut models {
            model
                .add_conditional_formatting(0, "F1:F40", above_average())
                .unwrap();
            model.resume_evaluation();
            model.evaluate();
        }
        assert_same(&models, &format!("seed {seed}"));
        for _ in 0..6 {
            let (row, column, value) = match random.below(4) {
                0 => (random.below(9) as i32 + 1, 6, "4.4".to_string()),
                1 => (random.row(), 1, "=1/0".to_string()),
                _ => (random.row(), random.below(2) as i32 + 1, data(&mut random)),
            };
            set_both(&mut models, row, column, &value);
            let after = format!("seed {seed}, R{row}C{column} set to {value}");
            assert_same(&models, &after);
        }
    }
}

// The total of A:A is first read before the spill below it has its rows.
#[test]
fn a_spill_into_a_range_read_before_is_seen() {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model.pause_evaluation();
    for row in 1..=1100 {
        model.set_user_input(0, row, 1, "1").unwrap();
    }
    model
        .set_user_input(0, 1, 2, "=SEQUENCE(SUM(A1:A1200)*0+2)")
        .unwrap();
    model.set_user_input(0, 1101, 1, "=SEQUENCE(D1)").unwrap();
    model.set_user_input(0, 1, 3, "=SUM(A:A)").unwrap();
    model.set_user_input(0, 2, 3, "=SUM(A1:A1200)").unwrap();
    model.set_user_input(0, 1, 4, "3").unwrap();
    model.resume_evaluation();
    model.evaluate();
    let sums =
        |model: &UserModel| [1, 2].map(|row| model.get_formatted_cell_value(0, row, 3).unwrap());
    assert_eq!(sums(&model), ["1106", "1106"]);
    model.set_user_input(0, 1, 4, "5").unwrap();
    assert_eq!(sums(&model), ["1115", "1115"]);
    model.set_user_input(0, 1, 4, "1").unwrap();
    assert_eq!(sums(&model), ["1101", "1101"]);
}

// Not one of the two zeros is compared with the other out of the order of the cells.
#[test]
fn the_sign_of_zero_is_the_one_of_reading_every_cell() {
    let mut models = models();
    models.iter_mut().for_each(UserModel::pause_evaluation);
    for row in 1..=1100 {
        let value = ["-0", "0", "=-F1"][row as usize % 3];
        set_both(&mut models, row, 1, value);
    }
    let formulas = [
        "=MAX(0,A1:A1100)",
        "=MAX(F1,A1:A1100)",
        "=MIN(0,A1:A1100)",
        "=MIN(A1:A1100,0)",
        "=MAX(A2:A1100)",
        "=SUM(A1:A1100)",
    ];
    for (row, formula) in (1..).zip(formulas) {
        set_both(&mut models, row, 3, formula);
    }
    for model in &mut models {
        model.resume_evaluation();
        model.evaluate();
    }
    assert_same(&models, "of zeros");
}

// Inserting rows changes A700 through F1, and the totals above it are the first to read it.
#[test]
fn an_inserted_or_deleted_row_evaluates_with_totals_of_its_own() {
    let mut models = models();
    models.iter_mut().for_each(UserModel::pause_evaluation);
    for row in 1..=1100 {
        set_both(&mut models, row, 1, &format!("{row}.1"));
    }
    set_both(&mut models, 1, 6, "=ROWS(A1:A900)");
    set_both(&mut models, 700, 1, "=F1");
    let formulas = [
        "=SUM(A1:A1100)",
        "=AVERAGE(A1:A1100)",
        "=MAX(A1:A1100)",
        "=COUNT(A1:A1090)",
        "=SUM(A:A)",
    ];
    for (row, formula) in (1..).zip(formulas) {
        set_both(&mut models, row, 3, formula);
    }
    for row in 1050..=1100 {
        set_both(&mut models, row, 7, &format!("=SUM($A$1:A{row})"));
    }
    for model in &mut models {
        model.resume_evaluation();
        model.evaluate();
    }
    assert_same(&models, "at first");
    type Step = fn(&mut UserModel) -> Result<(), String>;
    let steps: [(&str, Step); 6] = [
        ("insert", |model| model.insert_rows(0, 500, 2)),
        ("undo of the insert", |model| model.undo()),
        ("redo of the insert", |model| model.redo()),
        ("delete", |model| model.delete_rows(0, 800, 3)),
        ("undo of the delete", |model| model.undo()),
        ("redo of the delete", |model| model.redo()),
    ];
    for (name, step) in steps {
        for model in &mut models {
            step(model).unwrap();
            assert_eq!(
                model.get_model().last_recalculation(),
                Recalculation::Incremental,
                "{name}"
            );
        }
        assert_same(&models, name);
    }
    let edited = cells(&models[0]);
    models[0].model.evaluate();
    assert_eq!(edited, cells(&models[0]));
}

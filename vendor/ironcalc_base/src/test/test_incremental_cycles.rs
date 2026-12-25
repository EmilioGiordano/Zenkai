#![allow(clippy::unwrap_used)]

use crate::incremental::{circular_cells_fit, MAX_CIRCULAR_CELLS};
use crate::{Recalculation, UserModel};

const ROWS: i32 = 12;
const COLUMNS: i32 = 8;

fn texts(model: &UserModel) -> Vec<String> {
    let mut texts = Vec::new();
    for row in 1..=ROWS {
        for column in 1..=COLUMNS {
            texts.push(model.get_formatted_cell_value(0, row, column).unwrap());
        }
    }
    texts
}

fn assert_matches_full_evaluation(model: &UserModel) {
    let mut fresh = UserModel::from_bytes(&model.to_bytes(), "en").unwrap();
    fresh.evaluate();
    assert_eq!(fresh.get_model().last_recalculation(), Recalculation::Full);
    assert_eq!(texts(model), texts(&fresh));
}

fn mode(model: &UserModel) -> Recalculation {
    model.get_model().last_recalculation()
}

// C1 and C2 read each other; D1 and E1 read the cycle; A1 and A2 have nothing to do with it.
fn model_with_a_cycle() -> UserModel<'static> {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model.set_user_input(0, 1, 1, "1").unwrap();
    model.set_user_input(0, 2, 1, "=A1*2").unwrap();
    model.set_user_input(0, 1, 4, "=C1*2").unwrap();
    model.set_user_input(0, 1, 5, "=IFERROR(C2,5)").unwrap();
    model.set_user_input(0, 1, 3, "=C2+1").unwrap();
    model.set_user_input(0, 2, 3, "=C1+1").unwrap();
    assert!(model.get_model().circular_hits > 0);
    assert_eq!(mode(&model), Recalculation::Full);
    model
}

#[test]
fn edits_away_from_a_cycle_are_incremental() {
    let mut model = model_with_a_cycle();
    model.set_user_input(0, 1, 1, "5").unwrap();
    assert_eq!(mode(&model), Recalculation::Incremental);
    assert_eq!(model.get_formatted_cell_value(0, 2, 1).unwrap(), "10");
    assert_eq!(model.get_formatted_cell_value(0, 1, 3).unwrap(), "#CIRC!");
    assert_matches_full_evaluation(&model);
}

#[test]
fn edits_that_change_or_read_a_cycle_are_evaluated_in_full() {
    let mut model = model_with_a_cycle();
    // Reads the cycle, and sorts before the cell the cycle was found at.
    model.set_user_input(0, 1, 2, "=C2").unwrap();
    assert_eq!(mode(&model), Recalculation::Full);
    assert_matches_full_evaluation(&model);

    model.set_user_input(0, 1, 4, "7").unwrap();
    assert_eq!(mode(&model), Recalculation::Full);
    assert_matches_full_evaluation(&model);

    model.set_user_input(0, 2, 3, "3").unwrap();
    assert_eq!(mode(&model), Recalculation::Full);
    assert_eq!(model.get_formatted_cell_value(0, 1, 3).unwrap(), "4");
    assert_matches_full_evaluation(&model);

    model.set_user_input(0, 1, 1, "6").unwrap();
    assert_eq!(mode(&model), Recalculation::Incremental);
    assert_matches_full_evaluation(&model);
}

#[test]
fn a_formula_reading_at_run_time_beside_a_cycle_forces_a_full_evaluation() {
    let mut model = model_with_a_cycle();
    model.set_user_input(0, 5, 6, "=INDIRECT(\"C1\")").unwrap();
    model.set_user_input(0, 1, 1, "2").unwrap();
    assert_eq!(mode(&model), Recalculation::Full);
    assert_matches_full_evaluation(&model);
}

#[test]
fn volatile_formulas_that_read_nothing_do_not_force_a_full_evaluation() {
    let mut model = model_with_a_cycle();
    model.set_user_input(0, 5, 6, "=TODAY()-TODAY()").unwrap();
    model.set_user_input(0, 6, 6, "=RAND()*0").unwrap();
    model.set_user_input(0, 1, 1, "2").unwrap();
    assert_eq!(mode(&model), Recalculation::Incremental);
    assert_matches_full_evaluation(&model);
    model.set_user_input(0, 1, 1, "3").unwrap();
    assert_eq!(mode(&model), Recalculation::Incremental);
    assert_matches_full_evaluation(&model);
}

#[test]
fn a_volatile_formula_reading_a_cycle_is_evaluated_in_full() {
    let mut model = model_with_a_cycle();
    model.set_user_input(0, 5, 6, "=NOW()*0+C1").unwrap();
    model.set_user_input(0, 1, 1, "2").unwrap();
    assert_eq!(mode(&model), Recalculation::Full);
    assert_matches_full_evaluation(&model);
}

#[test]
fn the_cycle_cells_kept_have_a_limit() {
    assert!(circular_cells_fit(0));
    assert!(circular_cells_fit(MAX_CIRCULAR_CELLS));
    assert!(!circular_cells_fit(MAX_CIRCULAR_CELLS + 1));
}

struct Random(u64);

impl Random {
    fn below(&mut self, bound: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % bound
    }

    fn cell(&mut self) -> String {
        let column = char::from(b'A' + u8::try_from(self.below(6)).unwrap());
        format!("{column}{}", 1 + self.below(8))
    }

    fn input(&mut self) -> String {
        match self.below(10) {
            0..=2 => self.below(10).to_string(),
            3 => "x".to_string(),
            4 => String::new(),
            5 => format!("={}+{}", self.cell(), self.cell()),
            6 => format!("=IFERROR({},5)", self.cell()),
            7 => format!("=SUM({}:{})", self.cell(), self.cell()),
            8 => format!("=SEQUENCE(MAX(1,MIN(3,{})))", self.cell()),
            _ => format!("={}*2", self.cell()),
        }
    }
}

#[test]
fn random_edits_with_cycles_and_spills_match_a_full_evaluation() {
    for seed in 0..40u64 {
        let mut random = Random(seed);
        let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
        // Plain cells that nothing reads, as in a workbook of mostly data.
        for row in 1..=ROWS {
            model.set_user_input(0, row, 8, &row.to_string()).unwrap();
        }
        for _ in 0..30 {
            let row = 1 + i32::try_from(random.below(8)).unwrap();
            let column = 1 + i32::try_from(random.below(6)).unwrap();
            let input = random.input();
            // A write over part of an array is refused; the model is left as it was.
            let _refused = model.set_user_input(0, row, column, &input);
            if random.below(6) == 0 {
                let _nothing_to_undo = model.undo();
            }
            assert_matches_full_evaluation(&model);
        }
    }
}

fn put(model: &mut UserModel, cells: &[(i32, i32, &str)]) {
    let inputs = cells
        .iter()
        .map(|(row, column, text)| (*row, *column, text.to_string()));
    model.set_user_inputs(0, inputs).unwrap();
}

// C6 and E4 read each other, and E4 reads the broken reference of B4 before it reads C6.
#[test]
fn a_cycle_that_reads_a_broken_reference_matches_a_full_evaluation() {
    let broken: Vec<(i32, i32, &str)> = (1..=7).map(|row| (row, 2, "=SUBTOTAL(9,#REF!)")).collect();
    let mut steps = Vec::new();
    let mut differs = false;
    for with_a_spill in [true, false] {
        for (in_one_edit, undone) in [(true, false), (false, false), (true, true), (false, true)] {
            let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
            put(&mut model, &[(6, 3, "=SUM(ABS(C4:E1))")]);
            put(&mut model, &[(1, 3, "=SUBTOTAL(9,B7:A8)")]);
            if with_a_spill {
                put(&mut model, &[(7, 2, "=SEQUENCE(1,MAX(1,MIN(3,E1)))")]);
            }
            let mut edits = vec![
                vec![(4, 5, "=#REF!*2"), (5, 5, "=#REF!*2")],
                vec![(4, 5, "=SUM(ABS(C4:A6))")],
            ];
            if in_one_edit {
                edits.push(broken.clone());
            } else {
                edits.extend(broken.iter().map(|cell| vec![*cell]));
            }
            for (step, edit) in edits.iter().enumerate() {
                put(&mut model, edit);
                if undone {
                    model.undo().unwrap();
                    model.redo().unwrap();
                }
                let mut fresh = UserModel::from_bytes(&model.to_bytes(), "en").unwrap();
                fresh.evaluate();
                let shown = |model: &UserModel| {
                    [(1, 3), (4, 5), (6, 3), (7, 2)]
                        .map(|(row, column)| model.get_formatted_cell_value(0, row, column))
                        .map(Result::unwrap)
                };
                differs |= texts(&model) != texts(&fresh);
                steps.push(format!(
                    "spill {with_a_spill}, one edit {in_one_edit}, undone {undone}, step {step}, {:?}: C1 E4 C6 B7 {:?}, in full {:?}",
                    mode(&model),
                    shown(&model),
                    shown(&fresh),
                ));
            }
        }
    }
    assert!(!differs, "{}", steps.join("\n"));
}

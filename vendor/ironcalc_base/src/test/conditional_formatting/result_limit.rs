use crate::cf_room::offered;
use crate::cf_runs::{forced, TRIED_PER_CHANGED_CELL};
use crate::cf_types::{CfRuleInput, ValueOperator};
use crate::test::util::new_empty_model;
use crate::types::Dxf;
use crate::{Model, Recalculation, UserModel};

use super::incremental::{
    cell_is, formula, model_without_circles, rules, styles, Random, COLUMNS, ROWS, SHEETS,
};

// More than the rules of these tests take.
const PLENTY: u64 = 1 << 20;

fn within(workbook: &[u8], limit: u64) -> UserModel<'static> {
    let mut model = UserModel::from_bytes(workbook, "en").unwrap();
    model.limit_conditional_formatting(limit);
    model.evaluate();
    model
}

// The smallest limit that leaves no rule out.
fn least(workbook: &[u8]) -> u64 {
    let plenty = within(workbook, PLENTY);
    assert_eq!(plenty.conditional_formatting_rules_left_out(), 0);
    let (mut too_little, mut enough) = (0, PLENTY);
    while enough - too_little > 1 {
        let middle = too_little + (enough - too_little) / 2;
        match within(workbook, middle).conditional_formatting_rules_left_out() {
            0 => enough = middle,
            _ => too_little = middle,
        }
    }
    enough
}

// What the rules give to each cell, without the first `left_out` of each sheet, the ones of the
// lowest priority.
fn results(model: &Model, left_out: impl Fn(u32) -> usize) -> Vec<String> {
    let mut results = Vec::new();
    for sheet in 0..SHEETS {
        let left_out = left_out(sheet);
        for row in 1..=ROWS {
            for column in 1..=COLUMNS {
                let mut cell = model.every_cf_result(sheet, row, column);
                cell.retain(|(at, ..)| *at >= left_out);
                results.push(format!("{cell:?}"));
            }
        }
    }
    results
}

// The same workbook without the rules that `model` left out.
fn without_the_ones_left_out(model: &UserModel) -> UserModel<'static> {
    let mut fewer = Model::from_bytes(&model.to_bytes(), "en").unwrap();
    for sheet in 0..SHEETS {
        let rules = &mut fewer.workbook.worksheets[sheet as usize].conditional_formatting;
        rules.sort_by_key(|rule| rule.priority);
        rules.drain(..model.get_model().cf_rules_left_out_of(sheet));
    }
    fewer.evaluate();
    UserModel::from_model(fewer)
}

// Each rule is kept whole or not at all, and none is kept after one that was left out.
fn assert_only_the_weakest_are_missing(model: &UserModel, unlimited: &UserModel, what: &str) {
    let (limited, unlimited) = (model.get_model(), unlimited.get_model());
    assert_eq!(unlimited.conditional_formatting_rules_left_out(), 0);
    assert_eq!(
        results(limited, |_| 0),
        results(unlimited, |sheet| limited.cf_rules_left_out_of(sheet)),
        "{what}"
    );
    for (sheet, expected) in limited
        .workbook
        .worksheets
        .iter()
        .zip(&unlimited.workbook.worksheets)
    {
        assert_eq!(
            sheet.conditional_formatting, expected.conditional_formatting,
            "{what}"
        );
    }
}

#[test]
fn a_workbook_within_the_limit_is_shown_as_without_one() {
    for seed in 0..4 {
        let workbook = model_without_circles(seed).to_bytes();
        let unlimited = within(&workbook, u64::MAX);
        let least = least(&workbook);
        let limited = within(&workbook, least);
        assert_eq!(limited.conditional_formatting_rules_left_out(), 0);
        assert_only_the_weakest_are_missing(&limited, &unlimited, "nothing is missing");
        assert_eq!(styles(&limited), styles(&unlimited));
        let over = within(&workbook, least - 1);
        assert_ne!(over.conditional_formatting_rules_left_out(), 0);
    }
}

#[test]
fn the_results_are_counted_as_what_they_take() {
    for seed in 0..8 {
        let model = within(&model_without_circles(seed).to_bytes(), u64::MAX);
        let (counted, allocated) = model.get_model().cf_counted_and_allocated_bytes();
        assert_ne!(counted, 0);
        assert_eq!(counted, allocated, "seed {seed}");
    }
}

// Each rule over the same cells has its own results, and they share the places of the cells.
#[test]
fn ten_rules_over_the_same_cells_take_less_than_ten_times_what_one_does() {
    let counted = |rules: usize| {
        let mut model = new_empty_model();
        for row in 1..=1000 {
            model.set_user_input(0, row, 1, "1".to_string()).unwrap();
        }
        for _ in 0..rules {
            let positive = cell_is(ValueOperator::GreaterThan, "0", None);
            model
                .add_conditional_formatting(0, "A1:A1000", positive)
                .unwrap();
        }
        model.evaluate();
        let (counted, allocated) = model.cf_counted_and_allocated_bytes();
        assert_eq!(counted, allocated, "{rules} rules");
        counted
    };
    let (one, ten) = (counted(1), counted(10));
    assert!(ten > 5 * one && ten < 8 * one, "{one} and {ten}");
}

#[test]
fn results_given_back_do_not_keep_their_memory() {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    for _ in 0..40 {
        let positive = cell_is(ValueOperator::GreaterThan, "$C$1", None);
        model
            .add_conditional_formatting(0, "A1:A1000", positive)
            .unwrap();
    }
    for range in ["A1:A1000", "B1:B1000"] {
        let positive = cell_is(ValueOperator::GreaterThan, "0", None);
        model
            .add_conditional_formatting(0, range, positive)
            .unwrap();
    }
    let counted_and_allocated = |model: &UserModel| {
        let (counted, allocated) = model.get_model().cf_counted_and_allocated_bytes();
        assert!(allocated >= counted);
        assert!(allocated <= 2 * counted, "{allocated} for {counted}");
        counted
    };
    let fill = |column: i32, rows: i32, input: &str| {
        let inputs = (1..=rows).map(|row| (row, column, input.to_string()));
        inputs.collect::<Vec<_>>()
    };
    model.set_user_input(0, 1, 3, "0").unwrap();
    for column in 1..=2 {
        model.set_user_inputs(0, fill(column, 1000, "1")).unwrap();
    }
    let all = counted_and_allocated(&model);
    // Forty rules give nothing more, in the cells where two go on.
    model.set_user_input(0, 1, 3, "1").unwrap();
    assert!(counted_and_allocated(&model) < all / 10);
    for (column, rows) in [(1, 990), (2, 700), (2, 999), (1, 1000), (2, 1000)] {
        model.set_user_inputs(0, fill(column, rows, "0")).unwrap();
        counted_and_allocated(&model);
        assert_eq!(
            model.get_model().last_recalculation(),
            Recalculation::Incremental
        );
    }
}

#[test]
fn past_the_limit_the_rules_of_lowest_priority_are_left_out_whole() {
    for seed in 0..4 {
        let workbook = model_without_circles(seed).to_bytes();
        let unlimited = within(&workbook, u64::MAX);
        let least = least(&workbook);
        for part in 0..16 {
            let what = format!("seed {seed}, {part} parts of 16");
            let limited = within(&workbook, least * part / 16);
            assert_ne!(limited.conditional_formatting_rules_left_out(), 0, "{what}");
            assert_only_the_weakest_are_missing(&limited, &unlimited, &what);
            let fewer = without_the_ones_left_out(&limited);
            assert_eq!(styles(&limited), styles(&fewer), "{what}");
        }
    }
}

// A rule may come back later than evaluating every one would bring it, and until then the sheets
// after its own have more room. Otherwise the same rules are left out, and count the same.
fn is_as_a_whole_pass(updated: &UserModel, whole: &UserModel, what: &str) -> bool {
    let (updated, whole) = (updated.get_model(), whole.get_model());
    for sheet in 0..SHEETS {
        let left_out = updated.cf_rules_left_out_of(sheet);
        let least = whole.cf_rules_left_out_of(sheet);
        assert!(left_out >= least, "{what}, sheet {sheet}");
        if left_out > least {
            return false;
        }
    }
    assert_eq!(updated.cf_room.used(), whole.cf_room.used(), "{what}");
    true
}

#[test]
fn edits_leave_out_and_bring_back_only_the_rules_of_lowest_priority() {
    const WAYS: [Option<bool>; 3] = [Some(true), Some(false), None];
    let (mut less, mut more, mut incremental) = (0, 0, 0);
    let (mut as_whole, mut late) = (0, 0);
    for seed in 0..8 {
        let workbook = model_without_circles(seed).to_bytes();
        let limit = least(&workbook) * (4 + seed % 4) / 8;
        let mut unlimited = within(&workbook, u64::MAX);
        let mut models = WAYS.map(|_| within(&workbook, limit));
        let mut random = Random(2000 + seed);
        for step in 0..25 {
            let kind = random.below(8);
            let sheet = u32::try_from(random.below(2)).unwrap();
            let first = 1 + i32::try_from(random.below(20)).unwrap();
            let hidden = random.below(2) == 0;
            let inputs = random.inputs(60);
            let edit = |model: &mut UserModel| match kind {
                0 | 1 => model.undo(),
                2 => model.redo(),
                3 => model.set_rows_hidden(sheet, first, first + 2, hidden),
                _ => model.set_user_inputs(sheet, inputs.clone()).map(|_| ()),
            };
            let outcome = edit(&mut unlimited);
            for (model, way) in models.iter_mut().zip(WAYS) {
                let what = format!("seed {seed}, step {step}, {way:?}");
                let before = model.conditional_formatting_rules_left_out();
                assert_eq!(forced::with(way, || edit(model)), outcome, "{what}");
                let after = model.conditional_formatting_rules_left_out();
                less += usize::from(after > before);
                more += usize::from(after < before);
                let recalculation = model.get_model().last_recalculation();
                incremental += usize::from(recalculation == Recalculation::Incremental);
                assert_only_the_weakest_are_missing(model, &unlimited, &what);
            }
            let [whole, updated @ ..] = &models;
            for (model, way) in updated.iter().zip(&WAYS[1..]) {
                let what = format!("seed {seed}, step {step}, {way:?}");
                match is_as_a_whole_pass(model, whole, &what) {
                    true => as_whole += 1,
                    false => late += 1,
                }
            }
        }
    }
    assert!(as_whole > late, "{as_whole} as a whole pass, {late} late");
    assert!(less > 5 && more > 5, "{less} less, {more} more");
    assert!(incremental > 50, "only {incremental} incremental");
}

// The rule over column A wins over the one of column B, which fits only while A is mostly empty.
#[test]
fn a_rule_comes_back_when_it_fits_again() {
    let positive = || cell_is(ValueOperator::GreaterThan, "0", None);
    let fill = |column: i32, rows: i32| (1..=rows).map(move |row| (row, column, "1".to_string()));
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    for range in ["B1:B200", "A1:A200"] {
        model
            .add_conditional_formatting(0, range, positive())
            .unwrap();
    }
    let inputs: Vec<_> = fill(1, 10).chain(fill(2, 200)).collect();
    model.set_user_inputs(0, inputs).unwrap();
    let workbook = model.to_bytes();
    let mut model = within(&workbook, least(&workbook));
    let all_shown = |model: &UserModel| {
        let [weak, strong] = [(200, 2), (10, 1)].map(|(row, column)| {
            let model = model.get_model();
            model.is_conditionally_formatted(0, row, column)
        });
        assert!(strong);
        assert_eq!(weak, model.conditional_formatting_rules_left_out() == 0);
        weak
    };
    assert!(all_shown(&model));
    model.set_user_inputs(0, fill(1, 200)).unwrap();
    assert!(!all_shown(&model));
    for _ in 0..2 {
        model.undo().unwrap();
        assert_eq!(
            model.get_model().last_recalculation(),
            Recalculation::Incremental
        );
        assert!(all_shown(&model));
        model.redo().unwrap();
        assert!(!all_shown(&model));
    }
    let emptied = (11..=200).map(|row| (row, 1, String::new()));
    model.set_user_inputs(0, emptied).unwrap();
    assert!(all_shown(&model));
}

// The rule of the first sheet fits again only without what the one of the second gives, and the
// sheets take their room in order.
#[test]
fn a_rule_comes_back_in_the_place_of_one_on_a_later_sheet() {
    let fill = |first: i32, last: i32, input: &str| {
        let inputs = (first..=last).map(|row| (row, 1, input.to_string()));
        inputs.collect::<Vec<_>>()
    };
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model.new_sheet().unwrap();
    for sheet in 0..2 {
        let positive = cell_is(ValueOperator::GreaterThan, "0", None);
        model
            .add_conditional_formatting(sheet, "A1:A200", positive)
            .unwrap();
    }
    model.set_user_inputs(0, fill(1, 100, "1")).unwrap();
    let limit = least(&model.to_bytes());
    model.set_user_inputs(0, fill(101, 200, "1")).unwrap();
    model.set_user_inputs(1, fill(1, 100, "1")).unwrap();
    let mut model = within(&model.to_bytes(), limit);
    let left_out = |model: &UserModel| [0, 1].map(|at| model.get_model().cf_rules_left_out_of(at));
    assert_eq!(left_out(&model), [1, 0]);
    model.set_user_inputs(0, fill(101, 200, "0")).unwrap();
    let recalculation = model.get_model().last_recalculation();
    assert_eq!(recalculation, Recalculation::Incremental);
    assert_eq!(left_out(&model), [0, 1]);
    model.evaluate();
    assert_eq!(left_out(&model), [0, 1]);
}

// A volatile rule is tried again at every edit.
#[test]
fn a_rule_too_large_for_the_place_of_later_ones_leaves_them_as_they_are() {
    let fill = |last: i32| {
        let inputs = (1..=last).map(|row| (row, 1, "1".to_string()));
        inputs.collect::<Vec<_>>()
    };
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model.new_sheet().unwrap();
    let positive = cell_is(ValueOperator::GreaterThan, "0", None);
    for (sheet, rule) in [(0, formula("=A1+0*NOW()>0", 0)), (1, positive)] {
        model
            .add_conditional_formatting(sheet, "A1:A200", rule)
            .unwrap();
    }
    model.set_user_inputs(0, fill(100)).unwrap();
    let limit = least(&model.to_bytes());
    model.set_user_inputs(0, fill(200)).unwrap();
    model.set_user_inputs(1, fill(100)).unwrap();
    let mut model = within(&model.to_bytes(), limit);
    let left_out = |model: &UserModel| [0, 1].map(|at| model.get_model().cf_rules_left_out_of(at));
    assert_eq!(left_out(&model), [1, 0]);
    let whole_passes = |model: &UserModel| model.get_model().conditional_formatting_evaluations();
    let before = whole_passes(&model);
    for input in ["1", "2"] {
        offered::take();
        model.set_user_input(0, 1, 3, input).unwrap();
        assert_ne!(offered::take(), 0);
        let recalculation = model.get_model().last_recalculation();
        assert_eq!(recalculation, Recalculation::Incremental);
        assert_eq!(left_out(&model), [1, 0]);
    }
    assert_eq!(whole_passes(&model), before);
    model.evaluate();
    assert_eq!(left_out(&model), [1, 0]);
}

#[test]
fn a_rule_that_does_not_fit_is_not_evaluated_to_its_end() {
    for (_, _, rule) in rules() {
        let mut model = new_empty_model();
        model.new_sheet();
        for row in 1..=300 {
            let inputs = [row.to_string(), "=1/0".to_string(), "a".to_string()];
            for (column, input) in (1..).zip(inputs) {
                model.set_user_input(0, row, column, input).unwrap();
            }
        }
        let filled = CfRuleInput::NotBlanks {
            format: Dxf::default(),
            stop_if_true: false,
        };
        for rule in [filled, rule.clone()] {
            model
                .add_conditional_formatting(0, "A1:D300", rule)
                .unwrap();
        }
        model.limit_conditional_formatting(0);
        offered::take();
        model.evaluate();
        assert!(offered::take() <= 1, "{rule:?}");
        assert_ne!(model.conditional_formatting_rules_left_out(), 0, "{rule:?}");
    }
}

#[test]
fn an_edit_stops_at_the_first_results_that_do_not_fit() {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    let positive = cell_is(ValueOperator::GreaterThan, "0", None);
    model
        .add_conditional_formatting(0, "A1:A1000", positive)
        .unwrap();
    let fill = |rows: i32| (1..=rows).map(|row| (row, 1, "1".to_string()));
    model.set_user_inputs(0, fill(10)).unwrap();
    let workbook = model.to_bytes();
    let mut model = within(&workbook, least(&workbook));
    offered::take();
    model.set_user_inputs(0, fill(1000)).unwrap();
    // Once where the cells changed and once for the whole rule, each with one that does not fit.
    assert!(offered::take() <= 22);
    assert_eq!(model.conditional_formatting_rules_left_out(), 1);
}

// A rule is not evaluated again for each of a few cells when it has many more.
#[test]
fn a_rule_left_out_comes_back_once_enough_of_its_cells_changed() {
    let rows = 4 * TRIED_PER_CHANGED_CELL;
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    let positive = cell_is(ValueOperator::GreaterThan, "0", None);
    model
        .add_conditional_formatting(0, &format!("A1:A{rows}"), positive)
        .unwrap();
    model.set_user_input(0, 1, 1, "1").unwrap();
    let workbook = model.to_bytes();
    let mut model = within(&workbook, least(&workbook));
    for (input, left_out) in [("1", 1), ("0", 1), ("-1", 0)] {
        let inputs = [2, 3].map(|row| (row, 1, input.to_string()));
        model.set_user_inputs(0, inputs).unwrap();
        let recalculation = model.get_model().last_recalculation();
        assert_eq!(recalculation, Recalculation::Incremental);
        assert_eq!(model.conditional_formatting_rules_left_out(), left_out);
    }
    model.undo().unwrap();
    model.undo().unwrap();
    assert_eq!(model.conditional_formatting_rules_left_out(), 1);
}

#[test]
fn the_areas_of_a_rule_that_formats_only_blanks_take_from_the_limit() {
    let least_with = |areas: i32| {
        let mut model = new_empty_model();
        model._set("A1", "1");
        let ranges: Vec<_> = (1..=areas).map(|row| format!("C{row}:D{row}")).collect();
        let blanks = cell_is(ValueOperator::Equal, "0", None);
        for (range, rule) in [
            (ranges.join(" ").as_str(), blanks),
            ("A1:A1", formula("=A1=1", 0)),
        ] {
            model.add_conditional_formatting(0, range, rule).unwrap();
        }
        least(&model.to_bytes())
    };
    let (few, many) = (least_with(1), least_with(64));
    // An area and the rule it belongs to are five numbers.
    assert!(many >= few + 63 * 20, "{few} and {many}");
}

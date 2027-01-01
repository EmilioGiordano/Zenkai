#![allow(clippy::unwrap_used)]

use crate::cell::CellValue;
use crate::cf_types::CfRuleInput;
use crate::test::util::new_empty_model;
use crate::types::{Cell, Dxf};
use crate::{Model, Recalculation, UserModel};

const ROWS: i32 = 80;
const COLUMNS: i32 = 7;

// `[]` is the range, `#` a number that may be in it and `%` a whole number.
const FUNCTIONS: [&str; 25] = [
    "RANK(#,[])",
    "RANK(#,[],1)",
    "RANK.EQ(#,[],F2)",
    "RANK.AVG(#,[])",
    "RANK.AVG(#,[],1)",
    "MEDIAN([])",
    "MEDIAN(([]))",
    "MEDIAN([],#)",
    "LARGE([],%)",
    "LARGE([],%)",
    "1/LARGE([],%)",
    "SMALL([],%)",
    "1/SMALL([],%)",
    "SUM(LARGE([],{1,2,3}))",
    "PERCENTILE([],%/100)",
    "PERCENTILE.INC([],%/90)",
    "PERCENTILE.EXC([],%/100)",
    "QUARTILE([],F2)",
    "QUARTILE.INC([],1)",
    "QUARTILE.EXC([],3)",
    "PERCENTRANK([],#)",
    "PERCENTRANK.INC([],#,5)",
    "PERCENTRANK.EXC([],#)",
    "IFERROR(SMALL([],%),#)",
    "COUNT(LARGE([],%),MEDIAN([]))",
];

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

// Cycles, spills and errors take about one cell per workbook, or no result would be a number.
fn data(random: &mut Random) -> String {
    match random.below(1000) {
        0 | 1 => format!("=C{}", random.below(40) + 1),
        2 | 3 => "=SEQUENCE(2)".to_string(),
        // Read as an infinite number once and as #NUM! from then on.
        4 | 5 => "=1E308*F1*10".to_string(),
        6 => "=1/0".to_string(),
        7 => "=NA()".to_string(),
        8..=39 => "x".to_string(),
        40..=69 => "TRUE".to_string(),
        70..=99 => "'4".to_string(),
        100..=199 => "-0".to_string(),
        200..=299 => "0".to_string(),
        300..=399 => format!("=F{}*0.1", random.below(9) + 1),
        400..=449 => "=-F9".to_string(),
        450..=549 => String::new(),
        550..=799 => (random.below(20) as i32 - 10).to_string(),
        _ => format!("{}.{}", random.below(200) as i32 - 100, random.below(99)),
    }
}

fn formula(random: &mut Random) -> String {
    let range = [
        "$A$1:$A$80",
        "$B$1:$B$80",
        "$A$1:$B$80",
        "A:A",
        "$A$10:$A$80",
        // Too short to be kept.
        "$B$1:$B$63",
    ][random.below(6)];
    let number = match random.below(5) {
        0 => "0".to_string(),
        1 => "B7".to_string(),
        _ => format!("A{}", random.row()),
    };
    let whole = (random.below(90) + 1).to_string();
    let function = FUNCTIONS[random.below(FUNCTIONS.len())];
    format!("={function}")
        .replace("[]", range)
        .replace('#', &number)
        .replace('%', &whole)
}

fn set_both(models: &mut [UserModel; 2], row: i32, column: i32, value: &str) {
    for model in models {
        // Refused over part of an array, in both alike.
        let _ = model.set_user_input(0, row, column, value);
    }
}

// The cells with the message and the origin of their errors, and the bits of their numbers.
fn cells(model: &UserModel) -> Vec<(String, Option<Cell>)> {
    let model = model.get_model();
    let mut cells = Vec::new();
    for row in 1..=ROWS + 5 {
        for column in 1..=COLUMNS {
            let value = model.get_cell_value_by_index(0, row, column).unwrap();
            let cell = model.workbook.worksheets[0].cell(row, column).cloned();
            let value = match value {
                CellValue::Number(number) => format!("{:x}", number.to_bits()),
                other => format!("{other:?}"),
            };
            cells.push((format!("R{row}C{column} {value}"), cell));
        }
    }
    cells
}

fn assert_same(models: &[UserModel; 2], after: &str) {
    let [kept, read] = models.each_ref().map(cells);
    for (kept, read) in kept.iter().zip(read) {
        assert_eq!(*kept, read, "{after}");
    }
}

// The same workbook twice. The second one reads and orders its ranges for each formula.
fn pair() -> [UserModel<'static>; 2] {
    let mut models = [(); 2].map(|_| UserModel::new_empty("model", "en", "UTC", "en").unwrap());
    models[1].model.ordered_ranges.set_enabled(false);
    models
}

#[test]
fn kept_ranges_give_what_reading_every_cell_gives() {
    let (mut ordered, mut incremental) = (0, 0);
    for seed in 0..40 {
        let mut random = Random(seed);
        let mut models = pair();
        models.iter_mut().for_each(UserModel::pause_evaluation);
        for row in 1..=ROWS {
            for column in 1..=2 {
                let value = data(&mut random);
                set_both(&mut models, row, column, &value);
            }
        }
        for row in 1..=40 {
            for column in 3..=5 {
                set_both(&mut models, row, column, &formula(&mut random));
            }
            set_both(&mut models, row, 6, &(row % 4).to_string());
        }
        for model in &mut models {
            model.resume_evaluation();
            model.evaluate();
        }
        assert_same(&models, &format!("seed {seed}"));
        for _ in 0..8 {
            let (row, column, value) = match random.below(5) {
                0 => (random.below(9) as i32 + 1, 6, "4.4".to_string()),
                1 => (random.below(40) as i32 + 1, 3, formula(&mut random)),
                _ => (random.row(), random.below(2) as i32 + 1, data(&mut random)),
            };
            set_both(&mut models, row, column, &value);
            let last = models[0].get_model().last_recalculation();
            incremental += usize::from(last == Recalculation::Incremental);
            let after = format!("seed {seed}, R{row}C{column} set to {value}");
            assert_same(&models, &after);
        }
        ordered += models[0].model.ordered_ranges.built;
        assert_eq!(models[1].model.ordered_ranges.built, 0);
    }
    assert!(ordered > 0 && incremental > 0, "{ordered} {incremental}");
}

fn with_numbers() -> Model<'static> {
    let mut model = new_empty_model();
    for row in 1..=100 {
        model._set(&format!("A{row}"), &(row * 37 % 101).to_string());
    }
    model
}

#[test]
fn all_the_formulas_over_a_range_order_it_once() {
    for function in FUNCTIONS {
        // With two arguments it orders them together.
        if function == "MEDIAN([],#)" {
            continue;
        }
        let mut model = with_numbers();
        let formula = function
            .replace("[]", "$A$1:$A$100")
            .replace('#', "A5")
            .replace('%', "7");
        model._set("C1", &format!("={formula}"));
        model.evaluate();
        // One formula alone reads it as if nothing was kept.
        let reads_it_twice = function.matches("[]").count() == 2;
        let alone = u32::from(reads_it_twice);
        assert_eq!(model.ordered_ranges.built, alone, "{function}");
        for row in 2..=30 {
            model._set(&format!("C{row}"), &format!("={formula}"));
        }
        model.evaluate();
        assert_eq!(model.ordered_ranges.built, alone + 1, "{function}");
        assert_eq!(model._get_text("C30"), model._get_text("C1"), "{function}");
    }
}

#[test]
fn different_functions_share_the_range_and_another_range_is_apart() {
    let mut model = with_numbers();
    for (row, formula) in (1..).zip([
        "=RANK(A2,A$1:A$100)",
        "=MEDIAN(A$1:A$100)",
        "=LARGE(A$1:A$100,3)",
        "=SMALL(A$1:A$100,3)",
        "=PERCENTILE(A$1:A$100,0.5)",
        "=MEDIAN(A$1:A$99)",
        "=RANK(A2,A$1:A$99)",
        "=LARGE(A$1:A$98,1)",
    ]) {
        model._set(&format!("C{row}"), formula);
    }
    model.evaluate();
    assert_eq!(model.ordered_ranges.built, 2);
    assert_eq!(model._get_text("C3"), "98");
}

// A name that a formula evaluates again counts each cell it reads for the work it may take, so it
// reads them all.
#[test]
fn a_name_evaluated_again_for_a_cell_reads_the_range_by_itself() {
    let mut model = with_numbers();
    // A random value is not kept for the second time.
    model
        .new_defined_name("Middle", None, "RAND()*0+MEDIAN(Sheet1!$A$1:$A$100)")
        .unwrap();
    model
        .new_defined_name("Twice", None, "Middle+Middle")
        .unwrap();
    for (cell, built) in [("C1", 0), ("C2", 1)] {
        model.ordered_ranges.built = 0;
        model._set(cell, "=Twice");
        model.evaluate();
        assert_eq!(model._get_text(cell), "101");
        assert_eq!(model.ordered_ranges.built, built, "{cell}");
    }
}

// Each one is the second to read the range, after the formula in C1.
#[test]
fn a_range_is_the_same_however_a_formula_names_it() {
    for (cell, formula, expected) in [
        ("C2", "=MEDIAN(OFFSET($A$1,0,0,100,1))", "50.5"),
        ("C2", "=LARGE(OFFSET(A2,-1,0,100,1),2)", "99"),
        ("C2", "=SMALL(INDIRECT(\"A1:A100\"),2)", "2"),
        ("C2", "=MEDIAN(Numbers)", "50.5"),
        ("C2", "=RANK(74,Numbers)", "27"),
        ("Sheet2!A1", "=PERCENTILE(Sheet1!A1:A100,0)", "1"),
        ("Sheet2!A1", "=LARGE(INDIRECT(\"Sheet1!A1:A100\"),3)", "98"),
    ] {
        let mut model = with_numbers();
        model.new_sheet();
        model
            .new_defined_name("Numbers", None, "Sheet1!$A$1:$A$100")
            .unwrap();
        model._set("C1", "=MEDIAN($A$1:$A$100)");
        model._set(cell, formula);
        model.evaluate();
        assert_eq!(model._get_text(cell), expected, "{formula}");
        assert_eq!(model.ordered_ranges.built, 1, "{formula}");
    }
}

#[test]
fn a_spill_beside_the_range_keeps_it_and_one_into_it_does_not() {
    let mut model = with_numbers();
    for row in 1..=20 {
        let formula = format!("=LARGE($A$1:$A$100,{row})*SEQUENCE(1,2)");
        model._set(&format!("C{row}"), &formula);
    }
    model.evaluate();
    assert_eq!(model._get_text("D20"), "162");
    assert_eq!(model.ordered_ranges.built, 1);
    // Read by the spills above it before it is there, so they are evaluated again.
    model._set("A101", "=SEQUENCE(3)*1000");
    for row in 1..=20 {
        let formula = format!("=LARGE($A$1:$A$110,{row})*SEQUENCE(1,2)");
        model._set(&format!("C{row}"), &formula);
    }
    model.evaluate();
    assert_eq!(model._get_text("D1"), "6000");
    assert_eq!(model._get_text("D20"), "168");
}

// An error at the end of the range, which every formula would walk up to.
#[test]
fn the_first_error_is_the_one_every_formula_gives() {
    let mut model = with_numbers();
    model._set("A90", "=1/0");
    model._set("A95", "=NA()");
    let formulas = [
        "=MEDIAN(A1:A100)",
        "=RANK(3,A1:A100)",
        "=LARGE(A1:A100,2)",
        "=QUARTILE(A1:A100,2)",
        "=ERROR.TYPE(SMALL(A1:A100,2))",
        "=IFERROR(PERCENTILE(A1:A100,2),\"none\")",
    ];
    for (row, formula) in (1..).zip(formulas) {
        model._set(&format!("C{row}"), formula);
    }
    model.evaluate();
    for (row, expected) in (1..).zip(["#DIV/0!", "#DIV/0!", "#DIV/0!", "#DIV/0!", "2", "none"]) {
        assert_eq!(model._get_text(&format!("C{row}")), expected);
    }
    assert_eq!(model.ordered_ranges.built, 0);
}

#[test]
fn an_edit_orders_the_range_again_once() {
    let mut model = UserModel::from_model(with_numbers());
    for row in 1..=20 {
        let formula = format!("=RANK(A{row},A$1:A$100)");
        model.set_user_input(0, row, 3, &formula).unwrap();
    }
    model.evaluate();
    let before = model.model.ordered_ranges.built;
    model.set_user_input(0, 50, 1, "1000").unwrap();
    assert_eq!(
        model.get_model().last_recalculation(),
        Recalculation::Incremental
    );
    assert_eq!(model.model.ordered_ranges.built, before + 1);
    // A1 holds 37: the numbers from 38 to 100 and the 1000 are above it.
    assert_eq!(model.get_formatted_cell_value(0, 1, 3).unwrap(), "65");
}

#[test]
fn a_rule_of_conditional_formatting_orders_its_range_once() {
    let mut model = UserModel::from_model(with_numbers());
    let rule = CfRuleInput::Formula {
        formula: "=A1>MEDIAN($A$1:$A$100)".to_string(),
        format: Dxf::default(),
        stop_if_true: false,
    };
    model
        .add_conditional_formatting(0, "A1:A100", rule)
        .unwrap();
    let before = model.model.ordered_ranges.built;
    let passes = model.get_model().conditional_formatting_evaluations();
    model.evaluate();
    let passes = model.get_model().conditional_formatting_evaluations() - passes;
    let built = model.model.ordered_ranges.built - before;
    assert_eq!(u64::from(built), passes);
}

// The numbers of a range count for the limit of a formula whether another one read it or not.
#[test]
fn a_kept_range_is_refused_where_reading_it_is() {
    // 100 numbers, and what one row of an array takes besides them.
    let room = 100 * 8 + 40;
    for (limit, refused) in [(room, false), (room - 1, true)] {
        let mut models = [with_numbers(), with_numbers()];
        models[1].ordered_ranges.set_enabled(false);
        for model in &mut models {
            model.max_array_bytes = limit;
            for row in 1..=4 {
                model._set(&format!("C{row}"), "=LARGE(A$1:A$100,1)");
                model._set(&format!("D{row}"), "=RANK(3,A$1:A$100)");
                model._set(&format!("E{row}"), "=MEDIAN(A$1:A$100)");
            }
            model.evaluate();
        }
        for row in 1..=4 {
            for (column, may_be_refused) in [("C", true), ("D", true), ("E", false)] {
                let cell = format!("{column}{row}");
                let [kept, read] = models.each_ref().map(|model| model._get_text(&cell));
                assert_eq!(kept, read, "{cell}");
                assert_eq!(kept == "#VALUE!", refused && may_be_refused, "{cell}");
            }
        }
    }
}

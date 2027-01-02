use crate::cf_runs::{
    forced, CHECKS_PER_CELL, CHECKS_PER_FORMULA_CELL, CHECKS_PER_RANKED_CELL, MAX_FORMATS_CHECKS,
};
use crate::cf_types::{
    CfRuleInput, Cfvo, CfvoFormulaType, ColorScaleThreshold, Icon, IconThreshold, PeriodType,
    TextOperator, ValueOperator,
};
use crate::test::util::{edits_of, new_empty_model};
use crate::types::{Color, Dxf, Fill};
use crate::{Recalculation, UserModel};

use super::{color_scale_rule, data_bar_rule};

pub(super) const SHEETS: u32 = 2;
pub(super) const ROWS: i32 = 22;
pub(super) const COLUMNS: i32 = 12;

fn dxf(index: u32) -> Dxf {
    Dxf {
        fill: Some(Fill {
            color: Color::Rgb(format!("#{:06X}", 0x0001_0000 * (index + 1))),
        }),
        font: None,
        border: None,
        num_fmt: None,
        alignment: None,
    }
}

pub(super) fn cell_is(
    operator: ValueOperator,
    formula: &str,
    formula2: Option<&str>,
) -> CfRuleInput {
    CfRuleInput::CellIs {
        operator,
        formula: formula.to_string(),
        formula2: formula2.map(str::to_string),
        format: dxf(0),
        stop_if_true: false,
    }
}

pub(super) fn formula(formula: &str, index: u32) -> CfRuleInput {
    CfRuleInput::Formula {
        formula: formula.to_string(),
        format: dxf(index),
        stop_if_true: false,
    }
}

fn threshold(cfvo: Cfvo) -> IconThreshold {
    IconThreshold {
        icon: Icon::Circle,
        cfvo,
        color: Color::Rgb("#000000".to_string()),
        is_strict: false,
    }
}

// One rule of each kind, some overlapping and one that stops the ones below it.
pub(super) fn rules() -> Vec<(u32, &'static str, CfRuleInput)> {
    vec![
        (0, "A1:A20", color_scale_rule()),
        (0, "B1:B20", data_bar_rule()),
        (
            0,
            "C1:C20",
            CfRuleInput::IconSet {
                thresholds: vec![
                    threshold(Cfvo::Number(8.0)),
                    threshold(Cfvo::Number(4.0)),
                    threshold(Cfvo::Number(0.0)),
                ],
                show_value: true,
            },
        ),
        (
            0,
            "D1:D20",
            CfRuleInput::IconRating {
                icon: Icon::Star,
                color: Color::Rgb("#FFD700".to_string()),
                thresholds: vec![(Cfvo::Number(3.0), true), (Cfvo::Number(6.0), true)],
                show_value: true,
            },
        ),
        (
            0,
            "L1:L20",
            CfRuleInput::ColorScale {
                thresholds: vec![
                    ColorScaleThreshold {
                        cfvo: Cfvo::Formula(CfvoFormulaType::Formula, "=$K$3".to_string()),
                        color: Color::Rgb("#FF0000".to_string()),
                    },
                    ColorScaleThreshold {
                        cfvo: Cfvo::Max,
                        color: Color::Rgb("#00FF00".to_string()),
                    },
                ],
            },
        ),
        (
            0,
            "J1:J20",
            CfRuleInput::IconSet {
                thresholds: [
                    (CfvoFormulaType::Number, "=$K$4"),
                    (CfvoFormulaType::Percent, "=Sheet2!$K$5"),
                    (CfvoFormulaType::Percentile, "=$K$6"),
                ]
                .map(|(kind, formula)| threshold(Cfvo::Formula(kind, formula.to_string())))
                .into(),
                show_value: true,
            },
        ),
        (
            0,
            "A1:C20",
            CfRuleInput::CellIs {
                operator: ValueOperator::GreaterThan,
                formula: "10".to_string(),
                formula2: None,
                format: dxf(1),
                stop_if_true: true,
            },
        ),
        (
            0,
            "E1:E20",
            cell_is(ValueOperator::Between, "=$K$1", Some("=$K$2+1")),
        ),
        (0, "A1:B10 D3:E12", formula("=A1+B1>8", 2)),
        (0, "F1:F20", formula("=$A1>$B1", 3)),
        (0, "F1:F20", formula("=ROW()=3", 4)),
        (0, "G1:G20", formula("=INDIRECT(\"A1\")>5", 5)),
        (0, "F1:F20", formula("=OFFSET($A1,0,1)", 19)),
        (
            0,
            "E1:E20",
            cell_is(ValueOperator::LessThan, "=INDIRECT(\"K1\")", None),
        ),
        (0, "F1:F20", formula("=CHOOSE($K$7,$A1,$B1)", 20)),
        (
            0,
            "E1:E20",
            cell_is(ValueOperator::Equal, "=CHOOSE($K$7,$K$1,$K$2)", None),
        ),
        (
            0,
            "G1:H20",
            CfRuleInput::Text {
                operator: TextOperator::Contains,
                value: "a".to_string(),
                format: dxf(6),
                stop_if_true: false,
            },
        ),
        (
            0,
            "G1:H20",
            CfRuleInput::Blanks {
                format: dxf(7),
                stop_if_true: false,
            },
        ),
        (
            0,
            "H1:H20",
            CfRuleInput::NotBlanks {
                format: dxf(8),
                stop_if_true: false,
            },
        ),
        (
            0,
            "I1:I20",
            CfRuleInput::Errors {
                format: dxf(9),
                stop_if_true: false,
            },
        ),
        (
            0,
            "I1:I20",
            CfRuleInput::NoErrors {
                format: dxf(10),
                stop_if_true: false,
            },
        ),
        (
            0,
            "H1:H20",
            CfRuleInput::DuplicateValues {
                format: dxf(11),
                stop_if_true: false,
            },
        ),
        (
            0,
            "G1:G20",
            CfRuleInput::UniqueValues {
                format: dxf(12),
                stop_if_true: false,
            },
        ),
        (
            0,
            "B1:B20",
            CfRuleInput::AboveAverage {
                format: dxf(13),
                stop_if_true: false,
            },
        ),
        (
            0,
            "C1:C20",
            CfRuleInput::BelowAverage {
                format: dxf(14),
                stop_if_true: false,
            },
        ),
        (
            0,
            "C1:C20",
            CfRuleInput::Top10 {
                rank: 3,
                percent: false,
                format: dxf(15),
                stop_if_true: false,
            },
        ),
        (
            0,
            "D1:D20",
            CfRuleInput::Bottom10 {
                rank: 20,
                percent: true,
                format: dxf(16),
                stop_if_true: false,
            },
        ),
        (
            0,
            "J1:J20",
            CfRuleInput::TimePeriod {
                time_period: PeriodType::Between,
                date1: Some("2020-01-01".to_string()),
                date2: Some("2020-12-31".to_string()),
                format: dxf(17),
                stop_if_true: false,
            },
        ),
        (1, "A1:A10", formula("=Sheet1!A1>3", 18)),
        (
            1,
            "B1:B10",
            cell_is(ValueOperator::LessThan, "=Sheet1!K1", None),
        ),
    ]
}

pub(super) struct Random(pub(super) u64);

impl Random {
    pub(super) fn below(&mut self, bound: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % bound
    }

    fn cell(&mut self) -> String {
        let column = char::from(b'A' + u8::try_from(self.below(12)).unwrap());
        let prefix = if self.below(4) == 0 { "Sheet2!" } else { "" };
        format!("{prefix}{column}{}", 1 + self.below(20))
    }

    fn input(&mut self) -> String {
        match self.below(14) {
            0..=4 => self.below(13).to_string(),
            5 => (43_800 + self.below(400)).to_string(),
            6 => ["a", "ab", "b"][usize::try_from(self.below(3)).unwrap()].to_string(),
            7 | 8 => String::new(),
            9 => format!("={}", self.cell()),
            10 => "=1/0".to_string(),
            11 => format!("={}+1", self.cell()),
            12 => format!("=SUM({}:{})", self.cell(), self.cell()),
            _ => format!("={}*2", self.cell()),
        }
    }
}

impl Random {
    // One that reads only cells of the columns before it, so that none is circular.
    fn input_at(&mut self, column: i32) -> String {
        let before = u64::try_from(column - 1).unwrap();
        if before == 0 || self.below(4) != 0 {
            return match self.below(9) {
                0..=5 => self.below(13).to_string(),
                6 => ["a", "ab", "b"][usize::try_from(self.below(3)).unwrap()].to_string(),
                7 => "=1/0".to_string(),
                _ => String::new(),
            };
        }
        let read = char::from(b'A' + u8::try_from(self.below(before)).unwrap());
        let sheet = 1 + self.below(2);
        let (first, second) = (1 + self.below(20), 1 + self.below(20));
        match self.below(3) {
            0 => format!("=SUM(Sheet{sheet}!{read}{first}:{read}{second})"),
            1 => format!("=SUBTOTAL(109,Sheet{sheet}!{read}{first}:{read}{second})"),
            _ => format!("=Sheet{sheet}!{read}{first}+1"),
        }
    }

    pub(super) fn inputs(&mut self, most: u64) -> Vec<(i32, i32, String)> {
        (0..1 + self.below(most))
            .map(|_| {
                let row = 1 + i32::try_from(self.below(20)).unwrap();
                let column = 1 + i32::try_from(self.below(12)).unwrap();
                (row, column, self.input_at(column))
            })
            .collect()
    }
}

fn model_with_rules(random: &mut Random) -> UserModel<'static> {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model.new_sheet().unwrap();
    for sheet in 0..SHEETS {
        for _ in 0..60 {
            let row = 1 + i32::try_from(random.below(20)).unwrap();
            let column = 1 + i32::try_from(random.below(12)).unwrap();
            let input = random.input();
            model.set_user_input(sheet, row, column, &input).unwrap();
        }
    }
    for (sheet, range, rule) in rules() {
        model
            .add_conditional_formatting(sheet, range, rule)
            .unwrap();
    }
    model
}

fn results(model: &UserModel) -> Vec<String> {
    let mut results = Vec::new();
    for sheet in 0..SHEETS {
        for row in 1..=ROWS {
            for column in 1..=COLUMNS {
                let cell = model.get_model().every_cf_result(sheet, row, column);
                results.push(format!("{cell:?}"));
            }
        }
    }
    results
}

pub(super) fn styles(model: &UserModel) -> Vec<String> {
    let mut styles = Vec::new();
    for sheet in 0..SHEETS {
        for row in 1..=ROWS {
            for column in 1..=COLUMNS {
                let style = model
                    .get_model()
                    .get_extended_style_for_cell(sheet, row, column)
                    .unwrap();
                styles.push(serde_json::to_string(&style).unwrap());
            }
        }
    }
    styles
}

fn evaluated_from_scratch(model: &UserModel) -> UserModel<'static> {
    let mut fresh = UserModel::from_bytes(&model.to_bytes(), "en").unwrap();
    fresh.evaluate();
    assert_eq!(fresh.get_model().last_recalculation(), Recalculation::Full);
    fresh
}

#[test]
fn incremental_conditional_formatting_matches_a_full_evaluation() {
    let mut incremental_steps = 0;
    let mut steps = 0;
    for seed in 0..8u64 {
        let mut random = Random(seed);
        let mut model = model_with_rules(&mut random);
        assert_eq!(results(&model), results(&evaluated_from_scratch(&model)));
        for _ in 0..25 {
            let sheet = u32::try_from(random.below(2)).unwrap();
            let row = 1 + i32::try_from(random.below(20)).unwrap();
            let column = 1 + i32::try_from(random.below(12)).unwrap();
            let input = random.input();
            // A write over part of an array is refused; the model is left as it was.
            let _refused = model.set_user_input(sheet, row, column, &input);
            if random.below(6) == 0 {
                let _nothing_to_undo = model.undo();
            }
            steps += 1;
            if model.get_model().last_recalculation() == Recalculation::Incremental {
                incremental_steps += 1;
            }
            let fresh = evaluated_from_scratch(&model);
            assert_eq!(results(&model), results(&fresh), "seed {seed}");
        }
        let fresh = evaluated_from_scratch(&model);
        assert_eq!(styles(&model), styles(&fresh), "seed {seed}");
    }
    assert!(
        incremental_steps * 4 > steps,
        "only {incremental_steps} of {steps} steps were incremental"
    );
}

const EDITED: i32 = 5000;

// How many times every rule was applied after editing `EDITED` cells of Sheet1, all in column A
// but the last, which is in E below the rules when `around` and in A otherwise. The rules look
// at a cell of column C in the first of `ranges` ranges of `height` rows, one row apart.
fn whole_passes(rule: &CfRuleInput, sheet: u32, ranges: i32, height: i32, around: bool) -> u64 {
    let mut model = new_empty_model();
    model.new_sheet();
    let cells: Vec<String> = (1..=ranges)
        .map(|row| format!("C{row}:C{}", row + height - 1))
        .collect();
    for cells in cells.chunks(64) {
        let range = cells.join(" ");
        model
            .add_conditional_formatting(sheet, &range, rule.clone())
            .unwrap();
    }
    model
        .add_conditional_formatting(0, "A1:A3", cell_is(ValueOperator::GreaterThan, "1", None))
        .unwrap();
    model.evaluate_indexed();
    let before = model.conditional_formatting_evaluations();
    let last = if around {
        (0, ranges + height, 5)
    } else {
        (0, EDITED, 1)
    };
    let mut edited: Vec<_> = (1..EDITED).map(|row| (0, row, 1)).collect();
    edited.push(last);
    for (_, row, column) in &edited {
        let input = row.to_string();
        model.set_user_input(0, *row, *column, input).unwrap();
    }
    model.evaluate_incremental(&edits_of(&edited));
    assert_eq!(model.last_recalculation(), Recalculation::Incremental);
    for (row, results) in [(1, 0), (2, 1), (3, 1), (4, 0)] {
        assert_eq!(model.cf_results(0, row, 1).len(), results, "A{row}");
    }
    model.conditional_formatting_evaluations() - before
}

// The rule over A1:A3 is one more range.
#[test]
fn many_rules_beside_many_changed_cells_are_applied_whole() {
    let rule = cell_is(ValueOperator::GreaterThan, "2500", None);
    let most = MAX_FORMATS_CHECKS as i32 / EDITED - 1;
    assert_eq!(whole_passes(&rule, 0, most, 1, true), 0);
    assert_eq!(whole_passes(&rule, 0, most + 1, 1, true), 1);
}

#[test]
fn rules_dearer_than_the_checks_are_applied_only_where_a_cell_changed() {
    let ranges = MAX_FORMATS_CHECKS as i32 / EDITED;
    let rules = [
        (
            cell_is(ValueOperator::GreaterThan, "2500", None),
            CHECKS_PER_CELL,
        ),
        (formula("=$C1>2500", 1), CHECKS_PER_FORMULA_CELL),
        (
            CfRuleInput::Top10 {
                rank: 10,
                percent: false,
                format: dxf(2),
                stop_if_true: false,
            },
            CHECKS_PER_RANKED_CELL,
        ),
    ];
    for (rule, checks_per_cell) in rules {
        let height = EDITED / checks_per_cell as i32;
        assert_eq!(whole_passes(&rule, 0, ranges, height - 1, true), 1);
        assert_eq!(whole_passes(&rule, 0, ranges, height + 1, true), 0);
    }
}

#[test]
fn rules_away_from_many_changed_cells_are_not_applied_again() {
    let ranges = MAX_FORMATS_CHECKS as i32 / EDITED;
    let rule = cell_is(ValueOperator::GreaterThan, "2500", None);
    assert_eq!(whole_passes(&rule, 1, ranges, 1, true), 0);
    assert_eq!(whole_passes(&rule, 0, ranges, 1, false), 0);
}

pub(super) fn model_without_circles(seed: u64) -> UserModel<'static> {
    let mut random = Random(seed);
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model.new_sheet().unwrap();
    for (sheet, range, rule) in rules() {
        model
            .add_conditional_formatting(sheet, range, rule)
            .unwrap();
    }
    let subtotal = formula("=SUBTOTAL(109,$A$1:$A$20)>20", 19);
    model
        .add_conditional_formatting(1, "C1:C10", subtotal)
        .unwrap();
    for sheet in 0..SHEETS {
        model.set_user_inputs(sheet, random.inputs(150)).unwrap();
    }
    model
}

fn cells(model: &UserModel) -> Vec<String> {
    let sheets = model.get_model().workbook.worksheets.iter();
    sheets
        .map(|sheet| {
            let mut cells: Vec<_> = sheet.sheet_data.iter().collect();
            cells.sort_unstable_by_key(|(row, column, _)| (*row, *column));
            format!("{cells:?} {:?}", sheet.rows)
        })
        .collect()
}

// Applying the formats whole, only where a cell changed or as it costs less gives the same.
#[test]
fn both_ways_to_update_the_formats_leave_the_same_workbook() {
    const WAYS: [Option<bool>; 3] = [Some(true), Some(false), None];
    let (mut edits, mut incremental, mut applied_whole) = (0u64, 0u64, 0u64);
    for seed in 0..20u64 {
        let mut models = WAYS.map(|_| model_without_circles(seed));
        let mut random = Random(1000 + seed);
        for step in 0..12 {
            let what = format!("seed {seed}, step {step}");
            let kind = random.below(8);
            let sheet = u32::try_from(random.below(2)).unwrap();
            let first = 1 + i32::try_from(random.below(20)).unwrap();
            let hidden = random.below(2) == 0;
            let inputs = random.inputs(60);
            let mut outcomes = Vec::new();
            for (model, way) in models.iter_mut().zip(WAYS) {
                let before = model.get_model().conditional_formatting_evaluations();
                outcomes.push(forced::with(way, || match kind {
                    0 | 1 => model.undo(),
                    2 => model.redo(),
                    3 => model.set_rows_hidden(sheet, first, first + 2, hidden),
                    _ => model.set_user_inputs(sheet, inputs.clone()).map(|_| ()),
                }));
                let model = model.get_model();
                let passes = model.conditional_formatting_evaluations() - before;
                if kind > 3 {
                    let is_incremental = model.last_recalculation() == Recalculation::Incremental;
                    if way == Some(true) {
                        edits += 1;
                        incremental += u64::from(is_incremental);
                        applied_whole += passes;
                    } else if is_incremental {
                        assert_eq!(passes, 0, "{what}");
                    }
                }
                let missing = model.missing_dependencies().unwrap_or_default();
                assert!(missing.is_empty(), "{what}: {missing:?}");
            }
            let [whole, others @ ..] = &models;
            for (other, outcome) in others.iter().zip(&outcomes[1..]) {
                assert_eq!(outcome, &outcomes[0], "{what}");
                assert_eq!(results(other), results(whole), "{what}");
                assert_eq!(styles(other), styles(whole), "{what}");
                assert_eq!(cells(other), cells(whole), "{what}");
            }
        }
    }
    assert!(incremental * 2 > edits, "{incremental} of {edits}");
    assert!(applied_whole * 2 > edits, "{applied_whole} of {edits}");
}

#[test]
fn the_rules_give_results_to_the_cells() {
    let mut random = Random(3);
    let model = model_with_rules(&mut random);
    let given = results(&model)
        .iter()
        .filter(|cell| cell.as_str() != "[]")
        .count();
    assert!(given > 20, "only {given} cells have a result");
}

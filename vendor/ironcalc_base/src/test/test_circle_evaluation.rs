#![allow(clippy::unwrap_used)]

// Once the circles of an opened file have their values back, only what reads them is evaluated
// again. The result is the one of evaluating the whole workbook again.

use crate::cf_runs::MAX_FORMATS_CHECKS;
use crate::cf_types::{CfRuleInput, ValueOperator};
use crate::circles::MAX_EVALUATED_AGAIN;
use crate::test::util::new_empty_model;
use crate::types::{Cell, Dxf, FormulaValue, Workbook};
use crate::{Model, UserModel};

const EVERYTHING_AGAIN: usize = 0;

fn seed(cells: &[(&str, &str, Option<f64>)]) -> Workbook {
    let mut model = new_empty_model();
    for (cell, input, _) in cells {
        model._set(cell, input);
    }
    for (cell, _, value) in cells {
        if let Some(value) = value {
            store(&mut model, cell, FormulaValue::Number(*value));
        }
    }
    model.workbook
}

fn store(model: &mut Model, cell: &str, value: FormulaValue) {
    let at = model._parse_reference(cell);
    let sheet = &mut model.workbook.worksheets[at.sheet as usize];
    let place = sheet.sheet_data.get_mut(at.row, at.column).unwrap();
    if let Some(stored) = place.formula_value_mut() {
        *stored = value;
    }
}

fn opened(book: &Workbook, max_again: usize) -> Model<'static> {
    let mut model = Model::from_workbook(book.clone(), "en").unwrap();
    model.evaluate_opened_within(max_again).unwrap();
    model
}

fn cells(model: &Model) -> Vec<(usize, i32, i32, Cell)> {
    let mut cells: Vec<_> = (0..)
        .zip(&model.workbook.worksheets)
        .flat_map(|(sheet, worksheet)| {
            let cells = worksheet.sheet_data.iter();
            cells.map(move |(row, column, cell)| (sheet, row, column, cell.clone()))
        })
        .collect();
    cells.sort_unstable_by_key(|(sheet, row, column, _)| (*sheet, *row, *column));
    cells
}

fn formats(model: &Model) -> Vec<String> {
    (1..=ROWS)
        .flat_map(|row| (1..=COLUMNS).map(move |column| (row, column)))
        .map(|(row, column)| format!("{:?}", model.every_cf_result(0, row, column)))
        .collect()
}

fn asks(model: &Model) -> bool {
    let settings = &model.workbook.settings;
    settings.calculation.full_calculation_on_load
}

#[track_caller]
fn assert_same(model: &Model, whole: &Model, what: &str) {
    assert_eq!(cells(model), cells(whole), "{what}");
    assert_eq!(formats(model), formats(whole), "{what}");
    assert_eq!(model.keeps_circles, whole.keeps_circles, "{what}");
    assert_eq!(model.circular_hits, whole.circular_hits, "{what}");
    let circular = |model: &Model| model.dependencies.as_ref().map(|d| d.circular.clone());
    assert_eq!(circular(model), circular(whole), "{what}");
    assert_eq!(model.missing_dependencies(), Some(Vec::new()), "{what}");
    assert_eq!(asks(model), asks(whole), "{what}");
}

// Opens the book both ways and gives the one under test.
#[track_caller]
fn opened_as_whole(book: &Workbook) -> Model<'static> {
    let model = opened(book, MAX_EVALUATED_AGAIN);
    assert_same(&model, &opened(book, EVERYTHING_AGAIN), "opened");
    model
}

const CIRCLE: [(&str, &str, Option<f64>); 3] = [
    ("A1", "=A2-2", Some(5.0)),
    ("A2", "=A1+2", Some(7.0)),
    ("A3", "=A1*10", Some(1.0)),
];

fn circle_and(others: &[(&str, &str, Option<f64>)]) -> Workbook {
    seed(&[&CIRCLE, others].concat())
}

#[test]
fn only_what_reads_the_circle_is_evaluated_again() {
    let book = circle_and(&[
        ("B1", "3", None),
        ("B2", "=B1+1", None),
        ("B3", "=B2*2", None),
        ("B4", "=SUM(B1:B3)", None),
    ]);
    let model = opened_as_whole(&book);
    assert_eq!(model._get_text("A3"), "50");
    assert_eq!(model.full_evaluations(), 1);
    // The six formulas, and A3 once more.
    assert_eq!(model.formula_evaluations(), 7);
}

#[test]
fn past_the_most_cells_everything_is_evaluated_again() {
    // A1, A2 and A3.
    let book = circle_and(&[]);
    assert_eq!(opened(&book, 3).full_evaluations(), 1);
    assert_eq!(opened(&book, 2).full_evaluations(), 2);
}

#[test]
fn what_reads_the_circle_through_a_reference_worked_out_later_is_evaluated_again() {
    let book = circle_and(&[
        ("B1", "=SUM(INDIRECT(\"A\"&2))", None),
        ("B2", "=SUM(OFFSET(B3,-2,-1))", None),
        ("B4", "=B1+B2", None),
    ]);
    let model = opened_as_whole(&book);
    assert_eq!(model._get_text("B4"), "12");
    assert_eq!(model.full_evaluations(), 1);
}

#[test]
fn a_spill_evaluates_everything_again() {
    let book = circle_and(&[("C1", "=SEQUENCE(A1-3)", None), ("D1", "=SUM(C1:C9)", None)]);
    let model = opened_as_whole(&book);
    assert_eq!(model._get_text("D1"), "3");
    assert!(model.full_evaluations() > 1);
}

// What spills read each other in an order only the whole evaluation finds.
#[test]
fn a_spill_away_from_the_circle_evaluates_everything_again() {
    let model = opened_as_whole(&circle_and(&[("C1", "=SEQUENCE(3)", None)]));
    assert_eq!(model._get_text("A3"), "50");
    assert!(model.full_evaluations() > 1);
}

#[test]
fn a_circle_without_its_values_evaluates_everything_again() {
    let book = circle_and(&[("C1", "=C2+A1*0", None), ("C2", "=IFERROR(C1,4)", None)]);
    let model = opened_as_whole(&book);
    assert_eq!(model._get_text("A3"), "50");
    assert!(model.full_evaluations() > 1);
}

#[test]
fn a_circle_met_only_with_the_values_of_another_evaluates_everything_again() {
    let book = circle_and(&[
        ("C1", "=IFERROR(IF(A1=5,C2,0),0)", Some(8.0)),
        ("C2", "=C1", Some(8.0)),
    ]);
    let model = opened_as_whole(&book);
    assert_eq!(model._get_text("A3"), "50");
    assert!(model.full_evaluations() > 1);
}

// The zeros in C are met only until A has its values, and the circle in D only from then on, so
// what reads D is evaluated apart after a circle was left out.
#[test]
fn a_file_asks_for_a_calculation_as_when_everything_is_evaluated_again() {
    let circles = [
        ("C1", "=IFERROR(IF(A1=5,1,1),C2)", Some(0.0)),
        ("C2", "=C1", Some(0.0)),
        ("D1", "=IFERROR(IF(A1=5,D2,0),0)", Some(8.0)),
        ("D2", "=D1", Some(8.0)),
    ];
    for (value, still_asks) in [(Some(0.0), false), (None, true)] {
        let mut others = circles.to_vec();
        others.push(("D3", "=D1*2", value));
        let mut book = circle_and(&others);
        book.settings.calculation.full_calculation_on_load = true;
        let model = opened_as_whole(&book);
        assert_eq!(model._get_text("C2"), "1");
        assert_eq!(model._get_text("D3"), "16");
        assert_eq!(asks(&model), still_asks);
        assert_eq!(model.full_evaluations(), 2);
        assert_eq!(opened(&book, EVERYTHING_AGAIN).full_evaluations(), 3);
    }
}

// From 1,024 cells on, what a range holds is kept while the formulas are evaluated.
#[test]
fn large_ranges_that_hold_what_reads_the_circle_are_read_again() {
    const LAST: i32 = 1100;
    let mut model = new_empty_model();
    for (cell, input, _) in CIRCLE {
        model._set(cell, input);
    }
    for row in 1..=LAST {
        let input = match row {
            500 => "=A1".to_string(),
            700 => "=A3".to_string(),
            _ => (row % 9).to_string(),
        };
        model._set(&format!("D{row}"), &input);
        model._set(&format!("E{row}"), &format!("=SUM(D$1:D{row})"));
    }
    for (cell, input) in [
        ("F1", "=SUM(D1:D1100)"),
        ("F2", "=MAX(D1:D1100)"),
        ("F3", "=SUMIF(D1:D1100,\">4\")"),
        ("F4", "=SUMIF(D1:D1100,A1,E1:E1100)"),
        ("F5", "=COUNTIF(D1:D1100,5)"),
        ("F6", "=MATCH(50,D1:D1100,0)"),
        // Nothing in these reads the circle.
        ("F7", "=SUM(D1:D499)"),
        ("F8", "=COUNTIF(D1:D499,5)"),
    ] {
        model._set(cell, input);
    }
    for (cell, value) in [("A1", 5.0), ("A2", 7.0)] {
        store(&mut model, cell, FormulaValue::Number(value));
    }
    let book = model.workbook;
    let model = opened_as_whole(&book);
    assert_eq!(model.full_evaluations(), 1);
    assert_eq!(model._get_text("F2"), "50");
    assert_eq!(model._get_text("F6"), "700");

    let mut model = UserModel::from_model(model);
    let mut whole = UserModel::from_model(opened(&book, EVERYTHING_AGAIN));
    for (row, column, input) in [(3, 4, "50"), (500, 4, "8"), (700, 4, ""), (1, 1, "9")] {
        for model in [&mut model, &mut whole] {
            model.set_user_input(0, row, column, input).unwrap();
        }
        assert_same(model.get_model(), whole.get_model(), input);
    }
    for _ in 0..4 {
        model.undo().unwrap();
        whole.undo().unwrap();
        assert_same(model.get_model(), whole.get_model(), "undone");
    }
}

// Whether opening applied every rule again, with 5,001 cells that read a circle and rules over
// `ranges` ranges of a cell between them that none reaches.
fn applies_every_rule_again(ranges: usize) -> bool {
    let mut model = new_empty_model();
    for (cell, input, _) in CIRCLE {
        model._set(cell, input);
    }
    for row in 4..=5000 {
        model._set(&format!("A{row}"), "=A1");
    }
    model._set("E20000", "=A1");
    for (cell, value) in [("A1", 5.0), ("A2", 7.0)] {
        store(&mut model, cell, FormulaValue::Number(value));
    }
    let cells: Vec<String> = (1..=ranges).map(|row| format!("C{row}")).collect();
    for cells in cells.chunks(64) {
        let rule = CfRuleInput::Top10 {
            rank: 2,
            percent: false,
            format: Dxf::default(),
            stop_if_true: false,
        };
        let range = cells.join(" ");
        model.add_conditional_formatting(0, &range, rule).unwrap();
    }
    let model = opened_as_whole(&model.workbook);
    assert_eq!(model.full_evaluations(), 1);
    // Building the model applies them once and the first evaluation again.
    model.conditional_formatting_evaluations() == 3
}

#[test]
fn formats_are_applied_whole_when_looking_for_the_changed_ones_takes_longer() {
    let most = MAX_FORMATS_CHECKS / 5001;
    assert!(!applies_every_rule_again(most));
    assert!(applies_every_rule_again(most + 1));
}

const ROWS: i32 = 6;
const COLUMNS: i32 = 4;
const SHEETS: u64 = 3;

struct Random(u64);

impl Random {
    fn below(&mut self, bound: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % bound
    }

    fn at(&mut self) -> String {
        let column = char::from(b'A' + self.below(COLUMNS as u64) as u8);
        format!("{column}{}", 1 + self.below(ROWS as u64))
    }

    fn cell(&mut self) -> String {
        format!("Sheet{}!{}", 1 + self.below(SHEETS), self.at())
    }

    fn range(&mut self) -> String {
        format!("{}:{}", self.cell(), self.at())
    }

    // Some read few cells, so that most books keep cells no circle reaches.
    fn formula(&mut self, spills: bool) -> String {
        let cell = self.cell();
        match self.below(if spills { 22 } else { 20 }) {
            0 => format!("={cell}+{}", self.cell()),
            1 => format!("=IFERROR({cell},5)"),
            2 => format!("=IF({cell}>3,{},{})", self.cell(), self.cell()),
            3 => format!("=SUM({})", self.range()),
            4 => format!("=SUBTOTAL(109,{})", self.range()),
            5 => format!("=SUMIF({},\">2\",{})", self.range(), self.range()),
            6 => format!("=COUNTIF({},{cell})", self.range()),
            7 => format!("=IFERROR(MATCH({cell},Sheet2!A1:A6,0),0)"),
            8 => format!("=SUM(OFFSET({cell},1,0))"),
            9 => format!("=SUM(INDIRECT(\"{cell}\"))"),
            10 => "=one*2".to_string(),
            11 => "=SUM(several)".to_string(),
            12 => "=through+1".to_string(),
            13 => format!("=SUM(LAMBDA(x,x+1)({cell}))"),
            14 => format!("=SUM({cell}:INDEX({},2))", self.range()),
            15 => format!("={cell}&\"x\""),
            16 => format!("=IF(ISERROR({cell}),1,2)"),
            20 => format!("=SEQUENCE(MAX(1,MIN(3,{cell})))"),
            21 => format!("={}", self.range()),
            _ => format!("={cell}*2"),
        }
    }

    fn input(&mut self, spills: bool) -> String {
        match self.below(9) {
            0..=3 => self.below(9).to_string(),
            4 => "x".to_string(),
            5 => String::new(),
            _ => self.formula(spills),
        }
    }

    fn value(&mut self) -> FormulaValue {
        match self.below(40) {
            0 => FormulaValue::Unevaluated,
            1 => FormulaValue::Text("t".to_string()),
            2 => FormulaValue::Boolean(true),
            _ => FormulaValue::Number(self.below(9) as f64),
        }
    }

    fn format_rule(&mut self) -> CfRuleInput {
        let at = self.at();
        let (format, stop_if_true) = (Dxf::default(), false);
        match self.below(4) {
            0 => CfRuleInput::CellIs {
                operator: ValueOperator::GreaterThan,
                formula: format!("={at}"),
                formula2: None,
                format,
                stop_if_true,
            },
            1 => CfRuleInput::Formula {
                formula: format!("={at}>{}", self.cell()),
                format,
                stop_if_true,
            },
            2 => CfRuleInput::Top10 {
                rank: 2,
                percent: false,
                format,
                stop_if_true,
            },
            _ => CfRuleInput::DuplicateValues {
                format,
                stop_if_true,
            },
        }
    }

    fn book(&mut self) -> Workbook {
        let mut model = new_empty_model();
        for sheet in 2..=SHEETS {
            model.add_sheet(&format!("Sheet{sheet}")).unwrap();
        }
        for (name, formula) in [
            ("one", "Sheet1!$B$2".to_string()),
            ("several", "Sheet2!$A$1:$B$3".to_string()),
            ("through", format!("{}+one", self.cell().replace('!', "!$"))),
        ] {
            model.new_defined_name(name, None, &formula).unwrap();
        }
        let spills = self.below(4) == 0;
        for _ in 0..20 {
            let (cell, input) = (self.cell(), self.input(spills));
            model._set(&cell, &input);
        }
        let ring: Vec<String> = (0..1 + self.below(4)).map(|_| self.cell()).collect();
        for (cell, read) in ring.iter().zip(ring.iter().cycle().skip(1)) {
            let other = self.cell();
            let formula = match self.below(3) {
                0 => format!("={read}"),
                1 => format!("={read}+{other}"),
                _ => format!("=IF({other}>4,{read},{read}+1)"),
            };
            model._set(cell, &formula);
        }
        for _ in 0..2 {
            let (range, rule) = (format!("{}:{}", self.at(), self.at()), self.format_rule());
            model.add_conditional_formatting(0, &range, rule).unwrap();
        }
        let hidden = 1 + self.below(ROWS as u64) as i32;
        model.set_row_hidden(0, hidden, true).unwrap();
        for sheet in &mut model.workbook.worksheets {
            let places: Vec<(i32, i32)> = sheet
                .sheet_data
                .iter()
                .map(|(row, column, _)| (row, column))
                .collect();
            for (row, column) in places {
                let place = sheet.sheet_data.get_mut(row, column).unwrap();
                if let Some(stored) = place.formula_value_mut() {
                    *stored = self.value();
                }
            }
        }
        model.workbook
    }

    // A circle that reads `other`. Some are met only while `other` has no value, and some only
    // once it has one.
    fn circle(
        &mut self,
        model: &mut Model,
        other: &str,
        value: fn(&mut Random) -> FormulaValue,
    ) -> String {
        let ring: Vec<String> = (0..1 + self.below(3)).map(|_| self.cell()).collect();
        for (cell, read) in ring.iter().zip(ring.iter().cycle().skip(1)) {
            let formula = match self.below(5) {
                0 => format!("={read}"),
                1 => format!("={read}+{other}"),
                2 => format!("=IF({other}>4,{read},{read}+1)"),
                3 => format!("=IFERROR(IF({other}>0,1,1),{read})"),
                _ => format!("=IFERROR(IF({other}>0,{read},0),0)"),
            };
            model._set(cell, &formula);
            store(model, cell, value(self));
        }
        ring[0].clone()
    }

    fn zero_or_missing(&mut self) -> FormulaValue {
        match self.below(3) {
            0 => FormulaValue::Unevaluated,
            _ => FormulaValue::Number(0.0),
        }
    }

    fn number(&mut self) -> FormulaValue {
        FormulaValue::Number(1.0 + self.below(8) as f64)
    }

    // One that asks for a full calculation, where a circle of zeros has no values.
    fn asking_book(&mut self) -> Workbook {
        let mut model = Model::from_workbook(self.book(), "en").unwrap();
        let mut read = self.cell();
        if self.below(3) != 0 {
            let other = self.cell();
            read = self.circle(&mut model, &other, Random::zero_or_missing);
        }
        for _ in 0..1 + self.below(2) {
            let other = match self.below(2) {
                0 => read.clone(),
                _ => self.cell(),
            };
            self.circle(&mut model, &other, Random::number);
        }
        if self.below(3) == 0 {
            let (cell, other) = (self.cell(), self.cell());
            model._set(&cell, &format!("={other}*2"));
            store(&mut model, &cell, FormulaValue::Unevaluated);
        }
        let settings = &mut model.workbook.settings;
        settings.calculation.full_calculation_on_load = true;
        model.workbook
    }
}

struct Compared {
    keeps_circles: bool,
    is_apart: bool,
    reads_at_run_time: bool,
    asks: bool,
}

// Opens a book both ways, edits both alike and compares them after each step. Gives how it opened.
fn compare_book(seed: u64, book: &Workbook, random: &mut Random) -> Compared {
    let model = opened(book, MAX_EVALUATED_AGAIN);
    let whole = opened(book, EVERYTHING_AGAIN);
    assert_same(&model, &whole, &format!("seed {seed}, opened"));
    let dependencies = model.dependencies.as_ref().unwrap();
    let compared = Compared {
        keeps_circles: whole.keeps_circles,
        is_apart: model.full_evaluations() < whole.full_evaluations(),
        reads_at_run_time: dependencies.index.has_reads_at_run_time(),
        asks: asks(&model),
    };
    let mut model = UserModel::from_model(model);
    let mut whole = UserModel::from_model(whole);
    for step in 0..3 {
        let sheet = random.below(SHEETS) as u32;
        let row = 1 + random.below(ROWS as u64) as i32;
        let column = 1 + random.below(COLUMNS as u64) as i32;
        let input = random.input(false);
        let edited = model.set_user_input(sheet, row, column, &input);
        assert_eq!(edited, whole.set_user_input(sheet, row, column, &input));
        if random.below(3) == 0 {
            model.undo().unwrap();
            whole.undo().unwrap();
        }
        let what = format!("seed {seed}, step {step}");
        assert_same(model.get_model(), whole.get_model(), &what);
    }
    compared
}

fn compare_books(seeds: std::ops::Range<u64>) {
    let books = seeds.end - seeds.start;
    let (mut kept, mut apart, mut at_run_time) = (0, 0, 0);
    for seed in seeds {
        let mut random = Random(seed);
        let book = random.book();
        let compared = compare_book(seed, &book, &mut random);
        kept += u64::from(compared.keeps_circles);
        apart += u64::from(compared.is_apart);
        at_run_time += u64::from(compared.is_apart && compared.reads_at_run_time);
    }
    assert!(kept * 2 > books, "only {kept} of {books} keep a circle");
    assert!(apart * 3 > books, "only {apart} of {books} apart");
    assert!(at_run_time * 10 > books, "only {at_run_time} of {books}");
}

#[test]
fn random_books_that_ask_for_a_calculation_open_as_evaluated_whole() {
    const BOOKS: u64 = 250;
    let (mut kept, mut apart, mut asking) = (0, 0, 0);
    for seed in 0..BOOKS {
        let mut random = Random(seed);
        let book = random.asking_book();
        let compared = compare_book(seed, &book, &mut random);
        kept += u64::from(compared.keeps_circles);
        apart += u64::from(compared.is_apart);
        asking += u64::from(compared.asks);
    }
    assert!(kept * 4 > BOOKS, "only {kept} of {BOOKS} keep a circle");
    assert!(apart * 20 > BOOKS, "only {apart} of {BOOKS} apart");
    assert!(asking * 20 > BOOKS, "only {asking} of {BOOKS} still ask");
    let answered = BOOKS - asking;
    assert!(answered * 20 > BOOKS, "only {answered} of {BOOKS} do not");
}

#[test]
fn random_books_open_as_evaluated_whole_1() {
    compare_books(0..250);
}

#[test]
fn random_books_open_as_evaluated_whole_2() {
    compare_books(250..500);
}

#[test]
fn random_books_open_as_evaluated_whole_3() {
    compare_books(500..750);
}

#[test]
fn random_books_open_as_evaluated_whole_4() {
    compare_books(750..1000);
}

#[test]
fn random_books_open_as_evaluated_whole_5() {
    compare_books(1000..1250);
}

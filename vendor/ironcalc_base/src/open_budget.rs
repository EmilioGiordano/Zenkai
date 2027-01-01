#![forbid(unsafe_code)]

use std::mem::size_of;

use crate::cf_results::{list_bytes, table_bytes, BLOCK_BYTES};
use crate::circles::MAX_EVALUATED_AGAIN;
use crate::types::{
    CachedValue, Cell, ErrorValue, FormulaValue, Row, SpillCellValue, SpillValue, Workbook,
};
use crate::Model;

// Streaming-route costs, fitted on 2026-10-14 to `measure_open --app` (release, allocator
// peak; committed memory is 3-6% above it) over generated matrix shapes and real files:
// about 29.5 B per cell, 199 B per row, about 540 B per distinct string at the peak (125 B
// at rest; the rest is transient assembly) plus its 16 B of text. Formulas were refitted on
// 2026-10-29, once the reader keeps one job per formula shape, to the same release
// measurement of 20k to 1M rows of repeated lookups, 200k rows of repeated or distinct
// arithmetic and 200k and 1M rows of a formula returning 200 characters. Each constant is
// the lowest that charges every measured shape at least 1.2x its committed peak.
pub const BYTES_PER_CELL: u64 = 70;
// Extra per formula cell over a value cell, its evaluated result included: the formula
// returning 200 characters sets it, the lookups alone would need 110-140 B.
pub const BYTES_PER_FORMULA: u64 = 240;
// The result text BYTES_PER_FORMULA pays for, as it was fitted on 200-character results;
// text past it, cached or evaluated, is charged at the 1.2x margin of every other cost.
pub const TEXT_BYTES_PER_FORMULA: u64 = 200;
// Extra per distinct formula shape over its text: its key while reading and its parsed
// tree in the model, fitted on 628,902 distinct shapes in 859,659 formula cells.
pub const BYTES_PER_SHAPE: u64 = 450;
// Extra per distinct string over its text.
pub const BYTES_PER_UNIQUE_STRING: u64 = 650;
pub const BYTES_PER_ROW: u64 = 256;
// The same costs when the file goes through IronCalc's importer, which holds the whole
// workbook as a DOM and then converts it: measured before the streaming reader built
// cells in place (583-814 B per cell). Charged by the fallback walk only.
pub const IMPORTER_BYTES_PER_CELL: u64 = 520;
pub const IMPORTER_BYTES_PER_FORMULA: u64 = 200;
pub const IMPORTER_BYTES_PER_ROW: u64 = 128;
// IronCalc's importer parses each worksheet into a DOM holding about sixteen
// times its bytes: an 827 MB sheet peaks past 14 GB committed while parsing.
pub const DOM_BYTES_PER_XML_BYTE: u64 = 16;
// The shared string table inflates about twice: its text plus the string list.
pub const SST_BYTES_PER_XML_BYTE: u64 = 2;

// What a formula cell and a formula shape take once the file is open, over their cells and text.
// Only these are estimated, as the rest is counted: with it they reach the committed peak of every
// workbook with formulas that the costs above were fitted to. At rest a formula takes 30 to 95 B,
// and 150 to 185 B once the workbook is edited and saved (1M formulas, 2027-01-01).
const HELD_BYTES_PER_FORMULA: u64 = 180;
const HELD_BYTES_PER_SHAPE: u64 = 550;

pub const RAM_SHARE_PERCENT: u64 = 60;
pub const FALLBACK_BUDGET_MB: u64 = 4096;
// What the conditional formatting rules give may take this part of the budget whatever the file
// keeps of it. The budget is a share of the memory, so a file that keeps almost all of it, as one
// of long texts does, still has room to be shown with its colors.
pub const LEAST_RULES_SHARE_PERCENT: u64 = 25;
pub const BUDGET_VARIABLE: &str = "ZENKAI_MEMORY_BUDGET_MB";
pub const BUDGET_REFUSAL_PREFIX: &str = "this file needs about ";
// Start of the importer's two array-formula cap refusals, so the engine maps them as refusals.
pub const ARRAY_CAP_REFUSAL_PREFIX: &str = "too many array formula cells";

// Together the array formulas of one sheet may reach this many cells beyond their own: each
// costs a map entry while reading (about 40 bytes), so 4 million is roughly 160 MB. The cell of
// the formula costs none, and a column of formulas that give one value has a million of them.
pub const MAX_ARRAY_CELLS_PER_SHEET: u64 = 4_000_000;

/// The cells the array formulas of a sheet reach beyond their own, as they are read.
#[derive(Default)]
pub struct ArrayCells(u64);

impl ArrayCells {
    /// Counts an array formula that covers `area` cells, its own among them. Returns whether the
    /// sheet stays within [`MAX_ARRAY_CELLS_PER_SHEET`].
    pub fn claim(&mut self, area: u64) -> bool {
        self.0 = self.0.saturating_add(area.saturating_sub(1));
        self.0 <= MAX_ARRAY_CELLS_PER_SHEET
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenCost {
    pub cells: u64,
    pub formulas: u64,
    pub shapes: u64,
    pub rows: u64,
    pub bytes: u64,
    pub result_text: u64,
}

pub fn open_cost(book: &Workbook) -> OpenCost {
    cost_and_spilled_cells(book).0
}

fn cost_and_spilled_cells(book: &Workbook) -> (OpenCost, usize) {
    let mut cost = OpenCost::default();
    let mut spilled = 0;
    for sheet in &book.worksheets {
        cost.rows += sheet.sheet_data.row_count() as u64;
        for (_, _, cell) in sheet.sheet_data.iter() {
            cost.cells += 1;
            cost.result_text += cell_text_bytes(cell);
            if matches!(cell, Cell::CellFormula { .. } | Cell::ArrayFormula { .. }) {
                cost.formulas += 1;
            }
            spilled += usize::from(matches!(cell, Cell::SpillCell(_)));
        }
        cost.shapes += sheet.shared_formulas.len() as u64;
        for formula in &sheet.shared_formulas {
            cost.bytes += formula.len() as u64;
        }
    }
    for string in &book.shared_strings {
        cost.bytes += string.len() as u64 + BYTES_PER_UNIQUE_STRING;
    }
    (cost, spilled)
}

// What an open workbook keeps, without what reading it took besides, which is free again by the
// time its conditional formatting rules are evaluated.
fn held_bytes(book: &Workbook, cost: OpenCost, spilled_cells: usize) -> u64 {
    let sheets = book.worksheets.iter().map(|sheet| {
        let formulas = sheet.shared_formulas.iter().map(String::len);
        sheet.sheet_data.bytes()
            + list_bytes::<Row>(sheet.rows.capacity())
            + formulas.sum::<usize>()
    });
    // A string is in the list of the workbook and in the table that finds it.
    let strings = book.shared_strings.iter();
    let texts =
        strings.map(|text| list_bytes::<u8>(text.capacity()) + list_bytes::<u8>(text.len()));
    let counted = sheets.sum::<usize>()
        + list_bytes::<String>(book.shared_strings.capacity())
        + table_bytes::<String, usize>(book.shared_strings.len())
        + texts.sum::<usize>()
        + spilled_cells * (size_of::<SpillCellValue>() + BLOCK_BYTES);
    (counted as u64)
        .saturating_add(formulas_held_bytes(cost))
        .saturating_add(cost.result_text)
}

fn formulas_held_bytes(cost: OpenCost) -> u64 {
    let formulas = cost.formulas.saturating_mul(HELD_BYTES_PER_FORMULA);
    formulas.saturating_add(cost.shapes.saturating_mul(HELD_BYTES_PER_SHAPE))
}

pub fn needed_bytes(cost: OpenCost) -> u64 {
    cost.cells
        .saturating_mul(BYTES_PER_CELL)
        .saturating_add(cost.formulas.saturating_mul(BYTES_PER_FORMULA))
        .saturating_add(cost.shapes.saturating_mul(BYTES_PER_SHAPE))
        .saturating_add(cost.bytes)
        .saturating_add(cost.rows.saturating_mul(BYTES_PER_ROW))
        .saturating_add(result_text_past_allowance(cost))
}

pub fn importer_needed_bytes(cost: OpenCost) -> u64 {
    cost.cells
        .saturating_mul(IMPORTER_BYTES_PER_CELL)
        .saturating_add(cost.formulas.saturating_mul(IMPORTER_BYTES_PER_FORMULA))
        .saturating_add(cost.bytes)
        .saturating_add(cost.rows.saturating_mul(IMPORTER_BYTES_PER_ROW))
        .saturating_add(result_text_past_allowance(cost))
}

fn result_text_past_allowance(cost: OpenCost) -> u64 {
    cost.result_text
        .saturating_sub(cost.formulas.saturating_mul(TEXT_BYTES_PER_FORMULA))
        .saturating_mul(6)
        .div_ceil(5)
}

pub fn describe_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.1} GB", bytes as f64 / 1024.0 / 1024.0 / 1024.0)
    } else {
        format!("{} MB", bytes / 1024 / 1024)
    }
}

// A need is shown rounded up and the allowance rounded down, so a refusal never reads
// "needs 9.5 GB, allows 9.5 GB".
fn describe_need(bytes: u64) -> String {
    const GIGABYTE: u128 = 1024 * 1024 * 1024;
    if u128::from(bytes) >= GIGABYTE {
        let tenths = (u128::from(bytes) * 10).div_ceil(GIGABYTE);
        format!("{}.{} GB", tenths / 10, tenths % 10)
    } else {
        format!("{} MB", bytes.div_ceil(1024 * 1024))
    }
}

fn describe_allowance(bytes: u64) -> String {
    const GIGABYTE: u128 = 1024 * 1024 * 1024;
    if u128::from(bytes) >= GIGABYTE {
        let tenths = u128::from(bytes) * 10 / GIGABYTE;
        format!("{}.{} GB", tenths / 10, tenths % 10)
    } else {
        format!("{} MB", bytes / 1024 / 1024)
    }
}

// `needed` is the estimate for `cost` on the route the caller reads the file by.
pub fn refusal(cost: OpenCost, needed: u64, budget_bytes: u64) -> String {
    format!(
        "{BUDGET_REFUSAL_PREFIX}{} to open ({} cells, {} formulas), this computer allows {} for it; close other workbooks, or use a machine with more memory",
        describe_need(needed),
        cost.cells,
        cost.formulas,
        describe_allowance(budget_bytes),
    )
}

pub fn refusal_for_part(part: &str, size: u64, factor: u64, budget_bytes: u64) -> String {
    format!(
        "{BUDGET_REFUSAL_PREFIX}{} to open (part {part} is {}, about {factor}x in memory), this computer allows {} for it; close other workbooks, or use a machine with more memory",
        describe_need(size.saturating_mul(factor)),
        describe_bytes(size),
        describe_allowance(budget_bytes),
    )
}

// Mirrors the streaming reader's production budget: an explicit override in
// MB, else sixty percent of physical RAM, else the app's fallback.
pub fn production_budget_bytes() -> u64 {
    let override_mb = std::env::var(BUDGET_VARIABLE)
        .ok()
        .and_then(|text| text.trim().parse::<u64>().ok())
        .filter(|megabytes| *megabytes > 0);
    let budget_mb = override_mb.or_else(|| {
        let mut system = sysinfo::System::new();
        system.refresh_memory();
        let total_mb = system.total_memory() / 1024 / 1024;
        (total_mb > 0).then(|| total_mb * RAM_SHARE_PERCENT / 100)
    });
    budget_mb.unwrap_or(FALLBACK_BUDGET_MB) * 1024 * 1024
}

pub fn check_cost(cost: OpenCost, budget_bytes: u64) -> Result<(), String> {
    if needed_bytes(cost) <= budget_bytes {
        return Ok(());
    }
    Err(refusal(cost, needed_bytes(cost), budget_bytes))
}

pub fn check_with_budget(book: &Workbook, budget_bytes: u64) -> Result<(), String> {
    check_cost(open_cost(book), budget_bytes)
}

pub fn check_open_budget(book: &Workbook) -> Result<(), String> {
    check_with_budget(book, production_budget_bytes())
}

/// What fits in `bytes` when it is charged at the 1.2x margin of every other cost.
pub(crate) fn without_margin(bytes: u64) -> u64 {
    bytes.saturating_mul(5) / 6
}

// The estimate and budget a workbook passed when its model was built, kept until its first
// evaluation, which is the only one that can still refuse it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OpenAllowance {
    cost: OpenCost,
    held_bytes: u64,
    budget_bytes: u64,
}

impl OpenAllowance {
    pub(crate) fn checked(book: &Workbook, budget_bytes: u64) -> Result<OpenAllowance, String> {
        let (cost, spilled_cells) = cost_and_spilled_cells(book);
        check_cost(cost, budget_bytes)?;
        Ok(OpenAllowance {
            cost,
            held_bytes: held_bytes(book, cost, spilled_cells),
            budget_bytes,
        })
    }

    // What the budget leaves once the workbook is charged, without the 1.2x margin.
    fn left_bytes(self) -> u64 {
        without_margin(self.budget_bytes.saturating_sub(needed_bytes(self.cost)))
    }

    // What the conditional formatting rules may take when `result_text` is left for the results of
    // the formulas. The budget covers the peak of reading a file, about twice what its cells keep
    // and more of its strings, so the rules share it with what the workbook keeps afterwards.
    pub(crate) fn bytes_for_rules(self, result_text: u64) -> u64 {
        let grown = self.result_text_bytes().saturating_sub(result_text);
        let held = self.held_bytes.saturating_add(grown);
        let least = self.budget_bytes / 100 * LEAST_RULES_SHARE_PERCENT;
        without_margin(self.budget_bytes.saturating_sub(held).max(least))
    }

    // Headroom buys text at the 1.2x margin; the text cells already hold used its share of
    // the formulas' allowance, so what is left plus what is held never exceeds the charge.
    pub(crate) fn result_text_bytes(self) -> u64 {
        self.cost
            .formulas
            .saturating_mul(TEXT_BYTES_PER_FORMULA)
            .saturating_sub(self.cost.result_text)
            .saturating_add(self.left_bytes())
    }

    // The evaluation stops at the first result past the budget, so all that is known of
    // the need is that it is above the allowance.
    fn refusal(self) -> String {
        refusal(
            self.cost,
            self.budget_bytes.saturating_add(1),
            self.budget_bytes,
        )
    }
}

// What result text the first evaluation of an opened workbook may still add, which the
// estimate cannot know before evaluating. Charged by growth over what each cell held: the
// estimate charged the values a file caches, so they are not charged again. Unbounded in
// every other evaluation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ResultText {
    #[default]
    Unbounded,
    Left(u64),
    Spent,
}

// The pool counts bytes with the 1.2x margin already taken off, while these per cell and
// per row costs include it.
const ADDED_CELL_BYTES: u64 = BYTES_PER_CELL * 5 / 6;
const ADDED_ROW_BYTES: u64 = BYTES_PER_ROW * 5 / 6;

impl ResultText {
    // `old` is only looked up while a budget is armed, so other evaluations pay nothing. A
    // cell written where none was, as a spill writes, costs what the estimate charges a
    // cell read from the file.
    pub(crate) fn replace<'c>(&mut self, old: impl FnOnce() -> Option<&'c Cell>, new: &Cell) {
        if !self.is_armed() {
            return;
        }
        match old() {
            Some(old) => {
                let (old, new) = (cell_text_bytes(old), cell_text_bytes(new));
                if new <= old {
                    self.refund(old - new);
                } else {
                    self.charge(new - old);
                }
            }
            None => self.charge(cell_text_bytes(new) + ADDED_CELL_BYTES),
        }
    }

    pub(crate) fn add_row(&mut self) {
        self.charge(ADDED_ROW_BYTES);
    }

    pub(crate) fn is_armed(self) -> bool {
        matches!(self, ResultText::Left(_))
    }

    pub(crate) fn is_spent(self) -> bool {
        self == ResultText::Spent
    }

    fn charge(&mut self, bytes: u64) {
        if let ResultText::Left(left) = self {
            if bytes <= *left {
                *left -= bytes;
            } else {
                *self = ResultText::Spent;
            }
        }
    }

    fn refund(&mut self, bytes: u64) {
        if let ResultText::Left(left) = self {
            *left = left.saturating_add(bytes);
        }
    }
}

// The text a cell owns beside its value: a formula's result, cached by the file or
// evaluated, and a spilled text. A shared string is charged once, with the string table.
pub fn cell_text_bytes(cell: &Cell) -> u64 {
    let len = match cell {
        Cell::CellFormula { v, .. } => formula_text_len(v),
        Cell::ArrayFormula(array) => formula_text_len(&array.v),
        Cell::SpillCell(spill) => match &spill.v {
            SpillValue::Text(text) => text.len(),
            _ => 0,
        },
        _ => 0,
    };
    len as u64
}

// A file sets an error's message, the value it keeps and, through the sheet name, its origin
// as long as a text.
fn error_text_len(error: &ErrorValue) -> usize {
    let stored = error.stored.as_ref().map_or(0, |stored| stored.text.len());
    error.o.len() + error.m.len() + stored
}

fn formula_text_len(value: &FormulaValue) -> usize {
    match value {
        FormulaValue::Text(text) => text.len(),
        FormulaValue::Error(error) => error_text_len(error),
        FormulaValue::Cached(cached) | FormulaValue::Circular(cached) => match &**cached {
            CachedValue::Text(text) => text.len(),
            CachedValue::Error(error) => error_text_len(error),
            CachedValue::Boolean(_) | CachedValue::Number(_) => 0,
        },
        FormulaValue::Unevaluated | FormulaValue::Boolean(_) | FormulaValue::Number(_) => 0,
    }
}

impl Model<'_> {
    /// Evaluates a model built by [Model::from_workbook] for the first time, and refuses it
    /// with the open budget's message when the text of its results does not fit the
    /// budget it was built within. A refused model is left half evaluated: drop it. A
    /// later call, or one on a model built otherwise, evaluates without the check. A request
    /// for a full calculation that a save made only for its circles leaves the settings.
    pub fn evaluate_opened(&mut self) -> Result<(), String> {
        self.evaluate_opened_within(MAX_EVALUATED_AGAIN)
    }

    // Apart so tests can compare with evaluating everything again, which 0 does.
    pub(crate) fn evaluate_opened_within(&mut self, max_again: usize) -> Result<(), String> {
        let Some(allowance) = self.open_allowance.take() else {
            self.evaluate_indexed();
            return Ok(());
        };
        self.result_text = ResultText::Left(allowance.result_text_bytes());
        let without_value = self.without_value_if_asked();
        self.add_missing_array_cells();
        self.evaluate_indexed();
        self.restore_circles(without_value, max_again);
        let spent = self.result_text.is_spent();
        self.result_text = ResultText::Unbounded;
        if spent {
            return Err(allowance.refusal());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::CellValue;
    use crate::cf_types::{CfRuleInput, ValueOperator};
    use crate::expressions::utils::number_to_column;
    use crate::types::Dxf;

    const ROWS: i32 = 100;
    const TEXT_LEN: u64 = 1000;

    // A column of formulas returning TEXT_LEN characters each, without the values a file
    // would cache when `cached` is false, as openpyxl writes them.
    fn long_text_book(cached: bool) -> Workbook {
        let mut model = Model::new_empty("budget", "en", "UTC", "en").unwrap();
        for row in 1..=ROWS {
            model
                .set_user_input(0, row, 1, format!("=REPT(\"x\",{TEXT_LEN})&{row}"))
                .unwrap();
        }
        model.evaluate();
        let mut book = model.workbook;
        if !cached {
            for row in 1..=ROWS {
                let cell = book.worksheets[0].sheet_data.get_mut(row, 1).unwrap();
                let Cell::CellFormula { v, .. } = cell else {
                    panic!("{cell:?}");
                };
                *v = FormulaValue::Unevaluated;
            }
        }
        book
    }

    // The least budget the text of `book`'s results fits in, with every other cost.
    fn fitting_budget(book: &Workbook, text_bytes: u64) -> u64 {
        let cost = open_cost(book);
        let past_allowance = text_bytes - cost.formulas * TEXT_BYTES_PER_FORMULA;
        needed_bytes(cost) + (past_allowance * 6).div_ceil(5)
    }

    fn results_text_bytes() -> u64 {
        (1..=ROWS as u64)
            .map(|row| TEXT_LEN + row.to_string().len() as u64)
            .sum()
    }

    fn values(model: &Model) -> Vec<CellValue> {
        (1..=ROWS)
            .map(|row| model.get_cell_value_by_index(0, row, 1).unwrap())
            .collect()
    }

    #[test]
    fn result_text_past_the_budget_refuses_the_open() {
        let book = long_text_book(false);
        let budget = fitting_budget(&book, results_text_bytes()) - 1;
        let mut model = Model::from_workbook_within(book, "en", budget).unwrap();
        let error = model.evaluate_opened().unwrap_err();
        assert!(error.starts_with(BUDGET_REFUSAL_PREFIX), "{error}");
        assert!(error.contains("100 formulas"), "{error}");
    }

    #[test]
    fn result_text_just_within_the_budget_opens_with_every_value() {
        let book = long_text_book(false);
        let mut expected = Model::from_workbook_within(book.clone(), "en", u64::MAX).unwrap();
        expected.evaluate();
        let budget = fitting_budget(&book, results_text_bytes());
        let mut model = Model::from_workbook_within(book, "en", budget).unwrap();
        model.evaluate_opened().unwrap();
        assert_eq!(values(&model), values(&expected));
        assert_eq!(
            model.get_cell_value_by_index(0, 7, 1).unwrap(),
            CellValue::String(format!("{}7", "x".repeat(TEXT_LEN as usize)))
        );
    }

    // The same column beside another of numbers that every one of the rules formats.
    fn long_text_book_with_rules(cached: bool, rules: usize) -> Workbook {
        let book = long_text_book(cached);
        let mut model = Model::from_workbook_within(book, "en", u64::MAX).unwrap();
        for row in 1..=ROWS {
            model.set_user_input(0, row, 2, "1".to_string()).unwrap();
        }
        let rule = CfRuleInput::CellIs {
            operator: ValueOperator::GreaterThan,
            formula: "0".to_string(),
            formula2: None,
            format: Dxf::default(),
            stop_if_true: false,
        };
        for _ in 0..rules {
            model
                .add_conditional_formatting(0, &format!("B1:B{ROWS}"), rule.clone())
                .unwrap();
        }
        model.workbook
    }

    #[test]
    fn what_rules_give_takes_what_the_open_budget_leaves_after_the_result_text() {
        for cached in [true, false] {
            // A clone has no room to spare, as the ones opened below.
            let book = long_text_book_with_rules(cached, 32).clone();
            let mut model = Model::from_workbook_within(book.clone(), "en", u64::MAX).unwrap();
            model.evaluate_opened().unwrap();
            let rules = (model.cf_room.used() * 6).div_ceil(5);
            let grown = if cached { 0 } else { results_text_bytes() };
            let others = held_by(&book) + grown;
            assert!(3 * rules > others, "the rules take more than their least");
            for (missing, left_out) in [(0, 0), (10, 1)] {
                let budget = others + rules - missing;
                let mut model = Model::from_workbook_within(book.clone(), "en", budget).unwrap();
                if cached {
                    assert_eq!(model.conditional_formatting_rules_left_out(), left_out);
                }
                model.evaluate_opened().unwrap();
                assert_eq!(
                    model.conditional_formatting_rules_left_out(),
                    left_out,
                    "cached: {cached}, {missing} bytes missing"
                );
            }
        }
    }

    #[test]
    fn a_file_that_fills_the_budget_keeps_its_rules_within_a_share_of_it() {
        for cached in [true, false] {
            for (rules, are_all_shown) in [(1, true), (8, false)] {
                let book = long_text_book_with_rules(cached, rules);
                let budget = match cached {
                    true => needed_bytes(open_cost(&book)),
                    false => fitting_budget(&book, results_text_bytes()),
                };
                let mut model = Model::from_workbook_within(book, "en", budget).unwrap();
                model.evaluate_opened().unwrap();
                model.evaluate();
                let left_out = model.conditional_formatting_rules_left_out();
                assert_eq!(left_out == 0, are_all_shown, "cached: {cached}");
                assert!(left_out < rules, "cached: {cached}");
                let share = without_margin(budget / 100 * LEAST_RULES_SHARE_PERCENT);
                assert!(model.cf_room.used() <= share, "cached: {cached}");
            }
        }
    }

    fn held_by(book: &Workbook) -> u64 {
        OpenAllowance::checked(book, u64::MAX).unwrap().held_bytes
    }

    // Rows of `columns` cells each, what `input` gives for every one of them, and a rule that
    // formats the first `ruled` columns.
    fn book_with_a_rule(columns: i32, ruled: i32, input: impl Fn(i32, i32) -> String) -> Workbook {
        const MANY_ROWS: i32 = 2 * ROWS;
        let mut model = Model::new_empty("budget", "en", "UTC", "en").unwrap();
        for row in 1..=MANY_ROWS {
            for column in 1..=columns {
                model
                    .set_user_input(0, row, column, input(row, column))
                    .unwrap();
            }
        }
        let last = number_to_column(ruled).unwrap();
        let rule = CfRuleInput::NotBlanks {
            format: Dxf::default(),
            stop_if_true: false,
        };
        model
            .add_conditional_formatting(0, &format!("A1:{last}{MANY_ROWS}"), rule)
            .unwrap();
        model.evaluate();
        model.workbook
    }

    #[test]
    fn rules_take_what_loading_a_file_that_fills_the_budget_gave_back() {
        let numbers = book_with_a_rule(30, 3, |row, column| (row * column).to_string());
        let texts = book_with_a_rule(4, 4, |row, column| format!("text {row} {column}"));
        let formulas = book_with_a_rule(5, 2, |row, column| match column {
            1 => row.to_string(),
            _ => format!("=$A{row}*{column}"),
        });
        for (what, book) in [
            ("numbers", numbers),
            ("texts", texts),
            ("formulas", formulas),
        ] {
            let budget = needed_bytes(open_cost(&book));
            let held = held_by(&book);
            let mut model = Model::from_workbook_within(book, "en", budget).unwrap();
            for _ in 0..2 {
                assert_eq!(model.conditional_formatting_rules_left_out(), 0, "{what}");
                let used = model.cf_room.used();
                let least = without_margin(budget / 100 * LEAST_RULES_SHARE_PERCENT);
                assert!(used > least, "{what}: {used} within the least, {least}");
                assert!(held + used <= budget, "{what}: {held} and {used}");
                model.evaluate_opened().unwrap();
            }
        }
    }

    #[test]
    fn cached_result_text_is_not_charged_again() {
        let book = long_text_book(true);
        let budget = needed_bytes(open_cost(&book));
        let mut model = Model::from_workbook_within(book, "en", budget).unwrap();
        model.evaluate_opened().unwrap();
        assert_eq!(model.result_text, ResultText::Unbounded);
    }

    #[test]
    fn cached_result_text_past_the_formula_allowance_is_charged_before_the_model_is_built() {
        let book = long_text_book(true);
        let cost = open_cost(&book);
        assert_eq!(cost.result_text, results_text_bytes());
        let uncached = needed_bytes(OpenCost {
            result_text: 0,
            ..cost
        });
        let past_allowance = results_text_bytes() - cost.formulas * TEXT_BYTES_PER_FORMULA;
        assert_eq!(
            needed_bytes(cost) - uncached,
            (past_allowance * 6).div_ceil(5)
        );
        let error = Model::from_workbook_within(book, "en", needed_bytes(cost) - 1)
            .map(|_| ())
            .unwrap_err();
        assert!(error.starts_with(BUDGET_REFUSAL_PREFIX), "{error}");
    }

    #[test]
    fn cached_result_text_within_the_formula_allowance_costs_nothing_more() {
        let cost = OpenCost {
            cells: 1000,
            formulas: 1000,
            shapes: 1,
            rows: 1000,
            bytes: 0,
            result_text: 1000 * TEXT_BYTES_PER_FORMULA,
        };
        let uncached = OpenCost {
            result_text: 0,
            ..cost
        };
        assert_eq!(needed_bytes(cost), needed_bytes(uncached));
        let one_more = OpenCost {
            result_text: cost.result_text + 1,
            ..cost
        };
        assert_eq!(needed_bytes(one_more), needed_bytes(cost) + 2);
    }

    // ROWS formulas returning `returned` characters, each caching `cached` other ones.
    fn recached_book(returned: u64, cached: usize) -> Workbook {
        let mut model = Model::new_empty("budget", "en", "UTC", "en").unwrap();
        for row in 1..=ROWS {
            model
                .set_user_input(0, row, 1, format!("=REPT(\"x\",{returned})"))
                .unwrap();
        }
        let mut book = model.workbook;
        for row in 1..=ROWS {
            let Some(Cell::CellFormula { v, .. }) = book.worksheets[0].sheet_data.get_mut(row, 1)
            else {
                panic!("no formula in row {row}");
            };
            *v = FormulaValue::Text("y".repeat(cached));
        }
        book
    }

    #[test]
    fn cached_text_leaves_the_first_evaluation_only_the_allowance_it_did_not_use() {
        let fits = |returned| {
            let book = recached_book(returned, 150);
            let budget = needed_bytes(open_cost(&book));
            let mut model = Model::from_workbook_within(book, "en", budget).unwrap();
            model.evaluate_opened().is_ok()
        };
        assert!(fits(TEXT_BYTES_PER_FORMULA));
        assert!(!fits(TEXT_BYTES_PER_FORMULA + 1));
    }

    #[test]
    fn what_is_left_and_what_is_held_never_exceed_what_the_estimate_charged() {
        let formula = |len: usize| Cell::CellFormula {
            f: 0,
            s: 0,
            v: FormulaValue::Text("x".repeat(len)),
        };
        let cost = OpenCost {
            cells: 1,
            formulas: 1,
            shapes: 1,
            rows: 1,
            bytes: 0,
            result_text: 1000,
        };
        let allowance = OpenAllowance {
            cost,
            budget_bytes: needed_bytes(cost),
        };
        let (cached, short, longer) = (formula(1000), formula(1), formula(1001));
        let mut left = ResultText::Left(allowance.result_text_bytes());
        assert_eq!(left, ResultText::Left(0));
        left.replace(|| Some(&cached), &short);
        assert_eq!(left, ResultText::Left(999));
        left.replace(|| Some(&short), &cached);
        assert_eq!(left, ResultText::Left(0));
        left.replace(|| Some(&cached), &longer);
        assert_eq!(left, ResultText::Spent);
    }

    // 100,000 formulas each caching the longest text a cell holds: about 3.2 GB of text,
    // which the per formula charge alone put at 54 MB.
    #[test]
    fn long_cached_results_are_charged_more_than_the_text_they_hold() {
        let cost = OpenCost {
            cells: 100_000,
            formulas: 100_000,
            shapes: 1,
            rows: 100_000,
            bytes: 0,
            result_text: 100_000 * 32_767,
        };
        assert!(needed_bytes(cost) > cost.result_text);
        assert!(importer_needed_bytes(cost) > cost.result_text);
    }

    #[test]
    fn a_cached_error_owns_its_message_and_origin() {
        let error = Cell::CellFormula {
            f: 0,
            s: 0,
            v: FormulaValue::error(
                crate::expressions::token::Error::NA,
                "Sheet1!A1".to_string(),
                "#N/A".to_string(),
            ),
        };
        assert_eq!(cell_text_bytes(&error), 13);
        let shared = Cell::SharedString { si: 0, s: 0 };
        assert_eq!(cell_text_bytes(&shared), 0);
    }

    #[test]
    fn evaluations_after_the_first_are_not_charged() {
        let book = long_text_book(false);
        let budget = fitting_budget(&book, results_text_bytes());
        let mut model = Model::from_workbook_within(book, "en", budget).unwrap();
        model.evaluate_opened().unwrap();
        // More text than the whole first evaluation was allowed.
        for row in 1..=4 {
            model
                .set_user_input(0, row, 2, "=REPT(\"y\",30000)".to_string())
                .unwrap();
        }
        model.evaluate_opened().unwrap();
        assert_eq!(
            model.get_cell_value_by_index(0, 4, 2).unwrap(),
            CellValue::String("y".repeat(30000))
        );
    }

    #[test]
    fn cached_spilled_text_is_not_charged_again() {
        let mut model = Model::new_empty("budget", "en", "UTC", "en").unwrap();
        model
            .set_user_input(0, 1, 1, "=REPT(\"z\",1000)&SEQUENCE(50)".to_string())
            .unwrap();
        model.evaluate();
        assert_eq!(
            model.get_cell_value_by_index(0, 50, 1).unwrap(),
            CellValue::String(format!("{}50", "z".repeat(1000)))
        );
        let book = model.workbook;
        let budget = needed_bytes(open_cost(&book));
        let mut model = Model::from_workbook_within(book, "en", budget).unwrap();
        model.evaluate_opened().unwrap();
    }

    #[test]
    fn spilled_text_past_the_budget_refuses_the_open() {
        let mut model = Model::new_empty("budget", "en", "UTC", "en").unwrap();
        model
            .set_user_input(0, 1, 1, "=REPT(\"z\",1000)&SEQUENCE(50)".to_string())
            .unwrap();
        model.evaluate();
        let mut book = model.workbook;
        for row in 2..=50 {
            book.worksheets[0].sheet_data.remove(row, 1);
        }
        let budget = needed_bytes(open_cost(&book));
        let mut model = Model::from_workbook_within(book, "en", budget).unwrap();
        let error = model.evaluate_opened().unwrap_err();
        assert!(error.starts_with(BUDGET_REFUSAL_PREFIX), "{error}");
    }

    // `columns` dynamic formulas in row 1 spilling the numbers 1 to `rows`, without the
    // spilled cells a file would cache, and the values of every spilled cell.
    fn number_spills(columns: i32, rows: i32) -> (Workbook, Vec<CellValue>) {
        let mut model = Model::new_empty("budget", "en", "UTC", "en").unwrap();
        for column in 1..=columns {
            model
                .set_user_input(0, 1, column, format!("=SEQUENCE({rows})"))
                .unwrap();
        }
        model.evaluate();
        let values = (1..=columns)
            .flat_map(|column| (1..=rows).map(move |row| (row, column)))
            .map(|(row, column)| model.get_cell_value_by_index(0, row, column).unwrap())
            .collect();
        let mut book = model.workbook;
        for column in 1..=columns {
            for row in 2..=rows {
                book.worksheets[0].sheet_data.remove(row, column).unwrap();
            }
        }
        (book, values)
    }

    #[test]
    fn number_spills_past_the_budget_refuse_the_open() {
        let (book, _) = number_spills(20, 1000);
        let budget = needed_bytes(open_cost(&book));
        let mut model = Model::from_workbook_within(book, "en", budget).unwrap();
        let error = model.evaluate_opened().unwrap_err();
        assert!(error.starts_with(BUDGET_REFUSAL_PREFIX), "{error}");
    }

    #[test]
    fn a_number_spill_just_within_the_budget_opens_with_every_value() {
        let (book, expected) = number_spills(1, 10);
        let cost = open_cost(&book);
        // Nine cells and nine rows added, none of them text.
        let added = 9 * (ADDED_CELL_BYTES + ADDED_ROW_BYTES);
        let past_allowance = added - cost.formulas * TEXT_BYTES_PER_FORMULA;
        let budget = needed_bytes(cost) + (past_allowance * 6).div_ceil(5);

        let mut refused = Model::from_workbook_within(book.clone(), "en", budget - 1).unwrap();
        assert!(refused.evaluate_opened().is_err());

        let mut model = Model::from_workbook_within(book, "en", budget).unwrap();
        model.evaluate_opened().unwrap();
        let values: Vec<CellValue> = (1..=10)
            .map(|row| model.get_cell_value_by_index(0, row, 1).unwrap())
            .collect();
        assert_eq!(values, expected);
        assert_eq!(values[9], CellValue::Number(10.0));
    }

    #[test]
    fn counts_cells_and_formulas() {
        let mut model = Model::new_empty("budget", "en", "UTC", "en").unwrap();
        model.set_user_input(0, 1, 1, "42".to_string()).unwrap();
        model.set_user_input(0, 2, 1, "=A1*2".to_string()).unwrap();
        let cost = open_cost(&model.workbook);
        assert_eq!(cost.cells, 2);
        assert_eq!(cost.formulas, 1);
    }

    #[test]
    fn a_formula_filled_down_is_one_shape() {
        let mut model = Model::new_empty("budget", "en", "UTC", "en").unwrap();
        for row in 1..=500 {
            model
                .set_user_input(0, row, 2, format!("=A{row}*2"))
                .unwrap();
            model
                .set_user_input(0, row, 3, format!("=A{row}+{row}"))
                .unwrap();
        }
        let cost = open_cost(&model.workbook);
        assert_eq!(cost.formulas, 1000);
        assert_eq!(cost.shapes, 501);
        let one_shape = OpenCost { shapes: 1, ..cost };
        assert_eq!(
            needed_bytes(cost) - needed_bytes(one_shape),
            500 * BYTES_PER_SHAPE
        );
    }

    // The lookup sheet of GitHub issue #212 at a million rows, refused before shapes were
    // kept once: it measured 3,782 MiB committed at the peak, which this charge covers
    // 1.2 times within the allowance of a 16 GB machine.
    #[test]
    fn a_million_rows_of_repeated_lookups_fit_sixty_percent_of_sixteen_gigabytes() {
        let cost = OpenCost {
            cells: 29_312_838,
            formulas: 21_000_143,
            shapes: 163,
            rows: 1_002_334,
            bytes: 213_068 * (60 + BYTES_PER_UNIQUE_STRING),
            result_text: 0,
        };
        let allowance = 17_043_439_616 * RAM_SHARE_PERCENT / 100;
        assert!(needed_bytes(cost) <= allowance, "{}", needed_bytes(cost));
        assert!(needed_bytes(cost) * 10 >= 3_782 * 1024 * 1024 * 12);
    }

    #[test]
    fn formula_cells_cost_more_than_value_cells() {
        let values = needed_bytes(OpenCost {
            cells: 1000,
            formulas: 0,
            shapes: 0,
            rows: 10,
            bytes: 0,
            result_text: 0,
        });
        let formulas = needed_bytes(OpenCost {
            cells: 1000,
            formulas: 1000,
            shapes: 0,
            rows: 10,
            bytes: 0,
            result_text: 0,
        });
        assert!(formulas > values);
        assert_eq!(formulas - values, 1000 * BYTES_PER_FORMULA);
    }

    #[test]
    fn every_measured_shape_is_charged_at_least_one_and_a_fifth_of_its_peak() {
        let mebibyte = 1024 * 1024;
        // (cells, formulas, formula shapes, rows, text and string bytes, committed peak in
        // MiB, release build); the lookup sheets read their strings at 60 B of text each.
        let measured = [
            (
                10_000_000,
                0,
                0,
                1_000_000,
                8_000_000 * (16 + BYTES_PER_UNIQUE_STRING),
                4_628,
            ),
            (3_000_000, 859_659, 628_902, 200_000, 628_902 * 20, 605),
            (3_000_000, 859_071, 13, 200_000, 13 * 20, 206),
            (10_485_760, 0, 0, 1_048_576, 0, 527),
            (
                599_997,
                420_144,
                163,
                22_334,
                9_735 * (60 + BYTES_PER_UNIQUE_STRING),
                89,
            ),
            (
                1_478_987,
                1_050_144,
                163,
                52_334,
                16_869 * (60 + BYTES_PER_UNIQUE_STRING),
                233,
            ),
            (
                5_873_740,
                4_200_144,
                163,
                202_334,
                50_057 * (60 + BYTES_PER_UNIQUE_STRING),
                916,
            ),
            (
                11_733_601,
                8_400_144,
                163,
                402_334,
                92_439 * (60 + BYTES_PER_UNIQUE_STRING),
                1_808,
            ),
            (
                29_312_838,
                21_000_143,
                163,
                1_002_334,
                213_068 * (60 + BYTES_PER_UNIQUE_STRING),
                3_782,
            ),
            (400_000, 200_000, 1, 200_000, 20, 94),
            (2_000_000, 1_000_000, 1, 1_000_000, 20, 504),
        ];
        for (cells, formulas, shapes, rows, bytes, peak) in measured {
            let charged = needed_bytes(OpenCost {
                cells,
                formulas,
                shapes,
                rows,
                bytes,
                result_text: 0,
            });
            assert!(
                charged * 10 >= peak * mebibyte * 12,
                "{cells} cells: {charged}"
            );
        }
    }

    // The same measurements of workbooks with formulas, whose text is 20 bytes a shape and 60 a
    // string. A row takes 84 bytes and each cell 36 more.
    #[test]
    fn what_formulas_hold_reaches_every_measured_peak() {
        let mebibyte = 1024 * 1024;
        // (cells, formulas, formula shapes, rows, strings, result text, committed peak in MiB).
        let measured = [
            (3_000_000, 859_659, 628_902, 200_000, 0, 0, 605),
            (3_000_000, 859_071, 13, 200_000, 0, 0, 206),
            (599_997, 420_144, 163, 22_334, 9_735, 0, 89),
            (1_478_987, 1_050_144, 163, 52_334, 16_869, 0, 233),
            (5_873_740, 4_200_144, 163, 202_334, 50_057, 0, 916),
            (11_733_601, 8_400_144, 163, 402_334, 92_439, 0, 1_808),
            (29_312_838, 21_000_143, 163, 1_002_334, 213_068, 0, 3_782),
            (400_000, 200_000, 1, 200_000, 0, 200 * 200_000, 94),
            (2_000_000, 1_000_000, 1, 1_000_000, 0, 200 * 1_000_000, 504),
        ];
        for (cells, formulas, shapes, rows, strings, result_text, peak) in measured {
            let formulas = formulas_held_bytes(OpenCost {
                formulas,
                shapes,
                ..OpenCost::default()
            });
            let of_strings = strings * (size_of::<String>() + 2 * list_bytes::<u8>(60))
                + table_bytes::<String, usize>(strings);
            let texts = result_text + 20 * shapes + of_strings as u64;
            let held = formulas + texts + 36 * cells + 84 * rows;
            assert!(held >= peak * mebibyte, "{cells} cells: {held}");
        }
    }

    #[test]
    fn the_importer_route_costs_more_than_the_streaming_route() {
        let cost = OpenCost {
            cells: 1000,
            formulas: 100,
            shapes: 0,
            rows: 10,
            bytes: 0,
            result_text: 0,
        };
        assert!(importer_needed_bytes(cost) > needed_bytes(cost));
    }

    #[test]
    fn array_formulas_are_counted_by_the_cells_they_reach() {
        let mut cells = ArrayCells::default();
        for _ in 0..5_000_000 {
            assert!(cells.claim(1));
        }
        for _ in 0..4 {
            assert!(cells.claim(1_000_000));
        }
        assert!(cells.claim(5));
        assert!(cells.claim(1));
        assert!(!cells.claim(2));
        assert!(!cells.claim(1));
        assert!(!cells.claim(u64::MAX));
    }

    #[test]
    fn a_refusal_never_shows_the_need_at_or_below_the_allowance() {
        let gigabyte = 1024 * 1024 * 1024;
        let budget = 9 * gigabyte + gigabyte / 2 - 1;
        let cost = OpenCost {
            cells: 1,
            formulas: 0,
            shapes: 0,
            rows: 0,
            bytes: 0,
            result_text: 0,
        };
        let error = refusal(cost, budget + 1, budget);
        assert!(error.contains("needs about 9.5 GB"), "{error}");
        assert!(error.contains("allows 9.4 GB"), "{error}");
        assert!(!error.contains("harm"), "{error}");
    }

    #[test]
    fn the_part_refusal_names_the_part() {
        let error = refusal_for_part("xl/worksheets/sheet2.xml", 827 << 20, 16, 9752 << 20);
        assert!(error.starts_with(BUDGET_REFUSAL_PREFIX));
        assert!(error.contains("xl/worksheets/sheet2.xml"), "{error}");
        assert!(error.contains("close other workbooks"), "{error}");
    }

    #[test]
    fn the_refusal_names_what_the_file_needs() {
        let cost = OpenCost {
            cells: 1000,
            formulas: 1000,
            shapes: 0,
            rows: 0,
            bytes: 0,
            result_text: 0,
        };
        assert!(check_cost(cost, needed_bytes(cost)).is_ok());
        let error = check_cost(cost, needed_bytes(cost) - 1).unwrap_err();
        assert!(error.starts_with(BUDGET_REFUSAL_PREFIX));
        assert!(error.contains("1000 formulas"));
        assert!(error.contains("close other workbooks"));
    }
}

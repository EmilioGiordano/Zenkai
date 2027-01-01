//! What is known while a cell uses a name. The names it reads are evaluated once each, however
//! many times their formulas repeat them: written twice, for each element of an array, or in a
//! LAMBDA that MAP calls. Without it a chain of names multiplies the work at each one.

use std::{collections::HashMap, mem::size_of, sync::Arc};

use crate::{
    calc_result::CalcResult,
    expressions::{
        parser::{ArrayNode, Node},
        token::Error,
        types::CellReferenceIndex,
    },
    model::Model,
    name_formulas::NameFormula,
};

// Two arrays of a million cells, 32 bytes each. A value that does not fit is worked out again,
// which counts towards `MAX_WORK`.
const MAX_KEPT_BYTES: usize = 64 * 1024 * 1024;

// The limit is this many times smaller in the crate's own tests, so that they reach it soon.
const SCALE: usize = if cfg!(test) { 1_000 } else { 1 };

// The most work done again for one use of a name: nodes evaluated, elements they give and cells
// read. At tens of ns each it is a few seconds, and room for the names that read a few times an
// array of millions of cells, too large to be kept: each time counts its cells and its elements.
// The first evaluation of each name is free, whatever its size, as its formula costs the same in a
// cell.
const MAX_WORK: usize = 100_000_000 / SCALE;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum NameReading {
    Value,
    /// The cells its formula gives, where it gives any.
    Reference,
}

#[derive(Default)]
pub(crate) struct NameUse {
    // The cell that uses the name. Another cell, evaluated because a name reads it, starts its
    // own, so what a cell gives does not depend on which is evaluated first.
    cell: Option<CellReferenceIndex>,
    // The sheet of the name being evaluated.
    scope: Option<u32>,
    // Whether the name being evaluated already was, so that its work counts.
    is_repeating: bool,
    work: usize,
    // The names evaluated, by the address of the formula, which does not change during an
    // evaluation, with the value of those that are kept.
    evaluated: HashMap<(usize, NameReading), Option<CalcResult>>,
    kept_bytes: usize,
}

fn value_bytes(value: &CalcResult) -> usize {
    match value {
        CalcResult::String(text) => text.len(),
        CalcResult::Array(rows) => rows
            .iter()
            .flatten()
            .map(|cell| match cell {
                ArrayNode::String(text) => size_of::<ArrayNode>() + text.len(),
                _ => size_of::<ArrayNode>(),
            })
            .sum(),
        _ => 0,
    }
}

fn takes_too_much(cell: CellReferenceIndex) -> CalcResult {
    CalcResult::new_error(
        Error::NAME,
        cell,
        "The names it reads take too much to evaluate".to_string(),
    )
}

impl Model<'_> {
    pub(crate) fn evaluate_name(
        &mut self,
        formula: &Arc<NameFormula>,
        reading: NameReading,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        if self.name_use.cell == Some(cell) {
            return self.evaluate_nested_name(formula, reading, cell);
        }
        let started = NameUse {
            cell: Some(cell),
            ..NameUse::default()
        };
        let outer = std::mem::replace(&mut self.name_use, started);
        let value = self.evaluate_name_formula(formula, reading, cell);
        let used = std::mem::replace(&mut self.name_use, outer);
        // Also when a name inside took the error for a value, as IFERROR does.
        if used.work > MAX_WORK {
            takes_too_much(cell)
        } else {
            value
        }
    }

    fn evaluate_nested_name(
        &mut self,
        formula: &Arc<NameFormula>,
        reading: NameReading,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        let key = (Arc::as_ptr(formula) as usize, reading);
        if self.name_use.work > MAX_WORK {
            return takes_too_much(cell);
        }
        let is_repeated = match self.name_use.evaluated.get(&key).cloned() {
            Some(Some(value)) => {
                self.count_work_of(&value);
                return value;
            }
            Some(None) => {
                self.count_work(1);
                true
            }
            None => {
                self.name_use.evaluated.insert(key, None);
                false
            }
        };
        let outer = std::mem::replace(&mut self.name_use.is_repeating, is_repeated);
        let value = self.evaluate_name_formula(formula, reading, cell);
        self.name_use.is_repeating = outer;
        // A LAMBDA lasts until the call that defined it ends, and a refused call or array is tried
        // again once there is room for it.
        let may_be_kept = !formula.is_random()
            && !matches!(value, CalcResult::Lambda(_))
            && self.refused_lambda_call(cell).is_none()
            && !self.is_array_refused;
        if may_be_kept {
            let bytes = value_bytes(&value);
            if self.name_use.kept_bytes.saturating_add(bytes) <= MAX_KEPT_BYTES {
                self.name_use.kept_bytes += bytes;
                self.name_use.evaluated.insert(key, Some(value.clone()));
            }
        }
        value
    }

    fn evaluate_name_formula(
        &mut self,
        formula: &NameFormula,
        reading: NameReading,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        let outer = std::mem::replace(&mut self.name_use.scope, formula.scope());
        let node = formula.read_from(cell);
        let value = match reading {
            NameReading::Value => self.evaluate_node_in_context(&node, cell),
            NameReading::Reference => self.evaluate_argument(&node, cell),
        };
        self.name_use.scope = outer;
        value
    }

    fn count_work(&mut self, units: usize) {
        self.name_use.work = self.name_use.work.saturating_add(units);
    }

    /// Whether the name that is being evaluated was evaluated before for the same cell, so that
    /// each cell it reads counts as work.
    #[inline]
    pub(crate) fn is_repeating_a_name(&self) -> bool {
        self.name_use.is_repeating
    }

    /// For a cell that is read without [`Model::evaluate_cell`].
    #[inline]
    pub(crate) fn count_cell_read(&mut self) {
        if self.name_use.is_repeating {
            self.count_work(1);
        }
    }

    pub(crate) fn count_work_of(&mut self, value: &CalcResult) {
        if self.name_use.is_repeating {
            self.count_work(1 + value_bytes(value) / size_of::<ArrayNode>());
        }
    }

    pub(crate) fn evaluate_node_in_context(
        &mut self,
        node: &Node,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        let held = self.live_bytes;
        let mut value = self.evaluate_node_uncounted(node, cell);
        self.leave_only(held, &mut value, cell);
        self.count_work_of(&value);
        value
    }

    /// The work of evaluating the cell itself is not of the name that reads it: it is done once,
    /// and whether it was done before depends on the order.
    pub(crate) fn evaluate_cell(&mut self, cell: CellReferenceIndex) -> CalcResult {
        let is_repeating = std::mem::take(&mut self.name_use.is_repeating);
        if is_repeating {
            self.count_work(1);
        }
        let value = self.evaluate_cell_uncounted(cell);
        self.name_use.is_repeating = is_repeating;
        value
    }

    /// The sheet whose names are found before those of the workbook: that of `cell`, or that of
    /// the name it is evaluating, `None` when it is one of the workbook.
    pub(crate) fn sheet_of_names(&self, cell: CellReferenceIndex) -> Option<u32> {
        if self.name_use.cell == Some(cell) {
            self.name_use.scope
        } else {
            Some(cell.sheet)
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::{
        model::{CellState, ParsedDefinedName},
        test::util::new_empty_model,
        types::Cell,
    };

    const ELEMENTS: usize = 5_000;
    const CELL: CellReferenceIndex = CellReferenceIndex {
        sheet: 0,
        row: 1,
        column: 9,
    };

    fn formula_of(model: &Model, name: &str) -> Arc<NameFormula> {
        match model.get_parsed_defined_name(name, None) {
            Ok(Some(ParsedDefinedName::Formula(formula))) => formula,
            _ => unreachable!("{name} holds a formula"),
        }
    }

    // `n_0` holds the formula and each name after it adds the one before to itself. Column A
    // holds a number in as many rows as elements.
    fn doubling(formula: &str, count: usize) -> Model<'static> {
        let mut model = new_empty_model();
        let cells = &mut model.workbook.worksheets[0].sheet_data;
        for row in 1..=ELEMENTS as i32 {
            cells.insert(row, 1, Cell::NumberCell { v: 1.0, s: 0 });
        }
        model.new_defined_name("n_0", None, formula).unwrap();
        for index in 1..=count {
            let before = index - 1;
            let twice = format!("=n_{before}+n_{before}");
            let name = format!("n_{index}");
            model.new_defined_name(&name, None, &twice).unwrap();
        }
        model
    }

    // Evaluates the name inside a use of another, with no room to keep an array.
    fn work_of(model: &mut Model, name: &str) -> usize {
        model.name_use = NameUse {
            cell: Some(CELL),
            kept_bytes: MAX_KEPT_BYTES,
            ..NameUse::default()
        };
        let formula = formula_of(model, name);
        model.with_room_for_lambdas(|model| {
            model.evaluate_name(&formula, NameReading::Value, CELL);
        });
        std::mem::take(&mut model.name_use).work
    }

    #[test]
    fn a_name_evaluated_again_counts_what_it_builds_and_reads() {
        for formula in [
            "=SEQUENCE(5000)",
            "=SEQUENCE(5000)+RAND()",
            "=SUM(SEQUENCE(5000))+RAND()",
            "=SUM(Sheet1!$A$1:$A$5000)+RAND()",
            "=SUM(MAP(SEQUENCE(5000),LAMBDA(x,x)))+RAND()",
        ] {
            let mut model = doubling(formula, 13);
            assert_eq!(work_of(&mut model, "n_0"), 0, "{formula}");
            let once = work_of(&mut model, "n_1");
            assert!(once >= ELEMENTS, "{formula} counts {once}");
            // All of it would be 8191 times `once`.
            let work = work_of(&mut model, "n_13");
            assert!(work > MAX_WORK, "{formula} counts {work}");
            assert!(work < MAX_WORK + 20 * once, "{formula} counts {work}");
        }
    }

    #[test]
    fn a_use_past_the_most_work_gives_name() {
        let mut model = doubling("=SUM(SEQUENCE(5000))+RAND()", 13);
        model._set("I1", "=IFERROR(n_13,1)");
        model._set("I2", "=n_13");
        model._set("I3", "=n_2>0");
        model.evaluate();
        assert_eq!(model._get_text("I2"), "#NAME?");
        assert_eq!(model._get_text("I1"), "1");
        assert_eq!(model._get_text("I3"), "TRUE");
    }

    // `A1:H500000*1` read four times, which is 24 million units.
    #[test]
    fn a_few_reads_of_an_array_of_millions_fit() {
        let rows = 4_000_000 / SCALE;
        let mut model = doubling(&format!("=Sheet1!$A$1:$A${rows}*1"), 0);
        let total = "=MAX(n_0)-MIN(n_0)+AVERAGE(n_0)+SUM(n_0)";
        model.new_defined_name("total", None, total).unwrap();
        let work = work_of(&mut model, "total");
        assert!(work >= 3 * 2 * rows, "counts {work}");
        assert!(work <= MAX_WORK / 3, "counts {work}");
    }

    // Each takes the error of the one before for a value, but not the use.
    #[test]
    fn a_name_that_catches_the_error_does_not_hide_the_limit() {
        let mut model = new_empty_model();
        model.new_defined_name("n_0", None, "=RAND()").unwrap();
        for index in 1..=12 {
            let before = index - 1;
            let formula = format!("=IFERROR(SUM(MAP({{1,1,1,1,1,1,1,1}},LAMBDA(x,n_{before}))),1)");
            let name = format!("n_{index}");
            model.new_defined_name(&name, None, &formula).unwrap();
        }
        model._set("I1", "=n_12");
        model.evaluate();
        assert_eq!(model._get_text("I1"), "#NAME?");
    }

    // Also when the values of the range are kept, so no cell is evaluated.
    #[test]
    fn the_cells_a_criterion_reads_again_are_counted() {
        for formula in [
            "=COUNTIF(Sheet1!$A$1:$A$5000,\">\"&RAND())",
            "=SUMIF(Sheet1!$A$1:$A$5000,\">\"&RAND())",
            "=AVERAGEIFS(Sheet1!$A$1:$A$5000,Sheet1!$A$1:$A$5000,\">\"&RAND())",
        ] {
            let mut model = doubling(formula, 1);
            for is_kept in [false, true] {
                if is_kept {
                    model.criteria_ranges.start_full();
                }
                assert_eq!(work_of(&mut model, "n_0"), 0, "{formula}");
                let work = work_of(&mut model, "n_1");
                assert!(work >= ELEMENTS, "{formula} counts {work}");
                assert!(work < 4 * ELEMENTS, "{formula} counts {work}");
            }
        }
    }

    #[test]
    fn the_first_evaluation_of_each_name_is_free_whatever_its_size() {
        let mut model = new_empty_model();
        let elements = 2 * MAX_WORK;
        for (name, formula) in [
            ("large", format!("=SUM(SEQUENCE({elements}))+RAND()*0")),
            ("other", format!("=SUM(SEQUENCE({elements}))+large")),
            ("total", "=other+1".to_string()),
        ] {
            model.new_defined_name(name, None, &formula).unwrap();
        }
        assert_eq!(work_of(&mut model, "total"), 0);
        model._set("I1", "=total>0");
        model.evaluate();
        assert_eq!(model._get_text("I1"), "TRUE");
    }

    #[test]
    fn evaluating_the_cell_a_name_reads_is_not_work_of_the_name() {
        let mut model = new_empty_model();
        model._set("A1", "=SUM(SEQUENCE(5000))");
        model.evaluate();
        for is_pending in [false, true] {
            if is_pending {
                model.cells.insert((0, 1, 1), CellState::Pending);
            }
            model.name_use = NameUse {
                cell: Some(CELL),
                is_repeating: true,
                ..NameUse::default()
            };
            let read = CellReferenceIndex { column: 1, ..CELL };
            assert!(matches!(model.evaluate_cell(read), CalcResult::Number(_)));
            assert_eq!(std::mem::take(&mut model.name_use).work, 1);
        }
    }

    #[test]
    fn a_value_is_kept_only_while_it_fits() {
        let mut model = new_empty_model();
        model.new_defined_name("word", None, "=\"abcd\"").unwrap();
        let word = formula_of(&model, "word");
        for (free, kept) in [(4, 1), (3, 0)] {
            model.name_use = NameUse {
                cell: Some(CELL),
                kept_bytes: MAX_KEPT_BYTES - free,
                ..NameUse::default()
            };
            for _ in 0..2 {
                let value = model.evaluate_name(&word, NameReading::Value, CELL);
                assert!(matches!(value, CalcResult::String(text) if text == "abcd"));
            }
            let values = model.name_use.evaluated.values().flatten();
            assert_eq!(values.count(), kept);
            assert_eq!(model.name_use.work == 0, kept == 1);
        }
    }
}

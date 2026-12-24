//! What is known while a cell uses a name. The names it reads are evaluated once each, however
//! many times their formulas repeat them: written twice, for each element of an array, or in a
//! LAMBDA that MAP calls. Without it a chain of names multiplies the work at each one.

use std::{collections::HashMap, mem::size_of, sync::Arc};

use crate::{
    calc_result::CalcResult,
    expressions::{parser::ArrayNode, token::Error, types::CellReferenceIndex},
    model::Model,
    name_formulas::{NameFormula, MAX_NODES},
};

// Two arrays of a million cells, 32 bytes each. A value that does not fit is worked out again,
// which counts towards `MAX_NODES`.
const MAX_KEPT_BYTES: usize = 64 * 1024 * 1024;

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
    // Those of the names inside, each time one is evaluated.
    nodes: usize,
    // By the address of the formula, which does not change during an evaluation.
    kept: HashMap<(usize, NameReading), CalcResult>,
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
        if used.nodes > MAX_NODES {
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
        if let Some(value) = self.name_use.kept.get(&key) {
            return value.clone();
        }
        self.name_use.nodes = self.name_use.nodes.saturating_add(formula.nodes());
        if self.name_use.nodes > MAX_NODES {
            return takes_too_much(cell);
        }
        let value = self.evaluate_name_formula(formula, reading, cell);
        if !formula.is_random() {
            let bytes = value_bytes(&value);
            if self.name_use.kept_bytes.saturating_add(bytes) <= MAX_KEPT_BYTES {
                self.name_use.kept_bytes += bytes;
                self.name_use.kept.insert(key, value.clone());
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
            NameReading::Reference => self.evaluate_reference_operand(&node, cell),
        };
        self.name_use.scope = outer;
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
    use crate::{model::ParsedDefinedName, test::util::new_empty_model};

    #[test]
    fn a_value_is_kept_only_while_it_fits() {
        let mut model = new_empty_model();
        model.new_defined_name("word", None, "=\"abcd\"").unwrap();
        let Ok(Some(ParsedDefinedName::Formula(word))) =
            model.get_parsed_defined_name("word", None)
        else {
            unreachable!("a constant is a formula");
        };
        let cell = CellReferenceIndex {
            sheet: 0,
            row: 1,
            column: 1,
        };
        for (free, kept) in [(4, 1), (3, 0)] {
            model.name_use = NameUse {
                cell: Some(cell),
                kept_bytes: MAX_KEPT_BYTES - free,
                ..NameUse::default()
            };
            for _ in 0..2 {
                let value = model.evaluate_name(&word, NameReading::Value, cell);
                assert!(matches!(value, CalcResult::String(text) if text == "abcd"));
            }
            assert_eq!(model.name_use.kept.len(), kept);
            assert_eq!(model.name_use.nodes, word.nodes() * (2 - kept));
        }
    }
}

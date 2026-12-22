use std::collections::HashMap;
use std::mem::size_of;

use crate::{
    calc_result::CalcResult,
    cast::calc_result_to_array_node,
    expressions::{parser::ArrayNode, types::CellReferenceIndex},
    model::Model,
};

// Totals one formula may leave kept for the next edit. A list written by hand stays under it;
// a column of criteria would spend the whole budget of kept values on its own totals.
const KEPT_CRITERIA: usize = 64;
// Bounds the answers remembered for criteria that repeat, about 400,000 short ones.
const ANSWERS_BYTES: usize = 64 << 20;

#[derive(PartialEq, Eq, Hash)]
enum CriterionValue {
    Number(u64),
    Text(Box<str>),
    Boolean(bool),
    Error(String),
    Empty,
}

impl CriterionValue {
    fn new(node: &ArrayNode) -> CriterionValue {
        match node {
            ArrayNode::Number(number) => CriterionValue::Number(number.to_bits()),
            ArrayNode::String(text) => CriterionValue::Text(text.as_str().into()),
            ArrayNode::Boolean(boolean) => CriterionValue::Boolean(*boolean),
            ArrayNode::Error(error) => CriterionValue::Error(error.to_string()),
            ArrayNode::Empty => CriterionValue::Empty,
        }
    }

    fn bytes(&self) -> usize {
        let text = match self {
            CriterionValue::Text(text) => text.len(),
            CriterionValue::Error(error) => error.len(),
            _ => 0,
        };
        size_of::<CriterionValue>() + text
    }
}

fn criterion(node: &ArrayNode, cell: CellReferenceIndex) -> CalcResult {
    match node {
        ArrayNode::Number(number) => CalcResult::Number(*number),
        ArrayNode::Boolean(boolean) => CalcResult::Boolean(*boolean),
        ArrayNode::String(text) => CalcResult::String(text.clone()),
        ArrayNode::Error(error) => CalcResult::new_error(error.clone(), cell, String::new()),
        ArrayNode::Empty => CalcResult::EmptyCell,
    }
}

impl Model<'_> {
    // OFFSET and INDIRECT give one cell as a range, and an operator over it an array: answered
    // with an array, it would drop the kept totals of every other formula.
    pub(crate) fn single_criterion(
        &mut self,
        value: CalcResult,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        match value {
            CalcResult::Range { left, right } if left == right => self.evaluate_cell(left),
            CalcResult::Array(array) => match array.as_slice() {
                [row] if row.len() == 1 => criterion(&row[0], cell),
                _ => CalcResult::Array(array),
            },
            value => value,
        }
    }

    /// Calls `compute` with the criteria of COUNTIFS, SUMIFS and the functions like them: once
    /// when each is a single value, and once per element, giving an array, when any is a range
    /// or an array. `compute` is also told whether to keep its total for the next edit. The
    /// lookup functions call it with the values they look for.
    pub(crate) fn per_criteria(
        &mut self,
        criteria: Vec<CalcResult>,
        cell: CellReferenceIndex,
        mut compute: impl FnMut(&mut Self, &[CalcResult], bool) -> CalcResult,
    ) -> CalcResult {
        let criteria: Vec<CalcResult> = criteria
            .into_iter()
            .map(|value| self.single_criterion(value, cell))
            .collect();
        if !criteria.iter().any(CalcResult::is_range_or_array) {
            return compute(self, &criteria, true);
        }
        // COUNTIF(A:A,A:A) asks the same of every repeated value, and of every blank.
        let mut answers: HashMap<Vec<CriterionValue>, ArrayNode> = HashMap::new();
        let mut bytes_left = ANSWERS_BYTES;
        let mut computed: usize = 0;
        // As in Excel, a criterion whose shape does not fit is `#N/A`, which matches no number:
        // COUNTIFS gives 0 there and not an error.
        self.lift_choices(criteria, cell, |model, elements| {
            let key: Vec<CriterionValue> = elements
                .iter()
                .map(|node| CriterionValue::new(node))
                .collect();
            if let Some(answer) = answers.get(&key) {
                return Ok(answer.clone());
            }
            let criteria: Vec<CalcResult> =
                elements.iter().map(|node| criterion(node, cell)).collect();
            let answer =
                calc_result_to_array_node(compute(model, &criteria, computed < KEPT_CRITERIA));
            computed += 1;
            let bytes = size_of::<(Vec<CriterionValue>, ArrayNode)>()
                + key.iter().map(CriterionValue::bytes).sum::<usize>();
            if bytes <= bytes_left {
                bytes_left -= bytes;
                answers.insert(key, answer.clone());
            }
            Ok(answer)
        })
    }
}

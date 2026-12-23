use crate::{
    calc_result::CalcResult,
    expressions::{
        parser::{ArrayNode, Node},
        token::Error,
        types::CellReferenceIndex,
    },
    functions::{
        lift::ElementError, lookup_and_reference::array_node_to_calc_result, util::compare_values,
    },
    model::Model,
    reference_operand::ReadArgument,
};

use super::NO_MATCH;

impl<'a> Model<'a> {
    /// =SWITCH(expression, case1, value1, [case, value]*, [default])
    pub(crate) fn fn_switch(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.switch_reading(args, cell, Self::evaluate_node_in_context)
    }

    pub(crate) fn switch_reading(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        read: ReadArgument<'a>,
    ) -> CalcResult {
        let args_count = args.len();
        if args_count < 3 {
            return CalcResult::new_args_number_error(cell);
        }
        let expr = self.evaluate_node_in_context(&args[0], cell);
        if expr.is_error() {
            return expr;
        }
        if expr.is_range_or_array() {
            return self.switch_elements(args, cell, vec![(0, expr)]);
        }

        // How many cases we have?
        // 3, 4 args -> 1 case
        let case_count = (args_count - 1) / 2;
        let mut cases = Vec::new();
        for case_index in 0..case_count {
            let position = 2 * case_index + 1;
            let case = self.evaluate_node_in_context(&args[position], cell);
            if case.is_error() {
                return case;
            }
            if case.is_range_or_array() {
                cases.insert(0, (0, expr));
                cases.push((position, case));
                return self.switch_elements(args, cell, cases);
            }
            if compare_values(&expr, &case) == 0 {
                return read(self, &args[position + 1], cell);
            }
            cases.push((position, case));
        }
        // None of the cases matched so we return the default
        // If there is an even number of args is the last one otherwise is #N/A
        if args_count.is_multiple_of(2) {
            return read(self, &args[args_count - 1], cell);
        }
        CalcResult::new_error(Error::NA, cell, NO_MATCH.to_string())
    }

    fn switch_elements(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        read: Vec<(usize, CalcResult)>,
    ) -> CalcResult {
        let values = self.evaluate_rest(args, cell, read);
        self.lift_choices(values, cell, |_, elements| {
            if let ArrayNode::Error(error) = elements[0] {
                return Err(error.clone().into());
            }
            let expr = array_node_to_calc_result(elements[0], cell);
            let mut rest = elements[1..].chunks_exact(2);
            for case_and_value in rest.by_ref() {
                if let ArrayNode::Error(error) = case_and_value[0] {
                    return Err(error.clone().into());
                }
                if compare_values(&expr, &array_node_to_calc_result(case_and_value[0], cell)) == 0 {
                    return Ok(case_and_value[1].clone());
                }
            }
            match rest.remainder().first() {
                Some(default) => Ok((*default).clone()),
                None => Err(ElementError::new(Error::NA, NO_MATCH)),
            }
        })
    }
}

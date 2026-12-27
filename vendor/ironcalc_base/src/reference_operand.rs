use crate::{
    calc_result::{CalcResult, Range},
    expressions::{
        parser::{ArrayNode, Node},
        token::Error,
        types::CellReferenceIndex,
    },
    functions::Function,
    implicit_intersection::implicit_intersection,
    model::{Model, ParsedDefinedName},
    name_use::NameReading,
};

/// How a function that gives one of its arguments reads the one it gives.
pub(crate) type ReadArgument<'a> = fn(&mut Model<'a>, &Node, CellReferenceIndex) -> CalcResult;

impl<'a> Model<'a> {
    // The reference an operand gives. `INDEX(...)` and a name of one cell give the cell itself,
    // which is not read, while `evaluate_node_with_reference` gives the value in it.
    pub(crate) fn evaluate_reference_operand(
        &mut self,
        node: &Node,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        match node.without_parentheses() {
            Node::FunctionKind {
                kind: Function::Index,
                args,
            } => self.index_reference(args, cell),
            node @ Node::DefinedNameKind((name, scope, _)) => {
                match self.get_parsed_defined_name(name, *scope) {
                    Ok(Some(ParsedDefinedName::CellReference(reference))) => {
                        self.reference_range(reference, reference)
                    }
                    Ok(Some(ParsedDefinedName::Formula(formula))) => {
                        self.evaluate_name(&formula, NameReading::Reference, cell)
                    }
                    _ => self.evaluate_node_with_reference(node, cell),
                }
            }
            // Whole, as `evaluate_node_with_reference` reads a range with an `@`.
            Node::ImplicitIntersection { child, .. }
                if matches!(child.without_parentheses(), Node::DefinedNameKind(_)) =>
            {
                self.evaluate_reference_operand(child, cell)
            }
            node => self.evaluate_node_with_reference(node, cell),
        }
    }

    // An argument as a function reads it that ignores the text or boolean of a cell but not one
    // of its own: the reference where there is one, whichever function gives it.
    pub(crate) fn evaluate_argument(
        &mut self,
        node: &Node,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        let node = node.without_parentheses();
        match node {
            Node::ReferenceKind { .. } | Node::DefinedNameKind(_) => {
                self.evaluate_reference_operand(node, cell)
            }
            Node::NamedVariableKind { id: Some(id), .. } => {
                match self.variable_cells.get(&(*id as usize)).copied() {
                    Some(reference) => self.reference_range(reference, reference),
                    None => self.evaluate_node_in_context(node, cell),
                }
            }
            Node::FunctionKind { kind, args } => match kind {
                Function::Index => self.index_argument(args, cell),
                Function::If => self.if_reading(args, cell, Self::evaluate_argument),
                Function::Ifs => self.ifs_reading(args, cell, Self::evaluate_argument),
                Function::Switch => self.switch_reading(args, cell, Self::evaluate_argument),
                Function::Choose => self.choose_reading(args, cell, Self::evaluate_argument),
                // Deliberate Excel quirk: IFERROR and IFNA give the value of a cell, not the cell.
                Function::Xlookup => self.xlookup_reading(args, cell, Self::evaluate_argument),
                _ => self.evaluate_node_in_context(node, cell),
            },
            Node::ImplicitIntersection { child, .. }
                if matches!(
                    child.without_parentheses(),
                    Node::RangeKind { .. } | Node::DefinedNameKind(_)
                ) =>
            {
                let cells = match self.evaluate_reference_operand(child, cell) {
                    CalcResult::Range { left, right } => Range { left, right },
                    CalcResult::Array(array) => return self.top_left_value(&array, cell),
                    value => return value,
                };
                match implicit_intersection(&cell, &cells) {
                    Some(reference) => CalcResult::Range {
                        left: reference,
                        right: reference,
                    },
                    None => self.evaluate_node_in_context(node, cell),
                }
            }
            _ => self.evaluate_node_in_context(node, cell),
        }
    }

    // The reference instead of `value`, which `node` gave, when it is that of a cell. Asked only for
    // a text or a boolean: read as references, the names that hold an array would build it again.
    pub(crate) fn with_its_cell(
        &mut self,
        value: CalcResult,
        node: &Node,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        match node.without_parentheses() {
            Node::DefinedNameKind(_)
            | Node::NamedVariableKind { .. }
            | Node::ImplicitIntersection { .. }
            | Node::FunctionKind {
                kind:
                    Function::Index
                    | Function::If
                    | Function::Ifs
                    | Function::Switch
                    | Function::Choose
                    | Function::Xlookup,
                ..
            } => self.evaluate_argument(node, cell),
            _ => value,
        }
    }

    // Excel takes the top left value of an array with an `@`, whatever the cell's position.
    pub(crate) fn top_left_value(
        &self,
        array: &[Vec<ArrayNode>],
        cell: CellReferenceIndex,
    ) -> CalcResult {
        match array.first().and_then(|row| row.first()) {
            Some(value) => self.array_node_value(value, cell),
            None => CalcResult::new_error(
                Error::CALC,
                cell,
                "Implicit intersection of an empty array".to_string(),
            ),
        }
    }

    // `left:right`, the smallest range that holds both references, in whatever order they come.
    pub(crate) fn range_between(
        &mut self,
        left: &Node,
        right: &Node,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        let (first, last) = match (
            self.evaluate_reference_operand(left, cell),
            self.evaluate_reference_operand(right, cell),
        ) {
            (
                CalcResult::Range {
                    left: left1,
                    right: right1,
                },
                CalcResult::Range {
                    left: left2,
                    right: right2,
                },
            ) if [right1, left2, right2]
                .iter()
                .all(|corner| corner.sheet == left1.sheet) =>
            {
                ([left1, left2], [right1, right2])
            }
            (error @ CalcResult::Error { .. }, _) | (_, error @ CalcResult::Error { .. }) => {
                return error
            }
            _ => return CalcResult::new_error(Error::VALUE, cell, "Invalid range".to_string()),
        };
        CalcResult::Range {
            left: CellReferenceIndex {
                sheet: first[0].sheet,
                row: first[0].row.min(first[1].row),
                column: first[0].column.min(first[1].column),
            },
            right: CellReferenceIndex {
                sheet: first[0].sheet,
                row: last[0].row.max(last[1].row),
                column: last[0].column.max(last[1].column),
            },
        }
    }
}

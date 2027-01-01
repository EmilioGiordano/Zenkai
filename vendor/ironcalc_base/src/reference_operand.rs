use crate::{
    calc_result::{CalcResult, Range},
    expressions::{parser::Node, token::Error, types::CellReferenceIndex},
    functions::Function,
    implicit_intersection::implicit_intersection,
    model::{Model, ParsedDefinedName},
    name_use::NameReading,
};

/// How a function that gives one of its arguments reads the one it gives.
pub(crate) type ReadArgument<'a> = fn(&mut Model<'a>, &Node, CellReferenceIndex) -> CalcResult;

impl<'a> Model<'a> {
    // What `@` leaves of an operand, one cell or one value at most: the cell of a reference in the
    // row or column of the formula, or the top left value of an array, wherever the formula is.
    fn intersect(&self, operand: CalcResult, cell: CellReferenceIndex) -> CalcResult {
        match operand {
            CalcResult::Range { left, right } => {
                match implicit_intersection(&cell, &Range { left, right }) {
                    Some(only) => CalcResult::Range {
                        left: only,
                        right: only,
                    },
                    None => CalcResult::new_error(
                        Error::VALUE,
                        cell,
                        format!("Error with Implicit Intersection in cell {cell:?}"),
                    ),
                }
            }
            CalcResult::Array(array) => match array.first().and_then(|row| row.first()) {
                Some(value) => self.array_node_value(value, cell),
                None => CalcResult::new_error(
                    Error::CALC,
                    cell,
                    "Implicit intersection of an empty array".to_string(),
                ),
            },
            value => value,
        }
    }

    // What `@` leaves of the node it is written before. No array is held after it.
    pub(crate) fn intersected(
        &mut self,
        child: &Node,
        cell: CellReferenceIndex,
        read: ReadArgument<'a>,
    ) -> CalcResult {
        let held = self.live_bytes;
        let operand = read(self, child, cell);
        self.live_bytes = held;
        self.intersect(operand, cell)
    }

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
            } => {
                let held = self.live_bytes;
                let mut value = self.index_reference(args, cell);
                self.leave_only(held, &mut value, cell);
                value
            }
            node @ Node::DefinedNameKind((name, scope, _)) => {
                match self.get_parsed_defined_name(name, *scope) {
                    Ok(Some(ParsedDefinedName::CellReference(reference))) => {
                        self.reference_range(reference, reference)
                    }
                    Ok(Some(ParsedDefinedName::Formula(formula))) => {
                        let held = self.live_bytes;
                        let mut value = self.evaluate_name(&formula, NameReading::Reference, cell);
                        self.leave_only(held, &mut value, cell);
                        value
                    }
                    _ => self.evaluate_node_with_reference(node, cell),
                }
            }
            Node::ImplicitIntersection { child, .. }
                if matches!(child.without_parentheses(), Node::DefinedNameKind(_)) =>
            {
                self.intersected(child, cell, Self::evaluate_reference_operand)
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
            Node::FunctionKind { kind, args } => {
                let held = self.live_bytes;
                let mut value = match kind {
                    Function::Index => self.index_reference(args, cell),
                    Function::If => self.if_reading(args, cell, Self::evaluate_argument),
                    Function::Ifs => self.ifs_reading(args, cell, Self::evaluate_argument),
                    Function::Switch => self.switch_reading(args, cell, Self::evaluate_argument),
                    Function::Choose => self.choose_reading(args, cell, Self::evaluate_argument),
                    Function::Let => self.evaluate_let(args, cell, Self::evaluate_argument),
                    // Deliberate Excel quirk: IFERROR and IFNA give the value of a cell, not the
                    // cell.
                    Function::Xlookup => self.xlookup_reading(args, cell, Self::evaluate_argument),
                    _ => return self.evaluate_node_in_context(node, cell),
                };
                self.leave_only(held, &mut value, cell);
                value
            }
            Node::ImplicitIntersection { child, .. }
                if matches!(
                    child.without_parentheses(),
                    Node::RangeKind { .. } | Node::DefinedNameKind(_)
                ) =>
            {
                self.evaluate_reference_operand(node, cell)
            }
            _ => self.evaluate_node_in_context(node, cell),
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

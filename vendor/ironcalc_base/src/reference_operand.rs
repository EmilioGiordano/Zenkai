use crate::{
    calc_result::CalcResult,
    expressions::{parser::Node, token::Error, types::CellReferenceIndex},
    functions::Function,
    model::{Model, ParsedDefinedName},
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
                    Ok(Some(ParsedDefinedName::CellReference(reference))) => CalcResult::Range {
                        left: reference,
                        right: reference,
                    },
                    _ => self.evaluate_node_with_reference(node, cell),
                }
            }
            node => self.evaluate_node_with_reference(node, cell),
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

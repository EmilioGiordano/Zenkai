use std::collections::HashSet;

use crate::{
    calc_result::CalcResult,
    expressions::{parser::Node, token::Error, types::CellReferenceIndex},
    functions::Function,
    model::{Model, ParsedDefinedName},
    reference_operand::ReadArgument,
};

/// Recursively walks `node`, replacing every `NamedVariableKind { name, id: None }` whose
/// name matches `target` with `id: Some(id)`.
///
/// When a nested LET is encountered that binds the same name, the walk stops past that
/// pair's value expression — the inner LET will assign its own id for subsequent uses.
pub(super) fn assign_variable_ids(node: &mut Node, target: &str, id: u32) {
    match node {
        Node::NamedVariableKind { name, id: var_id } if name == target && var_id.is_none() => {
            *var_id = Some(id);
        }
        Node::NamedFunctionKind {
            name,
            id: var_id,
            args,
        } => {
            if name == target && var_id.is_none() {
                *var_id = Some(id);
            }
            for arg in args.iter_mut() {
                assign_variable_ids(arg, target, id);
            }
        }
        Node::FunctionKind { kind, args } => {
            if *kind == Function::Let {
                let n_pairs = (args.len().saturating_sub(1)) / 2;
                // Find the first pair index where the inner LET shadows `target`.
                let shadow_pair = (0..n_pairs).find(|&k| {
                    matches!(&args[2 * k], Node::NamedVariableKind { name, .. } if name == target)
                });
                for i in 0..args.len() {
                    // Odd indices are value expressions; the last (even) index is the body.
                    // Even indices that are not the last are name declarations — never patch.
                    let is_declaration = i % 2 == 0 && i < args.len() - 1;
                    if is_declaration {
                        continue;
                    }
                    // Beyond the shadow pair's own value expression the name is shadowed.
                    if let Some(k) = shadow_pair {
                        if i > 2 * k + 1 {
                            continue;
                        }
                    }
                    assign_variable_ids(&mut args[i], target, id);
                }
            } else {
                for arg in args.iter_mut() {
                    assign_variable_ids(arg, target, id);
                }
            }
        }
        Node::OpSumKind { left, right, .. }
        | Node::OpProductKind { left, right, .. }
        | Node::OpPowerKind { left, right, .. }
        | Node::CompareKind { left, right, .. }
        | Node::OpConcatenateKind { left, right } => {
            assign_variable_ids(left, target, id);
            assign_variable_ids(right, target, id);
        }
        Node::UnaryKind { right, .. } => assign_variable_ids(right, target, id),
        Node::ImplicitIntersection { child, .. }
        | Node::SpillRangeOperator { child }
        | Node::ParenthesesKind { child } => {
            assign_variable_ids(child, target, id);
        }
        Node::OpRangeKind { left, right } => {
            assign_variable_ids(left, target, id);
            assign_variable_ids(right, target, id);
        }
        Node::LambdaDefKind { parameters, body } => {
            // If a LAMBDA parameter shadows `target`, don't recurse into the body.
            let shadowed = parameters.iter().any(|p| p.name == target);
            if !shadowed {
                assign_variable_ids(body, target, id);
            }
        }
        Node::LambdaCallKind { lambda, args } => {
            assign_variable_ids(lambda, target, id);
            for arg in args.iter_mut() {
                assign_variable_ids(arg, target, id);
            }
        }
        _ => {}
    }
}

impl<'a> Model<'a> {
    pub(super) fn bind_variable(&mut self, id: usize, node: &Node, cell: CellReferenceIndex) {
        // What was refused is only of the parts of the formula that read the variable.
        let (value, is_refused) =
            self.evaluate_apart(cell, |model| model.evaluate_noting_cell(node, cell));
        let noted_cell = self.noted_cell.take();
        if is_refused {
            self.set_refused_variable(id, value);
            return;
        }
        if let Some(reference) = noted_cell {
            self.variable_cells.insert(id, reference);
        }
        self.set_variable(id, value);
    }

    // The value of the node, with the cell it was read from in `noted_cell` when it is that of one
    // cell. The cell is noted last: evaluating a value can bind other variables.
    fn evaluate_noting_cell(&mut self, node: &Node, cell: CellReferenceIndex) -> CalcResult {
        let node = node.without_parentheses();
        let Node::FunctionKind { kind, args } = node else {
            let value = self.evaluate_node_in_context(node, cell);
            self.noted_cell = self.cell_named_by(node, cell);
            return value;
        };
        let held = self.live_bytes;
        let mut value = match kind {
            Function::If => self.if_reading(args, cell, Self::evaluate_noting_cell),
            Function::Ifs => self.ifs_reading(args, cell, Self::evaluate_noting_cell),
            Function::Switch => self.switch_reading(args, cell, Self::evaluate_noting_cell),
            Function::Choose => self.choose_reading(args, cell, Self::evaluate_chosen),
            Function::Index => {
                let picked = self.index_reading(args, cell);
                self.value_noting_cell(picked)
            }
            Function::Xlookup => {
                let picked = self.xlookup_reading(args, cell, Self::evaluate_to_noted_cell);
                self.value_noting_cell(picked)
            }
            _ => return self.evaluate_node_in_context(node, cell),
        };
        self.leave_only(held, &mut value, cell);
        self.count_work_of(&value);
        value
    }

    // CHOOSE gives the reference of a cell or range it is given; this adds the cell that a name, a
    // variable or a function gives.
    fn evaluate_chosen(&mut self, node: &Node, cell: CellReferenceIndex) -> CalcResult {
        match node.without_parentheses() {
            Node::DefinedNameKind(_)
            | Node::NamedVariableKind { .. }
            | Node::FunctionKind { .. } => self.evaluate_to_noted_cell(node, cell),
            _ => self.evaluate_node_with_reference(node, cell),
        }
    }

    // The cell instead of its value where there is one, and the same value anywhere else.
    pub(crate) fn evaluate_to_noted_cell(
        &mut self,
        node: &Node,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        let value = self.evaluate_noting_cell(node, cell);
        match self.noted_cell.take() {
            Some(reference) => self.reference_range(reference, reference),
            None => value,
        }
    }

    fn value_noting_cell(&mut self, picked: CalcResult) -> CalcResult {
        match picked {
            CalcResult::Range { left, right } if left == right => {
                let value = self.evaluate_cell(left);
                self.noted_cell = Some(left);
                value
            }
            picked => picked,
        }
    }

    pub(super) fn unbind_variable(&mut self, id: usize) {
        self.remove_variable(id);
        self.variable_cells.remove(&id);
    }

    fn cell_named_by(&self, node: &Node, cell: CellReferenceIndex) -> Option<CellReferenceIndex> {
        match node.without_parentheses() {
            Node::ReferenceKind {
                sheet_index,
                absolute_row,
                absolute_column,
                row,
                column,
                ..
            } => Some(CellReferenceIndex {
                sheet: *sheet_index,
                row: if *absolute_row { *row } else { *row + cell.row },
                column: if *absolute_column {
                    *column
                } else {
                    *column + cell.column
                },
            }),
            Node::DefinedNameKind((name, scope, _)) => {
                match self.get_parsed_defined_name(name, *scope) {
                    Ok(Some(ParsedDefinedName::CellReference(reference))) => Some(reference),
                    _ => None,
                }
            }
            Node::NamedVariableKind { id: Some(id), .. } => {
                self.variable_cells.get(&(*id as usize)).copied()
            }
            _ => None,
        }
    }

    pub(crate) fn let_reading(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        read: ReadArgument<'a>,
    ) -> CalcResult {
        // LET requires an odd number of args >= 3: name1, value1, [name2, value2, ...], body
        if args.len() < 3 || args.len().is_multiple_of(2) {
            return CalcResult::new_args_number_error(cell);
        }

        let pair_count = (args.len() - 1) / 2;
        // Clone the args so we can patch NamedVariableKind ids without touching the stored AST.
        let mut cloned: Vec<Node> = args.to_vec();
        let mut bound_ids: Vec<usize> = Vec::with_capacity(pair_count);

        let mut seen_names = HashSet::new();

        for i in 0..pair_count {
            // Extract the variable name from the declaration node.
            let name = match &cloned[2 * i] {
                Node::NamedVariableKind { name, .. } => name.clone(),
                _ => {
                    // Remove only the ids introduced by this LET frame.
                    for id in bound_ids {
                        self.unbind_variable(id);
                    }
                    return CalcResult::new_error(
                        Error::VALUE,
                        cell,
                        format!("LET: argument {} must be a variable name", 2 * i + 1),
                    );
                }
            };

            if !seen_names.insert(name.clone()) {
                for id in bound_ids {
                    self.unbind_variable(id);
                }
                return CalcResult::new_error(
                    Error::ERROR,
                    cell,
                    format!("LET: variable name '{}' is already bound", name),
                );
            }

            let raw_id = self.get_next_variable_id();
            let id = raw_id as u32;
            bound_ids.push(raw_id);

            // Patch the variable's id into the later pairs and the body. As in Excel, its own value
            // does not see it, or `LET(f,LAMBDA(x,f(x)),f(1))` would never end.
            for item in cloned.iter_mut().skip(2 * i + 2) {
                assign_variable_ids(item, &name, id);
            }

            // Eagerly evaluate the binding value and cache it.
            // CalcResult::Range stores only bounds (no cell data), so range bindings are
            // effectively lazy — values are only read when a consuming function iterates the range.
            self.bind_variable(raw_id, &cloned[2 * i + 1], cell);
        }

        // Evaluate the body with all bindings in scope.
        let result = read(self, &cloned[args.len() - 1], cell);

        // Remove only the ids introduced by this LET frame.
        for id in bound_ids {
            self.unbind_variable(id);
        }

        result
    }
}

//! What the LAMBDA calls of a formula may use. One that calls itself too many times gives `#NUM!`,
//! as in Excel, instead of running out of stack, of time or of memory.

use std::{
    cell::Cell, collections::HashSet, mem::size_of, panic::resume_unwind, sync::Arc, thread,
};

use crate::{
    calc_result::CalcResult,
    expressions::{
        parser::{
            structured_reference::{any_node, StructuredReference},
            ArrayNode, NamedVariable, Node,
        },
        token::Error,
        types::CellReferenceIndex,
    },
    model::Model,
    reference_operand::ReadArgument,
};

/// What the LAMBDAs running at once in a formula may take, each one more than its parameters: 8,190
/// calls with one parameter and 5,460 with two. Users found Excel's limit by testing, as Microsoft
/// does not document it.
const MAX_DEPTH: usize = 16_380;

/// How many LAMBDA calls a formula may make: 16 for each element of an array as long as a column.
const MAX_CALLS: u32 = 16 * 1_048_576;

/// How many bytes the LAMBDAs running may hold, in their arguments and in the copy of its body that
/// each one makes: 8,190 calls that each take 64 KB fit.
const MAX_HELD_BYTES: usize = 512 * 1024 * 1024;

/// Reserved, and only used as far as a recursion goes. A call takes a few KB, and tens of KB
/// without optimizations: there is room for 56 KB in each of 8,190.
const STACK_BYTES: usize = 512 * 1024 * 1024;

/// How many of them may be in use at once, 2 GB in all. One may not be enough for a long chain of
/// cells that each recurse and read the next one.
const MAX_STACKS: usize = 4;

/// Tried in turn when that much cannot be reserved. The room left is measured, so a recursion gives
/// `#NUM!` earlier on them.
const SMALLER_STACKS: [usize; 2] = [64 * 1024 * 1024, 16 * 1024 * 1024];

/// `LAMBDA(parameters, body)`
pub(crate) struct Lambda {
    pub(crate) parameters: Vec<NamedVariable>,
    pub(crate) body: Node,
    body_bytes: usize,
}

impl Lambda {
    pub(crate) fn new(parameters: Vec<NamedVariable>, body: Node) -> Lambda {
        let body_bytes = bytes_of(&body);
        Lambda {
            parameters,
            body,
            body_bytes,
        }
    }
}

pub(crate) struct StoredLambda {
    pub(crate) lambda: Arc<Lambda>,
    // Nothing for that of a name, which is not a copy.
    held_bytes: usize,
}

pub(crate) struct LambdaLimits {
    pub(crate) depth: usize,
    pub(crate) calls: u32,
    pub(crate) held_bytes: usize,
    pub(crate) stack_bytes: usize,
    pub(crate) stacks: usize,
}

#[derive(Default)]
struct FormulaCalls {
    running: u32,
    depth: usize,
    made: u32,
    // By the arguments and the copies of what is being evaluated.
    held_bytes: usize,
    // By the LAMBDAs defined, which stay until the call or the formula that defines them ends.
    defined_bytes: usize,
    // Why a call was refused. Nothing else is called until the first LAMBDA ends, or one that
    // calls itself twice would try again at each level.
    refusal: Option<&'static str>,
    // Whether a LAMBDA was refused outside any call. The formula gives the error then, as what is
    // left of it could take the error for a value.
    is_definition_refused: bool,
}

#[derive(Clone, Copy)]
struct Stack {
    start: usize,
    bytes: usize,
}

impl Stack {
    // An eighth is kept for what a LAMBDA nests before it calls another.
    fn has_room(self) -> bool {
        self.start.abs_diff(stack_position()) <= self.bytes / 8 * 7
    }
}

pub(crate) struct LambdaUse {
    pub(crate) limits: LambdaLimits,
    // Of the formula being evaluated. A cell it reads has its own, so what a cell gives does not
    // depend on which formula evaluated it.
    formula: FormulaCalls,
    // Their values are errors, which refuse the formula only where they are read.
    refused_variables: HashSet<usize>,
    // The one made for LAMBDAs, while the evaluation runs on it.
    stack: Option<Stack>,
    stacks_in_use: usize,
    #[cfg(test)]
    pub(crate) stacks_made: usize,
}

impl Default for LambdaUse {
    fn default() -> Self {
        LambdaUse {
            limits: LambdaLimits {
                depth: MAX_DEPTH,
                calls: MAX_CALLS,
                held_bytes: MAX_HELD_BYTES,
                stack_bytes: STACK_BYTES,
                stacks: MAX_STACKS,
            },
            formula: FormulaCalls::default(),
            stack: None,
            stacks_in_use: 0,
            #[cfg(test)]
            stacks_made: 0,
            refused_variables: HashSet::new(),
        }
    }
}

impl LambdaUse {
    // Returns why the call cannot be made, if so.
    pub(crate) fn start_call(&mut self, lambda: &Lambda) -> Option<&'static str> {
        self.formula.running += 1;
        self.formula.depth += lambda.parameters.len() + 1;
        self.formula.held_bytes += lambda.body_bytes;
        self.formula.made = self.formula.made.saturating_add(1);
        if self.formula.refusal.is_some() {
            self.formula.refusal
        } else if self.formula.made > self.limits.calls {
            Some("Too many LAMBDA calls")
        } else if self.formula.depth > self.limits.depth {
            Some("Too many nested LAMBDA calls")
        } else if self.held_bytes() > self.limits.held_bytes {
            Some("Nested LAMBDA calls hold too much memory")
        } else if !self.has_room() && self.stacks_in_use >= self.limits.stacks {
            Some("Nested LAMBDA calls take too much stack")
        } else {
            None
        }
    }

    // The first call is given any array, as a LET is.
    fn held_bytes(&self) -> usize {
        if self.formula.running > 1 {
            self.formula.defined_bytes + self.formula.held_bytes
        } else {
            self.formula.defined_bytes
        }
    }

    fn has_room(&self) -> bool {
        self.stack.is_some_and(Stack::has_room)
    }

    fn end_call(&mut self, lambda: &Lambda) {
        self.formula.running -= 1;
        self.formula.depth -= lambda.parameters.len() + 1;
        self.formula.held_bytes -= lambda.body_bytes;
        let is_kept = self.formula.is_definition_refused || self.formula.made > self.limits.calls;
        if self.formula.running == 0 && !is_kept {
            self.formula.refusal = None;
        }
    }
}

fn stack_position() -> usize {
    let local = 0u8;
    std::ptr::from_ref(&local) as usize
}

// What a copy of the node takes. Every kind is named, so that one added with a text is not missed.
fn bytes_of(node: &Node) -> usize {
    let bytes = Cell::new(0);
    any_node(node, &|node| {
        let held = match node {
            Node::StringKind(text)
            | Node::TableNameKind(text)
            | Node::NamedVariableKind { name: text, .. }
            | Node::NamedFunctionKind { name: text, .. } => text.len(),
            Node::ReferenceKind {
                sheet_name,
                structured,
                ..
            }
            | Node::RangeKind {
                sheet_name,
                structured,
                ..
            }
            | Node::WrongRangeKind {
                sheet_name,
                structured,
                ..
            } => bytes_of_sheet(sheet_name) + bytes_of_structured(structured),
            Node::WrongReferenceKind { sheet_name, .. } => bytes_of_sheet(sheet_name),
            Node::LambdaDefKind { parameters, .. } => bytes_of_parameters(parameters),
            Node::DefinedNameKind((name, _, formula)) => name.len() + formula.len(),
            Node::ParseErrorKind {
                formula, message, ..
            } => formula.len() + message.len(),
            Node::ArrayKind(rows) => bytes_of_array(rows),
            Node::BooleanKind(_)
            | Node::NumberKind(_)
            | Node::OpRangeKind { .. }
            | Node::OpConcatenateKind { .. }
            | Node::OpSumKind { .. }
            | Node::OpProductKind { .. }
            | Node::OpPowerKind { .. }
            | Node::FunctionKind { .. }
            | Node::LambdaCallKind { .. }
            | Node::ImplicitIntersection { .. }
            | Node::SpillRangeOperator { .. }
            | Node::ParenthesesKind { .. }
            | Node::CompareKind { .. }
            | Node::UnaryKind { .. }
            | Node::ErrorKind(_)
            | Node::EmptyArgKind => 0,
        };
        bytes.set(bytes.get() + size_of::<Node>() + held);
        false
    });
    bytes.get()
}

fn bytes_of_parameters(parameters: &[NamedVariable]) -> usize {
    parameters
        .iter()
        .map(|parameter| size_of::<NamedVariable>() + parameter.name.len())
        .sum()
}

fn bytes_of_sheet(name: &Option<String>) -> usize {
    name.as_ref().map_or(0, String::len)
}

fn bytes_of_structured(reference: &Option<Box<StructuredReference>>) -> usize {
    reference.as_ref().map_or(0, |reference| {
        size_of::<StructuredReference>() + reference.to_formula_text().len()
    })
}

fn held_by(value: &CalcResult) -> usize {
    match value {
        CalcResult::String(text) => text.len(),
        CalcResult::Array(rows) => bytes_of_array(rows),
        _ => 0,
    }
}

fn bytes_of_array(rows: &[Vec<ArrayNode>]) -> usize {
    rows.iter()
        .flatten()
        .map(|element| match element {
            ArrayNode::String(text) => size_of::<ArrayNode>() + text.len(),
            _ => size_of::<ArrayNode>(),
        })
        .sum()
}

impl<'a> Model<'a> {
    /// Evaluates the formula of a cell or of a conditional format.
    #[inline]
    pub(crate) fn evaluate_formula_node(
        &mut self,
        node: &Node,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        let outer = std::mem::take(&mut self.lambda_use.formula);
        let outer_bytes = std::mem::take(&mut self.live_bytes);
        let outer_refused = std::mem::take(&mut self.is_array_refused);
        let first_lambda = self.last_lambda_id;
        let first_variable = self.last_variable_id;
        #[cfg(any(test, feature = "forced_stops"))]
        crate::forced_stops::reach(crate::forced_stops::Point::Formula(cell));
        let mut result = self.evaluate_node_in_context(node, cell);
        if self.is_array_refused {
            result = self.array_too_large(cell);
        }
        self.forget_lambdas(first_lambda, None);
        // A node keeps an id in 32 bits, which the calls of many cells together could pass.
        self.last_variable_id = first_variable;
        let formula = std::mem::replace(&mut self.lambda_use.formula, outer);
        self.live_bytes = outer_bytes;
        self.is_array_refused = outer_refused;
        match formula.refusal {
            Some(reason) if formula.is_definition_refused => {
                CalcResult::new_error(Error::NUM, cell, reason.to_string())
            }
            _ => result,
        }
    }

    /// Evaluates a copy of the body of a LAMBDA, with its parameters bound.
    pub(crate) fn evaluate_lambda_body(
        &mut self,
        body: &Node,
        lambda: &Lambda,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        let first_lambda = self.last_lambda_id;
        let result = match self.lambda_use.start_call(lambda) {
            Some(reason) => self.refuse_lambda_call(reason, cell),
            None if self.lambda_use.has_room() => self.evaluate_node_in_context(body, cell),
            None => self
                .on_a_lambda_stack(|model| model.evaluate_node_in_context(body, cell))
                .unwrap_or_else(|| self.refuse_lambda_call("Could not start a thread", cell)),
        };
        let returned = match result {
            CalcResult::Lambda(id) => Some(id),
            _ => None,
        };
        self.forget_lambdas(first_lambda, returned);
        // Also when the body took the error for a value, as IFERROR does.
        let result = self.refused_lambda_call(cell).unwrap_or(result);
        self.lambda_use.end_call(lambda);
        result
    }

    fn refuse_lambda_call(&mut self, reason: &'static str, cell: CellReferenceIndex) -> CalcResult {
        self.lambda_use.formula.refusal = Some(reason);
        CalcResult::new_error(Error::NUM, cell, reason.to_string())
    }

    /// The error of a call the formula could not make, while no other is evaluated.
    #[inline]
    pub(crate) fn refused_lambda_call(&self, cell: CellReferenceIndex) -> Option<CalcResult> {
        self.lambda_use
            .formula
            .refusal
            .map(|reason| CalcResult::new_error(Error::NUM, cell, reason.to_string()))
    }

    /// Runs an evaluation where LAMBDAs have room to nest, if a formula or a name has one. Without
    /// it each LAMBDA that a cell calls would start a thread.
    pub(crate) fn with_room_for_lambdas<T: Send>(
        &mut self,
        run: impl Fn(&mut Self) -> T + Sync,
    ) -> T {
        if self.parser.has_met_lambda() && self.lambda_use.stack.is_none() {
            if let Some(value) = self.on_a_lambda_stack(&run) {
                return value;
            }
        }
        run(self)
    }

    // `None` when no thread starts, and then nothing ran.
    #[cold]
    #[inline(never)]
    fn on_a_lambda_stack<T: Send>(&mut self, run: impl Fn(&mut Self) -> T + Sync) -> Option<T> {
        let run = &run;
        let outer = self.lambda_use.stack;
        self.lambda_use.stacks_in_use += 1;
        let largest = self.lambda_use.limits.stack_bytes;
        let smaller = SMALLER_STACKS.into_iter().filter(|bytes| *bytes < largest);
        for bytes in std::iter::once(largest).chain(smaller) {
            let model = &mut *self;
            let ended = thread::scope(move |scope| {
                thread::Builder::new()
                    .name("lambda".to_string())
                    .stack_size(bytes)
                    .spawn_scoped(scope, move || {
                        let start = stack_position();
                        model.lambda_use.stack = Some(Stack { start, bytes });
                        run(model)
                    })
                    .ok()
                    .map(|thread| thread.join())
            });
            self.lambda_use.stack = outer;
            let Some(ended) = ended else {
                continue;
            };
            #[cfg(test)]
            {
                self.lambda_use.stacks_made += 1;
            }
            self.lambda_use.stacks_in_use -= 1;
            return match ended {
                Ok(value) => Some(value),
                Err(panic) => resume_unwind(panic),
            };
        }
        self.lambda_use.stacks_in_use -= 1;
        None
    }

    /// The LAMBDA of a name, to be called or passed on.
    pub(crate) fn add_lambda(&mut self, lambda: Arc<Lambda>) -> CalcResult {
        self.store_lambda(StoredLambda {
            lambda,
            held_bytes: 0,
        })
    }

    /// Copies the LAMBDA, when what the formula holds leaves room for it.
    pub(crate) fn define_lambda(
        &mut self,
        parameters: &[NamedVariable],
        body: &Node,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        if let Some(error) = self.refused_lambda_call(cell) {
            return error;
        }
        let body_bytes = bytes_of(body);
        let held_bytes = body_bytes + bytes_of_parameters(parameters);
        if self.lambda_use.held_bytes() + held_bytes > self.lambda_use.limits.held_bytes {
            self.lambda_use.formula.is_definition_refused = self.lambda_use.formula.running == 0;
            return self.refuse_lambda_call("The LAMBDAs defined hold too much memory", cell);
        }
        let lambda = Arc::new(Lambda {
            parameters: parameters.to_vec(),
            body: body.clone(),
            body_bytes,
        });
        self.lambda_use.formula.defined_bytes += held_bytes;
        self.store_lambda(StoredLambda { lambda, held_bytes })
    }

    fn store_lambda(&mut self, stored: StoredLambda) -> CalcResult {
        let id = self.get_next_lambda_id();
        self.lambdas.insert(id, stored);
        CalcResult::Lambda(id)
    }

    /// A LET copies its arguments, which counts inside a LAMBDA, where it is copied at each call.
    pub(crate) fn evaluate_let(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        read: ReadArgument<'a>,
    ) -> CalcResult {
        if self.lambda_use.formula.running == 0 {
            return self.let_reading(args, cell, read);
        }
        let copied_bytes = args.iter().map(bytes_of).sum::<usize>();
        self.lambda_use.formula.held_bytes += copied_bytes;
        let result = self.let_reading(args, cell, read);
        self.lambda_use.formula.held_bytes -= copied_bytes;
        result
    }

    // Those defined since `first`, which nothing can call once what defined them ended.
    fn forget_lambdas(&mut self, first: usize, returned: Option<usize>) {
        for id in first..self.last_lambda_id {
            if returned == Some(id) {
                continue;
            }
            if let Some(stored) = self.lambdas.remove(&id) {
                self.lambda_use.formula.defined_bytes -= stored.held_bytes;
            }
        }
        self.last_lambda_id = match returned {
            Some(id) if id >= first => id + 1,
            _ => first,
        };
    }

    pub(crate) fn set_variable(&mut self, id: usize, value: CalcResult) {
        self.lambda_use.formula.held_bytes += held_by(&value);
        self.variable_stack.insert(id, value);
    }

    pub(crate) fn set_refused_variable(&mut self, id: usize, error: CalcResult) {
        self.lambda_use.refused_variables.insert(id);
        self.set_variable(id, error);
    }

    pub(crate) fn variable(&mut self, id: usize) -> Option<CalcResult> {
        if self.lambda_use.refused_variables.contains(&id) {
            self.is_array_refused = true;
        }
        self.variable_stack.get(&id).cloned()
    }

    pub(crate) fn remove_variable(&mut self, id: usize) {
        self.lambda_use.refused_variables.remove(&id);
        if let Some(value) = self.variable_stack.remove(&id) {
            self.lambda_use.formula.held_bytes -= held_by(&value);
        }
    }

    pub(crate) fn remove_every_variable(&mut self) {
        self.variable_stack.clear();
        self.lambda_use.refused_variables.clear();
        self.lambda_use.formula.held_bytes = 0;
    }
}

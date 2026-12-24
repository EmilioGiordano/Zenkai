//! What the LAMBDA calls of a formula may use. One that calls itself too many times gives `#NUM!`,
//! as in Excel, instead of running out of stack, of time or of memory.

use std::{mem::size_of, panic::resume_unwind, sync::Arc, thread};

use crate::{
    calc_result::CalcResult,
    expressions::{
        parser::{ArrayNode, NamedVariable, Node},
        token::Error,
        types::CellReferenceIndex,
    },
    model::Model,
};

/// What the LAMBDAs running at once in a formula may take, each one more than its parameters: 8,190
/// calls with one parameter and 5,460 with two. Users found Excel's limit by testing, as Microsoft
/// does not document it.
const MAX_DEPTH: usize = 16_380;

/// How many LAMBDA calls a formula may make: 16 for each element of an array as long as a column.
const MAX_CALLS: u32 = 16 * 1_048_576;

/// How many bytes the arguments of the LAMBDAs running may hold: 8,190 calls that each pass an
/// array of 2,700 numbers fit.
const MAX_HELD_BYTES: usize = 512 * 1024 * 1024;

/// Reserved, and only used as far as a recursion goes. A call takes a few KB, and tens of KB
/// without optimizations: there is room for 56 KB in each of 8,190.
const STACK_BYTES: usize = 512 * 1024 * 1024;

/// `LAMBDA(parameters, body)`
pub(crate) struct Lambda {
    pub(crate) parameters: Vec<NamedVariable>,
    pub(crate) body: Node,
}

impl Lambda {
    pub(crate) fn new(parameters: Vec<NamedVariable>, body: Node) -> Lambda {
        Lambda { parameters, body }
    }
}

pub(crate) struct LambdaLimits {
    pub(crate) depth: usize,
    pub(crate) calls: u32,
    pub(crate) held_bytes: usize,
    pub(crate) stack_bytes: usize,
}

#[derive(Default)]
struct FormulaCalls {
    running: u32,
    depth: usize,
    made: u32,
    held_bytes: usize,
    // Why a call was refused. Nothing else is called until the first LAMBDA ends, or one that
    // calls itself twice would try again at each level.
    refusal: Option<&'static str>,
}

pub(crate) struct LambdaUse {
    pub(crate) limits: LambdaLimits,
    // Of the formula being evaluated. A cell it reads has its own, so what a cell gives does not
    // depend on which formula evaluated it.
    formula: FormulaCalls,
    // The address the stack made for LAMBDAs starts at, while the evaluation runs on it.
    stack_start: Option<usize>,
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
            },
            formula: FormulaCalls::default(),
            stack_start: None,
            #[cfg(test)]
            stacks_made: 0,
        }
    }
}

impl LambdaUse {
    // Returns why the call cannot be made, if so.
    pub(crate) fn start_call(&mut self, parameters: usize) -> Option<&'static str> {
        self.formula.running += 1;
        self.formula.depth += parameters + 1;
        self.formula.made = self.formula.made.saturating_add(1);
        if self.formula.refusal.is_some() {
            self.formula.refusal
        } else if self.formula.made > self.limits.calls {
            Some("Too many LAMBDA calls")
        } else if self.formula.depth > self.limits.depth {
            Some("Too many nested LAMBDA calls")
        } else if self.formula.running > 1 && self.formula.held_bytes > self.limits.held_bytes {
            // The first is given any array, as a LET is.
            Some("The arguments of nested LAMBDA calls are too large")
        } else if self.is_stack_used() {
            Some("Nested LAMBDA calls take too much stack")
        } else {
            None
        }
    }

    fn end_call(&mut self, parameters: usize) {
        self.formula.running -= 1;
        self.formula.depth -= parameters + 1;
        if self.formula.running == 0 && self.formula.made <= self.limits.calls {
            self.formula.refusal = None;
        }
    }

    // An eighth is kept for what a LAMBDA nests before it calls another.
    fn is_stack_used(&self) -> bool {
        let usable = self.limits.stack_bytes / 8 * 7;
        self.stack_start
            .is_some_and(|start| start.abs_diff(stack_position()) > usable)
    }
}

fn stack_position() -> usize {
    let local = 0u8;
    std::ptr::from_ref(&local) as usize
}

fn held_by(value: &CalcResult) -> usize {
    match value {
        CalcResult::String(text) => text.len(),
        CalcResult::Array(rows) => rows
            .iter()
            .flatten()
            .map(|element| match element {
                ArrayNode::String(text) => size_of::<ArrayNode>() + text.len(),
                _ => size_of::<ArrayNode>(),
            })
            .sum(),
        _ => 0,
    }
}

impl Model<'_> {
    /// Evaluates the formula of a cell or of a conditional format.
    #[inline]
    pub(crate) fn evaluate_formula_node(
        &mut self,
        node: &Node,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        let outer = std::mem::take(&mut self.lambda_use.formula);
        let first_lambda = self.last_lambda_id;
        let result = self.evaluate_node_in_context(node, cell);
        self.lambda_use.formula = outer;
        self.forget_lambdas(first_lambda, None);
        result
    }

    /// Evaluates the body of a LAMBDA with that many parameters, already bound.
    pub(crate) fn evaluate_lambda_body(
        &mut self,
        body: &Node,
        parameters: usize,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        let first_lambda = self.last_lambda_id;
        let result = match self.lambda_use.start_call(parameters) {
            Some(reason) => self.refuse_lambda_call(reason, cell),
            None if self.lambda_use.stack_start.is_some() => {
                self.evaluate_node_in_context(body, cell)
            }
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
        self.lambda_use.end_call(parameters);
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
        if self.parser.has_met_lambda() && self.lambda_use.stack_start.is_none() {
            if let Some(value) = self.on_a_lambda_stack(&run) {
                return value;
            }
        }
        run(self)
    }

    // `None` when the thread does not start, and then nothing ran.
    #[cold]
    #[inline(never)]
    fn on_a_lambda_stack<T: Send>(&mut self, run: impl FnOnce(&mut Self) -> T + Send) -> Option<T> {
        #[cfg(test)]
        {
            self.lambda_use.stacks_made += 1;
        }
        let stack_bytes = self.lambda_use.limits.stack_bytes;
        let model = &mut *self;
        let ended = thread::scope(move |scope| {
            thread::Builder::new()
                .name("lambda".to_string())
                .stack_size(stack_bytes)
                .spawn_scoped(scope, move || {
                    model.lambda_use.stack_start = Some(stack_position());
                    run(model)
                })
                .ok()
                .map(|thread| thread.join())
        });
        self.lambda_use.stack_start = None;
        match ended? {
            Ok(value) => Some(value),
            Err(panic) => resume_unwind(panic),
        }
    }

    pub(crate) fn add_lambda(&mut self, lambda: Arc<Lambda>) -> CalcResult {
        let id = self.get_next_lambda_id();
        self.lambdas.insert(id, lambda);
        CalcResult::Lambda(id)
    }

    // Those defined since `first`, which nothing can call once what defined them ended.
    fn forget_lambdas(&mut self, first: usize, returned: Option<usize>) {
        for id in first..self.last_lambda_id {
            if returned != Some(id) {
                self.lambdas.remove(&id);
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

    pub(crate) fn remove_variable(&mut self, id: usize) {
        if let Some(value) = self.variable_stack.remove(&id) {
            self.lambda_use.formula.held_bytes -= held_by(&value);
        }
    }

    pub(crate) fn remove_every_variable(&mut self) {
        self.variable_stack.clear();
        self.lambda_use.formula.held_bytes = 0;
    }
}

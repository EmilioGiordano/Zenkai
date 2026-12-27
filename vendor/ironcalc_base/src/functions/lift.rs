use crate::{
    arithmetic::{bcast_idx, BYTES_PER_ELEMENT, MAX_TEXT_ARRAY_BYTES, MAX_TEXT_WALKED},
    calc_result::CalcResult,
    cast::calc_result_to_array_node,
    expressions::{
        parser::{ArrayNode, Node},
        token::Error,
        types::CellReferenceIndex,
    },
    functions::math_and_trigonometry::array_size::check_array_size,
    model::Model,
};

/// The error a function gives for one element, with the message a single value shows.
pub(crate) struct ElementError {
    error: Error,
    message: &'static str,
}

impl ElementError {
    pub(crate) fn new(error: Error, message: &'static str) -> Self {
        ElementError { error, message }
    }
}

impl From<Error> for ElementError {
    fn from(error: Error) -> Self {
        ElementError::new(error, "")
    }
}

pub(crate) type ElementResult = Result<ArrayNode, ElementError>;

enum Operand {
    Value(ArrayNode),
    Array(Vec<Vec<ArrayNode>>),
}

impl Operand {
    fn dims(&self) -> (usize, usize) {
        match self {
            Operand::Value(_) => (1, 1),
            Operand::Array(array) => (array.len(), array.first().map_or(0, Vec::len)),
        }
    }

    // The text read more than once when a result of `elements` repeats this operand.
    fn repeated_text(&self, elements: usize) -> usize {
        let text = |node: &ArrayNode| match node {
            ArrayNode::String(text) => text.len(),
            _ => 0,
        };
        let (rows, columns) = self.dims();
        let times = elements / (rows * columns).max(1);
        if times < 2 {
            return 0;
        }
        let bytes: usize = match self {
            Operand::Value(node) => text(node),
            Operand::Array(array) => array.iter().flatten().map(text).sum(),
        };
        bytes.saturating_mul(times)
    }

    // `None` where the shapes do not fit together.
    fn element(&self, row: usize, column: usize) -> Option<&ArrayNode> {
        match self {
            Operand::Value(node) => Some(node),
            Operand::Array(array) => bcast_idx(array.len(), row)
                .and_then(|index| array.get(index))
                .and_then(|data| bcast_idx(data.len(), column).and_then(|index| data.get(index))),
        }
    }
}

// What `compute` gets where the shapes of the arguments do not fit together.
#[derive(PartialEq)]
enum Unfit {
    // Nothing: the element is `#N/A`.
    Skip,
    // `#N/A` as the argument that is missing, which it may never read.
    PassError,
}

static NOT_AVAILABLE: ArrayNode = ArrayNode::Error(Error::NA);

impl<'a> Model<'a> {
    /// Evaluates `args` and calls `compute` with one value of each: once when they are all
    /// single values, and once per element, giving an array, when any is an array or a range.
    /// Shapes broadcast as they do for the operators, with Excel's `#N/A` where they do not
    /// fit. An error in an argument reaches `compute` as a value.
    pub(crate) fn lift(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        compute: impl FnMut(&mut Self, &[&ArrayNode]) -> ElementResult,
    ) -> CalcResult {
        let values = args
            .iter()
            .map(|arg| self.evaluate_node_in_context(arg, cell))
            .collect();
        self.lift_values(values, cell, compute)
    }

    /// As [`Model::lift`], over arguments already evaluated.
    pub(crate) fn lift_values(
        &mut self,
        values: Vec<CalcResult>,
        cell: CellReferenceIndex,
        compute: impl FnMut(&mut Self, &[&ArrayNode]) -> ElementResult,
    ) -> CalcResult {
        self.lift_operands(values, cell, Unfit::Skip, compute)
    }

    /// As [`Model::lift_values`], for the functions an `#N/A` in one argument does not always
    /// make an error: SWITCH and IFS read only the ones they choose, and COUNTIFS counts it.
    pub(crate) fn lift_choices(
        &mut self,
        values: Vec<CalcResult>,
        cell: CellReferenceIndex,
        compute: impl FnMut(&mut Self, &[&ArrayNode]) -> ElementResult,
    ) -> CalcResult {
        self.lift_operands(values, cell, Unfit::PassError, compute)
    }

    /// The value of each of `args`, taking from `read` the ones already evaluated, which come
    /// with their positions in order: evaluating them again would double at every nested call.
    pub(crate) fn evaluate_rest(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        read: Vec<(usize, CalcResult)>,
    ) -> Vec<CalcResult> {
        let mut read = read.into_iter().peekable();
        args.iter()
            .enumerate()
            .map(
                |(index, arg)| match read.next_if(|(position, _)| *position == index) {
                    Some((_, value)) => value,
                    None => self.evaluate_node_in_context(arg, cell),
                },
            )
            .collect()
    }

    fn lift_operands(
        &mut self,
        values: Vec<CalcResult>,
        cell: CellReferenceIndex,
        unfit: Unfit,
        mut compute: impl FnMut(&mut Self, &[&ArrayNode]) -> ElementResult,
    ) -> CalcResult {
        let mut operands = Vec::with_capacity(values.len());
        // Kept to give back the cell an error comes from and its message.
        let mut errors = Vec::new();
        for value in values {
            let value = match value {
                CalcResult::Range { left, right } if left == right => self.evaluate_cell(left),
                value => value,
            };
            operands.push(match value {
                CalcResult::Range { left, right } if left.sheet != right.sheet => {
                    return CalcResult::new_error(
                        Error::ERROR,
                        cell,
                        "3D ranges are not allowed".to_string(),
                    );
                }
                CalcResult::Range { left, right } => match self.evaluate_range(left, right, cell) {
                    Ok(array) => Operand::Array(array),
                    Err(error) => return error,
                },
                CalcResult::Array(array) => Operand::Array(array),
                CalcResult::Lambda(_) => {
                    return CalcResult::new_error(
                        Error::NIMPL,
                        cell,
                        "Lambdas not supported yet".to_string(),
                    );
                }
                value => {
                    if value.is_error() {
                        errors.push(value.clone());
                    }
                    Operand::Value(calc_result_to_array_node(value))
                }
            });
        }

        let (mut rows, mut columns, mut largest_operand) = (1, 1, 1);
        for operand in &operands {
            let (operand_rows, operand_columns) = operand.dims();
            rows = rows.max(operand_rows);
            columns = columns.max(operand_columns);
            largest_operand = largest_operand.max(operand_rows * operand_columns);
        }
        let mut elements: Vec<&ArrayNode> = Vec::with_capacity(operands.len());

        if rows == 1 && columns == 1 {
            elements.extend(operands.iter().filter_map(|operand| operand.element(0, 0)));
            if elements.len() < operands.len() {
                return CalcResult::new_error(Error::NA, cell, String::new());
            }
            let failed = match compute(self, &elements) {
                Ok(ArrayNode::Number(number)) => return CalcResult::Number(number),
                Ok(ArrayNode::Boolean(boolean)) => return CalcResult::Boolean(boolean),
                Ok(ArrayNode::String(text)) => return CalcResult::String(text),
                Ok(ArrayNode::Empty) => return CalcResult::EmptyCell,
                Ok(ArrayNode::Error(error)) => ElementError::from(error),
                Err(failed) => failed,
            };
            let from_argument = errors.into_iter().find(
                |value| matches!(value, CalcResult::Error { error, .. } if *error == failed.error),
            );
            return from_argument.unwrap_or_else(|| {
                CalcResult::new_error(failed.error, cell, failed.message.to_string())
            });
        }

        // A row broadcast against a column holds more elements than any operand, limited as
        // the `&` of texts is.
        if rows.saturating_mul(columns) > largest_operand {
            if let Some((_, message)) = check_array_size(rows, columns) {
                return CalcResult::new_error(Error::VALUE, cell, message);
            }
        }

        let walked = operands.iter().fold(0usize, |total, operand| {
            total.saturating_add(operand.repeated_text(rows * columns))
        });
        if walked > MAX_TEXT_WALKED {
            return CalcResult::new_error(
                Error::VALUE,
                cell,
                format!("More than {MAX_TEXT_WALKED} bytes of text to read"),
            );
        }

        if let Err(error) = self.room_for_array(rows, columns, cell) {
            return error;
        }
        let held = self.live_bytes;
        // Only what the result holds counts: the arguments were limited when they were built.
        let mut bytes: usize = 0;
        let mut result = Vec::with_capacity(rows);
        for row in 0..rows {
            let mut data_row = Vec::with_capacity(columns);
            for column in 0..columns {
                let mut fits = true;
                elements.clear();
                elements.extend(operands.iter().map(|operand| {
                    operand.element(row, column).unwrap_or_else(|| {
                        fits = false;
                        &NOT_AVAILABLE
                    })
                }));
                let node = if !fits && unfit == Unfit::Skip {
                    ArrayNode::Error(Error::NA)
                } else {
                    compute(self, &elements).unwrap_or_else(|failed| ArrayNode::Error(failed.error))
                };
                if self.end_step(held, &node) {
                    return self.array_too_large(cell);
                }
                bytes += BYTES_PER_ELEMENT;
                if let ArrayNode::String(text) = &node {
                    bytes += text.len();
                }
                if bytes > MAX_TEXT_ARRAY_BYTES {
                    return CalcResult::new_error(
                        Error::VALUE,
                        cell,
                        format!("Array of values larger than {MAX_TEXT_ARRAY_BYTES} bytes"),
                    );
                }
                data_row.push(node);
            }
            result.push(data_row);
        }
        CalcResult::Array(result)
    }
}

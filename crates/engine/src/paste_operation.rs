use std::sync::atomic::{AtomicBool, Ordering};

use zenkai_types::{CellPos, Contents, Range, SheetId, ValueKind};

use crate::error::EngineError;
use crate::inputs_plan::holds_array_cells;
use crate::paste_special::{Blanks, Orientation};
use crate::range_set::RangeSet;
use crate::workbook::{Engine, MAX_FILL_CELLS, Workbook};

pub const NAMED_CELLS: usize = 4;
const CANCEL_CHECK_CELLS: u64 = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    None,
    Add,
    Subtract,
    Multiply,
    Divide,
}

impl Operation {
    fn symbol(self) -> &'static str {
        match self {
            Operation::None => "",
            Operation::Add => "+",
            Operation::Subtract => "-",
            Operation::Multiply => "*",
            Operation::Divide => "/",
        }
    }

    fn apply(self, held: f64, operand: f64) -> f64 {
        match self {
            Operation::None => operand,
            Operation::Add => held + operand,
            Operation::Subtract => held - operand,
            Operation::Multiply => held * operand,
            Operation::Divide => held / operand,
        }
    }
}

// A copied cell as the operation reads it: its computed value, never its formula.
#[derive(Clone, Debug, PartialEq)]
pub enum Operand {
    Blank,
    Number(f64),
    Text(String),
    Logical(String),
    Error(String),
}

pub struct MathPaste<'a> {
    pub source: &'a [Vec<Operand>],
    pub orientation: Orientation,
    pub operation: Operation,
    pub blanks: Blanks,
}

// Cells that would turn into `result` because of the paste, with the first few named.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loss {
    pub result: String,
    pub count: u64,
    pub first: Vec<CellPos>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum MathPasted {
    // `cells` counts those that changed; `settled` has also the blanks pasted over blanks.
    Written {
        text_left: u64,
        cells: u64,
        settled: Vec<Range>,
    },
    Changed(Vec<Loss>),
}

enum Held {
    Blank,
    Number(f64),
    Formula(String),
    Text,
    Error,
}

enum Settled {
    Unchanged,
    TextLeft,
    Write { input: String, lost: Option<String> },
}

pub(crate) struct Plan {
    writes: Vec<(CellPos, String)>,
    settled: Vec<CellPos>,
    pub(crate) losses: Vec<Loss>,
    text_left: u64,
}

fn number_text(number: f64) -> String {
    if number == 0.0 {
        "0".to_string()
    } else {
        number.to_string()
    }
}

fn error_write(code: &str) -> Settled {
    Settled::Write {
        input: format!("={code}"),
        lost: Some(code.to_string()),
    }
}

// What a paste of values with no operation enters in `pos`.
fn value_input(book: &Workbook, sheet: SheetId, pos: CellPos, operand: &Operand) -> String {
    match operand {
        Operand::Blank => String::new(),
        Operand::Number(number) => number_text(*number),
        Operand::Text(text) => book.input_for_text(sheet, pos, text),
        Operand::Logical(input) | Operand::Error(input) => input.clone(),
    }
}

// An operation on a formula wraps it, as Excel does, so the cell keeps following its inputs.
fn settle(operation: Operation, held: &Held, operand: &Operand) -> Settled {
    if matches!(operand, Operand::Blank)
        && matches!(operation, Operation::Add | Operation::Subtract)
    {
        return Settled::Unchanged;
    }
    let (before, formula) = match held {
        Held::Text => return Settled::TextLeft,
        Held::Error => return Settled::Unchanged,
        Held::Blank => (0.0, None),
        Held::Number(value) => (*value, None),
        Held::Formula(text) => (0.0, Some(text.as_str())),
    };
    let number = match operand {
        Operand::Blank => 0.0,
        Operand::Number(number) => *number,
        Operand::Text(_) | Operand::Logical(_) => return error_write("#VALUE!"),
        Operand::Error(code) => return error_write(code),
    };
    let divides_by_zero = operation == Operation::Divide && number == 0.0;
    let zeroed = operation == Operation::Multiply && matches!(operand, Operand::Blank);
    if let Some(text) = formula {
        let operand_text = if number < 0.0 {
            format!("({})", number_text(number))
        } else {
            number_text(number)
        };
        let body = text.strip_prefix('=').unwrap_or(text);
        return Settled::Write {
            input: format!("=({body}){}{operand_text}", operation.symbol()),
            lost: if divides_by_zero {
                Some("#DIV/0!".to_string())
            } else {
                zeroed.then(|| "0".to_string())
            },
        };
    }
    if divides_by_zero {
        return error_write("#DIV/0!");
    }
    let value = operation.apply(before, number);
    if !value.is_finite() {
        return error_write("#NUM!");
    }
    Settled::Write {
        input: number_text(value),
        lost: (zeroed && before != 0.0).then(|| "0".to_string()),
    }
}

fn held_at(
    book: &Workbook,
    contents: &impl Fn(CellPos) -> Contents,
    sheet: SheetId,
    pos: CellPos,
) -> Held {
    let input = book.input(sheet, pos);
    if input.is_empty() {
        return Held::Blank;
    }
    if input.starts_with('=') {
        return Held::Formula(input);
    }
    match contents(pos) {
        Contents::Number(value) => Held::Number(value),
        Contents::Empty => Held::Blank,
        Contents::NonNumeric => match book.cell(sheet, pos).kind {
            ValueKind::Error => Held::Error,
            _ => Held::Text,
        },
    }
}

fn record(losses: &mut Vec<Loss>, result: String, pos: CellPos) {
    let at = match losses.iter().position(|loss| loss.result == result) {
        Some(at) => at,
        None => {
            losses.push(Loss {
                result,
                count: 0,
                first: Vec::new(),
            });
            losses.len() - 1
        }
    };
    let loss = &mut losses[at];
    loss.count += 1;
    if loss.first.len() < NAMED_CELLS {
        loss.first.push(pos);
    }
}

pub(crate) fn plan(
    book: &Workbook,
    sheet: SheetId,
    target: Range,
    math: &MathPaste<'_>,
    cancel: &AtomicBool,
) -> Result<Plan, EngineError> {
    let mut plan = Plan {
        writes: Vec::new(),
        settled: Vec::new(),
        losses: Vec::new(),
        text_left: 0,
    };
    let (rows, cols) = (math.source.len(), math.source.first().map_or(0, Vec::len));
    if rows == 0 || cols == 0 {
        return Ok(plan);
    }
    if target.cell_count() > MAX_FILL_CELLS {
        return Err(EngineError::FillTooManyCells);
    }
    if math.operation != Operation::None {
        let worksheet = book.model.get_model().workbook.worksheet(sheet.0);
        let sheet_data = &worksheet
            .map_err(|_| EngineError::UnknownSheet(sheet))?
            .sheet_data;
        // As Excel: also over the whole of the array, and where a skipped blank writes nothing.
        if holds_array_cells(sheet_data, target) {
            return Err(EngineError::ArrayCellsKept);
        }
    }
    let (height, width) = match math.orientation {
        Orientation::AsCopied => (rows, cols),
        Orientation::Transposed => (cols, rows),
    };
    let contents = book.contents(sheet)?;
    let mut seen = 0u64;
    for pos in target.positions() {
        seen += 1;
        if seen.is_multiple_of(CANCEL_CHECK_CELLS) && cancel.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
        let down = (pos.row.get() - target.start.row.get()) as usize % height;
        let across = usize::from(pos.col.get() - target.start.col.get()) % width;
        let operand = match math.orientation {
            Orientation::AsCopied => &math.source[down][across],
            Orientation::Transposed => &math.source[across][down],
        };
        if matches!(operand, Operand::Blank) && math.blanks == Blanks::Skip {
            continue;
        }
        let held = held_at(book, &contents, sheet, pos);
        let settled = match math.operation {
            Operation::None => Settled::Write {
                input: value_input(book, sheet, pos, operand),
                lost: None,
            },
            operation => settle(operation, &held, operand),
        };
        match settled {
            Settled::Unchanged => {}
            Settled::TextLeft => plan.text_left += 1,
            Settled::Write { input, lost } => {
                plan.settled.push(pos);
                if matches!(held, Held::Blank) && input.is_empty() {
                    continue;
                }
                if let Some(result) = lost {
                    record(&mut plan.losses, result, pos);
                }
                plan.writes.push((pos, input));
            }
        }
    }
    plan.losses.sort_by_key(|loss| loss.result == "0");
    if cancel.load(Ordering::Relaxed) {
        return Err(EngineError::Cancelled);
    }
    Ok(plan)
}

pub(crate) fn paste_math(
    book: &mut Workbook,
    sheet: SheetId,
    target: Range,
    math: &MathPaste<'_>,
    approved: &[Loss],
    cancel: &AtomicBool,
) -> Result<MathPasted, EngineError> {
    let plan = plan(book, sheet, target, math, cancel)?;
    if plan.losses != approved {
        return Ok(MathPasted::Changed(plan.losses));
    }
    if !plan.writes.is_empty() {
        let cells = plan.writes.iter().map(|(pos, _)| *pos);
        book.naming_headers_among(sheet, cells, |book| {
            book.as_one_undo_step_or_nothing(|book| book.set_scattered_inputs(sheet, &plan.writes))
        })?;
    }
    Ok(MathPasted::Written {
        text_left: plan.text_left,
        cells: plan.writes.len() as u64,
        settled: RangeSet::of(plan.settled.into_iter().map(Range::single))
            .iter()
            .collect(),
    })
}

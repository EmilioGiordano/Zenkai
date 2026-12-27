#![deny(missing_docs)]

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::vec::Vec;

use crate::cell_hash::CellHashMap;

use crate::expressions::parser::static_analysis::{
    gives_one_value, is_dynamic_when_typed, run_static_analysis_on_node,
};
use crate::{
    calc_result::{CalcResult, Range},
    cell::CellValue,
    constants::{self, LAST_COLUMN, LAST_ROW},
    expressions::{
        lexer::LexerMode,
        parser::{
            move_formula::{move_formula, MoveContext},
            new_parser_english,
            static_analysis::StaticResult,
            stringify::{to_english_string, to_localized_string, to_rc_format},
            structured_reference::{
                forget_structured_references, has_structured_reference, may_read_tables, TableMoves,
            },
            ArrayNode, CompletionContext, Node, Parser,
        },
        token::{get_error_by_name, Error, OpProduct, OpSum, OpUnary},
        types::*,
        utils::{self, is_valid_column_number, is_valid_identifier, is_valid_row},
    },
    formatter::{
        clock::is_signed_time_or_rows,
        format::{format_number, format_number_with_date_system, parse_formatted_number},
        lexer::{is_likely_date_number_format, is_likely_percent_number_format},
    },
    implicit_intersection::implicit_intersection,
    language::{get_default_language, get_language, Language},
    locale::{get_default_locale, get_locale, Locale},
    types::*,
    utils as common,
};

use crate::arithmetic::{BYTES_PER_ELEMENT, MAX_TEXT_ARRAY_BYTES};
use crate::cf_runs::CfSheet;
use crate::circles::OpenedValues;
use crate::criteria_ranges::CriteriaRanges;
use crate::incremental::{circular_cells_fit, Dependencies, Recalculation};
use crate::lambda_use::{Lambda, LambdaUse, StoredLambda};
use crate::lookup_indexes::LookupIndexes;
use crate::name_cuts::NameCuts;
use crate::name_formulas::{can_be_a_name, gives_one_value_by_names, NameFormula, NameKey};
use crate::name_rename::RenamedTexts;
use crate::name_use::{NameReading, NameUse};
use crate::open_budget::{OpenAllowance, ResultText};
use crate::range_totals::RangeTotals;
use crate::spill_reads::SpillReads;
use crate::{cf_types::CfCellResult, tz::Tz};

#[cfg(any(test, feature = "mock_time"))]
pub use crate::mock_time::get_milliseconds_since_epoch;

/// Number of milliseconds since January 1, 1970
/// Used by time and date functions. It takes the value from the environment:
/// * The Operative System
/// * The JavaScript environment
/// * Or mocked for tests
#[cfg(not(any(test, feature = "mock_time")))]
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::expect_used)]
pub fn get_milliseconds_since_epoch() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("problem with system time")
        .as_millis() as i64
}

/// Number of milliseconds since January 1, 1970
/// Used by time and date functions. It takes the value from the environment:
/// * The Operative System
/// * The JavaScript environment
/// * Or mocked for tests
#[cfg(not(any(test, feature = "mock_time")))]
#[cfg(target_arch = "wasm32")]
pub fn get_milliseconds_since_epoch() -> i64 {
    use js_sys::Date;
    Date::now() as i64
}

// The structure of a cell.
// It can be:
// * A single cell
// * The anchor of an array formula
// * The anchor of a dynamic formula
// * A part of an array formula spill
// * A part of a dynamic formula spill
pub(crate) enum CellStructure {
    SingleCell,
    ArrayFormula {
        range: (i32, i32),
    },
    DynamicFormula {
        range: (i32, i32),
    },
    SpillArray {
        anchor: (i32, i32),
        range: (i32, i32),
    },
    SpillDynamic {
        anchor: (i32, i32),
        range: (i32, i32),
    },
}

// So that a sheet of empty cells with a format does not cost a walk for each formula that spills.
const MAX_CELLS_LOOKED_AT: usize = 4096;

// The rounds over the arrays past one for each: a round puts at least one more of a chain in order,
// and the arrays of a circle are found in two and left out from the next.
const SPARE_ROUNDS: usize = 64;

/// A cell might be evaluated or being evaluated
#[derive(Clone)]
pub(crate) enum CellState {
    /// The cell has already been evaluated
    Evaluated,
    /// The cell has to be evaluated again, among others that do not
    Pending,
    /// The cell is being evaluated
    Evaluating,
}

/// A parsed formula for a defined name
#[derive(Clone)]
pub(crate) enum ParsedDefinedName {
    /// CellReference (`=C4`)
    CellReference(CellReferenceIndex),
    /// A Range (`=C4:D6`)
    RangeReference(Range),
    /// `=LAMBDA(params..., body)`
    LambdaDefinition(Arc<Lambda>),
    /// A constant or a formula (`=0.21`, `=SUM(Sheet1!$A$1:$A$5)*2`)
    Formula(Arc<NameFormula>),
    /// A reference to a sheet the workbook lacks, or `=#REF!`
    MissingReference,
    /// A formula that does not parse, that does not tell which cells it reads, that reads its own
    /// name, directly or through others, or that takes too much to evaluate
    InvalidDefinedNameFormula,
}

/// Formatting settings for a locale
pub struct FmtSettings {
    /// Currency format
    pub currency: String,
    /// Currency format with symbol
    pub currency_format: String,
    /// Short date format
    pub short_date: String,
    /// Example of short date format
    pub short_date_example: String,
    /// Long date format
    pub long_date: String,
    /// Example of long date format
    pub long_date_example: String,
    /// Number format
    pub number_fmt: String,
    /// Example of number format
    pub number_example: String,
}

fn array_node_to_formula_value(node: ArrayNode) -> FormulaValue {
    match node {
        ArrayNode::Boolean(b) => FormulaValue::Boolean(b),
        ArrayNode::Number(n) => FormulaValue::Number(n),
        ArrayNode::String(s) => FormulaValue::Text(s),
        ArrayNode::Error(ei) => FormulaValue::error(ei, String::new(), String::new()),
        ArrayNode::Empty => FormulaValue::Number(0.0),
    }
}

fn array_node_to_spill_value(node: ArrayNode) -> SpillValue {
    match node {
        ArrayNode::Boolean(b) => SpillValue::Boolean(b),
        ArrayNode::Number(n) => SpillValue::Number(n),
        ArrayNode::String(s) => SpillValue::Text(s),
        ArrayNode::Error(ei) => SpillValue::Error(ei),
        ArrayNode::Empty => SpillValue::Number(0.0),
    }
}

fn formula_value_to_spill_value(v: &FormulaValue) -> SpillValue {
    match v {
        FormulaValue::Unevaluated => SpillValue::Error(Error::ERROR),
        FormulaValue::Boolean(b) => SpillValue::Boolean(*b),
        FormulaValue::Number(n) => SpillValue::Number(*n),
        FormulaValue::Text(s) => SpillValue::Text(s.clone()),
        FormulaValue::Error(error) => SpillValue::Error(error.ei.clone()),
        FormulaValue::Cached(cached) | FormulaValue::Circular(cached) => match &**cached {
            CachedValue::Boolean(b) => SpillValue::Boolean(*b),
            CachedValue::Number(n) => SpillValue::Number(*n),
            CachedValue::Text(s) => SpillValue::Text(s.clone()),
            CachedValue::Error(error) => SpillValue::Error(error.ei.clone()),
        },
    }
}

/// A dynamical IronCalc model.
///
/// Its is composed of a `Workbook`. Everything else are dynamical quantities:
///
/// * The Locale: a parsed version of the Workbook's locale
/// * The Timezone: an object representing the Workbook's timezone
/// * The language. Note that the timezone and the locale belong to the workbook while
///   the language can be different for different users looking _at the same_ workbook.
/// * Parsed Formulas: All the formulas in the workbook are parsed here (runtime only)
/// * A list of cells with its status (evaluating, evaluated, not evaluated)
/// * A dictionary with the shared strings and their indices.
///   This is an optimization for large files (~1 million rows)
pub struct Model<'a> {
    /// A Rust internal representation of an Excel workbook
    pub workbook: Workbook,
    /// A list of parsed formulas, per sheet. Shared so evaluating a formula holds it
    /// without copying it.
    pub parsed_formulas: Vec<Arc<Vec<(Node, StaticResult)>>>,
    /// A list of parsed defined names
    pub(crate) parsed_defined_names: HashMap<(Option<u32>, String), ParsedDefinedName>,
    /// An optimization to lookup strings faster
    pub(crate) shared_strings: HashMap<String, usize>,
    /// An instance of the parser
    pub(crate) parser: Parser<'a>,
    /// The cells with formulas that the evaluation running evaluated, is evaluating or has to.
    /// Empty between evaluations.
    pub(crate) cells: CellHashMap<(u32, i32, i32), CellState>,
    /// Whether a formula that is not in `cells` holds its result: from the end of a full
    /// evaluation on. One that was never evaluated since says so in its cell.
    pub(crate) settled: bool,
    /// The locale of the model
    pub(crate) locale: &'a Locale,
    /// The language used
    pub(crate) language: &'a Language,
    /// The timezone used to evaluate the model
    pub(crate) tz: Tz,
    /// The view id. A view consists of a selected sheet and ranges.
    pub(crate) view_id: u32,
    /// A stack of variables used for LET function evaluation. The key is the variable id, and the value is the variable value.
    pub(crate) variable_stack: HashMap<usize, CalcResult>,
    /// The cell a variable stands for, where `variable_stack` has the value in it.
    pub(crate) variable_cells: HashMap<usize, CellReferenceIndex>,
    /// The cell the value of the next variable was read from, until the variable is set.
    pub(crate) noted_cell: Option<CellReferenceIndex>,
    /// Last variable id used. It is incremented every time a new variable is created (for example, when evaluating a LET function).
    pub(crate) last_variable_id: usize,
    /// Lambdas
    pub(crate) lambdas: HashMap<usize, StoredLambda>,
    /// Last lambda id used. It is incremented every time a new lambda is created.
    pub(crate) last_lambda_id: usize,
    pub(crate) lambda_use: LambdaUse,
    /// The list of cells that might spill
    pub(crate) spill_cells: Vec<CellReferenceIndex>,
    /// The cells left out of `spill_cells` that spilled all the same.
    pub(crate) late_spills: Vec<CellReferenceIndex>,
    /// What the formulas that may spill read, to put each after the spills it reads.
    pub(crate) spill_reads: SpillReads,
    pub(crate) name_cuts: NameCuts,
    pub(crate) name_use: NameUse,
    /// The names of `parsed_defined_names`, in order.
    pub(crate) name_order: Vec<NameKey>,
    /// What each conditional formatting rule gave to its cells, per sheet in priority
    /// order. Rebuilt by evaluate_conditional_formatting(), and updated for the cells an
    /// incremental recalculation changed.
    pub(crate) cf_runs: Vec<CfSheet>,
    /// Results of the rule being evaluated: (row, column, result, stops the rules below).
    pub(crate) cf_sink: Vec<(i32, i32, CfCellResult, bool)>,
    /// Which formulas refer to which cells, for incremental recalculation.
    pub(crate) dependencies: Option<Box<Dependencies>>,
    /// How many times a formula was reached again while it was being evaluated.
    pub(crate) circular_hits: u64,
    /// The arrays left at `#CIRC!` by the last full evaluation, as what they give depends on a
    /// cell they would cover, with the size they had when it was found.
    pub(crate) circular_arrays: HashMap<(u32, i32, i32), (i32, i32)>,
    /// The cells that were reached again while being evaluated, since the last full
    /// evaluation, up to one past `MAX_CIRCULAR_CELLS`.
    pub(crate) circular_cells: HashSet<(u32, i32, i32)>,
    /// What the file being opened held in the cells that may be in a circular reference, until
    /// its first evaluation ends.
    pub(crate) opened_values: Option<Box<OpenedValues>>,
    /// Whether any cell may hold a [FormulaValue::Circular].
    pub(crate) keeps_circles: bool,
    /// Whether the undo history may hold one, which undo or redo then gives back to its cell.
    /// Once true it stays so.
    pub(crate) history_keeps_circles: bool,
    pub(crate) last_recalculation: Recalculation,
    pub(crate) criteria_ranges: CriteriaRanges,
    pub(crate) lookup_indexes: LookupIndexes,
    pub(crate) range_totals: RangeTotals,
    /// How many SUMIF(S) and COUNTIF(S) totals were updated by what changed.
    pub(crate) criteria_deltas: u64,
    /// How many times every formula was evaluated, since the model was created.
    pub(crate) full_evaluations: u64,
    /// How many times a formula of a cell was evaluated, since the model was created.
    pub(crate) formula_evaluations: u64,
    /// How many times every conditional formatting rule was evaluated, since the model was
    /// created.
    pub(crate) conditional_formatting_evaluations: u64,
    /// The clock NOW and TODAY read, taken once at the start of each evaluation as Excel does
    pub(crate) evaluation_milliseconds: i64,
    /// What the workbook was opened within, until its first evaluation.
    pub(crate) open_allowance: Option<OpenAllowance>,
    /// Result text the evaluation running may still add.
    pub(crate) result_text: ResultText,
    /// Unknown function names whose cached values were kept on open, deduplicated, uppercase, sorted.
    pub(crate) unknown_functions: Vec<String>,
    /// Whether any formula, when the model was made, was one whose cells may keep the value of
    /// the file. It stays set, as undoing brings such cells back.
    pub(crate) keeps_file_values: bool,
    /// The tables the next row or column insert or delete carries along, taken by that edit.
    pub(crate) table_moves: Option<TableMoves>,
}

// FIXME: Maybe this should be the same as CellReference
/// A struct pointing to a cell
pub struct CellIndex {
    /// Sheet index (0-indexed)
    pub index: u32,
    /// Row index
    pub row: i32,
    /// Column index
    pub column: i32,
}

/// The style a cell gets for a formula's units, by the cell's own style and the units'
/// number format. A caller writing many formulas keeps one for the whole run: finding a
/// style scans every cell format, and styles are only ever appended, so an answer
/// given once stays the answer.
pub(crate) type UnitsStyles = HashMap<(i32, String), i32>;

/// A shared formula of a sheet, and whether a cell holding it is a dynamic array.
#[derive(Clone, Copy)]
pub(crate) struct StoredFormula {
    pub(crate) index: i32,
    pub(crate) is_dynamic: bool,
}

#[cfg(test)]
thread_local! {
    // The shared formulas read in this thread to find the one to store.
    pub(crate) static FORMULAS_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Where a sheet has each of its shared formulas, for a caller storing many in it, which
/// keeps one while nothing else changes the shared formulas. `last` is the one stored last
/// and `by_text`, all of them by their text, is built when a formula is another one.
#[derive(Default)]
pub(crate) struct KnownFormulas {
    last: Option<StoredFormula>,
    by_text: Option<HashMap<String, i32>>,
}

// Fewer inputs look their formulas up one by one: the index reads every formula of the sheet.
const INPUTS_WORTH_AN_INDEX: usize = 16;

impl KnownFormulas {
    pub(crate) fn worth_for(inputs: usize) -> bool {
        inputs > INPUTS_WORTH_AN_INDEX
    }
}

impl<'a> Model<'a> {
    pub(crate) fn get_next_variable_id(&mut self) -> usize {
        let id = self.last_variable_id;
        self.last_variable_id += 1;
        id
    }
    pub(crate) fn clear_variable_stack(&mut self) {
        self.remove_every_variable();
        self.variable_cells.clear();
        self.noted_cell = None;
        self.last_variable_id = 0;
    }
    pub(crate) fn get_next_lambda_id(&mut self) -> usize {
        let id = self.last_lambda_id;
        self.last_lambda_id += 1;
        id
    }
    pub(crate) fn clear_lambdas(&mut self) {
        self.lambdas.clear();
        self.last_lambda_id = 0;
    }
    pub(crate) fn evaluate_node_with_reference(
        &mut self,
        node: &Node,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        match node {
            Node::ReferenceKind {
                sheet_name: _,
                structured: _,
                sheet_index,
                absolute_row,
                absolute_column,
                row,
                column,
            } => {
                let mut row1 = *row;
                let mut column1 = *column;
                if !absolute_row {
                    row1 += cell.row;
                }
                if !absolute_column {
                    column1 += cell.column;
                }
                let reference = CellReferenceIndex {
                    sheet: *sheet_index,
                    row: row1,
                    column: column1,
                };
                self.reference_range(reference, reference)
            }
            Node::RangeKind {
                sheet_name: _,
                structured: _,
                sheet_index,
                absolute_row1,
                absolute_column1,
                row1,
                column1,
                absolute_row2,
                absolute_column2,
                row2,
                column2,
            } => {
                let mut row_left = *row1;
                let mut column_left = *column1;
                if !absolute_row1 {
                    row_left += cell.row;
                }
                if !absolute_column1 {
                    column_left += cell.column;
                }
                let mut row_right = *row2;
                let mut column_right = *column2;
                if !absolute_row2 {
                    row_right += cell.row;
                }
                if !absolute_column2 {
                    column_right += cell.column;
                }
                // FIXME: HACK. The parser is currently parsing Sheet3!A1:A10 as Sheet3!A1:(present sheet)!A10
                self.reference_range(
                    CellReferenceIndex {
                        sheet: *sheet_index,
                        row: row_left,
                        column: column_left,
                    },
                    CellReferenceIndex {
                        sheet: *sheet_index,
                        row: row_right,
                        column: column_right,
                    },
                )
            }
            // `@` over something that is not a reference gives that value, as in a value
            // context; an import adds `@` to any argument that may be one.
            Node::ImplicitIntersection {
                automatic: _,
                child,
            } => match self.first_row_or_column(child, cell) {
                Some(first) => first,
                None => self.evaluate_node_with_reference(child, cell),
            },
            Node::ParenthesesKind { child } => self.evaluate_node_with_reference(child, cell),
            _ => self.evaluate_node_in_context(node, cell),
        }
    }

    /// The formula in an input, which starts with `=`, or with a sign when it is no number, time
    /// or two rows.
    pub fn formula_without_prefix<'b>(&self, value: &'b str) -> Option<&'b str> {
        if let Some(stripped) = value.strip_prefix('=') {
            if stripped.is_empty() {
                None
            } else {
                Some(stripped)
            }
        } else if let Some(stripped) = value.strip_prefix(['+', '-']) {
            if stripped.is_empty()
                || self.cast_number_or_date(stripped).is_some()
                || is_signed_time_or_rows(value)
            {
                None
            } else {
                Some(value)
            }
        } else {
            None
        }
    }

    /// Parses a formula that is stored internally (always in English) and
    /// returns the resulting node.
    ///
    /// Formula strings kept outside of cells (defined names and conditional
    /// formatting rules) are always stored in English — see
    /// [Model::user_formula_to_internal]. They must therefore be parsed with
    /// the English language and locale regardless of the user's active
    /// language. This temporarily switches the parser, parses, and restores it.
    pub(crate) fn parse_internal_formula(&mut self, body: &str, context: &CellReferenceRC) -> Node {
        let locale = self.locale;
        let language = self.language;
        self.parser.set_locale(get_default_locale());
        self.parser.set_language(get_default_language());
        let node = self.parser.parse(body, context);
        self.parser.set_locale(locale);
        self.parser.set_language(language);
        node
    }

    /// Translates a formula the user typed (in the active language and locale)
    /// into the canonical English representation that is stored internally.
    ///
    /// The formula is first parsed in the active language/locale. If that fails
    /// it is parsed as English — this lets internally generated formulas (which
    /// are already English, e.g. produced by undo/redo or cut & paste) round
    /// trip unchanged regardless of the active language. Returns an error if the
    /// formula parses in neither. Any leading `=` is preserved.
    pub(crate) fn user_formula_to_internal(
        &mut self,
        formula: &str,
        context: &CellReferenceRC,
    ) -> Result<String, String> {
        // Conditional formats store ranges: Excel refuses a table in them.
        self.user_formula_to_internal_keeping(formula, context, &|_| false)
    }

    /// As [`Model::user_formula_to_internal`], for a name, which keeps the tables it reads.
    pub(crate) fn user_name_to_internal(
        &mut self,
        formula: &str,
        context: &CellReferenceRC,
    ) -> Result<String, String> {
        self.user_formula_to_internal_keeping(formula, context, &|_| true)
    }

    fn user_formula_to_internal_keeping(
        &mut self,
        formula: &str,
        context: &CellReferenceRC,
        keeps_table: &dyn Fn(&str) -> bool,
    ) -> Result<String, String> {
        let trimmed = formula.trim();
        let had_equals = trimmed.starts_with('=');
        let body = trimmed.strip_prefix('=').unwrap_or(trimmed);
        let mut node = self.parser.parse(body, context);
        if let Node::ParseErrorKind { .. } = node {
            // The user's language could not parse it: it might already be in the
            // internal English form.
            node = self.parse_internal_formula(body, context);
        }
        if let Node::ParseErrorKind { .. } = node {
            return Err(format!("Invalid formula: '{formula}'"));
        }
        forget_structured_references(&mut node, keeps_table);
        let english = to_english_string(&node, context);
        Ok(if had_equals {
            format!("={english}")
        } else {
            english
        })
    }

    /// Returns completion information for a formula being edited in a cell.
    ///
    /// `formula` is the raw cell input (it may start with `=`) and `cursor` is a
    /// char offset into it. The references in the formula are resolved relative
    /// to the cell at (`sheet`, `row`, `column`). See
    /// [`CompletionContext`](crate::expressions::parser::CompletionContext).
    pub fn formula_completion(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        formula: &str,
        cursor: usize,
    ) -> Result<CompletionContext, String> {
        let sheet_name = self.workbook.worksheet(sheet)?.get_name();
        let cell_reference = CellReferenceRC {
            sheet: sheet_name,
            row,
            column,
        };
        // The parser works on the formula body, without the leading `=`. Drop it
        // and shift the cursor so it keeps pointing at the same character.
        let (body, cursor) = match formula.strip_prefix('=') {
            Some(rest) => (rest, cursor.saturating_sub(1)),
            None => (formula, cursor),
        };
        Ok(self.parser.parse_at_cursor(body, cursor, &cell_reference))
    }

    /// Translates an internally-stored (English) formula into the active
    /// language and locale for display to the user. Any leading `=` is
    /// preserved. If the formula fails to parse it is returned unchanged.
    pub(crate) fn internal_formula_to_display(
        &self,
        formula: &str,
        context: &CellReferenceRC,
    ) -> String {
        let trimmed = formula.trim();
        let had_equals = trimmed.starts_with('=');
        let body = trimmed.strip_prefix('=').unwrap_or(trimmed);
        if body.is_empty() {
            return formula.to_string();
        }
        // Stored formulas are in English, so parse with an English parser.
        let worksheet_names = self
            .workbook
            .worksheets
            .iter()
            .map(|s| s.get_name())
            .collect();
        let defined_names = self.workbook.get_defined_names_with_scope();
        let mut parser =
            new_parser_english(worksheet_names, defined_names, self.parser.tables().clone());
        let node = parser.parse(body, context);
        if let Node::ParseErrorKind { .. } = node {
            return formula.to_string();
        }
        let local = to_localized_string(&node, context, self.locale, self.language);
        if had_equals {
            format!("={local}")
        } else {
            local
        }
    }

    /// Evaluates a formula string on a sheet, returning the numeric result.
    /// Assumes the workbook has already been evaluated (cell values are up-to-date).
    /// Returns `None` if the formula is invalid or does not produce a number.
    pub(crate) fn evaluate_formula(&mut self, formula: &str, sheet: u32) -> Option<f64> {
        match self.evaluate_formula_value(formula, sheet)? {
            CalcResult::Number(n) => Some(n),
            _ => None,
        }
    }

    /// Evaluates a formula string on a sheet as [Model::evaluate_formula] does, returning
    /// whatever value it gives. Returns `None` if the formula is empty or the sheet does
    /// not exist.
    pub(crate) fn evaluate_formula_value(
        &mut self,
        formula: &str,
        sheet: u32,
    ) -> Option<CalcResult> {
        let body = formula.trim().strip_prefix('=').unwrap_or(formula.trim());
        if body.is_empty() {
            return None;
        }
        let sheet_name = self.workbook.worksheets.get(sheet as usize)?.get_name();
        let context_rc = CellReferenceRC {
            sheet: sheet_name,
            row: 1,
            column: 1,
        };
        let node = self.parse_internal_formula(body, &context_rc);
        let context_index = CellReferenceIndex {
            sheet,
            row: 1,
            column: 1,
        };
        Some(self.evaluate_formula_node(&node, context_index))
    }

    pub(crate) fn reference_range(
        &mut self,
        left: CellReferenceIndex,
        right: CellReferenceIndex,
    ) -> CalcResult {
        self.spill_reads.record(left, right);
        CalcResult::Range { left, right }
    }

    fn record_range(&mut self, result: &CalcResult) {
        if let CalcResult::Range { left, right } = result {
            self.spill_reads.record(*left, *right);
        }
    }

    // Only for `evaluate_node_in_context`. Inline, as both are on the stack at each level of a
    // formula.
    #[inline(always)]
    pub(crate) fn evaluate_node_uncounted(
        &mut self,
        node: &Node,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        use Node::*;
        match node {
            OpSumKind { kind, left, right } => match kind {
                OpSum::Add => self.handle_arithmetic(left, right, cell, &|f1, f2| Ok(f1 + f2)),
                OpSum::Minus => self.handle_arithmetic(left, right, cell, &|f1, f2| Ok(f1 - f2)),
            },
            NumberKind(value) => CalcResult::Number(*value),
            StringKind(value) => CalcResult::String(value.replace(r#""""#, r#"""#)),
            BooleanKind(value) => CalcResult::Boolean(*value),
            ReferenceKind {
                sheet_name: _,
                structured: _,
                sheet_index,
                absolute_row,
                absolute_column,
                row,
                column,
            } => {
                let mut row1 = *row;
                let mut column1 = *column;
                if !absolute_row {
                    row1 += cell.row;
                }
                if !absolute_column {
                    column1 += cell.column;
                }
                let reference = CellReferenceIndex {
                    sheet: *sheet_index,
                    row: row1,
                    column: column1,
                };
                self.spill_reads.record(reference, reference);
                self.evaluate_cell(reference)
            }
            WrongReferenceKind { .. } => {
                CalcResult::new_error(Error::REF, cell, "Wrong reference".to_string())
            }
            OpRangeKind { left, right } => {
                let result = self.range_between(left, right, cell);
                self.record_range(&result);
                result
            }
            WrongRangeKind { .. } => {
                CalcResult::new_error(Error::REF, cell, "Wrong range".to_string())
            }
            RangeKind {
                sheet_index,
                row1,
                column1,
                row2,
                column2,
                absolute_column1,
                absolute_row2,
                absolute_row1,
                absolute_column2,
                sheet_name: _,
                structured: _,
            } => {
                let r1 = if *absolute_row1 {
                    *row1
                } else {
                    *row1 + cell.row
                };
                let r2 = if *absolute_row2 {
                    *row2
                } else {
                    *row2 + cell.row
                };
                let c1 = if *absolute_column1 {
                    *column1
                } else {
                    *column1 + cell.column
                };
                let c2 = if *absolute_column2 {
                    *column2
                } else {
                    *column2 + cell.column
                };
                self.reference_range(
                    CellReferenceIndex {
                        sheet: *sheet_index,
                        row: r1.min(r2),
                        column: c1.min(c2),
                    },
                    CellReferenceIndex {
                        sheet: *sheet_index,
                        row: r1.max(r2),
                        column: c1.max(c2),
                    },
                )
            }
            OpConcatenateKind { left, right } => self.handle_concatenate(left, right, cell),
            OpProductKind { kind, left, right } => match kind {
                OpProduct::Times => {
                    self.handle_arithmetic(left, right, cell, &|f1, f2| Ok(f1 * f2))
                }
                OpProduct::Divide => self.handle_arithmetic(left, right, cell, &|f1, f2| {
                    if f2 == 0.0 {
                        Err(Error::DIV)
                    } else {
                        Ok(f1 / f2)
                    }
                }),
            },
            OpPowerKind { left, right } => {
                self.handle_arithmetic(left, right, cell, &|f1, f2| Ok(f1.powf(f2)))
            }
            FunctionKind { kind, args } => {
                let result = self.evaluate_function(kind, args, cell);
                // OFFSET and INDIRECT name what they read only here.
                self.record_range(&result);
                result
            }
            NamedFunctionKind { name, args, id } => {
                let lambda_result = if let Some(var_id) = id {
                    // Bound by LET — look up the variable, which should be a Lambda.
                    match self.variable_stack.get(&(*var_id as usize)) {
                        Some(v) => v.clone(),
                        None => {
                            return CalcResult::new_error(
                                Error::NAME,
                                cell,
                                format!("Variable \"{name}\" not found in scope."),
                            )
                        }
                    }
                } else {
                    // Not bound by LET — look up as a defined-name Lambda.
                    // Prefer sheet-local over global (scope = None), matching Excel's name
                    // resolution order.
                    let name_lower = name.to_lowercase();
                    let found = self
                        .parsed_defined_names
                        .get(&(self.sheet_of_names(cell), name_lower.clone()))
                        .or_else(|| self.parsed_defined_names.get(&(None, name_lower)))
                        .cloned();
                    match found {
                        Some(ParsedDefinedName::LambdaDefinition(lambda)) => {
                            self.add_lambda(lambda)
                        }
                        _ => {
                            return CalcResult::new_error(
                                Error::NAME,
                                cell,
                                format!("Invalid function: {name}"),
                            )
                        }
                    }
                };
                self.call_lambda(lambda_result, args, cell)
            }
            ArrayKind(s) => CalcResult::Array(s.to_owned()),
            DefinedNameKind((name, scope, _)) => {
                if let Ok(Some(parsed_defined_name)) = self.get_parsed_defined_name(name, *scope) {
                    match parsed_defined_name {
                        ParsedDefinedName::CellReference(reference) => {
                            self.spill_reads.record(reference, reference);
                            self.evaluate_cell(reference)
                        }
                        ParsedDefinedName::RangeReference(range) => {
                            self.reference_range(range.left, range.right)
                        }
                        ParsedDefinedName::LambdaDefinition(lambda) => self.add_lambda(lambda),
                        ParsedDefinedName::Formula(formula) => {
                            self.evaluate_name(&formula, NameReading::Value, cell)
                        }
                        ParsedDefinedName::MissingReference => CalcResult::new_error(
                            Error::REF,
                            cell,
                            format!("Defined name \"{name}\" refers to nothing."),
                        ),
                        ParsedDefinedName::InvalidDefinedNameFormula => CalcResult::new_error(
                            Error::NAME,
                            cell,
                            format!(
                                "Defined name \"{name}\" holds a formula that cannot be evaluated."
                            ),
                        ),
                    }
                } else {
                    CalcResult::new_error(
                        Error::NAME,
                        cell,
                        format!("Defined name \"{name}\" not found."),
                    )
                }
            }
            TableNameKind(s) => CalcResult::new_error(
                Error::NAME,
                cell,
                format!("table name \"{s}\" not supported."),
            ),
            NamedVariableKind { name, id: Some(id) } => {
                match self.variable_stack.get(&(*id as usize)) {
                    Some(v) => v.clone(),
                    None => CalcResult::new_error(
                        Error::NAME,
                        cell,
                        format!("Variable \"{name}\" not found in scope."),
                    ),
                }
            }
            NamedVariableKind { name, id: None } => CalcResult::new_error(
                Error::NAME,
                cell,
                format!("Variable name \"{name}\" not found."),
            ),
            CompareKind { kind, left, right } => self.handle_comparison(left, right, cell, kind),
            UnaryKind { kind, right } => match kind {
                OpUnary::Plus => match self.evaluate_node_in_context(right, cell) {
                    CalcResult::Range { left, right } if left == right => self.evaluate_cell(left),
                    CalcResult::Range { left, right } if left.sheet != right.sheet => {
                        CalcResult::new_error(
                            Error::ERROR,
                            cell,
                            "3D ranges are not allowed".to_string(),
                        )
                    }
                    CalcResult::Range { left, right } => {
                        match self.evaluate_range(left, right, cell) {
                            Ok(array) => CalcResult::Array(array),
                            Err(error) => error,
                        }
                    }
                    value => value,
                },
                OpUnary::Minus => {
                    self.handle_arithmetic(right, &NumberKind(-1.0), cell, &|f, sign| Ok(f * sign))
                }
                OpUnary::Percentage => {
                    self.handle_arithmetic(right, &NumberKind(100.0), cell, &|f, by| Ok(f / by))
                }
            },
            ErrorKind(kind) => CalcResult::new_error(kind.clone(), cell, "".to_string()),
            ParseErrorKind {
                formula, message, ..
            } => CalcResult::new_error(
                Error::ERROR,
                cell,
                format!("Error parsing {formula}: {message}"),
            ),
            EmptyArgKind => CalcResult::EmptyArg,
            ParenthesesKind { child } => self.evaluate_node_in_context(child, cell),
            SpillRangeOperator { child } => match self.evaluate_node_with_reference(child, cell) {
                CalcResult::Range { left, right } => {
                    if left != right {
                        return CalcResult::new_error(
                            Error::ERROR,
                            cell,
                            format!("Error with Spill Range Operator in cell {cell:?}"),
                        );
                    }
                    //
                    let sheet = left.sheet;
                    let row = left.row;
                    let column = left.column;
                    let worksheet = match self.workbook.worksheet(sheet) {
                        Ok(s) => s,
                        Err(e) => {
                            return CalcResult::new_error(
                                Error::REF,
                                cell,
                                format!("Sheet index {sheet} not found: {e}"),
                            );
                        }
                    };
                    match worksheet.get_cell_spill(row, column) {
                        Ok((width, height)) => CalcResult::Range {
                            left: CellReferenceIndex { sheet, row, column },
                            right: CellReferenceIndex {
                                sheet,
                                row: row + height - 1,
                                column: column + width - 1,
                            },
                        },
                        Err(e) => CalcResult::new_error(
                            Error::REF,
                            cell,
                            format!("Cell {sheet}!{row},{column} not found: {e}"),
                        ),
                    }
                }
                _ => CalcResult::new_error(
                    Error::ERROR,
                    cell,
                    format!("Error with Spill Range Operator in cell {cell:?}"),
                ),
            },
            ImplicitIntersection {
                automatic: _,
                child,
            } => {
                if let Some(first) = self.first_row_or_column(child, cell) {
                    return first;
                }
                match self.evaluate_node_with_reference(child, cell) {
                    CalcResult::Range { left, right } => {
                        match implicit_intersection(&cell, &Range { left, right }) {
                            Some(cell_reference) => self.evaluate_cell(cell_reference),
                            None => CalcResult::new_error(
                                Error::VALUE,
                                cell,
                                format!("Error with Implicit Intersection in cell {cell:?}"),
                            ),
                        }
                    }
                    // Excel takes the top left value of an array, whatever the cell's position.
                    CalcResult::Array(array) => match array.first().and_then(|row| row.first()) {
                        Some(value) => self.array_node_value(value, cell),
                        None => CalcResult::new_error(
                            Error::CALC,
                            cell,
                            "Implicit intersection of an empty array".to_string(),
                        ),
                    },
                    // Not evaluated again: a LAMBDA that calls itself, or a chain of names, would
                    // double it at each one.
                    value => value,
                }
            }
            LambdaDefKind { parameters, body } => self.define_lambda(parameters, body, cell),
            LambdaCallKind { lambda, args } => {
                let lambda_result = self.evaluate_node_in_context(lambda, cell);
                self.call_lambda(lambda_result, args, cell)
            }
        }
    }

    fn cell_reference_to_string(
        &self,
        cell_reference: &CellReferenceIndex,
    ) -> Result<String, String> {
        let sheet = self.workbook.worksheet(cell_reference.sheet)?;
        let column = utils::number_to_column(cell_reference.column)
            .ok_or_else(|| "Invalid column".to_string())?;
        if !is_valid_row(cell_reference.row) {
            return Err("Invalid row".to_string());
        }
        Ok(format!("{}!{}{}", sheet.name, column, cell_reference.row))
    }

    fn array_node_value(&self, node: &ArrayNode, cell: CellReferenceIndex) -> CalcResult {
        match node {
            ArrayNode::Number(n) => CalcResult::Number(*n),
            ArrayNode::Boolean(b) => CalcResult::Boolean(*b),
            ArrayNode::String(s) => CalcResult::String(s.clone()),
            ArrayNode::Error(error) => {
                let message = error.to_localized_error_string(self.language);
                CalcResult::new_error(error.clone(), cell, message)
            }
            ArrayNode::Empty => CalcResult::EmptyCell,
        }
    }

    fn get_value_from_array(
        &self,
        array: &[Vec<ArrayNode>],
        row: i32,
        column: i32,
    ) -> Option<ArrayNode> {
        let width = array[0].len() as i32;
        let height = array.len() as i32;
        if row < 1 || row > height || column < 1 || column > width {
            return None;
        }
        let value = &array[(row - 1) as usize][(column - 1) as usize];
        Some(value.clone())
    }

    /// Sets `result` in the cell given by `sheet` sheet index, row and column
    /// Note that will panic if the cell does not exist
    /// It will do nothing if the cell does not have a formula
    /// If the result is an array it will spill over other cells
    /// If the formula is an array formula it will update the spill area.
    ///    If the array is smaller than the spill area it will fill the remaining cells with #N/A error
    ///    If the array is just one element it will fill the original range with that element
    fn set_cells_with_result(
        &mut self,
        cell_reference: CellReferenceIndex,
        cell: &Cell,
        result: &CalcResult,
    ) -> Result<(), String> {
        let CellReferenceIndex { sheet, column, row } = cell_reference;
        let original_range = match cell {
            Cell::ArrayFormula(array) => {
                Some((array.kind == ArrayKind::Dynamic, (array.r.0, array.r.1)))
            }
            _ => None,
        };
        // An array result or an array formula of several cells writes, grows, shrinks or clears
        // spill cells.
        if original_range.is_some_and(|(_, size)| size != (1, 1))
            || matches!(result, CalcResult::Array(_))
        {
            self.criteria_ranges.forget_values();
            self.lookup_indexes.forget();
            self.range_totals.forget();
        }
        let s = cell.get_style();
        let formula = match cell.get_formula() {
            Some(f) => f,
            None => return Ok(()),
        };
        // Handle array results separately: they always return early, writing all cells
        // themselves. By dispatching here we avoid needing an unreachable arm in the
        // `new_cell` match below.
        if let CalcResult::Array(array) = result {
            if array.is_empty() || array[0].is_empty() {
                return self.set_cells_with_result(
                    cell_reference,
                    cell,
                    &CalcResult::new_error(
                        Error::CALC,
                        cell_reference,
                        "Formula produced a zero-size array".to_string(),
                    ),
                );
            }
            let array_width = array[0].len() as i32;
            let array_height = array.len() as i32;

            match original_range {
                Some((true, _)) => {
                    if (array_width, array_height) != (1, 1)
                        && !self.is_evaluated_first(sheet, cell)
                    {
                        self.late_spills.push(cell_reference);
                    }
                    if row + array_height - 1 > LAST_ROW || column + array_width - 1 > LAST_COLUMN {
                        return self.set_cells_with_result(
                            cell_reference,
                            cell,
                            &CalcResult::new_error(
                                Error::SPILL,
                                cell_reference,
                                "Spill would exceed worksheet bounds".to_string(),
                            ),
                        );
                    }
                    // Check that the full spill area (based on actual result dimensions) is clear.
                    // The stored range may be (1,1) on first evaluation, so we must re-check here.
                    let sheet_data = &self.workbook.worksheets[sheet as usize].sheet_data;
                    for r in row..row + array_height {
                        for c in column..column + array_width {
                            if r == row && c == column {
                                continue;
                            }
                            // A cell blocks spilling only if it is occupied by something
                            // other than an empty cell or a spill cell that already belongs
                            // to this formula.  Own spill cells are about to be overwritten
                            // and must never prevent the formula from re-spilling (this
                            // matters after undo restores a SpillCell while the anchor's
                            // stored `r` is still (1,1) from a prior #SPILL! evaluation).
                            let blocking = sheet_data.get(r, c).filter(|cell| match cell {
                                Cell::EmptyCell { .. } => false,
                                Cell::SpillCell(spill) => spill.a != (row, column),
                                _ => true,
                            });
                            if let Some(blocking) = blocking {
                                if let Some((anchor_row, anchor_column)) = blocking.spill_anchor() {
                                    self.spill_reads
                                        .blocked_by((sheet, anchor_row, anchor_column));
                                }
                                return self.set_cells_with_result(
                                    cell_reference,
                                    cell,
                                    &CalcResult::new_error(
                                        Error::SPILL,
                                        cell_reference,
                                        "Cannot spill array result".to_string(),
                                    ),
                                );
                            }
                        }
                    }
                    let worksheet = &mut self.workbook.worksheets[sheet as usize];
                    // Dynamic formula: spill the array into adjacent cells.
                    // Cells are created on demand via update_cell since they may not exist yet.
                    for r in row..row + array_height {
                        for c in column..column + array_width {
                            let value = array[(r - row) as usize][(c - column) as usize].clone();
                            let cell = if r == row && c == column {
                                Cell::new_array_formula(
                                    formula,
                                    s,
                                    (array_width, array_height),
                                    ArrayKind::Dynamic,
                                    array_node_to_formula_value(value),
                                )
                            } else {
                                let existing_style = worksheet.get_style(r, c);
                                Cell::new_spill_cell(
                                    existing_style,
                                    (row, column),
                                    array_node_to_spill_value(value),
                                )
                            };
                            if self.result_text.is_armed() && !worksheet.sheet_data.has_row(r) {
                                self.result_text.add_row();
                            }
                            self.result_text
                                .replace(|| worksheet.sheet_data.get(r, c), &cell);
                            // Past the open budget the model is dropped; the rest of the
                            // spill would only allocate more.
                            if self.result_text.is_spent() {
                                return Ok(());
                            }
                            worksheet.update_cell(r, c, cell)?;
                        }
                    }
                    return Ok(());
                }
                Some((false, (original_width, original_height))) => {
                    // CSE array formula: fill the declared range with the array values.
                    // Use relative indices for get_value_from_array (1-based).
                    for r in row..row + original_height {
                        for c in column..column + original_width {
                            let rel_row = r - row + 1;
                            let rel_col = c - column + 1;
                            let value = self.get_value_from_array(array, rel_row, rel_col);
                            let new_cell = if r == row && c == column {
                                let fv = match value {
                                    Some(node) => array_node_to_formula_value(node),
                                    None => FormulaValue::error(
                                        Error::NIMPL,
                                        "".to_string(),
                                        "Unexpected array result".to_string(),
                                    ),
                                };
                                Cell::new_array_formula(
                                    formula,
                                    s,
                                    (original_width, original_height),
                                    ArrayKind::Cse,
                                    fv,
                                )
                            } else {
                                let sv = match value {
                                    Some(node) => array_node_to_spill_value(node),
                                    None => SpillValue::Error(Error::VALUE),
                                };
                                let existing_style =
                                    self.workbook.worksheets[sheet as usize].get_style(r, c);
                                Cell::new_spill_cell(existing_style, (row, column), sv)
                            };
                            let old_cell = self.workbook.worksheets[sheet as usize]
                                .sheet_data
                                .get_mut(r, c)
                                .ok_or("expected a cell")?;
                            self.result_text.replace(|| Some(&*old_cell), &new_cell);
                            if self.result_text.is_spent() {
                                return Ok(());
                            }
                            *old_cell = new_cell;
                        }
                    }
                    // All cells (anchor + spills) have been written above.
                    return Ok(());
                }
                None => {
                    // Deliberate: Excel shows the first element of an array in a plain cell, so
                    // =ISNUMBER(SEARCH({"a","b"},A1)) from a file answers for "a".
                    let coerced = match self.get_value_from_array(array, 1, 1) {
                        Some(node) => array_node_to_formula_value(node),
                        None => FormulaValue::error(
                            Error::VALUE,
                            "".to_string(),
                            "Unexpected array result".to_string(),
                        ),
                    };
                    let new_cell = Cell::CellFormula {
                        f: formula,
                        s,
                        v: coerced,
                    };
                    let old_cell = self.workbook.worksheets[sheet as usize]
                        .sheet_data
                        .get_mut(row, column)
                        .ok_or("expected a cell")?;
                    self.result_text.replace(|| Some(&*old_cell), &new_cell);
                    *old_cell = new_cell;
                    return Ok(());
                }
            }
        }

        let formula_value = match result {
            CalcResult::Number(value) => {
                // safety belt
                if value.is_nan() || value.is_infinite() {
                    // This should never happen, is there a way we can log this events?
                    return self.set_cells_with_result(
                        cell_reference,
                        cell,
                        &CalcResult::Error {
                            error: Error::NUM,
                            origin: cell_reference,
                            message: "".to_string(),
                        },
                    );
                }
                FormulaValue::Number(*value)
            }
            CalcResult::String(value) => FormulaValue::Text(value.clone()),
            CalcResult::Boolean(value) => FormulaValue::Boolean(*value),
            CalcResult::Error {
                error,
                origin,
                message,
            } => {
                let o = match self.cell_reference_to_string(origin) {
                    Ok(s) => s,
                    Err(_) => "".to_string(),
                };
                FormulaValue::error(error.clone(), o, message.to_string())
            }
            CalcResult::Range { .. } => {
                // This should never happen
                debug_assert!(false, "Unexpected range result in non-array formula");
                return Err("Cannot set a range as cell value".to_string());
            }
            CalcResult::EmptyCell | CalcResult::EmptyArg => {
                // We treat empty cells as number 0.
                return self.set_cells_with_result(cell_reference, cell, &CalcResult::Number(0.0));
            }
            // CalcResult::Array is handled before this match (see above); it always returns early.
            CalcResult::Array(_) | CalcResult::Lambda(_) => {
                debug_assert!(false, "Unexpected array result in non-array formula");
                return Err("Unexpected array result in non-array formula".to_string());
            }
        };

        let new_cell = match original_range {
            Some((is_dynamic, (width, height))) => {
                let (kind, r) = if is_dynamic {
                    (ArrayKind::Dynamic, (1, 1))
                } else {
                    (ArrayKind::Cse, (width, height))
                };
                Cell::new_array_formula(formula, s, r, kind, formula_value.clone())
            }
            None => Cell::CellFormula {
                f: formula,
                s,
                v: formula_value.clone(),
            },
        };

        // If the cell is the anchor of a CSE array formula, fill all spill cells
        if let Some((false, (width, height))) = original_range {
            let spill_value = formula_value_to_spill_value(&formula_value);
            let ws = &mut self.workbook.worksheets[sheet as usize];
            for r in row..row + height {
                for c in column..column + width {
                    if r == row && c == column {
                        continue;
                    }
                    let existing_style = ws.get_style(r, c);
                    let spill_cell =
                        Cell::new_spill_cell(existing_style, (row, column), spill_value.clone());
                    if self.result_text.is_armed() && !ws.sheet_data.has_row(r) {
                        self.result_text.add_row();
                    }
                    self.result_text
                        .replace(|| ws.sheet_data.get(r, c), &spill_cell);
                    if self.result_text.is_spent() {
                        return Ok(());
                    }
                    ws.update_cell(r, c, spill_cell)?;
                }
            }
        }

        self.result_text.replace(|| Some(cell), &new_cell);
        self.workbook.worksheets[sheet as usize].update_cell(row, column, new_cell)?;
        Ok(())
    }

    /// Sets the color of the sheet tab.
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use ironcalc_base::{Model, types::Color};
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut model = Model::new_empty("model", "en", "UTC", "en")?;
    /// assert_eq!(model.workbook.worksheet(0)?.color, Color::None);
    /// model.set_sheet_color(0, &Color::Rgb("#DBBE29".to_string()))?;
    /// assert_eq!(model.workbook.worksheet(0)?.color, Color::Rgb("#DBBE29".to_string()));
    /// # Ok(())
    /// # }
    /// ```
    pub fn set_sheet_color(&mut self, sheet: u32, color: &Color) -> Result<(), String> {
        let worksheet = self.workbook.worksheet_mut(sheet)?;
        worksheet.color = color.clone();
        Ok(())
    }

    /// Changes the visibility of a sheet
    pub fn set_sheet_state(&mut self, sheet: u32, state: SheetState) -> Result<(), String> {
        let worksheet = self.workbook.worksheet_mut(sheet)?;
        worksheet.state = state;
        Ok(())
    }

    /// Sets the workbook theme.
    pub fn set_theme(&mut self, theme: crate::types::Theme) {
        self.workbook.theme = theme;
        self.evaluate_conditional_formatting();
    }

    /// Returns the Theme
    pub fn get_theme(&self) -> Theme {
        self.workbook.theme.clone()
    }

    /// Makes the grid lines in the sheet visible (`true`) or hidden (`false`)
    pub fn set_show_grid_lines(&mut self, sheet: u32, show_grid_lines: bool) -> Result<(), String> {
        let worksheet = self.workbook.worksheet_mut(sheet)?;
        worksheet.show_grid_lines = show_grid_lines;
        Ok(())
    }

    /// Gives the sheet an AutoFilter, or removes it with `None`. The rows it lists as
    /// filtered are not hidden or shown here.
    pub fn set_auto_filter(
        &mut self,
        sheet: u32,
        auto_filter: Option<AutoFilter>,
    ) -> Result<(), String> {
        if auto_filter
            .as_ref()
            .is_some_and(|filter| !filter.is_valid())
        {
            return Err("Invalid AutoFilter".to_string());
        }
        self.workbook.worksheet_mut(sheet)?.auto_filter = auto_filter;
        Ok(())
    }

    /// Sets the sizes of the rows and columns of the sheet that have no entry of their own
    pub fn set_default_sizes(&mut self, sheet: u32, sizes: DefaultSizes) -> Result<(), String> {
        let worksheet = self.workbook.worksheet_mut(sheet)?;
        worksheet.default_sizes = sizes;
        Ok(())
    }

    /// Makes the row numbers and column letters of the sheet visible (`true`) or hidden (`false`)
    pub fn set_show_row_col_headers(
        &mut self,
        sheet: u32,
        show_row_col_headers: bool,
    ) -> Result<(), String> {
        let worksheet = self.workbook.worksheet_mut(sheet)?;
        worksheet.show_row_col_headers = show_row_col_headers;
        Ok(())
    }

    // Returns the 'single' value of a cell. Not arrays or ranges.
    pub(crate) fn get_cell_value(
        &self,
        cell: &Cell,
        cell_reference: CellReferenceIndex,
    ) -> CalcResult {
        use Cell::*;
        match cell {
            EmptyCell { .. } => CalcResult::EmptyCell,
            BooleanCell { v, .. } => CalcResult::Boolean(*v),
            NumberCell { v, .. } => CalcResult::Number(*v),
            ErrorCell { ei, .. } => {
                // A constant is no circle, and the export writes this one as #VALUE!.
                let error = match ei {
                    Error::CIRC => Error::VALUE,
                    _ => ei.clone(),
                };
                let message = error.to_localized_error_string(self.language);
                CalcResult::new_error(error, cell_reference, message)
            }
            SharedString { si, .. } => {
                if let Some(s) = self.workbook.shared_strings.get(*si as usize) {
                    CalcResult::String(s.clone())
                } else {
                    let message = "Invalid shared string".to_string();
                    CalcResult::new_error(Error::ERROR, cell_reference, message)
                }
            }
            CellFormula { v, .. } => self.formula_value_result(v, cell_reference),
            ArrayFormula(array) => self.formula_value_result(&array.v, cell_reference),
            SpillCell(spill) => match &spill.v {
                SpillValue::Number(v) => CalcResult::Number(*v),
                SpillValue::Boolean(v) => CalcResult::Boolean(*v),
                SpillValue::Text(v) => CalcResult::String(v.clone()),
                SpillValue::Error(ei) => {
                    let message = ei.to_localized_error_string(self.language);
                    CalcResult::new_error(ei.clone(), cell_reference, message)
                }
            },
        }
    }

    fn formula_value_result(
        &self,
        value: &FormulaValue,
        cell_reference: CellReferenceIndex,
    ) -> CalcResult {
        match value {
            FormulaValue::Unevaluated => CalcResult::Error {
                error: Error::ERROR,
                origin: cell_reference,
                message: "Unevaluated formula".to_string(),
            },
            FormulaValue::Boolean(v) => CalcResult::Boolean(*v),
            FormulaValue::Number(v) => CalcResult::Number(*v),
            FormulaValue::Text(v) => CalcResult::String(v.clone()),
            FormulaValue::Error(error) => self.error_value_result(error, cell_reference),
            FormulaValue::Cached(cached) | FormulaValue::Circular(cached) => match &**cached {
                CachedValue::Boolean(v) => CalcResult::Boolean(*v),
                CachedValue::Number(v) => CalcResult::Number(*v),
                CachedValue::Text(v) => CalcResult::String(v.clone()),
                CachedValue::Error(error) => self.error_value_result(error, cell_reference),
            },
        }
    }

    fn error_value_result(
        &self,
        error: &ErrorValue,
        cell_reference: CellReferenceIndex,
    ) -> CalcResult {
        let ErrorValue { ei, o, m, .. } = error;
        if let Some(cell_reference) = self.parse_reference(o) {
            CalcResult::new_error(ei.clone(), cell_reference, m.clone())
        } else {
            CalcResult::Error {
                error: ei.clone(),
                origin: cell_reference,
                message: ei.to_localized_error_string(self.language),
            }
        }
    }

    /// Returns `true` if the cell is completely empty.
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use ironcalc_base::Model;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut model = Model::new_empty("model", "en", "UTC", "en")?;
    /// assert_eq!(model.is_empty_cell(0, 1, 1)?, true);
    /// model.set_user_input(0, 1, 1, "Attention is all you need".to_string());
    /// assert_eq!(model.is_empty_cell(0, 1, 1)?, false);
    /// # Ok(())
    /// # }
    /// ```
    pub fn is_empty_cell(&self, sheet: u32, row: i32, column: i32) -> Result<bool, String> {
        self.workbook.worksheet(sheet)?.is_empty_cell(row, column)
    }

    /// Evaluates all cells in a given range and returns the results in a 2D vector.
    /// A range whose nodes would pass `MAX_TEXT_ARRAY_BYTES` is the `#VALUE!` of `cell`
    /// before any is built: six whole columns fit, seven or the whole sheet do not. The texts
    /// count too as they are copied, since cells sharing one long string each get a copy.
    pub(crate) fn evaluate_range(
        &mut self,
        left: CellReferenceIndex,
        right: CellReferenceIndex,
        cell: CellReferenceIndex,
    ) -> Result<Vec<Vec<ArrayNode>>, CalcResult> {
        let rows = (i64::from(right.row) - i64::from(left.row) + 1).max(0);
        let columns = (i64::from(right.column) - i64::from(left.column) + 1).max(0);
        let elements = usize::try_from(rows * columns).unwrap_or(usize::MAX);
        let too_large = || {
            CalcResult::new_error(
                Error::VALUE,
                cell,
                format!("Range larger than {MAX_TEXT_ARRAY_BYTES} bytes as an array"),
            )
        };
        let mut bytes = elements.saturating_mul(BYTES_PER_ELEMENT);
        if bytes > MAX_TEXT_ARRAY_BYTES {
            return Err(too_large());
        }
        let mut result = Vec::new();
        for r in left.row..=right.row {
            let mut row_result = Vec::new();
            for c in left.column..=right.column {
                let cell_reference = CellReferenceIndex {
                    sheet: left.sheet,
                    row: r,
                    column: c,
                };
                let value = match self.evaluate_cell(cell_reference) {
                    CalcResult::Number(n) => ArrayNode::Number(n),
                    CalcResult::Boolean(b) => ArrayNode::Boolean(b),
                    CalcResult::String(s) => {
                        bytes += s.len();
                        if bytes > MAX_TEXT_ARRAY_BYTES {
                            return Err(too_large());
                        }
                        ArrayNode::String(s)
                    }
                    CalcResult::Error { error, .. } => ArrayNode::Error(error),
                    CalcResult::EmptyCell | CalcResult::EmptyArg => ArrayNode::Empty,
                    CalcResult::Range { .. } | CalcResult::Array(_) | CalcResult::Lambda(_) => {
                        // This should never happen, but we need to handle it anyway
                        debug_assert!(false, "Unexpected array result in non-array formula");
                        ArrayNode::Error(Error::NIMPL)
                    }
                };
                row_result.push(value);
            }
            result.push(row_result);
        }
        Ok(result)
    }

    #[inline(always)]
    fn fetch_cell(&self, cell_reference: CellReferenceIndex) -> Option<&Cell> {
        self.workbook.worksheets[cell_reference.sheet as usize]
            .sheet_data
            .get(cell_reference.row, cell_reference.column)
    }

    // `None` for a cell that was never evaluated.
    pub(crate) fn cell_state(&self, key: (u32, i32, i32), cell: &Cell) -> Option<&CellState> {
        match self.cells.get(&key) {
            None if self.settled && !cell.is_unevaluated() => Some(&CellState::Evaluated),
            state => state,
        }
    }

    /// How many times a formula of a cell was evaluated, since the model was created, so a caller
    /// can check that an edit evaluates each formula it reaches once.
    pub fn formula_evaluations(&self) -> u64 {
        self.formula_evaluations
    }

    // Evaluates a cell and returns the value in the cell
    // FIXME: CalcResult cannot be Array or Range, should we have a different type?
    // Only for `evaluate_cell`.
    #[inline(always)]
    pub(crate) fn evaluate_cell_uncounted(
        &mut self,
        cell_reference: CellReferenceIndex,
    ) -> CalcResult {
        let Some(cell) = self.fetch_cell(cell_reference) else {
            return CalcResult::EmptyCell;
        };

        if let Some(a) = cell.spill_anchor() {
            // If it is part of an array or dynamic formula we need to evaluate the anchor cell
            // strictly speaking we don't need to evaluate the anchor cell of a dynamic array formula
            // but it is most likely a good guess anyway
            let anchor_cell_reference = CellReferenceIndex {
                sheet: cell_reference.sheet,
                column: a.1,
                row: a.0,
            };
            // evaluate the anchor and discard the result
            let circular_hits = self.circular_hits;
            let evaluations = self.formula_evaluations;
            self.spill_reads.follow_spill();
            let anchor = self.evaluate_cell(anchor_cell_reference);
            self.spill_reads.forget_spill();
            if self.formula_evaluations != evaluations {
                self.spill_reads.note_old_spill(anchor_cell_reference);
            }
            if self.circular_hits != circular_hits && self.is_spilling(anchor_cell_reference) {
                return anchor;
            }
            // refetch the cell after evaluating the spill reference
            let cell = match self.fetch_cell(cell_reference) {
                Some(c) => c,
                None => return CalcResult::EmptyCell,
            };
            // and return its value
            return self.get_cell_value(cell, cell_reference);
        };

        match cell.get_formula() {
            Some(f) => {
                if cell.is_cached_value() {
                    return self.get_cell_value(cell, cell_reference);
                }
                // Past the open budget the model is refused and dropped: nothing more is
                // evaluated, so nothing more is allocated.
                if self.result_text.is_spent() {
                    return CalcResult::new_error(
                        Error::ERROR,
                        cell_reference,
                        "Over the open budget".to_string(),
                    );
                }
                let key = (
                    cell_reference.sheet,
                    cell_reference.row,
                    cell_reference.column,
                );
                if let Some(state) = self.cell_state(key, cell) {
                    match state {
                        CellState::Pending => {}
                        CellState::Evaluating => {
                            self.circular_hits += 1;
                            if circular_cells_fit(self.circular_cells.len()) {
                                self.circular_cells.insert(key);
                            }
                            self.note_spills_in_circle(key);
                            return CalcResult::new_error(
                                Error::CIRC,
                                cell_reference,
                                "Circular reference detected".to_string(),
                            );
                        }
                        CellState::Evaluated => {
                            return self.get_cell_value(cell, cell_reference);
                        }
                    }
                }
                let original_cell = cell.clone();
                self.formula_evaluations += 1;
                // mark cell as being evaluated
                self.cells.insert(key, CellState::Evaluating);
                self.spill_reads.enter(key);
                let formulas = Arc::clone(&self.parsed_formulas[cell_reference.sheet as usize]);
                let (node, _static_result) = &formulas[f as usize];
                let cut = match original_cell {
                    Cell::CellFormula { .. } => self.name_cut(cell_reference.sheet, f, node),
                    _ => None,
                };
                let node = cut.as_deref().unwrap_or(node);
                let result = if self.circular_arrays.contains_key(&key) {
                    self.result_of_circular_array(cell_reference)
                } else {
                    self.evaluate_formula_node(node, cell_reference)
                };

                // At this point a range needs to be transformed into an array
                let result = if let CalcResult::Range { left, right } = result {
                    if left.sheet == right.sheet
                        && left.row == right.row
                        && left.column == right.column
                    {
                        // it is a single cell range, we can just return the value of the cell
                        self.evaluate_cell(left)
                    } else {
                        let array_height = right.row - left.row + 1;
                        let array_width = right.column - left.column + 1;
                        let last_row = cell_reference.row + array_height - 1;
                        let last_col = cell_reference.column + array_width - 1;
                        if last_row > LAST_ROW || last_col > LAST_COLUMN {
                            CalcResult::new_error(
                                Error::SPILL,
                                cell_reference,
                                "Spill would exceed worksheet bounds".to_string(),
                            )
                        } else {
                            match self.evaluate_range(left, right, cell_reference) {
                                Ok(array) => CalcResult::Array(array),
                                Err(error) => error,
                            }
                        }
                    }
                } else if matches!(result, CalcResult::Lambda(_)) {
                    CalcResult::new_error(
                        Error::CALC,
                        cell_reference,
                        "A LAMBDA was returned but not called".to_string(),
                    )
                } else {
                    result
                };

                self.spill_reads.leave();
                // Not before: a formula that reads a cell of its own spill is a circle.
                let held = match original_cell.dynamic_range() {
                    Some(size) if size != (1, 1) => self.clear_own_spill(cell_reference, size),
                    _ => (1, 1),
                };
                let written = self
                    .set_cells_with_result(cell_reference, &original_cell, &result)
                    .and_then(|()| match original_cell.dynamic_range() {
                        Some(old_range) => {
                            self.remove_cells_left_by_spill(cell_reference, old_range)
                        }
                        None => Ok(()),
                    });
                if let Err(e) = written {
                    self.cells.insert(key, CellState::Evaluated);
                    // TODO: I _think_ this can never happen. Maybe we should  refactor things in a way that this is apparent
                    return CalcResult::new_error(Error::ERROR, cell_reference, e);
                };

                if self.circular_hits != 0 {
                    self.keep_opened_value(key, &original_cell);
                }

                if let Some(old) = original_cell.dynamic_range() {
                    let size = self
                        .fetch_cell(cell_reference)
                        .and_then(Cell::dynamic_range);
                    if size.is_some_and(|(width, height)| width > held.0 || height > held.1) {
                        self.spill_reads.grew(cell_reference);
                    }
                    if size.is_some_and(|(width, height)| width < old.0 || height < old.1) {
                        self.spill_reads.shrank(cell_reference);
                    }
                }

                // mark cell as evaluated
                self.cells.insert(key, CellState::Evaluated);

                // return the result of the evaluation.
                match result {
                    CalcResult::Array(a) => {
                        // The cell ended up holding an array. Coerce it to a scalar so
                        // that dependents evaluated via `ReferenceKind -> evaluate_cell`
                        // in the same recalculation pass observe the value
                        // `set_cells_with_result` wrote into the cell:
                        //   * Array formula anchor (CSE/Dynamic): read the stored value,
                        //     which is `#SPILL!` or `#CALC!` instead of the first array
                        //     value when the array could not be written.
                        //   * Plain formula: the first element.
                        if matches!(original_cell, Cell::ArrayFormula { .. }) {
                            return match self.fetch_cell(cell_reference) {
                                Some(cell) => self.get_cell_value(cell, cell_reference),
                                None => CalcResult::EmptyCell,
                            };
                        }
                        match a.first().and_then(|row| row.first()) {
                            // Stored as 0, as below.
                            Some(ArrayNode::Empty) => CalcResult::Number(0.0),
                            Some(node) => self.array_node_value(node, cell_reference),
                            None => CalcResult::new_error(
                                Error::VALUE,
                                cell_reference,
                                "Unexpected array result".to_string(),
                            ),
                        }
                    }
                    // Stored as 0 by `set_cells_with_result`; a later read of the cell
                    // must not observe a different value than this first one.
                    CalcResult::EmptyCell | CalcResult::EmptyArg => CalcResult::Number(0.0),
                    _ => result,
                }
            }
            None => self.get_cell_value(cell, cell_reference),
        }
    }

    // Clears what the dynamic formula at `anchor` spills over `size` cells, and returns that size
    // when all of them were its own.
    fn clear_own_spill(
        &mut self,
        anchor: CellReferenceIndex,
        (width, height): (i32, i32),
    ) -> (i32, i32) {
        let mut held = (width, height);
        let worksheet = &mut self.workbook.worksheets[anchor.sheet as usize];
        for r in anchor.row..anchor.row + height {
            for c in anchor.column..anchor.column + width {
                if r == anchor.row && c == anchor.column {
                    continue;
                }
                // Anything else must remain, so it can block the spill.
                let cell = worksheet.sheet_data.get(r, c);
                if cell.and_then(Cell::spill_anchor) == Some((anchor.row, anchor.column)) {
                    self.result_text.replace(|| cell, &Cell::default());
                    let _ = worksheet.cell_clear_contents(r, c);
                } else {
                    held = (1, 1);
                }
            }
        }
        held
    }

    // Whether the cell holds a dynamic formula that is being evaluated.
    fn is_spilling(&self, anchor: CellReferenceIndex) -> bool {
        let key = (anchor.sheet, anchor.row, anchor.column);
        matches!(self.cells.get(&key), Some(CellState::Evaluating))
            && self
                .fetch_cell(anchor)
                .and_then(Cell::dynamic_range)
                .is_some()
    }

    // These two are not inlined, to take no stack in each cell of a long chain.
    #[inline(never)]
    fn note_spills_in_circle(&mut self, needed: (u32, i32, i32)) {
        for key in self.spill_reads.spills_in_circle(needed) {
            let (sheet, row, column) = key;
            let cell = self.fetch_cell(CellReferenceIndex { sheet, row, column });
            if let Some(size) = cell.and_then(Cell::dynamic_range) {
                self.spill_reads.note_circular(key, size);
            }
        }
    }

    #[inline(never)]
    fn result_of_circular_array(&mut self, anchor: CellReferenceIndex) -> CalcResult {
        self.circular_hits += 1;
        if circular_cells_fit(self.circular_cells.len()) {
            self.circular_cells
                .insert((anchor.sheet, anchor.row, anchor.column));
        }
        CalcResult::new_error(
            Error::CIRC,
            anchor,
            "Circular reference detected".to_string(),
        )
    }

    pub(crate) fn get_sheet_index_by_name(&self, name: &str) -> Option<u32> {
        let worksheets = &self.workbook.worksheets;
        for (index, worksheet) in worksheets.iter().enumerate() {
            if worksheet.get_name().to_uppercase() == name.to_uppercase() {
                return Some(index as u32);
            }
        }
        None
    }

    /// Returns a model from an internal binary representation of a workbook
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use ironcalc_base::Model;
    /// # use ironcalc_base::cell::CellValue;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut model = Model::new_empty("model", "en", "UTC", "en")?;
    /// model.set_user_input(0, 1, 1, "Stella!".to_string());
    /// let model2 = Model::from_bytes(&model.to_bytes(), "en")?;
    /// assert_eq!(
    ///     model2.get_cell_value_by_index(0, 1, 1),
    ///     Ok(CellValue::String("Stella!".to_string()))
    /// );
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// See also:
    /// * [Model::to_bytes]
    pub fn from_bytes(s: &[u8], language_id: &'a str) -> Result<Model<'a>, String> {
        let workbook: Workbook =
            bitcode::decode(s).map_err(|e| format!("Error parsing workbook: {e}"))?;
        Model::from_workbook(workbook, language_id)
    }

    /// Returns a model from a Workbook object
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use ironcalc_base::Model;
    /// # use ironcalc_base::cell::CellValue;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut model = Model::new_empty("model", "en", "UTC", "en")?;
    /// model.set_user_input(0, 1, 1, "Stella!".to_string());
    /// let model2 = Model::from_workbook(model.workbook, "en")?;
    /// assert_eq!(
    ///     model2.get_cell_value_by_index(0, 1, 1),
    ///     Ok(CellValue::String("Stella!".to_string()))
    /// );
    /// # Ok(())
    /// # }
    /// ```
    pub fn from_workbook(workbook: Workbook, language_id: &str) -> Result<Model<'_>, String> {
        let budget_bytes = crate::open_budget::production_budget_bytes();
        Model::from_workbook_within(workbook, language_id, budget_bytes)
    }

    /// [Model::from_workbook] within a memory budget of `budget_bytes` instead of the
    /// machine's.
    pub fn from_workbook_within(
        workbook: Workbook,
        language_id: &str,
        budget_bytes: u64,
    ) -> Result<Model<'_>, String> {
        Model::from_workbook_with_open(
            workbook,
            language_id,
            budget_bytes,
            crate::unknown_functions::UnknownFunctionOpen::Freeze,
        )
    }

    pub(crate) fn from_workbook_restored(
        workbook: Workbook,
        language_id: &str,
    ) -> Result<Model<'_>, String> {
        let budget_bytes = crate::open_budget::production_budget_bytes();
        Model::from_workbook_with_open(
            workbook,
            language_id,
            budget_bytes,
            crate::unknown_functions::UnknownFunctionOpen::Preserve,
        )
    }

    fn from_workbook_with_open(
        mut workbook: Workbook,
        language_id: &str,
        budget_bytes: u64,
        open: crate::unknown_functions::UnknownFunctionOpen,
    ) -> Result<Model<'_>, String> {
        // Parsing every formula past this point can hang the machine on a file
        // bigger than its budget; the estimate above refuses first.
        let open_allowance = OpenAllowance::checked(&workbook, budget_bytes)?;
        // A workbook decoded from bytes has not been through the xlsx import's checks.
        if let Some(sheet) = workbook
            .worksheets
            .iter()
            .find(|sheet| sheet.auto_filter.as_ref().is_some_and(|f| !f.is_valid()))
        {
            return Err(format!(
                "Error parsing workbook: the AutoFilter of sheet '{}' lies outside it",
                sheet.name
            ));
        }
        for worksheet in &mut workbook.worksheets {
            worksheet.sort_row_entries();
        }
        let parsed_formulas = Vec::new();
        let worksheets = &workbook.worksheets;

        let worksheet_names = worksheets.iter().map(|s| s.get_name()).collect();

        let defined_names = workbook.get_defined_names_with_scope();
        // add all tables
        // let mut tables = Vec::new();
        // for worksheet in worksheets {
        //     let mut tables_in_sheet = HashMap::new();
        //     for table in &worksheet.tables {
        //         tables_in_sheet.insert(table.name.clone(), table.clone());
        //     }
        //     tables.push(tables_in_sheet);
        // }

        let cells = CellHashMap::default();
        let locale =
            get_locale(&workbook.settings.locale).map_err(|_| "Invalid locale".to_string())?;
        let tz = Tz::parse(&workbook.settings.tz)?;

        let language = match get_language(language_id) {
            Ok(lang) => lang,
            Err(_) => return Err("Invalid language".to_string()),
        };
        let parser = Parser::new(
            worksheet_names,
            defined_names,
            workbook.tables.clone(),
            locale,
            language,
        );
        let mut shared_strings = HashMap::new();
        for (index, s) in workbook.shared_strings.iter().enumerate() {
            shared_strings.insert(s.to_string(), index);
        }

        let mut model = Model {
            workbook,
            parsed_formulas,
            shared_strings,
            parsed_defined_names: HashMap::new(),
            parser,
            cells,
            settled: false,
            language,
            locale,
            tz,
            view_id: 0,
            variable_stack: HashMap::new(),
            variable_cells: HashMap::new(),
            noted_cell: None,
            last_variable_id: 0,
            lambdas: HashMap::new(),
            last_lambda_id: 0,
            lambda_use: LambdaUse::default(),
            spill_cells: Vec::new(),
            late_spills: Vec::new(),
            spill_reads: SpillReads::default(),
            name_cuts: NameCuts::default(),
            name_use: NameUse::default(),
            name_order: Vec::new(),
            cf_runs: Vec::new(),
            cf_sink: Vec::new(),
            dependencies: None,
            circular_hits: 0,
            circular_arrays: HashMap::new(),
            circular_cells: HashSet::new(),
            opened_values: matches!(open, crate::unknown_functions::UnknownFunctionOpen::Freeze)
                .then(Box::default),
            keeps_circles: false,
            history_keeps_circles: false,
            last_recalculation: Recalculation::Full,
            criteria_ranges: CriteriaRanges::new(),
            lookup_indexes: LookupIndexes::new(),
            range_totals: RangeTotals::new(),
            criteria_deltas: 0,
            full_evaluations: 0,
            formula_evaluations: 0,
            conditional_formatting_evaluations: 0,
            evaluation_milliseconds: get_milliseconds_since_epoch(),
            open_allowance: Some(open_allowance),
            result_text: ResultText::Unbounded,
            unknown_functions: Vec::new(),
            keeps_file_values: false,
            table_moves: None,
        };

        model.parse_formulas();
        model.parse_defined_names();
        model.apply_unknown_function_cells(open);
        model.evaluate_conditional_formatting();

        Ok(model)
    }

    /// Unknown function names whose cached values were kept when the workbook was opened,
    /// deduplicated, uppercase, and sorted.
    pub fn unknown_functions(&self) -> &[String] {
        &self.unknown_functions
    }

    /// Parses a reference like "Sheet1!B4" into {0, 2, 4}
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use ironcalc_base::Model;
    /// # use ironcalc_base::expressions::types::CellReferenceIndex;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut model = Model::new_empty("model", "en", "UTC", "en")?;
    /// model.set_user_input(0, 1, 1, "Stella!".to_string());
    /// let reference = model.parse_reference("Sheet1!D40");
    /// assert_eq!(reference, Some(CellReferenceIndex {sheet: 0, row: 40, column: 4}));
    /// # Ok(())
    /// # }
    /// ```
    pub fn parse_reference(&self, s: &str) -> Option<CellReferenceIndex> {
        // A sheet name can hold a '!', a cell cannot.
        let (sheet_name, cell) = s.rsplit_once('!')?;
        let row_start = cell.find(|c: char| !c.is_ascii_alphabetic())?;
        let (column, row) = cell.split_at(row_start);
        let sheet = self.get_sheet_index_by_name(sheet_name)?;
        let row = match row.parse::<i32>() {
            Ok(r) => r,
            Err(_) => return None,
        };
        if !(1..=constants::LAST_ROW).contains(&row) {
            return None;
        }

        let column = match utils::column_to_number(column) {
            Ok(column) => {
                if is_valid_column_number(column) {
                    column
                } else {
                    return None;
                }
            }
            Err(_) => return None,
        };

        Some(CellReferenceIndex { sheet, row, column })
    }

    /// Moves the formula `value` from `source` (in `area`) to `target`.
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use ironcalc_base::Model;
    /// # use ironcalc_base::expressions::types::{Area, CellReferenceIndex};
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut model = Model::new_empty("model", "en", "UTC", "en")?;
    /// let source = CellReferenceIndex { sheet: 0, row: 3, column: 1};
    /// let target = CellReferenceIndex { sheet: 0, row: 50, column: 1};
    /// let area = Area { sheet: 0, row: 1, column: 1, width: 5, height: 4};
    /// let result = model.move_cell_value_to_area("=B1", &source, &target, &area)?;
    /// assert_eq!(&result, "=B48");
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// See also:
    /// * [Model::extend_to()]
    /// * [Model::extend_copied_value()]
    pub fn move_cell_value_to_area(
        &mut self,
        value: &str,
        source: &CellReferenceIndex,
        target: &CellReferenceIndex,
        area: &Area,
    ) -> Result<String, String> {
        let source_sheet_name = self
            .workbook
            .worksheet(source.sheet)
            .map_err(|e| format!("Could not find source worksheet: {e}"))?
            .get_name();
        if source.sheet != area.sheet {
            return Err("Source and area are in different sheets".to_string());
        }
        if source.row < area.row || source.row >= area.row + area.height {
            return Err("Source is outside the area".to_string());
        }
        if source.column < area.column || source.column >= area.column + area.width {
            return Err("Source is outside the area".to_string());
        }
        let target_sheet_name = self
            .workbook
            .worksheet(target.sheet)
            .map_err(|e| format!("Could not find target worksheet: {e}"))?
            .get_name();
        if let Some(formula) = self.formula_without_prefix(value) {
            let cell_reference = CellReferenceRC {
                sheet: source_sheet_name.to_owned(),
                row: source.row,
                column: source.column,
            };
            let formula_str = move_formula(
                &self.parser.parse(formula, &cell_reference),
                &MoveContext {
                    source_sheet_name: &source_sheet_name,
                    row: source.row,
                    column: source.column,
                    formula_moves: true,
                    area,
                    target_sheet: target.sheet,
                    target_sheet_name: &target_sheet_name,
                    row_delta: target.row - source.row,
                    column_delta: target.column - source.column,
                },
                self.locale,
                self.language,
            );
            Ok(format!("={formula_str}"))
        } else {
            Ok(value.to_string())
        }
    }

    /// 'Extends' the value from cell (`sheet`, `row`, `column`) to (`target_row`, `target_column`) in the same sheet
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use ironcalc_base::Model;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut model = Model::new_empty("model", "en", "UTC", "en")?;
    /// let (sheet, row, column) = (0, 1, 1);
    /// model.set_user_input(sheet, row, column, "=B1*D4".to_string());
    /// let (target_row, target_column) = (30, 1);
    /// let result = model.extend_to(sheet, row, column, target_row, target_column)?;
    /// assert_eq!(&result, "=B30*D33");
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// See also:
    /// * [Model::extend_copied_value()]
    /// * [Model::move_cell_value_to_area()]
    pub fn extend_to(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
        target_row: i32,
        target_column: i32,
    ) -> Result<String, String> {
        let cell = self.workbook.worksheet(sheet)?.cell(row, column);
        let result = match cell {
            Some(cell) => match cell.get_formula() {
                None => {
                    let text = cell.get_localized_text(
                        &self.workbook.shared_strings,
                        self.locale,
                        self.language,
                    );
                    // The result is typed into the target, so "00123" or "=1+1" needs a leading
                    // `'`, except under an `@` target, which keeps any leading `'` verbatim.
                    let target_is_text = self
                        .get_cell_style_index(sheet, target_row, target_column)
                        .is_ok_and(|style| self.workbook.styles.style_is_text_format(style));
                    let quoted = !target_is_text
                        && matches!(cell, Cell::SharedString { .. })
                        && (self.workbook.styles.style_is_quote_prefix(cell.get_style())
                            || self.text_would_retype(&text));
                    if quoted {
                        format!("'{text}")
                    } else {
                        text
                    }
                }
                Some(i) => {
                    let (formula, _static_result) =
                        &self.parsed_formulas[sheet as usize][i as usize];
                    let cell_ref = CellReferenceRC {
                        sheet: self.workbook.worksheets[sheet as usize].get_name(),
                        row: target_row,
                        column: target_column,
                    };
                    format!(
                        "={}",
                        to_localized_string(formula, &cell_ref, self.locale, self.language)
                    )
                }
            },
            None => "".to_string(),
        };
        Ok(result)
    }

    /// 'Extends' the formula `value` from `source` to `target`
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use ironcalc_base::Model;
    /// # use ironcalc_base::expressions::types::CellReferenceIndex;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut model = Model::new_empty("model", "en", "UTC", "en")?;
    /// let source = CellReferenceIndex {sheet: 0, row: 1, column: 1};
    /// let target = CellReferenceIndex {sheet: 0, row: 30, column: 1};
    /// let result = model.extend_copied_value("=B1*D4", &source, &target)?;
    /// assert_eq!(&result, "=B30*D33");
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// See also:
    /// * [Model::extend_to()]
    /// * [Model::move_cell_value_to_area()]
    pub fn extend_copied_value(
        &mut self,
        value: &str,
        source: &CellReferenceIndex,
        target: &CellReferenceIndex,
    ) -> Result<String, String> {
        let source_sheet_name = match self.workbook.worksheets.get(source.sheet as usize) {
            Some(ws) => ws.get_name(),
            None => {
                return Err("Invalid worksheet index".to_owned());
            }
        };
        let target_sheet_name = match self.workbook.worksheets.get(target.sheet as usize) {
            Some(ws) => ws.get_name(),
            None => {
                return Err("Invalid worksheet index".to_owned());
            }
        };

        if let Some(formula_str) = self.formula_without_prefix(value) {
            let cell_reference = CellReferenceRC {
                sheet: source_sheet_name.to_string(),
                row: source.row,
                column: source.column,
            };
            let formula = &self.parser.parse(formula_str, &cell_reference);
            let cell_reference = CellReferenceRC {
                sheet: target_sheet_name,
                row: target.row,
                column: target.column,
            };
            return Ok(format!(
                "={}",
                to_localized_string(formula, &cell_reference, self.locale, self.language)
            ));
        }
        Ok(value.to_string())
    }

    /// Returns the formula in (`sheet`, `row`, `column`) if any
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use ironcalc_base::Model;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut model = Model::new_empty("model", "en", "UTC", "en")?;
    /// let (sheet, row, column) = (0, 1, 1);
    /// model.set_user_input(sheet, row, column, "=SIN(B1*C3)+1".to_string());
    /// model.evaluate();
    /// let result = model.get_cell_formula(sheet, row, column)?;
    /// assert_eq!(result, Some("=SIN(B1*C3)+1".to_string()));
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// See also:
    /// * [Model::get_localized_cell_content()]
    pub fn get_cell_formula(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Result<Option<String>, String> {
        let worksheet = self.workbook.worksheet(sheet)?;
        match worksheet.cell(row, column) {
            Some(cell) => match cell.get_formula() {
                Some(formula_index) => {
                    let (formula, _static_result) = &self
                        .parsed_formulas
                        .get(sheet as usize)
                        .ok_or("missing sheet")?
                        .get(formula_index as usize)
                        .ok_or("missing formula")?;
                    let cell_ref = CellReferenceRC {
                        sheet: worksheet.get_name(),
                        row,
                        column,
                    };
                    Ok(Some(format!(
                        "={}",
                        to_localized_string(formula, &cell_ref, self.locale, self.language)
                    )))
                }
                None => Ok(None),
            },
            None => Ok(None),
        }
    }

    /// Returns the text for the formula in (`sheet`, `row`, `column`) in English if any
    ///
    /// See also:
    /// * [Model::get_localized_cell_content()]
    pub(crate) fn get_english_cell_formula(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Result<Option<String>, String> {
        let worksheet = self.workbook.worksheet(sheet)?;
        match worksheet.cell(row, column) {
            Some(cell) => match cell.get_formula() {
                Some(formula_index) => {
                    let (formula, _static_result) = &self
                        .parsed_formulas
                        .get(sheet as usize)
                        .ok_or("missing sheet")?
                        .get(formula_index as usize)
                        .ok_or("missing formula")?;
                    let cell_ref = CellReferenceRC {
                        sheet: worksheet.get_name(),
                        row,
                        column,
                    };
                    let language_en = get_default_language();
                    Ok(Some(format!(
                        "={}",
                        to_localized_string(formula, &cell_ref, self.locale, language_en)
                    )))
                }
                None => Ok(None),
            },
            None => Ok(None),
        }
    }

    /// Updates the value of a cell with some text
    /// It does not change the style unless needs to add "quoting"
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use ironcalc_base::Model;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut model = Model::new_empty("model", "en", "UTC", "en")?;
    /// let (sheet, row, column) = (0, 1, 1);
    /// model.set_user_input(sheet, row, column, "Hello!".to_string())?;
    /// assert_eq!(model.get_localized_cell_content(sheet, row, column)?, "Hello!".to_string());
    ///
    /// model.update_cell_with_text(sheet, row, column, "Goodbye!")?;
    /// assert_eq!(model.get_localized_cell_content(sheet, row, column)?, "Goodbye!".to_string());
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// See also:
    /// * [Model::set_user_input()]
    /// * [Model::update_cell_with_number()]
    /// * [Model::update_cell_with_bool()]
    /// * [Model::update_cell_with_formula()]
    pub fn update_cell_with_text(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        value: &str,
    ) -> Result<(), String> {
        let style_index = self.get_cell_style_index(sheet, row, column)?;
        let new_style_index;
        if common::value_needs_quoting(value, self.language) {
            new_style_index = self
                .workbook
                .styles
                .get_style_with_quote_prefix(style_index)?;
        } else if self.workbook.styles.style_is_quote_prefix(style_index) {
            new_style_index = self
                .workbook
                .styles
                .get_style_without_quote_prefix(style_index)?;
        } else {
            new_style_index = style_index;
        }

        self.set_cell_with_string(sheet, row, column, value, new_style_index)
    }

    /// Updates the value of a cell with a boolean value
    /// It does not change the style
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use ironcalc_base::Model;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut model = Model::new_empty("model", "en", "UTC", "en")?;
    /// let (sheet, row, column) = (0, 1, 1);
    /// model.set_user_input(sheet, row, column, "TRUE".to_string())?;
    /// assert_eq!(model.get_localized_cell_content(sheet, row, column)?, "TRUE".to_string());
    ///
    /// model.update_cell_with_bool(sheet, row, column, false)?;
    /// assert_eq!(model.get_localized_cell_content(sheet, row, column)?, "FALSE".to_string());
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// See also:
    /// * [Model::set_user_input()]
    /// * [Model::update_cell_with_number()]
    /// * [Model::update_cell_with_text()]
    /// * [Model::update_cell_with_formula()]
    pub fn update_cell_with_bool(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        value: bool,
    ) -> Result<(), String> {
        let style_index = self.get_cell_style_index(sheet, row, column)?;
        let new_style_index = if self.workbook.styles.style_is_quote_prefix(style_index) {
            self.workbook
                .styles
                .get_style_without_quote_prefix(style_index)?
        } else {
            style_index
        };
        self.set_cell_with_boolean(sheet, row, column, value, new_style_index)
    }

    /// Updates the value of a cell with a number
    /// It does not change the style
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use ironcalc_base::Model;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut model = Model::new_empty("model", "en", "UTC", "en")?;
    /// let (sheet, row, column) = (0, 1, 1);
    /// model.set_user_input(sheet, row, column, "42".to_string())?;
    /// assert_eq!(model.get_localized_cell_content(sheet, row, column)?, "42".to_string());
    ///
    /// model.update_cell_with_number(sheet, row, column, 23.0)?;
    /// assert_eq!(model.get_localized_cell_content(sheet, row, column)?, "23".to_string());
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// See also:
    /// * [Model::set_user_input()]
    /// * [Model::update_cell_with_text()]
    /// * [Model::update_cell_with_bool()]
    /// * [Model::update_cell_with_formula()]
    pub fn update_cell_with_number(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        value: f64,
    ) -> Result<(), String> {
        let style_index = self.get_cell_style_index(sheet, row, column)?;
        let new_style_index = if self.workbook.styles.style_is_quote_prefix(style_index) {
            self.workbook
                .styles
                .get_style_without_quote_prefix(style_index)?
        } else {
            style_index
        };
        self.set_cell_with_number(sheet, row, column, value, new_style_index)
    }

    /// Updates the formula of given cell
    /// It does not change the style unless needs to add "quoting"
    /// Expects the formula to start with "="
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use ironcalc_base::Model;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut model = Model::new_empty("model", "en", "UTC", "en")?;
    /// let (sheet, row, column) = (0, 1, 1);
    /// model.set_user_input(sheet, row, column, "=A2*2".to_string())?;
    /// model.evaluate();
    /// assert_eq!(model.get_localized_cell_content(sheet, row, column)?, "=A2*2".to_string());
    ///
    /// model.update_cell_with_formula(sheet, row, column, "=A3*2".to_string())?;
    /// model.evaluate();
    /// assert_eq!(model.get_localized_cell_content(sheet, row, column)?, "=A3*2".to_string());
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// See also:
    /// * [Model::set_user_input()]
    /// * [Model::update_cell_with_number()]
    /// * [Model::update_cell_with_bool()]
    /// * [Model::update_cell_with_text()]
    pub fn update_cell_with_formula(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        formula: String,
    ) -> Result<(), String> {
        let mut style_index = self.get_cell_style_index(sheet, row, column)?;
        if self.workbook.styles.style_is_quote_prefix(style_index) {
            style_index = self
                .workbook
                .styles
                .get_style_without_quote_prefix(style_index)?;
        }

        if let Some(new_formula) = self.formula_without_prefix(&formula) {
            self.set_cell_with_formula(sheet, row, column, new_formula, style_index, None)?;
            Ok(())
        } else {
            Err(format!("\"{formula}\" is not a valid formula"))
        }
    }

    // If we are writing in (sheet, row, column). If it is:
    // - A single cell => do nothing
    // - Part of an array formula => we bail
    // - Anchor of an array formula => we delete the formula and we clear the spill
    // - Part of a dynamic array formula => we delete the formula and we clear the spill
    // - Anchor of a dynamic array formula
    //     => we clear the spill and we set an unevaluated dynamic formula.
    pub(crate) fn prepare_cell_for_user_input(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Result<(), String> {
        match self.get_cell_structure(sheet, row, column)? {
            CellStructure::SingleCell => {
                // noop
            }
            CellStructure::ArrayFormula { range } => {
                // We cannot write in a cell that is part of an array formula
                let (width, height) = range;
                if width > 1 || height > 1 {
                    return Err(
                        "Cannot write in a cell that is part of an array formula".to_string()
                    );
                }
            }
            CellStructure::DynamicFormula { range } => {
                // clear the spill of the dynamic formula
                let ws = self.workbook.worksheet_mut(sheet)?;
                ws.clear_spill_of((row, column), range);
                // We ignore errors here
                let _ = ws.cell_clear_contents(row, column);
            }
            CellStructure::SpillArray { .. } => {
                return Err("Cannot write in a cell that is part of an array formula".to_string());
            }
            CellStructure::SpillDynamic { anchor, .. }
                if self.is_cached_anchor(sheet, anchor.0, anchor.1)? =>
            {
                // A cached array cannot spill again, so it stays whole, like a CSE array.
                return Err("Cannot write in a cell that is part of an array formula".to_string());
            }
            CellStructure::SpillDynamic { anchor, range } => {
                // It is part of a dynamic array formula, but it is not the anchor.
                // We can write in it but we need to clear the spill and reset the anchor
                // to an unevaluated dynamic formula so it will re-spill on next evaluate().
                let (anchor_row, anchor_column) = anchor;
                let ws = self.workbook.worksheet_mut(sheet)?;
                // Extract formula index and style from the anchor before mutating
                let (formula_index, anchor_style) = {
                    let anchor_cell = ws
                        .cell(anchor_row, anchor_column)
                        .ok_or_else(|| "Dynamic formula anchor not found".to_string())?;
                    let fi = anchor_cell
                        .get_formula()
                        .ok_or_else(|| "Dynamic formula anchor has no formula".to_string())?;
                    let s = anchor_cell.get_style();
                    (fi, s)
                };
                ws.set_cell_with_dynamic_formula(
                    anchor_row,
                    anchor_column,
                    formula_index,
                    anchor_style,
                    1,
                    1,
                )?;
                ws.clear_spill_of(anchor, range);
            }
        };
        Ok(())
    }

    /// Sets a cell parametrized by (`sheet`, `row`, `column`) with `value`.
    ///
    /// This mimics a user entering a value on a cell.
    ///
    /// If you enter a currency `$100` it will set as a number and update the style
    ///  Note that for currencies/percentage there is only one possible style
    ///  The value is always a string, so we need to try to cast it into numbers/booleans/errors
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use ironcalc_base::Model;
    /// # use ironcalc_base::cell::CellValue;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut model = Model::new_empty("model", "en", "UTC", "en")?;
    /// model.set_user_input(0, 1, 1, "100$".to_string());
    /// model.set_user_input(0, 2, 1, "125$".to_string());
    /// model.set_user_input(0, 3, 1, "-10$".to_string());
    /// model.set_user_input(0, 1, 2, "=SUM(A:A)".to_string());
    /// model.evaluate();
    /// assert_eq!(model.get_cell_value_by_index(0, 1, 2), Ok(CellValue::Number(215.0)));
    /// assert_eq!(model.get_formatted_cell_value(0, 1, 2), Ok("215$".to_string()));
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// See also:
    /// * [Model::update_cell_with_formula()]
    /// * [Model::update_cell_with_number()]
    /// * [Model::update_cell_with_bool()]
    /// * [Model::update_cell_with_text()]
    pub fn set_user_input(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        value: String,
    ) -> Result<(), String> {
        self.set_user_input_knowing(sheet, row, column, value, None)
    }

    // `set_user_input` for a caller entering many formulas.
    pub(crate) fn set_user_input_knowing(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        value: String,
        known: Option<&mut KnownFormulas>,
    ) -> Result<(), String> {
        // first we make sure we can write in the cell and clear the spills.
        self.prepare_cell_for_user_input(sheet, row, column)?;
        if value.is_empty() {
            // If the value is empty we just clear the cell
            let ws = self.workbook.worksheet_mut(sheet)?;
            ws.cell_clear_contents(row, column)?;
            return Ok(());
        }

        let style_index = self.get_cell_style_index(sheet, row, column)?;
        if self.workbook.styles.style_is_text_format(style_index) {
            let new_style_index = if self.workbook.styles.style_is_quote_prefix(style_index) {
                self.workbook
                    .styles
                    .get_style_without_quote_prefix(style_index)?
            } else {
                style_index
            };
            self.set_cell_with_string(sheet, row, column, &value, new_style_index)?;
            return Ok(());
        }
        // If value starts with "'" then we force the style to be quote_prefix
        if let Some(new_value) = value.strip_prefix('\'') {
            let new_style = self
                .workbook
                .styles
                .get_style_with_quote_prefix(style_index)?;
            self.set_cell_with_string(sheet, row, column, new_value, new_style)?;
        } else {
            let mut new_style_index = style_index;
            if self.workbook.styles.style_is_quote_prefix(style_index) {
                new_style_index = self
                    .workbook
                    .styles
                    .get_style_without_quote_prefix(style_index)?;
            }
            if let Some(formula) = self.formula_without_prefix(&value) {
                let formula_index = self.set_cell_with_formula(
                    sheet,
                    row,
                    column,
                    formula,
                    new_style_index,
                    known,
                )?;
                self.apply_formula_units(
                    sheet,
                    row,
                    column,
                    formula_index,
                    new_style_index,
                    &mut UnitsStyles::new(),
                )?;
            } else {
                //  We try to parse as number
                let (currencies, currencies_len) = self.currencies();
                if let Ok((v, number_format)) = parse_formatted_number(
                    &value,
                    &currencies[..currencies_len],
                    self.locale,
                    self.workbook.settings.date_system,
                ) {
                    if let Some(num_fmt) = number_format {
                        // Should not apply the format in the following cases:
                        // - we assign a date to already date-formatted cell
                        // - we assign a percentage to already percentage-formatted cell
                        let cell_num_fmt = self.workbook.styles.get_style(new_style_index)?.num_fmt;
                        let same_kind = (is_likely_date_number_format(&cell_num_fmt)
                            && is_likely_date_number_format(&num_fmt))
                            || (is_likely_percent_number_format(&cell_num_fmt)
                                && is_likely_percent_number_format(&num_fmt));
                        if !same_kind {
                            new_style_index = self
                                .workbook
                                .styles
                                .get_style_with_format(new_style_index, &num_fmt)?;
                        }
                    }
                    let worksheet = self.workbook.worksheet_mut(sheet)?;
                    worksheet.set_cell_with_number(row, column, v, new_style_index)?;
                    return Ok(());
                }
                // We try to parse as boolean
                if let Ok(v) = value.to_lowercase().parse::<bool>() {
                    let worksheet = self.workbook.worksheet_mut(sheet)?;
                    worksheet.set_cell_with_boolean(row, column, v, new_style_index)?;
                    return Ok(());
                }
                // Check is it is error value
                let upper = value.to_uppercase();
                let worksheet = self.workbook.worksheet_mut(sheet)?;
                match get_error_by_name(&upper, self.language) {
                    Some(error) => {
                        worksheet.set_cell_with_error(row, column, error, new_style_index)?;
                    }
                    None => {
                        self.set_cell_with_string(sheet, row, column, &value, new_style_index)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn currencies(&self) -> ([&str; 3], usize) {
        let currency = self.locale.currency.symbol.as_str();
        if currency == "$" || currency == "€" {
            (["$", "€", ""], 2)
        } else {
            (["$", "€", currency], 3)
        }
    }

    /// What `set_user_input` needs for a cell to hold exactly `text`: a leading `'` when it
    /// would be stored as something else, and none under `@`, which keeps it verbatim.
    pub fn input_for_text(&self, sheet: u32, row: i32, column: i32, text: &str) -> String {
        let is_text_format = self
            .get_cell_style_index(sheet, row, column)
            .is_ok_and(|style| self.workbook.styles.style_is_text_format(style));
        if !is_text_format && self.text_would_retype(text) {
            format!("'{text}")
        } else {
            text.to_string()
        }
    }

    // Whether `set_user_input` would store `value` as something other than that exact string.
    pub(crate) fn text_would_retype(&self, value: &str) -> bool {
        if value.is_empty() {
            return false;
        }
        if value.starts_with('\'')
            || self.formula_without_prefix(value).is_some()
            || value.eq_ignore_ascii_case("true")
            || value.eq_ignore_ascii_case("false")
            || (value.starts_with('#')
                && get_error_by_name(&value.to_uppercase(), self.language).is_some())
        {
            return true;
        }
        self.entered_number(value).is_some()
    }

    /// The number `value` is stored as when it is entered in a cell that is not formatted as
    /// text, with the number format it brings, or `None` when it is stored as something else.
    pub fn entered_number(&self, value: &str) -> Option<(f64, Option<String>)> {
        let (currencies, len) = self.currencies();
        parse_formatted_number(
            value,
            &currencies[..len],
            self.locale,
            self.workbook.settings.date_system,
        )
        .ok()
    }

    // The number format a formula inherits from the cells it reads.
    fn apply_formula_units(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        formula_index: i32,
        style_index: i32,
        styles: &mut UnitsStyles,
    ) -> Result<(), String> {
        let cell = CellReferenceIndex { sheet, row, column };
        let new_style_index = self.style_with_units(&cell, formula_index, style_index, styles)?;
        if new_style_index != style_index {
            self.workbook
                .worksheet_mut(sheet)?
                .set_cell_style(row, column, new_style_index)?;
        }
        Ok(())
    }

    // `style_index` with the number format the formula inherits from the cells it reads.
    fn style_with_units(
        &mut self,
        cell: &CellReferenceIndex,
        formula_index: i32,
        style_index: i32,
        styles: &mut UnitsStyles,
    ) -> Result<i32, String> {
        let (parsed_formula, _static_result) =
            &self.parsed_formulas[cell.sheet as usize][formula_index as usize];
        let Some(units) = self.compute_node_units(parsed_formula, cell) else {
            return Ok(style_index);
        };
        let key = (style_index, units.get_num_fmt());
        if let Some(index) = styles.get(&key) {
            return Ok(*index);
        }
        let with_format = self
            .workbook
            .styles
            .get_style_with_format(style_index, &key.1)?;
        let style = self.workbook.styles.get_style(with_format)?;
        let index = self.workbook.styles.get_style_index_or_create(&style);
        styles.insert(key, index);
        Ok(index)
    }

    /// The style a cell with the style `style_index` gets when the formula is written in it.
    pub(crate) fn style_with_formula(
        &mut self,
        cell: &CellReferenceIndex,
        formula_index: i32,
        mut style_index: i32,
        styles: &mut UnitsStyles,
    ) -> Result<i32, String> {
        if self.workbook.styles.style_is_quote_prefix(style_index) {
            style_index = self
                .workbook
                .styles
                .get_style_without_quote_prefix(style_index)?;
        }
        self.style_with_units(cell, formula_index, style_index, styles)
    }

    // `set_user_input` for a formula that gives one value and is already stored, so no text is
    // parsed.
    pub(crate) fn set_user_formula_index(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        formula: StoredFormula,
        styles: &mut UnitsStyles,
    ) -> Result<(), String> {
        self.prepare_cell_for_user_input(sheet, row, column)?;
        let mut style_index = self.get_cell_style_index(sheet, row, column)?;
        if self.workbook.styles.style_is_quote_prefix(style_index) {
            style_index = self
                .workbook
                .styles
                .get_style_without_quote_prefix(style_index)?;
        }
        let StoredFormula { index, is_dynamic } = formula;
        let worksheet = self.workbook.worksheet_mut(sheet)?;
        if is_dynamic {
            worksheet.set_cell_with_dynamic_formula(row, column, index, style_index, 1, 1)?;
        } else {
            worksheet.set_cell_with_formula(row, column, index, style_index)?;
        }
        self.apply_formula_units(sheet, row, column, index, style_index, styles)
    }

    /// Sets an array formula in an area (CSE formula)
    pub fn set_user_array_formula(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        width: i32,
        height: i32,
        value: &str,
    ) -> Result<(), String> {
        let area = Area {
            sheet,
            row,
            column,
            width,
            height,
        };
        self.set_user_array_formula_knowing(&area, value, None)
    }

    // `set_user_array_formula` for a caller entering many formulas.
    pub(crate) fn set_user_array_formula_knowing(
        &mut self,
        area: &Area,
        value: &str,
        known: Option<&mut KnownFormulas>,
    ) -> Result<(), String> {
        let Area {
            sheet,
            row,
            column,
            width,
            height,
        } = *area;
        self.prepare_cell_for_user_input(sheet, row, column)?;
        // If value starts with "'" then we force the style to be quote_prefix
        let style_index = self.get_cell_style_index(sheet, row, column)?;
        if value.strip_prefix('\'').is_none() {
            let mut new_style_index = style_index;
            if self.workbook.styles.style_is_quote_prefix(style_index) {
                new_style_index = self
                    .workbook
                    .styles
                    .get_style_without_quote_prefix(style_index)?;
            }
            if let Some(formula) = value.strip_prefix('=') {
                // It is a formula, we mark it as an array formulas and fill the "spills" with placeholders
                let formula_index = self.set_cell_with_array_formula(
                    sheet,
                    row,
                    column,
                    formula,
                    new_style_index,
                    width,
                    height,
                    known,
                )?;

                // Update the style if needed
                let cell = CellReferenceIndex { sheet, row, column };
                let (parsed_formula, _static_result) =
                    &self.parsed_formulas[sheet as usize][formula_index as usize];

                if let Some(units) = self.compute_node_units(parsed_formula, &cell) {
                    let new_style_index = self
                        .workbook
                        .styles
                        .get_style_with_format(new_style_index, &units.get_num_fmt())?;
                    let style = self.workbook.styles.get_style(new_style_index)?;
                    self.set_cell_style(sheet, row, column, &style)?;
                }
                // Cells of the array from the start, so a formula evaluated before it that reads
                // one evaluates the array first.
                for r in row..row + height {
                    for c in column..column + width {
                        if r == row && c == column {
                            continue;
                        }
                        let mut new_style_index_spill = self.get_cell_style_index(sheet, r, c)?;
                        if self
                            .workbook
                            .styles
                            .style_is_quote_prefix(new_style_index_spill)
                        {
                            new_style_index_spill = self
                                .workbook
                                .styles
                                .get_style_without_quote_prefix(new_style_index_spill)?;
                        }

                        let placeholder = Cell::new_spill_cell(
                            new_style_index_spill,
                            (row, column),
                            SpillValue::Number(0.0),
                        );
                        self.workbook
                            .worksheet_mut(sheet)?
                            .update_cell(r, c, placeholder)?;
                    }
                }
                return Ok(());
            }
        }
        // just use set user input on every cell
        for r in row..row + height {
            for c in column..column + width {
                self.set_user_input(sheet, r, c, value.to_string())?;
            }
        }

        Ok(())
    }

    pub(crate) fn get_cell_structure(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Result<CellStructure, String> {
        let worksheet = self.workbook.worksheet(sheet)?;
        worksheet.get_cell_structure(row, column)
    }

    fn set_cell_with_formula(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        formula: &str,
        style: i32,
        known: Option<&mut KnownFormulas>,
    ) -> Result<i32, String> {
        let (formula_index, is_dynamic) =
            self.store_formula_in(sheet, row, column, formula, known)?;
        let worksheet = self.workbook.worksheet_mut(sheet)?;
        if is_dynamic {
            worksheet.set_cell_with_dynamic_formula(row, column, formula_index, style, 1, 1)?;
        } else {
            worksheet.set_cell_with_formula(row, column, formula_index, style)?;
        }
        Ok(formula_index)
    }

    /// Parses `formula` as written in (`sheet`, `row`, `column`) and adds it to the sheet's
    /// shared formulas unless it is there already. Returns its index and whether a cell where it
    /// is typed holds it as a dynamic array.
    pub(crate) fn store_formula(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        formula: &str,
    ) -> Result<(i32, bool), String> {
        let (parsed_formula, static_result, s) =
            self.parse_stored_formula(sheet, row, column, formula)?;
        let is_dynamic = is_dynamic_when_typed(&parsed_formula, &static_result);
        let found = self
            .workbook
            .worksheet(sheet)?
            .shared_formulas
            .iter()
            .position(|x| {
                #[cfg(test)]
                FORMULAS_READ.with(|read| read.set(read.get() + 1));
                x == &s
            });
        let formula_index = match found {
            Some(index) => index as i32,
            None => self.push_shared_formula(sheet, s, parsed_formula, static_result)?,
        };
        Ok((formula_index, is_dynamic))
    }

    // `store_formula`, looking among `known` when the caller keeps it.
    pub(crate) fn store_formula_in(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        formula: &str,
        known: Option<&mut KnownFormulas>,
    ) -> Result<(i32, bool), String> {
        let Some(KnownFormulas { last, by_text }) = known else {
            return self.store_formula(sheet, row, column, formula);
        };
        let stored = self.store_formula_known(sheet, row, column, formula, *last, by_text)?;
        *last = Some(stored);
        Ok((stored.index, stored.is_dynamic))
    }

    /// As [Model::store_formula], for a caller storing many formulas: `hint`, one it got here
    /// before, is checked first, then `known`, the sheet's shared formulas by text, which is
    /// built on first use and kept by the caller, instead of scanning them all each time.
    pub(crate) fn store_formula_known(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        formula: &str,
        hint: Option<StoredFormula>,
        known: &mut Option<HashMap<String, i32>>,
    ) -> Result<StoredFormula, String> {
        let (parsed_formula, static_result, s) =
            self.parse_stored_formula(sheet, row, column, formula)?;
        let shared_formulas = &self.workbook.worksheet(sheet)?.shared_formulas;
        let at_hint = hint.and_then(|hint| shared_formulas.get(usize::try_from(hint.index).ok()?))
            == Some(&s);
        if let Some(hint) = hint.filter(|_| at_hint) {
            return Ok(hint);
        }
        let is_dynamic = is_dynamic_when_typed(&parsed_formula, &static_result);
        let known = known.get_or_insert_with(|| {
            #[cfg(test)]
            FORMULAS_READ.with(|read| read.set(read.get() + shared_formulas.len()));
            let mut known = HashMap::with_capacity(shared_formulas.len());
            for (index, text) in (0..).zip(shared_formulas) {
                known.entry(text.clone()).or_insert(index);
            }
            known
        });
        let index = match known.get(&s) {
            Some(index) => *index,
            None => {
                let index =
                    self.push_shared_formula(sheet, s.clone(), parsed_formula, static_result)?;
                known.insert(s, index);
                index
            }
        };
        Ok(StoredFormula { index, is_dynamic })
    }

    // `formula` parsed as written in (`sheet`, `row`, `column`), its static analysis and its
    // shared formula text.
    fn parse_stored_formula(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        formula: &str,
    ) -> Result<(Node, StaticResult, String), String> {
        let cell_reference = CellReferenceRC {
            sheet: self.workbook.worksheet(sheet)?.get_name(),
            row,
            column,
        };
        let mut parsed_formula = self.parser.parse(formula, &cell_reference);
        // If the formula fails to parse try adding a parenthesis
        // SUM(A1:A3  => SUM(A1:A3)
        if let Node::ParseErrorKind { .. } = parsed_formula {
            let new_parsed_formula = self.parser.parse(&format!("{formula})"), &cell_reference);
            match new_parsed_formula {
                Node::ParseErrorKind { .. } => {}
                _ => parsed_formula = new_parsed_formula,
            }
        }
        let static_result = run_static_analysis_on_node(&parsed_formula);
        let s = to_rc_format(&parsed_formula);
        Ok((parsed_formula, static_result, s))
    }

    /// Stores `formula`, already in the internal R1C1 form, as a shared formula of `sheet`
    /// unless the sheet holds it already, and returns its index. Unlike
    /// [Model::store_formula] the text is kept as given, not written again from what the
    /// parser reads in it.
    pub(crate) fn store_internal_formula(
        &mut self,
        sheet: u32,
        formula: &str,
    ) -> Result<i32, String> {
        let worksheet = self.workbook.worksheet(sheet)?;
        if let Some(index) = worksheet
            .shared_formulas
            .iter()
            .position(|stored| stored == formula)
        {
            return Ok(index as i32);
        }
        let cell_reference = CellReferenceRC {
            sheet: worksheet.get_name(),
            row: 1,
            column: 1,
        };
        let locale = self.locale;
        let language = self.language;
        self.parser.set_locale(get_default_locale());
        self.parser.set_language(get_default_language());
        self.parser.set_lexer_mode(LexerMode::R1C1);
        let parsed_formula = self.parser.parse(formula, &cell_reference);
        self.parser.set_lexer_mode(LexerMode::A1);
        self.parser.set_locale(locale);
        self.parser.set_language(language);
        let static_result = run_static_analysis_on_node(&parsed_formula);
        self.push_shared_formula(sheet, formula.to_string(), parsed_formula, static_result)
    }

    pub(crate) fn push_shared_formula(
        &mut self,
        sheet: u32,
        s: String,
        parsed_formula: Node,
        static_result: StaticResult,
    ) -> Result<i32, String> {
        let shared_formulas = &mut self.workbook.worksheet_mut(sheet)?.shared_formulas;
        shared_formulas.push(s);
        let formula_index = (shared_formulas.len() as i32) - 1;
        Arc::make_mut(&mut self.parsed_formulas[sheet as usize])
            .push((parsed_formula, static_result));
        Ok(formula_index)
    }

    // FIXME
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn set_cell_with_array_formula(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        formula: &str,
        style: i32,
        width: i32,
        height: i32,
        known: Option<&mut KnownFormulas>,
    ) -> Result<i32, String> {
        let (formula_index, _) = self.store_formula_in(sheet, row, column, formula, known)?;
        self.workbook
            .worksheet_mut(sheet)?
            .set_cell_with_array_formula(row, column, formula_index, style, width, height)?;
        Ok(formula_index)
    }

    /// Stores `value` as a string cell with `style` without parsing or looking up the cell's style.
    pub fn set_cell_with_string(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        value: &str,
        style: i32,
    ) -> Result<(), String> {
        match self.shared_strings.get(value) {
            Some(string_index) => {
                self.workbook.worksheet_mut(sheet)?.set_cell_with_string(
                    row,
                    column,
                    *string_index as i32,
                    style,
                )?;
            }
            None => {
                let string_index = self.workbook.shared_strings.len();
                self.workbook.shared_strings.push(value.to_string());
                self.shared_strings.insert(value.to_string(), string_index);
                self.workbook.worksheet_mut(sheet)?.set_cell_with_string(
                    row,
                    column,
                    string_index as i32,
                    style,
                )?;
            }
        }
        Ok(())
    }

    fn set_cell_with_boolean(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        value: bool,
        style: i32,
    ) -> Result<(), String> {
        self.workbook
            .worksheet_mut(sheet)?
            .set_cell_with_boolean(row, column, value, style)
    }

    fn set_cell_with_number(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        value: f64,
        style: i32,
    ) -> Result<(), String> {
        self.workbook
            .worksheet_mut(sheet)?
            .set_cell_with_number(row, column, value, style)
    }

    // Helper function that returns a defined name given the name and scope
    pub(crate) fn get_parsed_defined_name(
        &self,
        name: &str,
        scope: Option<u32>,
    ) -> Result<Option<ParsedDefinedName>, String> {
        if let Some(found) = self.parsed_defined_names.get(&(scope, name.to_lowercase())) {
            return Ok(Some(found.clone()));
        }
        let name_upper = name.to_uppercase();

        for (key, df) in &self.parsed_defined_names {
            if key.1.to_uppercase() == name_upper && key.0 == scope {
                return Ok(Some(df.clone()));
            }
        }
        Ok(None)
    }

    // Returns the formula for a defined name
    pub(crate) fn get_defined_name_formula(
        &self,
        name: &str,
        scope: Option<u32>,
    ) -> Result<String, String> {
        let name_upper = name.to_uppercase();
        let defined_names = &self.workbook.defined_names;
        let sheet_id = match scope {
            Some(index) => Some(self.workbook.worksheet(index)?.sheet_id),
            None => None,
        };
        for df in defined_names {
            if df.name.to_uppercase() == name_upper && df.sheet_id == sheet_id {
                return Ok(df.formula.clone());
            }
        }
        Err("Defined name not found".to_string())
    }

    /// Returns the list of defined names as `(name, scope, formula)`.
    ///
    /// Formulas are stored internally in English; they are translated into the
    /// active language/locale for display.
    pub fn get_defined_name_list(&self) -> Vec<(String, Option<u32>, String)> {
        let context = self.defined_name_context();
        self.workbook
            .get_defined_names_with_scope()
            .into_iter()
            .map(|(name, scope, formula)| {
                let formula = self.internal_formula_to_display(&formula, &context);
                (name, scope, formula)
            })
            .collect()
    }

    /// Gets the Excel Value (Bool, Number, String) of a cell
    ///
    /// See also:
    /// * [Model::get_cell_value_by_index()]
    pub fn get_cell_value_by_ref(&self, cell_ref: &str) -> Result<CellValue, String> {
        let cell_reference = match self.parse_reference(cell_ref) {
            Some(c) => c,
            None => return Err(format!("Error parsing reference: '{cell_ref}'")),
        };
        let sheet_index = cell_reference.sheet;
        let column = cell_reference.column;
        let row = cell_reference.row;

        self.get_cell_value_by_index(sheet_index, row, column)
    }

    /// Returns the cell value for (`sheet`, `row`, `column`)
    ///
    /// See also:
    /// * [Model::get_formatted_cell_value()]
    pub fn get_cell_value_by_index(
        &self,
        sheet_index: u32,
        row: i32,
        column: i32,
    ) -> Result<CellValue, String> {
        let cell = self
            .workbook
            .worksheet(sheet_index)?
            .cell(row, column)
            .cloned()
            .unwrap_or_default();
        let cell_value = cell.value(&self.workbook.shared_strings, self.language);
        Ok(cell_value)
    }

    /// Returns the formatted cell value for (`sheet`, `row`, `column`)
    ///
    /// See also:
    /// * [Model::get_cell_value_by_index()]
    /// * [Model::get_cell_value_by_ref]
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use ironcalc_base::Model;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut model = Model::new_empty("model", "en", "UTC", "en")?;
    /// let (sheet, row, column) = (0, 1, 1);
    /// model.set_user_input(sheet, row, column, "=1/3".to_string());
    /// model.evaluate();
    /// let result = model.get_formatted_cell_value(sheet, row, column)?;
    /// assert_eq!(result, "0.333333333".to_string());
    /// # Ok(())
    /// # }
    /// ```
    pub fn get_formatted_cell_value(
        &self,
        sheet_index: u32,
        row: i32,
        column: i32,
    ) -> Result<String, String> {
        self.get_formatted_cell_value_with_locale(sheet_index, row, column, self.locale)
    }

    /// Returns the formatted value of a cell as [Model::get_formatted_cell_value] does, with
    /// the names and symbols of `locale` instead of the model's own.
    pub fn get_formatted_cell_value_with_locale(
        &self,
        sheet_index: u32,
        row: i32,
        column: i32,
        locale: &Locale,
    ) -> Result<String, String> {
        match self.workbook.worksheet(sheet_index)?.cell(row, column) {
            Some(cell) => self.formatted_text(cell, locale),
            None => Ok("".to_string()),
        }
    }

    /// Returns the formatted value of `cell`, a cell of this workbook, as
    /// [Model::get_formatted_cell_value] does without looking it up again.
    pub fn get_formatted_value_of(&self, cell: &Cell) -> Result<String, String> {
        self.formatted_text(cell, self.locale)
    }

    fn formatted_text(&self, cell: &Cell, locale: &Locale) -> Result<String, String> {
        let format = self.workbook.styles.get_style_num_fmt(cell.get_style())?;
        let date_system = self.workbook.settings.date_system;
        Ok(
            cell.formatted_value(&self.workbook.shared_strings, self.language, |value| {
                format_number_with_date_system(value, format, locale, date_system).text
            }),
        )
    }

    /// Return the typeof a cell
    pub fn get_cell_type(&self, sheet: u32, row: i32, column: i32) -> Result<CellType, String> {
        Ok(match self.workbook.worksheet(sheet)?.cell(row, column) {
            Some(c) => c.get_type(),
            None => CellType::Number,
        })
    }

    /// Returns a string with the cell content in the given language and locale.
    /// If there is a formula returns the formula
    /// If the cell is empty returns the empty string
    /// Returns an error if there is no worksheet
    /// If the cell has quote prefix style it adds a ' at the beginning of the value, unless the cell is empty
    /// If the cell is date formatted it tries to format it as date
    pub fn get_localized_cell_content(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Result<String, String> {
        let worksheet = self.workbook.worksheet(sheet)?;
        let cell = match worksheet.cell(row, column) {
            Some(c) => c,
            None => return Ok("".to_string()),
        };
        match cell.get_formula() {
            Some(formula_index) => {
                let formula = &self.parsed_formulas[sheet as usize][formula_index as usize].0;
                let cell_ref = CellReferenceRC {
                    sheet: worksheet.get_name(),
                    row,
                    column,
                };
                Ok(format!(
                    "={}",
                    to_localized_string(formula, &cell_ref, self.locale, self.language)
                ))
            }
            None => {
                let style_index = cell.get_style();
                let style = self.workbook.styles.get_style(style_index)?;
                if style.quote_prefix && !matches!(cell, Cell::EmptyCell { .. }) {
                    Ok(format!(
                        "'{}",
                        cell.get_localized_text(
                            &self.workbook.shared_strings,
                            self.locale,
                            self.language,
                        )
                    ))
                } else if style.quote_prefix {
                    Ok(String::new())
                } else {
                    // If it is a date formatted cell we try to format it as date, if it fails we return the raw value
                    if is_likely_date_number_format(&style.num_fmt) {
                        let value = cell.value(&self.workbook.shared_strings, self.language);
                        if let CellValue::Number(n) = value {
                            let formatted = format_number_with_date_system(
                                n,
                                &style.num_fmt,
                                self.locale,
                                self.workbook.settings.date_system,
                            );
                            if formatted.error.is_none() {
                                return Ok(formatted.text);
                            }
                        }
                    }
                    Ok(cell.get_localized_text(
                        &self.workbook.shared_strings,
                        self.locale,
                        self.language,
                    ))
                }
            }
        }
    }

    /// Returns a list of all cells
    pub fn get_all_cells(&self) -> Vec<CellIndex> {
        let mut cells = Vec::new();
        for (index, sheet) in self.workbook.worksheets.iter().enumerate() {
            for row in sheet.sheet_data.rows_sorted() {
                for column in sheet.sheet_data.row_columns_sorted(row) {
                    cells.push(CellIndex {
                        index: index as u32,
                        row,
                        column,
                    });
                }
            }
        }
        cells
    }

    /// Returns the cells holding a formula, in natural (sheet, row, column) order.
    pub(crate) fn get_formula_cells(&self) -> Vec<CellIndex> {
        // Counted first: a vector growing to millions of cells holds its old and new
        // buffers at once each time it doubles.
        let count = self
            .workbook
            .worksheets
            .iter()
            .filter(|sheet| !sheet.shared_formulas.is_empty())
            .flat_map(|sheet| sheet.sheet_data.iter())
            .filter(|(_, _, cell)| cell.get_formula().is_some() && !cell.is_cached_value())
            .count();
        let mut cells = Vec::with_capacity(count);
        for (index, sheet) in self.workbook.worksheets.iter().enumerate() {
            // A formula cell holds an index into the sheet's formulas, so a sheet without
            // any cannot have one.
            if sheet.shared_formulas.is_empty() {
                continue;
            }
            for row in sheet.sheet_data.rows_sorted() {
                for (column, cell) in sheet.sheet_data.row_cells(row) {
                    if cell.get_formula().is_some() && !cell.is_cached_value() {
                        cells.push(CellIndex {
                            index: index as u32,
                            row,
                            column,
                        });
                    }
                }
            }
        }
        cells
    }

    /// Whether `cell` is a dynamic formula that spills or may do so. One known to give a single
    /// value, such as `SUM(ABS(A1:A3))`, needs no ordering before the cells that read it: a
    /// column of them costs what a column of plain formulas does.
    pub fn may_spill(&self, sheet: u32, cell: &Cell) -> bool {
        let is_blocked = || {
            matches!(
                cell,
                Cell::ArrayFormula(array) if array.kind == ArrayKind::Dynamic
                    && matches!(&array.v, FormulaValue::Error(error) if error.ei == Error::SPILL)
            )
        };
        is_blocked() || self.is_evaluated_first(sheet, cell)
    }

    // Without looking at a `#SPILL!` in the cell: it may have been read from another one, and the
    // order, which decides the error of a circle, would depend on what the cell held before.
    fn is_evaluated_first(&self, sheet: u32, cell: &Cell) -> bool {
        let Cell::ArrayFormula(array) = cell else {
            return false;
        };
        let gives_one_value = || {
            self.parsed_formulas
                .get(sheet as usize)
                .and_then(|formulas| formulas.get(usize::try_from(array.f).ok()?))
                .is_some_and(|(node, result)| {
                    !result.may_spill()
                        || gives_one_value(node)
                        || gives_one_value_by_names(node, &self.parsed_defined_names)
                })
        };
        array.kind == ArrayKind::Dynamic && (array.r != (1, 1) || !gives_one_value())
    }

    /// Collects all dynamic-formula anchor cells that may spill in natural (sheet, row, column)
    /// order and stores them in `self.spill_cells`.
    fn collect_spill_cells(&mut self) {
        let mut spill_cells = Vec::new();
        for (sheet_index, worksheet) in self.workbook.worksheets.iter().enumerate() {
            // The anchor of a dynamic formula is a formula cell.
            if worksheet.shared_formulas.is_empty() {
                continue;
            }
            for row in worksheet.sheet_data.rows_sorted() {
                for (col, cell) in worksheet.sheet_data.row_cells(row) {
                    if self.is_evaluated_first(sheet_index as u32, cell) && !cell.is_cached_value()
                    {
                        spill_cells.push(CellReferenceIndex {
                            sheet: sheet_index as u32,
                            row,
                            column: col,
                        });
                    }
                }
            }
        }
        self.spill_cells = spill_cells;
    }

    // The spills that reached cells already read, by a formula before theirs or by their own,
    // itself or through others, each with the first formula that read one.
    fn spills_read_too_early(&mut self) -> Vec<(CellReferenceIndex, CellReferenceIndex)> {
        let grown = self.spill_reads.take_grown();
        let read_too_early = grown.into_iter().filter_map(|anchor| {
            let size = self.fetch_cell(anchor).and_then(Cell::dynamic_range)?;
            let place = self.spill_cells.iter().position(|cell| *cell == anchor)?;
            let reader = self.spill_reads.first_reader(anchor, size)?;
            (reader <= place).then(|| (anchor, self.spill_cells[reader]))
        });
        read_too_early.collect()
    }

    // Moves each spill before the first formula that read a cell it reached.
    fn order_grown_spills(&mut self, grown: &[(CellReferenceIndex, CellReferenceIndex)]) {
        for (anchor, reader) in grown {
            self.spill_cells.retain(|cell| cell != anchor);
            let place = self.spill_cells.iter().position(|cell| cell == reader);
            self.spill_cells.insert(place.unwrap_or(0), *anchor);
        }
    }

    fn order_spills_by_place(&mut self) {
        self.spill_cells
            .sort_unstable_by_key(|cell| (cell.sheet, cell.row, cell.column));
    }

    // Whether the formula at `anchor` needed an array that had spilled before and that read a cell
    // the formula could spill into: which of the two spills would be the one that did before.
    fn may_have_come_first(&self, anchor: CellReferenceIndex) -> bool {
        if self.spill_reads.old_spills().is_empty() {
            return false;
        }
        let Some(worksheet) = self.workbook.worksheets.get(anchor.sheet as usize) else {
            return false;
        };
        let first = (anchor.row, anchor.column);
        let is_spilled = |(row, column)| {
            let cell = worksheet.sheet_data.get(row, column);
            cell.is_some_and(|cell| cell.spill_anchor().is_some())
        };
        let mut reaches = self.spill_reads.reaches_of_reads(anchor);
        // A cell that is spilled goes to the array that has it, whatever the formula gives.
        reaches.any(|last| {
            !is_spilled(last)
                && worksheet
                    .sheet_data
                    .iter_between(first, last)
                    .take(MAX_CELLS_LOOKED_AT)
                    .all(|(row, column, cell)| {
                        (row, column) == first
                            || matches!(cell, Cell::EmptyCell { .. } | Cell::SpillCell(_))
                    })
        })
    }

    // Takes back what the formula at `anchor` spills, as if it had not been evaluated.
    fn fold_spill(&mut self, anchor: CellReferenceIndex) {
        let Some(Cell::ArrayFormula(array)) = self.fetch_cell(anchor) else {
            return;
        };
        let (size, mut folded) = (array.r, array.clone());
        if size == (1, 1) {
            return;
        }
        self.clear_own_spill(anchor, size);
        folded.r = (1, 1);
        let worksheet = &mut self.workbook.worksheets[anchor.sheet as usize];
        // We ignore errors here
        let _ = worksheet.update_cell(anchor.row, anchor.column, Cell::ArrayFormula(folded));
        let _ = self.remove_cells_left_by_spill(anchor, size);
    }

    /// Evaluates the model using a two-phase algorithm that correctly handles dynamic arrays.
    ///
    /// Phase 1 evaluates all spill-capable cells first (in dependency order), so their spill
    /// areas are populated before any other cell reads from them.  When a spill cell reaches
    /// a position that an earlier spill cell depends on, directly or through other formulas,
    /// the two cells are reordered and the phase restarts.  It also restarts when a spill that
    /// blocked another cell shrinks, once for each such spill.  A restart bound of N*N prevents
    /// infinite loops caused by circular dependencies between spill cells.
    ///
    /// An array needed for a cell it spills to know what it gives is evaluated again without its
    /// spill, as that may be left from an evaluation before.  If the same happens once it has
    /// spilled again it is left at `#CIRC!`, and every other formula is evaluated from that.
    ///
    /// Phase 2 evaluates every remaining cell in natural order.  Because all spill areas have
    /// already been written, regular cells always read the correct spill values.
    pub fn evaluate(&mut self) {
        self.evaluation_milliseconds = get_milliseconds_since_epoch();
        self.with_room_for_lambdas(Self::evaluate_every_cell);
    }

    fn evaluate_every_cell(&mut self) {
        // `evaluate_opened` takes the allowance before: this is another evaluation, after which
        // the cells no longer hold what the file did.
        if self.open_allowance.is_some() {
            self.opened_values = None;
        }
        self.dependencies = None;
        self.settled = false;
        self.last_recalculation = Recalculation::Full;
        self.full_evaluations += 1;
        self.start_name_cuts();
        self.collect_spill_cells();
        loop {
            self.late_spills.clear();
            self.evaluate_cells();
            if self.result_text.is_spent() {
                return;
            }
            if self.late_spills.is_empty() {
                break;
            }
            // Cells evaluated before a late spill may have read what was there. Each round
            // orders at least one more spill, so this ends.
            let mut known: HashSet<CellReferenceIndex> = self.spill_cells.iter().copied().collect();
            let ordered = known.len();
            known.extend(self.late_spills.drain(..));
            if known.len() == ordered {
                break;
            }
            self.spill_cells = known.into_iter().collect();
            self.order_spills_by_place();
        }
        // Dropped rather than cleared: on a large sheet it holds an entry per formula.
        self.cells = CellHashMap::default();
        self.settled = true;
        self.evaluate_conditional_formatting();
    }

    fn evaluate_cells(&mut self) {
        self.evaluate_spills();
        self.evaluate_other_cells();
    }

    // Phase 1.
    fn evaluate_spills(&mut self) {
        self.circular_hits = 0;
        self.circular_cells.clear();
        self.circular_arrays.clear();
        let n = self.spill_cells.len();
        // A restart for the order keeps what each spill covers, so another one needs a spill
        // that grew again.
        let max_restarts = n * n + 1;
        let mut restart_count = 0;
        // Once there is a circle every round goes to the end, so all the circles are found in the
        // same rounds.
        let mut has_circles = false;
        let mut whole_rounds = 0;
        let mut found_once: HashMap<(u32, i32, i32), (i32, i32)> = HashMap::new();
        let mut folded = HashSet::new();
        let mut was_reordered = false;
        let mut is_back_in_order = false;
        // One restart for each spill that shrinks: with a random size it may shrink every time.
        let mut freed_by = HashSet::new();

        while restart_count < max_restarts && whole_rounds < n + SPARE_ROUNDS {
            let mut retry = false;
            let mut is_cut = false;
            self.cells.clear();
            self.spill_reads.start();
            self.criteria_ranges.start_full();
            self.lookup_indexes.start();
            self.range_totals.start();
            self.clear_variable_stack();
            self.clear_lambdas();

            let mut has_folded = false;
            let mut read_too_early = Vec::new();
            for i in 0..self.spill_cells.len() {
                let anchor = self.spill_cells[i];
                self.spill_reads.set_reader(i);
                self.evaluate_cell(anchor);
                if self.may_have_come_first(anchor) && folded.insert(anchor) {
                    let mut start_again = self.spill_reads.old_spills().to_vec();
                    start_again.push(anchor);
                    for spill in start_again {
                        self.fold_spill(spill);
                        found_once.remove(&(spill.sheet, spill.row, spill.column));
                        self.circular_arrays
                            .remove(&(spill.sheet, spill.row, spill.column));
                    }
                    has_folded = true;
                    has_circles = true;
                    retry = true;
                }
                let grown = self.spills_read_too_early();
                retry |= !grown.is_empty();
                // One that only its own formula read has no order to put right.
                let moves = grown.into_iter().filter(|(spill, reader)| spill != reader);
                read_too_early.extend(moves);
                has_circles |= self.spill_reads.found_circles();
                if !has_circles && !read_too_early.is_empty() {
                    is_cut = true;
                    break;
                }
            }
            for (array, size) in self.spill_reads.take_circular() {
                retry = true;
                if let Some((width, height)) = found_once.insert(array, size) {
                    let size = (size.0.max(width), size.1.max(height));
                    self.circular_arrays.insert(array, size);
                } else {
                    let (sheet, row, column) = array;
                    self.fold_spill(CellReferenceIndex { sheet, row, column });
                    has_folded = true;
                }
            }
            // The order came from what was spilled before too.
            if has_folded {
                self.order_spills_by_place();
                was_reordered = false;
            } else {
                was_reordered |= !read_too_early.is_empty();
                self.order_grown_spills(&read_too_early);
            }
            // The cells it left stay empty, so whatever it blocked fits in the next round.
            if !is_cut {
                for anchor in self.spill_reads.take_freed_by() {
                    retry |= freed_by.insert(anchor);
                }
            }
            if !retry {
                // The formula of a circle that is evaluated first decides what it gives.
                if !was_reordered || self.circular_hits == 0 || is_back_in_order {
                    break;
                }
                is_back_in_order = true;
                self.order_spills_by_place();
            }
            if has_circles {
                whole_rounds += 1;
            } else {
                restart_count += 1;
            }
        }
        self.spill_reads.finish();
    }

    // Phase 2: evaluates everything else; spill cells are already Evaluated and skipped.
    // Fallback when max restarts is exceeded (circular spill dependency).
    fn evaluate_other_cells(&mut self) {
        // Only formula cells do work here: reading any other cell changes nothing, and the
        // anchor of an array or spill sits before the cells it covers in this order. Listing
        // every cell would cost 12 bytes each and double while it grew.
        let formula_cells = self.get_formula_cells();
        // Every formula cell ends up in `cells`; sized once, the map never holds its old
        // and new tables together while it grows.
        self.cells
            .reserve(formula_cells.len().saturating_sub(self.cells.len()));
        for cell in formula_cells {
            if self.result_text.is_spent() {
                break;
            }
            self.evaluate_cell(CellReferenceIndex {
                sheet: cell.index,
                row: cell.row,
                column: cell.column,
            });
        }
        self.criteria_ranges.finish();
        self.lookup_indexes.finish();
        self.range_totals.finish();
    }

    /// Removes the content of every cell in the range but leaves the style.
    ///
    /// See also:
    /// * [Model::range_clear_all()]
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use ironcalc_base::Model;
    /// # use ironcalc_base::expressions::types::Area;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut model = Model::new_empty("model", "en", "UTC", "en")?;
    /// let (sheet, row, column) = (0, 1, 1);
    /// model.set_user_input(sheet, row, column, "100$".to_string());
    /// let area = Area {
    ///     sheet,
    ///     row,
    ///     column,
    ///     width: 1,
    ///     height: 1,
    /// };
    /// model.range_clear_contents(&area)?;
    /// model.set_user_input(sheet, row, column, "10".to_string());
    /// let result = model.get_formatted_cell_value(sheet, row, column)?;
    /// assert_eq!(result, "10$".to_string());
    /// # Ok(())
    /// # }
    /// ```
    pub fn range_clear_contents(&mut self, range: &Area) -> Result<(), String> {
        if !self.can_clear_range(range)? {
            return Err("Cannot clear the range because it contains array formulas".to_string());
        }
        self.clear_area_contents(range)
    }

    // Clears without checking that array formulas lie wholly inside the area.
    pub(crate) fn clear_area_contents(&mut self, range: &Area) -> Result<(), String> {
        let sheet = range.sheet;
        let ws = self.workbook.worksheet_mut(sheet)?;
        for row in range.row..range.row + range.height {
            for column in range.column..range.column + range.width {
                let structure = ws.get_cell_structure(row, column)?;
                match structure {
                    CellStructure::DynamicFormula { range } => {
                        ws.clear_spill_of((row, column), range);
                        let _ = ws.cell_clear_contents(row, column);
                    }
                    CellStructure::ArrayFormula { range, .. } => {
                        let (width, height) = range;
                        for r in row..row + height {
                            for c in column..column + width {
                                let _ = ws.cell_clear_contents(r, c);
                            }
                        }
                    }
                    // A position without a cell, such as a spill cell removed above with
                    // its anchor, stays without one instead of becoming an empty cell.
                    _ if ws.cell(row, column).is_none() => {}
                    _ => {
                        let _ = ws.cell_clear_contents(row, column);
                    }
                }
            }
        }
        Ok(())
    }

    // Returns true if for every array formula in the range, the whole spill is included in the range,
    // false otherwise.
    pub(crate) fn can_clear_range(&self, range: &Area) -> Result<bool, String> {
        self.arrays_inside(range, &[range])
    }

    pub(crate) fn is_cached_anchor(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Result<bool, String> {
        Ok(self
            .workbook
            .worksheet(sheet)?
            .cell(row, column)
            .is_some_and(Cell::is_cached_value))
    }

    // Every array of more than one cell with a cached value anchored in `area`, as its range.
    pub(crate) fn cached_arrays_in(&self, area: &Area) -> Result<Vec<Area>, String> {
        self.arrays_in(area, |array| array.v.is_cached().then_some(array.r))
    }

    // What to clear so that no array of more than one cell anchored in `area` is left: all of
    // it, or only the anchor of one that spills again when undo gives it back.
    pub(crate) fn array_clears_in(&self, area: &Area) -> Result<Vec<Area>, String> {
        self.arrays_in(area, |array| {
            let spills_again = array.kind == ArrayKind::Dynamic && !array.v.is_cached();
            Some(if spills_again { (1, 1) } else { array.r })
        })
    }

    fn arrays_in(
        &self,
        area: &Area,
        size: impl Fn(&ArrayFormulaCell) -> Option<(i32, i32)>,
    ) -> Result<Vec<Area>, String> {
        let data = &self.workbook.worksheet(area.sheet)?.sheet_data;
        let mut arrays = Vec::new();
        for row in area.row..area.row + area.height {
            if !data.has_row(row) {
                continue;
            }
            for (column, cell) in data.row_cells(row) {
                let Cell::ArrayFormula(array) = cell else {
                    continue;
                };
                let anchored_inside = column >= area.column && column < area.column + area.width;
                if !anchored_inside || array.r == (1, 1) {
                    continue;
                }
                if let Some((width, height)) = size(array) {
                    arrays.push(Area {
                        sheet: area.sheet,
                        row,
                        column,
                        width,
                        height,
                    });
                }
            }
        }
        Ok(arrays)
    }

    // The cached arrays anchored in `area` whose range reaches past it: clearing or replacing
    // the anchor clears all of it, and no evaluation brings it back.
    pub(crate) fn cached_arrays_reaching_out(&self, area: &Area) -> Result<Vec<Area>, String> {
        Ok(self
            .cached_arrays_in(area)?
            .into_iter()
            .filter(|array| {
                array.column + array.width > area.column + area.width
                    || array.row + array.height > area.row + area.height
            })
            .collect())
    }

    // Returns true if every array formula with a cell in `area` lies wholly inside one of
    // `bounds`.
    // A cached dynamic array counts as well when a cell other than its anchor is in `area`:
    // clearing its anchor clears it whole, but part of it cannot be cleared.
    pub(crate) fn arrays_inside(&self, area: &Area, bounds: &[&Area]) -> Result<bool, String> {
        let sheet = area.sheet;
        let is_inside = |(row, column): (i32, i32), (width, height): (i32, i32)| {
            bounds.iter().any(|bounds| {
                column >= bounds.column
                    && row >= bounds.row
                    && column + width <= bounds.column + bounds.width
                    && row + height <= bounds.row + bounds.height
            })
        };
        for row in area.row..area.row + area.height {
            for column in area.column..area.column + area.width {
                match self.get_cell_structure(sheet, row, column)? {
                    CellStructure::ArrayFormula { range: r } => {
                        if !is_inside((row, column), r) {
                            return Ok(false);
                        }
                    }
                    CellStructure::SpillDynamic { anchor, .. }
                        if !self.is_cached_anchor(sheet, anchor.0, anchor.1)? => {}
                    CellStructure::SpillArray {
                        anchor: a,
                        range: r,
                    }
                    | CellStructure::SpillDynamic {
                        anchor: a,
                        range: r,
                    } => {
                        if !is_inside(a, r) {
                            return Ok(false);
                        }
                    }
                    _ => {
                        // noop
                    }
                }
            }
        }
        Ok(true)
    }

    /// Deletes a range by removing it from worksheet data. All content and style is removed.
    /// It fails if it deletes part of an array formula.
    /// Deletes the whole spill if it is part of a dynamic array formula.
    ///
    /// See also:
    /// * [Model::range_clear_contents()]
    ///
    /// # Examples
    ///
    /// ```rust
    /// # use ironcalc_base::Model;
    /// # use ironcalc_base::expressions::types::Area;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut model = Model::new_empty("model", "en", "UTC", "en")?;
    /// let (sheet, row, column) = (0, 1, 1);
    /// model.set_user_input(sheet, row, column, "100$".to_string());
    /// let area = Area {
    ///     sheet,
    ///     row,
    ///     column,
    ///     width: 1,
    ///     height: 1,
    /// };
    /// model.range_clear_all(&area)?;
    /// model.set_user_input(sheet, row, column, "10".to_string());
    /// let result = model.get_formatted_cell_value(sheet, row, column)?;
    /// assert_eq!(result, "10".to_string());
    /// # Ok(())
    /// # }
    pub fn range_clear_all(&mut self, area: &Area) -> Result<(), String> {
        if !self.can_clear_range(area)? {
            return Err("Cannot clear the range because it contains array formulas".to_string());
        }
        let worksheet = self.workbook.worksheet_mut(area.sheet)?;

        let sheet_data = &mut worksheet.sheet_data;
        let mut spills_to_clear = Vec::new();
        for row in area.row..area.row + area.height {
            if sheet_data.has_row(row) {
                for column in area.column..area.column + area.width {
                    // If it is part of a dynamic array we need to clear the spill
                    if let Some(size) = sheet_data.get(row, column).and_then(Cell::dynamic_range) {
                        spills_to_clear.push(((row, column), size));
                    }
                    sheet_data.remove(row, column);
                }
            }
        }
        for (anchor, size) in spills_to_clear {
            worksheet.clear_spill_of(anchor, size);
        }
        Ok(())
    }

    // The old spill of a re-evaluated dynamic array was cleared to empty cells; those outside
    // its new range are removed, so the work follows how much the spill shrank.
    fn remove_cells_left_by_spill(
        &mut self,
        anchor: CellReferenceIndex,
        (old_width, old_height): (i32, i32),
    ) -> Result<(), String> {
        let ws = self.workbook.worksheet_mut(anchor.sheet)?;
        let (width, height) = ws
            .cell(anchor.row, anchor.column)
            .and_then(Cell::dynamic_range)
            .unwrap_or((1, 1));
        for r in anchor.row..anchor.row + old_height {
            let first_left = if r < anchor.row + height {
                anchor.column + width
            } else {
                anchor.column
            };
            for c in first_left..anchor.column + old_width {
                if matches!(ws.cell(r, c), Some(Cell::EmptyCell { .. })) {
                    ws.cell_clear_spill(r, c)?;
                }
            }
        }
        Ok(())
    }

    // Finds all the dynamic array formulas that spills:
    // * Delete the spilled cells
    // * Update the formula cell to be DynamicFormula with r = (1,1)
    pub(crate) fn reset_dynamic_array_spills(&mut self, sheet: u32) -> Result<(), String> {
        // Collect anchor info first — can't mutate sheet_data while iterating over it.
        let anchors: Vec<(i32, i32, i32, i32, i32, i32)> = {
            let ws = self.workbook.worksheet(sheet)?;
            let mut result = Vec::new();
            for (row, column, cell) in ws.sheet_data.iter() {
                if !cell.is_cached_value() {
                    if let (Some((width, height)), Cell::ArrayFormula(array)) =
                        (cell.dynamic_range(), cell)
                    {
                        result.push((row, column, array.f, array.s, width, height));
                    }
                }
            }
            result
        };

        for (row, column, f, s, width, height) in anchors {
            let ws = self.workbook.worksheet_mut(sheet)?;
            // Reset the anchor cell to DynamicFormula with r = (1, 1)
            if let Some(anchor) = ws.sheet_data.get_mut(row, column) {
                *anchor = Cell::new_array_formula(
                    f,
                    s,
                    (1, 1),
                    ArrayKind::Dynamic,
                    FormulaValue::Unevaluated,
                );
            }
            // Delete all spill cells
            for r in row..row + height {
                for c in column..column + width {
                    if r == row && c == column {
                        continue;
                    }
                    let _ = ws.cell_clear_spill(r, c);
                }
            }
        }
        Ok(())
    }

    /// Returns the style index for cell (`sheet`, `row`, `column`)
    pub fn get_cell_style_index(&self, sheet: u32, row: i32, column: i32) -> Result<i32, String> {
        // First check the cell, then row, the column
        Ok(self.workbook.worksheet(sheet)?.get_style(row, column))
    }

    /// Returns the style for cell (`sheet`, `row`, `column`)
    /// If the cell does not have a style defined we check the row, otherwise the column and finally a default
    pub fn get_style_for_cell(&self, sheet: u32, row: i32, column: i32) -> Result<Style, String> {
        let style_index = self.get_cell_style_index(sheet, row, column)?;
        let style = self.workbook.styles.get_style(style_index)?;
        Ok(style)
    }

    /// Returns the style defined in a cell if any.
    pub fn get_cell_style_or_none(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Result<Option<Style>, String> {
        let style = self
            .workbook
            .worksheet(sheet)?
            .cell(row, column)
            .map(|c| self.workbook.styles.get_style(c.get_style()))
            .transpose();
        style
    }

    /// Returns an internal binary representation of the workbook
    ///
    /// See also:
    /// * [Model::from_bytes]
    pub fn to_bytes(&self) -> Vec<u8> {
        bitcode::encode(&self.workbook)
    }

    /// Returns data about the worksheets
    pub fn get_worksheets_properties(&self) -> Vec<SheetProperties> {
        self.workbook
            .worksheets
            .iter()
            .map(|worksheet| SheetProperties {
                name: worksheet.get_name(),
                state: worksheet.state.to_string(),
                color: worksheet.color.clone(),
                sheet_id: worksheet.sheet_id,
            })
            .collect()
    }

    /// Returns markup representation of the given `sheet`.
    pub fn get_sheet_markup(&self, sheet: u32) -> Result<String, String> {
        let worksheet = self.workbook.worksheet(sheet)?;
        let dimension = worksheet.dimension();

        let mut rows = Vec::new();

        for row in 1..(dimension.max_row + 1) {
            let mut row_markup: Vec<String> = Vec::new();

            for column in 1..(dimension.max_column + 1) {
                let mut cell_markup = match self.get_cell_formula(sheet, row, column)? {
                    Some(formula) => formula,
                    None => self.get_formatted_cell_value(sheet, row, column)?,
                };
                let style = self.get_style_for_cell(sheet, row, column)?;
                if style.font.b {
                    cell_markup = format!("**{cell_markup}**")
                }
                row_markup.push(cell_markup);
            }

            rows.push(row_markup.join("|"));
        }

        Ok(rows.join("\n"))
    }

    /// Returns the number of frozen rows in `sheet`
    pub fn get_frozen_rows_count(&self, sheet: u32) -> Result<i32, String> {
        if let Some(worksheet) = self.workbook.worksheets.get(sheet as usize) {
            Ok(worksheet.frozen_rows)
        } else {
            Err("Invalid sheet".to_string())
        }
    }

    /// Return the number of frozen columns in `sheet`
    pub fn get_frozen_columns_count(&self, sheet: u32) -> Result<i32, String> {
        if let Some(worksheet) = self.workbook.worksheets.get(sheet as usize) {
            Ok(worksheet.frozen_columns)
        } else {
            Err("Invalid sheet".to_string())
        }
    }

    /// Sets the number of frozen rows to `frozen_rows` in the workbook.
    /// Fails if `frozen`_rows` is either too small (<0) or too large (>LAST_ROW)`
    pub fn set_frozen_rows(&mut self, sheet: u32, frozen_rows: i32) -> Result<(), String> {
        if let Some(worksheet) = self.workbook.worksheets.get_mut(sheet as usize) {
            if frozen_rows < 0 {
                return Err("Frozen rows cannot be negative".to_string());
            }
            if frozen_rows >= LAST_ROW {
                return Err("Too many rows".to_string());
            }
            worksheet.frozen_rows = frozen_rows;
            Ok(())
        } else {
            Err("Invalid sheet".to_string())
        }
    }

    /// Sets the number of frozen columns to `frozen_column` in the workbook.
    /// Fails if `frozen`_columns` is either too small (<0) or too large (>LAST_COLUMN)`
    pub fn set_frozen_columns(&mut self, sheet: u32, frozen_columns: i32) -> Result<(), String> {
        if let Some(worksheet) = self.workbook.worksheets.get_mut(sheet as usize) {
            if frozen_columns < 0 {
                return Err("Frozen columns cannot be negative".to_string());
            }
            if frozen_columns >= LAST_COLUMN {
                return Err("Too many columns".to_string());
            }
            worksheet.frozen_columns = frozen_columns;
            Ok(())
        } else {
            Err("Invalid sheet".to_string())
        }
    }

    /// Returns the width of a column
    #[inline]
    pub fn get_column_width(&self, sheet: u32, column: i32) -> Result<f64, String> {
        self.workbook.worksheet(sheet)?.get_column_width(column)
    }

    /// Sets the width of a column
    #[inline]
    pub fn set_column_width(&mut self, sheet: u32, column: i32, width: f64) -> Result<(), String> {
        self.workbook
            .worksheet_mut(sheet)?
            .set_column_width(column, width)
    }

    /// Sets whether a column is hidden
    #[inline]
    pub fn set_column_hidden(
        &mut self,
        sheet: u32,
        column: i32,
        hidden: bool,
    ) -> Result<(), String> {
        self.workbook
            .worksheet_mut(sheet)?
            .set_column_hidden(column, hidden)
    }

    /// Sets whether a row is hidden
    #[inline]
    pub fn set_row_hidden(&mut self, sheet: u32, row: i32, hidden: bool) -> Result<(), String> {
        self.workbook
            .worksheet_mut(sheet)?
            .set_row_hidden(row, hidden)
    }

    /// Returns whether a column is hidden
    #[inline]
    pub fn is_column_hidden(&self, sheet: u32, column: i32) -> Result<bool, String> {
        self.workbook.worksheet(sheet)?.is_column_hidden(column)
    }

    /// Returns whether a row is hidden
    #[inline]
    pub fn is_row_hidden(&self, sheet: u32, row: i32) -> Result<bool, String> {
        self.workbook.worksheet(sheet)?.is_row_hidden(row)
    }

    /// Returns the height of a row
    #[inline]
    pub fn get_row_height(&self, sheet: u32, row: i32) -> Result<f64, String> {
        self.workbook.worksheet(sheet)?.row_height(row)
    }

    /// Sets the height of a row
    #[inline]
    pub fn set_row_height(&mut self, sheet: u32, column: i32, height: f64) -> Result<(), String> {
        self.workbook
            .worksheet_mut(sheet)?
            .set_row_height(column, height)
    }

    /// Adds a new defined name.
    /// If scope is None it is a global defined name, otherwise it is local to the sheet with index scope.
    pub fn new_defined_name(
        &mut self,
        name: &str,
        scope: Option<u32>,
        formula: &str,
    ) -> Result<(), String> {
        let sheet_id = self.is_valid_defined_name(name, scope, formula)?;
        // Defined-name formulas are stored internally in English so they keep
        // working when the user switches language/locale.
        let context = self.defined_name_context();
        let internal_formula = self.user_name_to_internal(formula, &context)?;
        self.put_defined_name(name, sheet_id, internal_formula);
        Ok(())
    }

    /// Gives back a name that was there, with the formula it held as it was stored.
    pub(crate) fn restore_defined_name(
        &mut self,
        name: &str,
        scope: Option<u32>,
        formula: &str,
    ) -> Result<(), String> {
        let sheet_id = match scope {
            Some(index) => Some(self.workbook.worksheet(index)?.sheet_id),
            None => None,
        };
        self.put_defined_name(name, sheet_id, formula.to_string());
        Ok(())
    }

    fn put_defined_name(&mut self, name: &str, sheet_id: Option<u32>, formula: String) {
        self.workbook.defined_names.push(DefinedName {
            name: name.to_string(),
            formula,
            sheet_id,
        });
        self.reset_parsed_structures();
    }

    /// The context used to parse/stringify defined-name formulas. Defined names
    /// have no natural anchor cell, so we use the first worksheet's A1.
    pub(crate) fn defined_name_context(&self) -> CellReferenceRC {
        CellReferenceRC {
            sheet: self
                .workbook
                .worksheets
                .first()
                .map(|ws| ws.get_name())
                .unwrap_or_else(|| "Sheet1".to_string()),
            row: 1,
            column: 1,
        }
    }

    /// Validates if a defined name can be created
    pub fn is_valid_defined_name(
        &mut self,
        name: &str,
        scope: Option<u32>,
        formula: &str,
    ) -> Result<Option<u32>, String> {
        if !is_valid_identifier(name) {
            return Err("Name: Invalid defined name".to_string());
        }
        let name_upper = name.to_uppercase();
        let defined_names = &self.workbook.defined_names;
        let sheet_id = match scope {
            Some(index) => match self.workbook.worksheet(index) {
                Ok(ws) => Some(ws.sheet_id),
                Err(_) => return Err("Scope: Invalid sheet index".to_string()),
            },
            None => None,
        };
        // if the defined name already exist return error
        for df in defined_names {
            if df.name.to_uppercase() == name_upper && df.sheet_id == sheet_id {
                return Err("Name: Defined name already exists".to_string());
            }
        }

        // Make sure the formula is valid — accept cell/range references, a constant, a formula
        // that names the sheets it reads OR a LAMBDA definition.
        let is_reference =
            common::ParsedReference::parse_reference_formula(None, formula, self.locale, |name| {
                self.get_sheet_index_by_name(name)
            })
            .is_ok();

        if !is_reference {
            // Try the full parser to see if it is a formula or a LAMBDA definition.
            // Defined-name formulas may carry a leading '='; strip it before parsing.
            use crate::expressions::types::CellReferenceRC;
            let formula_body = formula.strip_prefix('=').unwrap_or(formula);
            let dummy_ref = CellReferenceRC {
                sheet: self
                    .workbook
                    .worksheets
                    .first()
                    .map(|ws| ws.get_name())
                    .unwrap_or_else(|| "Sheet1".to_string()),
                row: 1,
                column: 1,
            };
            // Accept the formula whether it is written in the active language
            // or already in the internal English form (e.g. generated by
            // undo/redo or cut & paste).
            let mut node = self.parser.parse(formula_body, &dummy_ref);
            if let Node::ParseErrorKind { .. } = node {
                node = self.parse_internal_formula(formula_body, &dummy_ref);
            }
            let is_valid = match node.without_parentheses() {
                Node::LambdaDefKind { .. } => matches!(node, Node::LambdaDefKind { .. }),
                _ => can_be_a_name(&node),
            };
            if !is_valid {
                return Err("Formula: Invalid defined name formula".to_string());
            }
        }

        Ok(sheet_id)
    }

    /// Delete defined name of name and scope
    pub fn delete_defined_name(&mut self, name: &str, scope: Option<u32>) -> Result<(), String> {
        let name_upper = name.to_uppercase();
        let defined_names = &self.workbook.defined_names;
        let sheet_id = match scope {
            Some(index) => Some(self.workbook.worksheet(index)?.sheet_id),
            None => None,
        };
        let mut index = None;
        for (i, df) in defined_names.iter().enumerate() {
            if df.name.to_uppercase() == name_upper && df.sheet_id == sheet_id {
                index = Some(i);
            }
        }
        if let Some(i) = index {
            self.workbook.defined_names.remove(i);
            self.reset_parsed_structures();
            Ok(())
        } else {
            Err("Defined name not found".to_string())
        }
    }

    /// Update defined name
    pub fn update_defined_name(
        &mut self,
        name: &str,
        scope: Option<u32>,
        new_name: &str,
        new_scope: Option<u32>,
        new_formula: &str,
    ) -> Result<(), String> {
        // Defined-name formulas are stored internally in English.
        let context = self.defined_name_context();
        let internal_formula = self.user_name_to_internal(new_formula, &context)?;
        self.replace_defined_name(name, scope, new_name, new_scope, internal_formula, None)
            .map(|_| ())
    }

    /// As [Model::update_defined_name], with the formula as it is stored. Returns what it wrote
    /// again because it read a name that is renamed, as it was. Undoing a rename gives that as
    /// `renamed`, to be put back instead.
    pub(crate) fn replace_defined_name(
        &mut self,
        name: &str,
        scope: Option<u32>,
        new_name: &str,
        new_scope: Option<u32>,
        mut internal_formula: String,
        renamed: Option<&RenamedTexts>,
    ) -> Result<RenamedTexts, String> {
        // A file can hold names this check refuses, and they have to follow their cells.
        if new_name != name && !is_valid_identifier(new_name) {
            return Err("Name: Invalid defined name".to_string());
        };
        let name_upper = name.to_uppercase();
        let new_name_upper = new_name.to_uppercase();

        if name_upper != new_name_upper || scope != new_scope {
            for key in self.parsed_defined_names.keys() {
                if key.1.to_uppercase() == new_name_upper && key.0 == new_scope {
                    return Err("Name: Defined name already exists".to_string());
                }
            }
        }
        let defined_names = &self.workbook.defined_names;
        let sheet_id = match scope {
            Some(index) => Some(
                self.workbook
                    .worksheet(index)
                    .map_err(|_| "Scope: Invalid sheet index")?
                    .sheet_id,
            ),
            None => None,
        };

        let new_sheet_id = match new_scope {
            Some(index) => Some(
                self.workbook
                    .worksheet(index)
                    .map_err(|_| "Scope: Invalid sheet index")?
                    .sheet_id,
            ),
            None => None,
        };

        let mut index = None;
        for (i, df) in defined_names.iter().enumerate() {
            if df.name.to_uppercase() == name_upper && df.sheet_id == sheet_id {
                index = Some(i);
            }
        }
        if let Some(i) = index {
            let is_renamed = self.workbook.defined_names[i].name != new_name;
            let written = match renamed {
                Some(renamed) => {
                    self.undo_rename(renamed)?;
                    RenamedTexts::default()
                }
                None if is_renamed => {
                    self.check_reads_the_same(name, scope, new_name, &internal_formula)?;
                    internal_formula =
                        self.rename_in_its_formula(internal_formula, name, scope, new_name);
                    RenamedTexts {
                        names: self.rename_in_names(i, name, scope, new_name),
                        formulas: self.rename_in_cells(name, scope, new_name),
                    }
                }
                None => RenamedTexts::default(),
            };
            if let Some(df) = self.workbook.defined_names.get_mut(i) {
                df.name = new_name.to_string();
                df.sheet_id = new_sheet_id;
                df.formula = internal_formula;
                self.reset_parsed_structures();
            }
            Ok(written)
        } else {
            Err("Defined name not found".to_string())
        }
    }
    /// Returns the style object of a column, if any
    pub fn get_column_style(&self, sheet: u32, column: i32) -> Result<Option<Style>, String> {
        if let Some(worksheet) = self.workbook.worksheets.get(sheet as usize) {
            let cols = &worksheet.cols;
            for col in cols {
                if column >= col.min && column <= col.max {
                    if let Some(style_index) = col.style {
                        let style = self.workbook.styles.get_style(style_index)?;
                        return Ok(Some(style));
                    }
                    return Ok(None);
                }
            }
            Ok(None)
        } else {
            Err("Invalid sheet".to_string())
        }
    }

    /// Returns the style object of a row, if any
    pub fn get_row_style(&self, sheet: u32, row: i32) -> Result<Option<Style>, String> {
        if let Some(worksheet) = self.workbook.worksheets.get(sheet as usize) {
            match worksheet.row_entry(row) {
                Some(r) => Ok(Some(self.workbook.styles.get_style(r.s)?)),
                None => Ok(None),
            }
        } else {
            Err("Invalid sheet".to_string())
        }
    }

    /// Sets a column with style
    pub fn set_column_style(
        &mut self,
        sheet: u32,
        column: i32,
        style: &Style,
    ) -> Result<(), String> {
        let style_index = self.workbook.styles.get_style_index_or_create(style);
        self.workbook
            .worksheet_mut(sheet)?
            .set_column_style(column, style_index)
    }

    /// Sets a row with style
    pub fn set_row_style(&mut self, sheet: u32, row: i32, style: &Style) -> Result<(), String> {
        let style_index = self.workbook.styles.get_style_index_or_create(style);
        self.workbook
            .worksheet_mut(sheet)?
            .set_row_style(row, style_index)
    }

    /// Deletes the style of a column if the is any
    pub fn delete_column_style(&mut self, sheet: u32, column: i32) -> Result<(), String> {
        self.workbook
            .worksheet_mut(sheet)?
            .delete_column_style(column)
    }

    /// Deletes the style of a row if there is any
    pub fn delete_row_style(&mut self, sheet: u32, row: i32) -> Result<(), String> {
        self.workbook.worksheet_mut(sheet)?.delete_row_style(row)
    }

    /// Sets the locale of the model
    pub fn set_locale(&mut self, locale_id: &str) -> Result<(), String> {
        let locale = match get_locale(locale_id) {
            Ok(l) => l,
            Err(_) => return Err(format!("Invalid locale: {locale_id}")),
        };
        self.parser.set_locale(locale);
        self.locale = locale;
        self.workbook.settings.locale = locale_id.to_string();
        self.evaluate();
        Ok(())
    }

    /// Sets the timezone of the model
    pub fn set_timezone(&mut self, timezone: &str) -> Result<(), String> {
        let tz = match Tz::parse(timezone) {
            Ok(tz) => tz,
            Err(_) => return Err(format!("Invalid timezone: {}", timezone)),
        };
        self.tz = tz;
        self.workbook.settings.tz = timezone.to_string();
        self.evaluate();
        Ok(())
    }

    /// Sets the language
    pub fn set_language(&mut self, language_id: &str) -> Result<(), String> {
        let language = match get_language(language_id) {
            Ok(l) => l,
            Err(_) => return Err(format!("Invalid language: {language_id}")),
        };
        self.parser.set_language(language);
        self.language = language;
        Ok(())
    }

    /// Gets the current language
    pub fn get_language(&self) -> String {
        self.language.code.clone()
    }

    /// Gets the timezone of the model
    pub fn get_timezone(&self) -> String {
        self.workbook.settings.tz.clone()
    }

    /// Gets the locale of the model
    pub fn get_locale(&self) -> String {
        self.workbook.settings.locale.clone()
    }

    /// Gets the formatting settings based on the locale
    pub fn get_fmt_settings(&self) -> FmtSettings {
        let day_example = 46006.0; // December 15, 2025
        let currency = self.locale.currency.iso.clone();
        let currency_symbol = &self.locale.currency.symbol;
        // "M/d/yy"
        let short_date = &self.locale.dates.date_formats.short;
        // "M/d/yyyy"
        let long_date = &self.locale.dates.date_formats.long;
        let short_date_example = format_number(day_example, short_date, self.locale).text;
        let long_date_example = format_number(day_example, long_date, self.locale).text;
        // Number format ("#,##0.###")
        // The CLDR formats are a bit different than Excel's
        // let number_fmt = self.locale.numbers.decimal_formats.standard.clone();
        // "#,##0.00 ¤" Currency format might have weird spaces
        let currency_format_template = &self.locale.numbers.currency_formats.standard;
        let currency_format = currency_format_template
            .replace("¤", &format!("\"{}\"", currency_symbol))
            .replace(" ", " ");

        let number_fmt = "#,##0.00".to_string();
        let number_example = format_number(1234.567, &number_fmt, self.locale).text;
        FmtSettings {
            currency,
            currency_format,
            short_date: short_date.clone(),
            long_date: long_date.clone(),
            short_date_example,
            long_date_example,
            number_fmt,
            number_example,
        }
    }

    /// Replaces the table definitions the formula parser resolves structured references against
    /// without changing `self.workbook.tables`. Formulas store a structured reference as its
    /// text, so the shared formulas whose reading may change with the tables that changed are
    /// parsed again, and defined names too when one holds a formula. Returns those shared
    /// formulas, `(sheet, indices)`, and the ones that use a name when a name may read them:
    /// the cells holding them must be evaluated again, which is left to the caller.
    pub fn set_parser_tables(&mut self, tables: HashMap<String, Table>) -> Vec<(u32, Vec<i32>)> {
        let old = self.parser.tables();
        if old == &tables {
            return Vec::new();
        }
        // Every definition that left, came or differs, from before and after.
        let changed: Vec<&Table> = old
            .iter()
            .filter(|(name, table)| tables.get(*name) != Some(*table))
            .chain(
                tables
                    .iter()
                    .filter(|(name, table)| old.get(*name) != Some(*table)),
            )
            .map(|(_, table)| table)
            .collect();
        let sheets = self.workbook.get_worksheet_names();
        let sheets_gone = changed
            .iter()
            .any(|table| !sheets.contains(&table.sheet_name));
        let changed: Vec<String> = changed
            .iter()
            .map(|table| table.name.to_lowercase())
            .collect();
        self.parser.set_tables(tables);

        let is_changed = |name: &str| {
            let name = name.to_lowercase();
            changed.iter().any(|table| *table == name)
        };
        let locale = self.locale;
        let language = self.language;
        self.parser.set_locale(get_default_locale());
        self.parser.set_language(get_default_language());
        self.parser.set_lexer_mode(LexerMode::R1C1);
        let mut reparsed = Vec::new();
        for (sheet, worksheet) in self.workbook.worksheets.iter().enumerate() {
            let Some(parsed) = self.parsed_formulas.get_mut(sheet) else {
                continue;
            };
            let indices: Vec<usize> = parsed
                .iter()
                .enumerate()
                .filter(|(_, (node, _))| may_read_tables(node, &is_changed, sheets_gone))
                .map(|(index, _)| index)
                .collect();
            if indices.is_empty() {
                continue;
            }
            let cell_reference = CellReferenceRC {
                sheet: worksheet.get_name(),
                row: 1,
                column: 1,
            };
            let parsed = Arc::make_mut(parsed);
            for &index in &indices {
                let (Some(formula), Some(entry)) =
                    (worksheet.shared_formulas.get(index), parsed.get_mut(index))
                else {
                    continue;
                };
                let node = self.parser.parse(formula, &cell_reference);
                let static_result = run_static_analysis_on_node(&node);
                *entry = (node, static_result);
            }
            reparsed.push((sheet as u32, indices.iter().map(|&i| i as i32).collect()));
        }
        self.parser.set_lexer_mode(LexerMode::A1);
        self.parser.set_locale(locale);
        self.parser.set_language(language);
        let has_formula = self.parsed_defined_names.values().any(|name| {
            matches!(
                name,
                ParsedDefinedName::LambdaDefinition(..)
                    | ParsedDefinedName::Formula(_)
                    | ParsedDefinedName::InvalidDefinedNameFormula
            )
        });
        if has_formula {
            let names_read_them = self.names_may_read_tables(&is_changed, sheets_gone);
            self.parse_defined_names();
            if names_read_them {
                self.add_formulas_using_names(&mut reparsed);
            }
        }
        reparsed
    }

    /// The cells holding the shared formulas listed, `(sheet, indices)`, as
    /// [Model::set_parser_tables] returns them.
    pub fn cells_with_formulas(&self, formulas: &[(u32, Vec<i32>)]) -> Vec<(u32, i32, i32)> {
        let mut cells = Vec::new();
        for (sheet, indices) in formulas {
            let Ok(worksheet) = self.workbook.worksheet(*sheet) else {
                continue;
            };
            let indices: HashSet<i32> = indices.iter().copied().collect();
            for (row, column, cell) in worksheet.sheet_data.iter() {
                if cell.get_formula().is_some_and(|f| indices.contains(&f)) {
                    cells.push((*sheet, row, column));
                }
            }
        }
        cells
    }

    /// The table definitions the formula parser resolves structured references against.
    pub fn parser_tables(&self) -> &HashMap<String, Table> {
        self.parser.tables()
    }

    /// Hands the next row or column insert or delete the tables it carries along, each to the
    /// range it covers after the edit: structured references to them keep their text, and the
    /// parser reads them at those ranges. Only such an edit takes them, so a caller sets them
    /// right before it and clears them, with empty moves, if it did not run.
    pub fn carry_tables(&mut self, table_moves: TableMoves) {
        self.table_moves = (!table_moves.is_empty()).then_some(table_moves);
    }

    /// As [Model::set_parser_tables], for a caller that drops tables the formulas still read,
    /// such as after a row or column edit a table could not follow: each formula that names a
    /// table the parser knows and `tables` lacks is first written as the ranges it reads, so
    /// it keeps reading the same cells, and so is each defined name. Formulas must have been
    /// parsed against the parser's current tables at the cells they are in now. The shared
    /// formulas returned include those the cells now point at.
    pub fn set_parser_tables_keeping_dropped_reads(
        &mut self,
        tables: HashMap<String, Table>,
    ) -> Vec<(u32, Vec<i32>)> {
        let dropped: Vec<String> = self
            .parser
            .tables()
            .keys()
            .filter(|name| !tables.contains_key(*name))
            .cloned()
            .collect();
        let mut written = Vec::new();
        if !dropped.is_empty() {
            let keeps = |name: &str| !dropped.iter().any(|gone| gone == name);
            self.write_ranges_in_names(&keeps);
            for sheet in 0..self.workbook.worksheets.len() {
                let indices = self.write_ranges_for_tables(sheet, &keeps);
                if !indices.is_empty() {
                    written.push((sheet as u32, indices));
                }
            }
        }
        let mut reparsed = self.set_parser_tables(tables);
        reparsed.extend(written);
        reparsed
    }

    // Points every cell of the sheet at `sheet` whose formula names a table `keeps` refuses at
    // that formula written with the ranges it reads. The shared formula itself stays as it
    // is: cells kept by the undo history may still point at it.
    fn write_ranges_for_tables(&mut self, sheet: usize, keeps: &dyn Fn(&str) -> bool) -> Vec<i32> {
        let (Some(worksheet), Some(parsed)) = (
            self.workbook.worksheets.get_mut(sheet),
            self.parsed_formulas.get_mut(sheet),
        ) else {
            return Vec::new();
        };
        let mut written = Vec::new();
        for (index, ((node, _), stored)) in
            parsed.iter().zip(&worksheet.shared_formulas).enumerate()
        {
            if !has_structured_reference(node) {
                continue;
            }
            let mut node = node.clone();
            forget_structured_references(&mut node, keeps);
            let text = to_rc_format(&node);
            if &text != stored {
                written.push((index as i32, text, node));
            }
        }
        if written.is_empty() {
            return Vec::new();
        }
        let parsed = Arc::make_mut(parsed);
        let mut moved_to = HashMap::with_capacity(written.len());
        for (index, text, node) in written {
            let at = match worksheet.shared_formulas.iter().position(|f| *f == text) {
                Some(at) => at,
                None => {
                    let static_result = run_static_analysis_on_node(&node);
                    worksheet.shared_formulas.push(text);
                    parsed.push((node, static_result));
                    worksheet.shared_formulas.len() - 1
                }
            };
            moved_to.insert(index, at as i32);
        }
        let cells: Vec<(i32, i32, i32)> = worksheet
            .sheet_data
            .iter()
            .filter_map(|(row, column, cell)| {
                let at = moved_to.get(&cell.get_formula()?)?;
                Some((row, column, *at))
            })
            .collect();
        for (row, column, at) in cells {
            if let Some(cell) = worksheet.cell_mut(row, column) {
                cell.set_formula(at);
            }
        }
        moved_to.into_values().collect()
    }

    /// Cycles the references touched by the cursor through the four
    /// absolute/relative states, Excel F4 style: A1 -> $A$1 -> A$1 -> $A1 -> A1.
    /// Returns the new text together with the new cursor start and end.
    ///
    /// Given cycle_reference("=A1", 3, 3) returns ("=$A$1", 5, 5)
    pub fn cycle_reference(
        &self,
        value: &str,
        start: usize,
        end: usize,
    ) -> Result<(String, i32, i32), String> {
        crate::expressions::lexer::util::cycle_reference(
            value,
            start,
            end,
            self.locale,
            self.language,
        )
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::CellReferenceIndex as CellReference;
    use crate::{test::util::new_empty_model, types::Cell};

    #[test]
    fn test_cell_reference_to_string() {
        let model = new_empty_model();
        let reference = CellReference {
            sheet: 0,
            row: 32,
            column: 16,
        };
        assert_eq!(
            model.cell_reference_to_string(&reference),
            Ok("Sheet1!P32".to_string())
        )
    }

    #[test]
    fn test_cell_reference_to_string_invalid_worksheet() {
        let model = new_empty_model();
        let reference = CellReference {
            sheet: 10,
            row: 1,
            column: 1,
        };
        assert_eq!(
            model.cell_reference_to_string(&reference),
            Err("Invalid sheet index".to_string())
        )
    }

    #[test]
    fn test_cell_reference_to_string_invalid_column() {
        let model = new_empty_model();
        let reference = CellReference {
            sheet: 0,
            row: 1,
            column: 20_000,
        };
        assert_eq!(
            model.cell_reference_to_string(&reference),
            Err("Invalid column".to_string())
        )
    }

    #[test]
    fn test_cell_reference_to_string_invalid_row() {
        let model = new_empty_model();
        let reference = CellReference {
            sheet: 0,
            row: 2_000_000,
            column: 1,
        };
        assert_eq!(
            model.cell_reference_to_string(&reference),
            Err("Invalid row".to_string())
        )
    }

    #[test]
    fn test_get_cell() {
        let mut model = new_empty_model();
        model._set("A1", "35");
        model._set("A2", "");
        let worksheet = model.workbook.worksheet(0).expect("Invalid sheet");

        assert_eq!(
            worksheet.cell(1, 1),
            Some(&Cell::NumberCell { v: 35.0, s: 0 })
        );

        // Clears the content of A2 but not the style
        assert_eq!(worksheet.cell(2, 1), Some(&Cell::EmptyCell { s: 0 }));
        assert_eq!(worksheet.cell(3, 1), None)
    }

    #[test]
    fn test_get_cell_invalid_sheet() {
        let model = new_empty_model();
        assert_eq!(
            model.workbook.worksheet(5),
            Err("Invalid sheet index".to_string()),
        )
    }

    #[test]
    fn test_update_cell_with_sign_prefixed_formulas() {
        let mut model = new_empty_model();

        let update_result = model.update_cell_with_formula(0, 1, 1, "-A2*2".to_string());
        model.evaluate();
        assert_eq!(update_result, Ok(()));
        assert_eq!(model._get_formula("A1"), *"=-A2*2");
    }

    #[test]
    fn test_set_parser_tables_updates_structured_references_and_display() {
        use std::collections::HashMap;

        use crate::expressions::types::CellReferenceRC;
        use crate::types::{FormulaValue, Table, TableColumn, TableStyleInfo};
        use crate::UserModel;

        let table = Table {
            name: "Sales".to_string(),
            display_name: "Sales".to_string(),
            sheet_name: "Sheet1".to_string(),
            reference: "B4:C6".to_string(),
            totals_row_count: 0,
            header_row_count: 1,
            header_row_dxf_id: None,
            data_dxf_id: None,
            totals_row_dxf_id: None,
            columns: vec![
                TableColumn {
                    id: 1,
                    name: "Item".to_string(),
                    totals_row_label: None,
                    header_row_dxf_id: None,
                    data_dxf_id: None,
                    totals_row_dxf_id: None,
                    totals_row_function: None,
                },
                TableColumn {
                    id: 2,
                    name: "Price".to_string(),
                    totals_row_label: None,
                    header_row_dxf_id: None,
                    data_dxf_id: None,
                    totals_row_dxf_id: None,
                    totals_row_function: None,
                },
            ],
            style_info: TableStyleInfo {
                name: None,
                show_first_column: false,
                show_last_column: false,
                show_row_stripes: true,
                show_column_stripes: false,
            },
            has_filters: false,
        };

        let mut model = new_empty_model();
        model._set("C5", "10");
        model._set("C6", "20");

        let mut tables = HashMap::new();
        tables.insert("Sales".to_string(), table);
        model.set_parser_tables(tables);
        assert!(model.workbook.tables.is_empty());

        model._set("A1", "=SUM(Sales[Price])");
        model.evaluate();
        assert_eq!(model._get_text("A1"), "30");

        let context = CellReferenceRC {
            sheet: "Sheet1".to_string(),
            row: 1,
            column: 1,
        };
        assert_eq!(
            model.internal_formula_to_display("=SUM(Sales[Price])", &context),
            "=SUM(Sales[Price])"
        );

        let mut user = UserModel::from_model(model);
        user.set_parser_tables(HashMap::new());
        let stored = user
            .get_model()
            .workbook
            .worksheet(0)
            .expect("sheet 0")
            .cell(1, 1)
            .expect("cell A1");
        assert!(matches!(
            stored.formula_value(),
            Some(FormulaValue::Error(_))
        ));
        assert_eq!(
            user.get_model()
                .internal_formula_to_display("=SUM(Sales[Price])", &context),
            "=SUM(Sales[Price])"
        );
        user.set_user_input(0, 1, 2, "=SUM(Sales[Price])")
            .expect("set B1");
        let cell = user
            .get_model()
            .workbook
            .worksheet(0)
            .expect("sheet 0")
            .cell(1, 2)
            .expect("cell B1");
        assert!(matches!(cell.formula_value(), Some(FormulaValue::Error(_))));
    }

    // The table Sales of Sheet1 over `reference`: a header row and a column Price.
    fn price_tables_at(reference: &str) -> std::collections::HashMap<String, crate::types::Table> {
        use crate::types::{Table, TableColumn, TableStyleInfo};

        let table = Table {
            name: "Sales".to_string(),
            display_name: "Sales".to_string(),
            sheet_name: "Sheet1".to_string(),
            reference: reference.to_string(),
            totals_row_count: 0,
            header_row_count: 1,
            header_row_dxf_id: None,
            data_dxf_id: None,
            totals_row_dxf_id: None,
            columns: vec![TableColumn {
                id: 1,
                name: "Price".to_string(),
                ..Default::default()
            }],
            style_info: TableStyleInfo::default(),
            has_filters: false,
        };
        std::collections::HashMap::from([("Sales".to_string(), table)])
    }

    // A formula typed like one already stored shares its parsed form, so moving the table
    // must parse the stored one again or the new one reads where the table was.
    #[test]
    fn test_set_parser_tables_moves_stored_structured_references() {
        let mut model = new_empty_model();
        model._set("C2", "10");
        model._set("C3", "20");
        model._set("C6", "100");
        model._set("C7", "200");
        model.set_parser_tables(price_tables_at("C1:C3"));
        model._set("A1", "=SUM(Sales[Price])");
        model.evaluate();
        assert_eq!(model._get_text("A1"), "30");

        model.set_parser_tables(price_tables_at("C5:C7"));
        model.evaluate();
        assert_eq!(model._get_text("A1"), "300");
        model._set("A2", "=SUM(Sales[Price])");
        model.evaluate();
        assert_eq!(model._get_text("A2"), "300");
        assert_eq!(model._get_formula("A2"), "=SUM(Sales[Price])");
    }

    // Moving one table parses again only the formulas naming it, and the user model
    // evaluates what depends on them instead of the whole workbook.
    #[test]
    fn test_set_parser_tables_parses_again_only_formulas_naming_changed_tables() {
        use crate::UserModel;

        let mut tables = price_tables_at("C1:C3");
        let mut other = tables["Sales"].clone();
        other.name = "Other".to_string();
        other.display_name = "Other".to_string();
        other.reference = "F1:F3".to_string();
        tables.insert("Other".to_string(), other);
        let mut moved = tables.clone();
        if let Some(sales) = moved.get_mut("Sales") {
            sales.reference = "C5:C7".to_string();
        }

        let mut model = new_empty_model();
        model._set("C2", "10");
        model._set("C6", "100");
        model._set("F2", "7");
        model.set_parser_tables(tables);
        model._set("A1", "=SUM(Sales[Price])");
        model._set("A2", "=SUM(Other[Price])");
        model._set("A3", "=A1+1");
        model._set("A4", "=1+1");
        let mut user = UserModel::from_model(model);
        user.evaluate();
        assert_eq!(user.get_model()._get_text("A3"), "11");

        let full = user.get_model().full_evaluations();
        user.set_parser_tables(moved.clone());
        assert_eq!(user.get_model().full_evaluations(), full);
        assert_eq!(user.get_model()._get_text("A1"), "100");
        assert_eq!(user.get_model()._get_text("A2"), "7");
        assert_eq!(user.get_model()._get_text("A3"), "101");

        let mut model = new_empty_model();
        model.set_parser_tables(price_tables_at("C1:C3"));
        model._set("A1", "=SUM(Sales[Price])");
        model._set("A4", "=1+1");
        let reparsed = model.set_parser_tables(price_tables_at("C5:C7"));
        assert_eq!(model.cells_with_formulas(&reparsed), vec![(0, 1, 1)]);
    }

    // A file without the table cannot hold a name that reads it by its name.
    #[test]
    fn test_defined_names_hold_no_table_that_was_dropped() {
        let mut model = new_empty_model();
        model.set_parser_tables(price_tables_at("C5:C7"));
        model
            .new_defined_name("Named", None, "=Sales[Price]")
            .expect("name of a table");
        model
            .new_defined_name("Prices", None, "Sheet1!$C$6:$C$7")
            .expect("name");
        let stored = model.workbook.defined_names[1].formula.clone();

        model.set_parser_tables_keeping_dropped_reads(std::collections::HashMap::new());
        let names = &model.workbook.defined_names;
        assert_eq!(names.len(), 2);
        assert_eq!(names[0].formula, "=Sheet1!$C$6:$C$7");
        assert_eq!(names[1].formula, stored);
    }

    #[test]
    fn test_rename_sheet_keeps_the_parser_tables() {
        let mut model = new_empty_model();
        model._set("C6", "100");
        model._set("C7", "200");
        model.set_parser_tables(price_tables_at("C5:C7"));
        assert!(model.workbook.tables.is_empty());
        model._set("A1", "=SUM(Sales[Price])");
        model.evaluate();
        assert_eq!(model._get_text("A1"), "300");

        model.rename_sheet("Sheet1", "Data").expect("rename");
        model.evaluate();
        assert_eq!(model._get_text("A1"), "300");
        assert_eq!(model._get_formula("A1"), "=SUM(Sales[Price])");
    }

    #[test]
    fn test_dropped_parser_tables_leave_their_ranges_in_formulas() {
        let mut model = new_empty_model();
        model._set("C6", "100");
        model._set("C7", "200");
        model.set_parser_tables(price_tables_at("C5:C7"));
        model._set("E1", "=SUM(Sales[Price])");
        model._set("E2", "=SUM(Sales[Price])");
        model._set("E3", "=SUM(C6:C7)");
        model.evaluate();

        model.set_parser_tables_keeping_dropped_reads(std::collections::HashMap::new());
        model.evaluate();
        for cell in ["E1", "E2"] {
            assert_eq!(model._get_formula(cell), "=SUM($C$6:$C$7)", "{cell}");
            assert_eq!(model._get_text(cell), "300", "{cell}");
        }
        assert_eq!(model._get_formula("E3"), "=SUM(C6:C7)");
        // Cells the undo history keeps may still point at the formula that named the table.
        let shared = &model
            .workbook
            .worksheet(0)
            .expect("sheet 0")
            .shared_formulas;
        assert!(
            shared.iter().any(|f| f == "SUM(Sales[Price])"),
            "{shared:?}"
        );

        model._set("E4", "=SUM(Sales[Price])");
        model.evaluate();
        assert!(model._get_text("E4").starts_with('#'));
    }

    // Undoing an edit after which the table left the parser writes the formula back before
    // the table returns, so it must not be read again then: its `B1` would be lost.
    #[test]
    fn test_undo_restores_structured_formulas_while_the_table_is_away() {
        use crate::UserModel;

        let mut model = new_empty_model();
        model._set("B1", "1");
        model._set("C6", "100");
        model._set("C7", "200");
        model.workbook.tables = price_tables_at("C5:C7");
        model.set_parser_tables(price_tables_at("C5:C7"));
        model._set("E1", "=SUM(Sales[Price])+B1");
        model.evaluate();
        assert_eq!(model._get_text("E1"), "301");

        let mut user = UserModel::from_model(model);
        user.insert_rows(0, 3, 2).expect("insert rows");
        user.set_parser_tables(std::collections::HashMap::new());
        user.undo().expect("undo");
        user.set_parser_tables(price_tables_at("C5:C7"));
        assert_eq!(user.get_model()._get_formula("E1"), "=SUM(Sales[Price])+B1");
        assert_eq!(user.get_model()._get_text("E1"), "301");
    }

    // Excel keeps a structured reference as written when a row edit grows its table, also
    // from a row inserted at the first data row, which a range written instead would miss.
    #[test]
    fn test_row_edit_carrying_a_table_keeps_its_structured_references() {
        use crate::expressions::parser::structured_reference::TableMoves;
        use crate::UserModel;

        let mut model = new_empty_model();
        model._set("B6", "1");
        model._set("C6", "100");
        model._set("C7", "200");
        model.workbook.tables = price_tables_at("C5:C7");
        model.set_parser_tables(price_tables_at("C5:C7"));
        model._set("E1", "=SUM(Sales[Price])+B6");
        model._set("E2", "=SUM(Sales[[#All],[Price]])");
        model._set("E3", "=SUM(C6:C7)");
        model.evaluate();
        assert_eq!(model._get_text("E1"), "301");

        let mut user = UserModel::from_model(model);
        let mut moves = TableMoves::default();
        moves.insert("SALES", "C5:C8".to_string());
        user.carry_tables(moves);
        user.insert_rows(0, 6, 1).expect("insert rows");
        let shown = |user: &UserModel, cell: &str| {
            let model = user.get_model();
            (model._get_formula(cell), model._get_text(cell))
        };
        let inserted = [
            ("=SUM(Sales[Price])+B7".to_string(), "301".to_string()),
            ("=SUM(Sales[[#All],[Price]])".to_string(), "300".to_string()),
            ("=SUM(C7:C8)".to_string(), "300".to_string()),
        ];
        let after_insert = |user: &UserModel| ["E1", "E2", "E3"].map(|cell| shown(user, cell));
        assert_eq!(after_insert(&user), inserted);
        assert!(user.get_model().table_moves.is_none());

        user.set_user_input(0, 6, 3, "5").expect("set C6");
        assert_eq!(user.get_model()._get_text("E1"), "306");
        assert_eq!(user.get_model()._get_text("E3"), "300");

        user.undo().expect("undo C6");
        user.undo().expect("undo insert");
        user.set_parser_tables(price_tables_at("C5:C7"));
        assert_eq!(
            shown(&user, "E1"),
            ("=SUM(Sales[Price])+B6".to_string(), "301".to_string())
        );
        assert_eq!(
            shown(&user, "E3"),
            ("=SUM(C6:C7)".to_string(), "300".to_string())
        );

        user.redo().expect("redo insert");
        assert_eq!(after_insert(&user), inserted);
        user.redo().expect("redo C6");
        assert_eq!(user.get_model()._get_text("E1"), "306");
    }

    // Without moves an edit writes the range a reference reads once it changes, as before.
    #[test]
    fn test_row_edit_carrying_no_table_writes_the_moved_range() {
        use crate::UserModel;

        let mut model = new_empty_model();
        model._set("C6", "100");
        model._set("C7", "200");
        model.workbook.tables = price_tables_at("C5:C7");
        model.set_parser_tables(price_tables_at("C5:C7"));
        model._set("E1", "=SUM(Sales[Price])");
        model.evaluate();

        let mut user = UserModel::from_model(model);
        user.insert_rows(0, 6, 1).expect("insert rows");
        assert_eq!(user.get_model()._get_formula("E1"), "=SUM($C$7:$C$8)");
        assert_eq!(user.get_model()._get_text("E1"), "300");
    }
}

use crate::expressions::{token::get_error_by_english_name, utils::parse_reference_a1};
use crate::functions::{
    one_value::{area_positions, one_value_rule},
    Function,
};

use super::{structured_reference::any_node, Node};

#[cfg(target_arch = "wasm32")]
use regex_lite as regex;

use regex::Regex;
use std::sync::OnceLock;

static RANGE_REFERENCE_REGEX: OnceLock<Regex> = OnceLock::new();

#[allow(clippy::expect_used)]
fn get_re() -> &'static Regex {
    RANGE_REFERENCE_REGEX
        .get_or_init(|| Regex::new(r":\$?[A-Z]*\$?[0-9]*$").expect("Regex is known to be valid"))
}

pub(crate) fn is_range_reference(s: &str) -> bool {
    get_re().is_match(s)
}

/*

# NOTES on the Implicit Intersection operator: @

 Sometimes we obtain a range where we expected a single argument. This can happen:

 * As an argument of a function, eg: `SIN(A1:A5)`
 * As the result of a computation of a formula `=A1:A5`

 In previous versions of the Friendly Giant the spreadsheet engine would perform an operation called _implicit intersection_
 that tries to find a single cell within the range. It works by picking a cell in the range that is the same row or the same column
 as the cell. If there is just one we return that otherwise we return the `#REF!` error.

 Examples:

 * Siting on `C3` the formula `=D1:D5` will return `D3`
 * Sitting on `C3` the formula `=D:D` will return `D3`
 * Sitting on `C3` the formula `=A1:A7` will return `A3`
 * Sitting on `C3` the formula `=A5:A8` will return `#REF!`
 * Sitting on `C3` the formula `D1:G7` will return `#REF!`

 Today's version of the engine will result in a dynamic array spilling the result through several cells.
 To force the old behaviour we can use the _implicit intersection operator_: @

 * `=@A1:A7` or `=SIN(@A1:A7)

 When parsing formulas that come form old workbooks this is done automatically.
 We call this version of the II operator the _automatic_ II operator.

 We can also insert the II operator in places where before was impossible:

 * `=SUM(@A1:A7)`

 This formulas will not be compatible with old versions of the engine. The FG will stringify this as `=SUM(_xlfn.SIMPLE(A1:A7))`.
 */

/// Traverses the formula tree adding the implicit intersection operator in all arguments of functions that
/// expect a scalar but get a range.
///  * A:A => @A:A
///  * SIN(A1:D1) => SIN(@A1:D1)
///  * SUMPRODUCT(SIN(A1:D1)) stays as it is, see [`is_array_argument`]
///
/// Assumes formula return a scalar
pub fn add_implicit_intersection(node: &mut Node, add: bool) {
    intersect(node, Context::of_root(add), Names::Unknown, &mut Vec::new());
}

/// What a name that no defined name has stands for. One a file does not define may turn out to be
/// a range.
#[derive(Clone, Copy, PartialEq)]
enum Names {
    Unknown,
    /// As `Unknown`, for a formula that is typed or evaluated and not shown: a name that holds a
    /// formula, which may give several cells, takes an `@` too.
    Evaluated,
}

/// The variables of the LETs around a node, the innermost last, and whether each may hold a range or
/// an array: Excel gives an `@` to those alone.
type Variables = Vec<(String, bool)>;

/// How Excel reads a node of a plain formula, which depends on the arguments it is in.
#[derive(Clone, Copy, PartialEq)]
enum Context {
    /// One value: a range gives the cell in line with the formula's.
    Value,
    /// A reference argument, see [`is_reference_argument`]: a range alone is read whole, but one
    /// an operator computes on gives one value.
    Reference,
    /// A range is read whole, alone or as an operand.
    Vector,
    /// An array argument, see [`is_array_argument`]: everything is read whole.
    Array,
    /// A reference argument inside an array argument: what an operator computes on is read whole,
    /// `SUMPRODUCT(MAX((A1:A3=1)*B1:B3))`, but a function takes one cell,
    /// `SUMPRODUCT(MAX(ABS(@A1:A3)))`.
    ArrayReference,
}

impl Context {
    fn of_root(is_one_value: bool) -> Self {
        if is_one_value {
            Context::Value
        } else {
            Context::Vector
        }
    }

    fn of_argument(self, kind: &Function, index: usize, signatures: &[Signature]) -> Self {
        match (self, signatures.get(index)) {
            _ if is_array_argument(kind, index) => Context::Array,
            // Deliberate Excel quirk: inside SUMPRODUCT too, `SUMPRODUCT(LET(x,A1:A3,@x*2))`.
            _ if matches!(kind, Function::Let) => match self {
                Context::Vector => Context::Vector,
                _ => Context::Reference,
            },
            // Deliberate Excel quirk: these take one cell of a range to decide even inside
            // SUMPRODUCT, and give what they would outside of it.
            _ if gives_an_argument(kind) => match self {
                _ if is_deciding_argument(kind, index, signatures.len()) => Context::Value,
                Context::Array | Context::ArrayReference => Context::Reference,
                context => context,
            },
            // Another one: `SUMPRODUCT(VLOOKUP(@A1:A3,A1:B3,2,FALSE))`. MATCH takes all there.
            _ if matches!(kind, Function::Vlookup | Function::Hlookup) && index == 0 => {
                Context::Value
            }
            // And so do the positions of INDEX, `SUMPRODUCT(INDEX(A1:A9,ABS(@C1:C3)))`.
            _ if matches!(kind, Function::Index) => Context::Value,
            // `SUMPRODUCT(MAX(OFFSET(B1,ROW(B1:B3),0)))` reads the three rows.
            (Context::ArrayReference, _)
                if matches!(kind, Function::Offset | Function::Indirect) =>
            {
                Context::Array
            }
            (Context::Array, _) if is_reference_argument(kind, index) => Context::ArrayReference,
            (Context::Array, _) => Context::Array,
            // They give `#VALUE!` for a range, `EDATE(C1:C3,1)`, but `EDATE(@C1:C3*1,1)`.
            (_, Some(Signature::Scalar)) if refuses_a_range(kind, index) => Context::Reference,
            (_, Some(Signature::Scalar)) => Context::Value,
            (_, Some(Signature::WholeRange)) => Context::Reference,
            _ if is_reference_argument(kind, index) => Context::Reference,
            _ => Context::Vector,
        }
    }

    fn of_operand(self) -> Self {
        match self {
            Context::Reference => Context::Value,
            Context::ArrayReference => Context::Array,
            context => context,
        }
    }

    // Whether ROW and COLUMN give one value here, though a range may be read whole. Not in
    // `SUMPRODUCT(MAX(ROW(A1:A3)))`, where Excel reads the three rows.
    fn takes_one_result(self) -> bool {
        matches!(self, Context::Value | Context::Reference)
    }

    // Under an `@` that is written out, which already gives one value.
    fn of_kept_intersection(self) -> Self {
        match self {
            Context::Array | Context::ArrayReference => self,
            _ => Context::Vector,
        }
    }
}

// Returns whether an `@` was added where more than one cell could be read, so that the formula
// means something else without it. INDIRECT("A1") takes one that changes nothing.
fn intersect(node: &mut Node, context: Context, names: Names, variables: &mut Variables) -> bool {
    match node {
        Node::BooleanKind(_)
        | Node::NumberKind(_)
        | Node::StringKind(_)
        | Node::ErrorKind(_)
        | Node::EmptyArgKind
        | Node::ParseErrorKind { .. }
        | Node::WrongReferenceKind { .. }
        | Node::WrongRangeKind { .. }
        | Node::NamedFunctionKind { .. }
        | Node::ArrayKind(_)
        | Node::ReferenceKind { .. }
        | Node::LambdaDefKind { .. }
        | Node::LambdaCallKind { .. } => false,
        Node::ImplicitIntersection { child, .. } => {
            if matches!(child.as_ref(), Node::ImplicitIntersection { .. }) {
                let mut inner = std::mem::replace(child.as_mut(), Node::EmptyArgKind);
                let changed = intersect(&mut inner, context, names, variables);
                *node = inner;
                return changed;
            }
            intersect(child, context.of_kept_intersection(), names, variables)
        }
        // The operator goes inside the parentheses, where removing it again looks for it.
        Node::ParenthesesKind { child } => intersect(child, context, names, variables),
        Node::SpillRangeOperator { child } => {
            if context != Context::Value {
                return intersect(child, context, names, variables);
            }
            *node = Node::ImplicitIntersection {
                automatic: true,
                child: Box::new(node.clone()),
            };
            true
        }
        Node::RangeKind {
            row1,
            column1,
            row2,
            column2,
            sheet_name,
            sheet_index,
            absolute_row1,
            absolute_column1,
            absolute_row2,
            absolute_column2,
            structured,
        } => {
            let is_one_value = context == Context::Value;
            if is_one_value {
                *node = Node::ImplicitIntersection {
                    automatic: true,
                    child: Box::new(Node::RangeKind {
                        sheet_name: sheet_name.clone(),
                        sheet_index: *sheet_index,
                        absolute_row1: *absolute_row1,
                        absolute_column1: *absolute_column1,
                        row1: *row1,
                        column1: *column1,
                        absolute_row2: *absolute_row2,
                        absolute_column2: *absolute_column2,
                        row2: *row2,
                        column2: *column2,
                        structured: structured.clone(),
                    }),
                };
            }
            is_one_value
        }
        Node::OpRangeKind { left, right } => {
            let is_one_value = context == Context::Value;
            if is_one_value {
                *node = Node::ImplicitIntersection {
                    automatic: true,
                    child: Box::new(Node::OpRangeKind {
                        left: left.clone(),
                        right: right.clone(),
                    }),
                }
            }
            is_one_value
        }

        // operations
        Node::UnaryKind { right, .. } => intersect(right, context.of_operand(), names, variables),
        Node::OpConcatenateKind { left, right }
        | Node::OpSumKind { left, right, .. }
        | Node::OpProductKind { left, right, .. }
        | Node::OpPowerKind { left, right, .. }
        | Node::CompareKind { left, right, .. } => {
            let left_changed = intersect(left, context.of_operand(), names, variables);
            intersect(right, context.of_operand(), names, variables) || left_changed
        }

        Node::DefinedNameKind(v) => {
            // Not all defined names deserve the II operator
            // For instance =Sheet1!A1 doesn't need to be intersected
            let is_intersected = context == Context::Value
                && (is_range_reference(&v.2)
                    || names == Names::Evaluated && may_give_several_cells(&v.2));
            if is_intersected {
                *node = Node::ImplicitIntersection {
                    automatic: true,
                    child: Box::new(Node::DefinedNameKind(v.to_owned())),
                }
            }
            is_intersected
        }
        Node::NamedVariableKind { name, .. } => {
            // One that no LET around it has is a name the workbook does not define.
            let is_intersected =
                context == Context::Value && may_hold_several(name, variables).unwrap_or(true);
            if is_intersected {
                *node = Node::ImplicitIntersection {
                    automatic: true,
                    child: Box::new(node.clone()),
                }
            }
            is_intersected
        }
        Node::TableNameKind(_) => {
            // noop for now
            false
        }
        Node::FunctionKind {
            kind: Function::Let,
            args,
        } => {
            let (changed, gives_several) = intersect_let(args, context, names, variables);
            if context != Context::Value || !gives_several {
                return changed;
            }
            *node = Node::ImplicitIntersection {
                automatic: true,
                child: Box::new(node.clone()),
            };
            true
        }
        Node::FunctionKind { kind, args } => {
            let arg_count = args.len();
            let signature = get_function_args_signature(kind, arg_count);
            let mut changed = false;
            for index in 0..arg_count {
                let argument = context.of_argument(kind, index, &signature);
                changed |= intersect(&mut args[index], argument, names, variables);
                changed |=
                    visit_cut_constants(kind, index, argument, &mut args[index], cut_constant);
            }
            // ROW and COLUMN give an array out of a reference, which only an array argument reads
            // whole: SUM(ROW(A1:A3)) is 1 in a plain formula, SUMPRODUCT(ROW(A1:A3)) is 6.
            if matches!(kind, Function::Row | Function::Column) && context.takes_one_result() {
                if !static_analysis_on_function(kind, args).may_spill() {
                    return changed;
                }
                *node = Node::ImplicitIntersection {
                    automatic: true,
                    child: Box::new(node.clone()),
                };
                return true;
            }
            // There are some function that will never add an automatic II:
            if matches!(kind, Function::Lambda) || context != Context::Value {
                return changed;
            }
            let result = run_static_analysis_on_node(node);
            if matches!(
                result,
                StaticResult::Range(_, _)
                    | StaticResult::SingleCell
                    | StaticResult::OneCellOrMore
                    | StaticResult::Unknown
            ) {
                *node = Node::ImplicitIntersection {
                    automatic: true,
                    child: Box::new(node.clone()),
                };
                changed |= result != StaticResult::SingleCell;
            }
            changed
        }
    }
}

fn may_hold_several(name: &str, variables: &Variables) -> Option<bool> {
    let bound = variables.iter().rev().find(|(bound, _)| bound == name);
    bound.map(|(_, is_several)| *is_several)
}

// The name a LET binds to the value at `index`, None for the names themselves and the result.
fn name_of_value(args: &[Node], index: usize) -> Option<&str> {
    match args.get(index.checked_sub(1)?)? {
        Node::NamedVariableKind { name, .. } if index % 2 == 1 => Some(name),
        _ => None,
    }
}

fn is_name_in_let(index: usize, arg_count: usize) -> bool {
    index.is_multiple_of(2) && index + 1 < arg_count
}

// Whether an `@` was added, as `intersect` tells, and whether the result may be several cells.
fn intersect_let(
    args: &mut [Node],
    context: Context,
    names: Names,
    variables: &mut Variables,
) -> (bool, bool) {
    let arg_count = args.len();
    let argument = context.of_argument(&Function::Let, 0, &[]);
    let outer = variables.len();
    let mut changed = false;
    let mut gives_several = false;
    for index in (0..arg_count).filter(|index| !is_name_in_let(*index, arg_count)) {
        changed |= intersect(&mut args[index], argument, names, variables);
        gives_several = may_give_several(&args[index], variables);
        if let Some(name) = name_of_value(args, index) {
            variables.push((name.to_string(), gives_several));
        }
    }
    variables.truncate(outer);
    (changed, gives_several)
}

// Whether a value or the result of a LET, with its `@` in place, may be a range or an array.
fn may_give_several(node: &Node, variables: &mut Variables) -> bool {
    match node.without_parentheses() {
        Node::RangeKind { .. } | Node::OpRangeKind { .. } | Node::SpillRangeOperator { .. } => true,
        Node::DefinedNameKind((_, _, formula)) => may_give_several_cells(formula),
        Node::NamedVariableKind { name, .. } => may_hold_several(name, variables).unwrap_or(true),
        Node::FunctionKind {
            kind: Function::Let,
            args,
        } => {
            let outer = variables.len();
            let mut gives_several = false;
            for index in (0..args.len()).filter(|index| !is_name_in_let(*index, args.len())) {
                gives_several = may_give_several(&args[index], variables);
                if let Some(name) = name_of_value(args, index) {
                    variables.push((name.to_string(), gives_several));
                }
            }
            variables.truncate(outer);
            gives_several
        }
        Node::FunctionKind { kind, args } if gives_an_argument(kind) => (0..args.len())
            .filter(|index| !is_deciding_argument(kind, *index, args.len()))
            .any(|index| may_give_several(&args[index], variables)),
        Node::FunctionKind {
            kind: Function::Index,
            args,
        } if args.iter().skip(1).all(is_position) => false,
        Node::FunctionKind { kind, args } => match static_analysis_on_function(kind, args) {
            StaticResult::Unknown => gives_an_array(kind),
            result => result.may_spill(),
        },
        node => matches!(
            run_static_analysis_on_node(node),
            StaticResult::Range(_, _) | StaticResult::Array(_, _)
        ),
    }
}

// Of the functions whose result has an unknown shape, those that may give several cells. The others,
// as AVERAGE and TODAY, give one value.
fn gives_an_array(kind: &Function) -> bool {
    matches!(
        kind,
        Function::Bycol
            | Function::Byrow
            | Function::Choosecols
            | Function::Chooserows
            | Function::Drop
            | Function::Expand
            | Function::Filter
            | Function::Frequency
            | Function::Growth
            | Function::Hstack
            | Function::Linest
            | Function::Logest
            | Function::Makearray
            | Function::Map
            | Function::Minverse
            | Function::Mmult
            | Function::ModeMult
            | Function::Munit
            | Function::Randarray
            | Function::Reduce
            | Function::Scan
            | Function::Sequence
            | Function::Sort
            | Function::Sortby
            | Function::Take
            | Function::Textsplit
            | Function::Tocol
            | Function::Torow
            | Function::Transpose
            | Function::Trend
            | Function::Trimrange
            | Function::Unique
            | Function::Vstack
            | Function::Wrapcols
            | Function::Wraprows
            | Function::Xlookup
    )
}

/// Whether a typed formula, with this static result, is stored and saved as a dynamic array: it
/// may spill, or it would be read back with an `@` that changes it, as `SUM(ABS(A1:A3))` would.
/// Any other is a plain cell formula.
pub(crate) fn is_dynamic_when_typed(node: &Node, result: &StaticResult) -> bool {
    result.may_spill() || is_changed_when_plain(&mut node.clone())
}

fn is_changed_when_plain(node: &mut Node) -> bool {
    intersect(node, Context::Value, Names::Evaluated, &mut Vec::new())
}

/// `node` with the `@` a plain formula takes, when it has a name that needs one.
pub(crate) fn cut_range_names(node: &Node) -> Option<Node> {
    let has_range_name = any_node(node, &|node| match node {
        Node::DefinedNameKind((_, _, formula)) => may_give_several_cells(formula),
        _ => false,
    });
    if !has_range_name {
        return None;
    }
    let mut cut = node.clone();
    is_changed_when_plain(&mut cut).then_some(cut)
}

/// Inverse of [`add_implicit_intersection`], used when exporting to Excel.
///
/// The internal (RC) representation stores every implicit intersection as `@`,
/// losing the `automatic` flag. When exporting we must decide, for each `@`,
/// whether it should be written as `_xlfn.SINGLE(...)` (because it is meaningful)
/// or dropped (because `add_implicit_intersection` would re-insert it on import).
///
/// That decision depends on the *context* of the operator, exactly like
/// `add_implicit_intersection`: an `@` is redundant only in a position that
/// expects a scalar (`add == true`). Crucially, an `@` sitting in a `Vector`
/// argument of a function such as `SUM` is **not** redundant: on import no
/// automatic intersection is added there, so dropping it would change the result
/// (e.g. `SUM(A1,B1,@J:J)` would become `SUM(A1,B1,J:J)`, scanning the whole
/// column). This pass removes only the redundant operators, leaving the rest to
/// be stringified as `_xlfn.SINGLE`. Nothing inside an array argument is redundant either
/// (see [`is_array_argument`]).
///
/// `add` mirrors the flag in `add_implicit_intersection` and must start `true`
/// (a formula is evaluated in a scalar context).
pub fn remove_redundant_implicit_intersection(node: &mut Node, add: bool) {
    remove_redundant(node, Context::of_root(add), Names::Unknown, &mut Vec::new());
}

fn remove_redundant(node: &mut Node, context: Context, names: Names, variables: &mut Variables) {
    match node {
        // Leaves and nodes that never contain a nested implicit intersection.
        Node::BooleanKind(_)
        | Node::NumberKind(_)
        | Node::StringKind(_)
        | Node::ErrorKind(_)
        | Node::EmptyArgKind
        | Node::ParseErrorKind { .. }
        | Node::WrongReferenceKind { .. }
        | Node::WrongRangeKind { .. }
        | Node::NamedFunctionKind { .. }
        | Node::ArrayKind(_)
        | Node::ReferenceKind { .. }
        | Node::RangeKind { .. }
        | Node::OpRangeKind { .. }
        | Node::DefinedNameKind(_)
        | Node::NamedVariableKind { .. }
        | Node::TableNameKind(_)
        | Node::LambdaDefKind { .. }
        | Node::LambdaCallKind { .. } => {}
        Node::ImplicitIntersection { child, .. } => {
            if context.takes_one_result() {
                // Would `add_implicit_intersection` re-insert this operator on
                // import? Probe the child in the same context to find out.
                let mut probe = child.as_ref().clone();
                intersect(&mut probe, context, names, variables);
                if matches!(probe, Node::ImplicitIntersection { .. }) {
                    // Redundant: drop the operator and keep cleaning the child.
                    // The child is still in the same context, so recurse
                    // with `context` to also remove any nested redundant operators.
                    let mut inner = child.as_ref().clone();
                    remove_redundant(&mut inner, context, names, variables);
                    *node = inner;
                    return;
                }
            }
            // Meaningful operator: keep it, but still clean any nested ones.
            remove_redundant(child, context.of_kept_intersection(), names, variables);
        }
        Node::SpillRangeOperator { child } | Node::ParenthesesKind { child } => {
            remove_redundant(child, context, names, variables);
        }
        Node::UnaryKind { right, .. } => {
            remove_redundant(right, context.of_operand(), names, variables)
        }
        Node::OpConcatenateKind { left, right }
        | Node::OpSumKind { left, right, .. }
        | Node::OpProductKind { left, right, .. }
        | Node::OpPowerKind { left, right, .. }
        | Node::CompareKind { left, right, .. } => {
            remove_redundant(left, context.of_operand(), names, variables);
            remove_redundant(right, context.of_operand(), names, variables);
        }
        Node::FunctionKind {
            kind: Function::Let,
            args,
        } => {
            let arg_count = args.len();
            let argument = context.of_argument(&Function::Let, 0, &[]);
            let outer = variables.len();
            for index in (0..arg_count).filter(|index| !is_name_in_let(*index, arg_count)) {
                if let Some(name) = name_of_value(args, index) {
                    // What it holds once the import has read the value again.
                    let mut value = args[index].clone();
                    intersect(&mut value, argument, names, variables);
                    let bound = (name.to_string(), may_give_several(&value, variables));
                    remove_redundant(&mut args[index], argument, names, variables);
                    variables.push(bound);
                } else {
                    remove_redundant(&mut args[index], argument, names, variables);
                }
            }
            variables.truncate(outer);
        }
        Node::FunctionKind { kind, args } => {
            let arg_count = args.len();
            let signature = get_function_args_signature(kind, arg_count);
            for index in 0..arg_count {
                let argument = context.of_argument(kind, index, &signature);
                visit_cut_constants(kind, index, argument, &mut args[index], remove_constant_cut);
                remove_redundant(&mut args[index], argument, names, variables);
            }
        }
    };
}

/// The result of the static analysis of a node
#[derive(Clone, Debug, PartialEq)]
pub enum StaticResult {
    // The result of the evaluation is a single value (number, string, boolean, error)
    Scalar,
    // The result of the evaluation is an array with dimensions (rows, columns)
    Array(i32, i32),
    // The result of the evaluation is a range with dimensions (rows, columns)
    Range(i32, i32),
    // The result of the evaluation is a reference to a single cell. It never spills, but an
    // argument that expects a scalar still takes it through an implicit intersection.
    SingleCell,
    // The result comes from a reference INDEX, OFFSET or INDIRECT gives when evaluated: one cell
    // as a rule, but it may be a range.
    OneCellOrMore,
    // The result of the evaluation is unknown, we cannot guaranty it is a scalar, an array or a range
    Unknown,
    // TODO: What if one of the dimensions is known?
    // what if the dimensions are unknown but bounded?
}

impl StaticResult {
    /// Whether a formula with this result may fill other cells.
    pub fn may_spill(&self) -> bool {
        !matches!(self, StaticResult::Scalar | StaticResult::SingleCell)
    }
}

/// Whether a formula gives one value whatever its variables hold, which [`StaticResult`] does not
/// tell: every LET and LAMBDA is Unknown there, and is still stored and saved as a dynamic array.
pub(crate) fn gives_one_value(node: &Node) -> bool {
    match node.without_parentheses() {
        Node::BooleanKind(_)
        | Node::NumberKind(_)
        | Node::StringKind(_)
        | Node::ErrorKind(_)
        | Node::ReferenceKind { .. } => true,
        Node::UnaryKind { right, .. } => gives_one_value(right),
        Node::OpConcatenateKind { left, right }
        | Node::OpSumKind { left, right, .. }
        | Node::OpProductKind { left, right, .. }
        | Node::OpPowerKind { left, right }
        | Node::CompareKind { left, right, .. } => gives_one_value(left) && gives_one_value(right),
        Node::LambdaCallKind { lambda, .. } => match lambda.as_ref() {
            Node::LambdaDefKind { body, .. } => gives_one_value(body),
            _ => false,
        },
        Node::FunctionKind { kind, args } => match kind {
            Function::Let => args.last().is_some_and(gives_one_value),
            Function::If | Function::Iferror | Function::Ifna => args.iter().all(gives_one_value),
            Function::Sum
            | Function::Sumproduct
            | Function::Average
            | Function::Count
            | Function::Counta
            | Function::Max
            | Function::Min => true,
            Function::Sumif
            | Function::Sumifs
            | Function::Averageif
            | Function::Averageifs
            | Function::Countif
            | Function::Countifs
            | Function::Maxifs
            | Function::Minifs => {
                static_analysis_on_function(kind, args) == StaticResult::Scalar
                    && one_value_rule(kind).is_some_and(|rule| {
                        args.iter()
                            .enumerate()
                            .filter(|(index, _)| rule.reads_one_value(kind, *index))
                            .all(|(_, criterion)| gives_one_value(criterion))
                    })
            }
            _ => false,
        },
        _ => false,
    }
}

// Whether the node may be a reference to several cells once evaluated. An operator never is.
pub(super) fn may_be_a_range(node: &Node) -> bool {
    match node.without_parentheses() {
        Node::RangeKind { .. }
        | Node::OpRangeKind { .. }
        | Node::DefinedNameKind(_)
        | Node::TableNameKind(_)
        | Node::NamedVariableKind { .. }
        | Node::NamedFunctionKind { .. }
        | Node::LambdaCallKind { .. }
        | Node::SpillRangeOperator { .. } => true,
        Node::FunctionKind { kind, args } => static_analysis_on_function(kind, args).may_spill(),
        _ => false,
    }
}

fn static_analysis_op_nodes(left: &Node, right: &Node) -> StaticResult {
    let lhs = run_static_analysis_on_node(left);
    let rhs = run_static_analysis_on_node(right);
    match (lhs, rhs) {
        (
            StaticResult::Scalar | StaticResult::SingleCell,
            StaticResult::Scalar | StaticResult::SingleCell,
        ) => StaticResult::Scalar,
        (
            StaticResult::Scalar | StaticResult::SingleCell,
            StaticResult::Array(a, b) | StaticResult::Range(a, b),
        ) => StaticResult::Array(a, b),

        (
            StaticResult::Array(a, b) | StaticResult::Range(a, b),
            StaticResult::Scalar | StaticResult::SingleCell,
        ) => StaticResult::Array(a, b),
        (
            StaticResult::Array(a1, b1) | StaticResult::Range(a1, b1),
            StaticResult::Array(a2, b2) | StaticResult::Range(a2, b2),
        ) => StaticResult::Array(a1.max(a2), b1.max(b2)),

        (
            StaticResult::OneCellOrMore,
            StaticResult::Scalar | StaticResult::SingleCell | StaticResult::OneCellOrMore,
        )
        | (StaticResult::Scalar | StaticResult::SingleCell, StaticResult::OneCellOrMore) => {
            StaticResult::OneCellOrMore
        }

        (_, StaticResult::Unknown | StaticResult::OneCellOrMore) => StaticResult::Unknown,
        (StaticResult::Unknown | StaticResult::OneCellOrMore, _) => StaticResult::Unknown,
    }
}

// Returns:
//  * Scalar if we can proof the result of the evaluation is a scalar
//  * Array(a, b) if we know it will be an a x b array.
//  * Range(a, b) if we know it will be a a x b range.
//  * Unknown if we cannot guaranty either
pub(crate) fn run_static_analysis_on_node(node: &Node) -> StaticResult {
    match node {
        Node::BooleanKind(_)
        | Node::NumberKind(_)
        | Node::StringKind(_)
        | Node::ErrorKind(_)
        | Node::EmptyArgKind => StaticResult::Scalar,
        // A sign or a `%` over a range computes an array from it.
        Node::UnaryKind { right, .. } => match run_static_analysis_on_node(right) {
            StaticResult::Range(rows, columns) => StaticResult::Array(rows, columns),
            result => result,
        },
        Node::ParseErrorKind { .. } => {
            // StaticResult::Unknown is also valid
            StaticResult::Scalar
        }
        Node::WrongReferenceKind { .. } => {
            // StaticResult::Unknown is also valid
            StaticResult::Scalar
        }
        Node::WrongRangeKind { .. } => {
            // StaticResult::Unknown or Array is also valid
            StaticResult::Scalar
        }
        Node::NamedFunctionKind { .. } => {
            // A named-function call invokes a LAMBDA (defined-name or LET-bound) whose
            // result shape is unknown at parse time — it may well be an array that needs
            // to spill (e.g. a LAMBDA wrapping SEQUENCE). Treat it like LambdaCallKind.
            StaticResult::Unknown
        }
        Node::ArrayKind(array) => {
            let n = array.len() as i32;
            let m = array.first().map(|row| row.len() as i32).unwrap_or(0);
            StaticResult::Array(n, m)
        }
        Node::RangeKind {
            row1,
            column1,
            row2,
            column2,
            absolute_row1,
            absolute_column1,
            absolute_row2,
            absolute_column2,
            ..
        } => {
            // Only one end of A$1:A3 moves with the formula, so its size cannot be told from
            // the node: it counts as more than one cell, which spills when it has to.
            let size = |start: i32, start_moves: bool, end: i32, end_moves: bool| {
                if start_moves == end_moves {
                    end - start
                } else {
                    1
                }
            };
            StaticResult::Range(
                size(*row1, !absolute_row1, *row2, !absolute_row2),
                size(*column1, !absolute_column1, *column2, !absolute_column2),
            )
        }
        Node::OpRangeKind { .. } => {
            // TODO: We could do a bit better here
            StaticResult::Unknown
        }
        Node::ReferenceKind { .. } => StaticResult::Scalar,

        // binary operations
        Node::OpConcatenateKind { left, right }
        | Node::OpSumKind { left, right, .. }
        | Node::OpProductKind { left, right, .. }
        | Node::OpPowerKind { left, right, .. }
        | Node::CompareKind { left, right, .. } => static_analysis_op_nodes(left, right),

        // defined names
        Node::DefinedNameKind((_, _, formula)) => shape_of_name(formula),
        Node::NamedVariableKind { .. } => StaticResult::Scalar,
        Node::TableNameKind(_) => StaticResult::Unknown,
        Node::FunctionKind { kind, args } => static_analysis_on_function(kind, args),
        Node::ImplicitIntersection { .. } => StaticResult::Scalar,
        Node::SpillRangeOperator { .. } => StaticResult::Unknown,
        Node::ParenthesesKind { child } => run_static_analysis_on_node(child),
        Node::LambdaDefKind { .. } => StaticResult::Unknown,
        Node::LambdaCallKind { .. } => StaticResult::Unknown,
    }
}

// If all the arguments are scalars the function will return a scalar
// If any of the arguments is a range or an array it will return an array
fn scalar_arguments(args: &[Node]) -> StaticResult {
    let mut n = 0;
    let mut m = 0;
    let mut one_cell_or_more = false;
    for arg in args {
        match run_static_analysis_on_node(arg) {
            StaticResult::Scalar | StaticResult::SingleCell => {
                // noop
            }
            StaticResult::Array(a, b) | StaticResult::Range(a, b) => {
                n = n.max(a);
                m = m.max(b);
            }
            StaticResult::OneCellOrMore => one_cell_or_more = true,
            StaticResult::Unknown => return StaticResult::Unknown,
        }
    }
    match (n == 0 && m == 0, one_cell_or_more) {
        (true, false) => StaticResult::Scalar,
        (true, true) => StaticResult::OneCellOrMore,
        (false, true) => StaticResult::Unknown,
        (false, false) => StaticResult::Array(n, m),
    }
}

// N and T read the first cell of a range, and every element of an array.
fn one_value_or_elements(args: &[Node]) -> StaticResult {
    match args.first().map(run_static_analysis_on_node) {
        Some(StaticResult::Array(rows, columns)) => StaticResult::Array(rows, columns),
        Some(result @ (StaticResult::OneCellOrMore | StaticResult::Unknown)) => result,
        _ => StaticResult::Scalar,
    }
}

// We only care if the function can return a range or not
fn not_implemented(_args: &[Node]) -> StaticResult {
    StaticResult::Scalar
}

// What a name points at, from its formula. A usual one points at one cell: it must not make a
// formula one that may spill, which drops every value the criteria functions keep.
fn shape_of_name(formula: &str) -> StaticResult {
    let formula = formula.strip_prefix('=').unwrap_or(formula);
    if is_one_cell(formula) {
        StaticResult::SingleCell
    } else if is_range_reference(formula) {
        // Its size is not needed: it counts as more than one cell.
        StaticResult::Range(1, 1)
    } else if is_constant(formula) {
        StaticResult::Scalar
    } else {
        StaticResult::Unknown
    }
}

pub(crate) fn may_give_several_cells(name_formula: &str) -> bool {
    shape_of_name(name_formula).may_spill()
}

fn is_one_cell(formula: &str) -> bool {
    let (sheet, cell) = formula.rsplit_once('!').unwrap_or(("", formula));
    let is_one_sheet = match sheet.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        Some(quoted) => !quoted.contains('\''),
        None => sheet
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '.'),
    };
    is_one_sheet && parse_reference_a1(cell).is_some()
}

fn is_constant(formula: &str) -> bool {
    let is_text = formula
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
        .is_some_and(|text| !text.replace("\"\"", "").contains('"'));
    is_text
        || formula.parse::<f64>().is_ok_and(f64::is_finite)
        || formula.eq_ignore_ascii_case("TRUE")
        || formula.eq_ignore_ascii_case("FALSE")
        || get_error_by_english_name(formula).is_some()
}

// The shape of a result with one value for each element of the arguments.
fn shape_of_elements(arguments: impl Iterator<Item = StaticResult>) -> StaticResult {
    let (mut rows, mut columns) = (0, 0);
    for argument in arguments {
        match argument {
            StaticResult::Array(a, b) | StaticResult::Range(a, b) => {
                rows = rows.max(a);
                columns = columns.max(b);
            }
            // Taken for one cell, the usual criterion, or a column of them would drop the kept
            // totals at every edit. A range it turns out to give still spills, a pass later.
            StaticResult::Scalar | StaticResult::SingleCell | StaticResult::OneCellOrMore => {}
            StaticResult::Unknown => return StaticResult::Unknown,
        }
    }
    if rows == 0 && columns == 0 {
        StaticResult::Scalar
    } else {
        StaticResult::Array(rows, columns)
    }
}

// The lookup functions give one result for each element of these arguments; the ranges they
// search are consumed.
fn lifted_arguments(args: &[Node], positions: &[usize]) -> StaticResult {
    shape_of_elements(
        positions
            .iter()
            .filter_map(|position| args.get(*position))
            .map(run_static_analysis_on_node),
    )
}

// The functions of the table in `one_value.rs` give one result for each element of the
// arguments that take one value; some of them refuse a range.
fn one_value_arguments(kind: &Function, args: &[Node]) -> StaticResult {
    let Some(rule) = one_value_rule(kind) else {
        return StaticResult::Scalar;
    };
    shape_of_elements(
        args.iter()
            .enumerate()
            .filter(|(index, arg)| {
                rule.reads_one_value(kind, *index)
                    && !(rule.refuses_ranges()
                        && matches!(
                            arg.without_parentheses(),
                            Node::OpRangeKind { .. } | Node::SpillRangeOperator { .. }
                        ))
            })
            .map(|(_, arg)| run_static_analysis_on_node(arg))
            .filter(|shape| !(rule.refuses_ranges() && matches!(shape, StaticResult::Range(_, _)))),
    )
}

// How many areas the OFFSET and INDIRECT in the arguments give: one as a rule, so a position of
// unknown shape does not make a formula one that may spill.
fn shape_of_areas(args: &[Node]) -> StaticResult {
    shape_of_elements(
        args.iter()
            .filter_map(area_positions)
            .flat_map(|(_, positions)| positions)
            .map(run_static_analysis_on_node)
            .filter(|shape| *shape != StaticResult::Unknown),
    )
}

/// SUBTOTAL, SUMIF, COUNTIFS and the functions like them spill according to the shape of their
/// criteria and to how many areas they read; the ranges are consumed, not broadcast.
fn areas_and_criteria(kind: &Function, args: &[Node]) -> StaticResult {
    match (one_value_arguments(kind, args), shape_of_areas(args)) {
        (StaticResult::Array(rows, columns), StaticResult::Array(a, b)) => {
            StaticResult::Array(rows.max(a), columns.max(b))
        }
        (StaticResult::Scalar, areas) => areas,
        (criteria, _) => criteria,
    }
}

fn first_cells_or_elements(args: &[Node]) -> StaticResult {
    match shape_of_areas(args) {
        StaticResult::Scalar => one_value_or_elements(args),
        areas => areas,
    }
}

// VLOOKUP and HLOOKUP read several indexes only for a single lookup value.
fn static_analysis_table_lookup(args: &[Node]) -> StaticResult {
    match lifted_arguments(args, &[0]) {
        StaticResult::Scalar => lifted_arguments(args, &[2]),
        per_lookup_value => per_lookup_value,
    }
}

// ROW and COLUMN give a number for each row or column of the reference; `shape` takes how many
// there are of both.
fn numbers_of_reference(args: &[Node], shape: fn(i32, i32) -> (i32, i32)) -> StaticResult {
    match args.first().map(run_static_analysis_on_node) {
        Some(StaticResult::Range(rows, columns)) => {
            let count = |distance: i32| distance.saturating_abs().saturating_add(1);
            match shape(count(rows), count(columns)) {
                (1, 1) => StaticResult::Scalar,
                (rows, columns) => StaticResult::Array(rows, columns),
            }
        }
        Some(result @ (StaticResult::OneCellOrMore | StaticResult::Unknown)) => result,
        _ => StaticResult::Scalar,
    }
}

fn static_analysis_offset(args: &[Node]) -> StaticResult {
    // If first argument is a single cell reference and there are no4th and 5th argument,
    // or they are 1, then it is a scalar
    let arg_count = args.len();
    if arg_count < 3 {
        // Actually an error
        return StaticResult::Scalar;
    }
    if !matches!(args[0].without_parentheses(), Node::ReferenceKind { .. }) {
        return StaticResult::OneCellOrMore;
    }
    if arg_count == 3 {
        return StaticResult::Scalar;
    }
    match args[3] {
        Node::NumberKind(f) => {
            if f != 1.0 {
                return StaticResult::OneCellOrMore;
            }
        }
        _ => return StaticResult::OneCellOrMore,
    };
    if arg_count == 4 {
        return StaticResult::Scalar;
    }
    match args[4] {
        Node::NumberKind(f) => {
            if f != 1.0 {
                return StaticResult::OneCellOrMore;
            }
        }
        _ => return StaticResult::OneCellOrMore,
    };
    // Both height and width are explicitly 1, so OFFSET will return a single cell
    StaticResult::Scalar
}

// fn static_analysis_choose(_args: &[Node]) -> StaticResult {
//     // We will always insert the @ in CHOOSE, but technically it is only needed if one of the elements is a range
//     StaticResult::Unknown
// }

// A bare A1 address such as "B2" gives that cell, or #REF! past the sheet. Any other text,
// a sheet-qualified one included, may name a range.
fn static_analysis_indirect(args: &[Node]) -> StaticResult {
    let a1_style = matches!(
        args.get(1).map(Node::without_parentheses),
        None | Some(Node::BooleanKind(true))
    );
    match args.first().map(Node::without_parentheses) {
        Some(Node::StringKind(text))
            if a1_style && parse_reference_a1(&text.to_ascii_uppercase()).is_some() =>
        {
            StaticResult::SingleCell
        }
        _ => StaticResult::OneCellOrMore,
    }
}

// INFO gives a single value; only this engine's "TIMEZONES", which Excel lacks, gives a list.
fn static_analysis_info(args: &[Node]) -> StaticResult {
    match args.first().map(Node::without_parentheses) {
        Some(Node::StringKind(type_text)) if !type_text.eq_ignore_ascii_case("TIMEZONES") => {
            StaticResult::Scalar
        }
        _ => StaticResult::Unknown,
    }
}

#[derive(PartialEq)]
enum Span {
    One,
    Many,
    // One end is absolute and the other relative, so it depends on the cell.
    Varies,
}

fn span(start: i32, absolute_start: bool, end: i32, absolute_end: bool) -> Span {
    if absolute_start != absolute_end {
        Span::Varies
    } else if start == end {
        Span::One
    } else {
        Span::Many
    }
}

fn range_spans(node: &Node) -> Option<(Span, Span)> {
    match node.without_parentheses() {
        Node::RangeKind {
            row1,
            column1,
            row2,
            column2,
            absolute_row1,
            absolute_column1,
            absolute_row2,
            absolute_column2,
            ..
        } => Some((
            span(*row1, *absolute_row1, *row2, *absolute_row2),
            span(*column1, *absolute_column1, *column2, *absolute_column2),
        )),
        _ => None,
    }
}

// A function can return a range its own analysis calls a scalar, so only a constant or one
// cell is sure to be one.
fn is_one_cell_or_constant(node: &Node) -> bool {
    matches!(
        node.without_parentheses(),
        Node::ReferenceKind { .. }
            | Node::BooleanKind(_)
            | Node::NumberKind(_)
            | Node::StringKind(_)
            | Node::ErrorKind(_)
            | Node::EmptyArgKind
    )
}

fn spans_of(node: &Node) -> Option<(Span, Span)> {
    match node.without_parentheses() {
        Node::ArrayKind(rows) => {
            let span = |count: usize| if count == 1 { Span::One } else { Span::Many };
            Some((
                span(rows.len()),
                span(rows.first().map_or(0, |row| row.len())),
            ))
        }
        node if is_one_cell_or_constant(node) => Some((Span::One, Span::One)),
        Node::FunctionKind {
            kind: Function::If,
            args,
        } => match args.as_slice() {
            [condition, value, other]
                if run_static_analysis_on_node(condition) == StaticResult::Scalar =>
            {
                match (range_spans(value), range_spans(other)) {
                    (Some(spans), Some(others)) => (spans == others).then_some(spans),
                    (Some(spans), None) if is_one_cell_or_constant(other) => Some(spans),
                    (None, Some(spans)) if is_one_cell_or_constant(value) => Some(spans),
                    _ => None,
                }
            }
            _ => None,
        },
        node => range_spans(node),
    }
}

// An index INDEX is sure to read as a position from 1: a 0, or one left out, reads every row
// or column. MATCH and XMATCH give a position from 1 or an error.
fn is_position(node: &Node) -> bool {
    match node.without_parentheses() {
        Node::NumberKind(position) => *position >= 1.0,
        Node::FunctionKind { kind, .. } => matches!(kind, Function::Match | Function::Xmatch),
        _ => false,
    }
}

/// INDEX gives one value for each of several positions. For a single one it gives the value of one
/// cell unless an index picks a whole row or column of more than one cell. With only one index, a
/// reference or array of one row takes it as the column. An IF between two ranges of one shape, or
/// a range and a single value, has that shape. Anything whose shape the parser cannot know may be
/// more than one cell.
fn static_analysis_index(args: &[Node]) -> StaticResult {
    let per_position = lifted_arguments(args, &[1, 2, 3]);
    if matches!(per_position, StaticResult::Array(_, _)) {
        return per_position;
    }
    let Some((rows, columns)) = args.first().and_then(spans_of) else {
        return StaticResult::OneCellOrMore;
    };
    let one_cell = match args {
        [_, position] => {
            (rows == Span::One && columns == Span::One)
                || (is_position(position) && (rows == Span::One || columns == Span::One))
        }
        [_, row, column, ..] => {
            (rows == Span::One || is_position(row)) && (columns == Span::One || is_position(column))
        }
        _ => true,
    };
    if one_cell {
        StaticResult::Scalar
    } else {
        StaticResult::OneCellOrMore
    }
}

/// XLOOKUP returns the row of return_array at the match for a lookup_array that is a column,
/// and the column for one that is a row, or if_not_found, so it is a scalar only when both are
/// sure to be one cell. A plain formula cell cannot hold more than one value, so any shape not
/// known here (a name, a table, a function, a range whose ends mix `$`) is Unknown, as INDEX is.
fn static_analysis_xlookup(args: &[Node]) -> StaticResult {
    let Some(return_array) = args.get(2) else {
        return StaticResult::Scalar;
    };
    // Several lookups give one value for each.
    let per_lookup = lifted_arguments(args, &[0, 4, 5]);
    if per_lookup != StaticResult::Scalar && args.get(3).is_none_or(is_one_cell_or_constant) {
        return per_lookup;
    }
    if args
        .get(3)
        .is_some_and(|if_not_found| !is_one_cell_or_constant(if_not_found))
    {
        return StaticResult::Unknown;
    }
    let Some((return_rows, return_columns)) = range_spans(return_array) else {
        return if is_one_cell_or_constant(return_array) {
            StaticResult::Scalar
        } else {
            StaticResult::Unknown
        };
    };
    // A one-cell lookup_array returns a whole row or column of return_array.
    let is_scalar = match args.get(1).and_then(range_spans) {
        Some((Span::Many, Span::One)) => return_columns == Span::One,
        Some((Span::One, Span::Many)) => return_rows == Span::One,
        _ => return_rows == Span::One && return_columns == Span::One,
    };
    if is_scalar {
        StaticResult::Scalar
    } else {
        StaticResult::Unknown
    }
}

#[derive(Clone)]
enum Signature {
    Scalar,
    Vector,
    // Takes a range without an intersection, for N and T to read its first cell and ISODD and
    // ISEVEN to refuse it, and an array as a scalar argument does.
    WholeRange,
    Error,
}

fn args_signature_no_args(arg_count: usize) -> Vec<Signature> {
    if arg_count == 0 {
        vec![]
    } else {
        vec![Signature::Error; arg_count]
    }
}

fn args_signature_scalars(
    arg_count: usize,
    required_count: usize,
    optional_count: usize,
) -> Vec<Signature> {
    if arg_count >= required_count && arg_count <= required_count + optional_count {
        vec![Signature::Scalar; arg_count]
    } else {
        vec![Signature::Error; arg_count]
    }
}

fn args_signature_whole_range(arg_count: usize) -> Vec<Signature> {
    if arg_count == 1 {
        vec![Signature::WholeRange]
    } else {
        vec![Signature::Error; arg_count]
    }
}

fn args_signature_lambda(arg_count: usize) -> Vec<Signature> {
    // LAMBDA([param1, param2, ...], body) — at least 1 arg (the body)
    if arg_count == 0 {
        return vec![Signature::Error; arg_count];
    }
    // All parameter names are Scalar; the final body argument is Vector.
    let mut sig = vec![Signature::Scalar; arg_count];
    sig[arg_count - 1] = Signature::Vector;
    sig
}

fn args_signature_let(arg_count: usize) -> Vec<Signature> {
    // LET requires an odd number of args >= 3: name1, value1, [name2, value2, ...], body
    if arg_count < 3 || arg_count.is_multiple_of(2) {
        return vec![Signature::Error; arg_count];
    }
    (0..arg_count)
        .map(|i| {
            // Odd indices are value expressions; last index is the body.
            // Both should be Vector so range references are not implicitly intersected.
            // Even indices (except last) are name declarations — Scalar is fine since
            // they are never actually evaluated as range expressions.
            if i % 2 == 1 || i == arg_count - 1 {
                Signature::Vector
            } else {
                Signature::Scalar
            }
        })
        .collect()
}

fn args_signature_arraytotext(arg_count: usize) -> Vec<Signature> {
    match arg_count {
        1 => vec![Signature::Vector],
        2 => vec![Signature::Vector, Signature::Scalar],
        _ => vec![Signature::Error; arg_count],
    }
}

fn args_signature_one_vector(arg_count: usize) -> Vec<Signature> {
    if arg_count == 1 {
        vec![Signature::Vector]
    } else {
        vec![Signature::Error; arg_count]
    }
}

fn args_signature_sumif(arg_count: usize) -> Vec<Signature> {
    if arg_count == 2 {
        vec![Signature::Vector, Signature::Scalar]
    } else if arg_count == 3 {
        vec![Signature::Vector, Signature::Scalar, Signature::Vector]
    } else {
        vec![Signature::Error; arg_count]
    }
}

// COUNTIFS from 1 and SUMIFS from 2: every other argument is a criterion, which a plain formula
// intersects as COUNTIF does.
fn args_signature_ifs(arg_count: usize, first_criterion: usize) -> Vec<Signature> {
    (0..arg_count)
        .map(|index| {
            if index >= first_criterion && (index - first_criterion).is_multiple_of(2) {
                Signature::Scalar
            } else {
                Signature::Vector
            }
        })
        .collect()
}

fn args_signature_hlookup(arg_count: usize) -> Vec<Signature> {
    if arg_count == 3 {
        vec![Signature::Scalar, Signature::Vector, Signature::Scalar]
    } else if arg_count == 4 {
        vec![
            Signature::Scalar,
            Signature::Vector,
            Signature::Scalar,
            Signature::Vector,
        ]
    } else {
        vec![Signature::Error; arg_count]
    }
}

fn args_signature_index(arg_count: usize) -> Vec<Signature> {
    if arg_count == 2 {
        vec![Signature::Vector, Signature::Scalar]
    } else if arg_count == 3 {
        vec![Signature::Vector, Signature::Scalar, Signature::Scalar]
    } else if arg_count == 4 {
        vec![
            Signature::Vector,
            Signature::Scalar,
            Signature::Scalar,
            Signature::Scalar,
        ]
    } else {
        vec![Signature::Error; arg_count]
    }
}

fn args_signature_lookup(arg_count: usize) -> Vec<Signature> {
    if arg_count == 2 {
        vec![Signature::Scalar, Signature::Vector]
    } else if arg_count == 3 {
        vec![Signature::Scalar, Signature::Vector, Signature::Vector]
    } else {
        vec![Signature::Error; arg_count]
    }
}

fn args_signature_match(arg_count: usize) -> Vec<Signature> {
    if arg_count == 2 {
        vec![Signature::Scalar, Signature::Vector]
    } else if arg_count == 3 {
        vec![Signature::Scalar, Signature::Vector, Signature::Scalar]
    } else {
        vec![Signature::Error; arg_count]
    }
}

fn args_signature_offset(arg_count: usize) -> Vec<Signature> {
    if arg_count == 3 {
        vec![Signature::Vector, Signature::Scalar, Signature::Scalar]
    } else if arg_count == 4 {
        vec![
            Signature::Vector,
            Signature::Scalar,
            Signature::Scalar,
            Signature::Scalar,
        ]
    } else if arg_count == 5 {
        vec![
            Signature::Vector,
            Signature::Scalar,
            Signature::Scalar,
            Signature::Scalar,
            Signature::Scalar,
        ]
    } else {
        vec![Signature::Error; arg_count]
    }
}

// CELL describes the top left cell of the reference in its second argument.
fn args_signature_cell(arg_count: usize) -> Vec<Signature> {
    match arg_count {
        1 => vec![Signature::Scalar],
        2 => vec![Signature::Scalar, Signature::Vector],
        _ => vec![Signature::Error; arg_count],
    }
}

fn args_signature_row(arg_count: usize) -> Vec<Signature> {
    if arg_count == 0 {
        vec![]
    } else if arg_count == 1 {
        vec![Signature::Vector]
    } else {
        vec![Signature::Error; arg_count]
    }
}

fn args_signature_xlookup(arg_count: usize) -> Vec<Signature> {
    if !(3..=6).contains(&arg_count) {
        return vec![Signature::Error; arg_count];
    }
    let mut result = vec![Signature::Scalar; arg_count];
    result[1] = Signature::Vector;
    result[2] = Signature::Vector;
    result
}

fn args_signature_sort(arg_count: usize) -> Vec<Signature> {
    if !(1..=4).contains(&arg_count) {
        return vec![Signature::Error; arg_count];
    }
    let mut result = vec![Signature::Scalar; arg_count];
    result[0] = Signature::Vector;
    result
}

fn args_signature_sortby(arg_count: usize) -> Vec<Signature> {
    // Valid: 2, 3, 5, 7, ... (n==2 || n==3 || n>=5 with odd count)
    if arg_count < 2 || (arg_count > 3 && arg_count.is_multiple_of(2)) {
        return vec![Signature::Error; arg_count];
    }
    // arg[0] = array (Vector), arg[1] = by_array1 (Vector),
    // optional arg[2] = sort_order1 (Scalar), then pairs (Vector, Scalar)
    let mut result = vec![Signature::Scalar; arg_count];
    result[0] = Signature::Vector;
    let mut i = 1;
    while i < arg_count {
        result[i] = Signature::Vector; // by_array
        i += 2; // skip the sort_order (Scalar)
    }
    result
}

fn args_signature_unique(arg_count: usize) -> Vec<Signature> {
    if !(1..=3).contains(&arg_count) {
        return vec![Signature::Error; arg_count];
    }
    let mut result = vec![Signature::Scalar; arg_count];
    result[0] = Signature::Vector;
    result
}

fn args_signature_filter(arg_count: usize) -> Vec<Signature> {
    if !(2..=3).contains(&arg_count) {
        return vec![Signature::Error; arg_count];
    }
    let mut result = vec![Signature::Scalar; arg_count];
    result[0] = Signature::Vector;
    result[1] = Signature::Vector;
    result
}

fn args_signature_sequence(arg_count: usize) -> Vec<Signature> {
    if !(1..=4).contains(&arg_count) {
        return vec![Signature::Error; arg_count];
    }
    vec![Signature::Scalar; arg_count]
}

fn args_signature_randarray(arg_count: usize) -> Vec<Signature> {
    if arg_count > 5 {
        return vec![Signature::Error; arg_count];
    }
    vec![Signature::Scalar; arg_count]
}

fn args_signature_take(arg_count: usize) -> Vec<Signature> {
    if !(2..=3).contains(&arg_count) {
        return vec![Signature::Error; arg_count];
    }
    let mut result = vec![Signature::Scalar; arg_count];
    result[0] = Signature::Vector;
    result
}

fn args_signature_drop(arg_count: usize) -> Vec<Signature> {
    if !(2..=3).contains(&arg_count) {
        return vec![Signature::Error; arg_count];
    }
    let mut result = vec![Signature::Scalar; arg_count];
    result[0] = Signature::Vector;
    result
}

fn args_signature_tocol(arg_count: usize) -> Vec<Signature> {
    if !(1..=3).contains(&arg_count) {
        return vec![Signature::Error; arg_count];
    }
    let mut result = vec![Signature::Scalar; arg_count];
    result[0] = Signature::Vector;
    result
}

fn args_signature_bycol_byrow(arg_count: usize) -> Vec<Signature> {
    if arg_count != 2 {
        return vec![Signature::Error; arg_count];
    }
    vec![Signature::Vector, Signature::Scalar]
}

fn args_signature_map(arg_count: usize) -> Vec<Signature> {
    if arg_count < 2 {
        return vec![Signature::Error; arg_count];
    }
    // All args except the last (lambda) are Vector; the lambda is Scalar.
    let mut result = vec![Signature::Vector; arg_count];
    result[arg_count - 1] = Signature::Scalar;
    result
}

fn args_signature_reduce(arg_count: usize) -> Vec<Signature> {
    match arg_count {
        2 => vec![Signature::Vector, Signature::Scalar],
        3 => vec![Signature::Scalar, Signature::Vector, Signature::Scalar],
        _ => vec![Signature::Error; arg_count],
    }
}

fn args_signature_scan(arg_count: usize) -> Vec<Signature> {
    match arg_count {
        2 => vec![Signature::Vector, Signature::Scalar],
        3 => vec![Signature::Scalar, Signature::Vector, Signature::Scalar],
        _ => vec![Signature::Error; arg_count],
    }
}

fn args_signature_textsplit(arg_count: usize) -> Vec<Signature> {
    if !(2..=6).contains(&arg_count) {
        return vec![Signature::Error; arg_count];
    }
    // col_delimiter (index 1) and row_delimiter (index 2) can be arrays
    let mut result = vec![Signature::Scalar; arg_count];
    result[1] = Signature::Vector;
    if arg_count >= 3 {
        result[2] = Signature::Vector;
    }
    result
}

fn args_signature_textafter(arg_count: usize) -> Vec<Signature> {
    if !(2..=6).contains(&arg_count) {
        vec![Signature::Scalar; arg_count]
    } else {
        vec![Signature::Error; arg_count]
    }
}

fn args_signature_textjoin(arg_count: usize) -> Vec<Signature> {
    if arg_count >= 3 {
        let mut result = vec![Signature::Vector; arg_count];
        result[0] = Signature::Scalar;
        result[1] = Signature::Scalar;
        result
    } else {
        vec![Signature::Error; arg_count]
    }
}

fn args_signature_npv(arg_count: usize) -> Vec<Signature> {
    if arg_count < 2 {
        return vec![Signature::Error; arg_count];
    }
    let mut result = vec![Signature::Vector; arg_count];
    result[0] = Signature::Scalar;
    result
}

fn args_signature_irr(arg_count: usize) -> Vec<Signature> {
    if arg_count > 2 {
        vec![Signature::Error; arg_count]
    } else if arg_count == 1 {
        vec![Signature::Vector]
    } else {
        vec![Signature::Vector, Signature::Scalar]
    }
}

fn args_signature_xirr(arg_count: usize) -> Vec<Signature> {
    if arg_count == 2 {
        vec![Signature::Vector; arg_count]
    } else if arg_count == 3 {
        vec![Signature::Vector, Signature::Vector, Signature::Scalar]
    } else {
        vec![Signature::Error; arg_count]
    }
}

fn args_signature_mirr(arg_count: usize) -> Vec<Signature> {
    if arg_count != 3 {
        vec![Signature::Error; arg_count]
    } else {
        vec![Signature::Vector, Signature::Scalar, Signature::Scalar]
    }
}

fn args_signature_xnpv(arg_count: usize) -> Vec<Signature> {
    if arg_count != 3 {
        vec![Signature::Error; arg_count]
    } else {
        vec![Signature::Scalar, Signature::Vector, Signature::Vector]
    }
}

// NETWORKDAYS(start_date, end_date, [holidays])
// Parameters: start_date (scalar), end_date (scalar), holidays (optional vector)
fn args_signature_networkdays(arg_count: usize) -> Vec<Signature> {
    if arg_count == 2 {
        vec![Signature::Scalar, Signature::Scalar]
    } else if arg_count == 3 {
        vec![Signature::Scalar, Signature::Scalar, Signature::Vector]
    } else {
        vec![Signature::Error; arg_count]
    }
}

// NETWORKDAYS.INTL(start_date, end_date, [weekend], [holidays])
// Parameters: start_date (scalar), end_date (scalar), weekend (optional scalar), holidays (optional vector)
fn args_signature_networkdays_intl(arg_count: usize) -> Vec<Signature> {
    if arg_count == 2 {
        vec![Signature::Scalar, Signature::Scalar]
    } else if arg_count == 3 {
        vec![Signature::Scalar, Signature::Scalar, Signature::Scalar]
    } else if arg_count == 4 {
        vec![
            Signature::Scalar,
            Signature::Scalar,
            Signature::Scalar,
            Signature::Vector,
        ]
    } else {
        vec![Signature::Error; arg_count]
    }
}

// FIXME: This is terrible duplications of efforts. We use the signature in at least three different places:
// 1. When computing the function
// 2. Checking the arguments to see if we need to insert the implicit intersection operator
// 3. Understanding the return value
//
fn args_signature_xmatch(arg_count: usize) -> Vec<Signature> {
    if !(2..=4).contains(&arg_count) {
        return vec![Signature::Error; arg_count];
    }
    let mut result = vec![Signature::Scalar; arg_count];
    result[1] = Signature::Vector;
    result
}

fn args_signature_trimrange(arg_count: usize) -> Vec<Signature> {
    if !(1..=3).contains(&arg_count) {
        return vec![Signature::Error; arg_count];
    }
    let mut result = vec![Signature::Scalar; arg_count];
    result[0] = Signature::Vector;
    result
}

fn args_signature_address(arg_count: usize) -> Vec<Signature> {
    if !(2..=5).contains(&arg_count) {
        return vec![Signature::Error; arg_count];
    }
    vec![Signature::Scalar; arg_count]
}

fn args_signature_choosecols(arg_count: usize) -> Vec<Signature> {
    if arg_count < 2 {
        return vec![Signature::Error; arg_count];
    }
    let mut result = vec![Signature::Scalar; arg_count];
    result[0] = Signature::Vector;
    result
}

fn args_signature_expand(arg_count: usize) -> Vec<Signature> {
    if !(2..=4).contains(&arg_count) {
        return vec![Signature::Error; arg_count];
    }
    let mut result = vec![Signature::Scalar; arg_count];
    result[0] = Signature::Vector;
    result
}

fn args_signature_wrapcols(arg_count: usize) -> Vec<Signature> {
    if !(2..=3).contains(&arg_count) {
        return vec![Signature::Error; arg_count];
    }
    let mut result = vec![Signature::Scalar; arg_count];
    result[0] = Signature::Vector;
    result
}

/// Whether Excel evaluates the argument at `index` as an array even in a plain formula, so that
/// nothing inside it is intersected, at any depth: `SUMPRODUCT(ABS(A1:A3))` reads three cells
/// while `SUM(ABS(A1:A3))` reads one.
///
/// These are the arguments of class "array" in the token classes of the Excel file format, plus
/// those of LOOKUP, INDEX, FREQUENCY and the newer names of the statistical functions, as Excel
/// 2021 reads them. MATCH is not among them.
fn is_array_argument(kind: &Function, index: usize) -> bool {
    match kind {
        Function::Sumproduct
        | Function::Mmult
        | Function::Mdeterm
        | Function::Minverse
        | Function::Transpose
        | Function::Rows
        | Function::Columns
        | Function::Sumx2my2
        | Function::Sumx2py2
        | Function::Sumxmy2
        | Function::Correl
        | Function::Pearson
        | Function::Rsq
        | Function::Slope
        | Function::Intercept
        | Function::Steyx
        | Function::CovarCompat
        | Function::ChiTestCompat
        | Function::FTestCompat
        | Function::ModeCompat
        | Function::CovarianceP
        | Function::ChisqTest
        | Function::FTest
        | Function::ModeSingl
        | Function::ModeMult
        | Function::CovarianceS
        | Function::Frequency => true,
        Function::Index | Function::Irr | Function::Mirr => index == 0,
        Function::Lookup | Function::Forecast | Function::ForecastLinear => index > 0,
        Function::Prob | Function::TTestCompat | Function::TTest | Function::Filter => index < 2,
        Function::Xlookup => index == 1 || index == 2,
        Function::Xmatch => index == 1,
        Function::Sort | Function::Unique => index == 0,
        _ => false,
    }
}

type VisitConstant = fn(&mut Node) -> bool;

// Deliberate Excel quirk: a plain formula reads one element of an array constant only as a
// position of INDEX, `SUM(INDEX(A1:B5,@{1,2}+0,0))`, or of an OFFSET whose cells a total reads,
// `SUM(OFFSET(B1,@{1,2},0))`. Inside `SUMIF(OFFSET(B1,{1,2},0),">0")` it reads them all.
fn visit_cut_constants(
    kind: &Function,
    index: usize,
    context: Context,
    argument: &mut Node,
    visit: VisitConstant,
) -> bool {
    if matches!(kind, Function::Index) && index > 0 {
        visit_operands(argument, visit)
    } else if context == Context::Reference && is_reference_argument(kind, index) {
        visit_area_positions(argument, visit)
    } else {
        false
    }
}

fn visit_area_positions(node: &mut Node, visit: VisitConstant) -> bool {
    match node {
        Node::ParenthesesKind { child } => visit_area_positions(child, visit),
        Node::FunctionKind { kind, args } => {
            let kind = &*kind;
            let count = args.len();
            let mut changed = false;
            for (index, arg) in args.iter_mut().enumerate() {
                changed |= match kind {
                    Function::Offset if index > 0 => visit_operands(arg, visit),
                    Function::Indirect => visit_operands(arg, visit),
                    kind if gives_an_argument(kind)
                        && !is_deciding_argument(kind, index, count) =>
                    {
                        visit_area_positions(arg, visit)
                    }
                    _ => false,
                };
            }
            changed
        }
        _ => false,
    }
}

fn visit_operands(node: &mut Node, visit: VisitConstant) -> bool {
    match node {
        Node::ParenthesesKind { child } => visit_operands(child, visit),
        Node::UnaryKind { right, .. } => visit_operands(right, visit),
        Node::OpConcatenateKind { left, right }
        | Node::OpSumKind { left, right, .. }
        | Node::OpProductKind { left, right, .. }
        | Node::OpPowerKind { left, right, .. }
        | Node::CompareKind { left, right, .. } => {
            let left_changed = visit_operands(left, visit);
            visit_operands(right, visit) || left_changed
        }
        node => visit(node),
    }
}

fn cut_constant(node: &mut Node) -> bool {
    if !matches!(node, Node::ArrayKind(_)) {
        return false;
    }
    let constant = std::mem::replace(node, Node::EmptyArgKind);
    *node = Node::ImplicitIntersection {
        automatic: true,
        child: Box::new(constant),
    };
    true
}

fn remove_constant_cut(node: &mut Node) -> bool {
    let constant = match node {
        Node::ImplicitIntersection { child, .. } if matches!(**child, Node::ArrayKind(_)) => {
            std::mem::replace(child.as_mut(), Node::EmptyArgKind)
        }
        _ => return false,
    };
    *node = constant;
    true
}

fn refuses_a_range(kind: &Function, index: usize) -> bool {
    one_value_rule(kind)
        .is_some_and(|rule| rule.refuses_ranges() && rule.reads_one_value(kind, index))
}

pub(crate) fn gives_an_argument(kind: &Function) -> bool {
    matches!(
        kind,
        Function::If
            | Function::Choose
            | Function::Iferror
            | Function::Ifna
            | Function::Ifs
            | Function::Switch
    )
}

// Whether a function that gives one of its arguments reads this one to choose.
pub(crate) fn is_deciding_argument(kind: &Function, index: usize, arg_count: usize) -> bool {
    match kind {
        Function::Ifs => index.is_multiple_of(2),
        // A last argument without a pair is what SWITCH gives when nothing matches.
        Function::Switch => index == 0 || (!index.is_multiple_of(2) && index + 1 < arg_count),
        _ => index == 0,
    }
}

/// Whether the argument at `index` is of class "reference" in the token classes of the Excel file
/// format: `SUM(A1:A3)` reads three cells but `SUM(A1:A3*B1:B3)`, in a plain formula, one of each.
/// The newer names of a function are taken as the old ones are.
fn is_reference_argument(kind: &Function, index: usize) -> bool {
    match kind {
        Function::Sum
        | Function::Product
        | Function::Sumsq
        | Function::Max
        | Function::MaxA
        | Function::Min
        | Function::MinA
        | Function::Count
        | Function::Counta
        | Function::Average
        | Function::Averagea
        | Function::Avedev
        | Function::Devsq
        | Function::Geomean
        | Function::Harmean
        | Function::Median
        | Function::Kurt
        | Function::Skew
        | Function::SkewP
        | Function::Stdev
        | Function::Stdeva
        | Function::Stdevpa
        | Function::StDevP
        | Function::StDevS
        | Function::StDevPCompat
        | Function::VarA
        | Function::VarpA
        | Function::VarP
        | Function::VarS
        | Function::VarCompat
        | Function::VarPCompat
        | Function::Concat
        | Function::And
        | Function::Or
        | Function::Xor => true,
        Function::Large
        | Function::Small
        | Function::Trimmean
        | Function::PercentileCompat
        | Function::PercentileExc
        | Function::PercentileInc
        | Function::PercentrankCompat
        | Function::PercentrankExc
        | Function::PercentrankInc
        | Function::QuartileCompat
        | Function::QuartileExc
        | Function::QuartileInc => index == 0,
        Function::Match => index == 1,
        Function::Npv => index > 0,
        Function::Textjoin => index > 1,
        _ => false,
    }
}

// The signature of the functions should be defined only once

// Given a function and a number of arguments this returns the arguments at each position
// are expected to be scalars or vectors (array/ranges).
// Sets signature::Error to all arguments if the number of arguments is incorrect.
fn get_function_args_signature(kind: &Function, arg_count: usize) -> Vec<Signature> {
    match kind {
        Function::And => vec![Signature::Vector; arg_count],
        Function::False => args_signature_no_args(arg_count),
        Function::If => args_signature_scalars(arg_count, 2, 1),
        Function::Iferror => args_signature_scalars(arg_count, 2, 0),
        Function::Ifna => args_signature_scalars(arg_count, 2, 0),
        Function::Ifs => vec![Signature::Scalar; arg_count],
        Function::Lambda => args_signature_lambda(arg_count),
        Function::Let => args_signature_let(arg_count),
        Function::Not => args_signature_scalars(arg_count, 1, 0),
        Function::Or => vec![Signature::Vector; arg_count],
        Function::Switch => vec![Signature::Scalar; arg_count],
        Function::True => args_signature_no_args(arg_count),
        Function::Xor => vec![Signature::Vector; arg_count],
        Function::Abs => args_signature_scalars(arg_count, 1, 0),
        Function::Acos => args_signature_scalars(arg_count, 1, 0),
        Function::Acosh => args_signature_scalars(arg_count, 1, 0),
        Function::Asin => args_signature_scalars(arg_count, 1, 0),
        Function::Asinh => args_signature_scalars(arg_count, 1, 0),
        Function::Atan => args_signature_scalars(arg_count, 1, 0),
        Function::Atan2 => args_signature_scalars(arg_count, 2, 0),
        Function::Atanh => args_signature_scalars(arg_count, 1, 0),
        Function::Choose => vec![Signature::Scalar; arg_count],
        Function::Column => args_signature_row(arg_count),
        Function::Columns => args_signature_one_vector(arg_count),
        Function::Ln => args_signature_scalars(arg_count, 1, 0),
        Function::Log => args_signature_scalars(arg_count, 1, 1),
        Function::Log10 => args_signature_scalars(arg_count, 1, 0),
        Function::Cos => args_signature_scalars(arg_count, 1, 0),
        Function::Cosh => args_signature_scalars(arg_count, 1, 0),
        Function::Max => vec![Signature::Vector; arg_count],
        Function::Min => vec![Signature::Vector; arg_count],
        Function::Pi => args_signature_no_args(arg_count),
        Function::Power => args_signature_scalars(arg_count, 2, 0),
        Function::Product => vec![Signature::Vector; arg_count],
        Function::Round => args_signature_scalars(arg_count, 2, 0),
        Function::Rounddown => args_signature_scalars(arg_count, 2, 0),
        Function::Roundup => args_signature_scalars(arg_count, 2, 0),
        Function::Sin => args_signature_scalars(arg_count, 1, 0),
        Function::Sinh => args_signature_scalars(arg_count, 1, 0),
        Function::Sqrt => args_signature_scalars(arg_count, 1, 0),
        Function::Sqrtpi => args_signature_scalars(arg_count, 1, 0),
        Function::Sum => vec![Signature::Vector; arg_count],
        Function::Sumif => args_signature_sumif(arg_count),
        Function::Sumifs => args_signature_ifs(arg_count, 2),
        Function::Tan => args_signature_scalars(arg_count, 1, 0),
        Function::Tanh => args_signature_scalars(arg_count, 1, 0),
        Function::ErrorType => args_signature_scalars(arg_count, 1, 0),
        Function::Isblank => args_signature_scalars(arg_count, 1, 0),
        Function::Iserr => args_signature_scalars(arg_count, 1, 0),
        Function::Iserror => args_signature_scalars(arg_count, 1, 0),
        Function::Iseven => args_signature_whole_range(arg_count),
        Function::Isformula => args_signature_scalars(arg_count, 1, 0),
        Function::Islogical => args_signature_scalars(arg_count, 1, 0),
        Function::Isna => args_signature_scalars(arg_count, 1, 0),
        Function::Isnontext => args_signature_scalars(arg_count, 1, 0),
        Function::Isnumber => args_signature_scalars(arg_count, 1, 0),
        Function::Isodd => args_signature_whole_range(arg_count),
        Function::Isomitted => args_signature_scalars(arg_count, 1, 0),
        Function::Isref => args_signature_one_vector(arg_count),
        Function::Istext => args_signature_scalars(arg_count, 1, 0),
        Function::Na => args_signature_no_args(arg_count),
        Function::Sheet => args_signature_row(arg_count),
        Function::Type => args_signature_scalars(arg_count, 1, 0),
        Function::Address => args_signature_address(arg_count),
        Function::Areas => args_signature_one_vector(arg_count),
        Function::Choosecols => args_signature_choosecols(arg_count),
        Function::Chooserows => args_signature_choosecols(arg_count),
        Function::Expand => args_signature_expand(arg_count),
        Function::Hlookup => args_signature_hlookup(arg_count),
        Function::Hstack => vec![Signature::Vector; arg_count],
        Function::Index => args_signature_index(arg_count),
        Function::Indirect => args_signature_scalars(arg_count, 1, 0),
        Function::Lookup => args_signature_lookup(arg_count),
        Function::Match => args_signature_match(arg_count),
        Function::Offset => args_signature_offset(arg_count),
        Function::Row => args_signature_row(arg_count),
        Function::Rows => args_signature_one_vector(arg_count),
        Function::Vlookup => args_signature_hlookup(arg_count),
        Function::Vstack => vec![Signature::Vector; arg_count],
        Function::Wrapcols => args_signature_wrapcols(arg_count),
        Function::Wraprows => args_signature_wrapcols(arg_count),
        Function::Xlookup => args_signature_xlookup(arg_count),
        Function::Xmatch => args_signature_xmatch(arg_count),
        Function::Trimrange => args_signature_trimrange(arg_count),
        Function::Sort => args_signature_sort(arg_count),
        Function::Sortby => args_signature_sortby(arg_count),
        Function::Unique => args_signature_unique(arg_count),
        Function::Filter => args_signature_filter(arg_count),
        Function::Take => args_signature_take(arg_count),
        Function::Drop => args_signature_drop(arg_count),
        Function::Tocol => args_signature_tocol(arg_count),
        Function::Torow => args_signature_tocol(arg_count),
        Function::Transpose => args_signature_one_vector(arg_count),
        Function::Mmult => {
            if arg_count == 2 {
                vec![Signature::Vector, Signature::Vector]
            } else {
                vec![Signature::Error; arg_count]
            }
        }
        Function::Bycol => args_signature_bycol_byrow(arg_count),
        Function::Byrow => args_signature_bycol_byrow(arg_count),
        Function::Map => args_signature_map(arg_count),
        Function::Reduce => args_signature_reduce(arg_count),
        Function::Scan => args_signature_scan(arg_count),
        Function::Makearray => vec![Signature::Scalar; 3],
        Function::Sequence => args_signature_sequence(arg_count),
        Function::Randarray => args_signature_randarray(arg_count),
        Function::Textsplit => args_signature_textsplit(arg_count),
        Function::Concat => vec![Signature::Vector; arg_count],
        Function::Concatenate => vec![Signature::Scalar; arg_count],
        Function::Exact => args_signature_scalars(arg_count, 2, 0),
        Function::Find => args_signature_scalars(arg_count, 2, 1),
        Function::Left => args_signature_scalars(arg_count, 1, 1),
        Function::Len => args_signature_scalars(arg_count, 1, 0),
        Function::Lower => args_signature_scalars(arg_count, 1, 0),
        Function::Mid => args_signature_scalars(arg_count, 3, 0),
        Function::Rept => args_signature_scalars(arg_count, 2, 0),
        Function::Right => args_signature_scalars(arg_count, 2, 1),
        Function::Search => args_signature_scalars(arg_count, 2, 1),
        Function::Substitute => args_signature_scalars(arg_count, 3, 1),
        Function::Regexextract => args_signature_scalars(arg_count, 2, 1),
        Function::Regexreplace => args_signature_scalars(arg_count, 3, 0),
        Function::Regextest => args_signature_scalars(arg_count, 2, 0),
        Function::T => args_signature_whole_range(arg_count),
        Function::Text => args_signature_scalars(arg_count, 2, 0),
        Function::Textafter => args_signature_textafter(arg_count),
        Function::Textbefore => args_signature_textafter(arg_count),
        Function::Textjoin => args_signature_textjoin(arg_count),
        Function::Trim => args_signature_scalars(arg_count, 1, 0),
        Function::Upper => args_signature_scalars(arg_count, 1, 0),
        Function::Value => args_signature_scalars(arg_count, 1, 0),
        Function::Valuetotext => args_signature_scalars(arg_count, 1, 1),
        Function::Average => vec![Signature::Vector; arg_count],
        Function::Avedev => vec![Signature::Vector; arg_count],
        Function::Averagea => vec![Signature::Vector; arg_count],
        Function::Averageif => args_signature_sumif(arg_count),
        Function::Averageifs => args_signature_ifs(arg_count, 2),
        Function::Count => vec![Signature::Vector; arg_count],
        Function::Counta => vec![Signature::Vector; arg_count],
        Function::Countblank => vec![Signature::Vector; arg_count],
        Function::Countif => args_signature_sumif(arg_count),
        Function::Countifs => args_signature_ifs(arg_count, 1),
        Function::Maxifs => args_signature_ifs(arg_count, 2),
        Function::Minifs => args_signature_ifs(arg_count, 2),
        Function::Date => args_signature_scalars(arg_count, 3, 0),
        Function::Datedif => args_signature_scalars(arg_count, 3, 0),
        Function::Datevalue => args_signature_scalars(arg_count, 1, 0),
        Function::Day => args_signature_scalars(arg_count, 1, 0),
        Function::Edate => args_signature_scalars(arg_count, 2, 0),
        Function::Eomonth => args_signature_scalars(arg_count, 2, 0),
        Function::Month => args_signature_scalars(arg_count, 1, 0),
        Function::Time => args_signature_scalars(arg_count, 3, 0),
        Function::Timevalue => args_signature_scalars(arg_count, 1, 0),
        Function::Hour => args_signature_scalars(arg_count, 1, 0),
        Function::Minute => args_signature_scalars(arg_count, 1, 0),
        Function::Second => args_signature_scalars(arg_count, 1, 0),
        Function::Now => args_signature_no_args(arg_count),
        Function::Today => args_signature_no_args(arg_count),
        Function::Year => args_signature_scalars(arg_count, 1, 0),
        Function::Days => args_signature_scalars(arg_count, 2, 0),
        Function::Days360 => args_signature_scalars(arg_count, 2, 1),
        Function::Weekday => args_signature_scalars(arg_count, 1, 1),
        Function::Weeknum => args_signature_scalars(arg_count, 1, 1),
        Function::Workday => args_signature_networkdays(arg_count),
        Function::WorkdayIntl => args_signature_networkdays_intl(arg_count),
        Function::Yearfrac => args_signature_scalars(arg_count, 2, 1),
        Function::Isoweeknum => args_signature_scalars(arg_count, 1, 0),
        Function::Accrint => args_signature_scalars(arg_count, 6, 2),
        Function::Accrintm => args_signature_scalars(arg_count, 3, 2),
        Function::Disc => args_signature_scalars(arg_count, 4, 1),
        Function::Fvschedule => vec![Signature::Scalar, Signature::Vector],
        Function::Intrate => args_signature_scalars(arg_count, 4, 1),
        Function::Pricedisc => args_signature_scalars(arg_count, 4, 1),
        Function::Pricemat => args_signature_scalars(arg_count, 5, 1),
        Function::Received => args_signature_scalars(arg_count, 4, 1),
        Function::Yielddisc => args_signature_scalars(arg_count, 4, 1),
        Function::Yieldmat => args_signature_scalars(arg_count, 5, 1),
        Function::Cumipmt => args_signature_scalars(arg_count, 6, 0),
        Function::Cumprinc => args_signature_scalars(arg_count, 6, 0),
        Function::Db => args_signature_scalars(arg_count, 4, 1),
        Function::Ddb => args_signature_scalars(arg_count, 4, 1),
        Function::Dollarde => args_signature_scalars(arg_count, 2, 0),
        Function::Dollarfr => args_signature_scalars(arg_count, 2, 0),
        Function::Effect => args_signature_scalars(arg_count, 2, 0),
        Function::Fv => args_signature_scalars(arg_count, 3, 2),
        Function::Ipmt => args_signature_scalars(arg_count, 4, 2),
        Function::Irr => args_signature_irr(arg_count),
        Function::Ispmt => args_signature_scalars(arg_count, 4, 0),
        Function::Mirr => args_signature_mirr(arg_count),
        Function::Nominal => args_signature_scalars(arg_count, 2, 0),
        Function::Nper => args_signature_scalars(arg_count, 3, 2),
        Function::Npv => args_signature_npv(arg_count),
        Function::Pduration => args_signature_scalars(arg_count, 3, 0),
        Function::Pmt => args_signature_scalars(arg_count, 3, 2),
        Function::Ppmt => args_signature_scalars(arg_count, 4, 2),
        Function::Pv => args_signature_scalars(arg_count, 3, 2),
        Function::Rate => args_signature_scalars(arg_count, 3, 3),
        Function::Rri => args_signature_scalars(arg_count, 3, 0),
        Function::Sln => args_signature_scalars(arg_count, 3, 0),
        Function::Syd => args_signature_scalars(arg_count, 4, 0),
        Function::Tbilleq => args_signature_scalars(arg_count, 3, 0),
        Function::Tbillprice => args_signature_scalars(arg_count, 3, 0),
        Function::Tbillyield => args_signature_scalars(arg_count, 3, 0),
        Function::Xirr => args_signature_xirr(arg_count),
        Function::Xnpv => args_signature_xnpv(arg_count),
        Function::Duration => args_signature_scalars(arg_count, 5, 1),
        Function::Mduration => args_signature_scalars(arg_count, 5, 1),
        Function::Price => args_signature_scalars(arg_count, 6, 1),
        Function::Yield => args_signature_scalars(arg_count, 6, 1),
        Function::Oddfprice => args_signature_scalars(arg_count, 8, 1),
        Function::Oddfyield => args_signature_scalars(arg_count, 8, 1),
        Function::Oddlprice => args_signature_scalars(arg_count, 7, 1),
        Function::Oddlyield => args_signature_scalars(arg_count, 7, 1),
        Function::Coupdaybs => args_signature_scalars(arg_count, 3, 1),
        Function::Coupdays => args_signature_scalars(arg_count, 3, 1),
        Function::Coupdaysnc => args_signature_scalars(arg_count, 3, 1),
        Function::Coupncd => args_signature_scalars(arg_count, 3, 1),
        Function::Coupnum => args_signature_scalars(arg_count, 3, 1),
        Function::Couppcd => args_signature_scalars(arg_count, 3, 1),
        Function::Amordegrc => args_signature_scalars(arg_count, 6, 1),
        Function::Amorlinc => args_signature_scalars(arg_count, 6, 1),
        Function::Vdb => args_signature_scalars(arg_count, 5, 2),
        Function::Besseli => args_signature_scalars(arg_count, 2, 0),
        Function::Besselj => args_signature_scalars(arg_count, 2, 0),
        Function::Besselk => args_signature_scalars(arg_count, 2, 0),
        Function::Bessely => args_signature_scalars(arg_count, 2, 0),
        Function::Erf => args_signature_scalars(arg_count, 1, 1),
        Function::Erfc => args_signature_scalars(arg_count, 1, 0),
        Function::ErfcPrecise => args_signature_scalars(arg_count, 1, 0),
        Function::ErfPrecise => args_signature_scalars(arg_count, 1, 0),
        Function::Bin2dec => args_signature_scalars(arg_count, 1, 0),
        Function::Bin2hex => args_signature_scalars(arg_count, 1, 0),
        Function::Bin2oct => args_signature_scalars(arg_count, 1, 0),
        Function::Dec2Bin => args_signature_scalars(arg_count, 1, 0),
        Function::Dec2hex => args_signature_scalars(arg_count, 1, 0),
        Function::Dec2oct => args_signature_scalars(arg_count, 1, 0),
        Function::Hex2bin => args_signature_scalars(arg_count, 1, 0),
        Function::Hex2dec => args_signature_scalars(arg_count, 1, 0),
        Function::Hex2oct => args_signature_scalars(arg_count, 1, 0),
        Function::Oct2bin => args_signature_scalars(arg_count, 1, 0),
        Function::Oct2dec => args_signature_scalars(arg_count, 1, 0),
        Function::Oct2hex => args_signature_scalars(arg_count, 1, 0),
        Function::Bitand => args_signature_scalars(arg_count, 2, 0),
        Function::Bitlshift => args_signature_scalars(arg_count, 2, 0),
        Function::Bitor => args_signature_scalars(arg_count, 2, 0),
        Function::Bitrshift => args_signature_scalars(arg_count, 2, 0),
        Function::Bitxor => args_signature_scalars(arg_count, 2, 0),
        Function::Complex => args_signature_scalars(arg_count, 2, 1),
        Function::Imabs => args_signature_scalars(arg_count, 1, 0),
        Function::Imaginary => args_signature_scalars(arg_count, 1, 0),
        Function::Imargument => args_signature_scalars(arg_count, 1, 0),
        Function::Imconjugate => args_signature_scalars(arg_count, 1, 0),
        Function::Imcos => args_signature_scalars(arg_count, 1, 0),
        Function::Imcosh => args_signature_scalars(arg_count, 1, 0),
        Function::Imcot => args_signature_scalars(arg_count, 1, 0),
        Function::Imcsc => args_signature_scalars(arg_count, 1, 0),
        Function::Imcsch => args_signature_scalars(arg_count, 1, 0),
        Function::Imdiv => args_signature_scalars(arg_count, 2, 0),
        Function::Imexp => args_signature_scalars(arg_count, 1, 0),
        Function::Imln => args_signature_scalars(arg_count, 1, 0),
        Function::Imlog10 => args_signature_scalars(arg_count, 1, 0),
        Function::Imlog2 => args_signature_scalars(arg_count, 1, 0),
        Function::Impower => args_signature_scalars(arg_count, 2, 0),
        Function::Improduct => args_signature_scalars(arg_count, 2, 0),
        Function::Imreal => args_signature_scalars(arg_count, 1, 0),
        Function::Imsec => args_signature_scalars(arg_count, 1, 0),
        Function::Imsech => args_signature_scalars(arg_count, 1, 0),
        Function::Imsin => args_signature_scalars(arg_count, 1, 0),
        Function::Imsinh => args_signature_scalars(arg_count, 1, 0),
        Function::Imsqrt => args_signature_scalars(arg_count, 1, 0),
        Function::Imsub => args_signature_scalars(arg_count, 2, 0),
        Function::Imsum => args_signature_scalars(arg_count, 2, 0),
        Function::Imtan => args_signature_scalars(arg_count, 1, 0),
        Function::Convert => args_signature_scalars(arg_count, 3, 0),
        Function::Delta => args_signature_scalars(arg_count, 1, 1),
        Function::Gestep => args_signature_scalars(arg_count, 1, 1),
        Function::Subtotal => args_signature_npv(arg_count),
        Function::Rand => args_signature_no_args(arg_count),
        Function::Randbetween => args_signature_scalars(arg_count, 2, 0),
        Function::Formulatext => args_signature_scalars(arg_count, 1, 0),
        Function::Unicode => args_signature_scalars(arg_count, 1, 0),
        Function::Unichar => args_signature_scalars(arg_count, 1, 0),
        Function::Char => args_signature_scalars(arg_count, 1, 0),
        Function::Clean => args_signature_scalars(arg_count, 1, 0),
        Function::Code => args_signature_scalars(arg_count, 1, 0),
        Function::Asc => args_signature_scalars(arg_count, 1, 0),
        Function::Arraytotext => args_signature_arraytotext(arg_count),
        Function::Dollar => args_signature_scalars(arg_count, 1, 1),
        Function::Findb => args_signature_scalars(arg_count, 2, 1),
        Function::Fixed => args_signature_scalars(arg_count, 1, 2),
        Function::Leftb => args_signature_scalars(arg_count, 1, 1),
        Function::Lenb => args_signature_scalars(arg_count, 1, 0),
        Function::Midb => args_signature_scalars(arg_count, 3, 0),
        Function::Numbervalue => args_signature_scalars(arg_count, 1, 2),
        Function::Proper => args_signature_scalars(arg_count, 1, 0),
        Function::Replace => args_signature_scalars(arg_count, 4, 0),
        Function::Replaceb => args_signature_scalars(arg_count, 4, 0),
        Function::Rightb => args_signature_scalars(arg_count, 1, 1),
        Function::Searchb => args_signature_scalars(arg_count, 2, 1),
        Function::Geomean => vec![Signature::Vector; arg_count],
        Function::Networkdays => args_signature_networkdays(arg_count),
        Function::NetworkdaysIntl => args_signature_networkdays_intl(arg_count),
        Function::Acot => args_signature_scalars(arg_count, 1, 0),
        Function::Acoth => args_signature_scalars(arg_count, 1, 0),
        Function::Cot => args_signature_scalars(arg_count, 1, 0),
        Function::Coth => args_signature_scalars(arg_count, 1, 0),
        Function::Csc => args_signature_scalars(arg_count, 1, 0),
        Function::Csch => args_signature_scalars(arg_count, 1, 0),
        Function::Sec => args_signature_scalars(arg_count, 1, 0),
        Function::Sech => args_signature_scalars(arg_count, 1, 0),
        Function::Exp => args_signature_scalars(arg_count, 1, 0),
        Function::Fact => args_signature_scalars(arg_count, 1, 0),
        Function::Factdouble => args_signature_scalars(arg_count, 1, 0),
        Function::Sign => args_signature_scalars(arg_count, 1, 0),
        Function::Radians => args_signature_scalars(arg_count, 1, 0),
        Function::Degrees => args_signature_scalars(arg_count, 1, 0),
        Function::Int => args_signature_scalars(arg_count, 1, 0),
        Function::Even => args_signature_scalars(arg_count, 1, 0),
        Function::Odd => args_signature_scalars(arg_count, 1, 0),
        Function::Ceiling => args_signature_scalars(arg_count, 2, 0),
        Function::CeilingMath => args_signature_scalars(arg_count, 1, 2),
        Function::CeilingPrecise => args_signature_scalars(arg_count, 1, 1),
        Function::Floor => args_signature_scalars(arg_count, 2, 0),
        Function::FloorMath => args_signature_scalars(arg_count, 1, 2),
        Function::FloorPrecise => args_signature_scalars(arg_count, 1, 1),
        Function::IsoCeiling => args_signature_scalars(arg_count, 1, 1),
        Function::Mod => args_signature_scalars(arg_count, 2, 0),
        Function::Quotient => args_signature_scalars(arg_count, 2, 0),
        Function::Mround => args_signature_scalars(arg_count, 2, 0),
        Function::Trunc => args_signature_scalars(arg_count, 1, 1),
        Function::Gcd => vec![Signature::Vector; arg_count],
        Function::Lcm => vec![Signature::Vector; arg_count],
        Function::Base => args_signature_scalars(arg_count, 2, 1),
        Function::Decimal => args_signature_scalars(arg_count, 2, 0),
        Function::Roman => args_signature_scalars(arg_count, 1, 1),
        Function::Arabic => args_signature_scalars(arg_count, 1, 0),
        Function::Combin => args_signature_scalars(arg_count, 2, 0),
        Function::Combina => args_signature_scalars(arg_count, 2, 0),
        Function::Sumsq => vec![Signature::Vector; arg_count],
        Function::Mdeterm => args_signature_one_vector(arg_count),
        Function::Minverse => args_signature_one_vector(arg_count),
        Function::Munit => args_signature_scalars(arg_count, 1, 0),
        Function::Multinomial => vec![Signature::Vector; arg_count],
        Function::Seriessum => {
            if arg_count == 4 {
                vec![
                    Signature::Scalar,
                    Signature::Scalar,
                    Signature::Scalar,
                    Signature::Vector,
                ]
            } else {
                vec![Signature::Error; arg_count]
            }
        }
        Function::Sumproduct => vec![Signature::Vector; arg_count],
        Function::Percentof => {
            if arg_count == 2 {
                vec![Signature::Vector, Signature::Vector]
            } else {
                vec![Signature::Error; arg_count]
            }
        }
        Function::N => args_signature_whole_range(arg_count),
        Function::Sheets => args_signature_row(arg_count),
        Function::Cell => args_signature_cell(arg_count),
        Function::Info => args_signature_scalars(arg_count, 1, 1),
        Function::Daverage => vec![Signature::Vector, Signature::Scalar, Signature::Vector],
        Function::Dcount => vec![Signature::Vector, Signature::Scalar, Signature::Vector],
        Function::Dget => vec![Signature::Vector, Signature::Scalar, Signature::Vector],
        Function::Dmax => vec![Signature::Vector, Signature::Scalar, Signature::Vector],
        Function::Dmin => vec![Signature::Vector, Signature::Scalar, Signature::Vector],
        Function::Dsum => vec![Signature::Vector, Signature::Scalar, Signature::Vector],
        Function::Dcounta => vec![Signature::Vector, Signature::Scalar, Signature::Vector],
        Function::Dproduct => vec![Signature::Vector, Signature::Scalar, Signature::Vector],
        Function::Dstdev => vec![Signature::Vector, Signature::Scalar, Signature::Vector],
        Function::Dvar => vec![Signature::Vector, Signature::Scalar, Signature::Vector],
        Function::Dvarp => vec![Signature::Vector, Signature::Scalar, Signature::Vector],
        Function::Dstdevp => vec![Signature::Vector, Signature::Scalar, Signature::Vector],
        Function::BetaDist => args_signature_scalars(arg_count, 4, 2),
        Function::BetaInv => args_signature_scalars(arg_count, 3, 2),
        Function::BinomDist => args_signature_scalars(arg_count, 4, 0),
        Function::BinomDistRange => args_signature_scalars(arg_count, 3, 1),
        Function::BinomInv => args_signature_scalars(arg_count, 3, 0),
        Function::ChisqDist => args_signature_scalars(arg_count, 4, 0),
        Function::ChisqDistRT => args_signature_scalars(arg_count, 3, 0),
        Function::ChisqInv => args_signature_scalars(arg_count, 3, 0),
        Function::ChisqInvRT => args_signature_scalars(arg_count, 2, 0),
        Function::ChisqTest => {
            if arg_count == 2 {
                vec![Signature::Vector, Signature::Vector]
            } else {
                vec![Signature::Error; arg_count]
            }
        }
        Function::ConfidenceNorm => args_signature_scalars(arg_count, 3, 0),
        Function::ConfidenceT => args_signature_scalars(arg_count, 3, 0),
        Function::CovarianceP => {
            if arg_count == 2 {
                vec![Signature::Vector, Signature::Vector]
            } else {
                vec![Signature::Error; arg_count]
            }
        }
        Function::CovarianceS => {
            if arg_count == 2 {
                vec![Signature::Vector, Signature::Vector]
            } else {
                vec![Signature::Error; arg_count]
            }
        }
        Function::Devsq => vec![Signature::Vector; arg_count],
        Function::ExponDist => args_signature_scalars(arg_count, 3, 0),
        Function::FDist => args_signature_scalars(arg_count, 4, 0),
        Function::FDistRT => args_signature_scalars(arg_count, 3, 0),
        Function::FInv => args_signature_scalars(arg_count, 3, 0),
        Function::FInvRT => args_signature_scalars(arg_count, 3, 0),
        Function::FTest => vec![Signature::Vector; 2],
        Function::Fisher => args_signature_scalars(arg_count, 1, 0),
        Function::FisherInv => args_signature_scalars(arg_count, 1, 0),
        Function::Gamma => args_signature_scalars(arg_count, 1, 0),
        Function::GammaDist => args_signature_scalars(arg_count, 4, 0),
        Function::GammaInv => args_signature_scalars(arg_count, 3, 0),
        Function::GammaLn => args_signature_scalars(arg_count, 1, 0),
        Function::GammaLnPrecise => args_signature_scalars(arg_count, 1, 0),
        Function::HypGeomDist => args_signature_scalars(arg_count, 5, 0),
        Function::LogNormDist => args_signature_scalars(arg_count, 4, 0),
        Function::LogNormInv => args_signature_scalars(arg_count, 3, 0),
        Function::NegbinomDist => args_signature_scalars(arg_count, 4, 0),
        Function::NormDist => args_signature_scalars(arg_count, 4, 0),
        Function::NormInv => args_signature_scalars(arg_count, 3, 0),
        Function::NormSdist => args_signature_scalars(arg_count, 2, 0),
        Function::NormSInv => args_signature_scalars(arg_count, 1, 0),
        Function::Pearson => {
            if arg_count == 2 {
                vec![Signature::Vector, Signature::Vector]
            } else {
                vec![Signature::Error; arg_count]
            }
        }
        Function::Phi => args_signature_scalars(arg_count, 1, 0),
        Function::PoissonDist => args_signature_scalars(arg_count, 3, 0),
        Function::Standardize => args_signature_scalars(arg_count, 3, 0),
        Function::Stdev => vec![Signature::Vector; arg_count],
        Function::StDevP => vec![Signature::Vector; arg_count],
        Function::StDevS => vec![Signature::Vector; arg_count],
        Function::Stdeva => vec![Signature::Vector; arg_count],
        Function::Stdevpa => vec![Signature::Vector; arg_count],
        Function::TDist => args_signature_scalars(arg_count, 3, 0),
        Function::TDist2T => args_signature_scalars(arg_count, 2, 0),
        Function::TDistRT => args_signature_scalars(arg_count, 2, 0),
        Function::TInv => args_signature_scalars(arg_count, 2, 0),
        Function::TInv2T => args_signature_scalars(arg_count, 2, 0),
        Function::TTest => {
            if arg_count == 4 {
                vec![
                    Signature::Vector,
                    Signature::Vector,
                    Signature::Scalar,
                    Signature::Scalar,
                ]
            } else {
                vec![Signature::Error; arg_count]
            }
        }
        Function::VarP => vec![Signature::Vector; arg_count],
        Function::VarS => vec![Signature::Vector; arg_count],
        Function::VarpA => vec![Signature::Vector; arg_count],
        Function::VarA => vec![Signature::Vector; arg_count],
        Function::WeibullDist => args_signature_scalars(arg_count, 4, 0),
        Function::ZTest => {
            if arg_count == 2 {
                vec![Signature::Vector, Signature::Scalar]
            } else if arg_count == 3 {
                vec![Signature::Vector, Signature::Scalar, Signature::Scalar]
            } else {
                vec![Signature::Error; arg_count]
            }
        }
        // Compatibility wrappers
        Function::BetaDistCompat => args_signature_scalars(arg_count, 3, 2),
        Function::HypGeomDistCompat => args_signature_scalars(arg_count, 4, 0),
        Function::LogNormDistCompat => args_signature_scalars(arg_count, 3, 0),
        Function::NegbinomDistCompat => args_signature_scalars(arg_count, 3, 0),
        Function::NormSDistCompat => args_signature_scalars(arg_count, 1, 0),
        Function::TDistCompat => args_signature_scalars(arg_count, 3, 0),
        // Compatibility aliases
        Function::BetaInvCompat => args_signature_scalars(arg_count, 3, 2),
        Function::BinomDistCompat => args_signature_scalars(arg_count, 4, 0),
        Function::ChiDistCompat => args_signature_scalars(arg_count, 2, 0),
        Function::ChiInvCompat => args_signature_scalars(arg_count, 2, 0),
        Function::ChiTestCompat => {
            if arg_count == 2 {
                vec![Signature::Vector, Signature::Vector]
            } else {
                vec![Signature::Error; arg_count]
            }
        }
        Function::ConfidenceCompat => args_signature_scalars(arg_count, 3, 0),
        Function::CovarCompat => {
            if arg_count == 2 {
                vec![Signature::Vector, Signature::Vector]
            } else {
                vec![Signature::Error; arg_count]
            }
        }
        Function::CritbinomCompat => args_signature_scalars(arg_count, 3, 0),
        Function::ExponDistCompat => args_signature_scalars(arg_count, 3, 0),
        Function::FDistCompat => args_signature_scalars(arg_count, 3, 0),
        Function::FInvCompat => args_signature_scalars(arg_count, 3, 0),
        Function::FTestCompat => vec![Signature::Vector; 2],
        Function::GammaDistCompat => args_signature_scalars(arg_count, 4, 0),
        Function::GammaInvCompat => args_signature_scalars(arg_count, 3, 0),
        Function::LoginvCompat => args_signature_scalars(arg_count, 3, 0),
        Function::ModeCompat => vec![Signature::Vector; arg_count],
        Function::NormDistCompat => args_signature_scalars(arg_count, 4, 0),
        Function::NormInvCompat => args_signature_scalars(arg_count, 3, 0),
        Function::NormSInvCompat => args_signature_scalars(arg_count, 1, 0),
        Function::PercentileCompat => {
            if arg_count == 2 {
                vec![Signature::Vector, Signature::Scalar]
            } else {
                vec![Signature::Error; arg_count]
            }
        }
        Function::PercentrankCompat => {
            if arg_count == 2 {
                vec![Signature::Vector, Signature::Scalar]
            } else if arg_count == 3 {
                vec![Signature::Vector, Signature::Scalar, Signature::Scalar]
            } else {
                vec![Signature::Error; arg_count]
            }
        }
        Function::PoissonCompat => args_signature_scalars(arg_count, 3, 0),
        Function::QuartileCompat => {
            if arg_count == 2 {
                vec![Signature::Vector, Signature::Scalar]
            } else {
                vec![Signature::Error; arg_count]
            }
        }
        Function::RankCompat => vec![Signature::Scalar, Signature::Vector, Signature::Scalar],
        Function::StDevPCompat => vec![Signature::Vector; arg_count],
        Function::TInvCompat => args_signature_scalars(arg_count, 2, 0),
        Function::TTestCompat => {
            if arg_count == 4 {
                vec![
                    Signature::Vector,
                    Signature::Vector,
                    Signature::Scalar,
                    Signature::Scalar,
                ]
            } else {
                vec![Signature::Error; arg_count]
            }
        }
        Function::VarCompat => vec![Signature::Vector; arg_count],
        Function::VarPCompat => vec![Signature::Vector; arg_count],
        Function::WeibullCompat => args_signature_scalars(arg_count, 4, 0),
        Function::ZTestCompat => {
            if arg_count == 2 {
                vec![Signature::Vector, Signature::Scalar]
            } else if arg_count == 3 {
                vec![Signature::Vector, Signature::Scalar, Signature::Scalar]
            } else {
                vec![Signature::Error; arg_count]
            }
        }
        Function::Sumx2my2 => vec![Signature::Vector; 2],
        Function::Sumx2py2 => vec![Signature::Vector; 2],
        Function::Sumxmy2 => vec![Signature::Vector; 2],
        Function::Correl => vec![Signature::Vector; 2],
        Function::Rsq => vec![Signature::Vector; 2],
        Function::Intercept => vec![Signature::Vector; 2],
        Function::Slope => vec![Signature::Vector; 2],
        Function::Steyx => vec![Signature::Vector; 2],
        Function::Forecast | Function::ForecastLinear => {
            vec![Signature::Scalar, Signature::Vector, Signature::Vector]
        }
        Function::ForecastEts
        | Function::ForecastEtsConfint
        | Function::ForecastEtsSeasonality
        | Function::ForecastEtsStat => vec![Signature::Vector; arg_count],
        Function::Frequency => vec![Signature::Vector, Signature::Vector],
        Function::Growth | Function::Trend => match arg_count {
            1 => vec![Signature::Vector],
            2 => vec![Signature::Vector, Signature::Vector],
            3 => vec![Signature::Vector, Signature::Vector, Signature::Vector],
            4 => vec![
                Signature::Vector,
                Signature::Vector,
                Signature::Vector,
                Signature::Scalar,
            ],
            _ => vec![Signature::Error; arg_count],
        },
        Function::Linest | Function::Logest => match arg_count {
            1 => vec![Signature::Vector],
            2 => vec![Signature::Vector, Signature::Vector],
            3 => vec![Signature::Vector, Signature::Vector, Signature::Scalar],
            4 => vec![
                Signature::Vector,
                Signature::Vector,
                Signature::Scalar,
                Signature::Scalar,
            ],
            _ => vec![Signature::Error; arg_count],
        },
        Function::ModeMult | Function::ModeSingl => vec![Signature::Vector; arg_count],
        Function::PercentileExc | Function::PercentileInc => {
            vec![Signature::Vector, Signature::Scalar]
        }
        Function::PercentrankExc | Function::PercentrankInc => {
            vec![Signature::Vector, Signature::Scalar, Signature::Scalar]
        }
        Function::Permut | Function::Permutationa => vec![Signature::Scalar; 2],
        Function::Prob => match arg_count {
            3 => vec![Signature::Vector, Signature::Vector, Signature::Scalar],
            4 => vec![
                Signature::Vector,
                Signature::Vector,
                Signature::Scalar,
                Signature::Scalar,
            ],
            _ => vec![Signature::Error; arg_count],
        },
        Function::QuartileExc | Function::QuartileInc => {
            vec![Signature::Vector, Signature::Scalar]
        }
        Function::Trimmean => vec![Signature::Vector, Signature::Scalar],
        Function::Gauss => args_signature_scalars(arg_count, 1, 0),
        Function::Harmean => vec![Signature::Vector; arg_count],
        Function::Kurt => vec![Signature::Vector; arg_count],
        Function::Large => vec![Signature::Vector, Signature::Scalar],
        Function::MaxA => vec![Signature::Vector; arg_count],
        Function::Median => vec![Signature::Vector; arg_count],
        Function::MinA => vec![Signature::Vector; arg_count],
        Function::RankAvg => vec![Signature::Scalar, Signature::Vector, Signature::Scalar],
        Function::RankEq => vec![Signature::Scalar, Signature::Vector, Signature::Scalar],
        Function::Skew => vec![Signature::Vector; arg_count],
        Function::SkewP => vec![Signature::Vector; arg_count],
        Function::Small => vec![Signature::Vector, Signature::Scalar],
    }
}

// Returns the type of the result (Scalar, Array or Range) depending on the arguments
fn static_analysis_on_function(kind: &Function, args: &[Node]) -> StaticResult {
    match kind {
        Function::And => StaticResult::Scalar,
        Function::False => StaticResult::Scalar,
        Function::If => scalar_arguments(args),
        Function::Iferror => scalar_arguments(args),
        Function::Ifna => scalar_arguments(args),
        Function::Ifs => scalar_arguments(args),
        Function::Lambda => StaticResult::Unknown,
        Function::Let => StaticResult::Unknown,
        Function::Not => scalar_arguments(args),
        Function::Or => StaticResult::Scalar,
        Function::Switch => scalar_arguments(args),
        Function::True => StaticResult::Scalar,
        Function::Xor => StaticResult::Scalar,
        Function::Abs => scalar_arguments(args),
        Function::Acos => scalar_arguments(args),
        Function::Acosh => scalar_arguments(args),
        Function::Asin => scalar_arguments(args),
        Function::Asinh => scalar_arguments(args),
        Function::Atan => scalar_arguments(args),
        Function::Atan2 => scalar_arguments(args),
        Function::Atanh => scalar_arguments(args),
        Function::Choose => scalar_arguments(args),
        Function::Column => numbers_of_reference(args, |_, columns| (1, columns)),
        Function::Columns => not_implemented(args),
        Function::Cos => scalar_arguments(args),
        Function::Cosh => scalar_arguments(args),
        Function::Max => StaticResult::Scalar,
        Function::Min => StaticResult::Scalar,
        Function::Pi => StaticResult::Scalar,
        Function::Power => scalar_arguments(args),
        Function::Product => not_implemented(args),
        Function::Round => scalar_arguments(args),
        Function::Rounddown => scalar_arguments(args),
        Function::Roundup => scalar_arguments(args),
        Function::Ln => scalar_arguments(args),
        Function::Log => scalar_arguments(args),
        Function::Log10 => scalar_arguments(args),
        Function::Sin => scalar_arguments(args),
        Function::Sinh => scalar_arguments(args),
        Function::Sqrt => scalar_arguments(args),
        Function::Sqrtpi => one_value_arguments(kind, args),
        Function::Sum => StaticResult::Scalar,
        Function::Sumif => areas_and_criteria(kind, args),
        Function::Sumifs => areas_and_criteria(kind, args),
        Function::Tan => scalar_arguments(args),
        Function::Tanh => scalar_arguments(args),
        Function::ErrorType => scalar_arguments(args),
        Function::Isblank => scalar_arguments(args),
        Function::Iserr => scalar_arguments(args),
        Function::Iserror => scalar_arguments(args),
        Function::Iseven => one_value_or_elements(args),
        Function::Isformula => scalar_arguments(args),
        Function::Islogical => scalar_arguments(args),
        Function::Isna => scalar_arguments(args),
        Function::Isnontext => scalar_arguments(args),
        Function::Isnumber => scalar_arguments(args),
        Function::Isodd => one_value_or_elements(args),
        Function::Isomitted => not_implemented(args),
        Function::Isref => not_implemented(args),
        Function::Istext => scalar_arguments(args),
        Function::Na => StaticResult::Scalar,
        Function::Sheet => StaticResult::Scalar,
        Function::Type => not_implemented(args),
        Function::Address => one_value_arguments(kind, args),
        Function::Areas => StaticResult::Scalar,
        Function::Choosecols => StaticResult::Unknown,
        Function::Chooserows => StaticResult::Unknown,
        Function::Expand => StaticResult::Unknown,
        Function::Hlookup => static_analysis_table_lookup(args),
        Function::Hstack => StaticResult::Unknown,
        Function::Index => static_analysis_index(args),
        Function::Indirect => static_analysis_indirect(args),
        Function::Lookup => lifted_arguments(args, &[0]),
        Function::Match => lifted_arguments(args, &[0, 2]),
        Function::Offset => static_analysis_offset(args),
        Function::Row => numbers_of_reference(args, |rows, _| (rows, 1)),
        Function::Rows => not_implemented(args),
        Function::Vlookup => static_analysis_table_lookup(args),
        Function::Vstack => StaticResult::Unknown,
        Function::Wrapcols => StaticResult::Unknown,
        Function::Wraprows => StaticResult::Unknown,
        Function::Xlookup => static_analysis_xlookup(args),
        Function::Xmatch => lifted_arguments(args, &[0, 2, 3]),
        Function::Trimrange => StaticResult::Unknown,
        Function::Sort => StaticResult::Unknown,
        Function::Sortby => StaticResult::Unknown,
        Function::Unique => StaticResult::Unknown,
        Function::Filter => StaticResult::Unknown,
        Function::Take => StaticResult::Unknown,
        Function::Drop => StaticResult::Unknown,
        Function::Tocol => StaticResult::Unknown,
        Function::Torow => StaticResult::Unknown,
        Function::Transpose => StaticResult::Unknown,
        Function::Mmult => StaticResult::Unknown,
        Function::Bycol => StaticResult::Unknown,
        Function::Byrow => StaticResult::Unknown,
        Function::Map => StaticResult::Unknown,
        Function::Reduce => StaticResult::Unknown,
        Function::Scan => StaticResult::Unknown,
        Function::Makearray => StaticResult::Unknown,
        Function::Sequence => StaticResult::Unknown,
        Function::Randarray => StaticResult::Unknown,
        Function::Textsplit => StaticResult::Unknown,
        Function::Concat => not_implemented(args),
        Function::Concatenate => one_value_arguments(kind, args),
        Function::Exact => scalar_arguments(args),
        Function::Find => scalar_arguments(args),
        // LEFT/MID/RIGHT broadcast element-wise: an array/range argument yields an array.
        Function::Left => scalar_arguments(args),
        Function::Len => scalar_arguments(args),
        // UPPER/LOWER broadcast element-wise: an array/range argument yields an array.
        Function::Lower => scalar_arguments(args),
        Function::Mid => scalar_arguments(args),
        Function::Rept => one_value_arguments(kind, args),
        Function::Right => scalar_arguments(args),
        Function::Search => scalar_arguments(args),
        Function::Substitute => scalar_arguments(args),
        Function::Regexextract => {
            if args.len() == 3 {
                StaticResult::Unknown
            } else {
                not_implemented(args)
            }
        }
        Function::Regexreplace => one_value_arguments(kind, args),
        Function::Regextest => one_value_arguments(kind, args),
        Function::T => first_cells_or_elements(args),
        Function::Text => scalar_arguments(args),
        Function::Textafter => one_value_arguments(kind, args),
        Function::Textbefore => one_value_arguments(kind, args),
        Function::Textjoin => not_implemented(args),
        Function::Trim => scalar_arguments(args),
        Function::Unicode => scalar_arguments(args),
        Function::Unichar => one_value_arguments(kind, args),
        Function::Char => one_value_arguments(kind, args),
        Function::Clean => one_value_arguments(kind, args),
        Function::Code => one_value_arguments(kind, args),
        Function::Asc => one_value_arguments(kind, args),
        Function::Arraytotext => not_implemented(args),
        Function::Dollar => one_value_arguments(kind, args),
        Function::Findb => scalar_arguments(args),
        Function::Fixed => one_value_arguments(kind, args),
        Function::Leftb => not_implemented(args),
        Function::Lenb => scalar_arguments(args),
        Function::Midb => not_implemented(args),
        Function::Numbervalue => one_value_arguments(kind, args),
        Function::Proper => one_value_arguments(kind, args),
        Function::Replace => one_value_arguments(kind, args),
        Function::Replaceb => one_value_arguments(kind, args),
        Function::Rightb => not_implemented(args),
        Function::Searchb => scalar_arguments(args),
        Function::Upper => scalar_arguments(args),
        Function::Value => scalar_arguments(args),
        Function::Valuetotext => one_value_arguments(kind, args),
        Function::Average => not_implemented(args),
        Function::Averagea => not_implemented(args),
        Function::Avedev => not_implemented(args),
        Function::Averageif => areas_and_criteria(kind, args),
        Function::Averageifs => areas_and_criteria(kind, args),
        Function::Count => not_implemented(args),
        Function::Counta => not_implemented(args),
        Function::Countblank => areas_and_criteria(kind, args),
        Function::Countif => areas_and_criteria(kind, args),
        Function::Countifs => areas_and_criteria(kind, args),
        Function::Maxifs => areas_and_criteria(kind, args),
        Function::Minifs => areas_and_criteria(kind, args),
        // DATE broadcasts element-wise: an array/range argument yields an array.
        Function::Date => scalar_arguments(args),
        Function::Datedif => one_value_arguments(kind, args),
        Function::Datevalue => one_value_arguments(kind, args),
        Function::Day => scalar_arguments(args),
        Function::Edate => one_value_arguments(kind, args),
        Function::Month => scalar_arguments(args),
        Function::Time => one_value_arguments(kind, args),
        Function::Timevalue => one_value_arguments(kind, args),
        Function::Hour => one_value_arguments(kind, args),
        Function::Minute => one_value_arguments(kind, args),
        Function::Second => one_value_arguments(kind, args),
        Function::Now => not_implemented(args),
        Function::Today => not_implemented(args),
        Function::Year => scalar_arguments(args),
        Function::Days => one_value_arguments(kind, args),
        Function::Days360 => one_value_arguments(kind, args),
        Function::Weekday => scalar_arguments(args),
        Function::Weeknum => one_value_arguments(kind, args),
        Function::Workday => one_value_arguments(kind, args),
        Function::WorkdayIntl => one_value_arguments(kind, args),
        Function::Yearfrac => one_value_arguments(kind, args),
        Function::Isoweeknum => scalar_arguments(args),
        Function::Accrint => one_value_arguments(kind, args),
        Function::Accrintm => one_value_arguments(kind, args),
        Function::Disc => one_value_arguments(kind, args),
        Function::Fvschedule => one_value_arguments(kind, args),
        Function::Intrate => one_value_arguments(kind, args),
        Function::Pricedisc => one_value_arguments(kind, args),
        Function::Pricemat => one_value_arguments(kind, args),
        Function::Received => one_value_arguments(kind, args),
        Function::Yielddisc => one_value_arguments(kind, args),
        Function::Yieldmat => one_value_arguments(kind, args),
        Function::Cumipmt => one_value_arguments(kind, args),
        Function::Cumprinc => one_value_arguments(kind, args),
        Function::Db => one_value_arguments(kind, args),
        Function::Ddb => one_value_arguments(kind, args),
        Function::Dollarde => one_value_arguments(kind, args),
        Function::Dollarfr => one_value_arguments(kind, args),
        Function::Effect => one_value_arguments(kind, args),
        Function::Fv => one_value_arguments(kind, args),
        Function::Ipmt => one_value_arguments(kind, args),
        Function::Irr => one_value_arguments(kind, args),
        Function::Ispmt => one_value_arguments(kind, args),
        Function::Mirr => one_value_arguments(kind, args),
        Function::Nominal => one_value_arguments(kind, args),
        Function::Nper => one_value_arguments(kind, args),
        Function::Npv => scalar_arguments(args.get(..1).unwrap_or_default()),
        Function::Pduration => one_value_arguments(kind, args),
        Function::Pmt => one_value_arguments(kind, args),
        Function::Ppmt => one_value_arguments(kind, args),
        Function::Pv => one_value_arguments(kind, args),
        Function::Rate => one_value_arguments(kind, args),
        Function::Rri => one_value_arguments(kind, args),
        Function::Sln => one_value_arguments(kind, args),
        Function::Syd => one_value_arguments(kind, args),
        Function::Tbilleq => one_value_arguments(kind, args),
        Function::Tbillprice => one_value_arguments(kind, args),
        Function::Tbillyield => one_value_arguments(kind, args),
        Function::Xirr => one_value_arguments(kind, args),
        Function::Xnpv => one_value_arguments(kind, args),
        Function::Duration => one_value_arguments(kind, args),
        Function::Mduration => one_value_arguments(kind, args),
        Function::Price => one_value_arguments(kind, args),
        Function::Yield => one_value_arguments(kind, args),
        Function::Oddfprice => one_value_arguments(kind, args),
        Function::Oddfyield => one_value_arguments(kind, args),
        Function::Oddlprice => one_value_arguments(kind, args),
        Function::Oddlyield => one_value_arguments(kind, args),
        Function::Coupdaybs => one_value_arguments(kind, args),
        Function::Coupdays => one_value_arguments(kind, args),
        Function::Coupdaysnc => one_value_arguments(kind, args),
        Function::Coupncd => one_value_arguments(kind, args),
        Function::Coupnum => one_value_arguments(kind, args),
        Function::Couppcd => one_value_arguments(kind, args),
        Function::Amordegrc => one_value_arguments(kind, args),
        Function::Amorlinc => one_value_arguments(kind, args),
        Function::Vdb => one_value_arguments(kind, args),
        Function::Besseli => one_value_arguments(kind, args),
        Function::Besselj => one_value_arguments(kind, args),
        Function::Besselk => one_value_arguments(kind, args),
        Function::Bessely => one_value_arguments(kind, args),
        Function::Erf => one_value_arguments(kind, args),
        Function::Erfc => one_value_arguments(kind, args),
        Function::ErfcPrecise => scalar_arguments(args),
        Function::ErfPrecise => scalar_arguments(args),
        Function::Bin2dec => one_value_arguments(kind, args),
        Function::Bin2hex => one_value_arguments(kind, args),
        Function::Bin2oct => one_value_arguments(kind, args),
        Function::Dec2Bin => one_value_arguments(kind, args),
        Function::Dec2hex => one_value_arguments(kind, args),
        Function::Dec2oct => one_value_arguments(kind, args),
        Function::Hex2bin => one_value_arguments(kind, args),
        Function::Hex2dec => one_value_arguments(kind, args),
        Function::Hex2oct => one_value_arguments(kind, args),
        Function::Oct2bin => one_value_arguments(kind, args),
        Function::Oct2dec => one_value_arguments(kind, args),
        Function::Oct2hex => one_value_arguments(kind, args),
        Function::Bitand => scalar_arguments(args),
        Function::Bitlshift => scalar_arguments(args),
        Function::Bitor => scalar_arguments(args),
        Function::Bitrshift => scalar_arguments(args),
        Function::Bitxor => scalar_arguments(args),
        Function::Complex => one_value_arguments(kind, args),
        Function::Imabs => one_value_arguments(kind, args),
        Function::Imaginary => one_value_arguments(kind, args),
        Function::Imargument => one_value_arguments(kind, args),
        Function::Imconjugate => one_value_arguments(kind, args),
        Function::Imcos => one_value_arguments(kind, args),
        Function::Imcosh => scalar_arguments(args),
        Function::Imcot => scalar_arguments(args),
        Function::Imcsc => scalar_arguments(args),
        Function::Imcsch => scalar_arguments(args),
        Function::Imdiv => one_value_arguments(kind, args),
        Function::Imexp => one_value_arguments(kind, args),
        Function::Imln => one_value_arguments(kind, args),
        Function::Imlog10 => one_value_arguments(kind, args),
        Function::Imlog2 => one_value_arguments(kind, args),
        Function::Impower => one_value_arguments(kind, args),
        Function::Improduct => scalar_arguments(args),
        Function::Imreal => one_value_arguments(kind, args),
        Function::Imsec => scalar_arguments(args),
        Function::Imsech => scalar_arguments(args),
        Function::Imsin => one_value_arguments(kind, args),
        Function::Imsinh => scalar_arguments(args),
        Function::Imsqrt => one_value_arguments(kind, args),
        Function::Imsub => one_value_arguments(kind, args),
        Function::Imsum => scalar_arguments(args),
        Function::Imtan => scalar_arguments(args),
        Function::Convert => one_value_arguments(kind, args),
        Function::Delta => one_value_arguments(kind, args),
        Function::Gestep => one_value_arguments(kind, args),
        Function::Subtotal => areas_and_criteria(kind, args),
        Function::Rand => not_implemented(args),
        Function::Randbetween => one_value_arguments(kind, args),
        Function::Eomonth => one_value_arguments(kind, args),
        Function::Formulatext => not_implemented(args),
        Function::Geomean => not_implemented(args),
        Function::Networkdays => one_value_arguments(kind, args),
        Function::NetworkdaysIntl => one_value_arguments(kind, args),
        Function::Acot => scalar_arguments(args),
        Function::Acoth => scalar_arguments(args),
        Function::Cot => scalar_arguments(args),
        Function::Coth => scalar_arguments(args),
        Function::Csc => scalar_arguments(args),
        Function::Csch => scalar_arguments(args),
        Function::Sec => scalar_arguments(args),
        Function::Sech => scalar_arguments(args),
        Function::Exp => scalar_arguments(args),
        Function::Fact => scalar_arguments(args),
        Function::Factdouble => one_value_arguments(kind, args),
        Function::Sign => scalar_arguments(args),
        Function::Radians => scalar_arguments(args),
        Function::Degrees => scalar_arguments(args),
        Function::Int => scalar_arguments(args),
        Function::Even => scalar_arguments(args),
        Function::Odd => scalar_arguments(args),
        Function::Ceiling => scalar_arguments(args),
        Function::CeilingMath => scalar_arguments(args),
        Function::CeilingPrecise => scalar_arguments(args),
        Function::Floor => scalar_arguments(args),
        Function::FloorMath => scalar_arguments(args),
        Function::FloorPrecise => scalar_arguments(args),
        Function::IsoCeiling => scalar_arguments(args),
        Function::Mod => scalar_arguments(args),
        Function::Quotient => one_value_arguments(kind, args),
        Function::Mround => one_value_arguments(kind, args),
        Function::Trunc => scalar_arguments(args),
        Function::Gcd => StaticResult::Scalar,
        Function::Lcm => StaticResult::Scalar,
        Function::Base => scalar_arguments(args),
        Function::Decimal => scalar_arguments(args),
        Function::Roman => scalar_arguments(args),
        Function::Arabic => scalar_arguments(args),
        Function::Combin => scalar_arguments(args),
        Function::Combina => scalar_arguments(args),
        Function::Sumsq => StaticResult::Scalar,
        Function::Mdeterm => StaticResult::Scalar,
        Function::Minverse => StaticResult::Unknown,
        Function::Munit => StaticResult::Unknown,
        Function::Multinomial => StaticResult::Scalar,
        Function::Seriessum => one_value_arguments(kind, args),
        Function::Sumproduct => StaticResult::Scalar,
        Function::Percentof => StaticResult::Scalar,
        Function::N => first_cells_or_elements(args),
        Function::Sheets => StaticResult::Scalar,
        // CELL reads only the first cell of a reference, so it gives a single value.
        Function::Cell => StaticResult::Scalar,
        Function::Info => static_analysis_info(args),
        Function::Dget => not_implemented(args),
        Function::Dmax => not_implemented(args),
        Function::Dmin => not_implemented(args),
        Function::Dcount => not_implemented(args),
        Function::Daverage => not_implemented(args),
        Function::Dsum => not_implemented(args),
        Function::Dcounta => not_implemented(args),
        Function::Dproduct => not_implemented(args),
        Function::Dstdev => not_implemented(args),
        Function::Dvar => not_implemented(args),
        Function::Dvarp => not_implemented(args),
        Function::Dstdevp => not_implemented(args),
        Function::BetaDist => one_value_arguments(kind, args),
        Function::BetaInv => one_value_arguments(kind, args),
        Function::BinomDist => one_value_arguments(kind, args),
        Function::BinomDistRange => one_value_arguments(kind, args),
        Function::BinomInv => one_value_arguments(kind, args),
        Function::ChisqDist => one_value_arguments(kind, args),
        Function::ChisqDistRT => one_value_arguments(kind, args),
        Function::ChisqInv => one_value_arguments(kind, args),
        Function::ChisqInvRT => one_value_arguments(kind, args),
        Function::ChisqTest => StaticResult::Scalar,
        Function::ConfidenceNorm => one_value_arguments(kind, args),
        Function::ConfidenceT => one_value_arguments(kind, args),
        Function::CovarianceP => StaticResult::Scalar,
        Function::CovarianceS => StaticResult::Scalar,
        Function::Devsq => StaticResult::Scalar,
        Function::ExponDist => one_value_arguments(kind, args),
        Function::FDist => one_value_arguments(kind, args),
        Function::FDistRT => one_value_arguments(kind, args),
        Function::FInv => one_value_arguments(kind, args),
        Function::FInvRT => one_value_arguments(kind, args),
        Function::FTest => StaticResult::Scalar,
        Function::Fisher => one_value_arguments(kind, args),
        Function::FisherInv => one_value_arguments(kind, args),
        Function::Gamma => one_value_arguments(kind, args),
        Function::GammaDist => one_value_arguments(kind, args),
        Function::GammaInv => one_value_arguments(kind, args),
        Function::GammaLn => one_value_arguments(kind, args),
        Function::GammaLnPrecise => one_value_arguments(kind, args),
        Function::HypGeomDist => one_value_arguments(kind, args),
        Function::LogNormDist => one_value_arguments(kind, args),
        Function::LogNormInv => one_value_arguments(kind, args),
        Function::NegbinomDist => one_value_arguments(kind, args),
        Function::NormDist => one_value_arguments(kind, args),
        Function::NormInv => one_value_arguments(kind, args),
        Function::NormSdist => one_value_arguments(kind, args),
        Function::NormSInv => one_value_arguments(kind, args),
        Function::Pearson => StaticResult::Scalar,
        Function::Phi => one_value_arguments(kind, args),
        Function::PoissonDist => one_value_arguments(kind, args),
        Function::Standardize => one_value_arguments(kind, args),
        Function::Stdev => StaticResult::Scalar,
        Function::StDevP => StaticResult::Scalar,
        Function::StDevS => StaticResult::Scalar,
        Function::Stdeva => StaticResult::Scalar,
        Function::Stdevpa => StaticResult::Scalar,
        Function::TDist => one_value_arguments(kind, args),
        Function::TDist2T => one_value_arguments(kind, args),
        Function::TDistRT => one_value_arguments(kind, args),
        Function::TInv => one_value_arguments(kind, args),
        Function::TInv2T => one_value_arguments(kind, args),
        Function::TTest => one_value_arguments(kind, args),
        Function::VarP => StaticResult::Scalar,
        Function::VarS => StaticResult::Scalar,
        Function::VarpA => StaticResult::Scalar,
        Function::VarA => StaticResult::Scalar,
        Function::WeibullDist => one_value_arguments(kind, args),
        Function::ZTest => one_value_arguments(kind, args),
        Function::BetaDistCompat => one_value_arguments(kind, args),
        Function::HypGeomDistCompat => one_value_arguments(kind, args),
        Function::LogNormDistCompat => one_value_arguments(kind, args),
        Function::NegbinomDistCompat => one_value_arguments(kind, args),
        Function::NormSDistCompat => one_value_arguments(kind, args),
        Function::TDistCompat => one_value_arguments(kind, args),
        Function::BetaInvCompat => one_value_arguments(kind, args),
        Function::BinomDistCompat => one_value_arguments(kind, args),
        Function::ChiDistCompat => one_value_arguments(kind, args),
        Function::ChiInvCompat => one_value_arguments(kind, args),
        Function::ChiTestCompat => StaticResult::Scalar,
        Function::ConfidenceCompat => one_value_arguments(kind, args),
        Function::CovarCompat => StaticResult::Scalar,
        Function::CritbinomCompat => one_value_arguments(kind, args),
        Function::ExponDistCompat => one_value_arguments(kind, args),
        Function::FDistCompat => one_value_arguments(kind, args),
        Function::FInvCompat => one_value_arguments(kind, args),
        Function::FTestCompat => StaticResult::Scalar,
        Function::GammaDistCompat => one_value_arguments(kind, args),
        Function::GammaInvCompat => one_value_arguments(kind, args),
        Function::LoginvCompat => one_value_arguments(kind, args),
        Function::ModeCompat => StaticResult::Scalar,
        Function::NormDistCompat => one_value_arguments(kind, args),
        Function::NormInvCompat => one_value_arguments(kind, args),
        Function::NormSInvCompat => one_value_arguments(kind, args),
        Function::PercentileCompat => one_value_arguments(kind, args),
        Function::PercentrankCompat => one_value_arguments(kind, args),
        Function::PoissonCompat => one_value_arguments(kind, args),
        Function::QuartileCompat => one_value_arguments(kind, args),
        Function::RankCompat => one_value_arguments(kind, args),
        Function::StDevPCompat => StaticResult::Scalar,
        Function::TInvCompat => one_value_arguments(kind, args),
        Function::TTestCompat => one_value_arguments(kind, args),
        Function::VarCompat => StaticResult::Scalar,
        Function::VarPCompat => StaticResult::Scalar,
        Function::WeibullCompat => one_value_arguments(kind, args),
        Function::ZTestCompat => one_value_arguments(kind, args),
        Function::Sumx2my2 => StaticResult::Scalar,
        Function::Sumx2py2 => StaticResult::Scalar,
        Function::Sumxmy2 => StaticResult::Scalar,
        Function::Correl => StaticResult::Scalar,
        Function::Rsq => StaticResult::Scalar,
        Function::Intercept => StaticResult::Scalar,
        Function::Slope => StaticResult::Scalar,
        Function::Steyx => StaticResult::Scalar,
        Function::Forecast => one_value_arguments(kind, args),
        Function::ForecastLinear => one_value_arguments(kind, args),
        Function::ForecastEts => StaticResult::Scalar,
        Function::ForecastEtsConfint => StaticResult::Scalar,
        Function::ForecastEtsSeasonality => StaticResult::Scalar,
        Function::ForecastEtsStat => StaticResult::Scalar,
        // Spill-returning functions
        Function::Frequency => StaticResult::Unknown,
        Function::Growth => StaticResult::Unknown,
        Function::Linest => StaticResult::Unknown,
        Function::Logest => StaticResult::Unknown,
        Function::ModeMult => StaticResult::Unknown,
        Function::Trend => StaticResult::Unknown,
        // Scalar-returning functions
        Function::ModeSingl => StaticResult::Scalar,
        Function::PercentileExc => one_value_arguments(kind, args),
        Function::PercentileInc => one_value_arguments(kind, args),
        Function::PercentrankExc => one_value_arguments(kind, args),
        Function::PercentrankInc => one_value_arguments(kind, args),
        Function::Permut => one_value_arguments(kind, args),
        Function::Permutationa => one_value_arguments(kind, args),
        Function::Prob => one_value_arguments(kind, args),
        Function::QuartileExc => one_value_arguments(kind, args),
        Function::QuartileInc => one_value_arguments(kind, args),
        Function::Trimmean => one_value_arguments(kind, args),
        Function::Gauss => one_value_arguments(kind, args),
        Function::Harmean => StaticResult::Scalar,
        Function::Kurt => StaticResult::Scalar,
        Function::Large => scalar_arguments(args.get(1..).unwrap_or_default()),
        Function::MaxA => StaticResult::Scalar,
        Function::Median => StaticResult::Scalar,
        Function::MinA => StaticResult::Scalar,
        Function::RankAvg => one_value_arguments(kind, args),
        Function::RankEq => one_value_arguments(kind, args),
        Function::Skew => StaticResult::Scalar,
        Function::SkewP => StaticResult::Scalar,
        Function::Small => scalar_arguments(args.get(1..).unwrap_or_default()),
    }
}

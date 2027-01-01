use crate::{
    arithmetic::MAX_TEXT_WALKED,
    calc_result::{CalcResult, Range},
    cast::calc_result_to_array_node,
    constants::{LAST_COLUMN, LAST_ROW},
    expressions::{
        parser::{static_analysis::gives_an_argument, ArrayNode, Child, Node},
        token::Error,
        types::CellReferenceIndex,
    },
    functions::{lookup_and_reference::array_node_to_calc_result, Function},
    model::Model,
    reference_operand::ReadArgument,
};

// Cells one formula may read again for every element of an array: RANK(A1:A10000,A1:A10000)
// reads 100 million, some seconds of work. Excel has no such limit; past it the result is
// `#VALUE!` instead of a recalculation that does not end.
pub(crate) const MAX_CELLS_READ: usize = if cfg!(test) {
    // Small enough to reach with the cells a test can write.
    1024 * 1024
} else {
    128 * 1024 * 1024
};

/// How a function answers when an argument that takes one value gets several.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum OneValue {
    /// One result per element of any argument, a range or an array.
    Every,
    /// The same, but the function itself answers for every element of the first argument.
    EveryAfterFirst,
    /// Only these arguments take one value; the others are read whole.
    At(&'static [usize]),
    /// Deliberate Excel quirk: the functions that came from the old Analysis ToolPak take a
    /// computed array but give `#VALUE!` for a range, `EDATE(A1:A3,1)`.
    EveryComputed,
    ComputedAt(&'static [usize]),
    /// Reads references. An OFFSET or INDIRECT with several positions is one area for each,
    /// which every other function refuses with `#VALUE!`.
    Areas,
    /// Reads together the first cell of each area such an OFFSET or INDIRECT gives.
    CellsOfAreas,
}

const FIELD_OF_A_DATABASE: OneValue = OneValue::ComputedAt(&[1]);

impl OneValue {
    pub(crate) fn reads_one_value(self, kind: &Function, index: usize) -> bool {
        match self {
            OneValue::Every | OneValue::EveryAfterFirst | OneValue::EveryComputed => true,
            OneValue::At(positions) | OneValue::ComputedAt(positions) => positions.contains(&index),
            OneValue::Areas => is_criterion(kind, index),
            OneValue::CellsOfAreas => false,
        }
    }

    pub(crate) fn refuses_ranges(self) -> bool {
        matches!(self, OneValue::EveryComputed | OneValue::ComputedAt(_))
    }
}

/// The functions `Model::evaluate_function` answers for once per element. Those that do it by
/// themselves, as ABS, LEFT and IF do, are not here.
pub(crate) fn one_value_rule(kind: &Function) -> Option<OneValue> {
    let rule = match kind {
        Function::Address
        | Function::Arabic
        | Function::Asc
        | Function::Atan2
        | Function::Base
        | Function::BetaDist
        | Function::BetaDistCompat
        | Function::BetaInv
        | Function::BetaInvCompat
        | Function::BinomDist
        | Function::BinomDistCompat
        | Function::BinomDistRange
        | Function::BinomInv
        | Function::Bitand
        | Function::Bitlshift
        | Function::Bitor
        | Function::Bitrshift
        | Function::Bitxor
        | Function::Ceiling
        | Function::CeilingMath
        | Function::CeilingPrecise
        | Function::Char
        | Function::ChiDistCompat
        | Function::ChiInvCompat
        | Function::ChisqDist
        | Function::ChisqDistRT
        | Function::ChisqInv
        | Function::ChisqInvRT
        | Function::Clean
        | Function::Code
        | Function::Combin
        | Function::Combina
        | Function::Concatenate
        | Function::ConfidenceCompat
        | Function::ConfidenceNorm
        | Function::ConfidenceT
        | Function::CritbinomCompat
        | Function::Datedif
        | Function::Datevalue
        | Function::Days
        | Function::Days360
        | Function::Db
        | Function::Ddb
        | Function::Decimal
        | Function::Dollar
        | Function::ExponDist
        | Function::ExponDistCompat
        | Function::FDist
        | Function::FDistCompat
        | Function::FDistRT
        | Function::FInv
        | Function::FInvCompat
        | Function::FInvRT
        | Function::Fisher
        | Function::FisherInv
        | Function::Fixed
        | Function::Floor
        | Function::FloorMath
        | Function::FloorPrecise
        | Function::Fv
        | Function::Gamma
        | Function::GammaDist
        | Function::GammaDistCompat
        | Function::GammaInv
        | Function::GammaInvCompat
        | Function::GammaLn
        | Function::GammaLnPrecise
        | Function::Gauss
        | Function::Hour
        | Function::HypGeomDist
        | Function::HypGeomDistCompat
        | Function::Ipmt
        | Function::IsoCeiling
        | Function::Ispmt
        | Function::Log
        | Function::LogNormDist
        | Function::LogNormDistCompat
        | Function::LogNormInv
        | Function::LoginvCompat
        | Function::Minute
        | Function::Mod
        | Function::NegbinomDist
        | Function::NegbinomDistCompat
        | Function::NormDist
        | Function::NormDistCompat
        | Function::NormInv
        | Function::NormInvCompat
        | Function::NormSDistCompat
        | Function::NormSInv
        | Function::NormSInvCompat
        | Function::NormSdist
        | Function::Nper
        | Function::Numbervalue
        | Function::Pduration
        | Function::Permut
        | Function::Permutationa
        | Function::Phi
        | Function::Pmt
        | Function::PoissonCompat
        | Function::PoissonDist
        | Function::Power
        | Function::Ppmt
        | Function::Proper
        | Function::Pv
        | Function::Rate
        | Function::Regexreplace
        | Function::Regextest
        | Function::Replace
        | Function::Replaceb
        | Function::Rept
        | Function::Roman
        | Function::Round
        | Function::Rounddown
        | Function::Roundup
        | Function::Rri
        | Function::Second
        | Function::Sln
        | Function::Standardize
        | Function::Syd
        | Function::TDist
        | Function::TDist2T
        | Function::TDistCompat
        | Function::TDistRT
        | Function::TInv
        | Function::TInv2T
        | Function::TInvCompat
        | Function::Time
        | Function::Timevalue
        | Function::Trunc
        | Function::Unichar
        | Function::Valuetotext
        | Function::Vdb
        | Function::WeibullCompat
        | Function::WeibullDist => OneValue::Every,

        Function::Text | Function::Weekday => OneValue::EveryAfterFirst,

        Function::Cell | Function::Forecast | Function::ForecastLinear => OneValue::At(&[0]),
        Function::Irr
        | Function::PercentileCompat
        | Function::PercentileExc
        | Function::PercentileInc
        | Function::QuartileCompat
        | Function::QuartileExc
        | Function::QuartileInc
        | Function::Trimmean => OneValue::At(&[1]),
        Function::RankAvg | Function::RankCompat | Function::RankEq => OneValue::At(&[0, 2]),
        Function::Mirr
        | Function::PercentrankCompat
        | Function::PercentrankExc
        | Function::PercentrankInc
        | Function::ZTest
        | Function::ZTestCompat => OneValue::At(&[1, 2]),
        Function::Prob | Function::TTest | Function::TTestCompat => OneValue::At(&[2, 3]),
        // The delimiters, in the second argument, are read whole.
        Function::Textafter | Function::Textbefore => OneValue::At(&[0, 2, 3, 4, 5]),

        Function::Accrint
        | Function::Accrintm
        | Function::Amordegrc
        | Function::Amorlinc
        | Function::Besseli
        | Function::Besselj
        | Function::Besselk
        | Function::Bessely
        | Function::Bin2dec
        | Function::Bin2hex
        | Function::Bin2oct
        | Function::Complex
        | Function::Convert
        | Function::Coupdaybs
        | Function::Coupdays
        | Function::Coupdaysnc
        | Function::Coupncd
        | Function::Coupnum
        | Function::Couppcd
        | Function::Cumipmt
        | Function::Cumprinc
        | Function::Dec2Bin
        | Function::Dec2hex
        | Function::Dec2oct
        | Function::Delta
        | Function::Disc
        | Function::Dollarde
        | Function::Dollarfr
        | Function::Duration
        | Function::Edate
        | Function::Effect
        | Function::Eomonth
        | Function::Erf
        | Function::Erfc
        | Function::ErfPrecise
        | Function::ErfcPrecise
        | Function::Factdouble
        | Function::Gestep
        | Function::Hex2bin
        | Function::Hex2dec
        | Function::Hex2oct
        | Function::Imabs
        | Function::Imaginary
        | Function::Imargument
        | Function::Imconjugate
        | Function::Imcos
        | Function::Imcosh
        | Function::Imcot
        | Function::Imcsc
        | Function::Imcsch
        | Function::Imdiv
        | Function::Imexp
        | Function::Imln
        | Function::Imlog10
        | Function::Imlog2
        | Function::Impower
        | Function::Imreal
        | Function::Imsec
        | Function::Imsech
        | Function::Imsin
        | Function::Imsinh
        | Function::Imsqrt
        | Function::Imsub
        | Function::Imtan
        | Function::Intrate
        | Function::Mduration
        | Function::Mround
        | Function::Nominal
        | Function::Oct2bin
        | Function::Oct2dec
        | Function::Oct2hex
        | Function::Oddfprice
        | Function::Oddfyield
        | Function::Oddlprice
        | Function::Oddlyield
        | Function::Price
        | Function::Pricedisc
        | Function::Pricemat
        | Function::Quotient
        | Function::Randbetween
        | Function::Received
        | Function::Sqrtpi
        | Function::Tbilleq
        | Function::Tbillprice
        | Function::Tbillyield
        | Function::Weeknum
        | Function::Yearfrac
        | Function::Yield
        | Function::Yielddisc
        | Function::Yieldmat => OneValue::EveryComputed,

        Function::Fvschedule | Function::Xnpv => OneValue::ComputedAt(&[0]),
        Function::Networkdays | Function::Workday => OneValue::ComputedAt(&[0, 1]),
        Function::NetworkdaysIntl | Function::Seriessum | Function::WorkdayIntl => {
            OneValue::ComputedAt(&[0, 1, 2])
        }
        Function::Xirr => OneValue::ComputedAt(&[2]),
        Function::Daverage
        | Function::Dcount
        | Function::Dcounta
        | Function::Dget
        | Function::Dmax
        | Function::Dmin
        | Function::Dproduct
        | Function::Dstdev
        | Function::Dstdevp
        | Function::Dsum
        | Function::Dvar
        | Function::Dvarp => FIELD_OF_A_DATABASE,

        Function::Averageif
        | Function::Averageifs
        | Function::Countblank
        | Function::Countif
        | Function::Countifs
        | Function::Maxifs
        | Function::Minifs
        | Function::N
        | Function::Subtotal
        | Function::Sumif
        | Function::Sumifs
        | Function::T => OneValue::Areas,

        // MEDIAN, KURT, SKEW and HARMEAN are left out: deliberate Excel quirk, they refuse several
        // positions as the functions that are not here do.
        Function::And
        | Function::Avedev
        | Function::Average
        | Function::Averagea
        | Function::Count
        | Function::Counta
        | Function::Devsq
        | Function::Geomean
        | Function::Max
        | Function::MaxA
        | Function::Min
        | Function::MinA
        | Function::Npv
        | Function::Or
        | Function::Product
        | Function::StDevP
        | Function::StDevPCompat
        | Function::StDevS
        | Function::Stdev
        | Function::Stdeva
        | Function::Stdevpa
        | Function::Sum
        | Function::Sumproduct
        | Function::Sumsq
        | Function::VarA
        | Function::VarCompat
        | Function::VarP
        | Function::VarPCompat
        | Function::VarS
        | Function::VarpA
        | Function::Xor => OneValue::CellsOfAreas,
        _ => return None,
    };
    Some(rule)
}

// The argument of a function of areas that is a value, not a reference.
fn is_criterion(kind: &Function, index: usize) -> bool {
    match kind {
        Function::Subtotal => index == 0,
        Function::Averageif | Function::Countif | Function::Sumif => index == 1,
        Function::Countifs => !index.is_multiple_of(2),
        Function::Averageifs | Function::Maxifs | Function::Minifs | Function::Sumifs => {
            index > 0 && index.is_multiple_of(2)
        }
        _ => false,
    }
}

/// The arguments of an OFFSET or INDIRECT that say where its area is, with the index of the
/// first of them.
pub(crate) fn area_positions(node: &Node) -> Option<(usize, &[Node])> {
    match node.without_parentheses() {
        Node::FunctionKind {
            kind: Function::Offset,
            args,
        } => Some((1, args.get(1..)?)),
        Node::FunctionKind {
            kind: Function::Indirect,
            args,
        } => Some((0, args)),
        _ => None,
    }
}

pub(crate) fn may_give_several_areas(node: &Node) -> bool {
    may_be_several_areas(node) || may_choose_several_areas(node)
}

fn may_choose_several_areas(node: &Node) -> bool {
    match node.without_parentheses() {
        Node::FunctionKind { kind, args } if gives_an_argument(kind) => args
            .iter()
            .any(|arg| may_be_several_areas(arg) || may_choose_several_areas(arg)),
        _ => false,
    }
}

/// Whether the node gives a list even when it has one element, as `{1}` and `{1}+1` do. What is
/// computed from a reference to one cell is an array of one element too, but Excel takes it for
/// the value in it.
pub(crate) fn gives_a_list(node: &Node) -> bool {
    match node {
        Node::ArrayKind(_) => true,
        Node::ParenthesesKind { child } => gives_a_list(child),
        Node::UnaryKind { right, .. } => gives_a_list(right),
        Node::OpConcatenateKind { left, right }
        | Node::OpSumKind { left, right, .. }
        | Node::OpProductKind { left, right, .. }
        | Node::OpPowerKind { left, right, .. }
        | Node::CompareKind { left, right, .. } => gives_a_list(left) || gives_a_list(right),
        _ => false,
    }
}

fn may_be_several_areas(node: &Node) -> bool {
    area_positions(node).is_some_and(|(_, positions)| !positions.iter().all(gives_one_value))
}

// How many calls inside each other `gives_one_value` looks into. ROUND(IFERROR(VLOOKUP())) needs
// two; without a limit a formula of nested calls would be walked whole for each of them.
const CALLS_LOOKED_INTO: usize = 3;

// Whether the node is sure to give one value, told without evaluating it.
fn gives_one_value(node: &Node) -> bool {
    gives_one_value_within(node, CALLS_LOOKED_INTO)
}

fn gives_one_value_within(node: &Node, calls: usize) -> bool {
    let is_one = |node: &Node| gives_one_value_within(node, calls);
    match node {
        Node::BooleanKind(_)
        | Node::NumberKind(_)
        | Node::StringKind(_)
        | Node::ErrorKind(_)
        | Node::EmptyArgKind
        | Node::ReferenceKind { .. }
        | Node::ImplicitIntersection { .. } => true,
        Node::ParenthesesKind { child } => is_one(child),
        Node::UnaryKind { right, .. } => is_one(right),
        Node::OpConcatenateKind { left, right }
        | Node::OpSumKind { left, right, .. }
        | Node::OpProductKind { left, right, .. }
        | Node::OpPowerKind { left, right, .. }
        | Node::CompareKind { left, right, .. } => is_one(left) && is_one(right),
        Node::FunctionKind { kind, args } => call_gives_one_value(kind, args, calls),
        _ => false,
    }
}

// A call this does not know may still give one value: it is evaluated to tell.
fn call_gives_one_value(kind: &Function, args: &[Node], calls: usize) -> bool {
    if matches!(
        kind,
        Function::Rows
            | Function::Columns
            | Function::Pi
            | Function::Today
            | Function::Now
            | Function::Rand
    ) {
        return true;
    }
    let rule = one_value_rule(kind);
    if rule == Some(OneValue::CellsOfAreas) {
        return true;
    }
    let Some(calls) = calls.checked_sub(1) else {
        return false;
    };
    args.iter().enumerate().all(|(index, arg)| {
        let is_one = || gives_one_value_within(arg, calls);
        match (kind, rule) {
            // The table is read whole.
            (Function::Hlookup | Function::Match | Function::Vlookup, _) => index == 1 || is_one(),
            (
                Function::Abs
                | Function::Date
                | Function::Day
                | Function::Exact
                | Function::Exp
                | Function::Find
                | Function::If
                | Function::Iferror
                | Function::Ifna
                | Function::Int
                | Function::Isblank
                | Function::Iserr
                | Function::Iserror
                | Function::Islogical
                | Function::Isna
                | Function::Isnontext
                | Function::Isnumber
                | Function::Istext
                | Function::Left
                | Function::Len
                | Function::Ln
                | Function::Log10
                | Function::Lower
                | Function::Mid
                | Function::Month
                | Function::Not
                | Function::Right
                | Function::Search
                | Function::Sign
                | Function::Sqrt
                | Function::Substitute
                | Function::Trim
                | Function::Upper
                | Function::Value
                | Function::Year,
                _,
            ) => is_one(),
            (_, Some(OneValue::Areas)) if !is_criterion(kind, index) => {
                matches!(arg, Node::ReferenceKind { .. } | Node::RangeKind { .. })
            }
            (_, Some(rule)) => !rule.reads_one_value(kind, index) || is_one(),
            _ => false,
        }
    })
}

// An argument that takes one value: one of the function's own, or a position of the OFFSET or
// INDIRECT that is one of them.
struct Slot {
    argument: usize,
    position: Option<usize>,
}

impl Slot {
    fn node<'n>(&self, args: &'n [Node]) -> &'n Node {
        let argument = &args[self.argument];
        match (self.position, argument.without_parentheses()) {
            (Some(position), Node::FunctionKind { args, .. }) => &args[position],
            _ => argument,
        }
    }

    fn set(&self, args: &mut [Node], node: Node) {
        let argument = &mut args[self.argument];
        match (self.position, inside_parentheses(argument)) {
            (Some(position), Node::FunctionKind { args, .. }) => args[position] = node,
            (_, argument) => *argument = node,
        }
    }
}

fn inside_parentheses(node: &mut Node) -> &mut Node {
    match node {
        Node::ParenthesesKind { child } => inside_parentheses(child),
        node => node,
    }
}

// A node that evaluates to exactly this element.
fn element_node(element: ArrayNode) -> Node {
    match element {
        ArrayNode::Number(number) => Node::NumberKind(number),
        ArrayNode::Boolean(boolean) => Node::BooleanKind(boolean),
        ArrayNode::Error(error) => Node::ErrorKind(error),
        // A text node writes each quote twice, as a formula does.
        ArrayNode::String(text) if !text.contains("\"\"") => Node::StringKind(text),
        element => Node::ImplicitIntersection {
            automatic: false,
            child: Child::new(Node::ArrayKind(vec![vec![element]])),
        },
    }
}

fn range_node(left: CellReferenceIndex, right: CellReferenceIndex) -> Node {
    Node::RangeKind {
        sheet_name: None,
        sheet_index: left.sheet,
        absolute_row1: true,
        absolute_column1: true,
        row1: left.row,
        column1: left.column,
        absolute_row2: true,
        absolute_column2: true,
        row2: right.row,
        column2: right.column,
        structured: None,
    }
}

// A node that evaluates to exactly this value, none for a LAMBDA.
fn value_node(value: CalcResult) -> Option<Node> {
    Some(match value {
        CalcResult::Range { left, right } => range_node(left, right),
        CalcResult::Array(array) => Node::ArrayKind(array),
        CalcResult::EmptyArg => Node::EmptyArgKind,
        CalcResult::Lambda(_) => return None,
        value => element_node(calc_result_to_array_node(value)),
    })
}

fn cells_in(left: CellReferenceIndex, right: CellReferenceIndex) -> usize {
    let count = |first: i32, last: i32| (last - first + 1).max(0) as usize;
    count(left.row, right.row) * count(left.column, right.column)
}

fn dims(value: &CalcResult) -> (usize, usize) {
    match value {
        CalcResult::Range { left, right } => (
            (right.row - left.row + 1).max(0) as usize,
            (right.column - left.column + 1).max(0) as usize,
        ),
        CalcResult::Array(array) => (array.len(), array.first().map_or(0, Vec::len)),
        _ => (1, 1),
    }
}

// A range that is the same for every element, the argument at `index`.
struct FixedRange {
    index: usize,
    left: CellReferenceIndex,
    right: CellReferenceIndex,
}

// What a function reads again, for every element, of an argument that is the same for all.
#[derive(Default)]
struct RereadSize {
    cells: usize,
    text: usize,
}

impl RereadSize {
    fn add(&mut self, value: &CalcResult) {
        let (rows, columns) = match value {
            CalcResult::String(text) => {
                self.text = self.text.saturating_add(text.len());
                return;
            }
            CalcResult::Range { .. } | CalcResult::Array(_) => dims(value),
            _ => return,
        };
        self.cells = self.cells.saturating_add(rows.saturating_mul(columns));
        if let CalcResult::Array(array) = value {
            for node in array.iter().flatten() {
                if let ArrayNode::String(text) = node {
                    self.text = self.text.saturating_add(text.len());
                }
            }
        }
    }

    fn cells_for(&self, elements: usize) -> usize {
        self.cells.saturating_mul(elements)
    }

    fn is_too_large_for(&self, elements: usize) -> bool {
        self.cells_for(elements) > MAX_CELLS_READ
            || self.text.saturating_mul(elements) > MAX_TEXT_WALKED
    }
}

// How many elements the values give together.
fn element_count(values: &[CalcResult]) -> usize {
    let (rows, columns) = values.iter().map(dims).fold((1, 1), |total, dims| {
        (total.0.max(dims.0), total.1.max(dims.1))
    });
    rows.saturating_mul(columns)
}

fn too_many_cells(cell: CellReferenceIndex) -> CalcResult {
    CalcResult::new_error(
        Error::VALUE,
        cell,
        format!("More than {MAX_CELLS_READ} cells or {MAX_TEXT_WALKED} bytes of text to read"),
    )
}

// The error an argument gave, with the cell it comes from and its message, where the function
// passes on the one of the node that stood for it.
fn with_origin(
    result: CalcResult,
    errors: Vec<CalcResult>,
    cell: CellReferenceIndex,
) -> CalcResult {
    match &result {
        CalcResult::Error {
            error,
            origin,
            message,
        } if message.is_empty() && *origin == cell => errors
            .into_iter()
            .find(|value| matches!(value, CalcResult::Error { error: given, .. } if given == error))
            .unwrap_or(result),
        _ => result,
    }
}

impl Model<'_> {
    /// Calls a function, once for each element where an argument that takes one value gets
    /// several (see [`one_value_rule`]).
    pub(crate) fn evaluate_function(
        &mut self,
        kind: &Function,
        args: &[Node],
        cell: CellReferenceIndex,
    ) -> CalcResult {
        match one_value_rule(kind) {
            Some(OneValue::Areas) if !args.iter().any(may_be_several_areas) => {
                self.call_function(kind, args, cell)
            }
            Some(OneValue::CellsOfAreas) if !args.iter().any(may_give_several_areas) => {
                self.call_function(kind, args, cell)
            }
            Some(OneValue::Areas) => self.per_area(kind, args, cell, |model, nodes, _| {
                model.call_function(kind, nodes, cell)
            }),
            Some(OneValue::CellsOfAreas) => self.answer_over_areas(kind, args, cell),
            Some(rule) => {
                let checked = usize::from(rule == OneValue::EveryAfterFirst);
                let is_single =
                    args.iter().enumerate().skip(checked).all(|(index, arg)| {
                        !rule.reads_one_value(kind, index) || gives_one_value(arg)
                    });
                if is_single {
                    self.call_function(kind, args, cell)
                } else {
                    self.answer_per_element(kind, rule, args, cell)
                }
            }
            None => self.call_function(kind, args, cell),
        }
    }

    fn answer_per_element(
        &mut self,
        kind: &Function,
        rule: OneValue,
        args: &[Node],
        cell: CellReferenceIndex,
    ) -> CalcResult {
        let mut slots = Vec::with_capacity(args.len());
        let mut fixed = Vec::new();
        let mut nodes = Vec::with_capacity(args.len());
        for (index, arg) in args.iter().enumerate() {
            if rule.reads_one_value(kind, index) {
                slots.push(Slot {
                    argument: index,
                    position: None,
                });
                nodes.push(Node::EmptyArgKind);
            } else {
                fixed.push(index);
                nodes.push(arg.clone());
            }
        }
        let values = match self.slot_values(&slots, args, cell) {
            Ok(values) => values,
            Err(error) => return error,
        };
        if rule.refuses_ranges()
            && values
                .iter()
                .any(|value| matches!(value, CalcResult::Range { .. }))
        {
            return CalcResult::new_error(
                Error::VALUE,
                cell,
                "Expecting one value or an array".to_string(),
            );
        }
        let checked = usize::from(rule == OneValue::EveryAfterFirst);
        if !values
            .iter()
            .skip(checked)
            .any(CalcResult::is_range_or_array)
        {
            return self.with_values(nodes, &slots, values, cell, |model, nodes| {
                model.call_function(kind, nodes, cell)
            });
        }

        // Read once here, and not again for each element.
        let mut reread = RereadSize::default();
        let mut ranges = Vec::new();
        for &index in &fixed {
            // CELL reads one cell of the reference, which its value would no longer name.
            if *kind == Function::Cell {
                let reference = self.evaluate_reference_operand(&args[index], cell);
                nodes[index] = value_node(reference).unwrap_or(Node::ErrorKind(Error::VALUE));
                continue;
            }
            let value = self.evaluate_node_in_context(&args[index], cell);
            if let CalcResult::Range { left, right } = value {
                ranges.push(FixedRange { index, left, right });
                continue;
            }
            reread.add(&value);
            // The function may need the cell itself and not its value.
            let names_a_cell = matches!(
                &args[index],
                Node::DefinedNameKind((name, scope, _)) if !self.is_name_formula(name, *scope)
            );
            if matches!(
                args[index].without_parentheses(),
                Node::ReferenceKind { .. }
            ) || (names_a_cell && !value.is_range_or_array())
            {
                continue;
            }
            if let Some(node) = value_node(value) {
                nodes[index] = node;
            }
        }
        if rule == FIELD_OF_A_DATABASE {
            self.cut_database(kind, &mut ranges);
            if let [database, criteria] = ranges.as_slice() {
                // Every row is compared with the criteria.
                let rows = cells_in(
                    database.left,
                    CellReferenceIndex {
                        column: database.left.column,
                        ..database.right
                    },
                );
                let compared = rows.saturating_mul(cells_in(criteria.left, criteria.right));
                reread.cells = reread.cells.saturating_add(compared);
            }
        } else {
            self.cut_at_used_area(kind, &mut ranges);
        }
        for FixedRange { index, left, right } in ranges {
            reread.add(&CalcResult::Range { left, right });
            nodes[index] = range_node(left, right);
        }
        if reread.is_too_large_for(element_count(&values)) {
            return too_many_cells(cell);
        }
        let varying = take_single_values(&mut nodes, &slots, &values);
        self.lift_values(values, cell, |model, elements| {
            for &index in &varying {
                slots[index].set(&mut nodes, element_node(elements[index].clone()));
            }
            Ok(calc_result_to_array_node(
                model.call_function(kind, &nodes, cell),
            ))
        })
    }

    fn answer_over_areas(
        &mut self,
        kind: &Function,
        args: &[Node],
        cell: CellReferenceIndex,
    ) -> CalcResult {
        let counts = matches!(kind, Function::Count | Function::Counta);
        // Deliberate Excel quirk: some read the same in every cell that several positions give,
        // whatever is in it. COUNT counts none and COUNTA all.
        let read: ReadArgument = match kind {
            Function::Count | Function::Counta => Self::read_uncounted_cells,
            Function::And | Function::Or | Function::Xor => Self::read_missing_cells,
            Function::Sumproduct => Self::read_empty_cells,
            _ => Self::read_first_cells,
        };
        let mut nodes = Vec::with_capacity(args.len());
        // The function gives them in the order of its arguments, after one that comes before.
        let mut errors = Vec::new();
        for arg in args {
            if !may_give_several_areas(arg) {
                nodes.push(arg.clone());
                continue;
            }
            let cells = read(self, arg, cell);
            if cells.is_error() && !counts {
                errors.push(cells.clone());
            }
            nodes.push(value_node(cells).unwrap_or_else(|| arg.clone()));
        }
        let result = self.call_function(kind, &nodes, cell);
        match errors.first() {
            Some(first) if !result.is_error() => first.clone(),
            _ => with_origin(result, errors, cell),
        }
    }

    // The first cell of the area at each position of an OFFSET or INDIRECT, or the whole area of
    // one with a single position.
    fn first_cells(&mut self, node: &Node, cell: CellReferenceIndex) -> CalcResult {
        let mut has_list = false;
        let cells = self.per_area(
            &Function::Sum,
            std::slice::from_ref(node),
            cell,
            |model, nodes, is_several| {
                has_list |= is_several;
                model.evaluate_node_with_reference(&nodes[0], cell)
            },
        );
        match cells {
            CalcResult::Array(_) => cells,
            only if has_list => CalcResult::Array(vec![vec![calc_result_to_array_node(only)]]),
            area => area,
        }
    }

    // Calls `compute` with the arguments of `kind`, once for each area where an OFFSET or
    // INDIRECT has several positions, and tells it whether it has.
    fn per_area(
        &mut self,
        kind: &Function,
        args: &[Node],
        cell: CellReferenceIndex,
        mut compute: impl FnMut(&mut Self, &[Node], bool) -> CalcResult,
    ) -> CalcResult {
        let mut slots = Vec::new();
        for (argument, arg) in args.iter().enumerate() {
            if is_criterion(kind, argument) {
                slots.push(Slot {
                    argument,
                    position: None,
                });
            } else if let Some((first, positions)) =
                area_positions(arg).filter(|_| may_be_several_areas(arg))
            {
                slots.extend((first..first + positions.len()).map(|position| Slot {
                    argument,
                    position: Some(position),
                }));
            }
        }
        let values = match self.slot_values(&slots, args, cell) {
            Ok(values) => values,
            Err(error) => return error,
        };
        let mut nodes = args.to_vec();
        let is_several = |(slot, value): (&Slot, &CalcResult)| {
            slot.position.is_some() && value.is_range_or_array()
        };
        if !slots.iter().zip(&values).any(is_several) {
            return self.with_values(nodes, &slots, values, cell, |model, nodes| {
                compute(model, nodes, false)
            });
        }

        let mut areas = Vec::new();
        let mut reread = RereadSize::default();
        // The cells of the range in each argument.
        let mut read = vec![0; args.len()];
        // SUMIF and AVERAGEIF read the range to add in the shape of the criteria range.
        let adds_in_shape =
            matches!(kind, Function::Sumif | Function::Averageif) && args.len() == 3;
        let mut ranges = vec![None; args.len()];
        for (index, arg) in args.iter().enumerate() {
            if is_criterion(kind, index) {
                continue;
            }
            if may_be_several_areas(arg) {
                areas.push(index);
                if let Node::FunctionKind {
                    kind: Function::Offset,
                    args,
                } = inside_parentheses(&mut nodes[index])
                {
                    if let Some(reference) = args.first_mut() {
                        self.read_reference_once(reference, cell);
                    }
                }
            } else {
                self.read_reference_once(&mut nodes[index], cell);
                match self.evaluate_node_with_reference(&nodes[index], cell) {
                    CalcResult::Range { left, right } if adds_in_shape => {
                        ranges[index] = Some(Range { left, right });
                    }
                    CalcResult::Range { left, right } => {
                        read[index] = self.cells_read(kind, left, right);
                    }
                    value => reread.add(&value),
                }
            }
        }
        let elements = element_count(&values);
        let cells_of_ranges = cells_per_element(kind, &read).saturating_mul(elements);
        if reread.is_too_large_for(elements) || cells_of_ranges > MAX_CELLS_READ {
            return too_many_cells(cell);
        }
        let varying = take_single_values(&mut nodes, &slots, &values);
        let reads_whole_areas = one_value_rule(kind) == Some(OneValue::Areas);
        let mut cells = reread.cells_for(elements);
        let result = self.lift_values(values, cell, |model, elements| {
            if cells > MAX_CELLS_READ {
                return Err(Error::VALUE.into());
            }
            for &index in &varying {
                slots[index].set(&mut nodes, element_node(elements[index].clone()));
            }
            if reads_whole_areas {
                for &area in &areas {
                    let range = match model.evaluate_node_with_reference(&nodes[area], cell) {
                        CalcResult::Range { left, right } => Some(Range { left, right }),
                        _ => None,
                    };
                    if adds_in_shape {
                        ranges[area] = range;
                    } else {
                        read[area] = range
                            .map_or(0, |range| model.cells_read(kind, range.left, range.right));
                    }
                }
                let read_now = match (ranges.first(), ranges.last()) {
                    (Some(Some(criteria)), Some(Some(sums))) => {
                        model.cells_added(kind, criteria, sums)
                    }
                    _ => cells_per_element(kind, &read),
                };
                cells = cells.saturating_add(read_now);
            }
            if cells > MAX_CELLS_READ {
                return Err(Error::VALUE.into());
            }
            let result = match compute(model, &nodes, true) {
                CalcResult::Range { left, .. } => model.evaluate_cell(left),
                result => result,
            };
            Ok(calc_result_to_array_node(result))
        });
        if cells > MAX_CELLS_READ {
            return too_many_cells(cell);
        }
        result
    }

    // The value of each slot, a range of one cell or what is computed from it as the value in it.
    fn slot_values(
        &mut self,
        slots: &[Slot],
        args: &[Node],
        cell: CellReferenceIndex,
    ) -> Result<Vec<CalcResult>, CalcResult> {
        slots
            .iter()
            .map(
                |slot| match self.evaluate_node_in_context(slot.node(args), cell) {
                    CalcResult::Range { left, right } if left == right => {
                        Ok(self.evaluate_cell(left))
                    }
                    CalcResult::Array(array)
                        if array.len() == 1
                            && array[0].len() == 1
                            && !gives_a_list(slot.node(args)) =>
                    {
                        Ok(array_node_to_calc_result(&array[0][0], cell))
                    }
                    CalcResult::Lambda(_) => Err(CalcResult::new_error(
                        Error::NIMPL,
                        cell,
                        "Lambdas not supported yet".to_string(),
                    )),
                    value => Ok(value),
                },
            )
            .collect()
    }

    // Calls `compute` once, with the values the slots were evaluated to.
    fn with_values(
        &mut self,
        mut nodes: Vec<Node>,
        slots: &[Slot],
        values: Vec<CalcResult>,
        cell: CellReferenceIndex,
        compute: impl FnOnce(&mut Self, &[Node]) -> CalcResult,
    ) -> CalcResult {
        let mut errors = Vec::new();
        for (slot, value) in slots.iter().zip(values) {
            if value.is_error() {
                errors.push(value.clone());
            }
            if let Some(node) = value_node(value) {
                slot.set(&mut nodes, node);
            }
        }
        let result = compute(self, &nodes);
        with_origin(result, errors, cell)
    }

    fn read_reference_once(&mut self, node: &mut Node, cell: CellReferenceIndex) {
        if matches!(
            node.without_parentheses(),
            Node::ReferenceKind { .. } | Node::RangeKind { .. }
        ) {
            return;
        }
        let value = self.evaluate_reference_operand(node, cell);
        if let Some(value) = value_node(value) {
            *node = value;
        }
    }

    // Cuts the ranges, whole columns as a rule, at the used area of their sheets, all at the same
    // row and column: their cells may be paired. What is past it is empty, which the functions
    // that read these ranges skip, except XNPV and XIRR: they cut whole columns and rows only.
    // SERIESSUM tells the power of a coefficient by its place, so its rows keep their width.
    fn cut_at_used_area(&self, kind: &Function, ranges: &mut [FixedRange]) {
        let is_strict = matches!(kind, Function::Xnpv | Function::Xirr);
        let Some(last) = ranges.first().map(|range| range.right) else {
            return;
        };
        let cuts_rows = ranges.iter().all(|range| {
            range.right.row == last.row
                && (!is_strict || (range.left.row == 1 && last.row == LAST_ROW))
        });
        let cuts_columns = *kind != Function::Seriessum
            && ranges.iter().all(|range| {
                range.right.column == last.column
                    && (!is_strict || (range.left.column == 1 && last.column == LAST_COLUMN))
            });
        let (mut row, mut column) = (0, 0);
        for range in ranges.iter() {
            let end = self.used_end(range.left, range.right);
            row = row.max(end.row);
            column = column.max(end.column);
        }
        for range in ranges {
            if cuts_rows {
                range.right.row = row;
            }
            if cuts_columns {
                range.right.column = column;
            }
        }
    }

    // Cuts the rows of a database and its criteria past the used area. A blank row of criteria
    // lets every row through, so one stays; DGET counts the blank rows of the database.
    fn cut_database(&self, kind: &Function, ranges: &mut [FixedRange]) {
        for range in ranges {
            let end = self.used_end(range.left, range.right);
            if range.index != 0 || *kind != Function::Dget {
                range.right.row = range.right.row.min(end.row + 1);
            }
        }
    }

    // How many cells a function of areas reads of one of its ranges.
    fn cells_read(
        &self,
        kind: &Function,
        left: CellReferenceIndex,
        right: CellReferenceIndex,
    ) -> usize {
        let end = match kind {
            Function::N | Function::T => return 1,
            Function::Countblank => right,
            Function::Subtotal => self.used_end(left, right),
            // The criteria functions cut only whole columns and rows.
            _ => {
                let used = self.used_end(left, right);
                let is_whole_column = left.row == 1 && right.row == LAST_ROW;
                let is_whole_row = left.column == 1 && right.column == LAST_COLUMN;
                CellReferenceIndex {
                    sheet: right.sheet,
                    row: if is_whole_column { used.row } else { right.row },
                    column: if is_whole_row {
                        used.column
                    } else {
                        right.column
                    },
                }
            }
        };
        let cells = cells_in(left, end);
        if end == right {
            return cells;
        }
        // Finding where the used area ends reads every row of the sheet.
        cells.max(self.rows_of_sheet(left.sheet))
    }

    // How many cells SUMIF or AVERAGEIF reads of the criteria range and of the range to add.
    fn cells_added(&mut self, kind: &Function, criteria: &Range, sums: &Range) -> usize {
        let rows = criteria.right.row - criteria.left.row;
        let columns = criteria.right.column - criteria.left.column;
        let is_resized = sums.right.row - sums.left.row != rows
            || sums.right.column - sums.left.column != columns;
        if !is_resized {
            return self
                .cells_read(kind, sums.left, sums.right)
                .saturating_mul(2);
        }
        let added = self.in_shape_of(sums, criteria);
        let cells = cells_in(added.left, added.right).saturating_mul(2);
        let reaches_the_end = sums.left.row.saturating_add(rows) >= LAST_ROW
            || sums.left.column.saturating_add(columns) >= LAST_COLUMN;
        if reaches_the_end {
            cells.max(self.rows_of_sheet(sums.left.sheet))
        } else {
            cells
        }
    }

    fn rows_of_sheet(&self, sheet: u32) -> usize {
        self.workbook
            .worksheet(sheet)
            .map_or(0, |worksheet| worksheet.sheet_data.row_count())
    }
}

// What a function of areas reads for one element, from the cells of each of its ranges. The
// criteria functions read all of them in the shape of one, see `cells_added` for SUMIF.
fn cells_per_element(kind: &Function, ranges: &[usize]) -> usize {
    if *kind == Function::Subtotal {
        return ranges
            .iter()
            .fold(0, |total, cells| total.saturating_add(*cells));
    }
    let count = ranges.iter().filter(|cells| **cells > 0).count();
    let largest = ranges.iter().max().copied().unwrap_or(0);
    largest.saturating_mul(count)
}

impl<'a> Model<'a> {
    // The first cell of each area where the argument is an OFFSET or INDIRECT with several
    // positions, or a choice that gives one. Another one keeps its reference: the text of a cell
    // is ignored, not one of the formula.
    pub(crate) fn read_first_cells(&mut self, node: &Node, cell: CellReferenceIndex) -> CalcResult {
        let held = self.live_bytes;
        let mut value = if may_be_several_areas(node) {
            self.first_cells(node, cell)
        } else {
            self.read_choice(node, cell, Self::read_first_cells)
                .unwrap_or_else(|| match node.without_parentheses() {
                    // As a reference, one with several positions is an error.
                    Node::FunctionKind {
                        kind: Function::Index,
                        args,
                    } => self.index_reading(args, cell),
                    Node::DefinedNameKind((name, scope, _))
                        if self.is_name_formula(name, *scope) =>
                    {
                        self.evaluate_node_in_context(node, cell)
                    }
                    _ => self.evaluate_argument(node, cell),
                })
        };
        self.leave_only(held, &mut value, cell);
        value
    }

    fn read_uncounted_cells(&mut self, node: &Node, cell: CellReferenceIndex) -> CalcResult {
        let unread = ArrayNode::Error(Error::VALUE);
        self.read_cells_as(&unread, node, cell, Self::read_uncounted_cells)
    }

    fn read_missing_cells(&mut self, node: &Node, cell: CellReferenceIndex) -> CalcResult {
        let unread = ArrayNode::Error(Error::NA);
        self.read_cells_as(&unread, node, cell, Self::read_missing_cells)
    }

    fn read_empty_cells(&mut self, node: &Node, cell: CellReferenceIndex) -> CalcResult {
        self.read_cells_as(&ArrayNode::Empty, node, cell, Self::read_empty_cells)
    }

    // As `read_first_cells`, with `unread` for every cell of several areas.
    fn read_cells_as(
        &mut self,
        unread: &ArrayNode,
        node: &Node,
        cell: CellReferenceIndex,
        read: ReadArgument<'a>,
    ) -> CalcResult {
        let held = self.live_bytes;
        let mut value = if may_be_several_areas(node) {
            match self.first_cells(node, cell) {
                CalcResult::Array(cells) => all_as(&cells, unread),
                area => area,
            }
        } else {
            self.read_choice(node, cell, read)
                .unwrap_or_else(|| self.evaluate_node_in_context(node, cell))
        };
        self.leave_only(held, &mut value, cell);
        value
    }

    fn read_choice(
        &mut self,
        node: &Node,
        cell: CellReferenceIndex,
        read: ReadArgument<'a>,
    ) -> Option<CalcResult> {
        let Node::FunctionKind { kind, args } = node.without_parentheses() else {
            return None;
        };
        Some(match kind {
            Function::If => self.if_reading(args, cell, read),
            Function::Ifs => self.ifs_reading(args, cell, read),
            Function::Switch => self.switch_reading(args, cell, read),
            Function::Choose => self.choose_reading(args, cell, read),
            // Deliberate Excel quirk: they find an error in each position, whatever is in it.
            Function::Iferror | Function::Ifna
                if args.len() == 2 && may_choose_several_areas(node) =>
            {
                let value = if *kind == Function::Iferror {
                    self.take_refusal(cell, |model| model.read_uncounted_cells(&args[0], cell))
                } else {
                    self.read_uncounted_cells(&args[0], cell)
                };
                let nodes = [value_node(value)?, args[1].clone()];
                self.call_function(kind, &nodes, cell)
            }
            _ => return None,
        })
    }
}

fn all_as(cells: &[Vec<ArrayNode>], node: &ArrayNode) -> CalcResult {
    CalcResult::Array(
        cells
            .iter()
            .map(|row| vec![node.clone(); row.len()])
            .collect(),
    )
}

// Sets the nodes of the slots with one value, the same for every element, and gives the
// indexes of the others.
fn take_single_values(nodes: &mut [Node], slots: &[Slot], values: &[CalcResult]) -> Vec<usize> {
    let mut varying = Vec::new();
    for (index, (slot, value)) in slots.iter().zip(values.iter()).enumerate() {
        if value.is_range_or_array() {
            varying.push(index);
        } else if let Some(node) = value_node(value.clone()) {
            slot.set(nodes, node);
        }
    }
    varying
}

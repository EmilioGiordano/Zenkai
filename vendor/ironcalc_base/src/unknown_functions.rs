use std::{
    cell::OnceCell,
    collections::{BTreeSet, HashMap, HashSet},
};

use crate::{
    expressions::{
        parser::{
            is_known_function,
            static_analysis::StaticResult,
            stringify::to_localized_string,
            structured_reference::{any_node, push_children_mut},
            NamedVariable, Node,
        },
        types::CellReferenceRC,
    },
    functions::Function,
    language::get_default_language,
    line_edit::{
        called_functions, ends_over_several_sheets, is_of_another_workbook, may_read_a_name,
        reads_another_workbook, reads_several_at_once, LostName,
    },
    model::{Model, ParsedDefinedName},
    name_formulas::NameKey,
    sheet_references::SheetLosses,
    types::{DefinedName, FormulaValue, Worksheet},
};

pub(crate) enum UnknownFunctionOpen {
    Freeze,
    Preserve,
}

type ParsedNames = HashMap<NameKey, ParsedDefinedName>;

// What a name with neither cells nor a formula here reads, by its text.
#[derive(Clone, Copy, Default)]
struct UnreadName {
    reads_link: bool,
    reads_several: bool,
    may_call_foreign: bool,
}

// Functions that every Excel has had since 2016, that need nothing but the workbook, and that are
// not known here.
const LEFT_TO_EXCEL: [&str; 6] = [
    "AGGREGATE",
    "BAHTTEXT",
    "DBCS",
    "HYPERLINK",
    "PHONETIC",
    "USDOLLAR",
];

// Excel calculates it too, but only while the file has the pivot table that it reads.
const READS_PIVOT_TABLE: &str = "GETPIVOTDATA";

/// What Excel can calculate of a workbook and the evaluation here does not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LeftToExcel {
    /// Nothing, or another cell would lose the value that it keeps.
    Nothing,
    Formulas,
    /// A cell keeps a value read from a pivot table, and would lose it in a file without them.
    FormulasOverPivotTables,
}

fn is_left_to_excel(function: &str) -> bool {
    let upper = function.to_uppercase();
    LEFT_TO_EXCEL.contains(&upper.strip_prefix("_XLFN.").unwrap_or(&upper))
}

// Whether a text that does not parse may call a function that Excel does not know either. One that
// reads a pivot table counts as such, as nothing else tells that the text has it.
fn may_call_foreign(text: &str) -> bool {
    let is_foreign =
        |name: &&str| !is_left_to_excel(name) && !is_known_function(get_default_language(), name);
    called_functions(text).is_none_or(|called| called.iter().any(is_foreign))
}

fn is_unread_name(name: &ParsedDefinedName) -> bool {
    matches!(
        name,
        ParsedDefinedName::MissingReference | ParsedDefinedName::InvalidDefinedNameFormula
    )
}

// The names of a workbook for a walk over its formulas.
struct Names<'m> {
    parsed: &'m ParsedNames,
    written: &'m [DefinedName],
    // By the place of each sheet.
    sheet_ids: Vec<u32>,
    // Worked out once, when a formula reads one of them.
    unread: OnceCell<HashMap<NameKey, UnreadName>>,
}

impl<'m> Names<'m> {
    fn new(
        parsed: &'m ParsedNames,
        written: &'m [DefinedName],
        worksheets: &[Worksheet],
    ) -> Names<'m> {
        Names {
            parsed,
            written,
            sheet_ids: worksheets.iter().map(|sheet| sheet.sheet_id).collect(),
            unread: OnceCell::new(),
        }
    }

    // `formula` is the text the name has in a node that reads it, which only counts when the
    // workbook is not at hand: a line edit changes the text of a name and not those nodes.
    fn unread(&self, key: &NameKey, formula: &str) -> UnreadName {
        match self.parsed.get(key) {
            Some(name) if is_unread_name(name) => {
                let unread = self.unread.get_or_init(|| self.unread_names());
                unread.get(key).copied().unwrap_or_default()
            }
            Some(_) => UnreadName::default(),
            None => UnreadName {
                reads_link: reads_another_workbook(formula),
                ..UnreadName::default()
            },
        }
    }

    fn unread_names(&self) -> HashMap<NameKey, UnreadName> {
        let sheet_of = |id: u32| {
            let place = self.sheet_ids.iter().position(|sheet| *sheet == id)?;
            u32::try_from(place).ok()
        };
        let mut unread = HashMap::new();
        for name in self.written {
            let scope = name.sheet_id.map(sheet_of);
            if scope == Some(None) {
                continue;
            }
            let key = (scope.flatten(), name.name.to_lowercase());
            if self.parsed.get(&key).is_some_and(is_unread_name) {
                let read = UnreadName {
                    reads_link: reads_another_workbook(&name.formula),
                    reads_several: reads_several_at_once(&name.formula),
                    may_call_foreign: may_call_foreign(&name.formula),
                };
                unread.insert(key, read);
            }
        }
        unread
    }
}

enum Step<'n> {
    Visit(&'n Node),
    PushBound(&'n str),
    PopBound(usize),
}

// What a formula or the formula of a name calls: the functions IronCalc does not know, and the
// names that hold a formula or a LAMBDA, walked once each instead of inside every caller.
// `unparsed` marks a formula IronCalc could not parse: it would only ever give #ERROR!, so
// the value the file holds is kept, but there is no function name to report. `reads_link` marks
// one that reads another workbook, whose cells are not here to evaluate it, and `reads_several` one
// that reads several sheets or areas at once, which the evaluation does not know how to.
// `calls_excel` marks one with a function that Excel is known to have, `reads_pivot_table` one
// whose function needs a pivot table, and `may_call_foreign` one that may have a function of an
// add-in or a macro.
#[derive(Default)]
struct Calls {
    unknown: Vec<String>,
    names: Vec<NameKey>,
    // Those with neither cells nor a formula here.
    unread_names: Vec<NameKey>,
    unparsed: bool,
    reads_link: bool,
    reads_several: bool,
    calls_excel: bool,
    reads_pivot_table: bool,
    may_call_foreign: bool,
}

impl Calls {
    fn keeps_cached_value(&self) -> bool {
        self.is_unread() || self.reads_link || !self.unknown.is_empty()
    }

    fn is_unread(&self) -> bool {
        self.unparsed || self.reads_several
    }

    fn is_left_to_excel(&self) -> bool {
        self.reads_several || self.calls_excel || self.reads_pivot_table
    }
}

/// Whether a parse error stands anywhere in `root`: the formula is then only its raw text.
pub fn has_parse_error(root: &Node) -> bool {
    calls_without_names(root).unparsed
}

/// Whether opening a file may keep the value it stores for the formula instead of evaluating it:
/// the formula did not parse, reads another workbook or several sheets at once, or calls a function
/// that is not known here.
/// A LAMBDA name counts, as its body may call one.
pub fn may_keep_stored_value(root: &Node) -> bool {
    calls_without_names(root).keeps_cached_value()
}

/// Whether the formula reads another workbook, itself or through a name that is a link: what it
/// evaluates to here is never its value. See also [reads_a_name_over_names].
pub fn reads_a_link(root: &Node) -> bool {
    calls_without_names(root).reads_link
}

/// Whether the formula reads a name that may read other names. A formula holds the text of the
/// names it reads and not of those under them, so any of these may be a link.
pub fn reads_a_name_over_names(root: &Node) -> bool {
    any_node(
        root,
        &|node| matches!(node, Node::DefinedNameKind((_, _, formula)) if may_read_a_name(formula)),
    )
}

// The first sheet of `Sheet1:Sheet3!A1`, which parses as a range from a name that is not known to a
// cell of the last sheet.
pub(crate) fn first_of_several_sheets<'n>(left: &'n Node, right: &Node) -> Option<&'n str> {
    let names_last_sheet = matches!(
        right,
        Node::ReferenceKind {
            sheet_name: Some(_),
            structured: None,
            ..
        } | Node::RangeKind {
            sheet_name: Some(_),
            structured: None,
            ..
        } | Node::WrongReferenceKind {
            sheet_name: Some(_),
            ..
        } | Node::WrongRangeKind {
            sheet_name: Some(_),
            ..
        }
    );
    match left {
        Node::NamedVariableKind { name, id: None } if names_last_sheet => Some(name),
        _ => None,
    }
}

// Whether the sheet of a reference is several, `'Sheet1:My Sheet'!A1`: no sheet has a colon in its
// name.
pub(crate) fn is_several_sheets(sheet: &str) -> bool {
    !is_of_another_workbook(sheet) && sheet.contains(':')
}

// The defined LAMBDA a call by `name` on `sheet` evaluates: the sheet's own name first, as
// the evaluation resolves it.
fn lambda_key(name: &str, sheet: u32, names: &ParsedNames) -> Option<NameKey> {
    let lower = name.to_lowercase();
    let scoped = (Some(sheet), lower);
    let key = if names.contains_key(&scoped) {
        scoped
    } else {
        (None, scoped.1)
    };
    is_lambda(names, &key).then_some(key)
}

fn is_lambda(names: &ParsedNames, key: &NameKey) -> bool {
    matches!(
        names.get(key),
        Some(ParsedDefinedName::LambdaDefinition(..))
    )
}

fn formula_of<'n>(
    names: &'n ParsedNames,
    key: &NameKey,
) -> Option<(&'n [NamedVariable], &'n Node)> {
    match names.get(key)? {
        ParsedDefinedName::LambdaDefinition(lambda) => Some((&lambda.parameters, &lambda.body)),
        ParsedDefinedName::Formula(formula) => Some((&[], formula.node())),
        _ => None,
    }
}

fn normalize_unknown_name(name: &str) -> String {
    let upper = name.to_uppercase();
    upper
        .strip_prefix("_XLFN._XLWS.")
        .or_else(|| upper.strip_prefix("_XLFN."))
        .or_else(|| upper.strip_prefix("_XLL."))
        .or_else(|| upper.strip_prefix("_XLUDF."))
        .unwrap_or(&upper)
        .to_string()
}

fn calls_without_names(root: &Node) -> Calls {
    calls_in(root, &[], 0, &Names::new(&HashMap::new(), &[], &[]))
}

fn calls_in(root: &Node, params: &[NamedVariable], sheet: u32, names: &Names) -> Calls {
    let mut calls = Calls::default();
    let mut bound: Vec<&str> = params.iter().map(|param| param.name.as_str()).collect();
    let mut stack = vec![Step::Visit(root)];
    while let Some(step) = stack.pop() {
        match step {
            Step::PushBound(name) => bound.push(name),
            Step::PopBound(depth) => bound.truncate(depth),
            Step::Visit(node) => match node {
                Node::NamedFunctionKind { name, args, id } => {
                    let is_bound = id.is_some() || bound.iter().any(|b| *b == name.as_str());
                    if !is_bound {
                        match lambda_key(name, sheet, names.parsed) {
                            Some(key) => calls.names.push(key),
                            None => {
                                calls.unknown.push(normalize_unknown_name(name));
                                if is_left_to_excel(name) {
                                    calls.calls_excel = true;
                                } else if name.eq_ignore_ascii_case(READS_PIVOT_TABLE) {
                                    calls.reads_pivot_table = true;
                                } else {
                                    calls.may_call_foreign = true;
                                }
                            }
                        }
                    }
                    for arg in args.iter().rev() {
                        stack.push(Step::Visit(arg));
                    }
                }
                // Recognized, but the stub only ever gives #N/IMPL!, so the file's value is kept.
                Node::FunctionKind { kind, args } if kind.is_stub() => {
                    calls.calls_excel = true;
                    calls
                        .unknown
                        .push(kind.to_localized_name(get_default_language()));
                    for arg in args.iter().rev() {
                        stack.push(Step::Visit(arg));
                    }
                }
                Node::FunctionKind {
                    kind: Function::Let,
                    args,
                } if args.len() >= 3 && args.len() % 2 == 1 => {
                    let depth = bound.len();
                    let pair_count = (args.len() - 1) / 2;
                    stack.push(Step::PopBound(depth));
                    stack.push(Step::Visit(&args[2 * pair_count]));
                    for i in (0..pair_count).rev() {
                        if let Node::NamedVariableKind { name, .. } = &args[2 * i] {
                            stack.push(Step::PushBound(name.as_str()));
                        }
                        stack.push(Step::Visit(&args[2 * i + 1]));
                    }
                }
                Node::FunctionKind {
                    kind: Function::Lambda,
                    args,
                } if !args.is_empty() => {
                    let depth = bound.len();
                    let last = args.len() - 1;
                    stack.push(Step::PopBound(depth));
                    stack.push(Step::Visit(&args[last]));
                    for param in args[..last].iter().rev() {
                        if let Node::NamedVariableKind { name, .. } = param {
                            let clean = name
                                .strip_prefix("_xlop.")
                                .or_else(|| name.strip_prefix("_xlpm."))
                                .unwrap_or(name.as_str());
                            stack.push(Step::PushBound(clean));
                        }
                    }
                }
                Node::FunctionKind { args, .. } => {
                    for arg in args.iter().rev() {
                        stack.push(Step::Visit(arg));
                    }
                }
                Node::LambdaDefKind { parameters, body } => {
                    let depth = bound.len();
                    stack.push(Step::PopBound(depth));
                    stack.push(Step::Visit(body));
                    for param in parameters.iter().rev() {
                        stack.push(Step::PushBound(param.name.as_str()));
                    }
                }
                Node::LambdaCallKind { lambda, args } => {
                    for arg in args.iter().rev() {
                        stack.push(Step::Visit(arg));
                    }
                    stack.push(Step::Visit(lambda));
                }
                Node::OpRangeKind { left, right } => {
                    calls.reads_several |= first_of_several_sheets(left, right)
                        .is_some_and(|sheet| !bound.contains(&sheet));
                    stack.push(Step::Visit(right));
                    stack.push(Step::Visit(left));
                }
                Node::OpConcatenateKind { left, right }
                | Node::OpSumKind { left, right, .. }
                | Node::OpProductKind { left, right, .. }
                | Node::OpPowerKind { left, right }
                | Node::CompareKind { left, right, .. } => {
                    stack.push(Step::Visit(right));
                    stack.push(Step::Visit(left));
                }
                Node::UnaryKind { right: child, .. }
                | Node::ImplicitIntersection { child, .. }
                | Node::SpillRangeOperator { child }
                | Node::ParenthesesKind { child } => {
                    stack.push(Step::Visit(child));
                }
                Node::DefinedNameKind((name, scope, formula)) => {
                    let key = (*scope, name.to_lowercase());
                    if formula_of(names.parsed, &key).is_some() {
                        calls.names.push(key);
                    } else {
                        // A name that is a link has no formula: it reads a sheet that is missing,
                        // or does not parse.
                        let unread = names.unread(&key, formula);
                        calls.reads_link |= unread.reads_link;
                        calls.reads_several |= unread.reads_several;
                        calls.may_call_foreign |= unread.may_call_foreign;
                        calls.unread_names.push(key);
                    }
                }
                Node::WrongReferenceKind {
                    sheet_name: Some(sheet),
                    ..
                }
                | Node::WrongRangeKind {
                    sheet_name: Some(sheet),
                    ..
                } => {
                    calls.reads_link |= is_of_another_workbook(sheet);
                    calls.reads_several |= is_several_sheets(sheet);
                }
                Node::ParseErrorKind { formula, .. } => {
                    calls.unparsed = true;
                    calls.may_call_foreign |= may_call_foreign(formula);
                    calls.reads_several |=
                        ends_over_several_sheets(formula).is_some_and(|ends| !ends.is_empty());
                }
                Node::BooleanKind(_)
                | Node::NumberKind(_)
                | Node::StringKind(_)
                | Node::ReferenceKind { .. }
                | Node::RangeKind { .. }
                | Node::WrongReferenceKind { .. }
                | Node::WrongRangeKind { .. }
                | Node::ArrayKind(_)
                | Node::TableNameKind(_)
                | Node::NamedVariableKind { .. }
                | Node::ErrorKind(_)
                | Node::EmptyArgKind => {}
            },
        }
    }
    calls
}

// Makes the references to another workbook, or to several sheets, of a formula that goes `rows` down
// name the cells they named where it was.
fn hold_unread_references(formula: &mut Node, rows: i32) {
    let mut pending = vec![formula];
    while let Some(node) = pending.pop() {
        if let Node::OpRangeKind { left, right } = node {
            if first_of_several_sheets(left, right).is_some() {
                hold_rows(right, rows);
                continue;
            }
        }
        let Some(leaf) = push_children_mut(node, &mut |child| pending.push(child)) else {
            continue;
        };
        let is_unread = match leaf {
            Node::WrongReferenceKind {
                sheet_name: Some(sheet),
                ..
            }
            | Node::WrongRangeKind {
                sheet_name: Some(sheet),
                ..
            } => is_of_another_workbook(sheet) || is_several_sheets(sheet),
            _ => false,
        };
        if is_unread {
            hold_rows(leaf, rows);
        }
    }
}

fn hold_rows(reference: &mut Node, rows: i32) {
    let hold = |absolute: bool, row: &mut i32| {
        if !absolute {
            *row -= rows;
        }
    };
    match reference {
        Node::ReferenceKind {
            absolute_row, row, ..
        }
        | Node::WrongReferenceKind {
            absolute_row, row, ..
        } => hold(*absolute_row, row),
        Node::RangeKind {
            absolute_row1,
            row1,
            absolute_row2,
            row2,
            ..
        }
        | Node::WrongRangeKind {
            absolute_row1,
            row1,
            absolute_row2,
            row2,
            ..
        } => {
            hold(*absolute_row1, row1);
            hold(*absolute_row2, row2);
        }
        _ => {}
    }
}

// The names of `calls` that `is_marked` tells, and those that call one of them in any chain.
fn names_that_reach(
    calls: &HashMap<NameKey, Calls>,
    callers: &HashMap<&NameKey, Vec<&NameKey>>,
    is_marked: &dyn Fn(&NameKey, &Calls) -> bool,
) -> HashSet<NameKey> {
    let mut reaching = HashSet::new();
    let mut pending: Vec<&NameKey> = calls
        .iter()
        .filter(|(key, found)| is_marked(key, found))
        .map(|(key, _)| key)
        .collect();
    while let Some(key) = pending.pop() {
        if reaching.insert(key.clone()) {
            pending.extend(callers.get(key).into_iter().flatten().copied());
        }
    }
    reaching
}

fn callers_in(calls: &HashMap<NameKey, Calls>) -> HashMap<&NameKey, Vec<&NameKey>> {
    let mut callers: HashMap<&NameKey, Vec<&NameKey>> = HashMap::new();
    for (key, found) in calls {
        for callee in &found.names {
            callers.entry(callee).or_default().push(key);
        }
    }
    callers
}

// The names with a formula a sheet's formulas reach through any chain of calls, each body walked
// once, those among them that reach a function IronCalc does not know, those that reach what
// it does not read, and those that reach what Excel can calculate, a pivot table and what Excel
// may not calculate.
struct NameReach {
    calls: HashMap<NameKey, Calls>,
    tainted: HashSet<NameKey>,
    unread: HashSet<NameKey>,
    left_to_excel: HashSet<NameKey>,
    over_pivot_tables: HashSet<NameKey>,
    foreign: HashSet<NameKey>,
    over_several: HashSet<NameKey>,
}

impl NameReach {
    fn of<'k>(roots: impl Iterator<Item = &'k NameKey>, sheet: u32, names: &Names) -> Self {
        let mut calls: HashMap<NameKey, Calls> = HashMap::new();
        let mut pending: Vec<NameKey> = roots.cloned().collect();
        while let Some(key) = pending.pop() {
            if calls.contains_key(&key) {
                continue;
            }
            let Some((params, body)) = formula_of(names.parsed, &key) else {
                continue;
            };
            let found = calls_in(body, params, sheet, names);
            pending.extend(
                found
                    .names
                    .iter()
                    .filter(|callee| !calls.contains_key(*callee))
                    .cloned(),
            );
            calls.insert(key, found);
        }
        let callers = callers_in(&calls);
        let tainted = names_that_reach(&calls, &callers, &|_, found| found.keeps_cached_value());
        let unread = names_that_reach(&calls, &callers, &|_, found| found.is_unread());
        let over_several = names_that_reach(&calls, &callers, &|_, found| found.reads_several);
        let left_to_excel =
            names_that_reach(&calls, &callers, &|_, found| found.is_left_to_excel());
        let over_pivot_tables =
            names_that_reach(&calls, &callers, &|_, found| found.reads_pivot_table);
        let foreign = names_that_reach(&calls, &callers, &|_, found| found.may_call_foreign);
        NameReach {
            calls,
            tainted,
            unread,
            left_to_excel,
            over_pivot_tables,
            foreign,
            over_several,
        }
    }

    fn keeps_value_of(&self, calls: &Calls) -> bool {
        calls.keeps_cached_value() || calls.names.iter().any(|key| self.tainted.contains(key))
    }

    fn is_unread(&self, calls: &Calls) -> bool {
        calls.is_unread() || calls.names.iter().any(|key| self.unread.contains(key))
    }

    fn is_left_to_excel(&self, calls: &Calls) -> bool {
        calls.is_left_to_excel()
            || calls
                .names
                .iter()
                .any(|key| self.left_to_excel.contains(key))
    }

    fn reads_pivot_table(&self, calls: &Calls) -> bool {
        calls.reads_pivot_table
            || calls
                .names
                .iter()
                .any(|key| self.over_pivot_tables.contains(key))
    }

    fn may_call_foreign(&self, calls: &Calls) -> bool {
        calls.may_call_foreign || calls.names.iter().any(|key| self.foreign.contains(key))
    }

    fn reads_several(&self, calls: &Calls) -> bool {
        calls.reads_several
            || calls
                .names
                .iter()
                .any(|key| self.over_several.contains(key))
    }

    // Those of `names` and the names that read one of them in any chain.
    fn names_over(&self, names: &HashSet<NameKey>) -> HashSet<NameKey> {
        if names.is_empty() {
            return HashSet::new();
        }
        let is_over = |key: &NameKey, found: &Calls| {
            names.contains(key) || found.unread_names.iter().any(|read| names.contains(read))
        };
        let mut over = names_that_reach(&self.calls, &callers_in(&self.calls), &is_over);
        over.extend(names.iter().cloned());
        over
    }

    fn unknown_reached_from<'k>(
        &self,
        roots: impl Iterator<Item = &'k NameKey>,
        reported: &mut BTreeSet<String>,
    ) {
        let mut seen: HashSet<&NameKey> = HashSet::new();
        let mut pending: Vec<&NameKey> = roots.collect();
        while let Some(key) = pending.pop() {
            if !seen.insert(key) {
                continue;
            }
            if let Some(found) = self.calls.get(key) {
                reported.extend(found.unknown.iter().cloned());
                pending.extend(found.names.iter());
            }
        }
    }
}

// The formula of a data table is a call by a name, also when that name is the one of a LAMBDA.
fn may_have_data_tables(parsed: &[(Node, StaticResult)]) -> bool {
    parsed
        .iter()
        .any(|(node, _)| matches!(node, Node::NamedFunctionKind { .. }))
}

// What each formula of a sheet calls, and what those calls reach.
fn calls_of_sheet(
    parsed: &[(Node, StaticResult)],
    sheet: u32,
    names: &Names,
) -> (Vec<Calls>, NameReach) {
    let per_formula: Vec<Calls> = parsed
        .iter()
        .map(|(node, _)| calls_in(node, &[], sheet, names))
        .collect();
    let reach = NameReach::of(per_formula.iter().flat_map(|c| &c.names), sheet, names);
    (per_formula, reach)
}

impl Model<'_> {
    fn names_as_written(&self) -> Names<'_> {
        Names::new(
            &self.parsed_defined_names,
            &self.workbook.defined_names,
            &self.workbook.worksheets,
        )
    }

    /// Which of `formulas`, of the sheet, lead to a function that is not known here, to another
    /// workbook or to several sheets or areas at once, themselves or through names, by index:
    /// opening a file keeps the value it holds for them. Each name is looked at once.
    pub fn formulas_that_keep_file_values(
        &self,
        sheet: u32,
        formulas: &[(Node, StaticResult)],
    ) -> HashSet<i32> {
        let (per_formula, reach) = calls_of_sheet(formulas, sheet, &self.names_as_written());
        (0i32..)
            .zip(&per_formula)
            .filter(|(_, calls)| reach.keeps_value_of(calls))
            .map(|(index, _)| index)
            .collect()
    }

    /// The formulas that Excel can calculate and the evaluation here does not, over several sheets
    /// or areas at once or with a function of Excel that is not known here, whatever their cells
    /// show, and the data tables. Nothing when another cell keeps the value of a formula that Excel
    /// may not calculate either, as one with a function of an add-in: asked to, it would lose it.
    pub fn left_to_excel(&self) -> LeftToExcel {
        let names = self.names_as_written();
        let mut left = LeftToExcel::Nothing;
        for ((sheet, worksheet), parsed) in (0u32..)
            .zip(&self.workbook.worksheets)
            .zip(&self.parsed_formulas)
        {
            let (per_formula, reach) = calls_of_sheet(parsed, sheet, &names);
            let matters =
                |calls: &Calls| reach.is_left_to_excel(calls) || reach.may_call_foreign(calls);
            if !per_formula.iter().any(matters) && !may_have_data_tables(parsed) {
                continue;
            }
            for (_, _, cell) in worksheet.sheet_data.iter() {
                // By the cell, as Excel does not know the function in any other formula.
                if cell.data_table().is_some() {
                    left = left.max(LeftToExcel::Formulas);
                    continue;
                }
                let index = cell
                    .get_formula()
                    .and_then(|index| usize::try_from(index).ok());
                let Some(calls) = index.and_then(|index| per_formula.get(index)) else {
                    continue;
                };
                let keeps_value = cell.is_cached_value() && !cell.is_circular_value();
                if keeps_value && reach.may_call_foreign(calls) {
                    return LeftToExcel::Nothing;
                }
                if keeps_value && reach.reads_pivot_table(calls) {
                    left = LeftToExcel::FormulasOverPivotTables;
                } else if reach.is_left_to_excel(calls) {
                    left = left.max(LeftToExcel::Formulas);
                }
            }
        }
        left
    }

    /// The formula of a cell for the row it moves to together with the value it keeps: as
    /// [Model::extend_to()], but its references to another workbook or to several sheets stay, as
    /// the value came from the cells they name.
    pub(crate) fn formula_moved_with_kept_value(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
        target_row: i32,
    ) -> Result<String, String> {
        let mut formula = self
            .parsed_formula_node(sheet, row, column)
            .ok_or("The cell has no formula")?
            .clone();
        hold_unread_references(&mut formula, target_row - row);
        let target = CellReferenceRC {
            sheet: self.workbook.worksheet(sheet)?.get_name(),
            row: target_row,
            column,
        };
        Ok(format!(
            "={}",
            to_localized_string(&formula, &target, self.locale, self.language)
        ))
    }

    // The cells that keep a value of the file which their formula now gives by itself, as a name
    // no longer leads it to a function that is not known, and those whose formula reads several
    // sheets and lost what `losses` tells, itself or in a name: no value is known for what is left.
    // With each array come the cells it fills.
    pub(crate) fn cells_with_outdated_values(&self, losses: &SheetLosses) -> Vec<(u32, i32, i32)> {
        let names = self.names_as_written();
        let changed_names = self.names_changed_by(losses);
        let mut outdated = Vec::new();
        for ((sheet, worksheet), parsed) in (0u32..)
            .zip(&self.workbook.worksheets)
            .zip(&self.parsed_formulas)
        {
            let kept: Vec<(i32, i32, i32)> = worksheet
                .sheet_data
                .iter()
                .filter(|(_, _, cell)| cell.is_cached_value() && !cell.is_circular_value())
                .filter(|(_, _, cell)| cell.data_table().is_none())
                .filter_map(|(row, column, cell)| Some((row, column, cell.get_formula()?)))
                .collect();
            if kept.is_empty() {
                continue;
            }
            let (per_formula, reach) = calls_of_sheet(parsed, sheet, &names);
            let over_changed = reach.names_over(&changed_names);
            let calls_of = |formula: i32| {
                let formula = usize::try_from(formula).ok()?;
                per_formula.get(formula)
            };
            let released: HashSet<(i32, i32)> = kept
                .into_iter()
                .filter(|(row, column, formula)| {
                    let Some(calls) = calls_of(*formula) else {
                        return false;
                    };
                    // The formula it had is still in the list, and tells of an end that is gone.
                    let before = losses
                        .formula_before(sheet, *row, *column)
                        .and_then(calls_of);
                    let mut read = calls.names.iter().chain(&calls.unread_names);
                    !reach.keeps_value_of(calls)
                        || before.is_some_and(|before| {
                            reach.reads_several(before) || reach.reads_several(calls)
                        })
                        || (reach.reads_several(calls)
                            && read.any(|name| over_changed.contains(name)))
                })
                .map(|(row, column, _)| (row, column))
                .collect();
            if released.is_empty() {
                continue;
            }
            outdated.extend(
                worksheet
                    .sheet_data
                    .iter()
                    .filter(|(row, column, cell)| {
                        released.contains(&cell.spill_anchor().unwrap_or((*row, *column)))
                    })
                    .map(|(row, column, _)| (sheet, row, column)),
            );
        }
        outdated
    }

    fn names_changed_by(&self, losses: &SheetLosses) -> HashSet<NameKey> {
        let key_of = |lost: &LostName| {
            let scope = match lost.sheet_id {
                Some(id) => Some(self.get_sheet_index_by_sheet_id(id)?),
                None => None,
            };
            Some((scope, lost.name.to_lowercase()))
        };
        losses.names.iter().filter_map(key_of).collect()
    }

    pub(crate) fn apply_unknown_function_cells(&mut self, open: UnknownFunctionOpen) {
        let mut reported = BTreeSet::new();
        let mut unparsed_formulas = 0;
        let mut data_tables = 0;
        let mut keeps_file_values = false;
        // Borrowed apart from the sheets, whose cells change below.
        let names = Names::new(
            &self.parsed_defined_names,
            &self.workbook.defined_names,
            &self.workbook.worksheets,
        );
        for (sheet_index, (worksheet, parsed)) in self
            .workbook
            .worksheets
            .iter_mut()
            .zip(&self.parsed_formulas)
            .enumerate()
        {
            if parsed.is_empty() {
                continue;
            }
            let sheet = sheet_index as u32;
            let (per_formula, reach) = calls_of_sheet(parsed, sheet, &names);
            let keeps_values = per_formula.iter().any(|calls| reach.keeps_value_of(calls));
            if !keeps_values && !may_have_data_tables(parsed) {
                continue;
            }
            keeps_file_values |= keeps_values;
            let mut kept_roots: HashSet<&NameKey> = HashSet::new();
            for (_, _, cell) in worksheet.sheet_data.iter_mut() {
                let Some(formula_index) = cell.get_formula() else {
                    continue;
                };
                if cell.data_table().is_some() {
                    if let Some(value) = cell.formula_value_mut() {
                        value.freeze();
                    }
                    data_tables += 1;
                    keeps_file_values = true;
                    continue;
                }
                let Some(calls) = usize::try_from(formula_index)
                    .ok()
                    .and_then(|idx| per_formula.get(idx))
                else {
                    continue;
                };
                if !reach.keeps_value_of(calls) {
                    continue;
                }
                let kept = match open {
                    UnknownFunctionOpen::Freeze => {
                        cell.formula_value_mut().is_some_and(FormulaValue::freeze)
                    }
                    UnknownFunctionOpen::Preserve => cell.is_cached_value(),
                };
                if kept {
                    reported.extend(calls.unknown.iter().cloned());
                    unparsed_formulas += usize::from(reach.is_unread(calls));
                    kept_roots.extend(calls.names.iter());
                }
            }
            reach.unknown_reached_from(kept_roots.into_iter(), &mut reported);
        }
        self.unknown_functions = reported.into_iter().collect();
        self.unparsed_formulas = unparsed_formulas;
        self.data_tables = data_tables;
        self.keeps_file_values = keeps_file_values;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use crate::{
        cell::CellValue,
        cf_types::{CfRule, ConditionalFormatting},
        expressions::token::Error,
        types::{Cell, CellType, DefinedName, FormulaValue},
        LeftToExcel, Model, UserModel,
    };

    fn workbook_with_unknown_functions() -> crate::types::Workbook {
        let mut seed = Model::new_empty("unknown", "en", "UTC", "en").unwrap();
        seed.set_user_input(0, 1, 1, "10".to_string()).unwrap();
        seed.set_user_input(0, 1, 2, "=_xlfn.COPILOT(\"x\",A1)".to_string())
            .unwrap();
        seed.set_user_input(0, 1, 3, "=BDP(\"IBM US Equity\",\"PX_LAST\")".to_string())
            .unwrap();
        seed.set_user_input(0, 1, 4, "=CIQ(\"IBM\",\"IQ_REV\")".to_string())
            .unwrap();
        seed.set_user_input(0, 1, 5, "=MYFLAG(A1)".to_string())
            .unwrap();
        seed.set_user_input(0, 1, 6, "=C1*2".to_string()).unwrap();
        seed.set_user_input(0, 1, 7, "=UNCACHED_FN(1)".to_string())
            .unwrap();
        seed.set_user_input(0, 2, 1, "=LET(f,LAMBDA(x,x+1),f(5))".to_string())
            .unwrap();
        seed.new_defined_name("MyDouble", None, "=LAMBDA(x,x*2)")
            .unwrap();
        seed.set_user_input(0, 2, 2, "=MyDouble(6)".to_string())
            .unwrap();

        let mut book = seed.workbook;
        let sheet = &mut book.worksheets[0];
        let set_cached =
            |sheet: &mut crate::types::Worksheet, row: i32, col: i32, value: FormulaValue| {
                let cell = sheet.sheet_data.get_mut(row, col).unwrap();
                *cell.formula_value_mut().unwrap() = value;
            };
        set_cached(sheet, 1, 2, FormulaValue::Text("Summary".to_string()));
        set_cached(sheet, 1, 3, FormulaValue::Number(185.5));
        set_cached(
            sheet,
            1,
            4,
            FormulaValue::error(Error::NA, "Sheet1!D1".to_string(), "#N/A".to_string()),
        );
        set_cached(sheet, 1, 5, FormulaValue::Boolean(true));
        set_cached(sheet, 1, 7, FormulaValue::Unevaluated);
        book
    }

    #[test]
    fn unknown_functions_keep_cached_values_across_recalculations() {
        let mut model = Model::from_workbook(workbook_with_unknown_functions(), "en").unwrap();
        assert_eq!(
            model.unknown_functions(),
            &["BDP", "CIQ", "COPILOT", "MYFLAG"]
        );
        model.evaluate_opened().unwrap();

        assert_eq!(
            model.get_cell_value_by_index(0, 1, 2).unwrap(),
            CellValue::String("Summary".to_string())
        );
        assert_eq!(model.get_cell_type(0, 1, 2).unwrap(), CellType::Text);
        assert_eq!(
            model.get_cell_value_by_index(0, 1, 3).unwrap(),
            CellValue::Number(185.5)
        );
        assert_eq!(model.get_cell_type(0, 1, 3).unwrap(), CellType::Number);
        assert_eq!(
            model.get_cell_value_by_index(0, 1, 4).unwrap(),
            CellValue::String("#N/A".to_string())
        );
        assert_eq!(model.get_cell_type(0, 1, 4).unwrap(), CellType::ErrorValue);
        assert_eq!(
            model.get_cell_value_by_index(0, 1, 5).unwrap(),
            CellValue::Boolean(true)
        );
        assert_eq!(
            model.get_cell_type(0, 1, 5).unwrap(),
            CellType::LogicalValue
        );
        assert_eq!(
            model.get_cell_value_by_index(0, 1, 6).unwrap(),
            CellValue::Number(371.0)
        );
        // Uncached unknown function still evaluates to #NAME?.
        assert_eq!(model.get_formatted_cell_value(0, 1, 7).unwrap(), "#NAME?");
        // LET-bound and defined-name LAMBDAs evaluate normally.
        assert_eq!(
            model.get_cell_value_by_index(0, 2, 1).unwrap(),
            CellValue::Number(6.0)
        );
        assert_eq!(
            model.get_cell_value_by_index(0, 2, 2).unwrap(),
            CellValue::Number(12.0)
        );

        // Editing a precedent and re-evaluating in full never overwrites the kept values.
        model.set_user_input(0, 1, 1, "99".to_string()).unwrap();
        model.evaluate();
        assert_eq!(
            model.get_cell_value_by_index(0, 1, 2).unwrap(),
            CellValue::String("Summary".to_string())
        );
        assert_eq!(
            model.get_cell_value_by_index(0, 1, 3).unwrap(),
            CellValue::Number(185.5)
        );
        assert_eq!(
            model.get_cell_value_by_index(0, 1, 6).unwrap(),
            CellValue::Number(371.0)
        );
    }

    #[test]
    fn editing_and_undoing_restores_cached_value_and_not_recalculable_state() {
        let mut model = Model::from_workbook(workbook_with_unknown_functions(), "en").unwrap();
        model.evaluate_opened().unwrap();
        let mut user = UserModel::from_model(model);

        // Replacing the BDP cell replaces its value and updates dependents.
        user.set_user_input(0, 1, 3, "5").unwrap();
        assert_eq!(user.get_formatted_cell_value(0, 1, 3).unwrap(), "5");
        assert_eq!(user.get_formatted_cell_value(0, 1, 6).unwrap(), "10");

        // Undoing brings back both the kept cached value and the not-recalculable state.
        user.undo().unwrap();
        assert_eq!(user.get_formatted_cell_value(0, 1, 3).unwrap(), "185.5");
        assert_eq!(user.get_formatted_cell_value(0, 1, 6).unwrap(), "371");
        assert!(user
            .get_model()
            .workbook
            .worksheet(0)
            .unwrap()
            .cell(1, 3)
            .is_some_and(Cell::is_cached_value));

        // A later edit and full evaluation still keep the restored cached value.
        user.set_user_input(0, 1, 1, "42").unwrap();
        user.evaluate();
        assert_eq!(user.get_formatted_cell_value(0, 1, 3).unwrap(), "185.5");
        assert_eq!(user.get_formatted_cell_value(0, 1, 6).unwrap(), "371");

        // Entering a new formula with an unknown function evaluates to #NAME? as before.
        user.set_user_input(0, 3, 1, "=BDP(\"AAPL\",\"PX_LAST\")")
            .unwrap();
        assert_eq!(user.get_formatted_cell_value(0, 3, 1).unwrap(), "#NAME?");
    }

    #[test]
    fn moving_cells_keeps_cached_value_and_not_recalculable_state() {
        let mut model = Model::from_workbook(workbook_with_unknown_functions(), "en").unwrap();
        model.evaluate_opened().unwrap();

        model.insert_rows(0, 1, 1).unwrap();
        model.evaluate();

        assert_eq!(
            model.get_cell_value_by_index(0, 2, 3).unwrap(),
            CellValue::Number(185.5)
        );
        assert!(model
            .workbook
            .worksheet(0)
            .unwrap()
            .cell(2, 3)
            .is_some_and(Cell::is_cached_value));
        assert_eq!(
            model.get_cell_value_by_index(0, 2, 6).unwrap(),
            CellValue::Number(371.0)
        );
    }

    #[test]
    fn restoring_with_history_keeps_cached_cells_without_freezing_new_unknowns() {
        let mut model = Model::from_workbook(workbook_with_unknown_functions(), "en").unwrap();
        model.evaluate_opened().unwrap();
        let mut user = UserModel::from_model(model);
        user.set_user_input(0, 3, 1, "=NEWFN(1)").unwrap();
        assert_eq!(user.get_formatted_cell_value(0, 3, 1).unwrap(), "#NAME?");

        let bytes = user.to_bytes_with_history().unwrap();
        let restored = UserModel::from_bytes_with_history(&bytes, "en").unwrap();

        assert_eq!(
            restored.unknown_functions(),
            &["BDP", "CIQ", "COPILOT", "MYFLAG"]
        );
        assert!(restored
            .get_model()
            .workbook
            .worksheet(0)
            .unwrap()
            .cell(1, 3)
            .is_some_and(Cell::is_cached_value));
        assert!(!restored
            .get_model()
            .workbook
            .worksheet(0)
            .unwrap()
            .cell(3, 1)
            .is_some_and(Cell::is_cached_value));
        assert_eq!(restored.get_formatted_cell_value(0, 1, 3).unwrap(), "185.5");
        assert_eq!(
            restored.get_formatted_cell_value(0, 3, 1).unwrap(),
            "#NAME?"
        );
    }

    // A workbook whose cells hold the formulas with the cached values a file would give them.
    fn book_with_cached(
        names: &[(&str, &str)],
        cells: &[(i32, i32, &str, FormulaValue)],
    ) -> crate::types::Workbook {
        let mut seed = Model::new_empty("cached", "en", "UTC", "en").unwrap();
        seed.set_user_input(0, 10, 1, "4".to_string()).unwrap();
        for (name, formula) in names {
            seed.new_defined_name(name, None, formula).unwrap();
        }
        with_cached(seed, cells)
    }

    fn with_cached(
        mut seed: Model,
        cells: &[(i32, i32, &str, FormulaValue)],
    ) -> crate::types::Workbook {
        for (row, column, formula, _) in cells {
            seed.set_user_input(0, *row, *column, formula.to_string())
                .unwrap();
        }
        let mut book = seed.workbook;
        for (row, column, _, value) in cells {
            let cell = book.worksheets[0]
                .sheet_data
                .get_mut(*row, *column)
                .unwrap();
            *cell.formula_value_mut().unwrap() = value.clone();
        }
        book
    }

    fn is_cached(model: &Model, row: i32, column: i32) -> bool {
        model
            .workbook
            .worksheet(0)
            .unwrap()
            .cell(row, column)
            .is_some_and(Cell::is_cached_value)
    }

    #[test]
    fn a_lambda_name_whose_body_calls_an_unknown_function_keeps_the_cached_value() {
        let book = book_with_cached(
            &[
                ("MyFn", "=LAMBDA(x,BDP(x))"),
                ("Outer", "=LAMBDA(x,MyFn(x)+1)"),
                ("Fact", "=LAMBDA(n,IF(n<=1,1,n*Fact(n-1)))"),
                ("Ping", "=LAMBDA(n,IF(n>0,Pong(n-1),BDQ(n)))"),
                ("Pong", "=LAMBDA(n,Ping(n))"),
            ],
            &[
                (1, 1, "=MyFn(1)", FormulaValue::Number(42.0)),
                (2, 1, "=Outer(1)", FormulaValue::Number(43.0)),
                (3, 1, "=Fact(A10)", FormulaValue::Number(1.0)),
                (4, 1, "=MAP(A10,MyFn)", FormulaValue::Number(44.0)),
                (5, 1, "=Ping(1)", FormulaValue::Number(5.0)),
            ],
        );
        let mut model = Model::from_workbook(book, "en").unwrap();
        assert_eq!(model.unknown_functions(), &["BDP", "BDQ"]);
        model.evaluate_opened().unwrap();

        assert!(is_cached(&model, 1, 1));
        assert!(is_cached(&model, 2, 1));
        assert!(is_cached(&model, 4, 1));
        assert_eq!(model.get_formatted_cell_value(0, 1, 1).unwrap(), "42");
        assert_eq!(model.get_formatted_cell_value(0, 2, 1).unwrap(), "43");
        assert_eq!(model.get_formatted_cell_value(0, 4, 1).unwrap(), "44");
        // A recursive LAMBDA that only calls known functions is evaluated as before.
        assert!(!is_cached(&model, 3, 1));
        // Names that call each other in a loop are walked once each, and reach BDQ.
        assert!(is_cached(&model, 5, 1));
        assert_eq!(model.get_formatted_cell_value(0, 5, 1).unwrap(), "5");
    }

    #[test]
    fn forecast_ets_stubs_and_xll_add_in_calls_keep_their_cached_values() {
        let book = book_with_cached(
            &[],
            &[
                (
                    1,
                    1,
                    "=FORECAST.ETS(A10,A10:A12,A10:A12)",
                    FormulaValue::Number(7.5),
                ),
                (
                    2,
                    1,
                    "=_xll.BDP(\"IBM\",\"PX_LAST\")",
                    FormulaValue::Number(185.5),
                ),
            ],
        );
        let mut model = Model::from_workbook(book, "en").unwrap();
        assert_eq!(model.unknown_functions(), &["BDP", "FORECAST.ETS"]);
        model.evaluate_opened().unwrap();
        assert!(is_cached(&model, 1, 1));
        assert_eq!(model.get_formatted_cell_value(0, 1, 1).unwrap(), "7.5");
        assert!(is_cached(&model, 2, 1));
        assert_eq!(model.get_formatted_cell_value(0, 2, 1).unwrap(), "185.5");
    }

    #[test]
    fn formulas_that_read_another_workbook_keep_their_cached_values() {
        let mut book = book_with_cached(
            &[],
            &[
                (1, 1, "=[1]Sheet1!A1", FormulaValue::Number(1.5)),
                (2, 1, "='[1]My Sheet'!A1*2+A10", FormulaValue::Number(7.0)),
                (3, 1, "=SUM([1]Sheet1!A1:A3)", FormulaValue::Number(9.0)),
                (4, 1, "=Price", FormulaValue::Number(3.0)),
                (5, 1, "=Both+1", FormulaValue::Number(8.0)),
                (6, 1, "=Far", FormulaValue::Text("far".to_string())),
                (7, 1, "=A1*1260", FormulaValue::Number(0.0)),
                (
                    8,
                    1,
                    "='[1]My Sheet'!B1",
                    FormulaValue::error(Error::NA, "Sheet1!A8".to_string(), "#N/A".to_string()),
                ),
                (9, 1, "=Missing!A1", FormulaValue::Number(5.0)),
            ],
        );
        for (name, formula) in [
            ("Price", "'[1]My Sheet'!$A$1"),
            ("Both", "SUM(Price,1)"),
            ("Far", "[1]!Rate"),
        ] {
            book.defined_names.push(DefinedName {
                name: name.to_string(),
                formula: formula.to_string(),
                sheet_id: None,
                attributes: Vec::new(),
            });
        }
        let mut model = Model::from_workbook(book, "en").unwrap();
        assert!(model.unknown_functions().is_empty());
        model.evaluate_opened().unwrap();
        // A cell the formulas read changes, and they are not calculated without the link.
        model.set_user_input(0, 10, 1, "5".to_string()).unwrap();
        model.evaluate();
        // A sheet of this workbook that is missing is an error of the formula, not a link.
        let shown = ["1.5", "7", "9", "3", "8", "far", "1890", "#N/A", "#REF!"];
        for (row, text) in (1..).zip(shown) {
            assert_eq!(
                model.get_formatted_cell_value(0, row, 1).unwrap(),
                text,
                "A{row}"
            );
            assert_eq!(is_cached(&model, row, 1), !matches!(row, 7 | 9), "A{row}");
        }

        let mut user = UserModel::from_model(model);
        user.update_defined_name("Price", None, "Price", None, "Sheet1!$A$10")
            .unwrap();
        assert_eq!(user.get_formatted_cell_value(0, 4, 1).unwrap(), "5");
        assert_eq!(user.get_formatted_cell_value(0, 5, 1).unwrap(), "7");
        user.undo().unwrap();
        assert_eq!(user.get_formatted_cell_value(0, 4, 1).unwrap(), "3");
        assert_eq!(user.get_formatted_cell_value(0, 5, 1).unwrap(), "8");

        user.insert_rows(0, 1, 1).unwrap();
        for (row, text) in (2..).zip(shown) {
            assert_eq!(user.get_formatted_cell_value(0, row, 1).unwrap(), text);
        }
        // The cells of the other workbook stay, and those of this one move.
        for (row, formula) in [
            (2, "=[1]Sheet1!A1"),
            (3, "='[1]My Sheet'!A1*2+A11"),
            (4, "=SUM([1]Sheet1!A1:A3)"),
        ] {
            let moved = user.get_model().get_cell_formula(0, row, 1).unwrap();
            assert_eq!(moved.as_deref(), Some(formula));
        }

        // A typed formula has no value of the file to keep.
        user.set_user_input(0, 2, 1, "=[1]Sheet1!A1").unwrap();
        assert_eq!(user.get_formatted_cell_value(0, 2, 1).unwrap(), "#REF!");
        user.undo().unwrap();
        assert_eq!(user.get_formatted_cell_value(0, 8, 1).unwrap(), "1890");
    }

    // A book opened from a file that stores a 5 for each of `formulas`.
    fn opened_with(formulas: &[&str]) -> Model<'static> {
        let mut seed = Model::new_empty("left", "en", "UTC", "en").unwrap();
        seed.add_sheet("Sheet2").unwrap();
        let cells: Vec<_> = (1..)
            .zip(formulas)
            .map(|(row, formula)| (row, 1, *formula, FormulaValue::Number(5.0)))
            .collect();
        let mut book = with_cached(seed, &cells);
        for (name, formula) in [
            ("Twice", "SUM(Sheet1:Sheet2!$B$1)*2"),
            ("Over", "Twice+1"),
            ("Areas", "Sheet1!$B$1,Sheet1!$C$1:$C$2"),
            ("Added", "MYADDIN(1)+1"),
            ("Amount", "GETPIVOTDATA(\"Sum\",Sheet1!$C$1)"),
        ] {
            book.defined_names.push(DefinedName {
                name: name.to_string(),
                formula: formula.to_string(),
                sheet_id: None,
                attributes: Vec::new(),
            });
        }
        let mut model = Model::from_workbook(book, "en").unwrap();
        model.evaluate_opened().unwrap();
        model
    }

    #[test]
    fn formulas_left_to_excel_are_told() {
        for formula in [
            "=SUM(Sheet1:Sheet2!B1)",
            "=Twice",
            "=Over",
            "=SUM(Areas)",
            "=AGGREGATE(9,6,B1:B2)",
            "=_xlfn.AGGREGATE(9,6,B1:B2)",
            "=PHONETIC(B1)",
            "=FORECAST.ETS(3,B1:B2,C1:C2)",
        ] {
            let mut model = opened_with(&[formula, "=B1*2"]);
            assert_eq!(model.left_to_excel(), LeftToExcel::Formulas, "{formula}");
            model.set_user_input(0, 1, 1, "5".to_string()).unwrap();
            assert_eq!(model.left_to_excel(), LeftToExcel::Nothing, "{formula}");
        }
        for formula in ["=B1*2", "=[1]Sheet1!A1", "=SUM(B1:B2 B2:B3)"] {
            let model = opened_with(&[formula]);
            assert_eq!(model.left_to_excel(), LeftToExcel::Nothing, "{formula}");
        }
    }

    #[test]
    fn formulas_excel_may_not_know_are_not_left_to_it() {
        let several = "=SUM(Sheet1:Sheet2!B1)";
        let over_pivot = "=GETPIVOTDATA(\"Sum\",C1)";
        for formula in [
            "=MYADDIN(1)",
            "=Added",
            "=_xll.MYADDIN(1)",
            "=RTD(\"server\",,\"topic\")",
            "=SUM(B1:B2 B2:B3)+MYADDIN(1)",
            "=SUM(B1:B2 B2:B3)+GETPIVOTDATA(\"Sum\",C1)",
        ] {
            for formulas in [&[formula][..], &[formula, several], &[formula, over_pivot]] {
                let left = opened_with(formulas).left_to_excel();
                assert_eq!(left, LeftToExcel::Nothing, "{formulas:?}");
            }
        }
        // Typed here, it keeps no value that could be lost.
        let mut model = opened_with(&[several]);
        model
            .set_user_input(0, 2, 1, "=MYADDIN(1)".to_string())
            .unwrap();
        model.evaluate();
        assert_eq!(model.left_to_excel(), LeftToExcel::Formulas);
    }

    #[test]
    fn a_kept_value_of_a_pivot_table_is_told_apart() {
        let over_pivot = "=GETPIVOTDATA(\"Sum\",C1)";
        let several = "=SUM(Sheet1:Sheet2!B1)";
        for formulas in [
            &[over_pivot][..],
            &[over_pivot, several],
            &[several, over_pivot],
            &["=Amount"],
            &["=IFERROR(getpivotdata(\"Sum\",C1),0)"],
        ] {
            let left = opened_with(formulas).left_to_excel();
            assert_eq!(left, LeftToExcel::FormulasOverPivotTables, "{formulas:?}");
        }
        // Typed here, it keeps no value that could be lost.
        let mut model = opened_with(&[]);
        model
            .set_user_input(0, 1, 1, over_pivot.to_string())
            .unwrap();
        model.evaluate();
        assert_eq!(model.left_to_excel(), LeftToExcel::Formulas);
    }

    #[test]
    fn formulas_that_read_several_sheets_or_areas_at_once_keep_their_cached_values() {
        let mut seed = Model::new_empty("several", "en", "UTC", "en").unwrap();
        for name in ["Sheet2", "My Sheet"] {
            seed.add_sheet(name).unwrap();
        }
        let mut book = with_cached(
            seed,
            &[
                (1, 1, "=SUM(Sheet1:Sheet2!B1)", FormulaValue::Number(11.0)),
                (
                    2,
                    1,
                    "=SUM('Sheet1:My Sheet'!B1:B2)+A10",
                    FormulaValue::Number(7.0),
                ),
                (3, 1, "=Twice", FormulaValue::Number(22.0)),
                (4, 1, "=SUM(Span)", FormulaValue::Number(111.0)),
                (5, 1, "=INDEX(Areas,1,1,2)", FormulaValue::Number(8.0)),
                // Sheets called as cells and as columns, in a text that does not parse.
                (6, 1, "=SUM(Q1:Q4!B1)", FormulaValue::Number(5.0)),
                (7, 1, "=SUM(Jan:Dec!B1)", FormulaValue::Number(6.0)),
                (8, 1, "=A1*2", FormulaValue::Number(0.0)),
                // A variable, and not a sheet, before the colon.
                (
                    9,
                    1,
                    "=LET(first,B1,SUM(first:Sheet1!C1))",
                    FormulaValue::Number(9.0),
                ),
            ],
        );
        for (name, formula) in [
            ("Twice", "SUM(Sheet1:Sheet2!$B$1)*2"),
            ("Span", "'Sheet1:My Sheet'!$B$1"),
            ("Areas", "Sheet1!$B$1,Sheet1!$C$1:$C$2"),
        ] {
            book.defined_names.push(DefinedName {
                name: name.to_string(),
                formula: formula.to_string(),
                sheet_id: None,
                attributes: Vec::new(),
            });
        }
        let mut model = Model::from_workbook(book, "en").unwrap();
        assert!(model.unknown_functions().is_empty());
        assert_eq!(model.unparsed_formulas(), 7);
        model.evaluate_opened().unwrap();
        for row in 1..=9 {
            assert_eq!(is_cached(&model, row, 1), row <= 7, "A{row}");
        }

        // A row that moves up takes the value with it, so the formula names the same cells.
        for (row, moved) in [
            (1, "=SUM(Sheet1:Sheet2!B1)"),
            (2, "=SUM('Sheet1:My Sheet'!B1:B2)+A11"),
        ] {
            let formula = model.formula_moved_with_kept_value(0, row, 1, row + 1);
            assert_eq!(formula.as_deref(), Ok(moved));
        }

        // As with a function that is not known, an edit of a cell they read changes nothing.
        let mut user = UserModel::from_model(model);
        user.set_user_input(1, 1, 2, "1000").unwrap();
        user.set_user_input(0, 10, 1, "5").unwrap();
        let shown = ["11", "7", "22", "111", "8", "5", "6", "22"];
        let assert_shown = |user: &UserModel| {
            for (row, text) in (1..).zip(shown) {
                let value = user.get_formatted_cell_value(0, row, 1).unwrap();
                assert_eq!(value, text, "A{row}");
            }
        };
        assert_shown(&user);
        user.evaluate();
        assert_shown(&user);

        // A typed formula has no value of the file to keep, whatever the cell held.
        user.set_user_input(0, 1, 1, "=SUM(Sheet1:Sheet2!B2)")
            .unwrap();
        for row in [1, 8] {
            let value = user.get_formatted_cell_value(0, row, 1).unwrap();
            assert_eq!(value, "#NAME?", "A{row}");
        }
        user.undo().unwrap();
        assert_shown(&user);
        assert!(is_cached(user.get_model(), 1, 1));
    }

    fn book_over_several_sheets() -> UserModel<'static> {
        let mut seed = Model::new_empty("sheets", "en", "UTC", "en").unwrap();
        for name in ["First", "Inside", "Last", "My Sheet"] {
            seed.add_sheet(name).unwrap();
        }
        let value = |number: i32| FormulaValue::Number(f64::from(number));
        let mut book = with_cached(
            seed,
            &[
                (1, 1, "=SUM(First:Last!B9)", value(1)),
                (2, 1, "=SUM(First:Last!$A9:B$12)", value(2)),
                (3, 1, "=SUM(First:Last!$B:$B)", value(3)),
                (4, 1, "=SUM('First:My Sheet'!B9)", value(4)),
                (5, 1, "=Twice", value(5)),
                (6, 1, "=SUM(Span)", value(6)),
            ],
        );
        for (name, formula) in [
            ("Twice", "SUM(First:Last!$B$9)*2"),
            ("Span", "'First:My Sheet'!$B$9"),
        ] {
            book.defined_names.push(DefinedName {
                name: name.to_string(),
                formula: formula.to_string(),
                sheet_id: None,
                attributes: Vec::new(),
            });
        }
        let mut model = Model::from_workbook(book, "en").unwrap();
        model.evaluate_opened().unwrap();
        UserModel::from_model(model)
    }

    // The cells of `book_over_several_sheets`, with its first formula in the row `first`.
    fn assert_as_opened_from(user: &UserModel, first: i32, edit: &str) {
        let texts = [
            "=SUM(First:Last!B9)",
            "=SUM(First:Last!$A9:B$12)",
            "=SUM(First:Last!$B:$B)",
            "=SUM('First:My Sheet'!B9)",
            "=Twice",
            "=SUM(Span)",
        ];
        let model = user.get_model();
        for ((row, number), text) in (first..).zip(1..).zip(texts) {
            let formula = model.get_cell_formula(0, row, 1).unwrap();
            assert_eq!(formula.as_deref(), Some(text), "{edit}");
            let value = user.get_formatted_cell_value(0, row, 1).unwrap();
            assert_eq!(value, number.to_string(), "{edit}: {text}");
            assert!(is_cached(model, row, 1), "{edit}: {text}");
        }
        let names = &model.workbook.defined_names;
        assert_eq!(names[0].formula, "SUM(First:Last!$B$9)*2", "{edit}");
        assert_eq!(names[1].formula, "'First:My Sheet'!$B$9", "{edit}");
    }

    fn cut_cell(user: &mut UserModel, sheet: u32, from: (i32, i32), to: (i32, i32)) {
        user.set_selected_sheet(sheet).unwrap();
        user.set_selected_cell(from.0, from.1).unwrap();
        let copied = user.copy_to_clipboard().unwrap();
        user.set_selected_cell(to.0, to.1).unwrap();
        let range = (from.0, from.1, from.0, from.1);
        user.paste_from_clipboard(sheet, range, &copied.data, true)
            .unwrap();
    }

    #[test]
    fn a_reference_over_several_sheets_stays_when_cells_of_one_of_them_move() {
        type Edit = fn(&mut UserModel, u32);
        let edits: [(&str, Edit); 7] = [
            ("insert rows", |user, sheet| {
                user.insert_rows(sheet, 5, 2).unwrap();
            }),
            ("delete a row", |user, sheet| {
                user.delete_rows(sheet, 9, 1).unwrap();
            }),
            ("insert a column", |user, sheet| {
                user.insert_columns(sheet, 1, 1).unwrap();
            }),
            ("delete a column", |user, sheet| {
                user.delete_columns(sheet, 2, 1).unwrap();
            }),
            ("move a row", |user, sheet| {
                user.move_rows_action(sheet, 9, 1, 3).unwrap();
            }),
            ("cut the cell", |user, sheet| {
                cut_cell(user, sheet, (9, 2), (20, 5));
            }),
            ("cut over the cell", |user, sheet| {
                cut_cell(user, sheet, (20, 5), (9, 2));
            }),
        ];
        let mut user = book_over_several_sheets();
        for sheet in 1..=4 {
            user.set_user_input(sheet, 9, 2, "3").unwrap();
            user.set_user_input(sheet, 20, 5, "4").unwrap();
        }
        assert_as_opened_from(&user, 1, "opened");
        for sheet in 1..=4 {
            for (name, edit) in edits {
                let name = format!("{name} on the sheet {sheet}");
                edit(&mut user, sheet);
                assert_as_opened_from(&user, 1, &name);
                user.undo().unwrap();
                assert_as_opened_from(&user, 1, &name);
                user.redo().unwrap();
                assert_as_opened_from(&user, 1, &name);
                user.undo().unwrap();
            }
        }
        // The formulas move, and name the same cells from where they are then.
        user.insert_rows(0, 1, 2).unwrap();
        assert_as_opened_from(&user, 3, "the formulas move");
        user.undo().unwrap();
        assert_as_opened_from(&user, 1, "the formulas move back");
    }

    #[test]
    fn a_reference_over_several_sheets_stays_when_one_between_its_ends_is_deleted() {
        let mut user = book_over_several_sheets();
        user.delete_sheet(2).unwrap();
        assert_as_opened_from(&user, 1, "deleted");
        user.undo().unwrap();
        assert_as_opened_from(&user, 1, "undone");
        user.redo().unwrap();
        assert_as_opened_from(&user, 1, "done again");
    }

    // First, Inside, Last and My Sheet are at 1 to 4. What is left is an error when it still reads
    // several sheets: the value of the file came from another sheet too.
    #[test]
    fn a_reference_over_several_sheets_leaves_out_an_end_that_is_deleted_or_moves_past_the_other() {
        type Edit = fn(&mut UserModel) -> Result<(), String>;
        let without_first = [
            ("=SUM(Inside:Last!B9)", "#"),
            ("=SUM(Inside:Last!$A9:B$12)", "#"),
            ("=SUM(Inside:Last!$B:$B)", "#"),
            ("=SUM('Inside:My Sheet'!B9)", "#"),
            ("=Twice", "#"),
            ("=SUM(Span)", "#"),
        ];
        let without_last = [
            ("=SUM(First:Inside!B9)", "#"),
            ("=SUM(First:Inside!$A9:B$12)", "#"),
            ("=SUM(First:Inside!$B:$B)", "#"),
            ("=SUM('First:My Sheet'!B9)", "4"),
            ("=Twice", "#"),
            ("=SUM(Span)", "6"),
        ];
        let edits: [(&str, Edit, [(&str, &str); 6], [&str; 2]); 4] = [
            (
                "the first deleted",
                |user| user.delete_sheet(1),
                without_first,
                ["SUM(Inside:Last!$B$9)*2", "'Inside:My Sheet'!$B$9"],
            ),
            (
                "the first moved to the end",
                |user| user.move_sheet(1, 4),
                without_first,
                ["SUM(Inside:Last!$B$9)*2", "'Inside:My Sheet'!$B$9"],
            ),
            (
                "the last deleted",
                |user| user.delete_sheet(3),
                without_last,
                ["SUM(First:Inside!$B$9)*2", "'First:My Sheet'!$B$9"],
            ),
            (
                "the last moved before the first",
                |user| user.move_sheet(3, 1),
                without_last,
                ["SUM(First:Inside!$B$9)*2", "'First:My Sheet'!$B$9"],
            ),
        ];
        for (told, edit, cells, names) in edits {
            let mut user = book_over_several_sheets();
            let is_left = |user: &UserModel, when: &str| {
                let model = user.get_model();
                for (row, (formula, value)) in (1..).zip(cells) {
                    let text = model.get_cell_formula(0, row, 1).unwrap();
                    assert_eq!(text.as_deref(), Some(formula), "{told}, {when}");
                    let shown = user.get_formatted_cell_value(0, row, 1).unwrap();
                    let is_error = value.starts_with('#');
                    assert_eq!(
                        shown.starts_with('#'),
                        is_error,
                        "{told}, {when}: {formula}"
                    );
                    assert!(is_error || shown == value, "{told}, {when}: {formula}");
                    assert_eq!(is_cached(model, row, 1), !is_error, "{told}, {when}");
                }
                let held = &model.workbook.defined_names;
                assert_eq!(held[0].formula, names[0], "{told}, {when}");
                assert_eq!(held[1].formula, names[1], "{told}, {when}");
            };
            edit(&mut user).unwrap();
            is_left(&user, "done");
            for _ in 0..2 {
                user.undo().unwrap();
                assert_as_opened_from(&user, 1, told);
                user.redo().unwrap();
                is_left(&user, "done again");
            }
        }
    }

    #[test]
    fn the_last_sheet_left_of_several_is_read() {
        let mut user = book_over_several_sheets();
        for sheet in 1..=4 {
            user.set_user_input(sheet, 9, 2, &format!("{sheet}00"))
                .unwrap();
        }
        let value = |user: &UserModel, row| user.get_formatted_cell_value(0, row, 1).unwrap();
        // First goes past Last, and then Inside does.
        user.move_sheet(1, 3).unwrap();
        user.move_sheet(1, 2).unwrap();
        let formula = user.get_model().get_cell_formula(0, 1, 1).unwrap();
        assert_eq!(formula.as_deref(), Some("=SUM(Last!B9)"));
        assert_eq!(value(&user, 1), "300");
        assert_eq!(value(&user, 5), "600");
        user.set_user_input(1, 9, 2, "7").unwrap();
        assert_eq!(value(&user, 1), "7");
        user.delete_sheet(1).unwrap();
        assert_eq!(value(&user, 1), "#REF!");
        for _ in 0..4 {
            user.undo().unwrap();
        }
        assert_as_opened_from(&user, 1, "undone");
    }

    // Only the name tells that the cell keeps its value, and no longer once it reads one sheet.
    #[test]
    fn a_workbook_restored_with_its_history_releases_the_values_undo_gives_back() {
        type Edit = fn(&mut UserModel) -> Result<(), String>;
        let several = "SUM(First:Last!$B$9)*2";
        let edits: [(&str, &str, Edit); 5] = [
            ("the first deleted", several, |user| user.delete_sheet(1)),
            ("the first moved", several, |user| user.move_sheet(1, 2)),
            ("the name changed", several, |user| {
                user.update_defined_name("Read", None, "Read", None, "=SUM(Last!$B$9)*2")
            }),
            ("an area deleted", "Sheet1!$D$1,Last!$B$9", |user| {
                user.delete_columns(0, 4, 1)
            }),
            (
                "the sheet of an area deleted",
                "Sheet1!$D$1,First!$B$9",
                |user| user.delete_sheet(1),
            ),
        ];
        for (told, name, edit) in edits {
            let mut seed = Model::new_empty("names", "en", "UTC", "en").unwrap();
            for sheet in ["First", "Last"] {
                seed.add_sheet(sheet).unwrap();
            }
            let formula = if name == several {
                "=Read"
            } else {
                "=INDEX(Read,1,1,2)"
            };
            let mut book = with_cached(seed, &[(1, 1, formula, FormulaValue::Number(5.0))]);
            book.defined_names.push(DefinedName {
                name: "Read".to_string(),
                formula: name.to_string(),
                sheet_id: None,
                attributes: Vec::new(),
            });
            let mut model = Model::from_workbook(book, "en").unwrap();
            model.evaluate_opened().unwrap();
            let mut user = UserModel::from_model(model);
            edit(&mut user).unwrap();
            user.evaluate();
            assert!(!is_cached(user.get_model(), 1, 1), "{told}");
            let left = user.get_formatted_cell_value(0, 1, 1).unwrap();
            assert_ne!(left, "5", "{told}");

            let bytes = user.to_bytes_with_history().unwrap();
            let mut user = UserModel::from_bytes_with_history(&bytes, "en").unwrap();
            user.undo().unwrap();
            assert!(is_cached(user.get_model(), 1, 1), "{told}, undone");
            let kept = user.get_formatted_cell_value(0, 1, 1).unwrap();
            assert_eq!(kept, "5", "{told}, undone");
            edit(&mut user).unwrap();
            user.evaluate();
            assert!(!is_cached(user.get_model(), 1, 1), "{told}, again");
            let again = user.get_formatted_cell_value(0, 1, 1).unwrap();
            assert_eq!(again, left, "{told}, again");
        }
    }

    #[test]
    fn a_rule_over_several_sheets_leaves_out_an_end_that_is_gone() {
        let mut user = book_over_several_sheets();
        let rule = CfRule::Formula {
            formula: "SUM(First:Last!$B$9)>1".to_string(),
            dxf_id: 0,
            stop_if_true: false,
        };
        user.model.workbook.worksheets[0]
            .conditional_formatting
            .push(ConditionalFormatting {
                range: "A1".to_string(),
                cf_rule: rule,
                priority: 1,
            });
        let formula = |user: &UserModel| {
            let format = &user.get_model().workbook.worksheets[0].conditional_formatting[0];
            match &format.cf_rule {
                CfRule::Formula { formula, .. } => formula.clone(),
                _ => String::new(),
            }
        };
        let edits: [(fn(&mut UserModel) -> Result<(), String>, &str); 2] = [
            (|user| user.delete_sheet(3), "SUM(First:Inside!$B$9)>1"),
            (|user| user.move_sheet(1, 3), "SUM(Inside:Last!$B$9)>1"),
        ];
        for (edit, left) in edits {
            edit(&mut user).unwrap();
            assert_eq!(formula(&user), left);
            user.undo().unwrap();
            assert_eq!(formula(&user), "SUM(First:Last!$B$9)>1");
        }
    }

    // The name of a copy has a space, so it cannot take the place of one end without quotes.
    #[test]
    fn a_copy_of_a_sheet_keeps_the_references_over_several_sheets_that_end_at_it() {
        let mut user = book_over_several_sheets();
        let formulas = ["=SUM(First:Last!B9)", "=SUM('First:My Sheet'!B9)", "=Twice"];
        for (row, formula) in (1..).zip(formulas) {
            user.set_user_input(3, row, 1, formula).unwrap();
        }
        let names = user.get_model().workbook.defined_names.len();
        user.duplicate_sheet(3).unwrap();
        for (row, formula) in (1..).zip(formulas) {
            let copied = user.get_model().get_cell_formula(4, row, 1).unwrap();
            assert_eq!(copied.as_deref(), Some(formula));
        }
        assert_eq!(user.get_model().workbook.defined_names.len(), names);
        assert_as_opened_from(&user, 1, "copied");
    }

    #[test]
    fn a_renamed_sheet_is_followed_by_the_references_over_several_sheets() {
        let mut seed = Model::new_empty("renamed", "en", "UTC", "en").unwrap();
        for name in ["Sheet2", "Sheet3", "My Sheet", "Total"] {
            seed.add_sheet(name).unwrap();
        }
        let value = |number: i32| FormulaValue::Number(f64::from(number));
        let mut book = with_cached(
            seed,
            &[
                (1, 1, "=SUM(Sheet1:Sheet3!B1)", value(1)),
                (2, 1, "=SUM('Sheet1:My Sheet'!B1:B2)+Sheet3!C1", value(2)),
                (3, 1, "=Twice", value(3)),
                (4, 1, "=SUM(Span)", value(4)),
                (5, 1, "=INDEX(Areas,1,1,2)", value(5)),
                (6, 1, "=SUM(Sheet1:Sheet3!$B:$B)", value(6)),
            ],
        );
        for (name, formula) in [
            ("Twice", "SUM(Sheet1:Sheet3!$B$1)*2"),
            ("Span", "'Sheet1:My Sheet'!$B$1"),
            ("Areas", "Sheet1:Sheet3!$B$1,Sheet3!$C$1"),
        ] {
            book.defined_names.push(DefinedName {
                name: name.to_string(),
                formula: formula.to_string(),
                sheet_id: None,
                attributes: Vec::new(),
            });
        }
        let mut model = Model::from_workbook(book, "en").unwrap();
        model.evaluate_opened().unwrap();
        let mut user = UserModel::from_model(model);
        let texts = |user: &UserModel| -> Vec<String> {
            let model = user.get_model();
            let of_cells = [1, 2, 6].map(|row| model.get_cell_formula(0, row, 1).unwrap().unwrap());
            let names = model.workbook.defined_names.iter();
            of_cells
                .into_iter()
                .chain(names.map(|name| name.formula.clone()))
                .collect()
        };
        let mut steps = vec![texts(&user)];
        for (sheet, name, expected) in [
            (
                0,
                "First",
                [
                    "=SUM(First:Sheet3!B1)",
                    "=SUM('First:My Sheet'!B1:B2)+Sheet3!C1",
                    "=SUM(First:Sheet3!$B:$B)",
                    "SUM(First:Sheet3!$B$1)*2",
                    "'First:My Sheet'!$B$1",
                    "First:Sheet3!$B$1,Sheet3!$C$1",
                ],
            ),
            // One that needs quotes takes them around both.
            (
                2,
                "Bob's",
                [
                    "=SUM('First:Bob''s'!B1)",
                    "=SUM('First:My Sheet'!B1:B2)+'Bob''s'!C1",
                    "=SUM('First:Bob''s'!$B:$B)",
                    "SUM('First:Bob''s'!$B$1)*2",
                    "'First:My Sheet'!$B$1",
                    "'First:Bob''s'!$B$1,'Bob''s'!$C$1",
                ],
            ),
            (
                3,
                "Mine",
                [
                    "=SUM('First:Bob''s'!B1)",
                    "=SUM(First:Mine!B1:B2)+'Bob''s'!C1",
                    "=SUM('First:Bob''s'!$B:$B)",
                    "SUM('First:Bob''s'!$B$1)*2",
                    "First:Mine!$B$1",
                    "'First:Bob''s'!$B$1,'Bob''s'!$C$1",
                ],
            ),
            // Neither a sheet inside of the reference nor one out of it is written there.
            (
                1,
                "Inside",
                [
                    "=SUM('First:Bob''s'!B1)",
                    "=SUM(First:Mine!B1:B2)+'Bob''s'!C1",
                    "=SUM('First:Bob''s'!$B:$B)",
                    "SUM('First:Bob''s'!$B$1)*2",
                    "First:Mine!$B$1",
                    "'First:Bob''s'!$B$1,'Bob''s'!$C$1",
                ],
            ),
        ] {
            user.rename_sheet(sheet, name).unwrap();
            assert_eq!(texts(&user), expected, "{name}");
            steps.push(texts(&user));
        }
        let assert_kept = |user: &UserModel| {
            for row in 1..=6 {
                let value = user.get_formatted_cell_value(0, row, 1).unwrap();
                assert_eq!(value, row.to_string(), "A{row}");
                assert!(is_cached(user.get_model(), row, 1), "A{row}");
            }
        };
        user.evaluate();
        assert_kept(&user);
        for step in steps.iter().rev().skip(1) {
            user.undo().unwrap();
            assert_eq!(&texts(&user), step);
            assert_kept(&user);
        }
        for step in &steps[1..] {
            user.redo().unwrap();
            assert_eq!(&texts(&user), step);
            assert_kept(&user);
        }
    }

    #[test]
    fn a_kept_value_goes_when_an_area_of_its_name_is_deleted() {
        let mut seed = Model::new_empty("areas", "en", "UTC", "en").unwrap();
        seed.add_sheet("Sheet2").unwrap();
        let mut book = with_cached(
            seed,
            &[
                (1, 1, "=INDEX(Areas,1,1,2)", FormulaValue::Number(8.0)),
                (2, 1, "=A1*2", FormulaValue::Number(16.0)),
            ],
        );
        book.defined_names.push(DefinedName {
            name: "Areas".to_string(),
            formula: "Sheet2!$B$1,Sheet1!$C$5:$D$6".to_string(),
            sheet_id: None,
            attributes: Vec::new(),
        });
        let mut model = Model::from_workbook(book, "en").unwrap();
        model.evaluate_opened().unwrap();
        let mut user = UserModel::from_model(model);
        let assert_shown = |user: &UserModel, shown: [&str; 2]| {
            for (row, text) in (1..).zip(shown) {
                let value = user.get_formatted_cell_value(0, row, 1).unwrap();
                assert_eq!(value, text, "A{row}");
            }
        };
        let deletions: [fn(&mut UserModel) -> Result<(), String>; 3] = [
            |user| user.delete_rows(0, 5, 2),
            |user| user.delete_columns(0, 3, 2),
            |user| user.delete_sheet(1),
        ];
        for delete in deletions {
            delete(&mut user).unwrap();
            user.evaluate();
            assert_shown(&user, ["#REF!", "#REF!"]);
            user.undo().unwrap();
            assert_shown(&user, ["8", "16"]);
            assert!(is_cached(user.get_model(), 1, 1));
            user.redo().unwrap();
            assert_shown(&user, ["#REF!", "#REF!"]);
            user.undo().unwrap();
        }
        // One that only moves keeps it.
        user.insert_rows(0, 5, 1).unwrap();
        assert_shown(&user, ["8", "16"]);
    }

    // Line edits change the text of a name and not the formulas that were parsed with the one it
    // had, so the formulas typed before and after one hold different texts of the same name.
    #[test]
    fn a_kept_value_goes_by_the_text_its_name_has_now() {
        let mut seed = Model::new_empty("areas", "en", "UTC", "en").unwrap();
        for name in ["Sheet2", "Cells", "Last"] {
            seed.add_sheet(name).unwrap();
        }
        let in_areas = "=INDEX(Areas,1,1,2)";
        seed.set_user_input(1, 1, 1, in_areas.to_string()).unwrap();
        let unknown = ("=BDP(\"IBM\",\"PX\")", FormulaValue::Number(7.0));
        let mut book = with_cached(seed, &[(1, 1, unknown.0, unknown.1)]);
        let kept = book.worksheets[1].sheet_data.get_mut(1, 1).unwrap();
        *kept.formula_value_mut().unwrap() = FormulaValue::Number(8.0);
        for (name, formula) in [
            ("Areas", "Last!$B$1,Cells!$C$5:$D$6"),
            ("Single", "Cells!$H$20"),
        ] {
            book.defined_names.push(DefinedName {
                name: name.to_string(),
                formula: formula.to_string(),
                sheet_id: None,
                attributes: Vec::new(),
            });
        }
        let mut model = Model::from_workbook(book, "en").unwrap();
        model.evaluate_opened().unwrap();
        let mut user = UserModel::from_model(model);
        let assert_shown = |user: &UserModel, cells: &[(u32, i32, &str)]| {
            for (sheet, column, text) in cells {
                let value = user.get_formatted_cell_value(*sheet, 1, *column).unwrap();
                assert_eq!(value, *text, "sheet {sheet}, column {column}");
            }
        };
        let as_opened = [(0, 1, "7"), (1, 1, "8")];
        let without_an_area = [
            (0, 1, "7"),
            (0, 2, "#REF!"),
            (1, 1, "#REF!"),
            (1, 2, "#REF!"),
        ];
        let deletions: [fn(&mut UserModel) -> Result<(), String>; 3] = [
            |user| user.delete_rows(2, 5, 2),
            |user| user.delete_columns(2, 3, 2),
            |user| user.delete_sheet(3),
        ];
        for delete in deletions {
            delete(&mut user).unwrap();
            // One that is read before the formula with the kept value, and one after it.
            for sheet in [0, 1] {
                user.set_user_input(sheet, 1, 2, "=INDEX(Areas,1,1,1)")
                    .unwrap();
            }
            assert_shown(&user, &without_an_area);
            for _ in 0..3 {
                user.undo().unwrap();
            }
            assert_shown(&user, &as_opened);
            for _ in 0..3 {
                user.redo().unwrap();
            }
            assert_shown(&user, &without_an_area);
            for _ in 0..3 {
                user.undo().unwrap();
            }
            // Another name loses its cell.
            user.delete_rows(2, 20, 1).unwrap();
            assert_shown(&user, &as_opened);
            user.undo().unwrap();
        }
    }

    #[test]
    fn a_formula_that_does_not_parse_keeps_its_text_through_renames_and_copies() {
        let text = "=Missing[Qty]+A10";
        let book = book_with_cached(
            &[("Rate", "=Sheet1!$A$10")],
            &[
                (1, 1, text, FormulaValue::Number(42.0)),
                (2, 1, "=Rate*2", FormulaValue::Number(8.0)),
            ],
        );
        let mut model = Model::from_workbook(book, "en").unwrap();
        model.evaluate_opened().unwrap();
        let mut user = UserModel::from_model(model);
        user.rename_sheet(0, "Data 2027").unwrap();
        user.update_defined_name("Rate", None, "Price", None, "='Data 2027'!$A$10")
            .unwrap();
        user.duplicate_sheet(0).unwrap();
        for sheet in 0..2 {
            let kept = user.get_model().get_cell_formula(sheet, 1, 1).unwrap();
            assert_eq!(kept.as_deref(), Some(text), "sheet {sheet}");
            let renamed = user.get_model().get_cell_formula(sheet, 2, 1).unwrap();
            assert_eq!(renamed.as_deref(), Some("=Price*2"), "sheet {sheet}");
        }
        assert_eq!(user.get_formatted_cell_value(0, 1, 1).unwrap(), "42");
    }

    #[test]
    fn formulas_that_do_not_parse_keep_their_cached_values() {
        let book = book_with_cached(
            &[],
            &[
                (1, 1, "=Missing[Qty]", FormulaValue::Number(42.0)),
                (
                    2,
                    1,
                    "=Sales[[#Data],[#Totals],[Qty]]",
                    FormulaValue::Text("total".to_string()),
                ),
                (3, 1, "=Missing[Flag]", FormulaValue::Boolean(true)),
                (
                    4,
                    1,
                    "=Missing[Rate]",
                    FormulaValue::error(Error::DIV, "Sheet1!A4".to_string(), "#DIV/0!".to_string()),
                ),
                (5, 1, "=A1*2", FormulaValue::Number(84.0)),
                (6, 1, "=Missing[Qty]+A10", FormulaValue::Unevaluated),
            ],
        );
        let mut model = Model::from_workbook(book, "en").unwrap();
        // No function is unknown: there is no name to report, only how many were kept.
        assert!(model.unknown_functions().is_empty());
        assert_eq!(model.unparsed_formulas(), 4);
        model.evaluate_opened().unwrap();

        for row in 1..=4 {
            assert!(is_cached(&model, row, 1), "A{row}");
        }
        assert_eq!(model.get_formatted_cell_value(0, 1, 1).unwrap(), "42");
        assert_eq!(model.get_formatted_cell_value(0, 2, 1).unwrap(), "total");
        assert_eq!(model.get_formatted_cell_value(0, 3, 1).unwrap(), "TRUE");
        assert_eq!(model.get_formatted_cell_value(0, 4, 1).unwrap(), "#DIV/0!");
        assert_eq!(
            model.get_cell_formula(0, 1, 1).unwrap().as_deref(),
            Some("=Missing[Qty]")
        );
        assert_eq!(
            model.get_cell_formula(0, 2, 1).unwrap().as_deref(),
            Some("=Sales[[#Data],[#Totals],[Qty]]")
        );
        // A dependent reads the kept value, as Excel computed it.
        assert_eq!(model.get_formatted_cell_value(0, 5, 1).unwrap(), "84");
        // Without a value from the file there is nothing to keep.
        assert!(!is_cached(&model, 6, 1));
        assert_eq!(model.get_formatted_cell_value(0, 6, 1).unwrap(), "#ERROR!");

        model.set_user_input(0, 10, 1, "5".to_string()).unwrap();
        model.evaluate();
        assert_eq!(model.get_formatted_cell_value(0, 1, 1).unwrap(), "42");
        assert_eq!(model.get_formatted_cell_value(0, 5, 1).unwrap(), "84");

        let mut user = UserModel::from_model(model);
        user.set_user_input(0, 1, 1, "5").unwrap();
        assert_eq!(user.get_formatted_cell_value(0, 5, 1).unwrap(), "10");
        user.undo().unwrap();
        assert_eq!(user.get_formatted_cell_value(0, 1, 1).unwrap(), "42");
        assert_eq!(user.get_formatted_cell_value(0, 5, 1).unwrap(), "84");
        assert!(is_cached(user.get_model(), 1, 1));
    }
}

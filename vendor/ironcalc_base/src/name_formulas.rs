//! The names that hold a constant or a formula instead of cells. They are evaluated in the cell
//! that uses the name, as if their formula was written there.

use std::{borrow::Cow, collections::HashMap, sync::Arc};

use crate::{
    constants::{LAST_COLUMN, LAST_ROW},
    dependency_index::is_volatile,
    expressions::{
        parser::{
            static_analysis::{gives_one_value, run_static_analysis_on_node},
            stringify::to_english_string,
            structured_reference::{any_node, change_leaves, push_children},
            NamedVariable, Node,
        },
        token::Error,
        types::{CellReferenceIndex, CellReferenceRC},
    },
    functions::Function,
    line_edit::LostName,
    model::{Model, ParsedDefinedName},
    types::DefinedName,
};

pub(crate) type NameKey = (Option<u32>, String);

// The longest formula Excel takes, 8192 characters, nests 4096 deep in `1+1+1+...`: names that
// read other names may reach as deep as one formula alone already does.
const MAX_NESTING: usize = 4_096;

/// The nodes evaluated for one use of a name, those of the names it reads included. Names that
/// read the one before twice double it each time: 17 of them are about this, 64 would never end.
const MAX_NODES: usize = 100_000;

pub(crate) struct NameFormula {
    node: Node,
    scope: Option<u32>,
    is_relative: bool,
    reads_table: bool,
    // These are known once the names it reads are, in `refuse_endless_names`.
    gives_one_value: bool,
    traits: Traits,
    nodes_with_names: usize,
}

// What a formula does, by itself or through the names it reads.
#[derive(Clone, Copy, Default)]
struct Traits {
    is_random: bool,
    // Its value changes without any definition changing, or an edit of rows or columns, or undoing
    // it, can make it so.
    may_change: bool,
    reads_other_cells_from_each: bool,
    depends_on_the_sheets: bool,
}

impl Traits {
    fn of(node: &Node) -> Traits {
        let depends_on_the_sheets = asks_for_the_sheets(node);
        let traits = match node {
            Node::FunctionKind { kind, .. } => Traits {
                is_random: matches!(
                    kind,
                    Function::Rand | Function::Randbetween | Function::Randarray
                ),
                may_change: is_volatile(kind),
                ..Traits::default()
            },
            Node::ReferenceKind { .. } | Node::RangeKind { .. } => Traits {
                may_change: true,
                reads_other_cells_from_each: is_relative(node),
                ..Traits::default()
            },
            Node::WrongReferenceKind { .. }
            | Node::WrongRangeKind { .. }
            | Node::ErrorKind(Error::REF)
            | Node::TableNameKind(_)
            | Node::NamedFunctionKind { .. } => Traits {
                may_change: true,
                ..Traits::default()
            },
            _ => Traits::default(),
        };
        Traits {
            depends_on_the_sheets,
            ..traits
        }
    }

    fn and(self, other: Traits) -> Traits {
        Traits {
            is_random: self.is_random || other.is_random,
            may_change: self.may_change || other.may_change,
            reads_other_cells_from_each: self.reads_other_cells_from_each
                || other.reads_other_cells_from_each,
            depends_on_the_sheets: self.depends_on_the_sheets || other.depends_on_the_sheets,
        }
    }
}

impl NameFormula {
    /// `None` for a formula that would have to guess which cells it reads.
    fn new(node: Node, scope: Option<u32>) -> Option<NameFormula> {
        if any_node(&node, &reads_unknown_cells) {
            return None;
        }
        let is_relative = any_node(&node, &is_relative);
        let reads_table = any_node(&node, &|node| {
            matches!(
                node,
                Node::TableNameKind(_)
                    | Node::ReferenceKind {
                        structured: Some(_),
                        ..
                    }
                    | Node::RangeKind {
                        structured: Some(_),
                        ..
                    }
            )
        });
        Some(NameFormula {
            node,
            scope,
            is_relative,
            reads_table,
            gives_one_value: false,
            traits: Traits::default(),
            nodes_with_names: 0,
        })
    }

    pub(crate) fn node(&self) -> &Node {
        &self.node
    }

    /// The sheet the name is of, `None` for one of the workbook.
    pub(crate) fn scope(&self) -> Option<u32> {
        self.scope
    }

    /// Whether each evaluation may give another value, by RAND or a name that calls it.
    pub(crate) fn is_random(&self) -> bool {
        self.traits.is_random
    }

    /// Whether it gives the same until a name is defined again.
    pub(crate) fn is_constant(&self) -> bool {
        !self.traits.may_change
    }

    /// Whether it, or a name it reads, has a relative reference.
    pub(crate) fn follows_cell(&self) -> bool {
        self.traits.reads_other_cells_from_each
    }

    pub(crate) fn gives_one_value(&self) -> bool {
        self.gives_one_value
    }

    /// Whether it reads a table, which can grow without the names being defined again.
    pub(crate) fn reads_table(&self) -> bool {
        self.reads_table
    }

    pub(crate) fn nodes_with_names(&self) -> usize {
        self.nodes_with_names
    }

    /// The formula as `cell` reads it.
    pub(crate) fn read_from(&self, cell: CellReferenceIndex) -> Cow<'_, Node> {
        if !self.is_relative {
            return Cow::Borrowed(&self.node);
        }
        let mut node = self.node.clone();
        change_leaves(&mut node, &mut |leaf| fix_reference(leaf, cell));
        Cow::Owned(node)
    }
}

/// Whether a formula gives one value because each name in it that could give several is known to
/// give one.
pub(crate) fn gives_one_value_by_names(
    node: &Node,
    names: &HashMap<NameKey, ParsedDefinedName>,
) -> bool {
    let is_one = |leaf: &Node| match leaf {
        Node::DefinedNameKind((name, scope, _)) => {
            match names.get(&(*scope, name.to_lowercase())) {
                Some(ParsedDefinedName::Formula(formula)) => formula.gives_one_value,
                Some(ParsedDefinedName::CellReference(_)) => true,
                _ => false,
            }
        }
        _ => false,
    };
    if !any_node(node, &is_one) {
        return false;
    }
    let mut node = node.clone();
    change_leaves(&mut node, &mut |leaf| {
        if is_one(leaf) {
            *leaf = Node::NumberKind(0.0);
        }
    });
    is_one_value(&node)
}

// Whether adding, renaming or moving a sheet may change what the node gives.
fn asks_for_the_sheets(node: &Node) -> bool {
    matches!(
        node,
        Node::WrongReferenceKind { .. }
            | Node::WrongRangeKind { .. }
            | Node::FunctionKind {
                kind: Function::Sheet | Function::Sheets,
                ..
            }
    )
}

// Whether the name may be of a sheet that is still to come.
fn is_unresolved(name: &ParsedDefinedName) -> bool {
    matches!(
        name,
        ParsedDefinedName::MissingReference | ParsedDefinedName::InvalidDefinedNameFormula
    )
}

/// Whether adding, renaming or moving a sheet may change what the formula gives, itself or
/// through the names it reads.
pub(crate) fn depends_on_the_sheets(
    node: &Node,
    names: &HashMap<NameKey, ParsedDefinedName>,
) -> bool {
    any_node(node, &|node| match node {
        Node::DefinedNameKind((name, scope, _)) => {
            match names.get(&(*scope, name.to_lowercase())) {
                Some(ParsedDefinedName::Formula(formula)) => formula.traits.depends_on_the_sheets,
                Some(name) => is_unresolved(name),
                None => false,
            }
        }
        node => asks_for_the_sheets(node),
    })
}

fn is_one_value(node: &Node) -> bool {
    !run_static_analysis_on_node(node).may_spill() || gives_one_value(node)
}

/// Whether a name can be defined as this formula: it parses, and tells which cells it reads.
pub(crate) fn can_be_a_name(node: &Node) -> bool {
    !any_node(node, &|node| {
        matches!(
            node,
            Node::WrongReferenceKind { .. } | Node::WrongRangeKind { .. }
        ) || reads_unknown_cells(node)
    })
}

// Excel always writes the sheet, so a reference without one is not known to read any. The row of
// a table that `[#This Row]` reads is not the one of the cell outside of the table.
fn reads_unknown_cells(node: &Node) -> bool {
    match node {
        Node::ParseErrorKind { .. } => true,
        Node::ReferenceKind {
            sheet_name,
            structured,
            ..
        }
        | Node::RangeKind {
            sheet_name,
            structured,
            ..
        } => match structured {
            Some(_) => is_relative(node),
            None => sheet_name.is_none(),
        },
        _ => false,
    }
}

/// Whether it is a reference that reads other cells from each cell that uses the name.
pub(crate) fn is_relative(node: &Node) -> bool {
    match node {
        Node::ReferenceKind {
            absolute_row,
            absolute_column,
            ..
        } => !(*absolute_row && *absolute_column),
        Node::RangeKind {
            absolute_row1,
            absolute_column1,
            absolute_row2,
            absolute_column2,
            ..
        } => !(*absolute_row1 && *absolute_column1 && *absolute_row2 && *absolute_column2),
        _ => false,
    }
}

// Deliberate Excel quirk: past the last row or column a name goes on from the first one, which is
// how a file writes a name that reads the row above.
fn fix_line(line: &mut i32, is_absolute: &mut bool, origin: i32, last: i32) {
    if !*is_absolute {
        *line = (line.saturating_add(origin) - 1).rem_euclid(last) + 1;
        *is_absolute = true;
    }
}

fn fix_reference(leaf: &mut Node, cell: CellReferenceIndex) {
    match leaf {
        Node::ReferenceKind {
            absolute_row,
            absolute_column,
            row,
            column,
            ..
        } => {
            fix_line(row, absolute_row, cell.row, LAST_ROW);
            fix_line(column, absolute_column, cell.column, LAST_COLUMN);
        }
        Node::RangeKind {
            absolute_row1,
            absolute_column1,
            row1,
            column1,
            absolute_row2,
            absolute_column2,
            row2,
            column2,
            ..
        } => {
            fix_line(row1, absolute_row1, cell.row, LAST_ROW);
            fix_line(row2, absolute_row2, cell.row, LAST_ROW);
            fix_line(column1, absolute_column1, cell.column, LAST_COLUMN);
            fix_line(column2, absolute_column2, cell.column, LAST_COLUMN);
        }
        _ => {}
    }
}

/// The text of a name that held `formula` and holds `node` now.
pub(crate) fn with_text_of(formula: &str, node: &Node, context: &CellReferenceRC) -> String {
    let sign = if formula.starts_with('=') { "=" } else { "" };
    format!("{sign}{}", to_english_string(node, context))
}

impl Model<'_> {
    pub(crate) fn is_name_formula(&self, name: &str, scope: Option<u32>) -> bool {
        matches!(
            self.get_parsed_defined_name(name, scope),
            Ok(Some(ParsedDefinedName::Formula(_)))
        )
    }

    /// The formula of a name, read as Excel does: a name of a sheet finds the names of its sheet
    /// first, and one of the workbook only those of the workbook.
    pub(crate) fn parse_name_formula(&mut self, formula: &str, scope: Option<u32>) -> Node {
        let mut context = self.defined_name_context();
        if let Some(sheet) = scope.and_then(|sheet| self.workbook.worksheet(sheet).ok()) {
            context.sheet = sheet.get_name();
        }
        let body = formula.strip_prefix('=').unwrap_or(formula);
        let mut node = self.parse_internal_formula(body, &context);
        if scope.is_none() {
            let names = &self.workbook.defined_names;
            change_leaves(&mut node, &mut |leaf| {
                let Node::DefinedNameKind((name, Some(_), _)) = leaf else {
                    return;
                };
                let lower = name.to_lowercase();
                let of_workbook = names
                    .iter()
                    .find(|other| other.sheet_id.is_none() && other.name.to_lowercase() == lower);
                let name = std::mem::take(name);
                *leaf = match of_workbook {
                    Some(other) => Node::DefinedNameKind((name, None, other.formula.clone())),
                    None => Node::NamedVariableKind { name, id: None },
                };
            });
        }
        node
    }

    /// Writes a name, the one at `renamed` in the list, by its new one in the others that read
    /// it, and returns those as they were. Names that are only cells read none.
    pub(crate) fn rename_in_names(
        &mut self,
        renamed: usize,
        name: &str,
        scope: Option<u32>,
        new_name: &str,
    ) -> Vec<LostName> {
        let mut rewritten = Vec::new();
        for (place, listed) in (0u32..).zip(0..self.workbook.defined_names.len()) {
            if listed == renamed {
                continue;
            }
            let DefinedName {
                formula, sheet_id, ..
            } = self.workbook.defined_names[listed].clone();
            let reader = sheet_id.and_then(|id| self.get_sheet_index_by_sheet_id(id));
            let mut node = self.parse_name_formula(&formula, reader);
            let renamed = self.renamed_for_name(&node, reader, name, scope, new_name);
            if !renamed.rename_in(&mut node) {
                continue;
            }
            let new_formula = with_text_of(&formula, &node, &self.defined_name_context());
            let defined = &mut self.workbook.defined_names[listed];
            rewritten.push(LostName::new(place, defined));
            defined.formula = new_formula;
        }
        rewritten
    }

    /// The formula of a name that is renamed, which may call itself, as a recursive LAMBDA does.
    pub(crate) fn rename_in_its_formula(
        &mut self,
        formula: String,
        name: &str,
        scope: Option<u32>,
        new_name: &str,
    ) -> String {
        let mut node = self.parse_name_formula(&formula, scope);
        let renamed = self.renamed_for_name(&node, scope, name, scope, new_name);
        if !renamed.rename_in(&mut node) {
            return formula;
        }
        with_text_of(&formula, &node, &self.defined_name_context())
    }

    pub(crate) fn name_with_formula(
        &mut self,
        formula: &str,
        scope: Option<u32>,
    ) -> Option<NameFormula> {
        NameFormula::new(self.parse_name_formula(formula, scope), scope)
    }
}

// What evaluating a name takes: the nodes of its formula, how deep they nest, and the names it
// reads, by their place in the list, with how deep each is.
#[derive(Default)]
struct Reads {
    nodes: usize,
    nesting: usize,
    names: Vec<(usize, usize)>,
    traits: Traits,
}

#[derive(Clone, Copy)]
struct Cost {
    nodes: usize,
    nesting: usize,
}

const ONE_NODE: Cost = Cost {
    nodes: 1,
    nesting: 1,
};

// The variables a call looks for its name in, more than the 253 parameters Excel takes in a LAMBDA:
// a file may bind any number, and past these the call counts as one of the defined name.
const MAX_VARIABLES: usize = 1_024;

// A variable of a LET or LAMBDA, and the place of the one bound before it that is seen with it.
struct Variable<'n> {
    name: &'n str,
    outer: Option<usize>,
}

#[derive(Default)]
struct Variables<'n>(Vec<Variable<'n>>);

impl<'n> Variables<'n> {
    fn bind(&mut self, name: &'n str, outer: Option<usize>) -> Option<usize> {
        self.0.push(Variable { name, outer });
        Some(self.0.len() - 1)
    }

    fn sees(&self, last: Option<usize>, name: &str) -> bool {
        let variable = |place: Option<usize>| self.0.get(place?);
        std::iter::successors(variable(last), |inner| variable(inner.outer))
            .take(MAX_VARIABLES)
            .any(|variable| variable.name == name)
    }
}

fn reads_of<'n>(
    parameters: &'n [NamedVariable],
    root: &'n Node,
    mut place: impl FnMut(&Option<u32>, &'n str) -> Option<usize>,
    mut place_of_call: impl FnMut(&'n str) -> usize,
) -> Reads {
    let mut reads = Reads::default();
    let mut variables = Variables::default();
    let bound = parameters
        .iter()
        .fold(None, |outer, bound| variables.bind(&bound.name, outer));
    let mut pending = vec![(root, 1, bound)];
    while let Some((node, nesting, bound)) = pending.pop() {
        reads.nodes += 1;
        reads.nesting = reads.nesting.max(nesting);
        reads.traits = reads.traits.and(Traits::of(node));
        match node {
            Node::DefinedNameKind((name, scope, _)) => match place(scope, name) {
                Some(place) => reads.names.push((place, nesting)),
                None => reads.traits.may_change = true,
            },
            Node::NamedFunctionKind { name, id: None, .. } if !variables.sees(bound, name) => {
                reads.names.push((place_of_call(name), nesting));
            }
            _ => {}
        }
        match node {
            Node::LambdaDefKind { parameters, body } => {
                let bound = parameters
                    .iter()
                    .fold(bound, |outer, bound| variables.bind(&bound.name, outer));
                pending.push((body.as_ref(), nesting + 1, bound));
            }
            // As in Excel, the value of a variable does not see it yet.
            Node::FunctionKind {
                kind: Function::Let,
                args,
            } if !args.len().is_multiple_of(2) => {
                let mut bound = bound;
                for pair in args.chunks(2) {
                    pending.extend(pair.iter().map(|arg| (arg, nesting + 1, bound)));
                    if let [Node::NamedVariableKind { name, .. }, _] = pair {
                        bound = variables.bind(name, bound);
                    }
                }
            }
            _ => push_children(node, &mut |child| {
                pending.push((child, nesting + 1, bound));
            }),
        }
    }
    reads
}

/// Leaves as formulas that cannot be evaluated the names that read themselves, directly or through
/// others, for which Excel gives `#NAME?` and no circular reference, and those that take too much
/// through the names they read. It depends only on the definitions, never on the order the cells
/// are evaluated in.
pub(crate) fn refuse_endless_names(names: &mut HashMap<NameKey, ParsedDefinedName>) {
    if !names
        .values()
        .any(|name| matches!(name, ParsedDefinedName::Formula(_)))
    {
        return;
    }
    let keys: Vec<NameKey> = names.keys().cloned().collect();
    let reads = names_read(names, &keys);
    let mut costs = vec![ONE_NODE; reads.len()];
    let mut traits: Vec<Traits> = reads.iter().map(|reads| reads.traits).collect();
    for group in groups_that_read_each_other(&reads) {
        let first = group[0];
        let shared = group
            .iter()
            .flat_map(|name| &reads[*name].names)
            .map(|(read, _)| traits[*read])
            .chain(group.iter().map(|name| traits[*name]))
            .fold(Traits::default(), Traits::and);
        for name in &group {
            traits[*name] = shared;
        }
        let reads_itself = reads[first].names.iter().any(|(read, _)| *read == first);
        if group.len() > 1 || reads_itself {
            refuse(names, &keys, &group);
            continue;
        }
        let Reads {
            nodes,
            nesting,
            names: read,
            ..
        } = &reads[first];
        let mut cost = Cost {
            nodes: *nodes,
            nesting: *nesting,
        };
        for (read, at) in read {
            cost.nodes = cost.nodes.saturating_add(costs[*read].nodes);
            cost.nesting = cost.nesting.max(at + costs[*read].nesting);
        }
        let is_formula = keys
            .get(first)
            .is_some_and(|key| matches!(names.get(key), Some(ParsedDefinedName::Formula(_))));
        let takes_too_much = cost.nodes > MAX_NODES || cost.nesting > MAX_NESTING;
        if is_formula && takes_too_much && !read.is_empty() {
            refuse(names, &keys, &group);
        } else {
            costs[first] = cost;
            if let Some(key) = keys.get(first) {
                learn_what_it_does(names, key, cost.nodes, shared);
            }
        }
    }
}

fn learn_what_it_does(
    names: &mut HashMap<NameKey, ParsedDefinedName>,
    key: &NameKey,
    nodes_with_names: usize,
    traits: Traits,
) {
    let gives_one_value = match names.get(key) {
        Some(ParsedDefinedName::Formula(formula)) => {
            is_one_value(&formula.node) || gives_one_value_by_names(&formula.node, names)
        }
        _ => return,
    };
    if let Some(ParsedDefinedName::Formula(formula)) = names.get_mut(key) {
        if let Some(formula) = Arc::get_mut(formula) {
            formula.gives_one_value = gives_one_value;
            formula.traits = traits;
            formula.nodes_with_names = nodes_with_names;
        }
    }
}

fn refuse(names: &mut HashMap<NameKey, ParsedDefinedName>, keys: &[NameKey], group: &[usize]) {
    for key in group.iter().filter_map(|place| keys.get(*place)) {
        if let Some(name @ ParsedDefinedName::Formula(_)) = names.get_mut(key) {
            *name = ParsedDefinedName::InvalidDefinedNameFormula;
        }
    }
}

// One entry for each of `keys`, and then one for each name that is called, `F(1)`: which `F` it is
// depends on the sheet of the cell, so it reads all of them.
fn names_read(names: &HashMap<NameKey, ParsedDefinedName>, keys: &[NameKey]) -> Vec<Reads> {
    let places: HashMap<&NameKey, usize> = keys.iter().zip(0..).collect();
    let mut called: HashMap<String, usize> = HashMap::new();
    let mut reads: Vec<Reads> = keys
        .iter()
        .map(|key| {
            let (parameters, node): (&[NamedVariable], &Node) = match names.get(key) {
                Some(ParsedDefinedName::Formula(formula)) => (&[], formula.node()),
                Some(ParsedDefinedName::LambdaDefinition(lambda)) => {
                    (&lambda.parameters, &lambda.body)
                }
                other => {
                    let mut reads = Reads::default();
                    reads.traits.may_change = true;
                    reads.traits.depends_on_the_sheets = other.is_some_and(is_unresolved);
                    return reads;
                }
            };
            reads_of(
                parameters,
                node,
                |scope, name| places.get(&(*scope, name.to_lowercase())).copied(),
                |name| {
                    let next = keys.len() + called.len();
                    *called.entry(name.to_lowercase()).or_insert(next)
                },
            )
        })
        .collect();
    reads.resize_with(keys.len() + called.len(), Reads::default);
    for (place, (_, name)) in keys.iter().enumerate() {
        if let Some(call) = called.get(name) {
            reads[*call].names.push((place, 0));
        }
    }
    reads
}

// Tarjan's strongly connected components, with a stack of its own, as a file can chain any
// number of names. Each group comes after those it reads.
fn groups_that_read_each_other(reads: &[Reads]) -> Vec<Vec<usize>> {
    const UNSEEN: usize = usize::MAX;
    let mut order = vec![UNSEEN; reads.len()];
    let mut earliest = vec![UNSEEN; reads.len()];
    let mut is_open = vec![false; reads.len()];
    let mut open = Vec::new();
    let mut seen = 0;
    let mut groups = Vec::new();
    for root in 0..reads.len() {
        let mut pending = Vec::new();
        if order[root] == UNSEEN {
            pending.push((root, 0));
        }
        while let Some((name, next)) = pending.pop() {
            if next == 0 {
                (order[name], earliest[name]) = (seen, seen);
                seen += 1;
                open.push(name);
                is_open[name] = true;
            } else {
                let (read, _) = reads[name].names[next - 1];
                if is_open[read] {
                    earliest[name] = earliest[name].min(earliest[read]);
                }
            }
            if let Some((read, _)) = reads[name].names.get(next) {
                pending.push((name, next + 1));
                if order[*read] == UNSEEN {
                    pending.push((*read, 0));
                }
                continue;
            }
            if earliest[name] == order[name] {
                let start = open.iter().rposition(|other| *other == name).unwrap_or(0);
                let group = open.split_off(start);
                for name in &group {
                    is_open[*name] = false;
                }
                groups.push(group);
            }
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    // `n_0` is a constant and each name after it is `formula`, with the one before as `{}`.
    fn chain(count: usize, formula: &str) -> Model<'static> {
        let mut model = Model::new_empty("names", "en", "UTC", "en").unwrap();
        for index in 0..count {
            let formula = match index {
                0 => "1".to_string(),
                _ => formula.replace("{}", &format!("n_{}", index - 1)),
            };
            model.workbook.defined_names.push(DefinedName {
                name: format!("n_{index}"),
                formula,
                sheet_id: None,
                attributes: Vec::new(),
            });
        }
        model.reset_parsed_structures();
        model
    }

    fn is_read(model: &Model, index: usize) -> bool {
        model.is_name_formula(&format!("n_{index}"), None)
    }

    #[test]
    fn names_nest_as_deep_as_the_longest_formula_and_no_deeper() {
        // Each name is a sum and the name in it, two levels.
        let deepest = (MAX_NESTING - 1) / 2;
        let model = chain(deepest + 2, "{}+1");
        assert!(is_read(&model, deepest));
        assert!(!is_read(&model, deepest + 1));
    }

    #[test]
    fn names_that_double_are_read_up_to_the_most_nodes() {
        // A sum and two names, each with all the nodes of the one before: 4 * 2^n - 3.
        let last = (0..).find(|n| 4 * 2_usize.pow(n + 1) - 3 > MAX_NODES);
        let last = last.unwrap() as usize;
        let model = chain(last + 2, "{}+{}");
        assert!(is_read(&model, last));
        assert!(!is_read(&model, last + 1));
    }

    // The LAMBDA called is `n_0` when the name of its variable is out of reach.
    #[test]
    fn a_call_finds_its_variable_among_the_last_ones_bound() {
        for (others, is_found) in [(MAX_VARIABLES - 1, true), (MAX_VARIABLES, false)] {
            let others: String = (0..others).map(|other| format!("v_{other},1,")).collect();
            let mut model = chain(1, "");
            model.workbook.defined_names[0].formula =
                format!("LET(n_0,LAMBDA(x,x),{others}n_0(1))");
            model.reset_parsed_structures();
            assert_eq!(is_read(&model, 0), is_found);
        }
    }

    #[test]
    fn a_long_chain_that_closes_on_itself_is_not_evaluated() {
        let mut model = chain(500, "{}+1");
        model.workbook.defined_names[0].formula = "n_499".to_string();
        model.reset_parsed_structures();
        for name in ["n_0", "n_250", "n_499"] {
            assert!(matches!(
                model.get_parsed_defined_name(name, None),
                Ok(Some(ParsedDefinedName::InvalidDefinedNameFormula))
            ));
        }
    }
}

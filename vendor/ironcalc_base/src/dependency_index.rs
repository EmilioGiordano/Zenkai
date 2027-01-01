use std::collections::{HashMap, HashSet};

use crate::{
    cell_areas::{CellArea, CellSet, MAX_AREAS},
    constants::{LAST_COLUMN, LAST_ROW},
    expressions::{
        parser::{static_analysis::is_deciding_argument, Node},
        types::CellReferenceIndex,
    },
    formula_runs::{FormulaRun, ShiftedRun},
    functions::Function,
    line_edit::{Axis, LineEdit},
    model::ParsedDefinedName,
    name_dependencies::{name_cell, NameRead, NameReaders, Names, NAMES_SHEET},
    stack_room::with_room,
};

// (sheet, row, column), the key `Model::cells` uses.
pub(crate) type CellKey = (u32, i32, i32);

// Ranges wider than this are kept per sheet instead of once per column they cover.
const MAX_INDEXED_COLUMNS: i32 = 16;

// Nested ranges down a column (`=SUM($A$1:A9)` below `=SUM($A$1:A8)`...), or many wide
// ranges over a row that a large paste edits, make the entries examined grow with the
// square of the formulas; past this, a full evaluation is the cheaper way. An entry costs
// tens of ns, so this is about 0.1 to 0.2 s, against 2 s to evaluate 1M formulas.
pub(crate) const MAX_DEPENDENT_VISITS: usize = 4_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Reference {
    Cell(CellKey),
    Range {
        sheet: u32,
        first_row: i32,
        first_column: i32,
        last_row: i32,
        last_column: i32,
    },
}

impl Reference {
    fn sheet(&self) -> u32 {
        match self {
            Reference::Cell((sheet, _, _)) | Reference::Range { sheet, .. } => *sheet,
        }
    }
}

// What a reference reads from `cell`, `None` for any other node.
fn written_reference(node: &Node, (_, row, column): CellKey) -> Option<Reference> {
    let resolve = |absolute: bool, value: i32, origin: i32| {
        if absolute {
            value
        } else {
            value.saturating_add(origin)
        }
    };
    match node {
        Node::ReferenceKind {
            sheet_index,
            absolute_row,
            absolute_column,
            row: target_row,
            column: target_column,
            ..
        } => Some(Reference::Cell((
            *sheet_index,
            resolve(*absolute_row, *target_row, row),
            resolve(*absolute_column, *target_column, column),
        ))),
        Node::RangeKind {
            sheet_index,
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
            let row1 = resolve(*absolute_row1, *row1, row);
            let row2 = resolve(*absolute_row2, *row2, row);
            let column1 = resolve(*absolute_column1, *column1, column);
            let column2 = resolve(*absolute_column2, *column2, column);
            Some(Reference::Range {
                sheet: *sheet_index,
                first_row: row1.min(row2),
                first_column: column1.min(column2),
                last_row: row1.max(row2),
                last_column: column1.max(column2),
            })
        }
        _ => None,
    }
}

// The reference an end of `left:right` lies in and the arguments that choose where, for one
// written there or in INDEX, which gives a part of its first argument or an error.
fn bounded_end(node: &Node) -> Option<(&Node, &[Node])> {
    let (written, chosen_by) = match node.without_parentheses() {
        Node::FunctionKind {
            kind: Function::Index,
            args,
        } => {
            let (first, others) = args.split_first()?;
            (first.without_parentheses(), others)
        }
        node => (node, &[] as &[Node]),
    };
    matches!(written, Node::ReferenceKind { .. } | Node::RangeKind { .. })
        .then_some((written, chosen_by))
}

// Whether every row given moves with the cell or none does, and the same for the columns.
fn move_in_step(references: [&Node; 2]) -> bool {
    let mut corners = references.into_iter().flat_map(|node| match node {
        Node::ReferenceKind {
            absolute_row,
            absolute_column,
            ..
        } => [(*absolute_row, *absolute_column); 2],
        Node::RangeKind {
            absolute_row1,
            absolute_column1,
            absolute_row2,
            absolute_column2,
            ..
        } => [
            (*absolute_row1, *absolute_column1),
            (*absolute_row2, *absolute_column2),
        ],
        _ => [(false, false), (true, true)],
    });
    let first = corners.next();
    corners.all(|corner| Some(corner) == first)
}

struct References<'a> {
    names: Names<'a>,
    found: Vec<Reference>,
    // The LET variables and LAMBDA parameters in scope, the innermost last, each with the cell
    // or range written for it. One bound to anything else has None.
    variables: Vec<(&'a str, Option<Reference>)>,
    volatile: bool,
    // Reads cells it cannot name beforehand, which not every volatile formula does: NOW
    // and RAND read nothing.
    reads_at_run_time: bool,
    // Leaves hidden rows out, so hiding or showing a row changes its result.
    reads_hidden_rows: bool,
    // A range was given the shape of a larger one or holds others that do not move in step,
    // which another cell can have otherwise.
    widened: bool,
    // `A1:INDEX(...)` was given as the range that holds it.
    has_bounded_ranges: bool,
    // The ends of those written in the formula itself, in the order they are found, and what they
    // give when it is known, in the same order.
    ends: Vec<[&'a Node; 2]>,
    given: std::slice::Iter<'a, CellArea>,
    // The names read that may give a range, whose shape is not known here.
    shapeless_names: usize,
    has_variables: bool,
}

impl<'a> References<'a> {
    fn none(names: Names<'a>) -> References<'a> {
        References {
            names,
            found: Vec::new(),
            variables: Vec::new(),
            volatile: false,
            reads_at_run_time: false,
            reads_hidden_rows: false,
            widened: false,
            has_bounded_ranges: false,
            ends: Vec::new(),
            given: [].iter(),
            shapeless_names: 0,
            has_variables: false,
        }
    }

    fn of(node: &'a Node, cell: CellKey, names: Names<'a>) -> References<'a> {
        let mut references = References::none(names);
        references.visit(node, cell);
        // A variable can take such a range to a function that reads it in the shape of another.
        if references.has_variables
            && (references.shapeless_names > 0 || references.has_bounded_ranges)
        {
            references.reads_anything();
        }
        references
    }

    // What the name at `place` reads, the same from every cell.
    fn of_name(place: i32, names: Names<'a>) -> References<'a> {
        let mut references = References::none(names);
        match names.at(place) {
            Some(ParsedDefinedName::CellReference(cell)) => {
                references
                    .found
                    .push(Reference::Cell((cell.sheet, cell.row, cell.column)));
            }
            Some(ParsedDefinedName::RangeReference(range))
                if range.left.sheet == range.right.sheet =>
            {
                references.found.push(Reference::Range {
                    sheet: range.left.sheet,
                    first_row: range.left.row.min(range.right.row),
                    first_column: range.left.column.min(range.right.column),
                    last_row: range.left.row.max(range.right.row),
                    last_column: range.left.column.max(range.right.column),
                });
            }
            Some(ParsedDefinedName::Formula(formula)) => {
                references = References::of(formula.node(), name_cell(place), names);
                if formula.reads_table() {
                    references.reads_anything();
                }
            }
            Some(
                ParsedDefinedName::MissingReference | ParsedDefinedName::InvalidDefinedNameFormula,
            ) => {}
            Some(
                ParsedDefinedName::RangeReference(_) | ParsedDefinedName::LambdaDefinition(..),
            )
            | None => references.reads_anything(),
        }
        references
    }

    fn reads_anything(&mut self) {
        self.volatile = true;
        self.reads_at_run_time = true;
    }

    fn visit_name(&mut self, name: &str, scope: Option<u32>, cell: CellKey) {
        match self.names.read(name, scope) {
            NameRead::Nothing => {}
            NameRead::Shared {
                place,
                gives_one_value,
            } => {
                self.found.push(Reference::Cell(name_cell(place)));
                self.shapeless_names += usize::from(!gives_one_value);
            }
            NameRead::FromEachCell(formula) => {
                let (sheet, row, column) = cell;
                let node = formula.read_from(CellReferenceIndex { sheet, column, row });
                let read = References::of(&node, cell, self.names);
                self.found.extend(read.found);
                self.volatile |= read.volatile;
                self.reads_at_run_time |= read.reads_at_run_time;
                self.reads_hidden_rows |= read.reads_hidden_rows;
                // Its references are those of this cell, so they no longer tell if they move.
                self.widened |= read.widened || read.has_bounded_ranges;
                self.has_bounded_ranges |= read.has_bounded_ranges;
                self.shapeless_names += usize::from(!formula.gives_one_value());
            }
            NameRead::Unknown => self.reads_anything(),
        }
    }

    fn hidden_rows_read(&self) -> Option<SheetsRead> {
        if !self.reads_hidden_rows {
            return None;
        }
        match self.found.first().map(Reference::sheet) {
            Some(sheet)
                if sheet != NAMES_SHEET
                    && self.found.iter().all(|found| found.sheet() == sheet) =>
            {
                Some(SheetsRead::One(sheet))
            }
            _ => Some(SheetsRead::Any),
        }
    }

    fn visit_all(&mut self, nodes: &'a [Node], cell: CellKey) {
        for node in nodes {
            self.visit(node, cell);
        }
    }

    // SUMIF reads from the first cell of its range to add as many as the criteria range has, so
    // one cell is a range that widens as the others do. INDEX may give the last cell of its
    // range, which leaves the shape of the criteria range to read past it.
    fn visit_sum_range(&mut self, node: &'a Node, shape: (i32, i32), cell: CellKey) {
        match node.without_parentheses() {
            Node::FunctionKind {
                kind: Function::Index,
                args,
            } if !args.is_empty() => {
                self.visit_first_cells(&args[0], shape, cell);
                self.visit_all(&args[1..], cell);
            }
            Node::FunctionKind {
                kind: Function::Xlookup,
                args,
            } if args.len() >= 3 => {
                self.visit_all(&args[..2], cell);
                self.visit_first_cells(&args[2], shape, cell);
                if let Some(not_found) = args.get(3) {
                    self.visit_sum_range(not_found, shape, cell);
                    self.visit_all(&args[4..], cell);
                }
            }
            Node::FunctionKind { kind, args } if picks_a_reference(kind) => {
                for (index, arg) in args.iter().enumerate() {
                    if is_deciding_argument(kind, index, args.len()) {
                        self.visit(arg, cell);
                    } else {
                        self.visit_sum_range(arg, shape, cell);
                    }
                }
            }
            Node::ImplicitIntersection { child, .. } => self.visit_first_cells(child, shape, cell),
            // The first cell of it is the first of what is read.
            node => self.visit_first_cells(node, (0, 0), cell),
        }
    }

    // What SUMIF may read when the first cell it adds is any of these.
    fn visit_first_cells(&mut self, node: &'a Node, shape: (i32, i32), cell: CellKey) {
        let first = self.found.len();
        self.visit(node, cell);
        self.widened |= shape != (0, 0);
        match node.without_parentheses() {
            Node::ReferenceKind { .. } | Node::RangeKind { .. } => {
                as_ranges(&mut self.found[first..], shape);
            }
            Node::NumberKind(_) | Node::StringKind(_) | Node::EmptyArgKind => {}
            Node::NamedVariableKind { name, .. } if self.written_for(name).is_some() => {
                as_ranges(&mut self.found[first..], shape);
            }
            // `A1#` or anything else, which only the evaluation tells.
            _ => {
                self.volatile = true;
                self.reads_at_run_time = true;
            }
        }
    }

    fn written_for(&self, variable: &str) -> Option<Reference> {
        let (_, written) = self
            .variables
            .iter()
            .rev()
            .find(|(name, _)| *name == variable)?;
        *written
    }

    // Visits what a variable is bound to and gives it when it is a cell or range as written.
    // Anything else is None, so that a variable never stands for more than one reference.
    fn visit_bound(&mut self, value: &'a Node, cell: CellKey) -> Option<Reference> {
        let first = self.found.len();
        self.visit(value, cell);
        match value.without_parentheses() {
            Node::ReferenceKind { .. }
            | Node::RangeKind { .. }
            | Node::NamedVariableKind { .. } => self.found.get(first).copied(),
            _ => None,
        }
    }

    fn visit_let(&mut self, pairs: &'a [Node], body: &'a Node, cell: CellKey) {
        self.has_variables = true;
        let outer = self.variables.len();
        for pair in pairs.chunks_exact(2) {
            let written = self.visit_bound(&pair[1], cell);
            if let Node::NamedVariableKind { name, .. } = &pair[0] {
                self.variables.push((name.as_str(), written));
            }
        }
        self.visit(body, cell);
        self.variables.truncate(outer);
    }

    fn visit_lambda(
        &mut self,
        parameters: impl Iterator<Item = (&'a str, Option<Reference>)>,
        body: &'a Node,
        cell: CellKey,
    ) {
        self.has_variables = true;
        let outer = self.variables.len();
        self.variables.extend(parameters);
        self.visit(body, cell);
        self.variables.truncate(outer);
    }

    // Whether what the node gives is no larger than the largest range written in it.
    fn tells_its_shape(&self, node: &Node) -> bool {
        match node.without_parentheses() {
            Node::ReferenceKind { .. }
            | Node::RangeKind { .. }
            | Node::ImplicitIntersection { .. }
            | Node::NumberKind(_)
            | Node::StringKind(_)
            | Node::EmptyArgKind => true,
            Node::NamedVariableKind { name, .. } => self.written_for(name).is_some(),
            Node::FunctionKind { kind, args } => match kind {
                Function::Index => args.first().is_some_and(|arg| self.tells_its_shape(arg)),
                Function::Xlookup => args
                    .iter()
                    .skip(2)
                    .take(2)
                    .all(|arg| self.tells_its_shape(arg)),
                kind if picks_a_reference(kind) => args.iter().enumerate().all(|(index, arg)| {
                    is_deciding_argument(kind, index, args.len()) || self.tells_its_shape(arg)
                }),
                _ => false,
            },
            _ => false,
        }
    }

    // The extent of `A1:INDEX(...)` is only known once evaluated, but not the range that holds
    // both ends wherever INDEX points. Anything else could give any cell.
    fn visit_range_between(&mut self, left: &'a Node, right: &'a Node, cell: CellKey) {
        if let (Some((one, one_chosen_by)), Some((other, other_chosen_by))) =
            (bounded_end(left), bounded_end(right))
        {
            let ends = [one, other].map(|node| written_reference(node, cell));
            if let [Some(first), Some(last)] = ends {
                if first.sheet() == last.sheet() {
                    self.found.push(match self.given.next() {
                        Some(area) => range_over(area),
                        None => range_holding(&first, &last),
                    });
                    self.ends.push([left, right]);
                    self.widened |= !move_in_step([one, other]);
                    self.has_bounded_ranges = true;
                    self.visit_all(one_chosen_by, cell);
                    self.visit_all(other_chosen_by, cell);
                    return;
                }
            }
        }
        self.visit(left, cell);
        self.visit(right, cell);
        self.reads_anything();
    }

    fn visit(&mut self, node: &'a Node, cell: CellKey) {
        with_room(|| self.visit_here(node, cell));
    }

    fn visit_here(&mut self, node: &'a Node, cell: CellKey) {
        match node {
            Node::ReferenceKind { .. } | Node::RangeKind { .. } => {
                self.found.extend(written_reference(node, cell));
            }
            Node::OpRangeKind { left, right } => self.visit_range_between(left, right, cell),
            Node::OpConcatenateKind { left, right }
            | Node::OpSumKind { left, right, .. }
            | Node::OpProductKind { left, right, .. }
            | Node::OpPowerKind { left, right }
            | Node::CompareKind { left, right, .. } => {
                self.visit(left, cell);
                self.visit(right, cell);
            }
            Node::FunctionKind { kind, args } => {
                let first = self.found.len();
                let shapeless_names = self.shapeless_names;
                match (kind, args.as_slice()) {
                    (Function::Sumif | Function::Averageif, [range, criterion, sum_range]) => {
                        self.visit(range, cell);
                        if !self.tells_its_shape(range) {
                            self.volatile = true;
                            self.reads_at_run_time = true;
                        }
                        let shape = largest_shape(&self.found[first..]);
                        self.visit(criterion, cell);
                        self.visit_sum_range(sum_range, shape, cell);
                    }
                    (Function::Let, [pairs @ .., body]) => self.visit_let(pairs, body, cell),
                    // LAMBDA as a file has it.
                    (Function::Lambda, [parameters @ .., body]) => {
                        let names = parameters.iter().filter_map(|parameter| match parameter {
                            Node::NamedVariableKind { name, .. } => {
                                Some((name.strip_prefix("_xlop.").unwrap_or(name), None))
                            }
                            _ => None,
                        });
                        self.visit_lambda(names, body, cell);
                    }
                    _ => self.visit_all(args, cell),
                }
                if reads_ranges_in_sum_range_shape(kind) {
                    self.widened |= widen_to_largest_shape(&mut self.found[first..]);
                    if self.shapeless_names > shapeless_names {
                        self.reads_anything();
                    }
                }
                self.volatile |= is_volatile(kind);
                self.reads_at_run_time |= reads_at_run_time(kind);
                self.reads_hidden_rows |= matches!(kind, Function::Subtotal);
            }
            Node::LambdaDefKind { parameters, body } => {
                let names = parameters.iter().map(|p| (p.name.as_str(), None));
                self.visit_lambda(names, body, cell);
            }
            Node::LambdaCallKind { lambda, args } => match lambda.as_ref() {
                Node::LambdaDefKind { parameters, body } => {
                    let written: Vec<Option<Reference>> = args
                        .iter()
                        .map(|value| self.visit_bound(value, cell))
                        .collect();
                    let given = written.into_iter().chain(std::iter::repeat(None));
                    let names = parameters.iter().map(|p| p.name.as_str());
                    self.visit_lambda(names.zip(given), body, cell);
                }
                lambda => {
                    self.visit(lambda, cell);
                    self.visit_all(args, cell);
                }
            },
            Node::NamedVariableKind { name, .. } => {
                let written = self.written_for(name);
                self.found.extend(written);
            }
            // Tables and named functions may point anywhere and can be redefined.
            Node::NamedFunctionKind { args, .. } => {
                self.visit_all(args, cell);
                self.volatile = true;
                self.reads_at_run_time = true;
            }
            Node::DefinedNameKind((name, scope, _)) => self.visit_name(name, *scope, cell),
            Node::TableNameKind(_) => self.reads_anything(),
            Node::ImplicitIntersection { child, .. }
            | Node::SpillRangeOperator { child }
            | Node::ParenthesesKind { child }
            | Node::UnaryKind { right: child, .. } => self.visit(child, cell),
            Node::BooleanKind(_)
            | Node::NumberKind(_)
            | Node::StringKind(_)
            | Node::WrongReferenceKind { .. }
            | Node::WrongRangeKind { .. }
            | Node::ArrayKind(_)
            | Node::ErrorKind(_)
            | Node::ParseErrorKind { .. }
            | Node::EmptyArgKind => {}
        }
    }
}

pub(crate) fn is_volatile(kind: &Function) -> bool {
    matches!(
        kind,
        Function::Now
            | Function::Today
            | Function::Rand
            | Function::Randbetween
            | Function::Randarray
            | Function::Indirect
            | Function::Offset
            | Function::Cell
            | Function::Info
    )
}

fn reads_at_run_time(kind: &Function) -> bool {
    matches!(
        kind,
        Function::Indirect | Function::Offset | Function::Cell | Function::Info
    )
}

// These read the range to add and every criteria range at the same offsets, so the smaller of
// them may be read past its end.
fn reads_ranges_in_sum_range_shape(kind: &Function) -> bool {
    matches!(
        kind,
        Function::Sumif
            | Function::Sumifs
            | Function::Averageif
            | Function::Averageifs
            | Function::Countif
            | Function::Countifs
            | Function::Minifs
            | Function::Maxifs
    )
}

fn picks_a_reference(kind: &Function) -> bool {
    matches!(
        kind,
        Function::If | Function::Ifs | Function::Switch | Function::Choose
    )
}

// Every reference as a range, `rows` and `columns` larger.
fn as_ranges(references: &mut [Reference], (rows, columns): (i32, i32)) {
    for reference in references {
        let (sheet, first_row, first_column, last_row, last_column) = bounds(reference);
        *reference = Reference::Range {
            sheet,
            first_row,
            first_column,
            last_row: last_row.saturating_add(rows).min(LAST_ROW),
            last_column: last_column.saturating_add(columns).min(LAST_COLUMN),
        };
    }
}

// The rows and columns past the first of the tallest and the widest range.
fn largest_shape(references: &[Reference]) -> (i32, i32) {
    let mut height = 0;
    let mut width = 0;
    for reference in references {
        if let Reference::Range {
            first_row,
            first_column,
            last_row,
            last_column,
            ..
        } = reference
        {
            height = height.max(last_row.saturating_sub(*first_row));
            width = width.max(last_column.saturating_sub(*first_column));
        }
    }
    (height, width)
}

// Whether any was of another shape.
fn widen_to_largest_shape(references: &mut [Reference]) -> bool {
    let (height, width) = largest_shape(references);
    let mut widened = false;
    for reference in references.iter_mut() {
        if let Reference::Range {
            first_row,
            first_column,
            last_row,
            last_column,
            ..
        } = reference
        {
            let last = (
                first_row.saturating_add(height),
                first_column.saturating_add(width),
            );
            widened |= last != (*last_row, *last_column);
            (*last_row, *last_column) = last;
        }
    }
    widened
}

// The sheets where hiding or showing a row can change what the formula gives, which no
// reference of it tells; None when it calls no SUBTOTAL.
pub(crate) fn hidden_rows_read(node: &Node) -> Option<SheetsRead> {
    References::of(node, (0, 1, 1), Names::untold()).hidden_rows_read()
}

// (sheet, first row, first column, last row, last column)
pub(crate) type PrecedentRect = (u32, i32, i32, i32, i32);

fn bounds(reference: &Reference) -> PrecedentRect {
    match *reference {
        Reference::Cell((sheet, row, column)) => (sheet, row, column, row, column),
        Reference::Range {
            sheet,
            first_row,
            first_column,
            last_row,
            last_column,
        } => (sheet, first_row, first_column, last_row, last_column),
    }
}

// Both on one sheet.
fn range_holding(one: &Reference, other: &Reference) -> Reference {
    let (sheet, row1, column1, row2, column2) = bounds(one);
    let (_, other_row1, other_column1, other_row2, other_column2) = bounds(other);
    Reference::Range {
        sheet,
        first_row: row1.min(other_row1),
        first_column: column1.min(other_column1),
        last_row: row2.max(other_row2),
        last_column: column2.max(other_column2),
    }
}

fn range_over(area: &CellArea) -> Reference {
    Reference::Range {
        sheet: area.sheet,
        first_row: area.first.0,
        first_column: area.first.1,
        last_row: area.last.0,
        last_column: area.last.1,
    }
}

fn areas_of(found: &[Reference]) -> Vec<CellArea> {
    found
        .iter()
        .map(|reference| {
            let (sheet, row1, column1, row2, column2) = bounds(reference);
            CellArea {
                sheet,
                first: (row1, column1),
                last: (row2, column2),
            }
        })
        .collect()
}

/// A range `left:right` with an end in INDEX, which is followed as the widest it can be.
pub(crate) struct RangeToIndex {
    pub(crate) ends: [Node; 2],
    /// Every cell the positions given to INDEX may read.
    pub(crate) read_by_positions: Vec<CellArea>,
}

/// Those written in the formula. `None` when what one of them gives cannot be told from the cells
/// its positions read.
pub(crate) fn ranges_to_index(
    node: &Node,
    cell: CellKey,
    names: Names,
) -> Option<Vec<RangeToIndex>> {
    let references = References::of(node, cell, names);
    if references.reads_at_run_time {
        return None;
    }
    let ranges = references.ends.iter().map(|ends| {
        let mut positions = References::none(names);
        for (_, chosen_by) in ends.iter().filter_map(|end| bounded_end(end)) {
            positions.visit_all(chosen_by, cell);
        }
        let is_told = !positions.volatile
            && !positions.has_variables
            && positions.shapeless_names == 0
            && positions
                .found
                .iter()
                .all(|found| found.sheet() != NAMES_SHEET);
        is_told.then(|| RangeToIndex {
            ends: ends.map(Node::clone),
            read_by_positions: areas_of(&positions.found),
        })
    });
    ranges.collect()
}

/// What the formula reads when its [ranges_to_index] give `given`.
pub(crate) fn areas_read(
    node: &Node,
    cell: CellKey,
    names: Names,
    given: &[CellArea],
) -> Vec<CellArea> {
    let mut references = References::none(names);
    references.given = given.iter();
    references.visit(node, cell);
    areas_of(&references.found)
}

// What a formula that is evaluated at every cell between `first` and `second` can read:
// each reference as the box covering where it lands for any of those cells, or None when
// the formula is volatile and so reads what it cannot tell beforehand. References move
// in step with the cell, so the corners bound all the cells between them.
pub(crate) fn precedent_rects(
    node: &Node,
    first: CellKey,
    second: CellKey,
    names: Names,
) -> Option<Vec<PrecedentRect>> {
    let at_first = References::of(node, first, names);
    let at_second = References::of(node, second, names);
    if at_first.volatile || at_second.volatile || at_first.found.len() != at_second.found.len() {
        return None;
    }
    let mut rects = Vec::with_capacity(at_first.found.len());
    for (one, other) in at_first.found.iter().zip(&at_second.found) {
        let (sheet, row1, column1, row2, column2) = bounds(one);
        let (other_sheet, other_row1, other_column1, other_row2, other_column2) = bounds(other);
        if sheet != other_sheet {
            return None;
        }
        rects.push((
            sheet,
            row1.min(other_row1),
            column1.min(other_column1),
            row2.max(other_row2),
            column2.max(other_column2),
        ));
    }
    Some(rects)
}

// A reference of a formula evaluated at many cells, as it lands for the anchor cell and
// whether it shifts with the row and with the column of the cell the formula is at.
#[derive(Clone)]
pub(crate) struct OffsetPrecedent {
    rect: PrecedentRect,
    moves_with_row: bool,
    moves_with_column: bool,
}

impl OffsetPrecedent {
    // The box this reference covers for the cells up to `shift` rows and columns from the
    // anchor cell.
    pub(crate) fn reach(&self, (rows, columns): (i32, i32)) -> PrecedentRect {
        let (sheet, row1, column1, row2, column2) = self.rect;
        (
            sheet,
            row1,
            column1,
            if self.moves_with_row {
                row2.saturating_add(rows)
            } else {
                row2
            },
            if self.moves_with_column {
                column2.saturating_add(columns)
            } else {
                column2
            },
        )
    }

    // The box this reference covers for the cell `rows` and `columns` away from the anchor cell.
    pub(crate) fn at(&self, (rows, columns): (i32, i32)) -> PrecedentRect {
        let (sheet, row1, column1, row2, column2) = self.rect;
        let rows = if self.moves_with_row { rows } else { 0 };
        let columns = if self.moves_with_column { columns } else { 0 };
        (
            sheet,
            row1.saturating_add(rows),
            column1.saturating_add(columns),
            row2.saturating_add(rows),
            column2.saturating_add(columns),
        )
    }

    pub(crate) fn moves_along(&self, axis: Axis) -> bool {
        match axis {
            Axis::Row => self.moves_with_row,
            Axis::Column => self.moves_with_column,
        }
    }

    pub(crate) fn with_rect(&self, rect: PrecedentRect) -> OffsetPrecedent {
        OffsetPrecedent {
            rect,
            ..self.clone()
        }
    }

    // The box of cells, as (first row, first column, last row, last column), whose formula
    // reads `cell` through this reference, or None when none does.
    pub(crate) fn readers_of(
        &self,
        (sheet, row, column): CellKey,
        anchor: (i32, i32),
    ) -> Option<(i32, i32, i32, i32)> {
        self.readers_of_area(&CellArea::of_cell((sheet, row, column)), anchor)
    }

    // The same for the cells whose formula reads any cell of `read`.
    pub(crate) fn readers_of_area(
        &self,
        read: &CellArea,
        (anchor_row, anchor_column): (i32, i32),
    ) -> Option<(i32, i32, i32, i32)> {
        let (rect_sheet, row1, column1, row2, column2) = self.rect;
        if rect_sheet != read.sheet {
            return None;
        }
        let rows = readers_on_axis(
            (read.first.0, read.last.0),
            row1,
            row2,
            anchor_row,
            self.moves_with_row,
        )?;
        let columns = readers_on_axis(
            (read.first.1, read.last.1),
            column1,
            column2,
            anchor_column,
            self.moves_with_column,
        )?;
        Some((rows.0, columns.0, rows.1, columns.1))
    }
}

fn readers_on_axis(
    (from, to): (i32, i32),
    first: i32,
    last: i32,
    anchor: i32,
    moves: bool,
) -> Option<(i32, i32)> {
    if moves {
        Some((
            from.saturating_sub(last).saturating_add(anchor),
            to.saturating_sub(first).saturating_add(anchor),
        ))
    } else if first <= to && from <= last {
        Some((i32::MIN, i32::MAX))
    } else {
        None
    }
}

// The references of a formula parsed for `anchor`, each marked with whether it shifts with
// the cell the formula is evaluated at. None when the formula is volatile or a reference
// does something else, such as swapping its ends: the probes at other cells tell. A range
// widened to the shape of another tells nothing of other cells, as either can grow with them,
// and neither does one that holds two that part.
// When neither of two cells in a row widens any, every reference is as it is written, and the
// ends of one both move or both stay: all keep their shape, so no cell widens any.
pub(crate) fn precedents_by_offset(
    node: &Node,
    anchor: CellKey,
    names: Names,
) -> Option<Vec<OffsetPrecedent>> {
    let (sheet, row, column) = anchor;
    let probe = |rows: i32, columns: i32| {
        References::of(
            node,
            (
                sheet,
                row.saturating_add(rows),
                column.saturating_add(columns),
            ),
            names,
        )
    };
    let base = probe(0, 0);
    let near = probe(1, 1);
    let far = probe(3, 7);
    if base.volatile
        || base.reads_hidden_rows
        || base.widened
        || near.widened
        || base.found.len() != near.found.len()
        || base.found.len() != far.found.len()
    {
        return None;
    }
    let mut precedents = Vec::with_capacity(base.found.len());
    for ((at_base, at_near), at_far) in base.found.iter().zip(&near.found).zip(&far.found) {
        let rect @ (rect_sheet, row1, column1, row2, column2) = bounds(at_base);
        let (near_sheet, near_row1, near_column1, near_row2, near_column2) = bounds(at_near);
        if near_sheet != rect_sheet {
            return None;
        }
        let moves_with_row =
            near_row1 == row1.saturating_add(1) && near_row2 == row2.saturating_add(1);
        let rows_stay = near_row1 == row1 && near_row2 == row2;
        let moves_with_column =
            near_column1 == column1.saturating_add(1) && near_column2 == column2.saturating_add(1);
        let columns_stay = near_column1 == column1 && near_column2 == column2;
        if !(moves_with_row || rows_stay) || !(moves_with_column || columns_stay) {
            return None;
        }
        let shifted = |value: i32, moves: bool, by: i32| {
            if moves {
                value.saturating_add(by)
            } else {
                value
            }
        };
        if bounds(at_far)
            != (
                rect_sheet,
                shifted(row1, moves_with_row, 3),
                shifted(column1, moves_with_column, 7),
                shifted(row2, moves_with_row, 3),
                shifted(column2, moves_with_column, 7),
            )
        {
            return None;
        }
        precedents.push(OffsetPrecedent {
            rect,
            moves_with_row,
            moves_with_column,
        });
    }
    Some(precedents)
}

// Finds the intervals with any of some rows in logarithmic time plus the number of matches.
struct RowIntervals<T> {
    // Sorted by first row. `max_last_row[mid]` holds the largest last row in the slice
    // that `mid` is the middle of, as in an implicit balanced search tree.
    intervals: Vec<(i32, i32, T)>,
    max_last_row: Vec<i32>,
}

impl<T: Copy + Ord> RowIntervals<T> {
    fn new() -> RowIntervals<T> {
        RowIntervals {
            intervals: Vec::new(),
            max_last_row: Vec::new(),
        }
    }

    fn push(&mut self, first_row: i32, last_row: i32, item: T) {
        self.intervals.push((first_row, last_row, item));
    }

    fn sort(&mut self) {
        self.intervals.sort();
        self.intervals.dedup();
        self.max_last_row.clear();
        self.max_last_row.resize(self.intervals.len(), i32::MIN);
        self.compute_max_last_row(0, self.intervals.len());
    }

    // Drops the intervals `change` gives nothing for.
    fn retain_changed(&mut self, mut change: impl FnMut((i32, i32, T)) -> Option<(i32, i32, T)>) {
        self.intervals
            .retain_mut(|interval| match change(*interval) {
                Some(changed) => {
                    *interval = changed;
                    true
                }
                None => false,
            });
        self.sort();
    }

    fn shrink_to_fit(&mut self) {
        self.intervals.shrink_to_fit();
        self.max_last_row.shrink_to_fit();
    }

    fn compute_max_last_row(&mut self, start: usize, end: usize) -> i32 {
        if start >= end {
            return i32::MIN;
        }
        let middle = start + (end - start) / 2;
        let left = self.compute_max_last_row(start, middle);
        let right = self.compute_max_last_row(middle + 1, end);
        let max = self.intervals[middle].1.max(left).max(right);
        self.max_last_row[middle] = max;
        max
    }

    fn for_each_meeting(&self, rows: (i32, i32), visit: &mut impl FnMut(T)) {
        self.visit_meeting(0, self.intervals.len(), rows, visit);
    }

    fn visit_meeting(
        &self,
        start: usize,
        end: usize,
        rows @ (from, to): (i32, i32),
        visit: &mut impl FnMut(T),
    ) {
        if start >= end {
            return;
        }
        let middle = start + (end - start) / 2;
        if self.max_last_row[middle] < from {
            return;
        }
        self.visit_meeting(start, middle, rows, visit);
        let (first_row, last_row, item) = self.intervals[middle];
        if first_row <= to {
            if from <= last_row {
                visit(item);
            }
            self.visit_meeting(middle + 1, end, rows, visit);
        }
    }
}

struct ColumnDependents {
    // (row, formula), sorted.
    cells: Vec<(i32, CellKey)>,
    ranges: RowIntervals<CellKey>,
}

// The sheets whose hidden rows a formula calling SUBTOTAL may leave out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SheetsRead {
    One(u32),
    // Several, or none it names.
    Any,
}

impl SheetsRead {
    pub(crate) fn any_of(self, sheets: &[u32]) -> bool {
        match self {
            SheetsRead::One(sheet) => sheets.contains(&sheet),
            SheetsRead::Any => !sheets.is_empty(),
        }
    }
}

// Who reads a cell: one formula or a block of them.
pub(crate) enum Reader {
    Cell(CellKey),
    Area(CellArea),
}

impl Reader {
    fn of(area: CellArea) -> Reader {
        if area.first == area.last {
            Reader::Cell((area.sheet, area.first.0, area.first.1))
        } else {
            Reader::Area(area)
        }
    }
}

// Entries of a formula that changed since the index was built stay until the next full
// evaluation rebuilds it: a stale entry only makes a recalculation do needless work.
pub(crate) struct DependencyIndex {
    columns: HashMap<(u32, i32), ColumnDependents>,
    wide_ranges: HashMap<u32, RowIntervals<(i32, i32, CellKey)>>,
    // Formulas filled over many cells, not kept in the columns. At most `MAX_AREAS`, as every
    // cell followed looks at all of them.
    runs: Vec<FormulaRun>,
    // By the place of the name, for each one that is read.
    name_readers: HashMap<i32, NameReaders>,
    // Those just found, whose references are still to be added.
    names_to_add: Vec<i32>,
    // What the names read may not be what they did when they were added.
    have_names_changed: bool,
    volatile: HashSet<CellKey>,
    reads_at_run_time: HashSet<CellKey>,
    hidden_row_readers: HashMap<CellKey, SheetsRead>,
    unsorted_columns: HashSet<(u32, i32)>,
    unsorted_sheets: HashSet<u32>,
    unsorted_names: HashSet<i32>,
}

impl DependencyIndex {
    pub(crate) fn new() -> DependencyIndex {
        DependencyIndex {
            columns: HashMap::new(),
            wide_ranges: HashMap::new(),
            runs: Vec::new(),
            name_readers: HashMap::new(),
            names_to_add: Vec::new(),
            have_names_changed: false,
            volatile: HashSet::new(),
            reads_at_run_time: HashSet::new(),
            hidden_row_readers: HashMap::new(),
            unsorted_columns: HashSet::new(),
            unsorted_sheets: HashSet::new(),
            unsorted_names: HashSet::new(),
        }
    }

    fn column(&mut self, sheet: u32, column: i32) -> &mut ColumnDependents {
        self.unsorted_columns.insert((sheet, column));
        self.columns
            .entry((sheet, column))
            .or_insert_with(|| ColumnDependents {
                cells: Vec::new(),
                ranges: RowIntervals::new(),
            })
    }

    // Lookups need a `sort` after the last `add`.
    pub(crate) fn add(&mut self, formula: CellKey, node: &Node, names: Names) {
        self.add_references(formula, References::of(node, formula, names));
        self.add_names_found(names);
    }

    fn add_names_found(&mut self, names: Names) {
        while let Some(place) = self.names_to_add.pop() {
            self.add_references(name_cell(place), References::of_name(place, names));
        }
    }

    pub(crate) fn names_have_changed(&mut self) {
        self.have_names_changed = true;
    }

    /// Adds again what the names read once it may have changed, and says whether it did.
    pub(crate) fn read_changed_names(&mut self, names: Names) -> bool {
        if !std::mem::take(&mut self.have_names_changed) {
            return false;
        }
        self.names_to_add = self.name_readers.keys().copied().collect();
        for place in self.names_to_add.clone() {
            self.forget_flags(name_cell(place));
        }
        self.add_names_found(names);
        true
    }

    fn readers_of_name(&mut self, place: i32) -> &mut NameReaders {
        self.unsorted_names.insert(place);
        let names_to_add = &mut self.names_to_add;
        self.name_readers.entry(place).or_insert_with(|| {
            names_to_add.push(place);
            NameReaders::default()
        })
    }

    fn add_references(&mut self, formula: CellKey, mut references: References) {
        references.found.sort_unstable();
        references.found.dedup();
        if references.volatile {
            self.volatile.insert(formula);
        }
        if references.reads_at_run_time {
            self.reads_at_run_time.insert(formula);
        }
        if let Some(sheets) = references.hidden_rows_read() {
            self.hidden_row_readers.insert(formula, sheets);
        }
        for reference in references.found {
            self.add_place(bounds(&reference), formula);
        }
    }

    fn add_place(&mut self, rect: PrecedentRect, formula: CellKey) {
        let (sheet, first_row, first_column, last_row, last_column) = rect;
        if sheet == NAMES_SHEET {
            self.readers_of_name(first_column).push(formula);
        } else if (first_row, first_column) == (last_row, last_column) {
            self.column(sheet, first_column)
                .cells
                .push((first_row, formula));
        } else if last_column.saturating_sub(first_column) < MAX_INDEXED_COLUMNS {
            for column in first_column..=last_column {
                self.column(sheet, column)
                    .ranges
                    .push(first_row, last_row, formula);
            }
        } else {
            self.unsorted_sheets.insert(sheet);
            self.wide_ranges
                .entry(sheet)
                .or_insert_with(RowIntervals::new)
                .push(first_row, last_row, (first_column, last_column, formula));
        }
    }

    /// Adds the formula `node` of every cell of `area` as one. False when each of them has to
    /// be added on its own.
    pub(crate) fn add_run(&mut self, area: CellArea, node: &Node, names: Names) -> bool {
        if self.runs.len() >= MAX_AREAS {
            return false;
        }
        match FormulaRun::new(area, node, names) {
            Some(run) => {
                for place in run.names_read() {
                    self.readers_of_name(place);
                }
                self.runs.push(run);
                self.add_names_found(names);
                true
            }
            None => false,
        }
    }

    /// When no other run fits, drops those of areas that `holds_formula` says hold none. Cells
    /// emptied or written one by one leave their run behind, which only costs its place.
    pub(crate) fn make_room_for_runs(&mut self, holds_formula: impl Fn(&CellArea) -> bool) {
        if self.runs.len() >= MAX_AREAS {
            self.runs.retain(|run| holds_formula(&run.area));
        }
    }

    #[cfg(test)]
    pub(crate) fn run_areas(&self) -> Vec<CellArea> {
        self.runs.iter().map(|run| run.area).collect()
    }

    /// Before the formulas the cells of `area` hold now are added, whatever they held.
    pub(crate) fn forget_area(&mut self, area: &CellArea) {
        self.runs.retain(|run| !area.covers(&run.area));
        self.volatile.retain(|cell| !area.contains(*cell));
        self.reads_at_run_time.retain(|cell| !area.contains(*cell));
        self.hidden_row_readers
            .retain(|cell, _| !area.contains(*cell));
    }

    pub(crate) fn forget_flags(&mut self, formula: CellKey) {
        self.volatile.remove(&formula);
        self.reads_at_run_time.remove(&formula);
        self.hidden_row_readers.remove(&formula);
    }

    /// Moves every formula and every place read with the rows or columns of `edit`, which only
    /// shifts them. What a deleted formula read goes, and so does who read a deleted cell: a
    /// formula that lost what it read, or reads a range the edit reaches into, has to be added
    /// again. The entries stay sorted, as no two lines trade places.
    pub(crate) fn shift(&mut self, edit: &LineEdit) {
        let moved = |(sheet, row, column): CellKey| -> Option<CellKey> {
            if sheet != edit.sheet {
                return Some((sheet, row, column));
            }
            let (row, column) = edit.cell(row, column)?;
            Some((sheet, row, column))
        };
        let on_rows = |sheet: u32| sheet == edit.sheet && edit.axis == Axis::Row;
        let on_columns = |sheet: u32| sheet == edit.sheet && edit.axis == Axis::Column;

        self.columns = std::mem::take(&mut self.columns)
            .into_iter()
            .filter_map(|((sheet, column), mut dependents)| {
                let column = if on_columns(sheet) {
                    edit.line(column)?
                } else {
                    column
                };
                dependents.cells.retain_mut(|(row, formula)| {
                    let landed = if on_rows(sheet) {
                        edit.line(*row)
                    } else {
                        Some(*row)
                    };
                    match (landed, moved(*formula)) {
                        (Some(landed), Some(moved)) => {
                            (*row, *formula) = (landed, moved);
                            true
                        }
                        _ => false,
                    }
                });
                if !dependents.ranges.intervals.is_empty() {
                    dependents.ranges.retain_changed(|(first, last, formula)| {
                        let (first, last) = if on_rows(sheet) {
                            edit.span(first, last)?
                        } else {
                            (first, last)
                        };
                        Some((first, last, moved(formula)?))
                    });
                }
                Some(((sheet, column), dependents))
            })
            .collect();
        for (sheet, ranges) in &mut self.wide_ranges {
            ranges.retain_changed(|(first, last, (first_column, last_column, formula))| {
                let (first, last) = if on_rows(*sheet) {
                    edit.span(first, last)?
                } else {
                    (first, last)
                };
                let (first_column, last_column) = if on_columns(*sheet) {
                    edit.span(first_column, last_column)?
                } else {
                    (first_column, last_column)
                };
                Some((first, last, (first_column, last_column, moved(formula)?)))
            });
        }
        let move_all = |cells: &mut HashSet<CellKey>| {
            *cells = std::mem::take(cells)
                .into_iter()
                .filter_map(moved)
                .collect();
        };
        move_all(&mut self.volatile);
        move_all(&mut self.reads_at_run_time);
        self.hidden_row_readers = std::mem::take(&mut self.hidden_row_readers)
            .into_iter()
            .filter_map(|(formula, sheets)| Some((moved(formula)?, sheets)))
            .collect();

        for readers in self.name_readers.values_mut() {
            readers.shift(edit);
        }
        // A name can stay as it is while the cells it reads move.
        self.names_have_changed();

        for run in std::mem::take(&mut self.runs) {
            let ShiftedRun { runs, apart } = run.shifted(edit);
            for run in runs {
                if self.runs.len() < MAX_AREAS {
                    self.runs.push(run);
                } else {
                    self.add_apart(run.places());
                }
            }
            self.add_apart(apart);
        }
        self.sort();
    }

    fn add_apart(&mut self, places: impl IntoIterator<Item = (PrecedentRect, CellKey)>) {
        for (rect, formula) in places {
            self.add_place(rect, formula);
        }
    }

    // Every entry, those of a run one by one.
    #[cfg(test)]
    fn entries(&self) -> HashSet<String> {
        let mut entries = HashSet::new();
        for (key, dependents) in &self.columns {
            for cell in &dependents.cells {
                entries.insert(format!("column {key:?}: {cell:?}"));
            }
            for range in &dependents.ranges.intervals {
                entries.insert(format!("column {key:?}: {range:?}"));
            }
        }
        for (sheet, ranges) in &self.wide_ranges {
            for range in &ranges.intervals {
                entries.insert(format!("sheet {sheet}: {range:?}"));
            }
        }
        for (place, readers) in &self.name_readers {
            for cell in readers.areas().iter().flat_map(CellArea::cells) {
                entries.insert(format!("name {place}: {cell:?}"));
            }
        }
        for formula in &self.volatile {
            entries.insert(format!("volatile {formula:?}"));
        }
        for formula in &self.reads_at_run_time {
            entries.insert(format!("reads at run time {formula:?}"));
        }
        for reader in &self.hidden_row_readers {
            entries.insert(format!("reads hidden rows {reader:?}"));
        }
        for run in &self.runs {
            let mut each = DependencyIndex::new();
            each.add_apart(run.places());
            each.sort();
            entries.extend(each.entries());
        }
        entries
    }

    #[cfg(test)]
    pub(crate) fn missing_from(&self, whole: &DependencyIndex) -> Vec<String> {
        let kept = self.entries();
        let mut missing: Vec<String> = whole
            .entries()
            .into_iter()
            .filter(|entry| !kept.contains(entry))
            .collect();
        missing.sort();
        missing
    }

    // Only once built: shrinking after each edit would reallocate a large column twice.
    pub(crate) fn shrink_to_fit(&mut self) {
        for column in self.columns.values_mut() {
            column.cells.shrink_to_fit();
            column.ranges.shrink_to_fit();
        }
        for ranges in self.wide_ranges.values_mut() {
            ranges.shrink_to_fit();
        }
        for readers in self.name_readers.values_mut() {
            readers.shrink_to_fit();
        }
    }

    pub(crate) fn sort(&mut self) {
        for key in self.unsorted_columns.drain() {
            if let Some(column) = self.columns.get_mut(&key) {
                column.cells.sort();
                column.cells.dedup();
                column.ranges.sort();
            }
        }
        for sheet in self.unsorted_sheets.drain() {
            if let Some(ranges) = self.wide_ranges.get_mut(&sheet) {
                ranges.sort();
            }
        }
        for place in self.unsorted_names.drain() {
            if let Some(readers) = self.name_readers.get_mut(&place) {
                readers.join();
            }
        }
    }

    // Visits who reads any cell of `read`, more than once when it reads several, and returns the
    // entries examined, including wide ranges over other columns of the rows.
    pub(crate) fn for_each_reader(&self, read: &CellArea, visit: &mut impl FnMut(Reader)) -> usize {
        let CellArea { sheet, first, last } = *read;
        let rows = (first.0, last.0);
        let mut examined = 0;
        if sheet == NAMES_SHEET {
            for readers in (first.1..=last.1).filter_map(|place| self.name_readers.get(&place)) {
                examined += readers.areas().len();
                for area in readers.areas() {
                    visit(Reader::of(*area));
                }
            }
            return examined + self.for_each_reader_in_runs(read, visit);
        }
        let mut in_column = |dependents: &ColumnDependents| {
            let start = dependents.cells.partition_point(|(row, _)| *row < rows.0);
            for (_, formula) in dependents.cells[start..]
                .iter()
                .take_while(|(row, _)| *row <= rows.1)
            {
                examined += 1;
                visit(Reader::Cell(*formula));
            }
            dependents.ranges.for_each_meeting(rows, &mut |formula| {
                examined += 1;
                visit(Reader::Cell(formula));
            });
        };
        for column in first.1..=last.1 {
            if let Some(dependents) = self.columns.get(&(sheet, column)) {
                in_column(dependents);
            }
        }
        if let Some(wide) = self.wide_ranges.get(&sheet) {
            wide.for_each_meeting(rows, &mut |(first_column, last_column, formula)| {
                examined += 1;
                if first_column <= last.1 && first.1 <= last_column {
                    visit(Reader::Cell(formula));
                }
            });
        }
        examined + self.for_each_reader_in_runs(read, visit)
    }

    fn for_each_reader_in_runs(&self, read: &CellArea, visit: &mut impl FnMut(Reader)) -> usize {
        let mut examined = 0;
        for readers in self.runs.iter().flat_map(|run| run.readers_of(read)) {
            examined += 1;
            visit(Reader::of(readers));
        }
        examined
    }

    pub(crate) fn has_reads_at_run_time(&self) -> bool {
        !self.reads_at_run_time.is_empty()
    }

    pub(crate) fn direct_dependents_on_sheet(
        &self,
        target: CellKey,
        sheet: u32,
        visit: &mut impl FnMut((i32, i32)),
    ) {
        let is_name = |(sheet, _, _): &CellKey| *sheet == NAMES_SHEET;
        let mut names: HashSet<CellKey> = self
            .reads_at_run_time
            .iter()
            .copied()
            .filter(is_name)
            .collect();
        let mut pending: Vec<CellKey> = names.iter().copied().chain([target]).collect();
        while let Some(read) = pending.pop() {
            self.for_each_reader(&CellArea::of_cell(read), &mut |reader| match reader {
                Reader::Cell(cell) if is_name(&cell) => {
                    if names.insert(cell) {
                        pending.push(cell);
                    }
                }
                Reader::Cell((dep_sheet, row, column)) => {
                    if dep_sheet == sheet {
                        visit((row, column));
                    }
                }
                Reader::Area(area) => {
                    if area.sheet == sheet {
                        area.cells()
                            .for_each(|(_, row, column)| visit((row, column)));
                    }
                }
            });
        }
        for &(dep_sheet, row, column) in &self.reads_at_run_time {
            if dep_sheet == sheet {
                visit((row, column));
            }
        }
    }

    // None when following the dependents would cost more than evaluating everything.
    // Hiding or showing rows changes what the formulas calling SUBTOTAL over them give, so
    // they start the walk as volatile formulas do. Those reaching a sheet through INDIRECT are
    // volatile already.
    pub(crate) fn affected_by(
        &self,
        edited: &[CellKey],
        edited_areas: &[CellArea],
        sheets_with_rows_shown_or_hidden: &[u32],
    ) -> Option<CellSet> {
        let mut start: Vec<CellKey> = edited.iter().chain(&self.volatile).copied().collect();
        if !sheets_with_rows_shown_or_hidden.is_empty() {
            start.extend(
                self.hidden_row_readers
                    .iter()
                    .filter(|(_, sheets)| sheets.any_of(sheets_with_rows_shown_or_hidden))
                    .map(|(formula, _)| *formula),
            );
        }
        self.reach(start, edited_areas.to_vec(), usize::MAX)
    }

    // As `affected_by`, and `None` too when more than `max_cells` are reached.
    pub(crate) fn affected_within(&self, edited: &[CellKey], max_cells: usize) -> Option<CellSet> {
        let start = edited.iter().chain(&self.volatile).copied().collect();
        self.reach(start, Vec::new(), max_cells)
    }

    // The cells and everything that reads them, directly or not; volatile formulas only
    // when they read one. `None` when more than `max_cells` are reached or the walk is too long.
    pub(crate) fn dependents_of(&self, cells: &[CellKey], max_cells: usize) -> Option<CellSet> {
        self.reach(cells.to_vec(), Vec::new(), max_cells)
    }

    fn reach(
        &self,
        mut pending: Vec<CellKey>,
        mut pending_areas: Vec<CellArea>,
        max_cells: usize,
    ) -> Option<CellSet> {
        let mut affected = CellSet::default();
        let mut names = Vec::new();
        let mut visits = 0usize;
        // Kept from cell to cell: a large edit goes through millions.
        let mut reached = Vec::new();
        loop {
            reached.clear();
            if let Some(area) = pending_areas.pop() {
                for part in affected.outside_areas(area) {
                    if affected.insert_area(part) {
                        reached.push(part);
                    } else {
                        visits += part.count();
                        pending.extend(part.cells());
                    }
                }
            } else if let Some((sheet, row, column)) = pending.pop() {
                if affected.insert((sheet, row, column)) {
                    reached.push(CellArea::of_cell((sheet, row, column)));
                    if sheet == NAMES_SHEET {
                        names.push((sheet, row, column));
                    }
                }
            } else {
                for name in names {
                    affected.remove_single(name);
                }
                return Some(affected);
            }
            for area in &reached {
                visits += self.for_each_reader(area, &mut |reader| match reader {
                    Reader::Cell(cell) => {
                        if !affected.contains(cell) {
                            pending.push(cell);
                        }
                    }
                    Reader::Area(area) => pending_areas.push(area),
                });
            }
            if visits > MAX_DEPENDENT_VISITS || affected.len() > max_cells {
                return None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::{precedent_rects, precedents_by_offset, DependencyIndex, RowIntervals};
    use crate::expressions::parser::{Child, Node};
    use crate::expressions::token::OpSum;
    use crate::functions::Function;
    use crate::name_dependencies::Names;

    fn reference(absolute_row: bool, absolute_column: bool, row: i32, column: i32) -> Node {
        Node::ReferenceKind {
            sheet_name: None,
            sheet_index: 0,
            absolute_row,
            absolute_column,
            row,
            column,
            structured: None,
        }
    }

    // `=$B1+C$2` parsed for A1.
    fn mixed_sum() -> Node {
        Node::OpSumKind {
            kind: OpSum::Add,
            left: Child::new(reference(false, true, 0, 2)),
            right: Child::new(reference(true, false, 2, 2)),
        }
    }

    fn range(row1: i32, row2: i32, absolute: bool) -> Node {
        Node::RangeKind {
            sheet_name: None,
            sheet_index: 0,
            absolute_row1: absolute,
            absolute_column1: absolute,
            row1,
            column1: row1,
            absolute_row2: absolute,
            absolute_column2: absolute,
            row2,
            column2: row2,
            structured: None,
        }
    }

    #[test]
    fn dependents_of_stops_past_the_cells_allowed() {
        // A2 reads A1, A3 reads A2, and so on: every cell below A1 is a dependent of it.
        let mut index = DependencyIndex::new();
        for row in 1..=5 {
            index.add(
                (0, row, 1),
                &reference(false, false, -1, 0),
                Names::untold(),
            );
        }
        index.sort();
        let all = index.dependents_of(&[(0, 0, 1)], 6).unwrap();
        assert_eq!(all.len(), 6);
        assert!(index.dependents_of(&[(0, 0, 1)], 5).is_none());
    }

    #[test]
    fn extreme_offsets_saturate_instead_of_overflowing() {
        let reference = Node::ReferenceKind {
            sheet_name: None,
            sheet_index: 0,
            absolute_row: false,
            absolute_column: false,
            row: i32::MAX,
            column: i32::MAX,
            structured: None,
        };
        let sumif = Node::FunctionKind {
            kind: Function::Sumif,
            args: vec![range(i32::MIN, i32::MAX, true), range(i32::MAX, 1, false)],
        };
        let mut index = DependencyIndex::new();
        index.add((0, i32::MAX, i32::MAX), &reference, Names::untold());
        index.add((0, i32::MAX, i32::MAX), &sumif, Names::untold());
        index.sort();
        assert!(index
            .affected_by(&[(0, i32::MAX, i32::MAX)], &[], &[])
            .is_some());
    }

    #[test]
    fn row_intervals_find_exactly_the_intervals_containing_a_row() {
        let spans = [
            (1, 10),
            (2, 2),
            (3, 8),
            (5, 5),
            (1, 1_000),
            (9, 12),
            (20, 30),
        ];
        let mut intervals = RowIntervals::new();
        for (index, (first, last)) in spans.iter().enumerate() {
            intervals.push(*first, *last, index);
        }
        intervals.sort();
        for row in 0..40 {
            let mut found = Vec::new();
            intervals.for_each_meeting((row, row), &mut |index| found.push(index));
            found.sort();
            let expected: Vec<usize> = (0..spans.len())
                .filter(|index| (spans[*index].0..=spans[*index].1).contains(&row))
                .collect();
            assert_eq!(found, expected, "row {row}");
            let mut found = Vec::new();
            intervals.for_each_meeting((row, row + 4), &mut |index| found.push(index));
            found.sort();
            let expected: Vec<usize> = (0..spans.len())
                .filter(|index| spans[*index].0 <= row + 4 && spans[*index].1 >= row)
                .collect();
            assert_eq!(found, expected, "rows {row} and 4 more");
        }
    }

    #[test]
    fn offset_precedents_tell_which_cells_read_an_edited_one() {
        let precedents = precedents_by_offset(&mixed_sum(), (0, 1, 1), Names::untold()).unwrap();
        assert_eq!(precedents.len(), 2);
        // $B1 follows the row of the cell and stays in column B.
        assert_eq!(
            precedents[0].readers_of((0, 5, 2), (1, 1)),
            Some((5, i32::MIN, 5, i32::MAX))
        );
        assert_eq!(precedents[0].readers_of((0, 5, 3), (1, 1)), None);
        // C$2 follows the column of the cell and stays in row 2.
        assert_eq!(
            precedents[1].readers_of((0, 2, 7), (1, 1)),
            Some((i32::MIN, 5, i32::MAX, 5))
        );
        assert_eq!(precedents[1].readers_of((0, 3, 7), (1, 1)), None);
        // Up to 10 rows and 4 columns from A1 they can reach (11, 2) and (2, 7).
        assert_eq!(precedents[0].reach((10, 4)), (0, 1, 2, 11, 2));
        assert_eq!(precedents[1].reach((10, 4)), (0, 2, 3, 2, 7));
    }

    #[test]
    fn offset_precedents_refuse_what_they_cannot_tell() {
        let rand = Node::FunctionKind {
            kind: Function::Rand,
            args: Vec::new(),
        };
        assert!(precedents_by_offset(&rand, (0, 1, 1), Names::untold()).is_none());
        // `$A$5:A1` swaps its ends once the cell is below row 5.
        let swapping = Node::RangeKind {
            sheet_name: None,
            sheet_index: 0,
            absolute_row1: true,
            absolute_column1: true,
            row1: 5,
            column1: 1,
            absolute_row2: false,
            absolute_column2: false,
            row2: 0,
            column2: 0,
            structured: None,
        };
        assert!(precedents_by_offset(&swapping, (0, 1, 1), Names::untold()).is_none());
    }

    #[test]
    fn precedent_rects_cover_every_cell_between_the_corners() {
        assert_eq!(
            precedent_rects(&mixed_sum(), (0, 1, 1), (0, 10, 4), Names::untold()).unwrap(),
            vec![(0, 1, 2, 10, 2), (0, 2, 3, 2, 6)]
        );
    }
}

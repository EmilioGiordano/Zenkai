//! What inserting, deleting or moving rows or columns does to every formula, worked out before
//! the first cell is written: the formulas to store, and the cells whose value may differ.
//!
//! A formula stores its relative references as distances, so cells holding the same formula
//! change alike wherever none of their references crosses the edit. Such a stretch of cells is
//! worked out once.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::constants::{LAST_COLUMN, LAST_ROW};
use crate::data_table::INPUT_LOST;
use crate::dependency_index::{precedent_rects, CellKey};
use crate::expressions::parser::displace::{displace, CellMove, Displaced};
use crate::expressions::parser::static_analysis::{run_static_analysis_on_node, StaticResult};
use crate::expressions::parser::stringify::to_rc_format;
use crate::expressions::parser::structured_reference::{any_node, TableMoves};
use crate::expressions::parser::Node;
use crate::functions::Function;
use crate::line_edit::{Axis, LineEdit, LostFormula};
use crate::model::Model;
use crate::name_dependencies::Names;
use crate::types::{Cell, FormulaValue};

// The formulas an edit changes in one sheet.
#[derive(Default)]
pub(crate) struct FormulaPlan {
    pub(crate) added: Vec<(String, Node, StaticResult)>,
    // By the cell's place before the edit.
    pub(crate) changed: Vec<(i32, i32, i32)>,
    // An array formula, or a cell one spilled into.
    pub(crate) has_arrays: bool,
}

pub(crate) struct EditPlan {
    pub(crate) sheets: Vec<FormulaPlan>,
    // The formulas the opposite edit would not give back.
    pub(crate) lost: Vec<LostFormula>,
    /// The formula cells, where they land, whose value the edit alone may change. What reads
    /// them is not among them. `None` when every formula has to be evaluated.
    pub(crate) stale: Option<Vec<CellKey>>,
    /// The formula cells, where they were, that may give another value once the edit is done.
    /// Only when the workbook keeps the values of a circle.
    pub(crate) other_values: Vec<CellKey>,
}

// Cells from (row, column) to (row, column), both included.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stretch {
    first: (i32, i32),
    last: (i32, i32),
}

impl Stretch {
    fn holds(&self, (row, column): (i32, i32)) -> bool {
        (self.first.0..=self.last.0).contains(&row)
            && (self.first.1..=self.last.1).contains(&column)
    }
}

#[derive(Clone, Copy)]
enum Change {
    Same,
    To { formula: i32, lossy: bool },
}

#[derive(Clone, Copy)]
struct Outcome {
    change: Change,
    // Whether the formula gives the same value where it lands.
    steady: bool,
    // As `steady`, or it takes in blank lines that change nothing. Its reads are other ones.
    keeps_value: bool,
}

#[derive(Clone, Copy)]
enum Alike {
    No,
    Yes(Outcome),
}

// The stretches kept for a formula, the last ones worked out. Cells come row by row, so an edit
// of columns goes back and forth between the stretches of a row.
const KEPT_STRETCHES: usize = 4;

// How far a formula was looked at. Many workbooks hold formulas used once, for which working
// out the stretch would only cost more.
#[derive(Clone, Copy)]
enum Seen {
    Never,
    Once,
    // By the place of its stretches in `SheetPlanner::stretches`.
    Stretches(u32),
}

struct SheetPlanner<'m> {
    edit: &'m LineEdit,
    tables: Option<&'m TableMoves>,
    names: Names<'m>,
    sheet: u32,
    formulas: &'m [String],
    plan: FormulaPlan,
    known: Option<HashMap<String, i32>>,
    keeps_circles: bool,
    seen: Vec<Seen>,
    stretches: Vec<Vec<(Stretch, Alike)>>,
}

impl SheetPlanner<'_> {
    // Where a cell of this sheet lands.
    fn landing(&self, (row, column): (i32, i32)) -> Option<(i32, i32)> {
        if self.sheet == self.edit.sheet {
            self.edit.cell(row, column)
        } else {
            Some((row, column))
        }
    }

    fn displaced(&self, node: &Node, from: (i32, i32), to: (i32, i32)) -> Displaced {
        displace(
            node,
            &CellMove {
                edit: self.edit,
                tables: self.tables,
                from,
                to,
            },
        )
    }

    fn outcome(
        &mut self,
        formula: usize,
        node: &Node,
        from: (i32, i32),
        to: (i32, i32),
    ) -> Result<Outcome, String> {
        match self.seen[formula] {
            Seen::Never => self.seen[formula] = Seen::Once,
            Seen::Once => {
                let index = u32::try_from(self.stretches.len())
                    .map_err(|_| "Too many formulas in the sheet".to_string())?;
                self.stretches.push(Vec::new());
                self.seen[formula] = Seen::Stretches(index);
            }
            Seen::Stretches(_) => {}
        }
        if let Seen::Stretches(index) = self.seen[formula] {
            if let Alike::Yes(outcome) = self.alike(index as usize, node, from)? {
                return Ok(outcome);
            }
        }
        let displaced = self.displaced(node, from, to);
        let steady = self.is_steady(node, from, from);
        Ok(Outcome {
            change: self.store(displaced)?,
            steady,
            keeps_value: steady || self.ignores_new_lines(node, from, from),
        })
    }

    // The formula that `store` gave this index.
    fn node_of<'n>(&'n self, index: i32, parsed: &'n [(Node, StaticResult)]) -> Option<&'n Node> {
        let index = usize::try_from(index).ok()?;
        match index.checked_sub(self.formulas.len()) {
            Some(added) => self.plan.added.get(added).map(|(_, node, _)| node),
            None => parsed.get(index).map(|(node, _)| node),
        }
    }

    // What becomes of the formula in the stretch that holds `at`.
    fn alike(&mut self, index: usize, node: &Node, at: (i32, i32)) -> Result<Alike, String> {
        let kept = self.stretches[index].iter().find(|kept| kept.0.holds(at));
        if let Some((_, alike)) = kept {
            return Ok(*alike);
        }
        let Some(entry) = self.stretch_around(node, at)? else {
            return Ok(Alike::No);
        };
        let kept = &mut self.stretches[index];
        kept.truncate(KEPT_STRETCHES - 1);
        kept.insert(0, entry);
        Ok(entry.1)
    }

    // The cells around `at` for which every reference of the formula lies on the same side of
    // everything the edit tells apart, and what becomes of the formula in all of them. `None`
    // for an edit that does not only shift lines.
    fn stretch_around(
        &mut self,
        node: &Node,
        at: (i32, i32),
    ) -> Result<Option<(Stretch, Alike)>, String> {
        let Some(stretch) = stretch_of(self.edit, node, at) else {
            return Ok(None);
        };
        let (Some(first_landing), Some(last_landing)) =
            (self.landing(stretch.first), self.landing(stretch.last))
        else {
            return Ok(None);
        };
        // From one cell to the next, every distance the formula stores either stays or changes
        // by one, all along the stretch. Equal at both ends, it is the same formula throughout.
        let first = self.displaced(node, stretch.first, first_landing);
        let last = self.displaced(node, stretch.last, last_landing);
        if first != last {
            return Ok(Some((stretch, Alike::No)));
        }
        let steady = self.is_steady(node, stretch.first, stretch.last);
        let outcome = Outcome {
            change: self.store(first)?,
            steady,
            keeps_value: steady || self.ignores_new_lines(node, stretch.first, stretch.last),
        };
        Ok(Some((stretch, Alike::Yes(outcome))))
    }

    // Whether the formula gives the same value after the edit in every cell from `first` to
    // `last`, provided the cells it reads keep theirs.
    fn is_steady(&self, node: &Node, first: (i32, i32), last: (i32, i32)) -> bool {
        if !ignores_position(node, self.names) {
            return false;
        }
        let key = |(row, column): (i32, i32)| (self.sheet, row, column);
        precedent_rects(node, key(first), key(last), self.names).is_some_and(|rects| {
            rects.iter().all(|&(sheet, row1, column1, row2, column2)| {
                sheet != self.edit.sheet
                    || match self.edit.axis {
                        Axis::Row => self.edit.keeps_together(row1, row2),
                        Axis::Column => self.edit.keeps_together(column1, column2),
                    }
            })
        })
    }

    // Whether blank lines anywhere in what the formula reads leave its value as it is.
    fn ignores_new_lines(&self, node: &Node, first: (i32, i32), last: (i32, i32)) -> bool {
        if !self.keeps_circles || !self.edit.is_insert() || !ignores_position(node, self.names) {
            return false;
        }
        let reads_blanks = any_node(node, &|node| {
            matches!(node, Node::FunctionKind { kind, .. }
                if reads(kind) == Some(Reads::Ranges) && !ignores_blanks(kind))
        });
        let key = |(row, column): (i32, i32)| (self.sheet, row, column);
        !reads_blanks
            && precedent_rects(node, key(first), key(last), self.names).is_some_and(|rects| {
                rects.iter().all(|&(_, row1, column1, row2, column2)| {
                    row1 >= 1 && column1 >= 1 && row2 <= LAST_ROW && column2 <= LAST_COLUMN
                })
            })
    }

    fn store(&mut self, displaced: Displaced) -> Result<Change, String> {
        let Displaced::Changed { node, lossy } = displaced else {
            return Ok(Change::Same);
        };
        let text = to_rc_format(&node);
        let formulas = self.formulas;
        let known = self.known.get_or_insert_with(|| {
            let mut known = HashMap::with_capacity(formulas.len());
            for (index, text) in (0..).zip(formulas) {
                known.entry(text.clone()).or_insert(index);
            }
            known
        });
        let formula = match known.get(&text) {
            Some(index) => *index,
            None => {
                let index = formulas.len() + self.plan.added.len();
                let index = i32::try_from(index)
                    .map_err(|_| "Too many formulas in the sheet".to_string())?;
                known.insert(text.clone(), index);
                let static_result = run_static_analysis_on_node(&node);
                self.plan.added.push((text, node, static_result));
                index
            }
        };
        Ok(Change::To { formula, lossy })
    }
}

// The stretch along one axis around the line `at`, given where others start.
fn between(starts: impl Iterator<Item = i64>, at: i32, limit: i32) -> (i32, i32) {
    let at = i64::from(at);
    let (mut first, mut next) = (1, i64::from(limit) + 1);
    for start in starts {
        if start <= at {
            first = first.max(start);
        } else {
            next = next.min(start);
        }
    }
    (first as i32, (next - 1) as i32)
}

fn stretch_of(edit: &LineEdit, node: &Node, at: (i32, i32)) -> Option<Stretch> {
    let edited = edit.stretch_starts()?;
    let other = |limit: i32| vec![1, i64::from(limit) + 1];
    let (row_lines, column_lines) = match edit.axis {
        Axis::Row => (edited, other(LAST_COLUMN)),
        Axis::Column => (other(LAST_ROW), edited),
    };
    // Where the line of a reference starts a stretch, as the line of the cell reading it, and
    // where the two ends of a range trade places.
    let rows = RefCell::new(row_lines.clone());
    let columns = RefCell::new(column_lines.clone());
    let one = |starts: &RefCell<Vec<i64>>, lines: &[i64], line: i32, absolute: bool| {
        if !absolute {
            let mut starts = starts.borrow_mut();
            starts.extend(lines.iter().map(|start| start - i64::from(line)));
        }
    };
    let two = |starts: &RefCell<Vec<i64>>, (line1, absolute1): (i32, bool), (line2, absolute2)| {
        let meet = match (absolute1, absolute2) {
            (true, false) => i64::from(line1) - i64::from(line2),
            (false, true) => i64::from(line2) - i64::from(line1),
            _ => return,
        };
        starts.borrow_mut().extend([meet, meet + 1]);
    };
    any_node(node, &|node| {
        match node {
            Node::ReferenceKind {
                absolute_row,
                absolute_column,
                row,
                column,
                ..
            } => {
                one(&rows, &row_lines, *row, *absolute_row);
                one(&columns, &column_lines, *column, *absolute_column);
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
                one(&rows, &row_lines, *row1, *absolute_row1);
                one(&rows, &row_lines, *row2, *absolute_row2);
                one(&columns, &column_lines, *column1, *absolute_column1);
                one(&columns, &column_lines, *column2, *absolute_column2);
                two(&rows, (*row1, *absolute_row1), (*row2, *absolute_row2));
                two(
                    &columns,
                    (*column1, *absolute_column1),
                    (*column2, *absolute_column2),
                );
            }
            _ => {}
        }
        false
    });
    let (first_row, last_row) = between(rows.into_inner().into_iter(), at.0, LAST_ROW);
    let (first_column, last_column) = between(columns.into_inner().into_iter(), at.1, LAST_COLUMN);
    Some(Stretch {
        first: (first_row, first_column),
        last: (last_row, last_column),
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Reads {
    Values,
    // Takes a range whole, whatever cell the formula is in.
    Ranges,
}

// What a function does with its arguments, for those known to depend on nothing else: not on
// the cell the formula is in, nor on where the cells it reads are. The rest, and any added
// later, count as depending on both, which only makes their formulas be evaluated.
// SUMIF and the rest of its family are left out: they read past the ranges they are given,
// and evaluating them again keeps their totals for the next edit. SUBTOTAL is left out as it
// tells the rows a filter hides from the others, and the edit may take the filter away.
fn reads(kind: &Function) -> Option<Reads> {
    match kind {
        Function::Abs
        | Function::Ceiling
        | Function::Concatenate
        | Function::Date
        | Function::Datevalue
        | Function::Day
        | Function::Days
        | Function::Edate
        | Function::Eomonth
        | Function::Exact
        | Function::Exp
        | Function::False
        | Function::Find
        | Function::Floor
        | Function::Hour
        | Function::If
        | Function::Iferror
        | Function::Ifna
        | Function::Ifs
        | Function::Int
        | Function::Isblank
        | Function::Iserr
        | Function::Iserror
        | Function::Isna
        | Function::Isnumber
        | Function::Istext
        | Function::Left
        | Function::Len
        | Function::Ln
        | Function::Log
        | Function::Log10
        | Function::Lower
        | Function::Mid
        | Function::Minute
        | Function::Mod
        | Function::Month
        | Function::N
        | Function::Not
        | Function::Pi
        | Function::Power
        | Function::Proper
        | Function::Quotient
        | Function::Replace
        | Function::Rept
        | Function::Right
        | Function::Round
        | Function::Rounddown
        | Function::Roundup
        | Function::Search
        | Function::Second
        | Function::Sign
        | Function::Sqrt
        | Function::Substitute
        | Function::Switch
        | Function::T
        | Function::Text
        | Function::Time
        | Function::Trim
        | Function::True
        | Function::Trunc
        | Function::Upper
        | Function::Value
        | Function::Weekday
        | Function::Weeknum
        | Function::Year => Some(Reads::Values),
        Function::And
        | Function::Average
        | Function::Concat
        | Function::Count
        | Function::Counta
        | Function::Countblank
        | Function::Hlookup
        | Function::Index
        | Function::Large
        | Function::Lookup
        | Function::Match
        | Function::Max
        | Function::Median
        | Function::Min
        | Function::Or
        | Function::Product
        | Function::Small
        | Function::Sum
        | Function::Sumproduct
        | Function::Textjoin
        | Function::Vlookup
        | Function::Xlookup => Some(Reads::Ranges),
        _ => None,
    }
}

// Of those that take a range whole.
fn ignores_blanks(kind: &Function) -> bool {
    matches!(
        kind,
        Function::And
            | Function::Average
            | Function::Count
            | Function::Counta
            | Function::Max
            | Function::Median
            | Function::Min
            | Function::Or
            | Function::Product
            | Function::Sum
    )
}

// The arguments of those that take a range whole that are one value all the same. A range there
// is an answer for each of its cells or an error, so its formula is evaluated.
fn takes_one_value(kind: &Function, index: usize) -> bool {
    match kind {
        Function::Hlookup | Function::Match | Function::Vlookup => index != 1,
        Function::Index | Function::Large | Function::Small => index != 0,
        Function::Lookup | Function::Xlookup => !matches!(index, 1 | 2),
        Function::Textjoin => index < 2,
        _ => false,
    }
}

// Whether the formula gives the same value wherever it is, as long as what it reads holds the
// same. A range outside a function that takes it whole is read at the row or column of the cell.
fn ignores_position<'n>(node: &'n Node, names: Names<'n>) -> bool {
    let mut pending = vec![(node, Reads::Values)];
    while let Some((node, taken)) = pending.pop() {
        match node {
            Node::ReferenceKind { .. }
            | Node::BooleanKind(_)
            | Node::NumberKind(_)
            | Node::StringKind(_)
            | Node::EmptyArgKind => {}
            Node::RangeKind { .. } => {
                if taken == Reads::Values {
                    return false;
                }
            }
            Node::OpConcatenateKind { left, right }
            | Node::OpSumKind { left, right, .. }
            | Node::OpProductKind { left, right, .. }
            | Node::OpPowerKind { left, right }
            | Node::CompareKind { left, right, .. } => {
                pending.push((left, Reads::Values));
                pending.push((right, Reads::Values));
            }
            Node::UnaryKind { right, .. } => pending.push((right, Reads::Values)),
            Node::ParenthesesKind { child } => pending.push((child, taken)),
            Node::FunctionKind { kind, args } => {
                let Some(reads) = reads(kind) else {
                    return false;
                };
                pending.extend(args.iter().enumerate().map(|(index, arg)| {
                    match takes_one_value(kind, index) {
                        true => (arg, Reads::Values),
                        false => (arg, reads),
                    }
                }));
            }
            Node::DefinedNameKind((name, scope, _)) => match names.constant(name, *scope) {
                Some(formula) => pending.push((formula.node(), taken)),
                None => return false,
            },
            Node::OpRangeKind { .. }
            | Node::NamedFunctionKind { .. }
            | Node::LambdaDefKind { .. }
            | Node::LambdaCallKind { .. }
            | Node::ImplicitIntersection { .. }
            | Node::SpillRangeOperator { .. }
            | Node::ArrayKind(_)
            | Node::TableNameKind(_)
            | Node::NamedVariableKind { .. }
            | Node::WrongReferenceKind { .. }
            | Node::WrongRangeKind { .. }
            | Node::ErrorKind(_)
            | Node::ParseErrorKind { .. } => return false,
        }
    }
    true
}

// An error says which cell it comes from, so the text of one that moved is out of date.
fn holds_settled_value(cell: &Cell) -> bool {
    !matches!(
        cell,
        Cell::CellFormula {
            v: FormulaValue::Unevaluated | FormulaValue::Error(_),
            ..
        }
    )
}

impl Model<'_> {
    pub(crate) fn plan_line_edit(
        &self,
        edit: &LineEdit,
        tables: Option<&TableMoves>,
    ) -> Result<EditPlan, String> {
        let mut sheets = Vec::with_capacity(self.workbook.worksheets.len());
        let mut lost = Vec::new();
        let mut stale = self.can_shift_dependencies(edit).then(Vec::new);
        let mut other_values = Vec::new();
        let mut evaluated = 0usize;
        for (sheet, (worksheet, parsed)) in
            (0u32..).zip(self.workbook.worksheets.iter().zip(&self.parsed_formulas))
        {
            if worksheet.shared_formulas.is_empty() {
                sheets.push(FormulaPlan::default());
                continue;
            }
            let mut planner = SheetPlanner {
                edit,
                tables,
                names: self.names_read(),
                sheet,
                formulas: &worksheet.shared_formulas,
                plan: FormulaPlan::default(),
                known: None,
                keeps_circles: self.keeps_circles,
                seen: vec![Seen::Never; parsed.len()],
                stretches: Vec::new(),
            };
            for (row, column, cell) in worksheet.sheet_data.iter() {
                let Some(formula) = cell.get_formula() else {
                    // A file that gives a row twice can leave a spilled cell without its array.
                    planner.plan.has_arrays |= matches!(cell, Cell::SpillCell(_));
                    continue;
                };
                if let Cell::ArrayFormula(array) = cell {
                    if sheet == edit.sheet && edit.tears(row, column, array) {
                        return Err(edit.array_error());
                    }
                    planner.plan.has_arrays = true;
                    stale = None;
                }
                let Some((index, (node, _))) = usize::try_from(formula)
                    .ok()
                    .and_then(|index| Some((index, parsed.get(index)?)))
                else {
                    continue;
                };
                let from = (row, column);
                let Some(to) = planner.landing(from) else {
                    continue;
                };
                let outcome = planner.outcome(index, node, from, to)?;
                let (mut steady, mut keeps_value) = (outcome.steady, outcome.keeps_value);
                if let Change::To {
                    formula: stored,
                    lossy,
                } = outcome.change
                {
                    let loses_input = cell.data_table().is_some()
                        && planner
                            .node_of(stored, parsed)
                            .is_none_or(|node| cell.loses_data_table_input(to.0, to.1, node));
                    if loses_input {
                        return Err(INPUT_LOST.to_string());
                    }
                    planner.plan.changed.push((row, column, stored));
                    if lossy {
                        // It may have become #REF! while the edit leaves the cells it read.
                        steady = false;
                        keeps_value = false;
                        lost.push(LostFormula {
                            sheet,
                            row,
                            column,
                            formula,
                        });
                    }
                }
                if cell.is_cached_value() && !cell.is_circular_value() {
                    continue;
                }
                if self.keeps_circles && !keeps_value {
                    other_values.push((sheet, row, column));
                }
                evaluated += 1;
                if let Some(stale) = &mut stale {
                    if !steady || !holds_settled_value(cell) {
                        stale.push((sheet, to.0, to.1));
                    }
                }
            }
            sheets.push(planner.plan);
        }
        Ok(EditPlan {
            sheets,
            lost,
            stale: stale.filter(|stale| is_worth_following(stale.len(), evaluated)),
            other_values,
        })
    }
}

// Finding what reads a formula in the index costs more than evaluating it in order, so when
// many have to be followed everything is evaluated. In a small workbook either is instant.
const ALWAYS_FOLLOWED: usize = 1024;
const FOLLOWED_SHARE: usize = 4;

fn is_worth_following(stale: usize, evaluated: usize) -> bool {
    stale <= ALWAYS_FOLLOWED.max(evaluated / FOLLOWED_SHARE)
}

#[cfg(test)]
pub(crate) fn is_known_to_ignore_position(kind: &Function) -> bool {
    reads(kind).is_some()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::expressions::parser::Parser;
    use crate::expressions::types::CellReferenceRC;
    use crate::language::get_default_language;
    use crate::locale::get_default_locale;

    struct Random(u64);

    impl Random {
        fn below(&mut self, limit: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % limit as u64) as usize
        }

        fn pick<T: Copy>(&mut self, values: &[T]) -> T {
            values[self.below(values.len())]
        }

        // Near the lines an edit tells apart: the top, the edit and the end of the sheet.
        fn line(&mut self, limit: i32) -> i32 {
            let near = self.below(9) as i32;
            self.pick(&[1 + near, 6 + near, 16 + near, limit - near])
        }

        fn end(&mut self) -> String {
            let dollar = [self.pick(&["", "$"]), self.pick(&["", "$"])];
            let column = crate::expressions::utils::number_to_column(self.line(LAST_COLUMN));
            format!(
                "{}{}{}{}",
                dollar[0],
                column.unwrap(),
                dollar[1],
                self.line(LAST_ROW)
            )
        }

        fn formula(&mut self) -> String {
            let sheet = self.pick(&["", "", "Other!"]);
            let (a, b, c) = (self.end(), self.end(), self.end());
            match self.below(6) {
                0 | 1 => format!("{sheet}{a}*2"),
                2 | 3 => format!("SUM({sheet}{a}:{b})"),
                4 => format!("SUM({sheet}A:C,{sheet}{a})"),
                _ => format!("IF({sheet}{a}>1,SUM({b}:{c}),2:3)"),
            }
        }

        fn edit(&mut self) -> LineEdit {
            let axis = self.pick(&[Axis::Row, Axis::Column]);
            let limit = match axis {
                Axis::Row => LAST_ROW,
                Axis::Column => LAST_COLUMN,
            };
            let (at, count) = (self.line(limit), self.pick(&[1, 1, 2, 7]));
            match self.below(2) {
                0 => LineEdit::insert(0, axis, at, count),
                _ => LineEdit::delete(0, axis, at, count.min(limit - at + 1)),
            }
        }
    }

    fn near(random: &mut Random, first: i32, last: i32) -> i32 {
        let by = random.below(4) as i32;
        let middle = first + (last - first) / 2;
        random
            .pick(&[first + by, last - by, middle])
            .clamp(first, last)
    }

    #[test]
    fn many_formulas_to_follow_evaluate_the_workbook_instead() {
        assert!(is_worth_following(ALWAYS_FOLLOWED, ALWAYS_FOLLOWED));
        assert!(!is_worth_following(
            ALWAYS_FOLLOWED + 1,
            ALWAYS_FOLLOWED + 1
        ));
        let evaluated = 10 * FOLLOWED_SHARE * ALWAYS_FOLLOWED;
        let share = evaluated / FOLLOWED_SHARE;
        assert!(is_worth_following(share, evaluated));
        assert!(!is_worth_following(share + 1, evaluated));
    }

    #[test]
    fn a_range_where_one_value_is_taken_is_evaluated_again() {
        let mut parser = Parser::new(
            vec!["Sheet1".to_string()],
            vec![],
            HashMap::new(),
            get_default_locale(),
            get_default_language(),
        );
        let anchor = CellReferenceRC {
            sheet: "Sheet1".to_string(),
            row: 1,
            column: 9,
        };
        for (one, several) in [
            ("MATCH(A3,A3:A9,0)", "MATCH(A3:A5,A3:A9,0)"),
            ("VLOOKUP(A3,A3:B9,2,FALSE)", "VLOOKUP(A3:A5,A3:B9,2,FALSE)"),
            ("HLOOKUP(A3,A3:B9,2,FALSE)", "HLOOKUP(A3,A3:B9,C1:C2,FALSE)"),
            ("INDEX(A3:A9,B1)", "INDEX(A3:A9,B1:B2)"),
            ("LARGE(A3:A9,B1)", "LARGE(A3:A9,B1:B2)"),
            ("SMALL(A3:A9,B1)", "SMALL(A3:A9,B1:B2)"),
            ("LOOKUP(A3,A3:A9,B3:B9)", "LOOKUP(A3:A5,A3:A9,B3:B9)"),
            ("XLOOKUP(A3,A3:A9,B3:B9)", "XLOOKUP(A3:A5,A3:A9,B3:B9)"),
            ("TEXTJOIN(\",\",TRUE,A3:A9)", "TEXTJOIN(\",\",A1:A2,A3:A9)"),
            ("ABS(A3)", "ABS(A3:A5)"),
        ] {
            let mut is_steady = |text: &str| {
                ignores_position(
                    &parser.parse(&format!("SUMPRODUCT({text})"), &anchor),
                    Names::untold(),
                )
            };
            assert!(is_steady(one), "{one}");
            assert!(!is_steady(several), "{several}");
        }
    }

    // What is worked out for a stretch is what each of its cells gets on its own.
    #[test]
    fn every_cell_of_a_stretch_changes_alike() {
        let names = vec!["Sheet1".to_string(), "Other".to_string()];
        let mut parser = Parser::new(
            names.clone(),
            vec![],
            HashMap::new(),
            get_default_locale(),
            get_default_language(),
        );
        let mut random = Random(0x9E37_79B9_7F4A_7C15);
        let (mut alike, mut apart, mut steady, mut changed) = (0, 0, 0, 0);
        for round in 0..60_000 {
            let edit = random.edit();
            let sheet = random.below(2) as u32;
            let at = (random.line(LAST_ROW), random.line(LAST_COLUMN));
            let text = random.formula();
            let anchor = CellReferenceRC {
                sheet: names[sheet as usize].clone(),
                row: at.0,
                column: at.1,
            };
            let node = parser.parse(&text, &anchor);
            let mut planner = SheetPlanner {
                edit: &edit,
                tables: None,
                names: Names::untold(),
                sheet,
                formulas: &[],
                plan: FormulaPlan::default(),
                known: None,
                keeps_circles: false,
                seen: Vec::new(),
                stretches: Vec::new(),
            };
            if planner.landing(at).is_none() {
                continue;
            }
            let Some((stretch, outcome)) = planner.stretch_around(&node, at).unwrap() else {
                continue;
            };
            assert!(stretch.holds(at), "round {round}: {stretch:?} {at:?}");
            let Alike::Yes(outcome) = outcome else {
                apart += 1;
                continue;
            };
            alike += 1;
            steady += i32::from(outcome.steady);
            changed += i32::from(matches!(outcome.change, Change::To { .. }));
            for _ in 0..4 {
                let from = (
                    near(&mut random, stretch.first.0, stretch.last.0),
                    near(&mut random, stretch.first.1, stretch.last.1),
                );
                let to = planner.landing(from).unwrap();
                let context = format!("round {round}: {text} at {at:?}, read from {from:?}");
                match (planner.displaced(&node, from, to), outcome.change) {
                    (Displaced::Same, Change::Same) => {}
                    (Displaced::Changed { node, lossy }, Change::To { lossy: known, .. }) => {
                        assert!(planner.plan.added[0].1 == node, "{context}");
                        assert_eq!(lossy, known, "{context}");
                    }
                    _ => panic!("{context}"),
                }
                assert!(
                    !outcome.steady || planner.is_steady(&node, from, from),
                    "{context}"
                );
            }
        }
        use std::io::Write;
        writeln!(
            std::io::stderr(),
            "{alike} alike, {apart} apart, {steady} steady, {changed} changed"
        )
        .unwrap();
        assert!(alike > 30_000 && steady > 3_000 && changed > 10_000);
    }
}

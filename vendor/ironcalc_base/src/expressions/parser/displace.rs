//! Points the references of a formula at the cells they read once rows or columns are
//! inserted, deleted or moved.
//!
//! It works on the parsed formula, so a formula that only moves with what it reads keeps its
//! stored text, and the numbers and names in one that changes are not written and read again.

use super::structured_reference::{
    any_node, change_leaves, name_sheet_of, names_table, StructuredReference, TableMoves,
};
use super::Node;
use crate::constants::{LAST_COLUMN, LAST_ROW};
use crate::expressions::token::{Error, TableSpecifier};
use crate::line_edit::{Axis, LineEdit};

/// The cell of a formula, as (row, column), before and after the edit.
pub(crate) struct CellMove<'a> {
    pub(crate) edit: &'a LineEdit,
    /// The tables the edit carries along, whose structured references keep their text.
    pub(crate) tables: Option<&'a TableMoves>,
    pub(crate) from: (i32, i32),
    pub(crate) to: (i32, i32),
}

#[derive(PartialEq)]
pub(crate) enum Displaced {
    Same,
    /// `lossy` when the opposite edit would not give the formula back: it lost a cell it read
    /// or an edge of a range.
    Changed {
        node: Node,
        lossy: bool,
    },
}

#[derive(Clone, Copy, PartialEq)]
struct End {
    line: i32,
    absolute: bool,
}

impl End {
    fn target(self, cell: i32) -> i32 {
        if self.absolute {
            self.line
        } else {
            self.line + cell
        }
    }

    fn at(self, target: i32, cell: i32) -> End {
        End {
            line: if self.absolute { target } else { target - cell },
            ..self
        }
    }

    // The end of a reference no edit moves, written from another cell.
    fn read_from(self, from: i32, to: i32) -> End {
        self.at(self.target(from), to)
    }
}

// The rows or the columns of the sheet a reference reads, and the formula's own.
struct Lines<'a> {
    // `None` when the edit does not move them.
    edit: Option<&'a LineEdit>,
    limit: i32,
    from: i32,
    to: i32,
}

impl Lines<'_> {
    fn on_sheet(&self, line: i32) -> bool {
        (1..=self.limit).contains(&line)
    }

    fn one(&self, end: End) -> Option<End> {
        let line = end.target(self.from);
        if !self.on_sheet(line) {
            return None;
        }
        let landed = match self.edit {
            Some(edit) => edit.line(line)?,
            None => line,
        };
        Some(end.at(landed, self.to))
    }

    // The ends of a range and whether it lost an edge.
    fn range(&self, (first, last): (End, End)) -> Option<((End, End), bool)> {
        let (start, end) = (first.target(self.from), last.target(self.from));
        if !self.on_sheet(start) || !self.on_sheet(end) {
            return None;
        }
        let Some(edit) = self.edit else {
            return Some(((first.at(start, self.to), last.at(end, self.to)), false));
        };
        // A stored range can be written from its last line to its first.
        let inverted = start > end;
        let (low, high) = (start.min(end), start.max(end));
        let (new_low, new_high) = edit.span(low, high)?;
        let lossy = !edit.is_whole(low, high)
            && (edit.origin(new_low) != Some(low)
                || edit.origin(new_high) != Some(high)
                || edit.is_whole(new_low.min(new_high), new_low.max(new_high)));
        let (new_start, new_end) = if inverted {
            (new_high, new_low)
        } else {
            (new_low, new_high)
        };
        let ends = (first.at(new_start, self.to), last.at(new_end, self.to));
        // The parser writes the lower line first, each with its own `$`.
        if new_low > new_high {
            Some(((ends.1, ends.0), lossy))
        } else {
            Some((ends, lossy))
        }
    }
}

impl CellMove<'_> {
    fn rows(&self, moves: bool) -> Lines<'_> {
        Lines {
            edit: (moves && self.edit.axis == Axis::Row).then_some(self.edit),
            limit: LAST_ROW,
            from: self.from.0,
            to: self.to.0,
        }
    }

    fn columns(&self, moves: bool) -> Lines<'_> {
        Lines {
            edit: (moves && self.edit.axis == Axis::Column).then_some(self.edit),
            limit: LAST_COLUMN,
            from: self.from.1,
            to: self.to.1,
        }
    }

    // Whether the edit carries the table of a structured reference along.
    fn carries(&self, structured: &StructuredReference) -> bool {
        self.tables
            .is_some_and(|tables| tables.reference(&structured.table_name).is_some())
    }

    // Whether a structured reference reads the same cells by name after the edit, or those
    // left of the columns it does not name.
    fn keeps(
        &self,
        structured: &Option<Box<StructuredReference>>,
        sheet_name: &Option<String>,
    ) -> bool {
        structured.as_ref().is_some_and(|structured| {
            // [#This Row] reads the row of its formula, wherever that ends up.
            let this_row = structured.specifier == Some(TableSpecifier::ThisRow);
            self.carries(structured)
                || (self.edit.axis == Axis::Row && this_row && sheet_name.is_none())
        })
    }

    // Deliberate, as in Excel: a plain range shrinks when its first or last column is deleted,
    // but a span of table columns that names the deleted one is #REF!.
    fn loses_named_column(
        &self,
        structured: &Option<Box<StructuredReference>>,
        ends: (End, End),
    ) -> bool {
        let names_columns = structured
            .as_ref()
            .is_some_and(|structured| structured.table_reference.is_some());
        names_columns && self.loses_column(ends)
    }

    fn loses_column(&self, (first, last): (End, End)) -> bool {
        [first, last].into_iter().any(|end| {
            let deleted_later = self
                .tables
                .is_some_and(|tables| tables.deletes_later(end.target(self.from.1)));
            deleted_later || self.columns(true).one(end).is_none()
        })
    }

    // The reference that takes the place of `node`, and whether it lost something. `None`
    // when it stays as it is.
    fn displaced(&self, node: &Node) -> Option<(Node, bool)> {
        match node {
            Node::ReferenceKind {
                sheet_name,
                sheet_index,
                absolute_row,
                absolute_column,
                row,
                column,
                structured,
            } => {
                let moves = *sheet_index == self.edit.sheet;
                if !moves && self.from == self.to {
                    return None;
                }
                let old_row = End {
                    line: *row,
                    absolute: *absolute_row,
                };
                let old_column = End {
                    line: *column,
                    absolute: *absolute_column,
                };
                if moves && self.loses_named_column(structured, (old_column, old_column)) {
                    return Some((Node::ErrorKind(Error::REF), true));
                }
                if self.keeps(structured, sheet_name) {
                    return None;
                }
                let (Some(new_row), Some(new_column)) = (
                    self.rows(moves).one(old_row),
                    self.columns(moves).one(old_column),
                ) else {
                    return Some((Node::ErrorKind(Error::REF), true));
                };
                if new_row == old_row && new_column == old_column {
                    return None;
                }
                Some((
                    Node::ReferenceKind {
                        sheet_name: sheet_name.clone(),
                        sheet_index: *sheet_index,
                        absolute_row: *absolute_row,
                        absolute_column: *absolute_column,
                        row: new_row.line,
                        column: new_column.line,
                        structured: None,
                    },
                    false,
                ))
            }
            Node::RangeKind {
                sheet_name,
                sheet_index,
                absolute_row1,
                absolute_column1,
                row1,
                column1,
                absolute_row2,
                absolute_column2,
                row2,
                column2,
                structured,
            } => {
                let moves = *sheet_index == self.edit.sheet;
                if !moves && self.from == self.to {
                    return None;
                }
                let old_rows = (
                    End {
                        line: *row1,
                        absolute: *absolute_row1,
                    },
                    End {
                        line: *row2,
                        absolute: *absolute_row2,
                    },
                );
                let old_columns = (
                    End {
                        line: *column1,
                        absolute: *absolute_column1,
                    },
                    End {
                        line: *column2,
                        absolute: *absolute_column2,
                    },
                );
                if moves && self.loses_named_column(structured, old_columns) {
                    return Some((Node::ErrorKind(Error::REF), true));
                }
                if self.keeps(structured, sheet_name) {
                    return None;
                }
                let (Some((rows, lost_rows)), Some((columns, lost_columns))) = (
                    self.rows(moves).range(old_rows),
                    self.columns(moves).range(old_columns),
                ) else {
                    return Some((Node::ErrorKind(Error::REF), true));
                };
                let lossy = lost_rows || lost_columns;
                // `$B1:D1` read from F1 is stored as before once column B is deleted, but
                // undoing the delete would read C1:D1.
                if rows == old_rows && columns == old_columns && !lossy {
                    return None;
                }
                Some((
                    Node::RangeKind {
                        sheet_name: sheet_name.clone(),
                        sheet_index: *sheet_index,
                        absolute_row1: rows.0.absolute,
                        absolute_column1: columns.0.absolute,
                        row1: rows.0.line,
                        column1: columns.0.line,
                        absolute_row2: rows.1.absolute,
                        absolute_column2: columns.1.absolute,
                        row2: rows.1.line,
                        column2: columns.1.line,
                        structured: None,
                    },
                    lossy,
                ))
            }
            Node::WrongReferenceKind {
                sheet_name,
                absolute_row,
                absolute_column,
                row,
                column,
            } => {
                let kept = Node::WrongReferenceKind {
                    sheet_name: sheet_name.clone(),
                    absolute_row: *absolute_row,
                    absolute_column: *absolute_column,
                    row: self.unmoved_row(*row, *absolute_row),
                    column: self.unmoved_column(*column, *absolute_column),
                };
                (&kept != node).then_some((kept, false))
            }
            // Such as `Sales[[#Totals],[Price]]` of a table without a totals row, which keeps its
            // text while the table has the column.
            Node::WrongRangeKind {
                absolute_column1,
                column1,
                absolute_column2,
                column2,
                structured: Some(reference),
                ..
            } if self.carries(reference) => {
                let first = End {
                    line: *column1,
                    absolute: *absolute_column1,
                };
                let last = End {
                    line: *column2,
                    absolute: *absolute_column2,
                };
                let names_columns = reference.table_reference.is_some();
                (names_columns && self.loses_column((first, last)))
                    .then_some((Node::ErrorKind(Error::REF), true))
            }
            Node::WrongRangeKind {
                sheet_name,
                absolute_row1,
                absolute_column1,
                row1,
                column1,
                absolute_row2,
                absolute_column2,
                row2,
                column2,
                structured: None,
            } => {
                let kept = Node::WrongRangeKind {
                    sheet_name: sheet_name.clone(),
                    absolute_row1: *absolute_row1,
                    absolute_column1: *absolute_column1,
                    row1: self.unmoved_row(*row1, *absolute_row1),
                    column1: self.unmoved_column(*column1, *absolute_column1),
                    absolute_row2: *absolute_row2,
                    absolute_column2: *absolute_column2,
                    row2: self.unmoved_row(*row2, *absolute_row2),
                    column2: self.unmoved_column(*column2, *absolute_column2),
                    structured: None,
                };
                (&kept != node).then_some((kept, false))
            }
            _ => None,
        }
    }

    fn unmoved_row(&self, line: i32, absolute: bool) -> i32 {
        End { line, absolute }
            .read_from(self.from.0, self.to.0)
            .line
    }

    fn unmoved_column(&self, line: i32, absolute: bool) -> i32 {
        End { line, absolute }
            .read_from(self.from.1, self.to.1)
            .line
    }
}

/// The formula `node` of the cell `cell`, reading the same cells after the edit.
pub(crate) fn displace(node: &Node, cell: &CellMove) -> Displaced {
    if !any_node(node, &|node| cell.displaced(node).is_some()) {
        return Displaced::Same;
    }
    let mut node = node.clone();
    let mut lossy = false;
    change_leaves(&mut node, &mut |leaf| {
        if let Some((displaced, lost)) = cell.displaced(leaf) {
            *leaf = displaced;
            lossy |= lost;
        }
    });
    Displaced::Changed { node, lossy }
}

/// As [`displace`], only for the references to tables in the formula of a defined name, which
/// tell their sheet once they are written as the cells they read. Whether one is.
pub(crate) fn displace_tables(node: &mut Node, cell: &CellMove, sheets: &[String]) -> bool {
    let mut changed = false;
    change_leaves(node, &mut |leaf| {
        let displaced = match names_table(leaf, &|_| true) {
            true => cell.displaced(leaf),
            false => None,
        };
        if let Some((displaced, _)) = displaced {
            *leaf = displaced;
            name_sheet_of(leaf, sheets);
            changed = true;
        }
    });
    changed
}

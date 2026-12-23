use super::{
    cut_range::{after_cut, AfterCut},
    stringify::to_localized_string,
    structured_reference::{any_node, change_leaves, StructuredReference},
    Node,
};
use crate::{
    expressions::{
        token::{Error, TableSpecifier},
        types::{Area, CellReferenceRC},
    },
    language::Language,
    locale::Locale,
};

pub(crate) fn ref_is_in_area(sheet: u32, row: i32, column: i32, area: &Area) -> bool {
    if area.sheet != sheet {
        return false;
    }
    if row < area.row || row > area.row + area.height - 1 {
        return false;
    }
    if column < area.column || column > area.column + area.width - 1 {
        return false;
    }
    true
}

pub(crate) struct MoveContext<'a> {
    /// The sheet and the cell the formula is in.
    pub source_sheet_name: &'a str,
    pub row: i32,
    pub column: i32,
    /// Whether the formula moves with `area`.
    pub formula_moves: bool,
    /// The cells that move, and the sheet they move to.
    pub area: &'a Area,
    pub target_sheet: u32,
    pub target_sheet_name: &'a str,
    pub row_delta: i32,
    pub column_delta: i32,
}

/// What a formula does about a range that loses cells or whose edge moves.
#[derive(Clone, Copy, PartialEq)]
enum PartOfRange {
    Follows,
    Ignores,
}

enum Change {
    /// The cells it reads move, so it follows them.
    Follows,
    /// It reads this area now.
    Reads(Area),
    /// Every cell it read is overwritten.
    Lost,
    /// The cells it reads stay, and it has to name them another way.
    Renamed,
}

impl MoveContext<'_> {
    fn moves_nothing(&self) -> bool {
        self.row_delta == 0 && self.column_delta == 0 && !self.changes_sheet()
    }

    fn changes_sheet(&self) -> bool {
        self.target_sheet != self.area.sheet
    }

    fn target(&self) -> Area {
        Area {
            sheet: self.target_sheet,
            row: self.area.row + self.row_delta,
            column: self.area.column + self.column_delta,
            ..*self.area
        }
    }

    // A row or a column as a node keeps it, with whether it is absolute.
    fn row_of(&self, (row, absolute): (i32, bool)) -> i32 {
        if absolute {
            row
        } else {
            row + self.row
        }
    }

    fn column_of(&self, (column, absolute): (i32, bool)) -> i32 {
        if absolute {
            column
        } else {
            column + self.column
        }
    }

    fn change_of(
        &self,
        read: &Area,
        structured: &Option<Box<StructuredReference>>,
        sheet_name: &Option<String>,
        part: PartOfRange,
    ) -> Option<Change> {
        match after_cut(read, self.area, &self.target()) {
            AfterCut::Moves => return Some(Change::Follows),
            // A table keeps its cells, so what is written as one still reads them.
            AfterCut::Becomes(area) if part == PartOfRange::Follows && structured.is_none() => {
                return Some(Change::Reads(area))
            }
            AfterCut::Lost if part == PartOfRange::Follows && structured.is_none() => {
                return Some(Change::Lost)
            }
            _ => {}
        }
        self.unmoved(structured, sheet_name)
    }

    // A reference whose cells stay where they are.
    fn unmoved(
        &self,
        structured: &Option<Box<StructuredReference>>,
        sheet_name: &Option<String>,
    ) -> Option<Change> {
        if let Some(structured) = structured {
            // [#This Row] reads the row of the cell that holds it, so it needs the formula to
            // stay too.
            let this_row = structured.specifier == Some(TableSpecifier::ThisRow);
            return (this_row && self.formula_moves).then_some(Change::Renamed);
        }
        (sheet_name.is_none() && self.formula_moves && self.changes_sheet())
            .then_some(Change::Renamed)
    }

    // NB: Excel does not displace wrong references but Google Docs does. We follow Excel
    fn change(&self, node: &Node, part: PartOfRange) -> Option<Change> {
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
                let read = Area {
                    sheet: *sheet_index,
                    row: self.row_of((*row, *absolute_row)),
                    column: self.column_of((*column, *absolute_column)),
                    width: 1,
                    height: 1,
                };
                self.change_of(&read, structured, sheet_name, part)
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
                let (row1, row2) = (
                    self.row_of((*row1, *absolute_row1)),
                    self.row_of((*row2, *absolute_row2)),
                );
                let (column1, column2) = (
                    self.column_of((*column1, *absolute_column1)),
                    self.column_of((*column2, *absolute_column2)),
                );
                let read = Area {
                    sheet: *sheet_index,
                    row: row1.min(row2),
                    column: column1.min(column2),
                    width: (column1 - column2).abs() + 1,
                    height: (row1 - row2).abs() + 1,
                };
                self.change_of(&read, structured, sheet_name, part)
            }
            _ => None,
        }
    }

    // A reference without a sheet reads the one its formula is in.
    fn follow_to_sheet(&self, sheet_name: &mut Option<String>, sheet_index: &mut u32) {
        if self.changes_sheet() {
            *sheet_index = self.target_sheet;
            if sheet_name.is_some() || !self.formula_moves {
                *sheet_name = Some(self.target_sheet_name.to_string());
            }
        }
    }

    fn name_sheet(&self, sheet_name: &mut Option<String>) {
        if sheet_name.is_none() && self.changes_sheet() {
            *sheet_name = Some(self.source_sheet_name.to_string());
        }
    }

    fn apply(&self, leaf: &mut Node, part: PartOfRange) {
        let Some(change) = self.change(leaf, part) else {
            return;
        };
        if matches!(change, Change::Lost) {
            *leaf = Node::ErrorKind(Error::REF);
            return;
        }
        match leaf {
            Node::ReferenceKind {
                sheet_name,
                sheet_index,
                row,
                column,
                structured,
                ..
            } => {
                *structured = None;
                match change {
                    Change::Follows => {
                        self.follow_to_sheet(sheet_name, sheet_index);
                        *row += self.row_delta;
                        *column += self.column_delta;
                    }
                    Change::Renamed => self.name_sheet(sheet_name),
                    Change::Reads(_) | Change::Lost => {}
                }
            }
            Node::RangeKind {
                sheet_name,
                sheet_index,
                row1,
                column1,
                row2,
                column2,
                structured,
                absolute_row1,
                absolute_column1,
                absolute_row2,
                absolute_column2,
            } => {
                *structured = None;
                match change {
                    Change::Follows => {
                        self.follow_to_sheet(sheet_name, sheet_index);
                        *row1 += self.row_delta;
                        *column1 += self.column_delta;
                        *row2 += self.row_delta;
                        *column2 += self.column_delta;
                    }
                    Change::Renamed => self.name_sheet(sheet_name),
                    Change::Reads(area) => {
                        if self.formula_moves {
                            self.name_sheet(sheet_name);
                        }
                        let rows = (
                            self.row_of((*row1, *absolute_row1)),
                            self.row_of((*row2, *absolute_row2)),
                        );
                        let columns = (
                            self.column_of((*column1, *absolute_column1)),
                            self.column_of((*column2, *absolute_column2)),
                        );
                        let last_row = area.row + area.height - 1;
                        let last_column = area.column + area.width - 1;
                        read_lines((row1, row2), rows, (area.row, last_row));
                        read_lines((column1, column2), columns, (area.column, last_column));
                    }
                    Change::Lost => {}
                }
            }
            _ => {}
        }
    }
}

// Points the two ends of a range, which read `lines`, at `first` and `last`. The end that read
// the first line keeps reading it.
fn read_lines(ends: (&mut i32, &mut i32), lines: (i32, i32), (first, last): (i32, i32)) {
    let (new1, new2) = if lines.0 <= lines.1 {
        (first, last)
    } else {
        (last, first)
    };
    *ends.0 += new1 - lines.0;
    *ends.1 += new2 - lines.1;
}

/// `node` with its references following the cells a cut moves and without those it overwrites,
/// `None` when it stays as it is.
pub(crate) fn moved_node(node: &Node, move_context: &MoveContext) -> Option<Node> {
    moved_node_with(node, move_context, PartOfRange::Follows)
}

/// `moved_node` for a formula that is read once per cell of an area: only a reference that
/// moves whole changes, as losing the cells of one would lose them for all.
pub(crate) fn moved_whole_node(node: &Node, move_context: &MoveContext) -> Option<Node> {
    moved_node_with(node, move_context, PartOfRange::Ignores)
}

fn moved_node_with(node: &Node, move_context: &MoveContext, part: PartOfRange) -> Option<Node> {
    if move_context.moves_nothing()
        || !any_node(node, &|node| move_context.change(node, part).is_some())
    {
        return None;
    }
    let mut moved = node.clone();
    change_leaves(&mut moved, &mut |leaf| move_context.apply(leaf, part));
    Some(moved)
}

/// This implements Excel's cut && paste
/// We are moving a formula in (row, column) to (row+row_delta, column + column_delta).
/// `after_cut` says which references change.
pub(crate) fn move_formula(
    node: &Node,
    move_context: &MoveContext,
    locale: &Locale,
    language: &Language,
) -> String {
    let context = CellReferenceRC {
        sheet: move_context.source_sheet_name.to_string(),
        row: move_context.row,
        column: move_context.column,
    };
    let moved = moved_node(node, move_context);
    to_localized_string(moved.as_ref().unwrap_or(node), &context, locale, language)
}

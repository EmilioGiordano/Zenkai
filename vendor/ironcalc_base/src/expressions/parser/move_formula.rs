use super::{
    stringify::to_localized_string,
    structured_reference::{any_node, change_leaves, StructuredReference},
    Node,
};
use crate::{
    expressions::{
        token::TableSpecifier,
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
    pub source_sheet_name: &'a str,
    pub row: i32,
    pub column: i32,
    pub area: &'a Area,
    pub target_sheet_name: &'a str,
    pub row_delta: i32,
    pub column_delta: i32,
}

enum Change {
    /// The cells it reads move, so it follows them.
    Follows,
    /// The cells it reads stay, and it has to name them another way.
    Renamed,
}

impl MoveContext<'_> {
    fn moves_nothing(&self) -> bool {
        self.row_delta == 0
            && self.column_delta == 0
            && self.target_sheet_name == self.source_sheet_name
    }

    // `row` and `column` as a node keeps them, with whether each is absolute.
    fn is_cut(&self, sheet: u32, row: (i32, bool), column: (i32, bool)) -> bool {
        let on_sheet =
            |(line, absolute): (i32, bool), cell: i32| if absolute { line } else { line + cell };
        ref_is_in_area(
            sheet,
            on_sheet(row, self.row),
            on_sheet(column, self.column),
            self.area,
        )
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
            let formula_moves = ref_is_in_area(self.area.sheet, self.row, self.column, self.area);
            let this_row = structured.specifier == Some(TableSpecifier::ThisRow);
            return (this_row && formula_moves).then_some(Change::Renamed);
        }
        (sheet_name.is_none() && self.target_sheet_name != self.source_sheet_name)
            .then_some(Change::Renamed)
    }

    // NB: Excel does not displace wrong references but Google Docs does. We follow Excel
    fn change(&self, node: &Node) -> Option<Change> {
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
                if self.is_cut(
                    *sheet_index,
                    (*row, *absolute_row),
                    (*column, *absolute_column),
                ) {
                    Some(Change::Follows)
                } else {
                    self.unmoved(structured, sheet_name)
                }
            }
            // A range moves only when all of it does.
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
                if self.is_cut(
                    *sheet_index,
                    (*row1, *absolute_row1),
                    (*column1, *absolute_column1),
                ) && self.is_cut(
                    *sheet_index,
                    (*row2, *absolute_row2),
                    (*column2, *absolute_column2),
                ) {
                    Some(Change::Follows)
                } else {
                    self.unmoved(structured, sheet_name)
                }
            }
            _ => None,
        }
    }

    fn rename(&self, sheet_name: &mut Option<String>) {
        if sheet_name.is_none() && self.target_sheet_name != self.source_sheet_name {
            *sheet_name = Some(self.source_sheet_name.to_string());
        }
    }

    fn apply(&self, leaf: &mut Node) {
        let Some(change) = self.change(leaf) else {
            return;
        };
        match leaf {
            Node::ReferenceKind {
                sheet_name,
                row,
                column,
                structured,
                ..
            } => {
                *structured = None;
                match change {
                    Change::Follows => {
                        *row += self.row_delta;
                        *column += self.column_delta;
                    }
                    Change::Renamed => self.rename(sheet_name),
                }
            }
            Node::RangeKind {
                sheet_name,
                row1,
                column1,
                row2,
                column2,
                structured,
                ..
            } => {
                *structured = None;
                match change {
                    Change::Follows => {
                        *row1 += self.row_delta;
                        *column1 += self.column_delta;
                        *row2 += self.row_delta;
                        *column2 += self.column_delta;
                    }
                    Change::Renamed => self.rename(sheet_name),
                }
            }
            _ => {}
        }
    }
}

/// `node` with its references following the cells a cut moves, `None` when it stays as it is.
pub(crate) fn moved_node(node: &Node, move_context: &MoveContext) -> Option<Node> {
    if move_context.moves_nothing() || !any_node(node, &|node| move_context.change(node).is_some())
    {
        return None;
    }
    let mut moved = node.clone();
    change_leaves(&mut moved, &mut |leaf| move_context.apply(leaf));
    Some(moved)
}

/// This implements Excel's cut && paste
/// We are moving a formula in (row, column) to (row+row_delta, column + column_delta).
/// All references that do not point to a cell in area will be left untouched.
/// All references that point to a cell in area will be displaced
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

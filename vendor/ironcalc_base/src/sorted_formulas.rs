//! How a sort writes the formulas it moves, which is not how a copy does.

use crate::constants::LAST_ROW;
use crate::expressions::parser::stringify::to_localized_string;
use crate::expressions::parser::structured_reference::change_leaves;
use crate::expressions::parser::Node;
use crate::expressions::types::CellReferenceRC;
use crate::model::Model;

impl Model<'_> {
    /// The formula of a cell for the row a sort takes it to. As in Excel, a reference with the
    /// name of a sheet, its own one too, goes on reading the cells it read, and a range that is
    /// partly off the sheet there keeps the part that is on it.
    pub(crate) fn sorted_formula(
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
        change_leaves(&mut formula, &mut |leaf| {
            sort_reference(leaf, row, target_row)
        });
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
}

fn sort_reference(leaf: &mut Node, source: i32, target: i32) {
    let hold = |absolute: bool, row: &mut i32| {
        if !absolute {
            *row += source - target;
        }
    };
    match leaf {
        Node::ReferenceKind {
            sheet_name: Some(_),
            absolute_row,
            row,
            structured: None,
            ..
        }
        | Node::WrongReferenceKind {
            sheet_name: Some(_),
            absolute_row,
            row,
            ..
        } => hold(*absolute_row, row),
        Node::RangeKind {
            sheet_name: Some(_),
            absolute_row1,
            row1,
            absolute_row2,
            row2,
            structured: None,
            ..
        }
        | Node::WrongRangeKind {
            sheet_name: Some(_),
            absolute_row1,
            row1,
            absolute_row2,
            row2,
            structured: None,
            ..
        } => {
            hold(*absolute_row1, row1);
            hold(*absolute_row2, row2);
        }
        Node::RangeKind {
            sheet_name: None,
            absolute_row1,
            row1,
            absolute_row2,
            row2,
            structured: None,
            ..
        } => {
            let read = |absolute: bool, row: i32| if absolute { row } else { row + target };
            let (one, two) = (read(*absolute_row1, *row1), read(*absolute_row2, *row2));
            if one.max(two) < 1 || one.min(two) > LAST_ROW {
                return;
            }
            if !*absolute_row1 {
                *row1 = one.clamp(1, LAST_ROW) - target;
            }
            if !*absolute_row2 {
                *row2 = two.clamp(1, LAST_ROW) - target;
            }
        }
        _ => {}
    }
}

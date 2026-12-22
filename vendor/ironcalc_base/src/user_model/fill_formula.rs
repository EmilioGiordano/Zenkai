use crate::{
    constants::{LAST_COLUMN, LAST_ROW},
    expressions::{parser::Node, types::Area},
    model::{Model, StoredFormula, UnitsStyles},
    types::{ArrayKind, Cell, FormulaValue},
    user_model::history::Diff,
    UserModel,
};

fn resolve(absolute: bool, value: i32, origin: i32) -> i32 {
    if absolute {
        value
    } else {
        value.saturating_add(origin)
    }
}

// Whether `node`, written at (row, column), reads only cells of the sheet and keeps every
// range in order. Anything else is stored differently once it is written as text and
// parsed again, so it is not filled by sharing the formula.
fn is_stored_unchanged_at(node: &Node, row: i32, column: i32) -> bool {
    let in_sheet = |row: i32, column: i32| {
        (1..=LAST_ROW).contains(&row) && (1..=LAST_COLUMN).contains(&column)
    };
    match node {
        Node::BooleanKind(_)
        | Node::NumberKind(_)
        | Node::StringKind(_)
        | Node::ErrorKind(_)
        | Node::EmptyArgKind => true,
        Node::ReferenceKind {
            absolute_row,
            absolute_column,
            row: target_row,
            column: target_column,
            ..
        } => in_sheet(
            resolve(*absolute_row, *target_row, row),
            resolve(*absolute_column, *target_column, column),
        ),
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
            let (first_row, first_column) = (
                resolve(*absolute_row1, *row1, row),
                resolve(*absolute_column1, *column1, column),
            );
            let (last_row, last_column) = (
                resolve(*absolute_row2, *row2, row),
                resolve(*absolute_column2, *column2, column),
            );
            in_sheet(first_row, first_column)
                && in_sheet(last_row, last_column)
                && first_row <= last_row
                && first_column <= last_column
        }
        Node::OpConcatenateKind { left, right }
        | Node::OpSumKind { left, right, .. }
        | Node::OpProductKind { left, right, .. }
        | Node::OpPowerKind { left, right }
        | Node::CompareKind { left, right, .. } => {
            is_stored_unchanged_at(left, row, column) && is_stored_unchanged_at(right, row, column)
        }
        Node::UnaryKind { right: child, .. } | Node::ParenthesesKind { child } => {
            is_stored_unchanged_at(child, row, column)
        }
        Node::FunctionKind { args, .. } => args
            .iter()
            .all(|arg| is_stored_unchanged_at(arg, row, column)),
        _ => false,
    }
}

impl Model<'_> {
    // An array or a spill in the area is left to the text path. A dynamic formula that gives one
    // value is neither.
    fn blocks_sharing(&self, sheet: u32, cell: Option<&Cell>) -> bool {
        match cell {
            Some(cell @ Cell::ArrayFormula(array)) => {
                array.kind != ArrayKind::Dynamic || self.may_spill(sheet, cell)
            }
            Some(Cell::SpillCell(_)) => true,
            _ => false,
        }
    }

    // Until it is evaluated, a dynamic formula is not known to give the single value it should.
    fn is_unevaluated_array(&self, sheet: u32, (row, column): (i32, i32)) -> bool {
        self.workbook
            .worksheet(sheet)
            .ok()
            .and_then(|worksheet| worksheet.cell(row, column))
            .is_some_and(|cell| {
                matches!(cell, Cell::ArrayFormula(array)
                    if matches!(array.v, FormulaValue::Unevaluated))
            })
    }

    // The formula of the cell at `source` when every cell of `target` can hold it as is.
    fn shareable_formula(
        &self,
        sheet: u32,
        source: (i32, i32),
        target: &Area,
    ) -> Option<StoredFormula> {
        let cell = self
            .workbook
            .worksheet(sheet)
            .ok()?
            .cell(source.0, source.1)?;
        let formula = match cell {
            Cell::CellFormula { f, .. } => StoredFormula {
                index: *f,
                is_dynamic: false,
            },
            Cell::ArrayFormula(array)
                if array.kind == ArrayKind::Dynamic
                    && !cell.is_cached_value()
                    && !self.may_spill(sheet, cell) =>
            {
                StoredFormula {
                    index: array.f,
                    is_dynamic: true,
                }
            }
            _ => return None,
        };
        let (node, static_result) = self
            .parsed_formulas
            .get(sheet as usize)?
            .get(formula.index as usize)?;
        if static_result.may_spill() {
            return None;
        }
        let last_row = target.row + target.height - 1;
        let last_column = target.column + target.width - 1;
        let corners = [
            (target.row, target.column),
            (target.row, last_column),
            (last_row, target.column),
            (last_row, last_column),
        ];
        corners
            .iter()
            .all(|(row, column)| is_stored_unchanged_at(node, *row, *column))
            .then_some(formula)
    }
}

impl UserModel<'_> {
    /// Fills `target` with the formula of the cell at `source`, references shifted as when
    /// the formula is copied, as one undo step. Returns false, changing nothing, when the
    /// cells have to be filled as text: the source is not a plain formula, a reference would
    /// leave the sheet or invert a range, or the target holds an array or a spill.
    pub fn fill_formula(&mut self, source: (i32, i32), target: &Area) -> Result<bool, String> {
        if self.model.is_unevaluated_array(target.sheet, source) {
            return Ok(false);
        }
        let Some(old_values) = self.write_filled_formula(source, target)? else {
            return Ok(false);
        };
        self.push_diff_list(vec![Diff::FillFormula {
            sheet: target.sheet,
            source_row: source.0,
            source_column: source.1,
            row: target.row,
            column: target.column,
            width: target.width,
            height: target.height,
            old_values,
        }]);
        self.evaluate_if_not_paused();
        Ok(true)
    }

    /// Returns whether [UserModel::fill_formula] would fill `target` by sharing the formula
    /// at `source`, without changing anything, so a caller can build the texts of an area
    /// that has to be filled as text before it starts writing.
    pub fn can_fill_formula(&self, source: (i32, i32), target: &Area) -> Result<bool, String> {
        if self.model.is_unevaluated_array(target.sheet, source)
            || self.shared_formula(source, target).is_none()
        {
            return Ok(false);
        }
        let worksheet = self.model.workbook.worksheet(target.sheet)?;
        let blocked = (target.row..target.row + target.height).any(|row| {
            (target.column..target.column + target.width).any(|column| {
                self.model
                    .blocks_sharing(target.sheet, worksheet.cell(row, column))
            })
        });
        Ok(!blocked)
    }

    // The formula every cell of `target` would get, before its cells are looked at.
    fn shared_formula(&self, source: (i32, i32), target: &Area) -> Option<StoredFormula> {
        let fits = target.width > 0
            && target.height > 0
            && target.row >= 1
            && target.column >= 1
            && target.row.saturating_add(target.height - 1) <= LAST_ROW
            && target.column.saturating_add(target.width - 1) <= LAST_COLUMN;
        if !fits {
            return None;
        }
        let source_inside = (target.row..target.row + target.height).contains(&source.0)
            && (target.column..target.column + target.width).contains(&source.1);
        if source_inside {
            return None;
        }
        self.model.shareable_formula(target.sheet, source, target)
    }

    // The cells of `target` as they were, or None when they cannot be filled by sharing.
    pub(super) fn write_filled_formula(
        &mut self,
        source: (i32, i32),
        target: &Area,
    ) -> Result<Option<Vec<Option<Cell>>>, String> {
        let sheet = target.sheet;
        let Some(formula) = self.shared_formula(source, target) else {
            return Ok(None);
        };
        let worksheet = self.model.workbook.worksheet(sheet)?;
        let mut old_values = Vec::with_capacity(target.width as usize * target.height as usize);
        for row in target.row..target.row + target.height {
            for column in target.column..target.column + target.width {
                let old = worksheet.cell(row, column);
                if self.model.blocks_sharing(sheet, old) {
                    return Ok(None);
                }
                old_values.push(old.cloned());
            }
        }
        let cells = (target.row..target.row + target.height).flat_map(|row| {
            (target.column..target.column + target.width).map(move |column| (row, column))
        });
        let mut styles = UnitsStyles::new();
        for (row, column) in cells {
            if let Err(error) =
                self.model
                    .set_user_formula_index(sheet, row, column, formula, &mut styles)
            {
                self.restore_cells(target, &old_values)?;
                return Err(error);
            }
        }
        Ok(Some(old_values))
    }

    // Puts back the cells of `area`, given row by row.
    pub(super) fn restore_cells(
        &mut self,
        area: &Area,
        old_values: &[Option<Cell>],
    ) -> Result<(), String> {
        let cells = (area.row..area.row + area.height).flat_map(|row| {
            (area.column..area.column + area.width).map(move |column| (row, column))
        });
        for ((row, column), old) in cells.zip(old_values) {
            self.restore_entered(area.sheet, row, column, old)?;
        }
        Ok(())
    }
}

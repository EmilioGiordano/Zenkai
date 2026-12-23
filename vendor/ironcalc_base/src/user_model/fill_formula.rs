use crate::{
    constants::{LAST_COLUMN, LAST_ROW},
    expressions::{
        parser::{static_analysis::run_static_analysis_on_node, Node},
        types::{Area, CellReferenceRC},
    },
    formula_styles::FormulaStyles,
    model::Model,
    types::Cell,
    user_model::history::{Diff, FilledStyle, HeldCells},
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

fn is_stored_unchanged_over(node: &Node, area: &Area) -> bool {
    let last_row = area.row + area.height - 1;
    let last_column = area.column + area.width - 1;
    [
        (area.row, area.column),
        (area.row, last_column),
        (last_row, area.column),
        (last_row, last_column),
    ]
    .iter()
    .all(|(row, column)| is_stored_unchanged_at(node, *row, *column))
}

fn is_in_sheet(area: &Area) -> bool {
    area.width > 0
        && area.height > 0
        && area.row >= 1
        && area.column >= 1
        && area.row.saturating_add(area.height - 1) <= LAST_ROW
        && area.column.saturating_add(area.width - 1) <= LAST_COLUMN
}

// An array or a spill in the area is left to the text path.
fn blocks_sharing(cell: Option<&Cell>) -> bool {
    matches!(cell, Some(Cell::ArrayFormula(_)) | Some(Cell::SpillCell(_)))
}

impl Model<'_> {
    // The formula index of the cell at `source` when every cell of `target` can hold it as is.
    fn shareable_formula(&self, sheet: u32, source: (i32, i32), target: &Area) -> Option<i32> {
        let Some(Cell::CellFormula { f, .. }) = self
            .workbook
            .worksheet(sheet)
            .ok()?
            .cell(source.0, source.1)
        else {
            return None;
        };
        let (node, static_result) = self.parsed_formulas.get(sheet as usize)?.get(*f as usize)?;
        if static_result.may_spill() {
            return None;
        }
        is_stored_unchanged_over(node, target).then_some(*f)
    }

    fn copies_share_formula(
        &mut self,
        text: &str,
        source: (i32, i32),
        target: &Area,
    ) -> Result<bool, String> {
        let Some(formula) = self.formula_without_prefix(text) else {
            return Ok(false);
        };
        let cell_reference = CellReferenceRC {
            sheet: self.workbook.worksheet(target.sheet)?.get_name(),
            row: source.0,
            column: source.1,
        };
        let node = self.parser.parse(formula, &cell_reference);
        Ok(!run_static_analysis_on_node(&node).may_spill()
            && is_stored_unchanged_over(&node, target))
    }
}

// The cells of an area as each is taken away, row by row; no memory while all are missing.
struct Holding {
    places: usize,
    missing: usize,
    cells: Vec<Option<Cell>>,
}

impl Holding {
    fn new(area: &Area) -> Holding {
        Holding {
            places: area.width as usize * area.height as usize,
            missing: 0,
            cells: Vec::new(),
        }
    }

    fn push(&mut self, cell: Option<Cell>) {
        if self.cells.is_empty() {
            if cell.is_none() {
                self.missing += 1;
                return;
            }
            self.cells.reserve_exact(self.places);
            self.cells.resize(self.missing, None);
        }
        self.cells.push(cell);
    }

    fn held(self) -> HeldCells {
        if self.cells.is_empty() {
            HeldCells::Nothing
        } else {
            HeldCells::Cells(self.cells)
        }
    }
}

fn places(area: &Area) -> impl Iterator<Item = (i32, i32)> {
    let columns = area.column..area.column + area.width;
    (area.row..area.row + area.height)
        .flat_map(move |row| columns.clone().map(move |column| (row, column)))
}

impl UserModel<'_> {
    /// Fills `target` with the formula of the cell at `source`, references shifted as when
    /// the formula is copied, as one undo step. Returns false, changing nothing, when the
    /// cells have to be filled as text: the source is not a plain formula, a reference would
    /// leave the sheet or invert a range, or the target holds an array or a spill.
    pub fn fill_formula(&mut self, source: (i32, i32), target: &Area) -> Result<bool, String> {
        self.fill_formula_with(source, target, FilledStyle::OfEachCell)
    }

    /// [UserModel::fill_formula] and [UserModel::fill_style] from the same source as one
    /// edit: the cells get the formula and the whole cell format of the source.
    pub fn fill_formula_and_style(
        &mut self,
        source: (i32, i32),
        target: &Area,
    ) -> Result<bool, String> {
        let style = self
            .model
            .get_cell_style_index(target.sheet, source.0, source.1)?;
        self.fill_formula_with(source, target, FilledStyle::Whole(style))
    }

    fn fill_formula_with(
        &mut self,
        source: (i32, i32),
        target: &Area,
        style: FilledStyle,
    ) -> Result<bool, String> {
        let Some(old_cells) = self.write_filled_formula(source, target, style)? else {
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
            style,
            old_cells,
        }]);
        self.evaluate_if_not_paused();
        Ok(true)
    }

    /// Returns whether [UserModel::fill_formula] would fill `target` by sharing the formula
    /// at `source`, without changing anything, so a caller can build the texts of an area
    /// that has to be filled as text before it starts writing.
    pub fn can_fill_formula(&self, source: (i32, i32), target: &Area) -> Result<bool, String> {
        if self.shareable_index(source, target).is_none() {
            return Ok(false);
        }
        Ok(!self.has_array_or_spill(target)?)
    }

    /// Returns whether `text`, entered at `source` and copied to every cell of `target`, is one
    /// formula that all of them hold as is. Entering its copy in the first cell of `target`
    /// and filling the others from there with [UserModel::fill_formula] then stores what
    /// entering each copy does, but in cells formatted as text. `source` may be in `target`.
    pub fn can_share_copies(
        &mut self,
        text: &str,
        source: (i32, i32),
        target: &Area,
    ) -> Result<bool, String> {
        Ok(is_in_sheet(target)
            && self.model.copies_share_formula(text, source, target)?
            && !self.has_array_or_spill(target)?)
    }

    fn has_array_or_spill(&self, area: &Area) -> Result<bool, String> {
        let worksheet = self.model.workbook.worksheet(area.sheet)?;
        Ok(places(area).any(|(row, column)| blocks_sharing(worksheet.cell(row, column))))
    }

    // The formula index every cell of `target` would get, before its cells are looked at.
    fn shareable_index(&self, source: (i32, i32), target: &Area) -> Option<i32> {
        if !is_in_sheet(target) {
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
        style: FilledStyle,
    ) -> Result<Option<HeldCells>, String> {
        let sheet = target.sheet;
        let Some(formula_index) = self.shareable_index(source, target) else {
            return Ok(None);
        };
        if self.has_array_or_spill(target)? {
            return Ok(None);
        }
        let mut styles = FormulaStyles::new(&self.model, sheet, formula_index);
        let last_column = target.column + target.width - 1;
        let mut holding = Holding::new(target);
        for (row, column) in places(target) {
            let style = match style {
                FilledStyle::Whole(style) => style,
                FilledStyle::OfEachCell => match styles.style_at(&mut self.model, row, column) {
                    Ok(style) => style,
                    Err(error) => {
                        self.take_back_fill(target, (row, column), holding)?;
                        return Err(error);
                    }
                },
            };
            let old = self
                .model
                .workbook
                .worksheet_mut(sheet)?
                .sheet_data
                .insert_with_room(
                    row,
                    column,
                    Cell::new_formula(formula_index, style),
                    (last_column - column) as usize + 1,
                );
            holding.push(old);
        }
        Ok(Some(holding.held()))
    }

    // `holding` has what the places of `target` before `reached` held; the rest still hold it.
    fn take_back_fill(
        &mut self,
        target: &Area,
        reached: (i32, i32),
        mut holding: Holding,
    ) -> Result<(), String> {
        let worksheet = self.model.workbook.worksheet(target.sheet)?;
        for (row, column) in places(target).skip_while(|place| *place != reached) {
            holding.push(worksheet.cell(row, column).cloned());
        }
        self.restore_cells(target, &holding.held())
    }

    // Puts back the cells of `area`.
    fn restore(
        &mut self,
        area: &Area,
        old_cells: impl Iterator<Item = Option<Cell>>,
    ) -> Result<(), String> {
        let worksheet = self.model.workbook.worksheet_mut(area.sheet)?;
        for ((row, column), old) in places(area).zip(old_cells) {
            match old {
                Some(cell) => worksheet.update_cell(row, column, cell)?,
                None => worksheet.remove_cell(row, column)?,
            }
        }
        Ok(())
    }

    pub(super) fn restore_cells(
        &mut self,
        area: &Area,
        old_cells: &HeldCells,
    ) -> Result<(), String> {
        match old_cells {
            HeldCells::Nothing => self.restore(area, std::iter::repeat(None)),
            HeldCells::Cells(cells) => self.restore(area, cells.iter().cloned()),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn a_fill_over_empty_cells_keeps_nothing_per_cell() {
        let held = |row| {
            let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
            model.set_user_input(0, 1, 2, "=A1").unwrap();
            model.set_user_input(0, 8, 2, "8").unwrap();
            let target = Area {
                sheet: 0,
                row,
                column: 2,
                width: 1,
                height: 3,
            };
            model
                .write_filled_formula((1, 2), &target, FilledStyle::Whole(0))
                .unwrap()
                .unwrap()
        };
        assert!(matches!(held(9), HeldCells::Nothing));
        for (first, row) in [(8, 0), (7, 1), (6, 2)] {
            let HeldCells::Cells(cells) = held(first) else {
                panic!("B8 was there");
            };
            assert_eq!(cells.len(), 3);
            for (at, cell) in cells.iter().enumerate() {
                assert_eq!(cell.is_some(), at == row);
            }
        }
    }
}

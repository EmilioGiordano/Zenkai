use crate::{
    cell_areas::CellArea,
    constants::{LAST_COLUMN, LAST_ROW},
    expressions::{
        parser::{
            static_analysis::{is_dynamic_when_typed, run_static_analysis_on_node},
            Node,
        },
        types::{Area, CellReferenceRC},
    },
    formula_styles::{FormulaStyles, UnquotedStyles},
    model::{Model, StoredFormula},
    types::{ArrayKind, Cell, FormulaValue},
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
        | Node::DefinedNameKind(_)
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

pub(super) fn is_in_sheet(area: &Area) -> bool {
    area.width > 0
        && area.height > 0
        && area.row >= 1
        && area.column >= 1
        && area.row.saturating_add(area.height - 1) <= LAST_ROW
        && area.column.saturating_add(area.width - 1) <= LAST_COLUMN
}

pub(super) fn formula_cell(formula: StoredFormula, style: i32) -> Cell {
    let StoredFormula { index, is_dynamic } = formula;
    if is_dynamic {
        Cell::new_array_formula(
            index,
            style,
            (1, 1),
            ArrayKind::Dynamic,
            FormulaValue::Unevaluated,
        )
    } else {
        Cell::new_formula(index, style)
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
    pub(super) fn is_unevaluated_array(&self, sheet: u32, (row, column): (i32, i32)) -> bool {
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
    pub(super) fn formula_held_as_is(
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
                if array.kind == ArrayKind::Dynamic && !cell.is_cached_value() =>
            {
                StoredFormula {
                    index: array.f,
                    is_dynamic: true,
                }
            }
            _ => return None,
        };
        let (node, _) = self
            .parsed_formulas
            .get(sheet as usize)?
            .get(formula.index as usize)?;
        is_stored_unchanged_over(node, target).then_some(formula)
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
        // A dynamic formula cannot be shared until it is evaluated.
        Ok(
            !is_dynamic_when_typed(&node, &run_static_analysis_on_node(&node))
                && is_stored_unchanged_over(&node, target),
        )
    }
}

// The cells of an area as each is taken away, row by row; no memory while all are missing.
pub(super) struct Holding {
    places: usize,
    missing: usize,
    cells: Vec<Option<Cell>>,
}

impl Holding {
    pub(super) fn new(area: &Area) -> Holding {
        Holding {
            places: area.width as usize * area.height as usize,
            missing: 0,
            cells: Vec::new(),
        }
    }

    pub(super) fn push(&mut self, cell: Option<Cell>) {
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

    pub(super) fn held(self) -> HeldCells {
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

    /// [UserModel::fill_formula], but each cell keeps its own format, without the number
    /// format it would take from the cells the formula reads. Only a quote prefix goes.
    pub fn fill_formula_keeping_styles(
        &mut self,
        source: (i32, i32),
        target: &Area,
    ) -> Result<bool, String> {
        self.fill_formula_with(source, target, FilledStyle::Kept)
    }

    fn fill_formula_with(
        &mut self,
        source: (i32, i32),
        target: &Area,
        style: FilledStyle,
    ) -> Result<bool, String> {
        if self.model.is_unevaluated_array(target.sheet, source) {
            return Ok(false);
        }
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
        if self.model.is_unevaluated_array(target.sheet, source)
            || self.shared_formula(source, target).is_none()
        {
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

    pub(super) fn has_array_or_spill(&self, area: &Area) -> Result<bool, String> {
        let worksheet = self.model.workbook.worksheet(area.sheet)?;
        Ok(places(area).any(|(row, column)| {
            self.model
                .blocks_sharing(area.sheet, worksheet.cell(row, column))
        }))
    }

    // The formula every cell of `target` would get, before its cells are looked at.
    fn shared_formula(&self, source: (i32, i32), target: &Area) -> Option<StoredFormula> {
        let worksheet = self.model.workbook.worksheet(target.sheet).ok()?;
        let cell = worksheet.cell(source.0, source.1)?;
        if self.model.may_spill(target.sheet, cell) {
            return None;
        }
        self.formula_to_fill(source, target)
    }

    // As `shared_formula`, whatever the formula gives now.
    fn formula_to_fill(&self, source: (i32, i32), target: &Area) -> Option<StoredFormula> {
        if !is_in_sheet(target) {
            return None;
        }
        let source_inside = (target.row..target.row + target.height).contains(&source.0)
            && (target.column..target.column + target.width).contains(&source.1);
        if source_inside {
            return None;
        }
        self.model.formula_held_as_is(target.sheet, source, target)
    }

    // The cells of `target` as they were, or None when they cannot be filled by sharing.
    pub(super) fn write_filled_formula(
        &mut self,
        source: (i32, i32),
        target: &Area,
        style: FilledStyle,
    ) -> Result<Option<HeldCells>, String> {
        let Some(formula) = self.shared_formula(source, target) else {
            return Ok(None);
        };
        if self.has_array_or_spill(target)? {
            return Ok(None);
        }
        self.write_formula_over(target, formula, style).map(Some)
    }

    // Redoes a fill. What was entered is as it was then, but the cells an array covers and what
    // the source gives follow from the evaluations there were, so neither refuses it now: an array
    // gives up its cells as when something is typed over them.
    pub(super) fn fill_formula_again(
        &mut self,
        source: (i32, i32),
        target: &Area,
        style: FilledStyle,
    ) -> Result<(), String> {
        let Some(formula) = self.formula_to_fill(source, target) else {
            return Err("Cannot fill the formula again".to_string());
        };
        self.release_arrays(target)?;
        self.write_formula_over(target, formula, style)?;
        Ok(())
    }

    // Takes the cells of `target` from the arrays and spills that have them.
    pub(super) fn release_arrays(&mut self, target: &Area) -> Result<(), String> {
        let worksheet = self.model.workbook.worksheet(target.sheet)?;
        let covered: Vec<(i32, i32)> = places(target)
            .filter(|(row, column)| {
                let cell = worksheet.cell(*row, *column);
                self.model.blocks_sharing(target.sheet, cell)
            })
            .collect();
        for (row, column) in &covered {
            self.model
                .structure_to_write_over(target.sheet, *row, *column)?;
        }
        for (row, column) in covered {
            self.model
                .prepare_cell_for_user_input(target.sheet, row, column)?;
        }
        Ok(())
    }

    // Returns the cells of `target` as they were.
    fn write_formula_over(
        &mut self,
        target: &Area,
        formula: StoredFormula,
        style: FilledStyle,
    ) -> Result<HeldCells, String> {
        let sheet = target.sheet;
        let mut styles = FormulaStyles::new(&self.model, sheet, formula.index);
        let mut unquoted = UnquotedStyles::default();
        let last_column = target.column + target.width - 1;
        let mut holding = Holding::new(target);
        for (row, column) in places(target) {
            let style = match style {
                FilledStyle::Whole(style) => Ok(style),
                FilledStyle::OfEachCell => styles.style_at(&mut self.model, row, column),
                FilledStyle::Kept => unquoted.style_at(&mut self.model, sheet, row, column),
            };
            let style = match style {
                Ok(style) => style,
                Err(error) => {
                    self.take_back_fill(target, (row, column), holding)?;
                    return Err(error);
                }
            };
            let old = self
                .model
                .workbook
                .worksheet_mut(sheet)?
                .sheet_data
                .insert_with_room(
                    row,
                    column,
                    formula_cell(formula, style),
                    (last_column - column) as usize + 1,
                );
            holding.push(old);
        }
        Ok(holding.held())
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
        let sheet = area.sheet;
        // A dynamic formula can have spilled over cells that no step knows of.
        let is_dynamic = CellArea::of(area).is_some_and(|area| {
            let worksheet = self.model.workbook.worksheet(sheet).ok();
            worksheet.is_some_and(|worksheet| {
                worksheet
                    .sheet_data
                    .iter_between(area.first, area.last)
                    .any(|(_, _, cell)| cell.dynamic_range().is_some_and(|size| size != (1, 1)))
            })
        });
        if is_dynamic {
            for ((row, column), old) in places(area).zip(old_cells) {
                self.restore_entered(sheet, row, column, &old)?;
            }
            return Ok(());
        }
        let worksheet = self.model.workbook.worksheet_mut(sheet)?;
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

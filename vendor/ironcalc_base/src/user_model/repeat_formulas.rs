use crate::{
    constants::{DEFAULT_ROW_HEIGHT, ROW_HEIGHT_FACTOR},
    expressions::types::Area,
    model::StoredFormula,
    user_model::{
        fill_formula::{formula_cell, is_in_sheet, Holding},
        history::{Diff, HeldCells},
        set_inputs::entered_height,
    },
    UserModel,
};

fn are_apart_in_a_column(source: &Area, target: &Area) -> bool {
    is_in_sheet(source)
        && is_in_sheet(target)
        && (source.sheet, source.column, source.width) == (target.sheet, target.column, 1)
        && target.width == 1
        && (source.row + source.height <= target.row || target.row + target.height <= source.row)
}

// The rows that the first ones of `target` repeat, each once: `source` is repeated under itself
// and over itself, so each row of `target` is a whole number of times `source` away from its own.
fn repeated_rows(source: &Area, target: &Area) -> impl Iterator<Item = i32> {
    let (first, height) = (source.row, source.height);
    (target.row..target.row + height.min(target.height))
        .map(move |row| first + (row - first).rem_euclid(height))
}

impl UserModel<'_> {
    /// Fills `target` with the formulas and the whole cell formats of `source`, repeated from the
    /// block on, references shifted as when each is copied, as one undo step. Both are blocks of
    /// one column. Returns false, changing nothing, when the cells have to be filled as text: for
    /// what [UserModel::fill_formula] does in any of the cells of `source`, and when entering a
    /// copy would make its row taller.
    pub fn repeat_formulas(&mut self, source: &Area, target: &Area) -> Result<bool, String> {
        let Some(formulas) = self.formulas_to_repeat(source, target)? else {
            return Ok(false);
        };
        let old_cells = self.write_repeated(target, &formulas)?;
        self.push_diff_list(vec![Diff::RepeatFormulas {
            sheet: target.sheet,
            column: target.column,
            source_row: source.row,
            source_height: source.height,
            row: target.row,
            height: target.height,
            old_cells,
        }]);
        self.evaluate_if_not_paused();
        Ok(true)
    }

    /// Returns whether [UserModel::repeat_formulas] would fill `target`, changing nothing.
    pub fn can_repeat_formulas(&self, source: &Area, target: &Area) -> Result<bool, String> {
        Ok(self.formulas_to_repeat(source, target)?.is_some())
    }

    fn formulas_to_repeat(
        &self,
        source: &Area,
        target: &Area,
    ) -> Result<Option<Vec<(StoredFormula, i32)>>, String> {
        let Some(formulas) = self.entered_formulas(source, target) else {
            return Ok(None);
        };
        let worksheet = self.model.workbook.worksheet(source.sheet)?;
        let may_be_an_array = repeated_rows(source, target).any(|row| {
            self.model
                .is_unevaluated_array(source.sheet, (row, source.column))
                || worksheet
                    .cell(row, source.column)
                    .is_some_and(|cell| self.model.may_spill(source.sheet, cell))
        });
        if may_be_an_array
            || self.has_array_or_spill(target)?
            || self.needs_taller_rows(source, target)?
        {
            return Ok(None);
        }
        Ok(Some(formulas))
    }

    // As the fill handle enters formulas: in the default format, which is not theirs yet.
    fn needs_taller_rows(&self, source: &Area, target: &Area) -> Result<bool, String> {
        let worksheet = self.model.workbook.worksheet(target.sheet)?;
        let lowest = worksheet
            .row_entries_in_force(target.row, target.row + target.height - 1)
            .filter(|entry| !entry.custom_height && !entry.hidden)
            .map(|entry| entry.height * ROW_HEIGHT_FACTOR)
            .fold(DEFAULT_ROW_HEIGHT, f64::min);
        let font_size = self.model.workbook.styles.get_style(0)?.font.sz;
        for row in repeated_rows(source, target) {
            let text =
                self.model
                    .extend_to(source.sheet, row, source.column, row, source.column)?;
            if entered_height(&text, font_size) > lowest {
                return Ok(true);
            }
        }
        Ok(false)
    }

    // The formula and the style of each of the first cells of `target`, the others repeating
    // them, whatever the formulas give now. None when a cell could not hold one as it is.
    fn entered_formulas(&self, source: &Area, target: &Area) -> Option<Vec<(StoredFormula, i32)>> {
        if !are_apart_in_a_column(source, target) {
            return None;
        }
        let worksheet = self.model.workbook.worksheet(source.sheet).ok()?;
        repeated_rows(source, target)
            .map(|row| {
                let from = (row, source.column);
                let formula = self.model.formula_held_as_is(source.sheet, from, target)?;
                Some((formula, worksheet.get_style(row, source.column)))
            })
            .collect()
    }

    // Redoes `repeat_formulas`; an array in the way gives up its cells, as for a fill.
    pub(super) fn repeat_formulas_again(
        &mut self,
        source: &Area,
        target: &Area,
    ) -> Result<(), String> {
        let Some(formulas) = self.entered_formulas(source, target) else {
            return Err("Cannot repeat the formulas again".to_string());
        };
        self.release_arrays(target)?;
        self.write_repeated(target, &formulas)?;
        Ok(())
    }

    // Returns the cells of `target` as they were.
    fn write_repeated(
        &mut self,
        target: &Area,
        formulas: &[(StoredFormula, i32)],
    ) -> Result<HeldCells, String> {
        let worksheet = self.model.workbook.worksheet_mut(target.sheet)?;
        let mut holding = Holding::new(target);
        let rows = target.row..target.row + target.height;
        for (row, (formula, style)) in rows.zip(formulas.iter().cycle()) {
            let cell = formula_cell(*formula, *style);
            let old = worksheet
                .sheet_data
                .insert_with_room(row, target.column, cell, 1);
            holding.push(old);
        }
        Ok(holding.held())
    }
}

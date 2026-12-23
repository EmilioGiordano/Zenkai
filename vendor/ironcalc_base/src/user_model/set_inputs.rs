use std::collections::HashMap;

use crate::{
    constants::{MAX_ROW_HEIGHT, ROW_HEIGHT_FACTOR},
    expressions::{
        parser::Node,
        types::{Area, CellReferenceRC},
        utils::{is_valid_column_number, is_valid_row},
    },
    model::{KnownFormulas, StoredFormula, UnitsStyles},
    types::{ArrayKind, Cell},
    user_model::history::{CellStyleChange, Diff, EnteredCells},
    UserModel,
};

// The height the lines of `value` need in a row, in the unit of `Model::get_row_height`.
// This is in sync with the front-end auto fit row.
pub(super) fn entered_height(value: &str, font_size: f64) -> f64 {
    let line_count = value.split('\n').count() as f64;
    let line_height = font_size * 1.5;
    ((line_count - 1.0) * line_height + 8.0 + font_size).min(MAX_ROW_HEIGHT * ROW_HEIGHT_FACTOR)
}

// What the inputs of a batch share, so that none is looked up again for every cell.
#[derive(Default)]
struct Batch {
    diffs: Vec<Diff>,
    formulas: KnownFormulas,
    units: UnitsStyles,
    font_sizes: HashMap<i32, f64>,
    // The highest row each input needs, for the rows lower than that.
    heights: HashMap<i32, f64>,
}

impl Batch {
    // Joins the inputs entered one after another in a single diff.
    fn entered(&mut self, sheet: u32, at: (i32, i32), input: &str, old_value: Option<Cell>) {
        if let Some(Diff::SetCellValues { sheet: last, cells }) = self.diffs.last_mut() {
            if *last == sheet {
                cells.push(at, input, old_value);
                return;
            }
        }
        let mut cells = EnteredCells::default();
        cells.push(at, input, old_value);
        self.diffs.push(Diff::SetCellValues { sheet, cells });
    }
}

impl UserModel<'_> {
    /// Enters each (`row`, `column`, input) in `sheet`, as one undo step evaluated once. It
    /// stores what [UserModel::set_user_input] does, except that a formula entered over a
    /// formula keeps the style of its cell, and one entered over an array formula of a single
    /// cell stays an array formula. An input that is a formula the parser cannot read
    /// changes nothing, and the indexes of those are returned. What was entered before an
    /// error is kept, as one undo step.
    pub fn set_user_inputs(
        &mut self,
        sheet: u32,
        inputs: impl IntoIterator<Item = (i32, i32, String)>,
    ) -> Result<Vec<usize>, String> {
        let mut batch = Batch::default();
        let mut refused = Vec::new();
        let mut entered = Ok(());
        for (index, (row, column, value)) in inputs.into_iter().enumerate() {
            match self.enter_input(sheet, row, column, &value, &mut batch) {
                Ok(true) => {}
                Ok(false) => refused.push(index),
                Err(error) => {
                    entered = Err(error);
                    break;
                }
            }
        }
        if batch.diffs.is_empty() {
            return entered.map(|()| refused);
        }
        for diff in &mut batch.diffs {
            if let Diff::SetCellValues { cells, .. } = diff {
                cells.shrink_to_fit();
            }
        }
        if !batch.heights.is_empty() {
            let heights: Vec<(i32, f64)> = batch.heights.into_iter().collect();
            let worksheet = self.model.workbook.worksheet_mut(sheet)?;
            let changes = worksheet.plan_row_heights(&heights, false);
            if !changes.is_empty() {
                worksheet.apply_row_changes(&changes, false);
                batch.diffs.push(Diff::SetRowEntries { sheet, changes });
            }
        }
        self.push_diff_list(batch.diffs);
        self.evaluate_if_not_paused();
        entered.map(|()| refused)
    }

    /// Gives each (`row`, `column`) of `sheet` the number format `num_fmt`, as one undo step
    /// that keeps two style indexes per cell. The other styles of each cell are kept.
    pub fn set_cells_number_format(
        &mut self,
        sheet: u32,
        cells: &[(i32, i32)],
        num_fmt: &str,
    ) -> Result<(), String> {
        let mut formatted: HashMap<i32, i32> = HashMap::new();
        let mut cell_changes = Vec::with_capacity(cells.len());
        let (mut first, mut last) = ((i32::MAX, i32::MAX), (0, 0));
        for &(row, column) in cells {
            let style = self.model.get_cell_style_index(sheet, row, column)?;
            let new = match formatted.get(&style) {
                Some(new) => *new,
                None => {
                    let styles = &mut self.model.workbook.styles;
                    let new = styles.get_style_with_format(style, num_fmt)?;
                    formatted.insert(style, new);
                    new
                }
            };
            let worksheet = self.model.workbook.worksheet(sheet)?;
            let old = worksheet.cell(row, column).map(Cell::get_style);
            if old == Some(new) {
                continue;
            }
            cell_changes.push(CellStyleChange {
                row,
                column,
                old,
                new: Some(new),
            });
            first = (row.min(first.0), column.min(first.1));
            last = (row.max(last.0), column.max(last.1));
        }
        if cell_changes.is_empty() {
            return Ok(());
        }
        self.apply_paint_format(sheet, None, &[], &cell_changes, false)?;
        self.push_diff_list(vec![Diff::PaintFormat {
            sheet,
            row: first.0,
            column: first.1,
            width: last.1 - first.1 + 1,
            height: last.0 - first.0 + 1,
            old_cols: None,
            new_cols: None,
            row_changes: Vec::new(),
            cell_changes,
        }]);
        Ok(())
    }

    // Returns whether the input was entered.
    fn enter_input(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        value: &str,
        batch: &mut Batch,
    ) -> Result<bool, String> {
        if !is_valid_column_number(column) {
            return Err("Invalid column".to_string());
        }
        if !is_valid_row(row) {
            return Err("Invalid row".to_string());
        }
        let old_style = self.model.get_cell_style_index(sheet, row, column)?;
        let old_cell = self.model.workbook.worksheet(sheet)?.cell(row, column);
        let over_formula = old_cell.is_some_and(|cell| cell.get_formula().is_some());
        let over_array = matches!(
            old_cell,
            Some(Cell::ArrayFormula(array)) if array.kind == ArrayKind::Cse && array.r == (1, 1)
        );
        let is_text = self.model.workbook.styles.style_is_text_format(old_style);
        let formula = self
            .model
            .formula_without_prefix(value)
            .filter(|_| over_formula || !is_text);
        if let Some(formula) = formula {
            if !self.reads_as_formula(sheet, row, column, formula)? {
                return Ok(false);
            }
        }
        let kept_style = (over_formula && formula.is_some()).then_some(old_style);
        let cell_area = Area {
            sheet,
            row,
            column,
            width: 1,
            height: 1,
        };
        let restores = self.cached_array_restores(&cell_area)?;
        batch.diffs.extend(restores);
        // Entered in a cell formatted as text, the formula would be stored as its text, but
        // not one of an array.
        if kept_style.is_some() && is_text && !over_array {
            let general = self
                .model
                .workbook
                .styles
                .get_style_with_format(old_style, "general")?;
            self.restyle_input(sheet, row, column, general, &mut batch.diffs)?;
        }
        // The value of a spill cell is determined by its anchor, so only its style is saved.
        let old_value = match self.model.workbook.worksheet(sheet)?.cell(row, column) {
            Some(cell @ Cell::SpillCell(_)) => Some(Cell::EmptyCell {
                s: cell.get_style(),
            }),
            old_value => old_value.cloned(),
        };
        if let Some(formula) = formula.filter(|_| over_array) {
            let formula = format!("={formula}");
            let known = Some(&mut batch.formulas);
            self.model
                .set_user_array_formula_knowing(&cell_area, &formula, known)?;
            batch.diffs.push(Diff::SetArrayValue {
                sheet,
                row,
                column,
                width: 1,
                height: 1,
                new_value: formula,
                old_values: vec![vec![old_value]],
            });
        } else {
            match formula {
                Some(formula) => self.enter_formula(sheet, row, column, (value, formula), batch)?,
                None => self
                    .model
                    .set_user_input(sheet, row, column, value.to_string())?,
            }
            batch.entered(sheet, (row, column), value, old_value);
        }
        let mut style = self.model.get_cell_style_index(sheet, row, column)?;
        if let Some(kept) = kept_style.filter(|kept| *kept != style) {
            self.restyle_input(sheet, row, column, kept, &mut batch.diffs)?;
            style = kept;
        }
        let font_size = match batch.font_sizes.get(&style) {
            Some(size) => *size,
            None => {
                let size = self.model.workbook.styles.get_style(style)?.font.sz;
                batch.font_sizes.insert(style, size);
                size
            }
        };
        let height = entered_height(value, font_size);
        if height > self.model.get_row_height(sheet, row)? {
            let needed = batch.heights.entry(row).or_insert(height);
            *needed = needed.max(height);
        }
        Ok(true)
    }

    fn reads_as_formula(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        formula: &str,
    ) -> Result<bool, String> {
        let cell_reference = CellReferenceRC {
            sheet: self.model.workbook.worksheet(sheet)?.get_name(),
            row,
            column,
        };
        let parsed = self.model.parser.parse(formula, &cell_reference);
        Ok(!matches!(parsed, Node::ParseErrorKind { .. }))
    }

    // `value` is the input and `formula` the formula in it.
    fn enter_formula(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        (value, formula): (&str, &str),
        batch: &mut Batch,
    ) -> Result<(), String> {
        let known = Some(&mut batch.formulas);
        let (index, is_dynamic) = self
            .model
            .store_formula_in(sheet, row, column, formula, known)?;
        if is_dynamic {
            let known = Some(&mut batch.formulas);
            return self
                .model
                .set_user_input_knowing(sheet, row, column, value.to_string(), known);
        }
        let formula = StoredFormula {
            index,
            is_dynamic: false,
        };
        self.model
            .set_user_formula_index(sheet, row, column, formula, &mut batch.units)
    }

    // By its index: a style given by value would come back from redo without its named style.
    fn restyle_input(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        style: i32,
        diffs: &mut Vec<Diff>,
    ) -> Result<(), String> {
        let old_styles = self.write_filled_style(
            style,
            &Area {
                sheet,
                row,
                column,
                width: 1,
                height: 1,
            },
        )?;
        diffs.push(Diff::FillStyle {
            sheet,
            row,
            column,
            width: 1,
            height: 1,
            style_index: style,
            old_styles,
        });
        Ok(())
    }
}

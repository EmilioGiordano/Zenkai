#![deny(missing_docs)]

use std::{
    collections::{HashMap, HashSet},
    io::Cursor,
};

use csv::{ReaderBuilder, WriterBuilder};
use serde::{Deserialize, Serialize};

use crate::{
    cell::CellValue,
    cf_types::{CfRule, ConditionalFormatting},
    cut_paste::map_cf_sqref_to_target,
    expressions::types::{Area, CellReferenceIndex},
    model::CellStructure,
    types::{Cell, Style},
    UserModel,
};

use crate::user_model::history::Diff;

/// Data for the clipboard
pub type ClipboardData = HashMap<i32, HashMap<i32, ClipboardCell>>;

pub type ClipboardTuple = (i32, i32, i32, i32);

#[derive(Clone, Copy, PartialEq, Eq)]
enum PastedInput {
    TextVerbatim,
    Typed,
}

#[derive(Serialize, Deserialize)]
pub struct ClipboardCell {
    text: String,
    is_spill: bool,
    style: Style,
    #[serde(default)]
    input: CellInput,
}

// What a copied cell holds, as far as pasting under `@` must tell it from typed input.
#[derive(Serialize, Deserialize, Default)]
enum CellInput {
    // A payload from before this was recorded.
    #[default]
    Unspecified,
    // A formula, number, boolean, error or empty cell.
    Typed,
    // The string of a string cell, without any quote prefix.
    Literal(String),
}

impl ClipboardCell {
    // The text to write as is when the cell has the `@` format.
    fn verbatim_text(&self) -> Option<&str> {
        if self.style.num_fmt != "@" {
            return None;
        }
        match &self.input {
            CellInput::Literal(text) => Some(text),
            // A formula and a literal "=1+1" read the same here; keeping the text is the
            // behaviour from before `input` existed.
            CellInput::Unspecified if self.style.quote_prefix => {
                Some(self.text.strip_prefix('\'').unwrap_or(&self.text))
            }
            CellInput::Unspecified => Some(&self.text),
            CellInput::Typed => None,
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct Clipboard {
    pub(crate) csv: String,
    pub(crate) data: ClipboardData,
    pub(crate) sheet: u32,
    pub(crate) range: (i32, i32, i32, i32),
    // Each conditional format over the copied area, with the part of its range inside it.
    #[serde(default)]
    pub(crate) conditional_formats: Vec<(String, CfRule)>,
}

impl<'a> UserModel<'a> {
    /// Returns a copy of the selected area
    pub fn copy_to_clipboard(&self) -> Result<Clipboard, String> {
        let sheet = self.get_selected_view().sheet;
        let dimension = self.model.workbook.worksheet(sheet)?.dimension();
        self.copy_to_clipboard_within(dimension.max_row, dimension.max_column)
    }

    /// Returns a copy of the selected area, cut at `last_row` and `last_column`, which must
    /// be those of the selected sheet's dimension. A caller that keeps them up to date
    /// copies without walking every cell of the sheet, as computing the dimension does.
    pub fn copy_to_clipboard_within(
        &self,
        last_row: i32,
        last_column: i32,
    ) -> Result<Clipboard, String> {
        let selected_area = self.get_selected_view();
        let sheet = selected_area.sheet;
        let mut wtr = WriterBuilder::new().delimiter(b'\t').from_writer(vec![]);

        let mut data = HashMap::new();
        let [row_start, column_start, row_end, column_end] = selected_area.range;
        let row_end = row_end.min(last_row).max(row_start);
        let column_end = column_end.min(last_column).max(column_start);
        for row in row_start..=row_end {
            let mut data_row = HashMap::new();
            let mut text_row = Vec::new();
            for column in column_start..=column_end {
                let text = self.get_formatted_cell_value(sheet, row, column)?;
                let content = self.get_cell_content(sheet, row, column)?;
                let style = self.model.get_style_for_cell(sheet, row, column)?;
                let is_spill = matches!(
                    self.model.get_cell_structure(sheet, row, column)?,
                    CellStructure::SpillArray { .. } | CellStructure::SpillDynamic { .. }
                );
                let is_string_cell = matches!(
                    self.model.workbook.worksheet(sheet)?.cell(row, column),
                    Some(Cell::SharedString { .. })
                );
                let input = match self.model.get_cell_value_by_index(sheet, row, column)? {
                    CellValue::String(text) if is_string_cell => CellInput::Literal(text),
                    _ => CellInput::Typed,
                };
                data_row.insert(
                    column,
                    ClipboardCell {
                        text: content,
                        is_spill,
                        style,
                        input,
                    },
                );
                text_row.push(text);
            }
            wtr.write_record(text_row)
                .map_err(|e| format!("Error while processing csv: {e}"))?;
            data.insert(row, data_row);
        }

        let csv = String::from_utf8(
            wtr.into_inner()
                .map_err(|e| format!("Processing error: '{e}'"))?,
        )
        .map_err(|e| format!("Error converting from utf8: '{e}'"))?;

        Ok(Clipboard {
            csv: csv.trim().to_string(),
            data,
            sheet,
            range: (row_start, column_start, row_end, column_end),
            conditional_formats: self.model.get_cf_rules_to_copy(
                sheet,
                row_start,
                column_start,
                row_end,
                column_end,
                row_start,
                column_start,
            ),
        })
    }

    /// Paste text that we copied
    pub fn paste_from_clipboard(
        &mut self,
        source_sheet: u32,
        source_range: ClipboardTuple,
        clipboard: &ClipboardData,
        is_cut: bool,
    ) -> Result<(), String> {
        let (first_row, first_column, last_row, last_column) = source_range;
        let conditional_formats = self.model.get_cf_rules_to_copy(
            source_sheet,
            first_row,
            first_column,
            last_row,
            last_column,
            first_row,
            first_column,
        );
        self.paste_from_clipboard_with_conditional_formats(
            source_sheet,
            source_range,
            clipboard,
            &conditional_formats,
            is_cut,
        )
    }

    /// Paste text that we copied, with the conditional formats the copy took
    /// (`Clipboard::conditional_formats`) instead of those of the source now, which an
    /// earlier paste over the source may have changed. A cut moves the source's own.
    pub fn paste_from_clipboard_with_conditional_formats(
        &mut self,
        source_sheet: u32,
        source_range: ClipboardTuple,
        clipboard: &ClipboardData,
        conditional_formats: &[(String, CfRule)],
        is_cut: bool,
    ) -> Result<(), String> {
        let mut diff_list = Vec::new();
        let view = self.get_selected_view();
        let (source_first_row, source_first_column, source_last_row, source_last_column) =
            source_range;
        let sheet = view.sheet;
        let [selected_row, selected_column, _, _] = view.range;
        let mut max_row = selected_row;
        let mut max_column = selected_column;
        let area = &Area {
            sheet,
            row: source_first_row,
            column: source_first_column,
            width: source_last_column - source_first_column + 1,
            height: source_last_row - source_first_row + 1,
        };
        let target_area = &Area {
            sheet,
            row: selected_row,
            column: selected_column,
            width: source_last_column - source_first_column + 1,
            height: source_last_row - source_first_row + 1,
        };

        let source_area = Area {
            sheet: source_sheet,
            ..*area
        };
        // Read before anything is written: the target may overlap the source.
        let mut source_cells = HashMap::new();
        if is_cut {
            self.check_cached_arrays_move_whole(&source_area, target_area)?;
            let worksheet = self.model.workbook.worksheet(source_sheet)?;
            for row in source_first_row..=source_last_row {
                for column in source_first_column..=source_last_column {
                    source_cells.insert((row, column), worksheet.cell(row, column).cloned());
                }
            }
        }
        let mut kept = Vec::new();

        let mut seen_cells = HashSet::new();
        // Compute all changes
        let mut changes = Vec::new();
        for (source_row, data_row) in clipboard {
            let delta_row = source_row - source_first_row;
            let target_row = selected_row + delta_row;
            max_row = max_row.max(target_row);
            for (source_column, value) in data_row {
                let delta_column = source_column - source_first_column;
                let target_column = selected_column + delta_column;
                max_column = max_column.max(target_column);

                // A cell that keeps a cached value moves as it is, as no input gives it back.
                let source_cell = source_cells
                    .get(&(*source_row, *source_column))
                    .cloned()
                    .flatten();
                match source_cell {
                    Some(mut cell) if self.keeps_cached_value(source_sheet, &cell)? => {
                        let formula = match &mut cell {
                            Cell::SpillCell(spill) => {
                                spill.a = (
                                    selected_row + spill.a.0 - source_first_row,
                                    selected_column + spill.a.1 - source_first_column,
                                );
                                None
                            }
                            _ => Some(self.model.move_cell_value_to_area(
                                &value.text,
                                &CellReferenceIndex {
                                    sheet,
                                    column: *source_column,
                                    row: *source_row,
                                },
                                &CellReferenceIndex {
                                    sheet,
                                    column: target_column,
                                    row: target_row,
                                },
                                area,
                            )?),
                        };
                        let old_value = self
                            .model
                            .workbook
                            .worksheet(sheet)?
                            .cell(target_row, target_column)
                            .cloned();
                        kept.push((target_row, target_column, formula, cell, old_value));
                        seen_cells.insert((target_row, target_column));
                        continue;
                    }
                    _ => {}
                }

                if value.is_spill {
                    // Spill cells carry no formula/value, but their style should still be copied.
                    let old_style =
                        self.model
                            .get_cell_style_or_none(sheet, target_row, target_column)?;
                    changes.push((
                        target_row,
                        target_column,
                        None,
                        old_style,
                        None,
                        value.style.clone(),
                        PastedInput::Typed,
                    ));
                    seen_cells.insert((target_row, target_column));
                    continue;
                }

                // We are copying the value in
                // (source_row, source_column) to (target_row , target_column)
                // References in formulas are displaced

                // remain in the copied area
                let source = &CellReferenceIndex {
                    sheet,
                    column: *source_column,
                    row: *source_row,
                };
                let target = &CellReferenceIndex {
                    sheet,
                    column: target_column,
                    row: target_row,
                };
                let (new_value, input) = if let Some(text) = value.verbatim_text() {
                    (text.to_string(), PastedInput::TextVerbatim)
                } else if is_cut {
                    (
                        self.model
                            .move_cell_value_to_area(&value.text, source, target, area)?,
                        PastedInput::Typed,
                    )
                } else {
                    (
                        self.model
                            .extend_copied_value(&value.text, source, target)?,
                        PastedInput::Typed,
                    )
                };

                let old_value = self
                    .model
                    .workbook
                    .worksheet(sheet)?
                    .cell(target_row, target_column)
                    .cloned();

                let old_style =
                    self.model
                        .get_cell_style_or_none(sheet, target_row, target_column)?;
                changes.push((
                    target_row,
                    target_column,
                    old_value.clone(),
                    old_style.clone(),
                    Some(new_value.clone()),
                    value.style.clone(),
                    input,
                ));
                seen_cells.insert((target_row, target_column));
            }
        }
        diff_list.extend(self.cached_array_restores(target_area)?);
        // clear the whole area (this resets array formulas)
        self.model.range_clear_contents(target_area)?;
        // Cells of the area the clipboard has nothing for are cleared without a diff.
        self.pending_recalculation.add_area(target_area);
        for (target_row, target_column, formula, cell, old_value) in kept {
            let new_value = self.model.place_cached_cell(
                sheet,
                target_row,
                target_column,
                formula.as_deref(),
                cell,
            )?;
            diff_list.push(Diff::SetCell {
                sheet,
                row: target_row,
                column: target_column,
                new_value: Box::new(new_value),
                old_value: Box::new(old_value),
            });
        }
        // set the new values and styles
        for (target_row, target_column, old_value, old_style, new_value, style, input) in changes {
            // Typing under `@` stores text, so the pasted style goes first only for literal
            // text; a formula or number from an `@` cell is typed under General and gets its
            // style after. The step replays in this order on redo.
            let target_is_text = self
                .model
                .get_cell_style_index(sheet, target_row, target_column)
                .is_ok_and(|s| self.model.workbook.styles.style_is_text_format(s));
            let first_style = if new_value.is_none() {
                None
            } else if input == PastedInput::Typed && style.num_fmt == "@" {
                Some(Style {
                    num_fmt: "general".to_string(),
                    ..style.clone()
                })
            } else if input == PastedInput::TextVerbatim || target_is_text {
                Some(style.clone())
            } else {
                None
            };
            if let Some(first_style) = first_style {
                self.model
                    .set_cell_style(sheet, target_row, target_column, &first_style)?;
                diff_list.push(Diff::SetCellStyle {
                    sheet,
                    row: target_row,
                    column: target_column,
                    old_value: Box::new(old_style.clone()),
                    new_value: Box::new(first_style),
                });
            }
            if let Some(ref v) = new_value {
                self.model
                    .set_user_input(sheet, target_row, target_column, v.clone())?;
                diff_list.push(Diff::SetCellValue {
                    sheet,
                    row: target_row,
                    column: target_column,
                    new_value: v.clone(),
                    old_value: Box::new(old_value),
                });
            }
            if input == PastedInput::Typed || style.quote_prefix {
                self.model
                    .set_cell_style(sheet, target_row, target_column, &style)?;

                diff_list.push(Diff::SetCellStyle {
                    sheet,
                    row: target_row,
                    column: target_column,
                    old_value: Box::new(old_style),
                    new_value: Box::new(style),
                });
            }
        }
        if is_cut {
            // A cached array is cleared whole in one step, so that redoing it clears no part
            // of it alone; its cells are then empty for the loop below.
            for array in self.model.cached_arrays_in(&source_area)? {
                let old_value = (array.row..array.row + array.height)
                    .map(|row| {
                        (array.column..array.column + array.width)
                            .map(|column| source_cells.remove(&(row, column)).flatten())
                            .collect()
                    })
                    .collect();
                diff_list.push(Diff::RangeClearContents {
                    sheet: array.sheet,
                    row: array.row,
                    column: array.column,
                    width: array.width,
                    height: array.height,
                    old_value,
                });
                self.model.range_clear_contents(&array)?;
            }
            for row in source_first_row..=source_last_row {
                for column in source_first_column..=source_last_column {
                    if (source_sheet == sheet) && seen_cells.contains(&(row, column)) {
                        continue;
                    }
                    // As it was before the paste: clearing an anchor clears its spill first.
                    let old_value = source_cells.remove(&(row, column)).flatten();

                    diff_list.push(Diff::RangeClearContents {
                        sheet: source_sheet,
                        row,
                        column,
                        width: 1,
                        height: 1,
                        old_value: vec![vec![old_value.clone()]],
                    });

                    // If the source is a dynamic formula anchor, range_clear_contents
                    // would erase its entire spill — including cells that were just
                    // written to by this paste.  Clear the anchor and its spill cells
                    // individually instead, skipping any paste-target cells.
                    let spill_dims = old_value.as_ref().and_then(Cell::dynamic_range);
                    if let Some((spill_w, spill_h)) = spill_dims {
                        let ws = self.model.workbook.worksheet_mut(source_sheet)?;
                        for sr in row..row + spill_h {
                            for sc in column..column + spill_w {
                                if (source_sheet == sheet) && seen_cells.contains(&(sr, sc)) {
                                    continue;
                                }
                                if sr == row && sc == column {
                                    let _ = ws.cell_clear_contents(sr, sc);
                                } else {
                                    let _ = ws.cell_clear_spill(sr, sc);
                                }
                            }
                        }
                    } else {
                        let area = Area {
                            sheet: source_sheet,
                            row,
                            column,
                            width: 1,
                            height: 1,
                        };
                        self.model.range_clear_contents(&area)?;
                    }
                    let old_style = self
                        .model
                        .get_cell_style_or_none(source_sheet, row, column)?;
                    let default_style = Style::default();
                    self.model
                        .set_cell_style(source_sheet, row, column, &default_style)?;
                    diff_list.push(Diff::SetCellStyle {
                        sheet: source_sheet,
                        row,
                        column,
                        old_value: Box::new(old_style),
                        new_value: Box::new(default_style),
                    });
                }
            }
            // Update external formulas that reference cells in the moved area.
            // source_sheet is used here (not `sheet`) so cross-sheet paste works.
            let ext_area = Area {
                sheet: source_sheet,
                row: source_first_row,
                column: source_first_column,
                width: source_last_column - source_first_column + 1,
                height: source_last_row - source_first_row + 1,
            };
            let ext_updates = self.model.get_external_formula_updates_for_cut(
                &ext_area,
                selected_row,
                selected_column,
            )?;
            for (ext_sheet, ext_row, ext_col, new_formula) in ext_updates {
                let old_cell = self
                    .model
                    .workbook
                    .worksheet(ext_sheet)?
                    .cell(ext_row, ext_col)
                    .cloned();
                self.model
                    .set_user_input(ext_sheet, ext_row, ext_col, new_formula.clone())?;
                diff_list.push(Diff::SetCellValue {
                    sheet: ext_sheet,
                    row: ext_row,
                    column: ext_col,
                    new_value: new_formula,
                    old_value: Box::new(old_cell),
                });
            }
            // Update defined names whose references land inside the moved area.
            let dn_updates = self.model.get_defined_name_updates_for_cut(
                &ext_area,
                selected_row,
                selected_column,
            );
            for (dn_name, dn_scope, old_formula, new_formula) in dn_updates {
                diff_list.push(Diff::UpdateDefinedName {
                    name: dn_name.clone(),
                    scope: dn_scope,
                    old_formula: old_formula.clone(),
                    new_name: dn_name.clone(),
                    new_scope: dn_scope,
                    new_formula: new_formula.clone(),
                });
                self.model.update_defined_name(
                    &dn_name,
                    dn_scope,
                    &dn_name,
                    dn_scope,
                    &new_formula,
                )?;
            }
            // Update conditional formatting ranges and formula references.
            let cf_updates = self.model.get_conditional_formatting_updates_for_cut(
                &ext_area,
                selected_row,
                selected_column,
            )?;
            for (cf_sheet, cf_idx, new_range, new_rule) in cf_updates {
                let old_cf = self
                    .model
                    .workbook
                    .worksheet(cf_sheet)?
                    .conditional_formatting
                    .get(cf_idx)
                    .ok_or_else(|| format!("CF index {cf_idx} not found"))?
                    .clone();
                {
                    let ws = self.model.workbook.worksheet_mut(cf_sheet)?;
                    ws.conditional_formatting[cf_idx].range = new_range.clone();
                    ws.conditional_formatting[cf_idx].cf_rule = new_rule.clone();
                }
                diff_list.push(Diff::UpdateConditionalFormatting {
                    sheet: cf_sheet,
                    index: cf_idx as u32,
                    old_range: old_cf.range,
                    old_rule: Box::new(old_cf.cf_rule),
                    old_priority: old_cf.priority,
                    new_range,
                    new_rule: Box::new(new_rule),
                });
            }
        } else {
            // Copy-paste: duplicate CF rules from the source area to the target.
            for (range, rule) in conditional_formats {
                let new_range = map_cf_sqref_to_target(
                    range,
                    source_first_row,
                    source_first_column,
                    source_last_row,
                    source_last_column,
                    selected_row,
                    selected_column,
                );
                let existing = &self.model.workbook.worksheet(sheet)?.conditional_formatting;
                // A block pasted back onto its own place keeps each of its rules once.
                if new_range.is_empty()
                    || existing
                        .iter()
                        .any(|cf| cf.range == new_range && cf.cf_rule == *rule)
                {
                    continue;
                }
                let new_rule = rule.clone();
                let priority = existing
                    .iter()
                    .map(|cf| cf.priority)
                    .max()
                    .map(|m| m + 1)
                    .unwrap_or(1);
                self.model
                    .workbook
                    .worksheet_mut(sheet)?
                    .conditional_formatting
                    .push(ConditionalFormatting {
                        range: new_range.clone(),
                        cf_rule: new_rule.clone(),
                        priority,
                    });
                diff_list.push(Diff::AddConditionalFormatting {
                    sheet,
                    range: new_range,
                    rule: Box::new(new_rule),
                    priority,
                });
            }
        }
        self.push_diff_list(diff_list);
        // select the pasted area
        self.set_selected_range(selected_row, selected_column, max_row, max_column)?;
        self.evaluate_if_not_paused();
        Ok(())
    }

    fn keeps_cached_value(&self, sheet: u32, cell: &Cell) -> Result<bool, String> {
        match cell.spill_anchor() {
            Some((row, column)) => self.model.is_cached_anchor(sheet, row, column),
            None => Ok(cell.is_cached_value()),
        }
    }

    // A cut moves a cached array whole, and onto cells it does not cover itself, since its
    // cells move as they are and its source is cleared whole.
    fn check_cached_arrays_move_whole(&self, source: &Area, target: &Area) -> Result<(), String> {
        let refused = || Err("Cannot write in a cell that is part of an array formula".to_string());
        if !self.model.cached_arrays_reaching_out(source)?.is_empty() {
            return refused();
        }
        let worksheet = self.model.workbook.worksheet(source.sheet)?;
        for row in source.row..source.row + source.height {
            for column in source.column..source.column + source.width {
                let Some((anchor_row, anchor_column)) =
                    worksheet.cell(row, column).and_then(Cell::spill_anchor)
                else {
                    continue;
                };
                let anchored_inside = anchor_row >= source.row && anchor_column >= source.column;
                if !anchored_inside
                    && self
                        .model
                        .is_cached_anchor(source.sheet, anchor_row, anchor_column)?
                {
                    return refused();
                }
            }
        }
        let onto_itself = source.sheet == target.sheet
            && self.model.cached_arrays_in(source)?.iter().any(|array| {
                array.row < target.row + target.height
                    && target.row < array.row + array.height
                    && array.column < target.column + target.width
                    && target.column < array.column + array.width
            });
        if onto_itself {
            return refused();
        }
        Ok(())
    }

    /// Paste a csv-string into the model
    pub fn paste_csv_string(&mut self, area: &Area, csv: &str) -> Result<(), String> {
        let sheet = area.sheet;

        // First pass: parse all records so we know the full extent before touching any cells.
        let mut records: Vec<Vec<String>> = Vec::new();
        let mut max_width: i32 = 0;
        let csv_reader = Cursor::new(csv);
        let mut reader = ReaderBuilder::new()
            .delimiter(b'\t')
            .has_headers(false)
            .from_reader(csv_reader);
        for r in reader.records().flatten() {
            let row_data: Vec<String> = r.iter().map(|v| v.to_string()).collect();
            max_width = max_width.max(row_data.len() as i32);
            records.push(row_data);
        }
        if records.is_empty() {
            return Ok(());
        }

        // Check whether any static array formula would be partially overwritten.
        let paste_area = Area {
            sheet,
            row: area.row,
            column: area.column,
            width: max_width,
            height: records.len() as i32,
        };

        // Capture old values BEFORE clearing so undo can restore them correctly.
        let mut old_values: HashMap<(i32, i32), Option<Cell>> = HashMap::new();
        {
            let ws = self.model.workbook.worksheet(sheet)?;
            for r in area.row..area.row + records.len() as i32 {
                for c in area.column..area.column + max_width {
                    old_values.insert((r, c), ws.cell(r, c).cloned());
                }
            }
        }

        let mut diff_list = self.cached_array_restores(&paste_area)?;
        self.model.range_clear_contents(&paste_area)?;
        // Cells of the area a short record has nothing for are cleared without a diff.
        self.pending_recalculation.add_area(&paste_area);

        // Second pass: write values and build diff list.
        let mut row = area.row;
        let mut last_column = area.column;
        for row_data in &records {
            let mut column = area.column;
            for value in row_data {
                let old_value = old_values.remove(&(row, column)).unwrap_or(None);
                self.model
                    .set_user_input(sheet, row, column, value.to_string())?;
                diff_list.push(Diff::SetCellValue {
                    sheet,
                    row,
                    column,
                    new_value: value.to_string(),
                    old_value: Box::new(old_value),
                });
                column += 1;
            }
            last_column = last_column.max(column - 1);
            row += 1;
        }
        self.push_diff_list(diff_list);
        // select the pasted area
        self.set_selected_range(area.row, area.column, row - 1, last_column)?;
        self.evaluate_if_not_paused();
        Ok(())
    }
}

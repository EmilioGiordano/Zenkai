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
    constants::{LAST_COLUMN, LAST_ROW},
    cut_paste::{check_formula_length, check_stored_length, map_cf_sqref_to_target},
    expressions::types::{Area, CellReferenceIndex},
    model::{CellStructure, KnownFormulas},
    name_rename::RenamedTexts,
    types::{ArrayKind, Cell, Style},
    UserModel,
};

use crate::user_model::history::Diff;

/// Data for the clipboard
pub type ClipboardData = HashMap<i32, HashMap<i32, ClipboardCell>>;

pub type ClipboardTuple = (i32, i32, i32, i32);

fn area_of(sheet: u32, (row, column, last_row, last_column): ClipboardTuple) -> Area {
    Area {
        sheet,
        row,
        column,
        width: last_column - column + 1,
        height: last_row - row + 1,
    }
}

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
    // The string of a cell without a quote prefix, which `text` has when there is one.
    fn unquoted_text(&self) -> Option<&str> {
        match &self.input {
            CellInput::Literal(text) if !self.style.quote_prefix => Some(text),
            _ => None,
        }
    }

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
    pub data: ClipboardData,
    pub(crate) sheet: u32,
    pub(crate) range: (i32, i32, i32, i32),
    // Each conditional format over the copied area, with the part of its range inside it.
    #[serde(default)]
    pub(crate) conditional_formats: Vec<(String, CfRule)>,
}

impl<'a> UserModel<'a> {
    /// Returns a copy of the selected area
    pub fn copy_to_clipboard(&self) -> Result<Clipboard, String> {
        let view = self.get_selected_view();
        let dimension = self.model.workbook.worksheet(view.sheet)?.dimension();
        self.copy_range_to_clipboard(
            view.sheet,
            view.range,
            dimension.max_row,
            dimension.max_column,
            || Ok(()),
        )
    }

    /// Returns a copy of `range`, its first row and column and its last ones, without
    /// changing the selection. It is cut at `last_row` and `last_column`, which must be those
    /// of the sheet's dimension: a caller that keeps them up to date copies without walking
    /// every cell of the sheet, as computing the dimension does. `before_row` is called
    /// before each row, and an error of it ends the copy.
    pub fn copy_range_to_clipboard(
        &self,
        sheet: u32,
        range: [i32; 4],
        last_row: i32,
        last_column: i32,
        before_row: impl Fn() -> Result<(), String>,
    ) -> Result<Clipboard, String> {
        self.model.workbook.worksheet(sheet)?;
        let mut wtr = WriterBuilder::new().delimiter(b'\t').from_writer(vec![]);

        let mut data = HashMap::new();
        let [row_start, column_start, row_end, column_end] = range;
        let row_end = row_end.min(last_row).max(row_start);
        let column_end = column_end.min(last_column).max(column_start);
        for row in row_start..=row_end {
            before_row()?;
            let mut data_row = HashMap::new();
            let mut text_row = Vec::new();
            for column in column_start..=column_end {
                let text = self.get_formatted_cell_value(sheet, row, column)?;
                let of_data_table = self.model.data_table_value(sheet, row, column)?;
                let content = match &of_data_table {
                    Some(cell) => self.model.localized_value_content(cell)?,
                    None => self.get_cell_content(sheet, row, column)?,
                };
                let style = self.model.get_style_for_cell(sheet, row, column)?;
                let is_spill = of_data_table.is_none()
                    && matches!(
                        self.model.get_cell_structure(sheet, row, column)?,
                        CellStructure::SpillArray { .. } | CellStructure::SpillDynamic { .. }
                    );
                let is_string_cell = match &of_data_table {
                    Some(cell) => cell.is_entered_or_spilled_text(),
                    None => matches!(
                        self.model.workbook.worksheet(sheet)?.cell(row, column),
                        Some(Cell::SharedString { .. })
                    ),
                };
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
            // The blank cells before the first value say in which column it is.
            csv: csv.trim_end().to_string(),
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
        let moved = is_cut.then(|| area_of(source_sheet, source_range));
        self.paste_moving(
            source_sheet,
            source_range,
            clipboard,
            conditional_formats,
            moved,
        )
    }

    /// Pastes a cut of whole rows or columns. `lines` is all of what was cut, of which the
    /// clipboard holds only the used part, `source_range`, from the same corner. References to
    /// any cell of `lines` follow it, and nothing stays where they land.
    pub fn paste_cut_lines(
        &mut self,
        source_sheet: u32,
        source_range: ClipboardTuple,
        clipboard: &ClipboardData,
        lines: ClipboardTuple,
    ) -> Result<(), String> {
        let moved = area_of(source_sheet, lines);
        let [row, column, _, _] = self.get_selected_view().range;
        if row + moved.height - 1 > LAST_ROW || column + moved.width - 1 > LAST_COLUMN {
            return Err("Whole rows and columns only paste from the first one".to_string());
        }
        self.paste_moving(source_sheet, source_range, clipboard, &[], Some(moved))
    }

    // `moved` is what a cut takes away, `None` for a copy.
    fn paste_moving(
        &mut self,
        source_sheet: u32,
        source_range: ClipboardTuple,
        clipboard: &ClipboardData,
        conditional_formats: &[(String, CfRule)],
        moved: Option<Area>,
    ) -> Result<(), String> {
        let mut diff_list = Vec::new();
        let pasted = self.write_paste(
            source_sheet,
            source_range,
            clipboard,
            conditional_formats,
            moved,
            &mut diff_list,
        );
        if let Err(error) = pasted {
            self.apply_undo_diff_list(&diff_list)?;
            return Err(error);
        }
        self.push_diff_list(diff_list);
        self.evaluate_if_not_paused();
        Ok(())
    }

    // On an error `diff_list` holds what was written, for the caller to undo.
    fn write_paste(
        &mut self,
        source_sheet: u32,
        source_range: ClipboardTuple,
        clipboard: &ClipboardData,
        conditional_formats: &[(String, CfRule)],
        moved: Option<Area>,
        diff_list: &mut Vec<Diff>,
    ) -> Result<(), String> {
        let is_cut = moved.is_some();
        let view = self.get_selected_view();
        let (source_first_row, source_first_column, source_last_row, source_last_column) =
            source_range;
        let sheet = view.sheet;
        let [selected_row, selected_column, _, _] = view.range;
        let mut max_row = selected_row;
        let mut max_column = selected_column;
        let source_area = area_of(source_sheet, source_range);
        let moved_area = moved.unwrap_or_else(|| area_of(source_sheet, source_range));
        let landing_area = Area {
            sheet,
            row: selected_row,
            column: selected_column,
            ..moved_area
        };
        let target_area = &Area {
            sheet,
            row: selected_row,
            column: selected_column,
            width: source_last_column - source_first_column + 1,
            height: source_last_row - source_first_row + 1,
        };

        let cuts_lines =
            is_cut && (moved_area.width == LAST_COLUMN || moved_area.height == LAST_ROW);
        self.check_arrays_stay_whole(is_cut.then_some(&moved_area), &landing_area)?;

        // Read before anything is written: the target may overlap the source.
        let mut source_cells = HashMap::new();
        if is_cut {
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
            if !(source_first_row..=source_last_row).contains(source_row) {
                return Err("The clipboard holds a cell outside its range".to_string());
            }
            let delta_row = source_row - source_first_row;
            let target_row = selected_row + delta_row;
            max_row = max_row.max(target_row);
            for (source_column, value) in data_row {
                if !(source_first_column..=source_last_column).contains(source_column) {
                    return Err("The clipboard holds a cell outside its range".to_string());
                }
                let delta_column = source_column - source_first_column;
                let target_column = selected_column + delta_column;
                max_column = max_column.max(target_column);

                let source_cell = source_cells
                    .get(&(*source_row, *source_column))
                    .cloned()
                    .flatten();
                match source_cell {
                    Some(mut cell) if self.moves_as_it_is(source_sheet, &cell)? => {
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
                                    sheet: source_sheet,
                                    column: *source_column,
                                    row: *source_row,
                                },
                                &CellReferenceIndex {
                                    sheet,
                                    column: target_column,
                                    row: target_row,
                                },
                                &moved_area,
                            )?),
                        };
                        formula.as_deref().map_or(Ok(()), check_formula_length)?;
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
                    // The references of a copy without a sheet read the one it lands on.
                    sheet: if is_cut { source_sheet } else { sheet },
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
                } else if let Some(text) = value.unquoted_text() {
                    let quote = if self.model.text_would_retype(text) {
                        "'"
                    } else {
                        ""
                    };
                    (format!("{quote}{text}"), PastedInput::Typed)
                } else if is_cut {
                    (
                        self.model.move_cell_value_to_area(
                            &value.text,
                            source,
                            target,
                            &moved_area,
                        )?,
                        PastedInput::Typed,
                    )
                } else {
                    (
                        self.model
                            .extend_copied_value(&value.text, source, target)?,
                        PastedInput::Typed,
                    )
                };
                if input == PastedInput::Typed {
                    check_formula_length(&new_value)?;
                }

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
        // select the pasted area
        self.set_selected_range(selected_row, selected_column, max_row, max_column)?;
        // An array that moves is cleared first, as it may land on its own cells.
        if is_cut {
            for array in self.model.array_clears_in(&source_area)? {
                let old_value = (array.row..array.row + array.height)
                    .map(|row| {
                        (array.column..array.column + array.width)
                            .map(|column| source_cells.remove(&(row, column)).flatten())
                            .collect()
                    })
                    .collect();
                self.model.clear_area_contents(&array)?;
                diff_list.push(Diff::RangeClearContents {
                    sheet: array.sheet,
                    row: array.row,
                    column: array.column,
                    width: array.width,
                    height: array.height,
                    old_value,
                });
            }
        }
        if cuts_lines {
            self.remove_cells_of(&landing_area, diff_list)?;
            self.remove_cells_of(&moved_area, diff_list)?;
            self.move_line_formats(&moved_area, &landing_area, diff_list)?;
        } else {
            self.clear_pasted_area(target_area, diff_list)?;
        }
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
        let mut known = KnownFormulas::worth_for(changes.len()).then(KnownFormulas::default);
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
                self.model.set_user_input_knowing(
                    sheet,
                    target_row,
                    target_column,
                    v.clone(),
                    known.as_mut(),
                )?;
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
        if is_cut && !cuts_lines {
            for row in source_first_row..=source_last_row {
                for column in source_first_column..=source_last_column {
                    if (source_sheet == sheet) && seen_cells.contains(&(row, column)) {
                        continue;
                    }
                    // As it was before the paste, which has cleared the arrays.
                    let old_value = source_cells.remove(&(row, column)).flatten();

                    diff_list.push(Diff::RangeClearContents {
                        sheet: source_sheet,
                        row,
                        column,
                        width: 1,
                        height: 1,
                        old_value: vec![vec![old_value]],
                    });
                    self.model.clear_area_contents(&Area {
                        sheet: source_sheet,
                        row,
                        column,
                        width: 1,
                        height: 1,
                    })?;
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
        }
        if is_cut {
            // Update external formulas that reference cells in the moved area.
            let moved = self
                .model
                .move_formulas_reading_cut(&moved_area, &landing_area)?;
            for (sheet, changes) in moved {
                diff_list.push(Diff::SetFormulas { sheet, changes });
            }
            // Update defined names whose references land inside the moved area.
            let dn_updates = self
                .model
                .get_defined_name_updates_for_cut(&moved_area, &landing_area)?;
            for (dn_name, dn_scope, old_formula, new_formula) in dn_updates {
                check_stored_length(&new_formula)?;
                self.model.replace_defined_name(
                    &dn_name,
                    dn_scope,
                    &dn_name,
                    dn_scope,
                    new_formula.clone(),
                    None,
                )?;
                diff_list.push(Diff::UpdateDefinedName {
                    name: dn_name.clone(),
                    scope: dn_scope,
                    old_formula,
                    new_name: dn_name,
                    new_scope: dn_scope,
                    new_formula,
                    renamed: RenamedTexts::default(),
                });
            }
            self.cut_rules(&moved_area, &landing_area, diff_list)?;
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
                self.push_rule(sheet, new_range, rule.clone(), diff_list)?;
            }
        }
        Ok(())
    }

    fn cut_rules(
        &mut self,
        source: &Area,
        target: &Area,
        diff_list: &mut Vec<Diff>,
    ) -> Result<(), String> {
        let mut changes = self.model.rules_after_cut(source, target)?;
        // The rules that land win over the ones of the sheet, in the order they had. The highest
        // number wins.
        changes.sort_by_key(|change| change.priority);
        let mut gone = Vec::new();
        for change in changes {
            match change.stays {
                Some((new_range, new_rule)) => {
                    let sheet = self.model.workbook.worksheet_mut(change.sheet)?;
                    let rule = sheet
                        .conditional_formatting
                        .get_mut(change.index)
                        .ok_or_else(|| format!("CF index {} not found", change.index))?;
                    diff_list.push(Diff::UpdateConditionalFormatting {
                        sheet: change.sheet,
                        index: change.index as u32,
                        old_range: std::mem::replace(&mut rule.range, new_range.clone()),
                        old_rule: Box::new(std::mem::replace(&mut rule.cf_rule, new_rule.clone())),
                        old_priority: rule.priority,
                        new_range,
                        new_rule: Box::new(new_rule),
                    });
                }
                None => gone.push((change.sheet, change.index)),
            }
            if let Some((range, rule)) = change.lands {
                self.push_rule(target.sheet, range, rule, diff_list)?;
            }
        }
        // From the last one, so the indexes of the others stay good.
        gone.sort_unstable_by_key(|&place| std::cmp::Reverse(place));
        for (sheet, index) in gone {
            let old = self.model.delete_conditional_formatting(sheet, index)?;
            diff_list.push(Diff::DeleteConditionalFormatting {
                sheet,
                index: index as u32,
                old_range: old.range,
                old_rule: Box::new(old.cf_rule),
                old_priority: old.priority,
            });
        }
        Ok(())
    }

    fn push_rule(
        &mut self,
        sheet: u32,
        range: String,
        rule: CfRule,
        diff_list: &mut Vec<Diff>,
    ) -> Result<(), String> {
        let rules = &mut self
            .model
            .workbook
            .worksheet_mut(sheet)?
            .conditional_formatting;
        let priority = rules
            .iter()
            .map(|cf| cf.priority)
            .max()
            .map_or(1, |m| m + 1);
        rules.push(ConditionalFormatting {
            range: range.clone(),
            cf_rule: rule.clone(),
            priority,
        });
        diff_list.push(Diff::AddConditionalFormatting {
            sheet,
            range,
            rule: Box::new(rule),
            priority,
        });
        Ok(())
    }

    // Typing would lose a cached value, and the kind and the size of an array formula.
    fn moves_as_it_is(&self, sheet: u32, cell: &Cell) -> Result<bool, String> {
        let worksheet = self.model.workbook.worksheet(sheet)?;
        let holder = match cell.spill_anchor() {
            Some((row, column)) => worksheet.cell(row, column),
            None => Some(cell),
        };
        Ok(holder.is_some_and(|cell| {
            // The value of a circle holds for the cells it reads from where it is.
            cell.is_cached_value() && !cell.is_circular_value()
                || matches!(cell, Cell::ArrayFormula(array) if array.kind == ArrayKind::Cse)
        }))
    }

    // Clears where a paste lands, as a step of its own: redo cannot type over an array formula
    // that is still there, and the clipboard may have nothing for some of the cells.
    fn clear_pasted_area(&mut self, area: &Area, diff_list: &mut Vec<Diff>) -> Result<(), String> {
        diff_list.extend(self.cached_array_restores(area)?);
        let worksheet = self.model.workbook.worksheet(area.sheet)?;
        let old_value = (area.row..area.row + area.height)
            .map(|row| {
                (area.column..area.column + area.width)
                    .map(|column| worksheet.cell(row, column).cloned())
                    .collect()
            })
            .collect();
        self.model.clear_area_contents(area)?;
        diff_list.push(Diff::RangeClearContents {
            sheet: area.sheet,
            row: area.row,
            column: area.column,
            width: area.width,
            height: area.height,
            old_value,
        });
        Ok(())
    }

    // Refuses a cut that takes part of an array formula, and a paste that lands on part of
    // one, unless that one moves with the cut. Excel does not cut a data table, whole or not.
    fn check_arrays_stay_whole(&self, cut: Option<&Area>, target: &Area) -> Result<(), String> {
        let source_is_whole = match cut {
            Some(source) => {
                self.model.arrays_inside(source, &[source])?
                    && self.model.cached_arrays_reaching_out(source)?.is_empty()
                    && !self.model.has_data_table_in(source)?
            }
            None => true,
        };
        let mut bounds = vec![target];
        bounds.extend(cut.filter(|source| source.sheet == target.sheet));
        if source_is_whole && self.model.arrays_inside(target, &bounds)? {
            Ok(())
        } else {
            Err("Cannot write in a cell that is part of an array formula".to_string())
        }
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

        let paste_area = Area {
            sheet,
            row: area.row,
            column: area.column,
            width: max_width,
            height: records.len() as i32,
        };
        self.check_arrays_stay_whole(None, &paste_area)?;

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

        // select the pasted area
        self.set_selected_range(
            area.row,
            area.column,
            area.row + paste_area.height - 1,
            area.column + paste_area.width - 1,
        )?;
        let mut diff_list = Vec::new();
        self.clear_pasted_area(&paste_area, &mut diff_list)?;

        // Second pass: write values and build diff list.
        let inputs = records.iter().map(Vec::len).sum();
        let mut known = KnownFormulas::worth_for(inputs).then(KnownFormulas::default);
        let mut row = area.row;
        for row_data in &records {
            let mut column = area.column;
            for value in row_data {
                let old_value = old_values.remove(&(row, column)).unwrap_or(None);
                self.model.set_user_input_knowing(
                    sheet,
                    row,
                    column,
                    value.to_string(),
                    known.as_mut(),
                )?;
                diff_list.push(Diff::SetCellValue {
                    sheet,
                    row,
                    column,
                    new_value: value.to_string(),
                    old_value: Box::new(old_value),
                });
                column += 1;
            }
            row += 1;
        }
        self.push_diff_list(diff_list);
        self.evaluate_if_not_paused();
        Ok(())
    }
}

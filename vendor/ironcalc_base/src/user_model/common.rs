#![deny(missing_docs)]

use std::{
    borrow::Cow,
    collections::{BTreeSet, HashMap, HashSet, VecDeque},
    fmt::Debug,
};

use serde::{Deserialize, Serialize};

use crate::{
    auto_filter::{FilterFrames, FlippedRows, LineMove},
    cell_areas::CellArea,
    cf_types::ExtendedStyle,
    constants::{
        COLUMN_WIDTH_FACTOR, DEFAULT_COLUMN_WIDTH, LAST_COLUMN, LAST_ROW, MAX_FONT_SIZE,
        MIN_FONT_SIZE,
    },
    dependency_index::CellKey,
    expressions::{
        parser::{
            structured_reference::{names_table, TableMoves},
            CompletionContext,
        },
        types::{Area, CellReferenceIndex},
        utils::{is_valid_column_number, is_valid_row},
    },
    line_edit::{Axis, ColumnRenames, EditedLines, LineEdit, LineLosses, RowInsert},
    model::{FmtSettings, Model},
    sheet_references::SheetLosses,
    types::{
        Alignment, ArrayKind, AutoFilter, BorderItem, Cell, CellType, Col, Color, DefaultSizes,
        FontScheme, FontUnderline, HorizontalAlignment, SheetProperties, SheetState, Style, Table,
        Theme, VerticalAlignment, Workbook,
    },
};

use crate::user_model::history::{
    moved_lines, moves_lines, sheets_moved, step_cells, ColumnData, Diff, DiffList, DiffType,
    History, KeptFormula, MovedLines, QueueDiffs, RowChange, RowData, Step, StepCells,
};

use super::border_utils::is_max_border;
use super::recalculation::{changes_cells, Edits, PendingRecalculation};
use super::set_inputs::entered_height;

#[derive(Serialize, Deserialize)]
pub enum CellArrayStructure {
    // It's just a single cell
    SingleCell,
    // It is part of a dynamic array
    // (anchor_row, anchor_column, width, height)
    DynamicChild(i32, i32, i32, i32),
    // Anchor of a dynamic array (width, height)
    DynamicAnchor(i32, i32),
    // It is part of an array formula
    ArrayChild(i32, i32, i32, i32),
    // Anchor of an array formula
    ArrayAnchor(i32, i32),
}

#[derive(Serialize, Deserialize, PartialEq)]
pub enum BorderType {
    All,
    Inner,
    Outer,
    Top,
    Right,
    Bottom,
    Left,
    CenterH,
    CenterV,
    None,
}

/// This is the struct for a border area
#[derive(Serialize, Deserialize)]
pub struct BorderArea {
    pub(crate) item: BorderItem,
    pub(crate) r#type: BorderType,
}

fn boolean(value: &str) -> Result<bool, String> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!("Invalid value for boolean: '{value}'.")),
    }
}

// "true" and "false" stand for a single underline and none.
fn underline(value: &str) -> Result<FontUnderline, String> {
    match value {
        "true" | "single" => Ok(FontUnderline::Single),
        "false" | "none" => Ok(FontUnderline::None),
        "double" => Ok(FontUnderline::Double),
        "singleAccounting" => Ok(FontUnderline::SingleAccounting),
        "doubleAccounting" => Ok(FontUnderline::DoubleAccounting),
        _ => Err(format!("Invalid value for underline: '{value}'.")),
    }
}

fn horizontal(value: &str) -> Result<HorizontalAlignment, String> {
    match value {
        "center" => Ok(HorizontalAlignment::Center),
        "centerContinuous" => Ok(HorizontalAlignment::CenterContinuous),
        "distributed" => Ok(HorizontalAlignment::Distributed),
        "fill" => Ok(HorizontalAlignment::Fill),
        "general" => Ok(HorizontalAlignment::General),
        "justify" => Ok(HorizontalAlignment::Justify),
        "left" => Ok(HorizontalAlignment::Left),
        "right" => Ok(HorizontalAlignment::Right),
        _ => Err(format!(
            "Invalid value for horizontal alignment: '{value}'."
        )),
    }
}

fn vertical(value: &str) -> Result<VerticalAlignment, String> {
    match value {
        "bottom" => Ok(VerticalAlignment::Bottom),
        "center" => Ok(VerticalAlignment::Center),
        "distributed" => Ok(VerticalAlignment::Distributed),
        "justify" => Ok(VerticalAlignment::Justify),
        "top" => Ok(VerticalAlignment::Top),
        _ => Err(format!("Invalid value for vertical alignment: '{value}'.")),
    }
}

fn update_style(old_value: &Style, style_path: &str, value: &str) -> Result<Style, String> {
    let mut style = old_value.clone();
    match style_path {
        "font.b" => {
            style.font.b = boolean(value)?;
        }
        "font.i" => {
            style.font.i = boolean(value)?;
        }
        "font.u" => {
            style.font.u = underline(value)?;
        }
        "font.strike" => {
            style.font.strike = boolean(value)?;
        }
        "font.color" => {
            style.font.color = Color::from_param(value)?;
        }
        "font.name" => {
            if value.is_empty() {
                return Err("Invalid value for font name: ''.".to_string());
            }
            value.clone_into(&mut style.font.name);
            // A font of the theme's scheme is drawn in the theme's typeface, whatever its name.
            style.font.scheme = FontScheme::None;
        }
        "font.size" => {
            let new_size: f64 = value
                .parse()
                .map_err(|_| format!("Invalid value for font size: '{value}'."))?;
            if !new_size.is_finite() || !(MIN_FONT_SIZE..=MAX_FONT_SIZE).contains(&new_size) {
                return Err(format!("Invalid value for font size: '{new_size}'."));
            }
            style.font.sz = new_size;
        }
        "font.size_delta" => {
            // This is a special case, we need to add the value to the current size
            let size_delta: i32 = value
                .parse()
                .map_err(|_| format!("Invalid value for font size: '{value}'."))?;
            let new_size = style.font.sz + f64::from(size_delta);
            if new_size.is_nan() {
                return Err(format!("Invalid value for font size: '{new_size}'."));
            }
            // As Excel's grow and shrink font buttons, a step past the range stops at its end.
            style.font.sz = new_size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        }
        "fill.color" | "fill.bg_color" | "fill.fg_color" => {
            style.fill.color = Color::from_param(value)?;
        }
        "num_fmt" => {
            value.clone_into(&mut style.num_fmt);
        }
        "alignment" => {
            if !value.is_empty() {
                return Err(format!("Alignment must be empty, but found: '{value}'."));
            }
            style.alignment = None;
        }
        "alignment.horizontal" => match style.alignment {
            Some(ref mut s) => s.horizontal = horizontal(value)?,
            None => {
                let alignment = Alignment {
                    horizontal: horizontal(value)?,
                    ..Default::default()
                };
                style.alignment = Some(alignment)
            }
        },
        "alignment.vertical" => match style.alignment {
            Some(ref mut s) => s.vertical = vertical(value)?,
            None => {
                let alignment = Alignment {
                    vertical: vertical(value)?,
                    ..Default::default()
                };
                style.alignment = Some(alignment)
            }
        },
        "alignment.wrap_text" => match style.alignment {
            Some(ref mut s) => s.wrap_text = boolean(value)?,
            None => {
                let alignment = Alignment {
                    wrap_text: boolean(value)?,
                    ..Default::default()
                };
                style.alignment = Some(alignment)
            }
        },
        "alignment.shrink_to_fit" => match style.alignment {
            Some(ref mut s) => s.shrink_to_fit = boolean(value)?,
            None => {
                let alignment = Alignment {
                    shrink_to_fit: boolean(value)?,
                    ..Default::default()
                };
                style.alignment = Some(alignment)
            }
        },
        // The raw `textRotation`: empty clears it to flat, otherwise 0..=65535 is kept as is.
        "alignment.text_rotation" => {
            let rotation = if value.is_empty() {
                None
            } else {
                Some(
                    value
                        .parse::<u16>()
                        .map_err(|_| format!("Invalid value for text rotation: '{value}'."))?,
                )
            };
            match style.alignment {
                Some(ref mut s) => s.text_rotation = rotation,
                None => {
                    let alignment = Alignment {
                        text_rotation: rotation,
                        ..Default::default()
                    };
                    style.alignment = Some(alignment)
                }
            }
        }
        _ => {
            return Err(format!("Invalid style path: '{style_path}'."));
        }
    }
    Ok(style)
}

/// # A wrapper around [`Model`] for a spreadsheet end user.
/// UserModel is a wrapper around Model with undo/redo history, _diffs_, automatic evaluation and view management.
///
/// A diff in this context (or more correctly a _user diff_) is a change created by a user.
///
/// Automatic evaluation means that actions like setting a value on a cell or deleting a column
/// will evaluate the model if needed.
///
/// It is meant to be used by UI applications like Web IronCalc or TironCalc.
///
///
/// # Examples
///
/// ```rust
/// # use ironcalc_base::UserModel;
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let mut model = UserModel::new_empty("model", "en", "UTC", "en")?;
/// model.set_user_input(0, 1, 1, "=1+1")?;
/// assert_eq!(model.get_formatted_cell_value(0, 1, 1)?, "2");
/// model.undo()?;
/// assert_eq!(model.get_formatted_cell_value(0, 1, 1)?, "");
/// model.redo()?;
/// assert_eq!(model.get_formatted_cell_value(0, 1, 1)?, "2");
/// # Ok(())
/// # }
/// ```
pub struct UserModel<'a> {
    pub(crate) model: Model<'a>,
    history: History,
    // `None` after `disable_send_queue`: no change is queued.
    send_queue: Option<Vec<QueueDiffs>>,
    pause_evaluation: bool,
    // Set by an edit that did not evaluate as evaluation was paused, until the next evaluation.
    evaluation_left_out: bool,
    edit_group: Option<EditGroup>,
    pub(crate) pending_recalculation: PendingRecalculation,
    // The spill cells an undo put back that the next evaluation has to confirm.
    pub(super) spill_cells_put_back: Vec<(u32, i32, i32)>,
}

struct EditGroup {
    diffs: DiffList,
    was_paused: bool,
    // Set by [UserModel::evaluate] while the group is open.
    evaluated: bool,
    // Set by [UserModel::push_empty_step] so ending the group still records a step when no
    // cell diff was added.
    keep_if_empty: bool,
    // What was left to evaluate when the group began; empty unless evaluation was paused.
    pending_at_begin: PendingRecalculation,
}

/// Given the index of the currently selected sheet, returns the index that same
/// sheet occupies after the worksheet at `from` is moved to `to`. This lets the
/// selection follow a sheet by identity across a reorder instead of pointing at
/// whichever sheet lands in the old slot.
pub(crate) fn selected_sheet_after_move(selected: u32, from: u32, to: u32) -> u32 {
    if selected == from {
        return to;
    }
    // Mirror `Model::move_sheet`: remove at `from`, then insert at `to`.
    let after_remove = if selected > from {
        selected - 1
    } else {
        selected
    };
    if after_remove >= to {
        after_remove + 1
    } else {
        after_remove
    }
}

// Each row once and in order, with the last state `rows` gives it.
fn last_state_per_row(rows: &[(i32, bool)]) -> Cow<'_, [(i32, bool)]> {
    if rows.windows(2).all(|w| w[0].0 < w[1].0) {
        return Cow::Borrowed(rows);
    }
    let mut latest_first: Vec<(i32, bool)> = rows.iter().rev().copied().collect();
    latest_first.sort_by_key(|(row, _)| *row);
    latest_first.dedup_by_key(|(row, _)| *row);
    Cow::Owned(latest_first)
}

impl<'a> Debug for UserModel<'a> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UserModel").finish()
    }
}

impl<'a> UserModel<'a> {
    /// Creates a user model from an existing model
    pub fn from_model(model: Model) -> UserModel {
        UserModel {
            model,
            history: History::default(),
            send_queue: Some(vec![]),
            pause_evaluation: false,
            evaluation_left_out: false,
            edit_group: None,
            pending_recalculation: PendingRecalculation::Workbook,
            spill_cells_put_back: Vec::new(),
        }
    }

    /// Creates a new UserModel.
    ///
    /// See also:
    /// * [Model::new_empty]
    pub fn new_empty(
        name: &'a str,
        locale_id: &'a str,
        timezone: &'a str,
        language_id: &'a str,
    ) -> Result<UserModel<'a>, String> {
        let model = Model::new_empty(name, locale_id, timezone, language_id)?;
        Ok(UserModel {
            model,
            history: History::default(),
            send_queue: Some(vec![]),
            pause_evaluation: false,
            evaluation_left_out: false,
            edit_group: None,
            pending_recalculation: PendingRecalculation::Workbook,
            spill_cells_put_back: Vec::new(),
        })
    }

    /// Creates a model from it's internal representation
    ///
    /// See also:
    /// * [Model::from_bytes]
    pub fn from_bytes(s: &[u8], language_id: &'a str) -> Result<UserModel<'a>, String> {
        let model = Model::from_bytes(s, language_id)?;
        Ok(UserModel {
            model,
            history: History::default(),
            send_queue: Some(vec![]),
            pause_evaluation: false,
            evaluation_left_out: false,
            edit_group: None,
            pending_recalculation: PendingRecalculation::Workbook,
            spill_cells_put_back: Vec::new(),
        })
    }

    /// Returns the internal representation of a model
    ///
    /// See also:
    ///  * [Model::to_bytes]
    pub fn to_bytes(&self) -> Vec<u8> {
        self.model.to_bytes()
    }

    /// Returns the internal representation of a model together with its undo and redo
    /// history, which [UserModel::to_bytes] leaves out.
    ///
    /// Fails while an edit group is open or evaluation is paused, as the model is then
    /// between two states.
    ///
    /// See also:
    /// * [UserModel::from_bytes_with_history]
    pub fn to_bytes_with_history(&self) -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        self.write_with_history(&mut |chunk| {
            bytes.extend_from_slice(chunk);
            Ok(())
        })?;
        Ok(bytes)
    }

    /// Hands the bytes of [UserModel::to_bytes_with_history] to `sink` in pieces, so a
    /// caller writing to a file never holds more than one encoded section at a time. The
    /// sections are each part of the workbook (shared strings, names, styles, the
    /// settings and so on, then the number of worksheets and every worksheet on its own),
    /// the undo history with the number of steps dropped before it and whether it may
    /// give back values of circular references or of the file, and the redo history.
    /// Each comes as an 8-byte little-endian length
    /// followed by its bytes.
    pub fn write_with_history(
        &self,
        sink: &mut dyn FnMut(&[u8]) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.edit_group.is_some() || self.pause_evaluation {
            return Err("the model is in the middle of an edit".to_string());
        }
        // Taken apart field by field, so a field added upstream fails to build here
        // instead of going missing from the dump.
        let Workbook {
            shared_strings,
            defined_names,
            worksheets,
            styles,
            name,
            settings,
            metadata,
            tables,
            views,
            theme,
        } = &self.model.workbook;
        let mut put = |section: Vec<u8>| -> Result<(), String> {
            sink(&(section.len() as u64).to_le_bytes())?;
            sink(&section)
        };
        put(bitcode::encode(shared_strings))?;
        put(bitcode::encode(defined_names))?;
        put(bitcode::encode(styles))?;
        put(bitcode::encode(name))?;
        put(bitcode::encode(settings))?;
        put(bitcode::encode(metadata))?;
        put(bitcode::encode(tables))?;
        put(bitcode::encode(views))?;
        put(bitcode::encode(theme))?;
        put(bitcode::encode(&(worksheets.len() as u64)))?;
        for worksheet in worksheets {
            put(bitcode::encode(worksheet))?;
        }
        // The history can hold values of circles and of the file that no cell does.
        let dropped = self.history.dropped() as u64;
        put(bitcode::encode(&(
            dropped,
            self.model.history_keeps_circles,
            self.model.keeps_file_values,
        )))?;
        put(bitcode::encode(&self.history.undo_stack))?;
        put(bitcode::encode(&self.history.redo_stack))
    }

    /// Creates a model from the bytes of [UserModel::to_bytes_with_history], with the
    /// same undo and redo history. The limit of [UserModel::limit_history] is not kept.
    pub fn from_bytes_with_history(
        s: &[u8],
        language_id: &'a str,
    ) -> Result<UserModel<'a>, String> {
        Self::from_reader_with_history(&mut &s[..], s.len() as u64, language_id)
    }

    /// Reads the sections of [UserModel::write_with_history] from `reader` one at a time,
    /// dropping each encoded section before reading the next. No section may be longer
    /// than `limit` bytes (the size of the dump is a good one), and the reader must end
    /// with the last section.
    pub fn from_reader_with_history(
        reader: &mut dyn std::io::Read,
        limit: u64,
        language_id: &'a str,
    ) -> Result<UserModel<'a>, String> {
        let shared_strings = read_section(reader, limit)?;
        let defined_names = read_section(reader, limit)?;
        let styles = read_section(reader, limit)?;
        let name = read_section(reader, limit)?;
        let settings = read_section(reader, limit)?;
        let metadata = read_section(reader, limit)?;
        let tables = read_section(reader, limit)?;
        let views = read_section(reader, limit)?;
        let theme = read_section(reader, limit)?;
        let count: u64 = read_section(reader, limit)?;
        // Every worksheet takes at least the 8 bytes of its length, so a count the dump cannot
        // hold is refused before anything is allocated for it.
        if count > limit / 8 {
            return Err(
                "Error parsing workbook: more worksheets than the dump can hold".to_string(),
            );
        }
        let mut worksheets = Vec::new();
        for _ in 0..count {
            worksheets.push(read_section(reader, limit)?);
        }
        let (dropped, keeps_circles, keeps_file_values): (u64, bool, bool) =
            read_section(reader, limit)?;
        // The depth of the steps is counted from it, so it has to leave room for them.
        let dropped = u32::try_from(dropped)
            .map_err(|_| "Error parsing workbook: too many steps dropped".to_string())?;
        let undo_stack: VecDeque<Step> = read_section(reader, limit)?;
        let redo_stack: Vec<Step> = read_section(reader, limit)?;
        // The filters a step would put back are checked as the sheets' own are.
        if !undo_stack
            .iter()
            .chain(&redo_stack)
            .flat_map(|step| &step.diffs)
            .all(Diff::filters_are_valid)
        {
            return Err(
                "Error parsing workbook: a step of the history holds an AutoFilter outside its sheet"
                    .to_string(),
            );
        }
        let mut extra = [0u8; 1];
        match reader.read(&mut extra) {
            Ok(0) => {}
            Ok(_) => return Err("Error parsing workbook: trailing bytes".to_string()),
            Err(e) => return Err(format!("Error reading workbook: {e}")),
        }
        let workbook = Workbook {
            shared_strings,
            defined_names,
            worksheets,
            styles,
            name,
            settings,
            metadata,
            tables,
            views,
            theme,
        };
        let mut model = Model::from_workbook_restored(workbook, language_id)?;
        model.keeps_circles = keeps_circles;
        model.history_keeps_circles = keeps_circles;
        // Undo may bring back a value of the file that no formula here keeps now.
        model.keeps_file_values |= keeps_file_values;
        Ok(UserModel {
            model,
            history: History::restored(undo_stack, redo_stack, dropped as usize),
            send_queue: Some(vec![]),
            pause_evaluation: false,
            evaluation_left_out: false,
            edit_group: None,
            pending_recalculation: PendingRecalculation::Workbook,
            spill_cells_put_back: Vec::new(),
        })
    }

    /// Returns the internal model
    pub fn get_model(&self) -> &Model<'_> {
        &self.model
    }

    /// See [Model::keep_apart_strings_with_fonts()].
    pub fn keep_apart_strings_with_fonts(&mut self, with_fonts: &BTreeSet<usize>) {
        self.model.keep_apart_strings_with_fonts(with_fonts);
    }

    /// Unknown function names whose cached values were kept when the workbook was opened,
    /// deduplicated, uppercase, and sorted.
    pub fn unknown_functions(&self) -> &[String] {
        self.model.unknown_functions()
    }

    /// See [Model::unparsed_formulas()].
    pub fn unparsed_formulas(&self) -> usize {
        self.model.unparsed_formulas()
    }

    /// See [Model::data_tables()].
    pub fn data_tables(&self) -> usize {
        self.model.data_tables()
    }

    /// See [Model::conditional_formatting_rules_left_out()].
    pub fn conditional_formatting_rules_left_out(&self) -> usize {
        self.model.conditional_formatting_rules_left_out()
    }

    /// See [Model::limit_conditional_formatting()].
    pub fn limit_conditional_formatting(&mut self, bytes: u64) {
        self.model.limit_conditional_formatting(bytes);
    }

    /// Extends `value`, as typed at `source`, to `target`: a formula is shifted, anything else
    /// is returned as it is. Unlike [Model::extend_to()] it reads no cell, so nothing has to be
    /// written to `source` first.
    pub fn extend_copied_value(
        &mut self,
        value: &str,
        source: &CellReferenceIndex,
        target: &CellReferenceIndex,
    ) -> Result<String, String> {
        self.model.extend_copied_value(value, source, target)
    }

    /// Returns the workbook name
    pub fn get_name(&self) -> String {
        self.model.workbook.name.clone()
    }

    /// Sets the name of a workbook
    pub fn set_name(&mut self, name: &str) {
        let old_value = self.model.workbook.name.clone();
        if old_value == name {
            return;
        }
        self.push_diff_list(vec![Diff::SetWorkbookName {
            old_value,
            new_value: name.to_string(),
        }]);
        self.model.workbook.name = name.to_string();
    }

    /// Undoes last change if any, places the change in the redo list and evaluates the model if needed
    ///
    /// See also:
    /// * [UserModel::redo]
    pub fn undo(&mut self) -> Result<(), String> {
        let Some(step) = self.history.take_undo() else {
            return Ok(());
        };
        let undone = self.apply_undo_diff_list(&step.diffs);
        if undone.is_ok() {
            self.queue_diff_list(DiffType::Undo, &step.diffs);
        }
        // A step that failed part way moves over too, as it may have changed the model.
        self.history.redo_stack.push(step);
        self.history.keep_removed_formulas(undone?);
        Ok(())
    }

    /// Redoes the last undone change, places the change in the undo list and evaluates the model if needed
    ///
    /// See also:
    /// * [UserModel::redo]
    pub fn redo(&mut self) -> Result<(), String> {
        let Some(step) = self.history.take_redo() else {
            return Ok(());
        };
        let redone = self.apply_diff_list(&step.diffs);
        if redone.is_ok() {
            self.queue_diff_list(DiffType::Redo, &step.diffs);
        }
        self.history.undo_stack.push_back(step);
        redone
    }

    /// The indices of the sheets whose rows or columns the next [UserModel::undo] inserts
    /// or deletes, or `None` when that step also adds, removes or moves sheets and could
    /// change any of them. Nothing to undo moves nothing.
    pub fn sheets_moved_by_undo(&self) -> Option<Vec<u32>> {
        match self.history.undo_stack.back() {
            Some(step) => sheets_moved(&step.diffs),
            None => Some(Vec::new()),
        }
    }

    /// As [UserModel::sheets_moved_by_undo], for the next [UserModel::redo].
    pub fn sheets_moved_by_redo(&self) -> Option<Vec<u32>> {
        match self.history.redo_stack.last() {
            Some(step) => sheets_moved(&step.diffs),
            None => Some(Vec::new()),
        }
    }

    /// Returns true if the next [UserModel::undo] moves whole rows or columns to another
    /// place in their sheet. Unlike [UserModel::undo_cells] it lists no cell, so it takes no
    /// longer for a step of many cells.
    pub fn undo_moves_lines(&self) -> bool {
        self.history
            .undo_stack
            .back()
            .is_some_and(|step| moves_lines(&step.diffs))
    }

    /// As [UserModel::undo_moves_lines], for the next [UserModel::redo].
    pub fn redo_moves_lines(&self) -> bool {
        self.history
            .redo_stack
            .last()
            .is_some_and(|step| moves_lines(&step.diffs))
    }

    /// The rows and columns the next [UserModel::undo] inserts and deletes, in the order it
    /// does so, or `None` when the step moves some to another place in their sheet or also
    /// adds, removes or moves sheets.
    pub fn lines_moved_by_undo(&self) -> Option<Vec<MovedLines>> {
        let Some(step) = self.history.undo_stack.back() else {
            return Some(Vec::new());
        };
        let done = moved_lines(&step.diffs)?;
        let undone = done.into_iter().rev().map(|lines| MovedLines {
            inserted: !lines.inserted,
            ..lines
        });
        Some(undone.collect())
    }

    /// As [UserModel::lines_moved_by_undo], for the next [UserModel::redo].
    pub fn lines_moved_by_redo(&self) -> Option<Vec<MovedLines>> {
        match self.history.redo_stack.last() {
            Some(step) => moved_lines(&step.diffs),
            None => Some(Vec::new()),
        }
    }

    /// Returns true if there are items to be undone
    pub fn can_undo(&self) -> bool {
        !self.history.undo_stack.is_empty()
    }

    /// Returns true if there are items to be redone
    pub fn can_redo(&self) -> bool {
        !self.history.redo_stack.is_empty()
    }

    /// Forgets the steps [UserModel::redo] could take, for a change kept outside the history
    pub fn clear_redo(&mut self) {
        self.history.clear_redo();
    }

    /// Limits the bytes the undo and redo steps hold together: when an edit passes it, the
    /// oldest steps are dropped whole; an undo or a redo drops none. The step the next [UserModel::undo] takes is kept
    /// however large it is. The steps an edit drops stay in memory until the next one, for
    /// [UserModel::restore_dropped_steps]. A new model has no limit.
    pub fn limit_history(&mut self, bytes: usize) {
        self.history.set_limit(bytes);
    }

    /// As [UserModel::limit_history], but drops nothing until the next edit. For a model read
    /// with its history, which an undo may have left past the limit.
    pub fn limit_next_edits(&mut self, bytes: usize) {
        self.history.limit_next_edits(bytes);
    }

    /// Returns the limit of [UserModel::limit_history]
    pub fn history_limit(&self) -> usize {
        self.history.limit()
    }

    /// Gives back the steps the last edit dropped. For an edit that is taken back, after its
    /// [UserModel::undo] and [UserModel::clear_redo], so the history is as it was before it.
    pub fn restore_dropped_steps(&mut self) {
        self.history.restore_evicted();
    }

    /// Frees the steps the last edit dropped, once nothing can take that edit back. For the
    /// start of an edit, which would otherwise hold them next to its own step until it ends.
    pub fn free_dropped_steps(&mut self) {
        self.history.free_evicted();
    }

    /// Sets the bytes the caller keeps outside the history for the step the next
    /// [UserModel::undo] takes, which [UserModel::limit_history] counts as the step's own
    pub fn weigh_undo_step(&mut self, bytes: usize) {
        self.history.weigh_undo(bytes);
    }

    /// As [UserModel::weigh_undo_step], for the next [UserModel::redo]
    pub fn weigh_redo_step(&mut self, bytes: usize) {
        self.history.weigh_redo(bytes);
    }

    /// Returns the bytes the undo and redo steps hold together, as
    /// [UserModel::limit_history] counts them
    pub fn history_bytes(&self) -> usize {
        self.history.bytes()
    }

    /// Returns how many steps deep the model is: those [UserModel::undo] can take and, below
    /// them, those [UserModel::limit_history] dropped. It names the same step before and
    /// after others are dropped, so changes kept outside the history stay in their place.
    pub fn undo_depth(&self) -> usize {
        self.history.dropped() + self.history.undo_stack.len()
    }

    /// Whether some step that is not undone may have changed what a cell holds or gives. Those
    /// that [UserModel::limit_history] dropped count as such.
    pub fn has_cell_edits(&self) -> bool {
        let mut steps = self.history.undo_stack.iter();
        self.history.dropped() > 0 || steps.any(|step| changes_cells(&step.diffs))
    }

    /// Returns how many steps [UserModel::limit_history] dropped, the [UserModel::undo_depth]
    /// that undo stops at
    pub fn dropped_steps(&self) -> usize {
        self.history.dropped()
    }

    /// Returns how many of the [UserModel::dropped_steps] nothing can give back any more
    pub fn forgotten_steps(&self) -> usize {
        self.history.forgotten()
    }

    /// Returns the cells the next [UserModel::undo] can change, or `None` when it adds,
    /// removes, renames or reorders sheets or changes something every sheet depends on.
    ///
    /// See also:
    /// * [UserModel::redo_cells]
    pub fn undo_cells(&self) -> Option<StepCells> {
        match self.history.undo_stack.back() {
            Some(step) => step_cells(&step.diffs),
            None => Some(StepCells::default()),
        }
    }

    /// Returns the cells the next [UserModel::redo] can change, or `None` when it adds,
    /// removes, renames or reorders sheets or changes something every sheet depends on.
    ///
    /// See also:
    /// * [UserModel::undo_cells]
    pub fn redo_cells(&self) -> Option<StepCells> {
        match self.history.redo_stack.last() {
            Some(step) => step_cells(&step.diffs),
            None => Some(StepCells::default()),
        }
    }

    /// Starts joining the edits that follow into one undo step, evaluating once when the
    /// group ends.
    ///
    /// See also:
    /// * [UserModel::end_edit_group]
    pub fn begin_edit_group(&mut self) -> Result<(), String> {
        if self.edit_group.is_some() {
            return Err("An edit group is already open".to_string());
        }
        self.history.free_evicted();
        self.edit_group = Some(EditGroup {
            diffs: Vec::new(),
            was_paused: self.pause_evaluation,
            evaluated: false,
            keep_if_empty: false,
            pending_at_begin: self.pending_recalculation.clone(),
        });
        self.pause_evaluation = true;
        Ok(())
    }

    /// Records an undo step with no cell changes, for state a caller keeps beside the model.
    /// Inside an edit group, marks the group so ending it still records a step when no cell
    /// diff was added. Clears the redo list outside a group and evaluates nothing.
    pub fn push_empty_step(&mut self) {
        if let Some(group) = &mut self.edit_group {
            group.keep_if_empty = true;
            return;
        }
        self.queue_diff_list(DiffType::Redo, &Vec::new());
        self.history.push(Vec::new());
    }

    /// Ends the group started by [UserModel::begin_edit_group]. What was edited before an
    /// error is kept, as one undo step. A group evaluated with [UserModel::evaluate] after
    /// its last edit is not evaluated again.
    pub fn end_edit_group(&mut self) -> Result<(), String> {
        let Some(group) = self.edit_group.take() else {
            return Err("No edit group is open".to_string());
        };
        self.pause_evaluation = group.was_paused;
        let has_diffs = !group.diffs.is_empty();
        if has_diffs || group.keep_if_empty {
            self.queue_diff_list(DiffType::Redo, &group.diffs);
            self.history.push(group.diffs);
        }
        if (has_diffs || !self.pending_recalculation.is_nothing())
            && !(group.evaluated && self.pending_recalculation.is_nothing())
        {
            self.evaluate_if_not_paused();
        }
        Ok(())
    }

    /// Ends the group started by [UserModel::begin_edit_group] by taking back what was edited
    /// in it. Nothing is recorded, so the undo and redo lists are left as they were.
    pub fn abandon_edit_group(&mut self) -> Result<(), String> {
        let Some(group) = self.edit_group.take() else {
            return Err("No edit group is open".to_string());
        };
        self.pause_evaluation = true;
        let undone = self.apply_undo_diff_list(&group.diffs).map(|_| ());
        self.pause_evaluation = group.was_paused;
        // Nothing was evaluated and no cell changed, so every result, those of the rules
        // included, is still the one for the restored model. An undo that failed restored only
        // part of it.
        if undone.is_ok() && !group.evaluated && self.pending_recalculation.changes_no_cell() {
            self.pending_recalculation = group.pending_at_begin;
            if self.pending_recalculation.is_nothing() {
                self.evaluation_left_out = false;
                return undone;
            }
        }
        self.evaluate_if_not_paused();
        undone
    }

    /// Pauses automatic evaluation.
    ///
    /// See also:
    /// * [UserModel::evaluate]
    /// * [UserModel::resume_evaluation]
    pub fn pause_evaluation(&mut self) {
        self.pause_evaluation = true;
    }

    /// Returns true if automatic evaluation is paused, by [UserModel::pause_evaluation] or
    /// an open edit group.
    pub fn is_evaluation_paused(&self) -> bool {
        self.pause_evaluation
    }

    /// Resumes automatic evaluation.
    ///
    /// See also:
    /// * [UserModel::evaluate]
    /// * [UserModel::pause_evaluation]
    pub fn resume_evaluation(&mut self) {
        self.pause_evaluation = false;
    }

    /// Forces an evaluation of the model. Only the formulas that the changes since the
    /// last evaluation can affect are recalculated, with the same results as evaluating
    /// the whole workbook.
    ///
    /// See also:
    /// * [UserModel::pause_evaluation]
    pub fn evaluate(&mut self) {
        self.evaluation_left_out = false;
        if let Some(group) = &mut self.edit_group {
            group.evaluated = true;
        }
        self.evaluate_pending();
        let put_back = std::mem::take(&mut self.spill_cells_put_back);
        let left = self.remove_spill_cells_without_anchor(&put_back, |anchor, (down, across)| {
            matches!(anchor, Cell::ArrayFormula(array) if across < array.r.0 && down < array.r.1)
        });
        if !left.is_empty() {
            self.pending_recalculation.add_cells(left);
            self.evaluate_pending();
        }
    }

    /// Evaluates the model if an edit would have, had evaluation not been paused, so a caller
    /// can join several changes in one evaluation and none when they need none. Returns whether
    /// it did.
    ///
    /// See also:
    /// * [UserModel::pause_evaluation]
    /// * [UserModel::evaluate]
    pub fn evaluate_if_left_out(&mut self) -> bool {
        let left_out = self.evaluation_left_out;
        if left_out {
            self.evaluate();
        }
        left_out
    }

    fn evaluate_pending(&mut self) {
        let pending = std::mem::replace(
            &mut self.pending_recalculation,
            PendingRecalculation::nothing(),
        );
        self.model.cf_room.set_history(self.history.bytes() as u64);
        self.model.with_room_for_lambdas(|model| match &pending {
            PendingRecalculation::Workbook => model.evaluate_indexed(),
            PendingRecalculation::Cells(edits) => model.evaluate_incremental(edits),
            PendingRecalculation::CellsAndRules(edits) => {
                model.evaluate_incremental_with_every_rule(edits);
            }
        });
    }

    /// Evaluates the whole workbook, refusing it as [Model::evaluate_opened] does.
    pub fn evaluate_opened(&mut self) -> Result<(), String> {
        self.pending_recalculation = PendingRecalculation::nothing();
        self.evaluation_left_out = false;
        self.model.evaluate_opened()
    }

    /// Returns the list of pending diffs and removes them from the queue
    ///
    /// This is used together with [apply_external_diffs](UserModel::apply_external_diffs) to keep two remote models
    /// in sync.
    ///
    /// See also:
    /// * [UserModel::apply_external_diffs]
    pub fn flush_send_queue(&mut self) -> Vec<u8> {
        let queue = self
            .send_queue
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default();
        // This can never fail :O:
        bitcode::encode(&queue)
    }

    /// Stops queueing changes for [flush_send_queue](UserModel::flush_send_queue) and drops
    /// those not flushed yet. For a model no other model is kept in sync with: each change
    /// is then held once, in the undo history, instead of also in the queue.
    ///
    /// See also:
    /// * [UserModel::flush_send_queue]
    pub fn disable_send_queue(&mut self) {
        self.send_queue = None;
    }

    /// This are external diffs that need to be applied to the model
    ///
    /// This is used together with [flush_send_queue](UserModel::flush_send_queue) to keep two remote models in sync
    ///
    /// See also:
    /// * [UserModel::flush_send_queue]
    pub fn apply_external_diffs(&mut self, diff_list_str: &[u8]) -> Result<(), String> {
        if let Ok(queue_diffs_list) = bitcode::decode::<Vec<QueueDiffs>>(diff_list_str) {
            for queue_diff in queue_diffs_list {
                if matches!(queue_diff.r#type, DiffType::Redo) {
                    self.apply_diff_list(&queue_diff.list)?;
                } else {
                    self.apply_undo_diff_list(&queue_diff.list)?;
                }
            }
        } else {
            return Err("Error parsing diff list".to_string());
        }
        Ok(())
    }

    /// Set the input in a cell
    ///
    /// See also:
    /// * [Model::set_user_input]
    pub fn set_user_input(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        value: &str,
    ) -> Result<(), String> {
        if !is_valid_column_number(column) {
            return Err("Invalid column".to_string());
        }
        if !is_valid_row(row) {
            return Err("Invalid row".to_string());
        }
        let old_value = self
            .model
            .workbook
            .worksheet(sheet)?
            .cell(row, column)
            .cloned();
        // If it is a spill cell we save it as an empty cell with its style, because the value of a spill cell is determined by the anchor cell
        let old_value = match old_value {
            Some(cell @ Cell::SpillCell { .. }) => Some(Cell::EmptyCell {
                s: cell.get_style(),
            }),
            old_value => old_value,
        };
        let mut diff_list = self.cached_array_restores(&Area {
            sheet,
            row,
            column,
            width: 1,
            height: 1,
        })?;
        self.model
            .set_user_input(sheet, row, column, value.to_string())?;

        diff_list.push(Diff::SetCellValue {
            sheet,
            row,
            column,
            new_value: value.to_string(),
            old_value: Box::new(old_value),
        });
        let style = self.model.get_style_for_cell(sheet, row, column)?;

        let row_height = self.model.get_row_height(sheet, row)?;
        let cell_height = entered_height(value, style.font.sz);
        // Entered text is a fit, not a height set by hand: a row with its own height keeps it.
        let keeps_its_height = self
            .model
            .workbook
            .worksheet(sheet)?
            .row_entry(row)
            .is_some_and(|entry| entry.custom_height || entry.hidden);
        if cell_height > row_height && !keeps_its_height {
            let changes = self
                .model
                .workbook
                .worksheet(sheet)?
                .plan_row_heights(&[(row, cell_height)], false);
            if !changes.is_empty() {
                self.model
                    .workbook
                    .worksheet_mut(sheet)?
                    .apply_row_changes(&changes, false);
                diff_list.push(Diff::SetRowEntries { sheet, changes });
            }
        }

        self.push_diff_list(diff_list);
        self.evaluate_if_not_paused();
        Ok(())
    }

    /// Returns the content of a cell
    ///
    /// See also:
    /// * [Model::get_localized_cell_content]
    #[inline]
    pub fn get_cell_content(&self, sheet: u32, row: i32, column: i32) -> Result<String, String> {
        self.model.get_localized_cell_content(sheet, row, column)
    }

    /// Returns completion information for a formula being edited in a cell.
    ///
    /// `formula` is the raw cell input (it may start with `=`) and `cursor` is a
    /// char offset into it.
    ///
    /// See also:
    /// * [Model::formula_completion]
    #[inline]
    pub fn formula_completion(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        formula: &str,
        cursor: usize,
    ) -> Result<CompletionContext, String> {
        self.model
            .formula_completion(sheet, row, column, formula, cursor)
    }

    /// Cycles the references touched by the cursor through the four
    /// absolute/relative states, Excel F4 style: A1 -> $A$1 -> A$1 -> $A1 -> A1.
    /// Returns the new text together with the new cursor start and end.
    ///
    /// See also:
    /// * [Model::cycle_reference]
    #[inline]
    pub fn cycle_reference(
        &self,
        value: &str,
        start: usize,
        end: usize,
    ) -> Result<(String, i32, i32), String> {
        self.model.cycle_reference(value, start, end)
    }

    /// Returns the formatted value of a cell
    ///
    /// See also:
    /// * [Model::get_formatted_cell_value]
    #[inline]
    pub fn get_formatted_cell_value(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Result<String, String> {
        self.model.get_formatted_cell_value(sheet, row, column)
    }

    /// Returns the type of the cell
    ///
    /// See also
    /// * [Model::get_cell_type]
    pub fn get_cell_type(&self, sheet: u32, row: i32, column: i32) -> Result<CellType, String> {
        self.model.get_cell_type(sheet, row, column)
    }

    /// Adds new sheet
    ///
    /// See also:
    /// * [Model::new_sheet]
    pub fn new_sheet(&mut self) -> Result<(), String> {
        let mut diff_list = self.release_circles_sheets_reach(None);
        let (name, index) = self.model.new_sheet();
        diff_list.push(Diff::NewSheet {
            index,
            name,
            formulas: Vec::new(),
        });
        self.set_selected_sheet(index)?;
        self.push_diff_list(diff_list);
        Ok(())
    }

    /// Duplicates a sheet by index, placing the copy right after it and
    /// selecting it.
    ///
    /// See also:
    /// * [Model::duplicate_sheet]
    pub fn duplicate_sheet(&mut self, sheet: u32) -> Result<(), String> {
        let released = self.release_circles_sheets_reach(None);
        let (_name, new_index) =
            self.or_keep(&released, |book| book.model.duplicate_sheet(sheet))?;
        self.set_selected_sheet(new_index)?;
        let mut diff_list = released;
        diff_list.push(Diff::DuplicateSheet {
            source_index: sheet,
            new_index,
            formulas: Vec::new(),
        });
        self.push_diff_list(diff_list);
        Ok(())
    }

    /// Deletes sheet by index
    ///
    /// See also:
    /// * [Model::delete_sheet]
    pub fn delete_sheet(&mut self, sheet: u32) -> Result<(), String> {
        let worksheet = self.model.workbook.worksheet(sheet)?;
        // Formulas naming a table of the sheet read #REF! once it is gone, and a row or
        // column edit then writes them so; undo gives them back as they were.
        let tables = self.model.parser_tables();
        let restored = self.formulas_naming_tables(
            &|name| {
                tables
                    .get(name)
                    .is_some_and(|table| table.sheet_name == worksheet.name)
            },
            None,
        );
        let names = self.model.names_of_sheet(worksheet.sheet_id);

        let sheet_count = self.model.workbook.worksheets.len() as u32;
        // If we are deleting the last sheet we need to change the selected sheet
        if sheet == sheet_count - 1 && sheet_count > 1 {
            if let Some(view) = self.model.workbook.views.get_mut(&self.model.view_id) {
                view.sheet = sheet_count - 2;
            };
        }

        let mut diff_list = self.release_circles_sheets_reach(Some(sheet));
        let (deleted, losses) = self.or_keep(&diff_list, |book| {
            book.model.delete_sheet_and_references(sheet)
        })?;
        let released = self.release_values_of_taken_sheet(&losses)?;
        diff_list.extend(restored);
        diff_list.push(Diff::DeleteSheet {
            sheet,
            old_data: Box::new(deleted),
            names,
            losses: Box::new(losses),
        });
        self.push_with_released(diff_list, released);
        Ok(())
    }

    /// Renames a sheet by index
    ///
    /// See also:
    /// * [Model::rename_sheet_by_index]
    pub fn rename_sheet(&mut self, sheet: u32, new_name: &str) -> Result<(), String> {
        let old_value = self.model.workbook.worksheet(sheet)?.name.clone();
        if old_value == new_name {
            return Ok(());
        }
        let mut diff_list = self.release_circles_sheets_reach(None);
        let losses = self.or_keep(&diff_list, |book| {
            book.model.rename_sheet_and_references(sheet, new_name)
        })?;
        diff_list.push(Diff::RenameSheet {
            index: sheet,
            old_value,
            new_value: new_name.to_string(),
            losses: Box::new(losses),
        });
        self.push_diff_list(diff_list);
        Ok(())
    }

    /// Gives columns of a table new names, which the formulas and the defined names that read
    /// them follow. The cells of the header are the caller's, as are the tables of the workbook:
    /// only those of the parser change (see [UserModel::set_parser_tables]).
    pub fn rename_table_columns(&mut self, renames: &ColumnRenames) {
        let mut diff_list = self.release_circles_sheets_reach(None);
        let losses = self.model.rename_table_columns(renames);
        diff_list.push(Diff::RenameTableColumns {
            renames: Box::new(renames.clone()),
            losses: Box::new(losses),
        });
        self.push_diff_list(diff_list);
        self.evaluate_if_not_paused();
    }

    /// Moves the worksheet at `sheet_index` to `new_index` within the workbook,
    /// shifting the other sheets to accommodate. The moved worksheet ends up at
    /// exactly `new_index`.
    ///
    /// The reorder is undoable/redoable, and the new order is preserved when the
    /// workbook is saved. Cross-sheet formula references stay valid across the
    /// move (sheet order is a position, not an identity — references key off the
    /// sheet name/id), but for those over several sheets, which leave out an end that
    /// goes past the other. The selection follows the same sheet across the move.
    ///
    /// Moving a sheet to its current position is a no-op (no history entry). Fails
    /// if either index is out of range.
    ///
    /// See also:
    /// * [Model::move_sheet]
    pub fn move_sheet(&mut self, sheet_index: u32, new_index: u32) -> Result<(), String> {
        let sheet_count = self.model.workbook.worksheets.len() as u32;
        if sheet_index >= sheet_count {
            return Err(format!("Invalid sheet index {sheet_index}"));
        }
        if new_index >= sheet_count {
            return Err(format!("Invalid target index {new_index}"));
        }
        if sheet_index == new_index {
            return Ok(());
        }
        let selected = self.get_selected_sheet();
        let mut diff_list = self.release_circles_sheets_reach(None);
        let losses = self.or_keep(&diff_list, |book| {
            book.model.move_sheet_and_references(sheet_index, new_index)
        })?;
        self.set_selected_sheet(selected_sheet_after_move(selected, sheet_index, new_index))?;
        let released = self.release_values_of_taken_sheet(&losses)?;
        diff_list.push(Diff::MoveSheet {
            sheet_index,
            new_index,
            losses: Box::new(losses),
        });
        self.push_with_released(diff_list, released);
        Ok(())
    }

    fn push_with_released(&mut self, mut diff_list: DiffList, released: Vec<Diff>) {
        let needs_evaluation = !released.is_empty();
        diff_list.extend(released);
        self.push_diff_list(diff_list);
        if needs_evaluation {
            self.evaluate_if_not_paused();
        }
    }

    /// Hides sheet by index
    ///
    /// See also:
    /// * [Model::set_sheet_state]
    /// * [UserModel::unhide_sheet]
    pub fn hide_sheet(&mut self, sheet: u32) -> Result<(), String> {
        let sheet_count = self.model.workbook.worksheets.len() as u32;
        for index in 1..sheet_count {
            let sheet_index = (sheet + index) % sheet_count;
            if self.model.workbook.worksheet(sheet_index)?.state == SheetState::Visible {
                if let Some(view) = self.model.workbook.views.get_mut(&self.model.view_id) {
                    view.sheet = sheet_index;
                };
                break;
            }
        }
        let old_value = self.model.workbook.worksheet(sheet)?.state.clone();
        self.push_diff_list(vec![Diff::SetSheetState {
            index: sheet,
            new_value: SheetState::Hidden,
            old_value,
        }]);
        self.model.set_sheet_state(sheet, SheetState::Hidden)?;
        Ok(())
    }

    /// Un hides sheet by index
    ///
    /// See also:
    /// * [Model::set_sheet_state]
    /// * [UserModel::hide_sheet]
    pub fn unhide_sheet(&mut self, sheet: u32) -> Result<(), String> {
        let old_value = self.model.workbook.worksheet(sheet)?.state.clone();
        self.push_diff_list(vec![Diff::SetSheetState {
            index: sheet,
            new_value: SheetState::Visible,
            old_value,
        }]);
        self.model.set_sheet_state(sheet, SheetState::Visible)?;
        Ok(())
    }

    /// Sets sheet color
    ///
    /// Note: an empty string will remove the color
    ///
    /// See also
    /// * [Model::set_sheet_color]
    /// * [UserModel::get_worksheets_properties]
    pub fn set_sheet_color(&mut self, sheet: u32, color: &Color) -> Result<(), String> {
        let old_value = self.model.workbook.worksheet(sheet)?.color.clone();
        self.model.set_sheet_color(sheet, color)?;
        self.push_diff_list(vec![Diff::SetSheetColor {
            index: sheet,
            old_value,
            new_value: color.clone(),
        }]);
        Ok(())
    }

    // The step that gives back, on undo, every formula and name holding a structured reference
    // as it is now, before a row or column edit rewrites some of them as ranges.
    fn structured_formulas(&self) -> Result<Option<Diff>, String> {
        Ok(self.formulas_naming_tables(&|_| true, self.model.table_moves.clone()))
    }

    // As `structured_formulas`, for the formulas naming a table `names` accepts. Redo hands
    // `table_moves` to the edit the step precedes.
    fn formulas_naming_tables(
        &self,
        names: &dyn Fn(&str) -> bool,
        table_moves: Option<TableMoves>,
    ) -> Option<Diff> {
        if self.model.workbook.tables.is_empty() {
            return None;
        }
        let kept_names = self.model.names_of_tables(names);
        let mut formulas = Vec::new();
        for (index, worksheet) in self.model.workbook.worksheets.iter().enumerate() {
            let structured: Vec<bool> = self.model.parsed_formulas[index]
                .iter()
                .map(|(node, _)| names_table(node, names))
                .collect();
            if !structured.contains(&true) {
                continue;
            }
            let sheet = index as u32;
            for (row, column, cell) in worksheet.sheet_data.iter() {
                let holds_one = cell
                    .get_formula()
                    .and_then(|f| structured.get(f as usize))
                    .is_some_and(|holds| *holds);
                if !holds_one {
                    continue;
                }
                let stored = cell
                    .get_formula()
                    .and_then(|f| worksheet.shared_formulas.get(f as usize));
                if let Some(formula) = stored {
                    formulas.push(KeptFormula {
                        sheet,
                        row,
                        column,
                        formula: formula.clone(),
                    });
                }
            }
        }
        // Redo needs the columns of the tables also when only a defined name reads them.
        let renames_columns = table_moves
            .as_ref()
            .is_some_and(|moves| !moves.columns.is_empty());
        let is_needed = renames_columns || !formulas.is_empty() || !kept_names.is_empty();
        is_needed.then_some(Diff::RestoreFormulas {
            formulas,
            names: kept_names,
            table_moves,
        })
    }

    // Writes each kept formula back into its cell, which keeps its style and kind. It is
    // stored as it was, not read again: a table the edit dropped may only come back to the
    // parser once the whole step is undone.
    pub(crate) fn restore_formulas(&mut self, formulas: &[KeptFormula]) -> Result<(), String> {
        for kept in formulas {
            let index = self
                .model
                .store_internal_formula(kept.sheet, &kept.formula)?;
            if let Some(cell) = self
                .model
                .workbook
                .worksheet_mut(kept.sheet)?
                .cell_mut(kept.row, kept.column)
            {
                cell.set_formula(index);
            }
        }
        Ok(())
    }

    // Does the edit and starts its step with what undoing it alone would not give back.
    // `structured` goes first, so that undo reaches it last.
    fn edit_lines(
        &mut self,
        edit: &LineEdit,
        structured: Option<Diff>,
    ) -> Result<DiffList, String> {
        self.edit_lines_with_formats(edit, &[], structured)
    }

    // As `edit_lines`, for new rows that take the format of the row below in `from_below`.
    fn edit_lines_with_formats(
        &mut self,
        edit: &LineEdit,
        from_below: &[(i32, i32)],
        structured: Option<Diff>,
    ) -> Result<DiffList, String> {
        let mut diff_list = self.release_circles(self.model.circular_values_lines_reach(edit));
        let losses = self.or_keep(&diff_list, |book| {
            if edit.is_insert() {
                book.insert_lines(edit, from_below)
            } else {
                book.shift_lines(edit)
            }
        })?;
        let losses = (!losses.is_empty()).then(|| Diff::RestoreLineLosses {
            sheet: edit.sheet,
            losses: Box::new(losses),
        });
        diff_list.extend(structured.into_iter().chain(losses));
        Ok(diff_list)
    }

    // Leaves to the evaluation the values a file held for the cells of circles, where they are
    // now. An edit that moves cells or sheets does it first, so that undoing it does it last.
    fn release_circles(&mut self, cells: Vec<CellKey>) -> DiffList {
        let released: DiffList = self
            .model
            .release_circular_values(cells)
            .into_iter()
            .map(|((sheet, row, column), old, new)| Diff::SetCell {
                sheet,
                row,
                column,
                new_value: Box::new(new),
                old_value: Box::new(Some(old)),
            })
            .collect();
        self.pending_recalculation.add(&released);
        released
    }

    fn release_circles_sheets_reach(&mut self, deleted: Option<u32>) -> DiffList {
        self.release_circles(self.model.circular_values_sheets_reach(deleted))
    }

    // Does an edit that comes after `released`, which is taken back when it is refused.
    fn or_keep<T>(
        &mut self,
        released: &DiffList,
        edit: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        let done = edit(self);
        if done.is_err() && !released.is_empty() {
            self.apply_undo_diff_list(released)?;
        }
        done
    }

    // The values of circles that an edit already done changes. Undo gives them back with it.
    fn release_circles_reached_by(&mut self, diff_list: &[Diff]) -> DiffList {
        if !self.model.keeps_circles {
            return Vec::new();
        }
        let mut names = Vec::new();
        let mut areas = Vec::new();
        let mut reads_the_time_again = false;
        let mut changed = PendingRecalculation::nothing();
        for diff in diff_list {
            match diff {
                Diff::NewSheet { .. }
                | Diff::DuplicateSheet { .. }
                | Diff::DeleteSheet { .. }
                | Diff::RenameSheet { .. }
                | Diff::RenameTableColumns { .. }
                | Diff::MoveSheet { .. } => {
                    // What it changes was released before, and the index has the old places.
                    self.model.dependencies = None;
                }
                // What `release_circles` left, whose readers it left too.
                Diff::SetCell {
                    old_value,
                    new_value,
                    ..
                } if (**old_value).as_ref().is_some_and(|old| {
                    old.is_circular_value()
                        && old.get_formula() == new_value.get_formula()
                        && !new_value.is_cached_value()
                }) => {}
                Diff::SetArrayValue {
                    sheet,
                    row,
                    column,
                    width,
                    height,
                    ..
                } => areas.extend(CellArea::of(&Area {
                    sheet: *sheet,
                    row: *row,
                    column: *column,
                    width: *width,
                    height: *height,
                })),
                Diff::CreateDefinedName { name, .. } | Diff::DeleteDefinedName { name, .. } => {
                    names.push(name.to_lowercase());
                }
                Diff::UpdateDefinedName { name, new_name, .. } => {
                    names.extend([name.to_lowercase(), new_name.to_lowercase()]);
                }
                Diff::SetTimezone { .. } => reads_the_time_again = true,
                _ => changed.add(std::slice::from_ref(diff)),
            }
        }
        let reached = match changed {
            PendingRecalculation::Cells(mut edits)
            | PendingRecalculation::CellsAndRules(mut edits) => {
                edits.areas.extend(areas);
                if !names.is_empty() {
                    edits.cells.extend(self.model.cells_reading_names(&names));
                }
                if edits.has_no_cell()
                    && edits.sheets_with_rows_shown_or_hidden.is_empty()
                    && names.is_empty()
                    && !reads_the_time_again
                {
                    return Vec::new();
                }
                self.model.circular_values_reached(&edits)
            }
            // Too many cells to follow, or a locale, which every text turned into a number reads.
            PendingRecalculation::Workbook => self.model.circular_values(),
        };
        self.release_circles(reached)
    }

    // Does the edit, or does it again, and leaves pending what it asks to evaluate. What was
    // pending already moves with its cells.
    pub(super) fn shift_lines(&mut self, edit: &LineEdit) -> Result<LineLosses, String> {
        let EditedLines { losses, stale } = self.model.edit_lines(edit)?;
        self.pending_recalculation.lines_moved(edit, stale);
        Ok(losses)
    }

    // Unlike undoing a deletion, which is `shift_lines` alone, inserting lines gives them the
    // format of the line before them, or of the row below in the columns `from_below`.
    pub(super) fn insert_lines(
        &mut self,
        edit: &LineEdit,
        from_below: &[(i32, i32)],
    ) -> Result<LineLosses, String> {
        let formats = self.model.formats_to_inherit(edit, from_below)?;
        let losses = self.shift_lines(edit)?;
        self.model.inherit_formats(edit, formats)?;
        Ok(losses)
    }

    // What undo puts back for `cell`. A spill cell comes back from evaluating its anchor, so
    // only its style is kept; one of a cached array is never evaluated again and is kept whole.
    fn kept_for_undo(&self, sheet: u32, cell: &Cell) -> Result<Cell, String> {
        if let Cell::SpillCell(spill) = cell {
            if !self.model.is_cached_anchor(sheet, spill.a.0, spill.a.1)? {
                return Ok(Cell::EmptyCell { s: spill.s });
            }
        }
        Ok(cell.clone())
    }

    // Undo steps that put back the whole of each cached array an edit of `area` clears past
    // it, since no evaluation brings it back. They go before the edit's own steps, so that
    // the edit is undone first.
    pub(crate) fn cached_array_restores(&self, area: &Area) -> Result<Vec<Diff>, String> {
        let worksheet = self.model.workbook.worksheet(area.sheet)?;
        Ok(self
            .model
            .cached_arrays_reaching_out(area)?
            .into_iter()
            .map(|array| Diff::RangeClearContents {
                sheet: array.sheet,
                row: array.row,
                column: array.column,
                width: array.width,
                height: array.height,
                old_value: (array.row..array.row + array.height)
                    .map(|row| {
                        (array.column..array.column + array.width)
                            .map(|column| worksheet.cell(row, column).cloned())
                            .collect()
                    })
                    .collect(),
            })
            .collect())
    }

    /// Writes each cell as it is, in place of what (`row`, `column`) of `sheet` holds, with
    /// its formula given as written there, as one undo step. A spill cell has none. It is for a
    /// cell that keeps a cached value, which no input would give back, or is part of an array
    /// that does, moved or put back by the caller.
    pub fn set_kept_cells(
        &mut self,
        sheet: u32,
        cells: Vec<(i32, i32, Option<String>, Cell)>,
    ) -> Result<(), String> {
        // All of them before the first is written, as one that is refused leaves nothing behind.
        let cells = cells
            .into_iter()
            .map(|(row, column, formula, cell)| {
                self.model
                    .cell_with_formula(sheet, row, column, formula.as_deref(), cell)
                    .map(|cell| (row, column, cell))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let mut diff_list = Vec::with_capacity(cells.len());
        for (row, column, cell) in cells {
            let old_value = self
                .model
                .workbook
                .worksheet(sheet)?
                .cell(row, column)
                .cloned();
            let new_value = self
                .model
                .place_cached_cell(sheet, row, column, None, cell)?;
            diff_list.push(Diff::SetCell {
                sheet,
                row,
                column,
                new_value: Box::new(new_value),
                old_value: Box::new(old_value),
            });
        }
        self.push_diff_list(diff_list);
        self.evaluate_if_not_paused();
        Ok(())
    }

    /// Removes cells contents and style
    ///
    /// See also:
    /// * [Model::range_clear_all]
    pub fn range_clear_all(&mut self, range: &Area) -> Result<(), String> {
        let sheet = range.sheet;
        // TODO: full rows/columns
        let mut old_value = Vec::new();
        let mut old_style = Vec::new();

        for row in range.row..range.row + range.height {
            let mut data_row = Vec::new();
            let mut style_row = Vec::new();
            for column in range.column..range.column + range.width {
                let old_value = self
                    .model
                    .workbook
                    .worksheet(sheet)?
                    .cell(row, column)
                    .cloned();
                data_row.push(old_value);
                let old_style = self.model.get_style_for_cell(sheet, row, column)?;
                style_row.push(old_style);
            }
            old_value.push(data_row);
            old_style.push(style_row);
        }
        let mut diff_list = self.cached_array_restores(range)?;
        self.model.range_clear_all(range)?;
        diff_list.push(Diff::RangeClearAll {
            sheet,
            row: range.row,
            column: range.column,
            width: range.width,
            height: range.height,
            old_value,
            old_style,
        });

        self.push_diff_list(diff_list);
        self.evaluate_if_not_paused();
        Ok(())
    }

    /// Deletes the content in cells, but keeps the style
    ///
    /// See also:
    /// * [Model::range_clear_contents]
    pub fn range_clear_contents(&mut self, range: &Area) -> Result<(), String> {
        let sheet = range.sheet;
        // TODO: full rows/columns
        let mut old_value = Vec::new();
        for row in range.row..range.row + range.height {
            let mut data_row = Vec::new();
            for column in range.column..range.column + range.width {
                let old_value = self
                    .model
                    .workbook
                    .worksheet(sheet)?
                    .cell(row, column)
                    .cloned();
                data_row.push(old_value);
            }
            old_value.push(data_row);
        }
        let mut diff_list = self.cached_array_restores(range)?;
        self.model.range_clear_contents(range)?;
        diff_list.push(Diff::RangeClearContents {
            sheet,
            row: range.row,
            column: range.column,
            width: range.width,
            height: range.height,
            old_value,
        });
        self.push_diff_list(diff_list);
        self.evaluate_if_not_paused();
        Ok(())
    }

    /// Deletes the content in several areas of one sheet as a single undo step, keeping
    /// the style. Every array formula with a cell in an area must lie wholly inside
    /// `bounds`, so an array split across areas can still be cleared.
    ///
    /// See also:
    /// * [UserModel::range_clear_contents]
    pub fn range_clear_contents_of_areas(
        &mut self,
        bounds: &Area,
        areas: &[Area],
    ) -> Result<(), String> {
        for area in areas {
            let inside = area.sheet == bounds.sheet
                && area.row >= bounds.row
                && area.column >= bounds.column
                && area.row + area.height <= bounds.row + bounds.height
                && area.column + area.width <= bounds.column + bounds.width;
            if !inside {
                return Err("Every area must lie inside the bounds".to_string());
            }
            if !self.model.arrays_inside(area, &[bounds])? {
                return Err("Cannot clear the range because it contains array formulas".to_string());
            }
        }
        if areas.is_empty() {
            return Ok(());
        }
        // Every old value is read before anything is cleared: clearing a dynamic formula
        // also clears its spill, which may lie in a later area.
        let mut diff_list = Vec::with_capacity(areas.len());
        for area in areas {
            diff_list.extend(self.cached_array_restores(area)?);
        }
        for area in areas {
            let worksheet = self.model.workbook.worksheet(area.sheet)?;
            let old_value = (area.row..area.row + area.height)
                .map(|row| {
                    (area.column..area.column + area.width)
                        .map(|column| worksheet.cell(row, column).cloned())
                        .collect()
                })
                .collect();
            diff_list.push(Diff::RangeClearContents {
                sheet: area.sheet,
                row: area.row,
                column: area.column,
                width: area.width,
                height: area.height,
                old_value,
            });
        }
        for area in areas {
            self.model.clear_area_contents(area)?;
        }
        self.push_diff_list(diff_list);
        self.evaluate_if_not_paused();
        Ok(())
    }

    // The column's own style must be off already.
    fn clear_cell_formatting_in_column(
        &mut self,
        sheet: u32,
        column: i32,
        diff_list: &mut Vec<Diff>,
    ) -> Result<(), String> {
        let data_rows: Vec<i32> = self
            .model
            .workbook
            .worksheet(sheet)?
            .sheet_data
            .rows()
            .collect();
        let styled_rows = &self.model.workbook.worksheet(sheet)?.rows.clone();

        // Delete the formatting in all non empty cells
        for row in data_rows {
            if let Some(old_style) = self.model.get_cell_style_or_none(sheet, row, column)? {
                // We can always assume that style with style_index 0 exists and it is the default
                self.model
                    .workbook
                    .worksheet_mut(sheet)?
                    .set_cell_style(row, column, 0)?;
                diff_list.push(Diff::CellClearFormatting {
                    sheet,
                    row,
                    column,
                    old_style: Box::new(Some(old_style)),
                });
            } else {
                let old_style = self.model.get_style_for_cell(sheet, row, column)?;
                if old_style != Style::default() {
                    self.model
                        .workbook
                        .worksheet_mut(sheet)?
                        .set_cell_style(row, column, 0)?;
                    diff_list.push(Diff::CellClearFormatting {
                        sheet,
                        row,
                        column,
                        old_style: Box::new(None),
                    });
                }
            }
        }
        // Delete the formatting in all cells with a row style
        for row in styled_rows {
            if let Some(old_style) = self.model.get_cell_style_or_none(sheet, row.r, column)? {
                // We can always assume that style with style_index 0 exists and it is the default
                self.model
                    .workbook
                    .worksheet_mut(sheet)?
                    .set_cell_style(row.r, column, 0)?;
                diff_list.push(Diff::CellClearFormatting {
                    sheet,
                    row: row.r,
                    column,
                    old_style: Box::new(Some(old_style)),
                });
            } else {
                let old_style = self.model.get_style_for_cell(sheet, row.r, column)?;
                if old_style != Style::default() {
                    self.model
                        .workbook
                        .worksheet_mut(sheet)?
                        .set_cell_style(row.r, column, 0)?;
                    diff_list.push(Diff::CellClearFormatting {
                        sheet,
                        row: row.r,
                        column,
                        old_style: Box::new(None),
                    });
                }
            }
        }
        Ok(())
    }

    fn clear_row_formatting(
        &mut self,
        sheet: u32,
        row: i32,
        diff_list: &mut Vec<Diff>,
    ) -> Result<(), String> {
        let old_value = self
            .model
            .workbook
            .worksheet(sheet)?
            .row_entry(row)
            .cloned();
        self.model.delete_row_style(sheet, row)?;
        diff_list.push(Diff::DeleteRowStyle {
            sheet,
            row,
            old_value,
        });

        // Delete the formatting in all non empty cells
        let columns: Vec<i32> = self
            .model
            .workbook
            .worksheet(sheet)?
            .sheet_data
            .row_columns(row)
            .collect();
        for column in columns {
            if let Some(old_style) = self.model.get_cell_style_or_none(sheet, row, column)? {
                // We can always assume that style with style_index 0 exists and it is the default
                self.model
                    .workbook
                    .worksheet_mut(sheet)?
                    .set_cell_style(row, column, 0)?;
                diff_list.push(Diff::CellClearFormatting {
                    sheet,
                    row,
                    column,
                    old_style: Box::new(Some(old_style)),
                });
            } else {
                let old_style = self.model.get_style_for_cell(sheet, row, column)?;
                if old_style != Style::default() {
                    self.model
                        .workbook
                        .worksheet_mut(sheet)?
                        .set_cell_style(row, column, 0)?;
                    diff_list.push(Diff::CellClearFormatting {
                        sheet,
                        row,
                        column,
                        old_style: Box::new(None),
                    });
                }
            }
        }
        Ok(())
    }

    // The rows lose their styles as the columns do, so no cell has to be made to hide one.
    fn clear_sheet_formatting(&mut self, sheet: u32) -> Result<(), String> {
        let worksheet = self.model.workbook.worksheet(sheet)?;
        let styles = &self.model.workbook.styles;
        let styled_cells: Vec<(i32, i32, Style)> = worksheet
            .sheet_data
            .iter()
            .filter(|(_, _, cell)| cell.get_style() != 0)
            .map(|(row, column, cell)| {
                let style = styles.get_style(cell.get_style())?;
                Ok::<_, String>((row, column, style))
            })
            .collect::<Result<_, _>>()?;
        let styled_rows: Vec<i32> = worksheet.row_styles().into_keys().collect();
        let changes = worksheet.plan_row_styles_cleared(&styled_rows);

        let mut diff_list =
            vec![self.set_column_styles(sheet, 1, vec![None; LAST_COLUMN as usize])?];
        let worksheet = self.model.workbook.worksheet_mut(sheet)?;
        worksheet.apply_row_changes(&changes, false);
        diff_list.push(Diff::SetRowEntries { sheet, changes });
        for (row, column, old_style) in styled_cells {
            worksheet.set_cell_style(row, column, 0)?;
            diff_list.push(Diff::CellClearFormatting {
                sheet,
                row,
                column,
                old_style: Box::new(Some(old_style)),
            });
        }
        self.push_diff_list(diff_list);
        Ok(())
    }

    /// Removes cells styles and formatting, but keeps the content
    ///
    /// See also:
    /// * [UserModel::range_clear_all]
    /// * [UserModel::range_clear_contents]
    pub fn range_clear_formatting(&mut self, range: &Area) -> Result<(), String> {
        let sheet = range.sheet;
        let mut diff_list = Vec::new();
        if range.row == 1
            && range.height == LAST_ROW
            && range.column == 1
            && range.width == LAST_COLUMN
        {
            return self.clear_sheet_formatting(sheet);
        }
        if range.row == 1 && range.height == LAST_ROW {
            let styles = vec![None; range.width.max(0) as usize];
            diff_list.push(self.set_column_styles(sheet, range.column, styles)?);
            for column in range.column..range.column + range.width {
                self.clear_cell_formatting_in_column(sheet, column, &mut diff_list)?;
            }
            self.push_diff_list(diff_list);
            return Ok(());
        }
        if range.column == 1 && range.width == LAST_COLUMN {
            for row in range.row..range.row + range.height {
                self.clear_row_formatting(sheet, row, &mut diff_list)?;
            }
            self.push_diff_list(diff_list);
            return Ok(());
        }
        for row in range.row..range.row + range.height {
            for column in range.column..range.column + range.width {
                if let Some(old_style) = self.model.get_cell_style_or_none(sheet, row, column)? {
                    // We can always assume that style with style_index 0 exists and it is the default
                    self.model
                        .workbook
                        .worksheet_mut(sheet)?
                        .set_cell_style(row, column, 0)?;
                    diff_list.push(Diff::CellClearFormatting {
                        sheet,
                        row,
                        column,
                        old_style: Box::new(Some(old_style)),
                    });
                } else {
                    let old_style = self.model.get_style_for_cell(sheet, row, column)?;
                    if old_style != Style::default() {
                        self.model
                            .workbook
                            .worksheet_mut(sheet)?
                            .set_cell_style(row, column, 0)?;
                        diff_list.push(Diff::CellClearFormatting {
                            sheet,
                            row,
                            column,
                            old_style: Box::new(None),
                        });
                    }
                }
            }
        }
        self.push_diff_list(diff_list);
        Ok(())
    }

    /// Inserts `row_count` blank rows starting at `row` (both 0-based), in the format of the
    /// row above. [`Model::insert_rows`] leaves them without one.
    ///
    /// Parameters
    /// * `sheet` – worksheet index.
    /// * `row` – first row to insert.
    /// * `row_count` – number of rows (> 0).
    ///
    /// History: the method pushes `row_count` `Diff::InsertRow`
    /// items **all using the same `row` index**.  Replaying those diffs (undo / redo)
    /// is therefore immune to the row-shifts that happen after each individual
    /// insertion.
    ///
    /// See also [`Model::insert_rows`].
    pub fn insert_rows(&mut self, sheet: u32, row: i32, row_count: i32) -> Result<(), String> {
        let insert = RowInsert {
            first: row,
            count: row_count,
            from_below: Vec::new(),
        };
        self.insert_rows_with_formats(sheet, insert)
    }

    /// As [UserModel::insert_rows], for rows that take part of their format from the row
    /// below, as those under the header of a table do.
    pub fn insert_rows_with_formats(
        &mut self,
        sheet: u32,
        insert: RowInsert,
    ) -> Result<(), String> {
        let RowInsert {
            first: row,
            count: row_count,
            from_below,
        } = insert;
        let restored = self.structured_formulas()?;
        let edit = LineEdit::insert(sheet, Axis::Row, row, row_count);
        let mut diff_list = self.edit_lines_with_formats(&edit, &from_below, restored)?;
        diff_list.push(Diff::InsertRows {
            sheet,
            row,
            count: row_count,
            from_below,
        });
        let moved = LineMove::Insert {
            at: row,
            count: row_count,
        };
        self.move_auto_filter(
            sheet,
            &mut diff_list,
            |filter| filter.with_rows_moved(moved),
            |row| moved.index(row),
        )?;
        self.push_diff_list(diff_list);
        self.evaluate_if_not_paused();
        Ok(())
    }

    /// Refuses the inserts of `runs` of rows, apart from each other, that
    /// together would make too many formatted cells. For a caller that does them one by one,
    /// before the first.
    pub fn check_row_inserts(&self, sheet: u32, runs: &[RowInsert]) -> Result<(), String> {
        let runs = runs.iter().map(|run| {
            let edit = LineEdit::insert(sheet, Axis::Row, run.first, run.count);
            (edit, run.from_below.as_slice())
        });
        self.model.check_inherited_formats(Axis::Row, runs)
    }

    /// As [UserModel::check_row_inserts], for runs of columns `(first, count)`.
    pub fn check_column_inserts(&self, sheet: u32, runs: &[(i32, i32)]) -> Result<(), String> {
        let runs = runs.iter().map(|(first, count)| {
            let edit = LineEdit::insert(sheet, Axis::Column, *first, *count);
            (edit, [].as_slice())
        });
        self.model.check_inherited_formats(Axis::Column, runs)
    }

    /// Inserts `column_count` blank columns starting at `column` (0-based), in the format of
    /// the column on the left. [`Model::insert_columns`] leaves them without one.
    ///
    /// Parameters
    /// * `sheet` – worksheet index.
    /// * `column` – first column to insert.
    /// * `column_count` – number of columns (> 0).
    ///
    /// History: pushes one `Diff::InsertColumn`
    /// per inserted column, all with the same `column` value, preventing index
    /// drift when the diffs are reapplied.
    ///
    /// See also [`Model::insert_columns`].
    pub fn insert_columns(
        &mut self,
        sheet: u32,
        column: i32,
        column_count: i32,
    ) -> Result<(), String> {
        let width = DEFAULT_COLUMN_WIDTH / COLUMN_WIDTH_FACTOR;
        self.insert_columns_of_width(sheet, column, column_count, width)
    }

    /// As [UserModel::insert_columns], for a sheet whose columns without an entry are `width`
    /// wide, in the unit of [Col::width]. Columns that get an entry for their style get that
    /// width with it, as a file gives every entry one.
    pub fn insert_columns_of_width(
        &mut self,
        sheet: u32,
        column: i32,
        column_count: i32,
        width: f64,
    ) -> Result<(), String> {
        let restored = self.structured_formulas()?;
        let edit = LineEdit::insert(sheet, Axis::Column, column, column_count);
        let mut diff_list = self.edit_lines(&edit, restored)?;
        diff_list.push(Diff::InsertColumns {
            sheet,
            column,
            count: column_count,
        });
        let changed = self
            .model
            .inherit_column_entry(sheet, column, column_count, width)?;
        if let Some((old, new)) = changed {
            diff_list.push(Diff::SetColumnEntries { sheet, old, new });
        }
        self.move_auto_filter(
            sheet,
            &mut diff_list,
            |filter| {
                filter.with_columns_moved(LineMove::Insert {
                    at: column,
                    count: column_count,
                })
            },
            Some,
        )?;
        self.push_diff_list(diff_list);
        self.evaluate_if_not_paused();
        Ok(())
    }

    /// Deletes `row_count` rows starting at `row`.
    ///
    /// History: a `Diff::DeleteRow` is created for
    /// each row, ordered **bottom → top**.  Undo therefore recreates rows from
    /// top → bottom and redo removes them bottom → top, avoiding index drift.
    ///
    /// See also [`Model::delete_rows`].
    pub fn delete_rows(&mut self, sheet: u32, row: i32, row_count: i32) -> Result<(), String> {
        let worksheet = self.model.workbook.worksheet(sheet)?;
        let mut old_data = Vec::new();
        // Collect data for all rows to be deleted
        for r in row..row + row_count {
            let row_data = worksheet.row_entry(r).cloned();
            let data = worksheet
                .sheet_data
                .row_cells(r)
                .map(|(k, v)| -> Result<(i32, Cell), String> {
                    Ok((k, self.kept_for_undo(sheet, v)?))
                })
                .collect::<Result<_, String>>()?;
            old_data.push(RowData {
                row: row_data,
                stored: worksheet.sheet_data.has_row(r),
                data,
            });
        }

        let restored = self.structured_formulas()?;
        let edit = LineEdit::delete(sheet, Axis::Row, row, row_count);
        let mut diff_list = self.edit_lines(&edit, restored)?;
        diff_list.push(Diff::DeleteRows {
            sheet,
            row,
            count: row_count,
            old_data,
        });
        let moved = LineMove::Delete {
            at: row,
            count: row_count,
        };
        self.move_auto_filter(
            sheet,
            &mut diff_list,
            |filter| filter.with_rows_moved(moved),
            |row| moved.index(row),
        )?;
        self.release_values_of_lost_names(&mut diff_list)?;
        self.push_diff_list(diff_list);
        self.evaluate_if_not_paused();
        Ok(())
    }

    /// Deletes `column_count` columns starting at `column`.
    ///
    /// History: pushes one `Diff::DeleteColumn`
    /// per column, **right → left**, so replaying the list is always safe with
    /// respect to index shifts.
    ///
    /// See also [`Model::delete_columns`].
    pub fn delete_columns(
        &mut self,
        sheet: u32,
        column: i32,
        column_count: i32,
    ) -> Result<(), String> {
        let worksheet = self.model.workbook.worksheet(sheet)?;
        let mut old_data = Vec::new();
        // Collect data for all columns to be deleted
        for c in column..column + column_count {
            let mut column_data = None;
            for col in &worksheet.cols {
                if c >= col.min && c <= col.max {
                    column_data = Some(Col {
                        min: c,
                        max: c,
                        width: col.width,
                        custom_width: col.custom_width,
                        style: col.style,
                        hidden: col.hidden,
                    });
                    break;
                }
            }

            let mut data = HashMap::new();
            for row_idx in worksheet.sheet_data.rows() {
                if let Some(cell) = worksheet.sheet_data.get(row_idx, c) {
                    data.insert(row_idx, self.kept_for_undo(sheet, cell)?);
                }
            }

            old_data.push(ColumnData {
                column: column_data,
                data,
            });
        }

        let restored = self.structured_formulas()?;
        let edit = LineEdit::delete(sheet, Axis::Column, column, column_count);
        let mut diff_list = self.edit_lines(&edit, restored)?;
        diff_list.push(Diff::DeleteColumns {
            sheet,
            column,
            count: column_count,
            old_data,
        });
        self.move_auto_filter(
            sheet,
            &mut diff_list,
            |filter| {
                filter.with_columns_moved(LineMove::Delete {
                    at: column,
                    count: column_count,
                })
            },
            Some,
        )?;
        self.release_values_of_lost_names(&mut diff_list)?;
        self.push_diff_list(diff_list);
        self.evaluate_if_not_paused();
        Ok(())
    }

    /// Moves a column horizontally and adjusts formulas
    pub fn move_columns_action(
        &mut self,
        sheet: u32,
        column: i32,
        column_count: i32,
        delta: i32,
    ) -> Result<(), String> {
        if delta == 0 || column_count <= 0 {
            return Ok(());
        }
        // Adjust delta to skip hidden columns in the landing zone
        let mut new_delta = delta;
        let worksheet = self.model.workbook.worksheet(sheet)?;
        if delta > 0 {
            for col in column + column_count..=column + column_count + delta {
                if worksheet.is_column_hidden(col)? {
                    new_delta += 1;
                }
            }
        } else {
            for col in column + delta..column {
                if worksheet.is_column_hidden(col)? {
                    new_delta -= 1;
                }
            }
        }

        let restored = self.structured_formulas()?;
        let edit = LineEdit::block(sheet, Axis::Column, column, column_count, new_delta);
        let mut diff_list = self.edit_lines(&edit, restored)?;
        diff_list.push(Diff::MoveColumns {
            sheet,
            column,
            column_count,
            delta: new_delta,
        });
        self.push_diff_list(diff_list);
        self.evaluate_if_not_paused();
        Ok(())
    }

    /// Moves a group of rows vertically and adjusts formulas
    pub fn move_rows_action(
        &mut self,
        sheet: u32,
        row: i32,
        row_count: i32,
        delta: i32,
    ) -> Result<(), String> {
        if delta == 0 || row_count <= 0 {
            return Ok(());
        }
        let mut new_delta = delta;
        let worksheet = self.model.workbook.worksheet(sheet)?;
        if delta > 0 {
            for r in row + row_count..=row + row_count + delta {
                if worksheet.is_row_hidden(r)? {
                    new_delta += 1;
                }
            }
        } else {
            for r in row + delta..row {
                if worksheet.is_row_hidden(r)? {
                    new_delta -= 1;
                }
            }
        }

        let restored = self.structured_formulas()?;
        let edit = LineEdit::block(sheet, Axis::Row, row, row_count, new_delta);
        let mut diff_list = self.edit_lines(&edit, restored)?;
        diff_list.push(Diff::MoveRows {
            sheet,
            row,
            row_count,
            delta: new_delta,
        });
        self.push_diff_list(diff_list);
        self.evaluate_if_not_paused();
        Ok(())
    }

    /// Sets the width of a group of columns in a single diff list
    ///
    /// See also:
    /// * [Model::set_column_width]
    pub fn set_columns_width(
        &mut self,
        sheet: u32,
        column_start: i32,
        column_end: i32,
        width: f64,
    ) -> Result<(), String> {
        let mut diff_list = Vec::new();
        for column in column_start..=column_end {
            let old_value = self
                .model
                .workbook
                .worksheet(sheet)?
                .cols
                .iter()
                .find(|c| c.min <= column && column <= c.max)
                .cloned();
            diff_list.push(Diff::SetColumnWidth {
                sheet,
                column,
                new_value: width,
                old_value,
            });
            self.model.set_column_width(sheet, column, width)?;
        }
        self.push_diff_list(diff_list);
        Ok(())
    }

    /// Sets the hidden state of a range of columns in a single diff list
    ////
    /// See also:
    /// * [Model::set_column_hidden]
    pub fn set_columns_hidden(
        &mut self,
        sheet: u32,
        column_start: i32,
        column_end: i32,
        hidden: bool,
    ) -> Result<(), String> {
        let mut diff_list = Vec::new();
        for column in column_start..=column_end {
            let old_value = self
                .model
                .workbook
                .worksheet(sheet)?
                .is_column_hidden(column)?;
            diff_list.push(Diff::SetColumnHidden {
                sheet,
                column,
                new_value: hidden,
                old_value,
            });
            self.model.set_column_hidden(sheet, column, hidden)?;
        }
        // If we are hiding columns we might need to adjust the selected column
        if hidden {
            if let Some(view) = self.model.workbook.views.get_mut(&self.model.view_id) {
                if view.sheet == sheet {
                    // We select the next visible column
                    let mut column = column_end + 1;
                    while self
                        .model
                        .workbook
                        .worksheet(sheet)?
                        .is_column_hidden(column)?
                    {
                        column += 1;
                        if column > LAST_COLUMN {
                            break;
                        }
                    }
                    if column > LAST_COLUMN {
                        // We select the previous visible column
                        column = column_start - 1;
                        while self
                            .model
                            .workbook
                            .worksheet(sheet)?
                            .is_column_hidden(column)?
                        {
                            column -= 1;
                            if column <= 0 {
                                // We can't find a visible column
                                column = 1;
                                break;
                            }
                        }
                    }
                    self.set_selected_cell(1, column)?;
                    self.set_selected_range(1, column, LAST_ROW, column)?;
                }
            };
        }
        self.push_diff_list(diff_list);
        Ok(())
    }

    /// Sets the hidden state of a range of rows in a single diff list
    ///// See also:
    /// * [Model::set_row_hidden]
    pub fn set_rows_hidden(
        &mut self,
        sheet: u32,
        row_start: i32,
        row_end: i32,
        hidden: bool,
    ) -> Result<(), String> {
        let mut diff_list = Vec::new();
        for row in row_start..=row_end {
            let old_value = self.model.workbook.worksheet(sheet)?.is_row_hidden(row)?;
            diff_list.push(Diff::SetRowHidden {
                sheet,
                row,
                new_value: hidden,
                old_value,
            });
            self.model.set_row_hidden(sheet, row, hidden)?;
        }
        if !hidden {
            diff_list.extend(self.unfilter_rows(sheet, row_start, row_end)?);
        }
        // Select the next visible row if needed
        if hidden {
            if let Some(view) = self.model.workbook.views.get_mut(&self.model.view_id) {
                if view.sheet == sheet {
                    // We select the next visible row
                    let mut row = row_end + 1;
                    while self.model.workbook.worksheet(sheet)?.is_row_hidden(row)? {
                        row += 1;
                        if row > LAST_ROW {
                            break;
                        }
                    }
                    if row > LAST_ROW {
                        // We select the previous visible row
                        row = row_start - 1;
                        while self.model.workbook.worksheet(sheet)?.is_row_hidden(row)? {
                            row -= 1;
                            if row <= 0 {
                                // We can't find a visible row
                                row = 1;
                                break;
                            }
                        }
                    }
                    self.set_selected_cell(row, 1)?;
                    self.set_selected_range(row, 1, row, LAST_COLUMN)?;
                }
            };
        }
        self.push_diff_list(diff_list);
        // SUBTOTAL skips hidden rows, as Excel's does.
        self.evaluate_if_not_paused();
        Ok(())
    }

    /// Sets the height of a range of rows in a single diff list
    ///
    /// See also:
    /// * [Model::set_row_height]
    pub fn set_rows_height(
        &mut self,
        sheet: u32,
        row_start: i32,
        row_end: i32,
        height: f64,
    ) -> Result<(), String> {
        let mut diff_list = Vec::new();
        for row in row_start..=row_end {
            let old_value = self
                .model
                .workbook
                .worksheet(sheet)?
                .row_entry(row)
                .cloned();
            diff_list.push(Diff::SetRowHeight {
                sheet,
                row,
                new_value: height,
                old_value,
            });
            self.model.set_row_height(sheet, row, height)?;
        }
        self.push_diff_list(diff_list);
        Ok(())
    }

    /// Gets the height of a row
    ///
    /// See also:
    /// * [Model::get_row_height]
    #[inline]
    pub fn get_row_height(&self, sheet: u32, row: i32) -> Result<f64, String> {
        self.model.get_row_height(sheet, row)
    }

    /// Gets the width of a column
    ///
    /// See also:
    /// * [Model::get_column_width]
    #[inline]
    pub fn get_column_width(&self, sheet: u32, column: i32) -> Result<f64, String> {
        self.model.get_column_width(sheet, column)
    }

    /// Returns the number of frozen rows in the sheet
    ///
    /// See also:
    /// * [Model::get_frozen_rows_count()]
    #[inline]
    pub fn get_frozen_rows_count(&self, sheet: u32) -> Result<i32, String> {
        self.model.get_frozen_rows_count(sheet)
    }

    /// Returns the number of frozen columns in the sheet
    ///
    /// See also:
    /// * [Model::get_frozen_columns_count()]
    #[inline]
    pub fn get_frozen_columns_count(&self, sheet: u32) -> Result<i32, String> {
        self.model.get_frozen_columns_count(sheet)
    }

    /// Sets the number of frozen rows in sheet
    ///
    /// See also:
    /// * [Model::set_frozen_rows()]
    pub fn set_frozen_rows_count(&mut self, sheet: u32, frozen_rows: i32) -> Result<(), String> {
        let old_value = self.model.get_frozen_rows_count(sheet)?;
        self.push_diff_list(vec![Diff::SetFrozenRowsCount {
            sheet,
            new_value: frozen_rows,
            old_value,
        }]);
        self.model.set_frozen_rows(sheet, frozen_rows)
    }

    /// Sets the number of frozen columns in sheet
    ///
    /// See also:
    /// * [Model::set_frozen_columns()]
    pub fn set_frozen_columns_count(
        &mut self,
        sheet: u32,
        frozen_columns: i32,
    ) -> Result<(), String> {
        let old_value = self.model.get_frozen_columns_count(sheet)?;
        self.push_diff_list(vec![Diff::SetFrozenColumnsCount {
            sheet,
            new_value: frozen_columns,
            old_value,
        }]);
        self.model.set_frozen_columns(sheet, frozen_columns)
    }

    /// Paste `styles` in the selected area
    pub fn on_paste_styles(&mut self, styles: &[Vec<Style>]) -> Result<(), String> {
        let styles_height = styles.len() as i32;
        let styles_width = styles[0].len() as i32;
        let sheet = if let Some(view) = self.model.workbook.views.get(&self.model.view_id) {
            view.sheet
        } else {
            return Ok(());
        };
        let range = if let Ok(worksheet) = self.model.workbook.worksheet(sheet) {
            if let Some(view) = worksheet.views.get(&self.model.view_id) {
                view.range
            } else {
                return Ok(());
            }
        } else {
            return Ok(());
        };

        // If the pasted area is smaller than the selected area we increase it
        let [row_start, column_start, row_end, column_end] = range;
        let last_row = row_end.max(row_start + styles_height - 1);
        let last_column = column_end.max(column_start + styles_width - 1);

        let mut diff_list = Vec::new();
        for row in row_start..=last_row {
            for column in column_start..=last_column {
                let row_index = ((row - row_start) % styles_height) as usize;
                let column_index = ((column - column_start) % styles_width) as usize;
                let style = &styles[row_index][column_index];
                let old_value = self.model.get_cell_style_or_none(sheet, row, column)?;
                self.model.set_cell_style(sheet, row, column, style)?;
                diff_list.push(Diff::SetCellStyle {
                    sheet,
                    row,
                    column,
                    old_value: Box::new(old_value),
                    new_value: Box::new(style.clone()),
                });
            }
        }
        self.push_diff_list(diff_list);

        // select the pasted range
        if let Ok(worksheet) = self.model.workbook.worksheet_mut(sheet) {
            if let Some(view) = worksheet.views.get_mut(&self.model.view_id) {
                view.range = [row_start, column_start, last_row, last_column];
            }
        }
        Ok(())
    }

    // Updates the style of a cell, adding the new style to the diff list
    fn update_single_cell_style(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        style_path: &str,
        value: &str,
        diff_list: &mut Vec<Diff>,
    ) -> Result<(), String> {
        // This is the value in the cell itself
        let old_value = self.model.get_cell_style_or_none(sheet, row, column)?;

        // This takes into account row or column styles. We use the base style (no CF overlay)
        // because we are writing back a persistent style, not a transient CF result.
        let old_style = self.model.get_style_for_cell(sheet, row, column)?;
        let new_style = update_style(&old_style, style_path, value)?;
        self.model.set_cell_style(sheet, row, column, &new_style)?;
        diff_list.push(Diff::SetCellStyle {
            sheet,
            row,
            column,
            old_value: Box::new(old_value),
            new_value: Box::new(new_style),
        });
        Ok(())
    }

    /// Updates the range with a cell style.
    /// See also:
    /// * [Model::set_cell_style]
    pub fn update_range_style(
        &mut self,
        range: &Area,
        style_path: &str,
        value: &str,
    ) -> Result<(), String> {
        let sheet = range.sheet;
        let mut diff_list = Vec::new();
        if range.row == 1 && range.height == LAST_ROW {
            // Full columns
            let styled_rows = &self.model.workbook.worksheet(sheet)?.rows.clone();
            // We need all the rows in the column to update the style
            // NB: This is too much, this is all the rows that have values
            let data_rows: Vec<i32> = self
                .model
                .workbook
                .worksheet(sheet)?
                .sheet_data
                .rows()
                .collect();
            // we set the style of the full columns
            let styles = (range.column..range.column + range.width)
                .map(|column| {
                    let old_style = self.model.get_column_style(sheet, column)?;
                    update_style(&old_style.unwrap_or_default(), style_path, value).map(Some)
                })
                .collect::<Result<Vec<Option<Style>>, String>>()?;
            diff_list.push(self.set_column_styles(sheet, range.column, styles)?);
            for column in range.column..range.column + range.width {
                // We need to update the styles in all cells that have a row style
                for row_s in styled_rows.iter() {
                    let row = row_s.r;
                    self.update_single_cell_style(
                        sheet,
                        row,
                        column,
                        style_path,
                        value,
                        &mut diff_list,
                    )?;
                }

                // Update style in all cells that have different styles
                // FIXME: We need a better way to transverse of cells in a column
                for &row in &data_rows {
                    if self
                        .model
                        .workbook
                        .worksheet(sheet)?
                        .sheet_data
                        .get(row, column)
                        .is_some()
                    {
                        // If the cell has non empty content it will always have some style
                        self.update_single_cell_style(
                            sheet,
                            row,
                            column,
                            style_path,
                            value,
                            &mut diff_list,
                        )?;
                    }
                }
            }
        } else if range.column == 1 && range.width == LAST_COLUMN {
            // Full rows
            let styled_columns = &self.model.workbook.worksheet(sheet)?.cols.clone();
            for row in range.row..range.row + range.height {
                // Now update style in all cells that are not empty
                let columns: Vec<i32> = self
                    .model
                    .workbook
                    .worksheet(sheet)?
                    .sheet_data
                    .row_columns(row)
                    .collect();
                for column in columns {
                    self.update_single_cell_style(
                        sheet,
                        row,
                        column,
                        style_path,
                        value,
                        &mut diff_list,
                    )?;
                }

                // We need to go through all the cells that have a column style and merge the styles
                for col in styled_columns.iter() {
                    for column in col.min..col.max + 1 {
                        self.update_single_cell_style(
                            sheet,
                            row,
                            column,
                            style_path,
                            value,
                            &mut diff_list,
                        )?;
                    }
                }

                // Finally update the style of the row
                let old_value = self
                    .model
                    .workbook
                    .worksheet(sheet)?
                    .row_entry(row)
                    .cloned();
                let old_style = self.model.get_row_style(sheet, row)?.unwrap_or_default();
                let style = update_style(&old_style, style_path, value)?;
                self.model.set_row_style(sheet, row, &style)?;
                diff_list.push(Diff::SetRowStyle {
                    sheet,
                    row,
                    old_value,
                    new_value: Box::new(style),
                });
            }
        } else {
            for row in range.row..range.row + range.height {
                for column in range.column..range.column + range.width {
                    self.update_single_cell_style(
                        sheet,
                        row,
                        column,
                        style_path,
                        value,
                        &mut diff_list,
                    )?;
                }
            }
        }
        self.push_diff_list(diff_list);
        Ok(())
    }

    /// Returns the style for a cell
    ///
    /// Cells share a border, so the left border of B1 is the right border of A1
    /// In the object structure the borders of the cells might be difference,
    /// We always pick the "heaviest" border.
    ///
    /// See also:
    /// * [Model::get_style_for_cell]
    pub fn get_cell_style(&self, sheet: u32, row: i32, column: i32) -> Result<Style, String> {
        let mut style = self.model.get_style_for_cell(sheet, row, column)?;

        // We need to check if the adjacent cells have a "heavier" border
        let border_top = if row > 1 {
            self.model
                .get_style_for_cell(sheet, row - 1, column)?
                .border
                .bottom
        } else {
            None
        };

        let border_right = if column < LAST_COLUMN {
            self.model
                .get_style_for_cell(sheet, row, column + 1)?
                .border
                .left
        } else {
            None
        };

        let border_bottom = if row < LAST_ROW {
            self.model
                .get_style_for_cell(sheet, row + 1, column)?
                .border
                .top
        } else {
            None
        };

        let border_left = if column > 1 {
            self.model
                .get_style_for_cell(sheet, row, column - 1)?
                .border
                .right
        } else {
            None
        };

        if is_max_border(style.border.top.as_ref(), border_top.as_ref()) {
            style.border.top = border_top;
        }

        if is_max_border(style.border.right.as_ref(), border_right.as_ref()) {
            style.border.right = border_right;
        }

        if is_max_border(style.border.bottom.as_ref(), border_bottom.as_ref()) {
            style.border.bottom = border_bottom;
        }

        if is_max_border(style.border.left.as_ref(), border_left.as_ref()) {
            style.border.left = border_left;
        }

        Ok(style)
    }

    /// Returns the full extended style for a cell, including any conditional formatting overlay.
    ///
    /// Identical border-adjacency logic as [`Self::get_cell_style`] but applied to the CF-overlaid style
    /// of the cell and of those around it.
    /// Use this when you need icon-set or data-bar decorations in addition to the base style.
    pub fn get_extended_cell_style(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Result<ExtendedStyle, String> {
        let mut extended = self.model.get_extended_style_for_cell(sheet, row, column)?;

        let border_top = if row > 1 {
            self.model
                .get_extended_style_for_cell(sheet, row - 1, column)?
                .style
                .border
                .bottom
        } else {
            None
        };

        let border_right = if column < LAST_COLUMN {
            self.model
                .get_extended_style_for_cell(sheet, row, column + 1)?
                .style
                .border
                .left
        } else {
            None
        };

        let border_bottom = if row < LAST_ROW {
            self.model
                .get_extended_style_for_cell(sheet, row + 1, column)?
                .style
                .border
                .top
        } else {
            None
        };

        let border_left = if column > 1 {
            self.model
                .get_extended_style_for_cell(sheet, row, column - 1)?
                .style
                .border
                .right
        } else {
            None
        };

        if is_max_border(extended.style.border.top.as_ref(), border_top.as_ref()) {
            extended.style.border.top = border_top;
        }

        if is_max_border(extended.style.border.right.as_ref(), border_right.as_ref()) {
            extended.style.border.right = border_right;
        }

        if is_max_border(
            extended.style.border.bottom.as_ref(),
            border_bottom.as_ref(),
        ) {
            extended.style.border.bottom = border_bottom;
        }

        if is_max_border(extended.style.border.left.as_ref(), border_left.as_ref()) {
            extended.style.border.left = border_left;
        }

        Ok(extended)
    }

    /// Returns information about the sheets
    ///
    /// See also:
    /// * [Model::get_worksheets_properties]
    #[inline]
    pub fn get_worksheets_properties(&self) -> Vec<SheetProperties> {
        self.model.get_worksheets_properties()
    }

    /// Sets the workbook theme.
    pub fn set_theme(&mut self, theme: Theme) {
        let old_value = self.model.workbook.theme.clone();
        let new_value = theme.clone();
        self.model.set_theme(theme);
        self.push_diff_list(vec![Diff::SetTheme {
            old_value: Box::new(old_value),
            new_value: Box::new(new_value),
        }]);
    }

    /// Returns the current workbook theme.
    pub fn get_theme(&self) -> Theme {
        self.model.get_theme()
    }

    /// Resolves a `Color` value to a CSS hex string using the current workbook theme.
    /// Returns an empty string for `Color::None`.
    pub fn resolve_color(&self, color: &Color) -> String {
        color.to_rgb(&self.model.workbook.theme)
    }

    /// Set the gid lines in the worksheet to visible (`true`) or hidden (`false`)
    pub fn set_show_grid_lines(&mut self, sheet: u32, show_grid_lines: bool) -> Result<(), String> {
        let old_value = self.model.workbook.worksheet(sheet)?.show_grid_lines;
        self.model.set_show_grid_lines(sheet, show_grid_lines)?;

        self.push_diff_list(vec![Diff::SetShowGridLines {
            sheet,
            new_value: show_grid_lines,
            old_value,
        }]);
        Ok(())
    }

    /// Gives each listed row `(row, height)` its height, in the unit of
    /// [UserModel::set_rows_height], in one pass and one diff. The per-row setters scan the
    /// entries for every row.
    pub fn set_row_heights(&mut self, sheet: u32, heights: &[(i32, f64)]) -> Result<(), String> {
        self.change_row_heights(sheet, heights, true)
    }

    /// Like [UserModel::set_row_heights] for the heights the content needs: the rows are not
    /// marked as set by hand, and a row that is, or is hidden, keeps its height.
    pub fn fit_row_heights(&mut self, sheet: u32, heights: &[(i32, f64)]) -> Result<(), String> {
        self.change_row_heights(sheet, heights, false)
    }

    fn change_row_heights(
        &mut self,
        sheet: u32,
        heights: &[(i32, f64)],
        by_hand: bool,
    ) -> Result<(), String> {
        if heights
            .iter()
            .any(|(_, height)| !height.is_finite() || *height < 0.0)
        {
            return Err("Can not set a negative or infinite height".to_string());
        }
        let changes = self
            .model
            .workbook
            .worksheet(sheet)?
            .plan_row_heights(heights, by_hand);
        self.apply_row_changes(sheet, changes, None)
    }

    /// Hides or shows the rows `row_start` to `row_end` in one pass and one diff. Hiding
    /// gives every row without an entry one; showing only changes the rows that have one.
    pub fn set_rows_hidden_in_bulk(
        &mut self,
        sheet: u32,
        row_start: i32,
        row_end: i32,
        hidden: bool,
    ) -> Result<(), String> {
        let changes = self
            .model
            .workbook
            .worksheet(sheet)?
            .plan_rows_hidden(row_start, row_end, hidden);
        let unfiltered = if hidden {
            None
        } else {
            self.unfilter_rows(sheet, row_start, row_end)?
        };
        self.apply_row_changes(sheet, changes, unfiltered)
    }

    // A row shown by hand is no longer one the filter hides: takes the rows `row_start` to
    // `row_end` out of the sheet's filter, and gives the diff of that when there was any.
    fn unfilter_rows(
        &mut self,
        sheet: u32,
        row_start: i32,
        row_end: i32,
    ) -> Result<Option<Diff>, String> {
        let Some(filter) = &mut self.model.workbook.worksheet_mut(sheet)?.auto_filter else {
            return Ok(None);
        };
        let first = filter.filtered_rows.partition_point(|r| *r < row_start);
        let end = filter.filtered_rows.partition_point(|r| *r <= row_end);
        // A range given last row first holds no row, and finds `end` before `first`.
        if first >= end {
            return Ok(None);
        }
        // Taking rows out of a sorted list of data rows leaves the filter valid.
        let shown: Vec<i32> = filter.filtered_rows.drain(first..end).collect();
        Ok(Some(Diff::SetAutoFilter {
            sheet,
            frames: FilterFrames::Same,
            flipped: FlippedRows {
                filtered: shown,
                kept: Vec::new(),
            },
        }))
    }

    // An edit that changes nothing still pushes its diff: like the per-line setters, every
    // call that succeeds is one undo step, which callers counting undo steps depend on.
    // `unfiltered` is the diff that took the rows shown out of the filter, in the same step.
    fn apply_row_changes(
        &mut self,
        sheet: u32,
        changes: Vec<RowChange>,
        unfiltered: Option<Diff>,
    ) -> Result<(), String> {
        let visibility = changes.iter().any(RowChange::changes_visibility);
        self.model
            .workbook
            .worksheet_mut(sheet)?
            .apply_row_changes(&changes, false);
        let mut diff_list = vec![Diff::SetRowEntries { sheet, changes }];
        diff_list.extend(unfiltered);
        self.push_diff_list(diff_list);
        if visibility {
            self.evaluate_if_not_paused();
        }
        Ok(())
    }

    /// Gives each run of columns `(first, last, width)` its width, in the unit of
    /// [UserModel::set_columns_width], in one pass and one diff. A column keeps its style and
    /// whether it is hidden.
    pub fn set_column_widths(
        &mut self,
        sheet: u32,
        runs: &[(i32, i32, f64)],
    ) -> Result<(), String> {
        self.change_column_widths(sheet, runs, true)
    }

    /// As [UserModel::set_column_widths], for columns that take the default width of the
    /// sheet: theirs is not marked as set by hand.
    pub fn set_column_widths_by_default(
        &mut self,
        sheet: u32,
        runs: &[(i32, i32, f64)],
    ) -> Result<(), String> {
        self.change_column_widths(sheet, runs, false)
    }

    /// As [UserModel::set_column_widths_by_default], in the step of the edit just made instead
    /// of one of its own, with the widths exactly as a file stores them. No value depends on a
    /// width, so nothing is evaluated.
    pub fn set_widths_in_newest_step(
        &mut self,
        sheet: u32,
        runs: &[(i32, i32, f64)],
    ) -> Result<(), String> {
        let worksheet = self.model.workbook.worksheet_mut(sheet)?;
        let Some(new) = worksheet.plan_column_widths(runs, false) else {
            return Ok(());
        };
        let old = std::mem::replace(&mut worksheet.cols, new.clone());
        let diffs = vec![Diff::SetColumnEntries { sheet, old, new }];
        if let Some(group) = &mut self.edit_group {
            group.diffs.extend(diffs);
        } else {
            self.queue_diff_list(DiffType::Redo, &diffs);
            self.history.extend_newest(diffs);
        }
        Ok(())
    }

    fn change_column_widths(
        &mut self,
        sheet: u32,
        runs: &[(i32, i32, f64)],
        custom: bool,
    ) -> Result<(), String> {
        if runs
            .iter()
            .any(|(_, _, width)| !width.is_finite() || *width < 0.0)
        {
            return Err("Can not set a negative or infinite width".to_string());
        }
        let stored: Vec<(i32, i32, f64)> = runs
            .iter()
            .map(|(first, last, width)| (*first, *last, width / COLUMN_WIDTH_FACTOR))
            .collect();
        let planned = self
            .model
            .workbook
            .worksheet(sheet)?
            .plan_column_widths(&stored, custom);
        self.apply_column_entries(sheet, planned)
    }

    /// Hides or shows the columns `column_start` to `column_end` in one pass and one diff,
    /// as [UserModel::set_columns_hidden] does for each, without moving the selection.
    pub fn set_columns_hidden_in_bulk(
        &mut self,
        sheet: u32,
        column_start: i32,
        column_end: i32,
        hidden: bool,
    ) -> Result<(), String> {
        let planned = self.model.workbook.worksheet(sheet)?.plan_columns_hidden(
            column_start,
            column_end,
            hidden,
        );
        self.apply_column_entries(sheet, planned)
    }

    /// Takes the style off the columns `column_start` to `column_end` in one pass and one
    /// diff. Unlike [UserModel::range_clear_formatting] it leaves every cell as it is, and a
    /// column keeps its width and whether it is hidden.
    pub fn clear_column_styles(
        &mut self,
        sheet: u32,
        column_start: i32,
        column_end: i32,
    ) -> Result<(), String> {
        let planned = self
            .model
            .workbook
            .worksheet(sheet)?
            .plan_column_styles_cleared(column_start, column_end);
        self.apply_column_entries(sheet, planned)
    }

    /// Takes the style off each listed row in one pass and one diff, leaving its cells, its
    /// height and whether it is hidden.
    pub fn clear_row_styles(&mut self, sheet: u32, rows: &[i32]) -> Result<(), String> {
        let changes = self
            .model
            .workbook
            .worksheet(sheet)?
            .plan_row_styles_cleared(rows);
        self.apply_row_changes(sheet, changes, None)
    }

    fn apply_column_entries(
        &mut self,
        sheet: u32,
        planned: Option<Vec<Col>>,
    ) -> Result<(), String> {
        let worksheet = self.model.workbook.worksheet_mut(sheet)?;
        let new = planned.unwrap_or_else(|| worksheet.cols.clone());
        let old = std::mem::replace(&mut worksheet.cols, new.clone());
        self.push_diff_list(vec![Diff::SetColumnEntries { sheet, old, new }]);
        Ok(())
    }

    /// Whether an edit group is open, so the edits that follow join one undo step already.
    pub fn is_edit_group_open(&self) -> bool {
        self.edit_group.is_some()
    }

    /// Sets the sizes the sheet's rows and columns without an entry of their own take
    pub fn set_default_sizes(&mut self, sheet: u32, sizes: DefaultSizes) -> Result<(), String> {
        let old_value = self.model.workbook.worksheet(sheet)?.default_sizes;
        if old_value == sizes {
            return Ok(());
        }
        self.model.set_default_sizes(sheet, sizes)?;
        self.push_diff_list(vec![Diff::SetDefaultSizes {
            sheet,
            new_value: sizes,
            old_value,
        }]);
        Ok(())
    }

    /// Returns the sizes the sheet's rows and columns without an entry of their own take
    pub fn get_default_sizes(&self, sheet: u32) -> Result<DefaultSizes, String> {
        Ok(self.model.workbook.worksheet(sheet)?.default_sizes)
    }

    /// Returns true in the grid lines for
    pub fn get_show_grid_lines(&self, sheet: u32) -> Result<bool, String> {
        Ok(self.model.workbook.worksheet(sheet)?.show_grid_lines)
    }

    /// Set the row numbers and column letters in the worksheet to visible (`true`) or hidden (`false`)
    pub fn set_show_row_col_headers(
        &mut self,
        sheet: u32,
        show_row_col_headers: bool,
    ) -> Result<(), String> {
        let old_value = self.model.workbook.worksheet(sheet)?.show_row_col_headers;
        self.model
            .set_show_row_col_headers(sheet, show_row_col_headers)?;

        self.push_diff_list(vec![Diff::SetShowRowColHeaders {
            sheet,
            new_value: show_row_col_headers,
            old_value,
        }]);
        Ok(())
    }

    /// Returns true when the row numbers and column letters of the sheet are shown
    pub fn get_show_row_col_headers(&self, sheet: u32) -> Result<bool, String> {
        Ok(self.model.workbook.worksheet(sheet)?.show_row_col_headers)
    }

    /// Gives the sheet an AutoFilter, or removes it with `None`, as one diff. No row is
    /// hidden or shown; see [UserModel::set_scattered_rows_hidden].
    pub fn set_auto_filter(
        &mut self,
        sheet: u32,
        auto_filter: Option<AutoFilter>,
    ) -> Result<(), String> {
        let diff = Diff::auto_filter_set(
            sheet,
            self.model.workbook.worksheet(sheet)?.auto_filter.as_ref(),
            auto_filter.as_ref(),
        );
        self.model.set_auto_filter(sheet, auto_filter)?;
        self.push_diff_list(vec![diff]);
        // SUBTOTAL 1 to 11 skip hidden rows only while a filter is applied.
        self.evaluate_if_not_paused();
        Ok(())
    }

    /// Returns the AutoFilter of the sheet, if it has one
    pub fn get_auto_filter(&self, sheet: u32) -> Result<Option<&AutoFilter>, String> {
        Ok(self.model.workbook.worksheet(sheet)?.auto_filter.as_ref())
    }

    /// Hides (`true`) or shows (`false`) each listed row as one diff, in time proportional
    /// to the rows of the sheet and those listed; the last entry for a row counts. Rows
    /// already in that state are left out.
    pub fn set_scattered_rows_hidden(
        &mut self,
        sheet: u32,
        rows: &[(i32, bool)],
    ) -> Result<(), String> {
        if let Some((row, _)) = rows.iter().find(|(row, _)| !is_valid_row(*row)) {
            return Err(format!("Row number '{row}' is not valid."));
        }
        let wanted = last_state_per_row(rows);
        let mut entries = self.model.workbook.worksheet(sheet)?.rows.iter().peekable();
        let mut flipped = Vec::with_capacity(wanted.len());
        let mut created = Vec::new();
        let mut shown = Vec::new();
        for &(row, hidden) in wanted.iter() {
            while entries.next_if(|entry| entry.r < row).is_some() {}
            // The first entry of a row is the one in force.
            let now = entries.peek().filter(|entry| entry.r == row);
            if now.is_some_and(|entry| entry.hidden) == hidden {
                continue;
            }
            flipped.push(row);
            if !hidden {
                shown.push(row);
            } else if now.is_none() {
                created.push(row);
            }
        }
        if flipped.is_empty() {
            return Ok(());
        }
        let worksheet = self.model.workbook.worksheet_mut(sheet)?;
        worksheet.add_default_rows(&created);
        worksheet.flip_rows_hidden(&flipped);
        let dropped = worksheet.drop_bare_rows(&shown);
        self.push_diff_list(vec![Diff::FlipRowsHidden {
            sheet,
            rows: flipped,
            created,
            dropped,
        }]);
        // SUBTOTAL skips hidden rows, as Excel's does.
        self.evaluate_if_not_paused();
        Ok(())
    }

    // The filter follows inserted and deleted rows and columns as a diff of its own after
    // the move's. Replaying a move never touches the filter, so undo and redo give back
    // exactly the filter each side had. `row_index` is where a row ends up.
    fn move_auto_filter(
        &mut self,
        sheet: u32,
        diff_list: &mut DiffList,
        moved: impl FnOnce(&AutoFilter) -> Option<AutoFilter>,
        row_index: impl Fn(i32) -> Option<i32>,
    ) -> Result<(), String> {
        let Some(old_value) = &self.model.workbook.worksheet(sheet)?.auto_filter else {
            return Ok(());
        };
        let new_value = moved(old_value);
        if new_value.as_ref() == Some(old_value) {
            return Ok(());
        }
        // A row the filter hid that it no longer lists, now its header or left without a
        // filter or a criterion, would stay hidden with no filter command to show it.
        let orphans: Vec<i32> = old_value
            .filtered_rows
            .iter()
            .filter_map(|row| row_index(*row))
            .filter(|row| !new_value.as_ref().is_some_and(|f| f.is_filtered(*row)))
            .collect();
        diff_list.push(Diff::auto_filter_set(
            sheet,
            Some(old_value),
            new_value.as_ref(),
        ));
        self.model.set_auto_filter(sheet, new_value)?;
        if orphans.is_empty() {
            return Ok(());
        }
        let worksheet = self.model.workbook.worksheet_mut(sheet)?;
        let rows: Vec<i32> = orphans
            .into_iter()
            .filter(|row| worksheet.is_row_hidden(*row) == Ok(true))
            .collect();
        if !rows.is_empty() {
            worksheet.flip_rows_hidden(&rows);
            let dropped = worksheet.drop_bare_rows(&rows);
            diff_list.push(Diff::FlipRowsHidden {
                sheet,
                rows,
                created: Vec::new(),
                dropped,
            });
        }
        Ok(())
    }

    /// Returns the largest column in the row less than a column whose cell has a non empty value.
    /// If there are none it returns `None`.
    /// This is useful when rendering a part of a worksheet to know which cells spill over
    pub fn get_last_non_empty_in_row_before_column(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Result<Option<i32>, String> {
        let worksheet = self.model.workbook.worksheet(sheet)?;
        if worksheet.sheet_data.has_row(row) {
            let mut last_column = None;
            for col in worksheet.sheet_data.row_columns_sorted(row) {
                if col < column {
                    if let Some(cell) = worksheet.cell(row, col) {
                        if matches!(cell, Cell::EmptyCell { .. }) {
                            continue;
                        }
                    }
                    last_column = Some(col);
                }
            }
            Ok(last_column)
        } else {
            Ok(None)
        }
    }

    /// Returns the smallest column in the row larger than "column" whose cell has a non empty value.
    /// If there are none it returns `None`.
    /// This is useful when rendering a part of a worksheet to know which cells spill over
    pub fn get_first_non_empty_in_row_after_column(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Result<Option<i32>, String> {
        let worksheet = self.model.workbook.worksheet(sheet)?;
        if worksheet.sheet_data.has_row(row) {
            // We sort the keys to ensure we are going from left to right
            for col in worksheet.sheet_data.row_columns_sorted(row) {
                if col > column {
                    if let Some(cell) = worksheet.cell(row, col) {
                        if matches!(cell, Cell::EmptyCell { .. }) {
                            continue;
                        }
                    }
                    return Ok(Some(col));
                }
            }
        }
        Ok(None)
    }

    /// Returns the geometric structure of a cell
    pub fn get_cell_array_structure(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Result<CellArrayStructure, String> {
        let cell = self
            .model
            .workbook
            .worksheet(sheet)?
            .cell(row, column)
            .cloned()
            .unwrap_or_default();
        match cell {
            Cell::EmptyCell { .. }
            | Cell::BooleanCell { .. }
            | Cell::NumberCell { .. }
            | Cell::ErrorCell { .. }
            | Cell::SharedString { .. }
            | Cell::CellFormula { .. } => Ok(CellArrayStructure::SingleCell),
            Cell::SpillCell(spill) => {
                let (m_row, m_column) = spill.a;
                let m_cell = self
                    .model
                    .workbook
                    .worksheet(sheet)?
                    .cell(m_row, m_column)
                    .cloned()
                    .unwrap_or_default();
                let (width, height, is_dynamic) = match m_cell {
                    Cell::ArrayFormula(array) => {
                        (array.r.0, array.r.1, array.kind == ArrayKind::Dynamic)
                    }
                    _ => return Err("Invalid structure".to_string()),
                };
                if is_dynamic {
                    Ok(CellArrayStructure::DynamicChild(
                        m_row, m_column, width, height,
                    ))
                } else {
                    Ok(CellArrayStructure::ArrayChild(
                        m_row, m_column, width, height,
                    ))
                }
            }
            Cell::ArrayFormula(array) => Ok(match array.kind {
                ArrayKind::Dynamic => CellArrayStructure::DynamicAnchor(array.r.0, array.r.1),
                ArrayKind::Cse | ArrayKind::DataTable(_) => {
                    CellArrayStructure::ArrayAnchor(array.r.0, array.r.1)
                }
            }),
        }
    }

    /// Sets an array formula in the given range.
    pub fn set_user_array_formula(
        &mut self,
        sheet: u32,
        row: i32,
        column: i32,
        width: i32,
        height: i32,
        formula: &str,
    ) -> Result<(), String> {
        let ws = self.model.workbook.worksheet(sheet)?;
        let mut old_values = Vec::new();
        for r in row..row + height {
            let mut row_vals = Vec::new();
            for c in column..column + width {
                let cell = match ws.cell(r, c) {
                    Some(cell) => Some(self.kept_for_undo(sheet, cell)?),
                    None => None,
                };
                row_vals.push(cell);
            }
            old_values.push(row_vals);
        }
        self.model
            .set_user_array_formula(sheet, row, column, width, height, formula)?;
        self.push_diff_list(vec![Diff::SetArrayValue {
            sheet,
            row,
            column,
            width,
            height,
            new_value: formula.to_string(),
            old_values,
        }]);
        self.evaluate_if_not_paused();
        Ok(())
    }

    /// Returns the list of defined names
    pub fn get_defined_name_list(&self) -> Vec<(String, Option<u32>, String)> {
        self.model.get_defined_name_list()
    }

    // The steps that leave to the evaluation the values a file stored for formulas that call a
    // function that is not known, where a changed name no longer leads to one.
    fn release_outdated_values(&mut self) -> Result<Vec<Diff>, String> {
        self.release_values_changed_by(&SheetLosses::default())
    }

    // As `release_outdated_values`, with the values of formulas over several sheets that lost one.
    fn release_values_changed_by(&mut self, losses: &SheetLosses) -> Result<Vec<Diff>, String> {
        let outdated = self.model.cells_with_outdated_values(losses);
        let mut steps = Vec::with_capacity(outdated.len());
        for (sheet, row, column) in outdated {
            let worksheet = self.model.workbook.worksheet_mut(sheet)?;
            let Some(old_value) = worksheet.cell(row, column).cloned() else {
                continue;
            };
            let mut new_value = old_value.clone();
            if let Some(value) = new_value.formula_value_mut() {
                value.thaw();
            }
            worksheet.update_cell(row, column, new_value.clone())?;
            steps.push(Diff::SetCell {
                sheet,
                row,
                column,
                new_value: Box::new(new_value),
                old_value: Box::new(Some(old_value)),
            });
        }
        Ok(steps)
    }

    // After a deletion, as a name of several areas that lost one gives `#REF!` and no longer what
    // the file stored. Its steps name the cells by where they are then, so they go last.
    fn release_values_of_lost_names(&mut self, diff_list: &mut DiffList) -> Result<(), String> {
        let took_from_names = diff_list.iter().any(|diff| match diff {
            Diff::RestoreLineLosses { losses, .. } => !losses.names.is_empty(),
            _ => false,
        });
        if took_from_names && self.model.keeps_file_values {
            diff_list.extend(self.release_outdated_values()?);
        }
        Ok(())
    }

    // The steps for the values of the file that a sheet deleted or moved leaves outdated. They name
    // the cells by where they are then, so they go last.
    fn release_values_of_taken_sheet(&mut self, losses: &SheetLosses) -> Result<Vec<Diff>, String> {
        if losses.is_empty() || !self.model.keeps_file_values {
            return Ok(Vec::new());
        }
        self.release_values_changed_by(losses)
    }

    /// Delete an existing defined name
    pub fn delete_defined_name(&mut self, name: &str, scope: Option<u32>) -> Result<(), String> {
        let deleted = self.model.take_defined_name(name, scope)?;
        let mut diff_list = vec![Diff::DeleteDefinedName {
            name: name.to_string(),
            scope,
            old_value: deleted.formula,
            old_attributes: deleted.attributes,
        }];
        diff_list.extend(self.release_outdated_values()?);
        self.push_diff_list(diff_list);
        self.evaluate_if_not_paused();
        Ok(())
    }

    /// Create a new defined name
    pub fn new_defined_name(
        &mut self,
        name: &str,
        scope: Option<u32>,
        formula: &str,
    ) -> Result<(), String> {
        self.model.new_defined_name(name, scope, formula)?;
        // Diffs store the internal (English) formula so undo/redo replays
        // correctly regardless of the active language at replay time. A
        // just-created name is guaranteed to be retrievable, so propagate any
        // (unexpected) error rather than masking it with a localized formula.
        let value = self.model.get_defined_name_formula(name, scope)?;
        let mut diff_list = vec![Diff::CreateDefinedName {
            name: name.to_string(),
            scope,
            value,
        }];
        diff_list.extend(self.release_outdated_values()?);
        self.push_diff_list(diff_list);
        self.evaluate_if_not_paused();
        Ok(())
    }

    /// Updates a defined name
    pub fn update_defined_name(
        &mut self,
        name: &str,
        scope: Option<u32>,
        new_name: &str,
        new_scope: Option<u32>,
        new_formula: &str,
    ) -> Result<(), String> {
        // Both formulas in the diff are stored internally (in English) so
        // undo/redo replays correctly regardless of the active language.
        let old_formula = self
            .model
            .get_defined_name_formula(name, scope)
            .map_err(|_| "General: Failed to get old name")?;
        let context = self.model.defined_name_context();
        let internal_formula = self.model.user_name_to_internal(new_formula, &context)?;
        let renamed = self.model.replace_defined_name(
            name,
            scope,
            new_name,
            new_scope,
            internal_formula,
            None,
        )?;
        // Read back the canonical (English) formula that was just stored so the
        // diff stays canonical; a successful update guarantees it is retrievable.
        let new_formula_internal = self.model.get_defined_name_formula(new_name, new_scope)?;
        let mut diff_list = vec![Diff::UpdateDefinedName {
            name: name.to_string(),
            scope,
            old_formula,
            new_name: new_name.to_string(),
            new_scope,
            new_formula: new_formula_internal,
            renamed,
        }];
        diff_list.extend(self.release_outdated_values()?);
        self.push_diff_list(diff_list);
        self.evaluate_if_not_paused();
        Ok(())
    }

    /// validates a new defined name
    pub fn is_valid_defined_name(
        &mut self,
        name: &str,
        scope: Option<u32>,
        formula: &str,
    ) -> Result<Option<u32>, String> {
        self.model.is_valid_defined_name(name, scope, formula)
    }

    /// Sets the timezone for the model
    pub fn set_timezone(&mut self, timezone: &str) -> Result<(), String> {
        let diff_list = vec![Diff::SetTimezone {
            old_value: self.get_timezone(),
            new_value: timezone.to_string(),
        }];
        self.push_diff_list(diff_list);
        self.model.set_timezone(timezone)
    }

    /// Hands the next row or column insert or delete the tables it carries along. Redo of that
    /// edit carries them again.
    ///
    /// See also:
    /// * [Model::carry_tables]
    pub fn carry_tables(&mut self, table_moves: TableMoves) {
        self.model.carry_tables(table_moves);
    }

    /// Replaces the table definitions the formula parser resolves structured references against
    /// without changing `workbook.tables`, parses again the formulas that may read them
    /// otherwise, and evaluates what depends on those and on the rows their filters hide,
    /// unless evaluation is paused.
    ///
    /// See also:
    /// * [Model::set_parser_tables]
    pub fn set_parser_tables(&mut self, tables: HashMap<String, Table>) {
        let filtered = self.sheets_filtered_otherwise(&tables);
        let reparsed = self.model.set_parser_tables(tables);
        self.evaluate_table_readers(&reparsed, filtered);
    }

    /// As [UserModel::set_parser_tables], first writing the formulas that name a table
    /// `tables` drops as the ranges they read.
    ///
    /// See also:
    /// * [Model::set_parser_tables_keeping_dropped_reads]
    pub fn set_parser_tables_keeping_dropped_reads(&mut self, tables: HashMap<String, Table>) {
        let filtered = self.sheets_filtered_otherwise(&tables);
        let reparsed = self.model.set_parser_tables_keeping_dropped_reads(tables);
        self.evaluate_table_readers(&reparsed, filtered);
    }

    // The sheets where the filtered tables of the parser and `tables` cover other cells, which
    // changes the hidden rows SUBTOTAL skips as if the rows were hidden or shown.
    fn sheets_filtered_otherwise(&self, tables: &HashMap<String, Table>) -> Vec<u32> {
        let filtered = |tables: &HashMap<String, Table>| -> HashSet<(String, String)> {
            tables
                .values()
                .filter(|table| table.has_filters)
                .map(|table| (table.sheet_name.clone(), table.reference.clone()))
                .collect()
        };
        filtered(self.model.parser_tables())
            .symmetric_difference(&filtered(tables))
            .filter_map(|(sheet, _)| self.model.get_sheet_index_by_name(sheet))
            .collect()
    }

    // Only the cells holding the formulas parsed again and the SUBTOTAL over the `filtered`
    // sheets changed; a pending evaluation of the whole workbook covers them already.
    fn evaluate_table_readers(&mut self, reparsed: &[(u32, Vec<i32>)], filtered: Vec<u32>) {
        if reparsed.is_empty() && filtered.is_empty() {
            return;
        }
        // An undo or a redo changes tables too, and the cells it gives back go with them.
        if self.model.keeps_circles && (self.edit_group.is_some() || self.history.ends_in_an_edit())
        {
            let edits = Edits {
                cells: self.model.cells_with_formulas(reparsed),
                sheets_with_rows_shown_or_hidden: filtered.clone(),
                ..Edits::default()
            };
            let reached = self.model.circular_values_reached(&edits);
            let released = self.release_circles(reached);
            if let Some(group) = &mut self.edit_group {
                group.diffs.extend(released);
            } else if !released.is_empty() {
                self.queue_diff_list(DiffType::Redo, &released);
                self.history.extend_newest(released);
            }
        }
        for sheet in filtered {
            self.pending_recalculation.add_rows_shown_or_hidden(sheet);
        }
        if !matches!(self.pending_recalculation, PendingRecalculation::Workbook) {
            let cells = self.model.cells_with_formulas(reparsed);
            self.pending_recalculation.add_cells(cells);
        }
        self.evaluate_if_not_paused();
    }

    /// Sets the locale for the model
    pub fn set_locale(&mut self, locale: &str) -> Result<(), String> {
        let diff_list = vec![Diff::SetLocale {
            old_value: self.get_locale(),
            new_value: locale.to_string(),
        }];
        self.push_diff_list(diff_list);
        self.model.set_locale(locale)
    }

    /// Gets the timezone of the model
    pub fn get_timezone(&self) -> String {
        self.model.get_timezone()
    }

    /// Gets the locale of the model
    pub fn get_locale(&self) -> String {
        self.model.get_locale()
    }

    /// Get the language for the model
    pub fn get_language(&self) -> String {
        self.model.get_language()
    }

    /// Sets the language for the model
    pub fn set_language(&mut self, language: &str) -> Result<(), String> {
        self.model.set_language(language)
    }

    /// Gets the formatting settings for the model
    pub fn get_fmt_settings(&self) -> FmtSettings {
        self.model.get_fmt_settings()
    }

    // **** Private methods ****** //

    pub(crate) fn push_diff_list(&mut self, mut diff_list: DiffList) {
        diff_list.extend(self.release_circles_reached_by(&diff_list));
        self.pending_recalculation.add(&diff_list);
        if let Some(group) = &mut self.edit_group {
            group.diffs.extend(diff_list);
            return;
        }
        self.queue_diff_list(DiffType::Redo, &diff_list);
        self.history.push(diff_list);
    }

    fn queue_diff_list(&mut self, r#type: DiffType, list: &DiffList) {
        if let Some(queue) = &mut self.send_queue {
            queue.push(QueueDiffs {
                r#type,
                list: list.clone(),
            });
        }
    }

    pub(super) fn evaluate_if_not_paused(&mut self) {
        if self.pause_evaluation {
            self.evaluation_left_out = true;
        } else {
            self.evaluate();
        }
    }
}

// Reads and decodes the next length-prefixed section; its bytes are freed on return.
fn read_section<T: bitcode::DecodeOwned>(
    reader: &mut dyn std::io::Read,
    limit: u64,
) -> Result<T, String> {
    let mut length = [0u8; 8];
    reader
        .read_exact(&mut length)
        .map_err(|e| format!("Error reading workbook: {e}"))?;
    let length = u64::from_le_bytes(length);
    if length > limit {
        return Err("Error parsing workbook: a section is longer than the dump".to_string());
    }
    let length = usize::try_from(length).map_err(|e| format!("Error parsing workbook: {e}"))?;
    let mut bytes = vec![0u8; length];
    reader
        .read_exact(&mut bytes)
        .map_err(|e| format!("Error reading workbook: {e}"))?;
    bitcode::decode(&bytes).map_err(|e| format!("Error parsing workbook: {e}"))
}

#[cfg(test)]
mod tests {
    use crate::{
        types::{HorizontalAlignment, VerticalAlignment},
        user_model::common::{horizontal, selected_sheet_after_move, vertical},
    };

    #[test]
    fn test_selected_sheet_after_move() {
        // The moved sheet is followed to its destination.
        assert_eq!(selected_sheet_after_move(0, 0, 2), 2);
        assert_eq!(selected_sheet_after_move(3, 3, 0), 0);

        // A sheet between the source and destination shifts by one.
        // [A,B,C,D], select C (2), move A (0) -> 2 => [B,C,A,D], C is at 1.
        assert_eq!(selected_sheet_after_move(2, 0, 2), 1);
        // [A,B,C,D], select A (0), move C (2) -> 0 => [C,A,B,D], A is at 1.
        assert_eq!(selected_sheet_after_move(0, 2, 0), 1);

        // A sheet outside the moved span keeps its index.
        // [A,B,C,D], select D (3), move B (1) -> 2 => [A,C,B,D], D still at 3.
        assert_eq!(selected_sheet_after_move(3, 1, 2), 3);
    }

    #[test]
    fn test_vertical() {
        let all = vec![
            VerticalAlignment::Bottom,
            VerticalAlignment::Center,
            VerticalAlignment::Distributed,
            VerticalAlignment::Justify,
            VerticalAlignment::Top,
        ];
        for a in all {
            assert_eq!(vertical(&format!("{a}")), Ok(a));
        }
    }

    #[test]
    fn test_horizontal() {
        let all = vec![
            HorizontalAlignment::Center,
            HorizontalAlignment::CenterContinuous,
            HorizontalAlignment::Distributed,
            HorizontalAlignment::Fill,
            HorizontalAlignment::General,
            HorizontalAlignment::Justify,
            HorizontalAlignment::Left,
            HorizontalAlignment::Right,
        ];
        for a in all {
            assert_eq!(horizontal(&format!("{a}")), Ok(a));
        }
    }
}

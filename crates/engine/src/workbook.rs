use std::collections::{BTreeSet, HashSet};
use std::io::Cursor;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ironcalc::base::cf_types::CfRule;
use ironcalc::base::expressions::parser::structured_reference::TableMoves;
use ironcalc::base::expressions::types::{Area, CellReferenceIndex};
use ironcalc::base::types::{
    Alignment, BorderItem, Cell, CellType, Color, DefaultSizes, FormulaValue, HorizontalAlignment,
    SpillValue, Style, VerticalAlignment,
};
use ironcalc::base::{
    BorderArea, ClipboardData, LeftToExcel, Model, PaintFormatError, Recalculation, UserModel,
};
use ironcalc::import::{LoadedWorkbook, load_from_xlsx_bytes_reporting};

use crate::cell_moves::CellMove;
use crate::column_units;
use crate::data_table_formula::calls_table;
use crate::data_validations::SheetEdit;
use crate::date_system::DateSystem;
use crate::duplicates::{HeaderRow, RemovedRows, engine_error};
use crate::edit_profile::{EditProfile, RecalcMode};
use crate::error::EngineError;
use crate::file::Unsupported;
use crate::fill::{FillDirection, FillMode, FillOutlook, FilledDown, plan_fill_down};
use crate::fill_formats::{SourceFormat, WrittenLine, is_dollar_amount};
use crate::fill_moments::Moments;
use crate::fonts::underline_of;
use crate::ignored_errors::{IgnoreOp, IgnoredNumbers};
use crate::inputs_plan::{holds_fixed_array, plan_inputs};
use crate::model::{
    CachedModel, HistoryStep, content_cells_within, for_each_within, position, walk_within,
};
use crate::number_text::{
    Affix, ENGLISH, ParsedNumber, Separators, SkipReason, is_ambiguous_text, parse_number_text,
    skip_reason,
};
use crate::paste_operation::{self, Loss, MathPaste, MathPasted};
use crate::paste_special::{self, Blanks, Orientation, PasteContent};
use crate::range_set::RangeSet;
use crate::rectangles::covering_rectangles;
use crate::row_moves::RowMoves;
use crate::save::{Asked, History, ModelData, SaveSnapshot, SaveTarget};
use crate::saved::{FileOnDisk, KnownFile, SavedSlot};
use crate::shared_copies::FilledFormat;
use crate::sheet_elements::{Followed, NotesShown, NotesState, Relationships};
use crate::sheet_settings::{Carried, SheetSettings, color_key};
use crate::shown_cells::UNREADABLE_CELL;
use crate::table_headers::tables_on;
use crate::table_shift::{SheetTables, build_sheet_tables, table_moves};
use crate::trace::DirectDependents;
use crate::typed_time::{TypedTime, read_csv_time};
use crate::unused_texts::TextLimits;
use crate::watch::Watch;
use crate::xlsx_read::ReadBeside;
use zenkai_types::{
    BorderColors, BorderPreset, CellNote, CellPos, CellStyle, CellView, ColIdx, ColumnSpan,
    ContentSpan, Contents, DefinedName, FilterList, FilterView, FontSize, HAlign, Language,
    LineAxis, LineChange, LineOp, LineSize, MAX_ROW_POINTS, NoteEdit, NotesDeleted, Range, Rgb,
    Rotation, RowIdx, SheetChange, SheetId, SheetInfo, SheetSizes, SheetVisibility, SheetZoom,
    ShownValues, StyleChange, VAlign, ValueKind,
};

const LOCALE: &str = "en";
pub const MAX_FILL_CELLS: u64 = 1_000_000;
// IronCalc's undo history keeps about 1.5 KB per styled cell (measured: 2.8M cells cost
// 4.3 GB, 6.4 GB peak on undo), so styling is capped by memory, not by what the sheet holds.
const STYLE_HISTORY_BYTES_PER_CELL: u64 = 1536;
const STYLE_HISTORY_BUDGET_BYTES: u64 = 1536 * 1024 * 1024;
pub(crate) const MAX_STYLED_CELLS: u64 = STYLE_HISTORY_BUDGET_BYTES / STYLE_HISTORY_BYTES_PER_CELL;
pub(crate) const LANGUAGE: &str = "en";
// Stored heights are in points, which give Excel's pixels; widths are in `column_units`.
const PIXELS_PER_POINT: f64 = 4.0 / 3.0;
// IronCalc's setter takes its own pixels: the stored width times this factor.
const COLUMN_WIDTH_FACTOR: f64 = 9.0;
// And its row height setter takes points times this factor.
const ROW_HEIGHT_FACTOR: f64 = 1.5625;
// Excel's own limit for a number format code.
pub(crate) const MAX_FORMAT_CODE: usize = 255;

fn whole_lines(range: Range) -> bool {
    (range.start.row == RowIdx::default() && range.end.row == RowIdx::LAST)
        || (range.start.col == ColIdx::default() && range.end.col == ColIdx::LAST)
}

// IronCalc formats whole rows and columns as row and column styles, but any other range
// cell by cell; a huge partial range would run for minutes.
fn check_border_range(range: Range) -> Result<(), EngineError> {
    if !whole_lines(range) && range.cell_count() > MAX_FILL_CELLS {
        return Err(EngineError::StyleTooManyCells);
    }
    Ok(())
}

fn check_format_code(code: &str) -> Result<(), EngineError> {
    if code.chars().count() > MAX_FORMAT_CODE {
        return Err(EngineError::FormatCodeTooLong);
    }
    Ok(())
}

// What converting a range of text numbers did, for the result notice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NumberTextOutcome {
    pub converted: u64,
    pub kept_zeros: u64,
    pub kept_long: u64,
    pub ambiguous: u64,
    pub merged: u64,
    pub hidden: bool,
}

impl NumberTextOutcome {
    pub fn skipped(&self) -> u64 {
        self.kept_zeros + self.kept_long + self.ambiguous + self.merged
    }
}

// The flagged cells of a range a scan found, with the canonical input each
// converts through, and the counts the scan already skipped.
#[derive(Clone, Debug, Default)]
pub struct NumberTextScan {
    pub cells: Vec<(CellPos, String)>,
    pub kept_zeros: u64,
    pub kept_long: u64,
    pub ambiguous: u64,
    pub merged: u64,
    pub hidden: bool,
}

pub trait Engine: Send {
    fn sheets(&self) -> Vec<SheetInfo>;
    fn cell(&self, sheet: SheetId, pos: CellPos) -> CellView;
    fn input(&self, sheet: SheetId, pos: CellPos) -> String;
    fn contents(&self, sheet: SheetId) -> Result<impl Fn(CellPos) -> Contents + Sync, EngineError>;
    fn set_input(&mut self, sheet: SheetId, pos: CellPos, text: &str) -> Result<(), EngineError>;
    fn set_inputs(
        &mut self,
        sheet: SheetId,
        origin: CellPos,
        rows: &[Vec<String>],
    ) -> Result<(), EngineError>;
    fn clear(&mut self, sheet: SheetId, range: Range) -> Result<(), EngineError>;
    fn clear_formats(&mut self, sheet: SheetId, range: Range) -> Result<(), EngineError>;
    fn clear_all(&mut self, sheet: SheetId, range: Range) -> Result<(), EngineError>;
    fn fill(&mut self, sheet: SheetId, target: Range, down: bool) -> Result<(), EngineError>;
    fn extend(
        &mut self,
        sheet: SheetId,
        source: Range,
        target: Range,
        mode: FillMode,
    ) -> Result<(), EngineError>;
    fn fill_outlook(&self, sheet: SheetId, source: Range, direction: FillDirection) -> FillOutlook;
    fn fill_down_to_data(
        &mut self,
        sheet: SheetId,
        source: Range,
        mode: FillMode,
    ) -> Result<FilledDown, EngineError>;
    fn fill_with(
        &mut self,
        sheet: SheetId,
        from: CellPos,
        text: &str,
        range: Range,
    ) -> Result<(), EngineError>;
    fn sort(
        &mut self,
        sheet: SheetId,
        range: Range,
        key: ColIdx,
        descending: bool,
    ) -> Result<(), EngineError>;
    fn remove_duplicate_rows(
        &mut self,
        sheet: SheetId,
        range: Range,
        headers: HeaderRow,
        key_columns: &[ColIdx],
    ) -> Result<RemovedRows, EngineError>;
    // Whether the cell carries the number-stored-as-text flag: text that parses as a
    // number, holding no formula and with its error unignored.
    fn number_text_flag(&self, sheet: SheetId, pos: CellPos) -> bool;
    fn number_text_ignored(&self, sheet: SheetId, pos: CellPos) -> bool;
    // Converts every flagged cell of `range` to a number in one undo step, skipping
    // merged cells and text that would lose information. Hidden rows convert too.
    fn convert_number_text(
        &mut self,
        sheet: SheetId,
        range: Range,
    ) -> Result<NumberTextOutcome, EngineError>;
    // Collects the flagged cells of `range` for a conversion, stopping with
    // `Cancelled` at the next checkpoint when `cancel` is raised.
    fn scan_number_text(
        &self,
        sheet: SheetId,
        range: Range,
        cancel: &AtomicBool,
    ) -> Result<NumberTextScan, EngineError>;
    // Converts a scan in one undo step.
    fn apply_number_text(
        &mut self,
        sheet: SheetId,
        scan: &NumberTextScan,
    ) -> Result<NumberTextOutcome, EngineError>;
    // Every flagged cell of `range`, stopping with `Cancelled` at the next checkpoint when
    // `cancel` is raised. `ignore_number_text` applies it in one undo step.
    fn flagged_number_text(
        &self,
        sheet: SheetId,
        range: Range,
        cancel: &AtomicBool,
    ) -> Result<Vec<CellPos>, EngineError>;
    // Hides the flag on `cells`; `persistent` ignores are saved in the sheet's
    // ignoredErrors and mark the document modified, session ones last until reopen.
    fn ignore_number_text(
        &mut self,
        sheet: SheetId,
        cells: &[CellPos],
        persistent: bool,
    ) -> Result<usize, EngineError>;
    fn copy(&self, sheet: SheetId, range: Range) -> Result<Copied, EngineError>;
    fn paste(
        &mut self,
        sheet: SheetId,
        at: CellPos,
        copied: &Copied,
        cut: bool,
    ) -> Result<(), EngineError>;
    // Paste Special for a copy, never a cut: only the content kind asked for, the block
    // turned over when `orientation` says so. Formulas keep the target's own formats, and
    // formats keep the target's own content. A `target` that holds the block a whole number
    // of times is filled with it; any other takes it once from its first cell. Refuses a
    // block past the sheet edge. Returns the cells whose content it wrote.
    fn paste_special(
        &mut self,
        sheet: SheetId,
        target: Range,
        copied: &Copied,
        content: PasteContent,
        orientation: Orientation,
        blanks: Blanks,
    ) -> Result<Vec<Range>, EngineError>;
    // What a Paste Special with an operation would lose in `target`, before it writes.
    fn math_losses(
        &self,
        sheet: SheetId,
        target: Range,
        math: &MathPaste<'_>,
        cancel: &AtomicBool,
    ) -> Result<Vec<Loss>, EngineError>;
    // Paste Special with an operation, or Values with Skip blanks, over `target`, in one
    // undo step. It writes nothing, and says what it found instead, when its losses are not
    // the `approved` ones. A cancel stops it before anything is written.
    fn paste_math(
        &mut self,
        sheet: SheetId,
        target: Range,
        math: &MathPaste<'_>,
        approved: &[Loss],
        cancel: &AtomicBool,
    ) -> Result<MathPasted, EngineError>;
    fn apply_style(
        &mut self,
        sheet: SheetId,
        range: Range,
        change: StyleChange,
    ) -> Result<(), EngineError>;
    fn paint_format(
        &mut self,
        source_sheet: SheetId,
        source: Range,
        target_sheet: SheetId,
        target: Range,
    ) -> Result<Range, EngineError>;
    fn set_scattered_inputs(
        &mut self,
        sheet: SheetId,
        inputs: &[(CellPos, String)],
    ) -> Result<(), EngineError>;
    fn set_number_format(
        &mut self,
        sheet: SheetId,
        range: Range,
        code: &str,
    ) -> Result<(), EngineError>;
    fn set_rows_hidden(
        &mut self,
        sheet: SheetId,
        range: Range,
        hidden: bool,
    ) -> Result<(), EngineError>;
    fn set_columns_hidden(
        &mut self,
        sheet: SheetId,
        range: Range,
        hidden: bool,
    ) -> Result<(), EngineError>;
    fn undo(&mut self) -> Result<(), EngineError>;
    fn redo(&mut self) -> Result<(), EngineError>;
    fn sizes(&self, sheet: SheetId) -> SheetSizes;
    fn set_column_width(
        &mut self,
        sheet: SheetId,
        col: ColIdx,
        pixels: f32,
    ) -> Result<(), EngineError>;
    fn set_row_height(
        &mut self,
        sheet: SheetId,
        row: RowIdx,
        pixels: f32,
    ) -> Result<(), EngineError>;
    // Many rows or columns at once, in one undo step; the setters above scan the entries
    // for every line. A column run is `(first, last, pixels)`.
    fn set_row_heights(
        &mut self,
        sheet: SheetId,
        heights: &[(RowIdx, f32)],
    ) -> Result<(), EngineError>;
    // The heights the content needs, stored without the set-by-hand mark so a later fit can
    // change them. A row set by hand or hidden keeps its height; a taller row shows it.
    fn fit_row_heights(
        &mut self,
        sheet: SheetId,
        heights: &[(RowIdx, f32)],
    ) -> Result<(), EngineError>;
    fn set_column_widths(
        &mut self,
        sheet: SheetId,
        runs: &[(ColIdx, ColIdx, f32)],
    ) -> Result<(), EngineError>;
    // What the listed columns or rows measure, in the order given, without reading the
    // sizes of the whole sheet.
    fn column_sizes(&self, sheet: SheetId, cols: &[ColIdx]) -> Vec<LineSize>;
    fn row_sizes(&self, sheet: SheetId, rows: &[RowIdx]) -> Vec<LineSize>;
    // The size of every column or row of the sheet that has no entry of its own, as Excel
    // sets it for a whole-sheet selection. The pixels must be above zero. Rows that carry a
    // stored automatic height take it too, as Excel's rows do; rows and columns with a size
    // of their own are the caller's to set.
    fn set_default_column_width(&mut self, sheet: SheetId, pixels: f32) -> Result<(), EngineError>;
    fn set_default_row_height(&mut self, sheet: SheetId, pixels: f32) -> Result<(), EngineError>;
    fn frozen(&self, sheet: SheetId) -> (u32, u16);
    fn set_frozen(&mut self, sheet: SheetId, rows: u32, cols: u16) -> Result<(), EngineError>;
    fn gridlines_shown(&self, sheet: SheetId) -> bool;
    fn set_gridlines_shown(&mut self, sheet: SheetId, shown: bool) -> Result<(), EngineError>;
    fn headings_shown(&self, sheet: SheetId) -> bool;
    fn set_headings_shown(&mut self, sheet: SheetId, shown: bool) -> Result<(), EngineError>;
    fn insert_rows(&mut self, sheet: SheetId, at: RowIdx, count: u32) -> Result<(), EngineError>;
    fn delete_rows(&mut self, sheet: SheetId, at: RowIdx, count: u32) -> Result<(), EngineError>;
    fn insert_columns(&mut self, sheet: SheetId, at: ColIdx, count: u16)
    -> Result<(), EngineError>;
    fn delete_columns(&mut self, sheet: SheetId, at: ColIdx, count: u16)
    -> Result<(), EngineError>;
    fn merged(&self, sheet: SheetId) -> Vec<Range>;
    fn cell_notes(&self, sheet: SheetId) -> Result<Arc<[CellNote]>, EngineError>;
    fn delete_notes(
        &mut self,
        sheet: SheetId,
        areas: &[Range],
    ) -> Result<NotesDeleted, EngineError>;
    fn set_note_text(
        &mut self,
        sheet: SheetId,
        at: CellPos,
        text: &str,
    ) -> Result<NoteEdit, EngineError>;
    fn add_note(
        &mut self,
        sheet: SheetId,
        at: CellPos,
        author: Option<&str>,
        text: &str,
    ) -> Result<(), EngineError>;
    fn used_end(&self, sheet: SheetId) -> CellPos;
    fn defined_names(&self) -> Vec<DefinedName>;
    fn direct_precedents(&self, sheet: SheetId, pos: CellPos) -> Vec<(SheetId, Range)>;
    fn direct_dependents(&self, sheet: SheetId, pos: CellPos) -> DirectDependents;
    fn unknown_functions(&self) -> &[String];
    fn unparsed_formulas(&self) -> usize;
    fn data_tables(&self) -> usize;
    // The rules of lowest priority, whose formats would take too much memory to show.
    fn conditional_formatting_rules_left_out(&self) -> usize;
    fn filled_cells(&self, sheet: SheetId) -> Vec<CellPos>;
    // The first `limit` filled cells inside `range`, by row; the rest of the sheet is not read.
    fn filled_cells_within(&self, sheet: SheetId, range: Range, limit: usize) -> Vec<CellPos>;
    fn add_sheet(&mut self) -> Result<SheetId, EngineError>;
    fn duplicate_sheet(&mut self, sheet: SheetId) -> Result<(), EngineError>;
    fn rename_sheet(&mut self, sheet: SheetId, name: &str) -> Result<(), EngineError>;
    fn delete_sheet(&mut self, sheet: SheetId) -> Result<(), EngineError>;
    fn move_sheet(&mut self, sheet: SheetId, to: u32) -> Result<(), EngineError>;
    fn set_sheet_color(&mut self, sheet: SheetId, color: Option<Rgb>) -> Result<(), EngineError>;
    fn hide_sheet(&mut self, sheet: SheetId) -> Result<(), EngineError>;
    fn unhide_sheets(&mut self, sheets: &[SheetId]) -> Result<(), EngineError>;
    fn to_xlsx(&self) -> Result<Vec<u8>, EngineError>;
    fn auto_filter(&self, sheet: SheetId) -> Option<FilterView>;
    fn toggle_auto_filter(&mut self, sheet: SheetId, range: Range) -> Result<(), EngineError>;
    fn filter_values(
        &self,
        sheet: SheetId,
        col: ColIdx,
        search: &str,
    ) -> Result<FilterList, EngineError>;
    fn set_column_filter(
        &mut self,
        sheet: SheetId,
        col: ColIdx,
        shown: Option<ShownValues>,
    ) -> Result<(), EngineError>;
    fn clear_filters(&mut self, sheet: SheetId) -> Result<(), EngineError>;
    fn sort_filter(
        &mut self,
        sheet: SheetId,
        col: ColIdx,
        descending: bool,
    ) -> Result<(), EngineError>;
}

// What becomes of the formulas naming a table that leaves the parser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DroppedTables {
    // Right after a row or column edit every formula still reads the cells it read, which a
    // formula naming a table the edit dropped keeps as ranges.
    KeepTheirReads,
    // The parser may hold tables formulas no longer read, as right after a load, which
    // knows every table of the file: a formula naming a dropped one stays unresolved.
    Unresolved,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SheetChangeCause {
    #[default]
    Command,
    Undo,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SheetSnapshot {
    pub(crate) id: u32,
    pub(crate) name: String,
    state: ironcalc::base::types::SheetState,
    color: String,
}

pub struct Workbook {
    pub(crate) model: CachedModel,
    pub(crate) carried: Carried,
    pub(crate) saved: SavedSlot,
    // What the file held when it was opened, for a save that knows nothing newer.
    pub(crate) opened: Vec<Unsupported>,
    // Whether the last edit that changed the sheet list was a command or an undo.
    pub(crate) last_sheet_change: SheetChangeCause,
    // Shared with what a hibernated workbook keeps, so resting copies nothing.
    pub(crate) ignored: Arc<IgnoredNumbers>,
    // The undo depth of a command that a later edit may still take back.
    pub(crate) held_step: Option<usize>,
    pub(crate) number_separators: Separators,
    pub(crate) display_language: Language,
}

// What a copy produced: the text Excel and other apps understand, plus the engine's
// own payload so a paste inside Zenkai keeps formulas (shifted) and styles.
#[derive(Clone, Debug)]
pub struct Copied {
    pub text: String,
    pub(crate) payload: serde_json::Value,
    pub(crate) styled: bool,
    // The whole rows or columns asked for, of which the payload holds the used part.
    pub(crate) lines: Option<Range>,
}

pub(crate) fn is_whole_lines(range: Range) -> bool {
    range.rows() == zenkai_types::MAX_ROWS || range.cols() == zenkai_types::MAX_COLS
}

pub(crate) fn select(
    model: &mut UserModel<'static>,
    sheet: SheetId,
    range: Range,
) -> Result<(), EngineError> {
    model.set_selected_sheet(sheet.0).map_err(rejected)?;
    model
        .set_selected_cell(row_i32(range.start.row), col_i32(range.start.col))
        .map_err(rejected)?;
    model
        .set_selected_range(
            row_i32(range.start.row),
            col_i32(range.start.col),
            row_i32(range.end.row),
            col_i32(range.end.col),
        )
        .map_err(rejected)
}

// Typed, pasted and imported text reaches the engine parser without going through
// the file preflight, so formulas get the same limits here.
pub(crate) fn check_input(text: &str) -> Result<(), EngineError> {
    check_formula_size(text)?;
    // As Excel: entered, the formula of a data table would take the place of the table.
    if text.starts_with('=') && calls_table(text) {
        return Err(EngineError::DataTableFunction);
    }
    Ok(())
}

// For a formula that is already in a file or in a cell, which can have any function.
pub(crate) fn check_formula_size(text: &str) -> Result<(), EngineError> {
    // The engine, like Excel, turns "+1+2" and "-1+2" into formulas too.
    if text.starts_with(['=', '+', '-']) {
        zenkai_xlsx_reader::limits::check_formula_text(text)?;
    }
    Ok(())
}

pub(crate) fn read_book(bytes: &[u8], name: &str) -> Result<LoadedWorkbook, EngineError> {
    let strings =
        zenkai_xlsx_reader::importer_strings(bytes).map_err(crate::xlsx_read::engine_error)?;
    let rich_errors =
        zenkai_xlsx_reader::importer_rich_errors(bytes).map_err(crate::xlsx_read::engine_error)?;
    load_from_xlsx_bytes_reporting(
        bytes,
        strings,
        rich_errors.as_ref(),
        name,
        LOCALE,
        timezone(),
    )
    .map_err(read_error)
}

fn read_error(error: ironcalc::error::XlsxError) -> EngineError {
    match error {
        ironcalc::error::XlsxError::Workbook(message)
            if message.starts_with(ironcalc::base::open_budget::BUDGET_REFUSAL_PREFIX) =>
        {
            EngineError::TooLarge(message)
        }
        ironcalc::error::XlsxError::Workbook(message)
            if message.starts_with(ironcalc::base::open_budget::ARRAY_CAP_REFUSAL_PREFIX) =>
        {
            EngineError::refused(message)
        }
        other => EngineError::InvalidFile(format!("{other:?}")),
    }
}

pub(crate) fn read_book_fast(
    bytes: &[u8],
    name: &str,
    inspect: &zenkai_xlsx_reader::Inspect<'_>,
) -> Result<zenkai_xlsx_reader::OpenedBook, zenkai_xlsx_reader::ReadError> {
    zenkai_xlsx_reader::read_xlsx(bytes, name, LOCALE, timezone(), inspect)
}

pub(crate) fn read_book_streaming(
    path: &std::path::Path,
    name: &str,
    inspect: &zenkai_xlsx_reader::Inspect<'_>,
    cancel: &std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<zenkai_xlsx_reader::OpenedBook, zenkai_xlsx_reader::ReadError> {
    zenkai_xlsx_reader::read_xlsx_file_cancellable(path, name, LOCALE, timezone(), inspect, cancel)
}

// TODAY() and NOW() must follow the user clock, as in Excel.
fn default_style_with_format(model: &mut Model<'_>, format: &str) -> Result<i32, EngineError> {
    let mut style = model.get_style_for_cell(0, 1, 1).map_err(rejected)?;
    style.num_fmt = format.to_string();
    let styles = &mut model.workbook.styles;
    Ok(styles
        .get_style_index(&style)
        .unwrap_or_else(|| styles.create_new_style(&style)))
}

fn timezone() -> &'static str {
    static TIMEZONE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TIMEZONE.get_or_init(|| {
        iana_time_zone::get_timezone()
            .ok()
            .filter(|tz| ironcalc::base::Model::new_empty("probe", LOCALE, tz, LANGUAGE).is_ok())
            .unwrap_or_else(|| "UTC".to_string())
    })
}

fn recalc_mode(model: &UserModel<'static>) -> RecalcMode {
    match model.get_model().last_recalculation() {
        Recalculation::Full => RecalcMode::Full,
        Recalculation::Incremental => RecalcMode::Incremental,
    }
}

fn profiled(
    model: &mut UserModel<'static>,
    change: impl FnOnce(&mut UserModel<'static>) -> Result<(), String>,
) -> Result<EditProfile, String> {
    model.pause_evaluation();
    let started = Instant::now();
    let changed = change(model);
    let edit = started.elapsed();
    model.resume_evaluation();
    let started = Instant::now();
    model.evaluate();
    let recalculation = started.elapsed();
    let mode = recalc_mode(model);
    changed.map(|()| EditProfile {
        edit,
        recalculation,
        mode,
        warm_used_areas: Duration::ZERO,
    })
}

pub(crate) fn rejected(message: impl ToString) -> EngineError {
    EngineError::of_model(message.to_string())
}

// The heights IronCalc (16) and the reader (14.5, a row the file gives no height) store for
// rows nobody sized say nothing about their content, so they never show.
const UNSIZED_ROW_POINTS: [f64; 2] = [16.0, 14.5];
const AUTOMATIC_SHOWN_ABOVE_PIXELS: f32 = 2.0;

fn shows_automatic(points: f64, default_pixels: f32) -> bool {
    !UNSIZED_ROW_POINTS.contains(&points)
        && row_pixels(points) >= default_pixels + AUTOMATIC_SHOWN_ABOVE_PIXELS
}

// A file can say anything: what is not a height is hidden, and what is too tall is the
// tallest row.
pub(crate) fn row_pixels(points: f64) -> f32 {
    if !points.is_finite() || points <= 0.0 {
        return 0.0;
    }
    (points.min(MAX_ROW_POINTS) * PIXELS_PER_POINT).round() as f32
}

// IronCalc's row height for `pixels`: Excel's tallest row is 409.5 points, and what is not
// a size maps to zero.
fn height_of(pixels: f32) -> f64 {
    let pixels = if pixels.is_finite() {
        f64::from(pixels)
    } else {
        0.0
    };
    (pixels / PIXELS_PER_POINT).clamp(0.0, MAX_ROW_POINTS) * ROW_HEIGHT_FACTOR
}

const MAX_COL_NUMBER: i32 = zenkai_types::MAX_COLS as i32;

// An entry kept for its style alone carries IronCalc's default width or `by_default`, the
// stored default of the sheet, without customWidth, and draws at the sheet's width.
fn follows_default(col: &ironcalc::base::types::Col, by_default: f64) -> bool {
    col.has_default_width() || !col.custom_width && col.width == by_default
}

// Any other stored width is the file's or the user's. `None` is no size of its own.
fn own_width(col: &ironcalc::base::types::Col, by_default: f64) -> Option<f32> {
    if col.hidden {
        Some(0.0)
    } else if follows_default(col, by_default) {
        None
    } else {
        Some(column_units::pixels_of(col.width))
    }
}

// A default that rounds to no pixel would hide every line, which a sheet default never does.
fn visible_pixels(pixels: f32) -> Result<f64, EngineError> {
    if pixels.is_finite() && pixels.round() >= 1.0 {
        Ok(f64::from(pixels))
    } else {
        Err(rejected(format!("{pixels} is not a size a line can have")))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FailedStep {
    KeepsWritten,
    TakenBack,
}

impl Workbook {
    // What filling `range` with `text` from the cell `from` writes in each cell.
    pub(crate) fn extended_inputs(
        &mut self,
        sheet: SheetId,
        from: CellPos,
        text: &str,
        range: Range,
    ) -> Result<Vec<Vec<String>>, EngineError> {
        // Refused before anything is written, so a huge selection leaves no partial edit.
        if range.cell_count() > MAX_FILL_CELLS {
            return Err(EngineError::FillTooManyCells);
        }
        // The typed text is extended, not the cell it would produce, so a date, a percent
        // or quoted text fills as typed, as in Excel.
        let source = CellReferenceIndex {
            sheet: sheet.0,
            row: row_i32(from.row),
            column: col_i32(from.col),
        };
        self.model.select_without_invalidation(|model| {
            (range.start.row.get()..=range.end.row.get())
                .map(|row| {
                    (range.start.col.get()..=range.end.col.get())
                        .map(|col| {
                            let target = CellReferenceIndex {
                                sheet: sheet.0,
                                row: row as i32 + 1,
                                column: i32::from(col) + 1,
                            };
                            model
                                .extend_copied_value(text, &source, &target)
                                .map_err(rejected)
                        })
                        .collect::<Result<Vec<_>, _>>()
                })
                .collect::<Result<Vec<_>, _>>()
        })
    }

    // `rows` into `range` but for the rows a filter hides, as one undo step.
    pub(crate) fn fill_rows(
        &mut self,
        sheet: SheetId,
        range: Range,
        rows: &[Vec<String>],
        skipped: &HashSet<u32>,
    ) -> Result<(), EngineError> {
        self.naming_headers(sheet, &[range], |book| {
            if skipped.is_empty() {
                return book.set_inputs(sheet, range.start, rows);
            }
            let runs = crate::auto_filter::rows_around(range, skipped);
            book.as_one_undo_step_or_nothing(|book| {
                runs.iter().try_for_each(|(first, last)| {
                    let offset = (first.get() - range.start.row.get()) as usize;
                    let count = (last.get() - first.get()) as usize + 1;
                    book.set_inputs(
                        sheet,
                        CellPos::new(*first, range.start.col),
                        &rows[offset..offset + count],
                    )
                })
            })
        })
    }

    // What a column and a row with no size of their own measure, when the sheet says.
    fn default_sizes_of(
        &self,
        ws: &ironcalc::base::types::Worksheet,
    ) -> (Option<f32>, Option<f32>) {
        let settings = self.carried.get(ws.sheet_id);
        let column = ws
            .default_sizes
            .column_width
            .or_else(|| settings.and_then(SheetSettings::file_column_width))
            .map(column_units::pixels_of)
            .filter(|pixels| *pixels > 0.0);
        let row = ws
            .default_sizes
            .row_height
            .or_else(|| settings.and_then(SheetSettings::file_row_height))
            .map(row_pixels)
            .filter(|pixels| *pixels > 0.0);
        (column, row)
    }

    // The width, as a file stores it, of a column with no entry of its own.
    pub(crate) fn stored_default_width(&self, ws: &ironcalc::base::types::Worksheet) -> f64 {
        ws.default_sizes
            .column_width
            .or_else(|| {
                self.carried
                    .get(ws.sheet_id)
                    .and_then(SheetSettings::file_column_width)
            })
            .unwrap_or_else(|| {
                column_units::default_stored_width(column_units::DEFAULT_BASE_CHARACTERS)
            })
    }

    fn change_default_sizes(
        &mut self,
        sheet: SheetId,
        change: impl FnOnce(&mut DefaultSizes),
    ) -> Result<(), EngineError> {
        self.model
            .edit_keeping_cells(|model| {
                let mut sizes = model.get_default_sizes(sheet.0)?;
                change(&mut sizes);
                model.set_default_sizes(sheet.0, sizes)
            })
            .map_err(rejected)
            .inspect(|()| self.model.count_style_edit())
    }

    // The sheet is looked up once so a scan over thousands of cells only pays the cell
    // lookups.
    fn cell_lookup<'a>(
        &'a self,
        sheet: SheetId,
    ) -> Result<impl Fn(CellPos) -> Option<&'a Cell> + Sync + 'a, EngineError> {
        let sheet_data = &self
            .model
            .get_model()
            .workbook
            .worksheet(sheet.0)
            .map_err(|_| EngineError::UnknownSheet(sheet))?
            .sheet_data;
        Ok(move |pos: CellPos| sheet_data.get(row_i32(pos.row), col_i32(pos.col)))
    }
}

pub(crate) fn row_i32(row: RowIdx) -> i32 {
    row.get() as i32 + 1
}

pub(crate) fn col_i32(col: ColIdx) -> i32 {
    i32::from(col.get()) + 1
}

pub(crate) fn contents_of(cell: &Cell) -> Contents {
    match cell {
        Cell::EmptyCell { .. } => Contents::Empty,
        Cell::NumberCell { v, .. } => Contents::Number(*v),
        Cell::SpillCell(spill) => match spill.v {
            SpillValue::Number(v) => Contents::Number(v),
            _ => Contents::NonNumeric,
        },
        cell => match cell.formula_value().and_then(FormulaValue::number) {
            Some(v) => Contents::Number(v),
            None => Contents::NonNumeric,
        },
    }
}

// Rows of one length written as one engine paste. The engine's TSV reader drops records
// whose width differs from the first, so a block of rows of mixed lengths is pasted as
// one run per length, never padded: padding a wide row's block makes the work follow the
// area, not the fields in it.
pub(crate) fn paste_run(
    model: &mut UserModel<'static>,
    sheet: SheetId,
    origin: CellPos,
    rows: &[Vec<String>],
) -> Result<(), EngineError> {
    let width = rows[0].len();
    let mut writer = csv::WriterBuilder::new()
        .delimiter(b'\t')
        .from_writer(Vec::new());
    for row in rows {
        writer
            .write_record(row)
            .map_err(|e| rejected(e.to_string()))?;
    }
    let tsv = writer
        .into_inner()
        .map_err(|e| rejected(e.to_string()))
        .and_then(|bytes| String::from_utf8(bytes).map_err(|e| rejected(e.to_string())))?;
    let area = Area {
        sheet: sheet.0,
        row: row_i32(origin.row),
        column: col_i32(origin.col),
        width: i32::try_from(width).map_err(|e| rejected(e.to_string()))?,
        height: i32::try_from(rows.len()).map_err(|e| rejected(e.to_string()))?,
    };
    let end = CellPos::new(
        origin.row.offset(rows.len() as i64 - 1),
        origin.col.offset(width as i64 - 1),
    );
    select(model, sheet, Range::new(origin, end))?;
    model.paste_csv_string(&area, &tsv).map_err(rejected)
}

pub(crate) fn area(sheet: SheetId, range: Range) -> Area {
    Area {
        sheet: sheet.0,
        row: row_i32(range.start.row),
        column: col_i32(range.start.col),
        width: i32::from(range.cols()),
        height: range.rows() as i32,
    }
}

fn bounding_range(cells: impl IntoIterator<Item = CellPos>) -> Range {
    let mut start = CellPos::new(RowIdx::LAST, ColIdx::LAST);
    let mut end = CellPos::default();
    for pos in cells {
        start = CellPos::new(start.row.min(pos.row), start.col.min(pos.col));
        end = CellPos::new(end.row.max(pos.row), end.col.max(pos.col));
    }
    Range::new(start, end)
}

pub fn tiled_extent(target_len: u32, source_len: u32) -> u32 {
    if target_len >= source_len && target_len.is_multiple_of(source_len) {
        target_len
    } else {
        source_len
    }
}

pub fn tiled_range(source: Range, target: Range) -> Option<Range> {
    let rows = tiled_extent(target.rows(), source.rows());
    let cols = tiled_extent(u32::from(target.cols()), u32::from(source.cols()));
    let end_row = u64::from(target.start.row.get()) + u64::from(rows) - 1;
    let end_col = u64::from(target.start.col.get()) + u64::from(cols) - 1;
    if end_row >= u64::from(zenkai_types::MAX_ROWS) || end_col >= u64::from(zenkai_types::MAX_COLS)
    {
        return None;
    }
    Some(Range::new(
        target.start,
        CellPos::new(
            RowIdx::clamped(end_row as i64),
            ColIdx::clamped(end_col as i64),
        ),
    ))
}

fn same_entry<T: PartialEq>(items: &[T], a: i32, b: i32) -> bool {
    if a == b {
        return true;
    }
    let entry = |id: i32| usize::try_from(id).ok().and_then(|index| items.get(index));
    entry(a)
        .zip(entry(b))
        .is_some_and(|(left, right)| left == right)
}

// The Text format `@` and quote prefix are how a CSV Text column stores its strings, not
// formatting that saving back to CSV would lose.
fn style_is_beyond_text_format(styles: &ironcalc::base::types::Styles, style_id: i32) -> bool {
    if style_id == 0 {
        return false;
    }
    let Some(default_xf) = styles.cell_xfs.first() else {
        return true;
    };
    let Some(xf) = usize::try_from(style_id)
        .ok()
        .and_then(|index| styles.cell_xfs.get(index))
    else {
        return true;
    };
    if xf.alignment != default_xf.alignment
        || !same_entry(&styles.fonts, xf.font_id, default_xf.font_id)
        || !same_entry(&styles.fills, xf.fill_id, default_xf.fill_id)
        || !same_entry(&styles.borders, xf.border_id, default_xf.border_id)
    {
        return true;
    }
    if xf.num_fmt_id == default_xf.num_fmt_id {
        return false;
    }
    let code = ironcalc::base::number_format::get_num_fmt_str(xf.num_fmt_id, &styles.num_fmts);
    code != "@"
        && code
            != ironcalc::base::number_format::get_num_fmt_str(
                default_xf.num_fmt_id,
                &styles.num_fmts,
            )
}

impl Workbook {
    // What a command wrote or cleared, for a save over a CSV to know which cells are the
    // user's. Logged before the write: a command that fails leaves a cell marked that was not
    // changed, which is written as shown, never lost.
    pub(crate) fn log_content(&mut self, sheet: SheetId, range: Range) {
        self.forget_ignores(sheet, &RangeSet::of([range]));
        self.log_bookkeeping(sheet, range);
    }

    pub(crate) fn forget_ignores(&mut self, sheet: SheetId, cells: &RangeSet) {
        if let Some(id) = self.sheet_key(sheet)
            && Arc::make_mut(&mut self.ignored).forget(id, cells, self.model.undo_depth())
        {
            self.write_ignored_xml(id);
        }
    }

    // The skipped rows of `range` keep what they hold, their ignores too.
    fn forget_shown_ignores(&mut self, sheet: SheetId, range: Range, skipped: &HashSet<u32>) {
        let shown = if skipped.is_empty() {
            RangeSet::of([range])
        } else {
            let runs = crate::auto_filter::rows_around(range, skipped);
            RangeSet::of(runs.into_iter().map(|(first, last)| {
                Range::new(
                    CellPos::new(first, range.start.col),
                    CellPos::new(last, range.end.col),
                )
            }))
        };
        self.forget_ignores(sheet, &shown);
    }

    // Outside an edit group each cell is written by its own step.
    pub(crate) fn forget_scattered_ignores(&mut self, sheet: SheetId, cells: &[CellPos]) {
        if !self
            .sheet_key(sheet)
            .is_some_and(|id| self.ignored.holds_any(id))
        {
            return;
        }
        if self.model.is_edit_group_open() {
            let cells = RangeSet::of(cells.iter().copied().map(Range::single));
            self.forget_ignores(sheet, &cells);
        } else if let Some(id) = self.sheet_key(sheet)
            && Arc::make_mut(&mut self.ignored).forget_each(id, cells, self.model.undo_depth())
        {
            self.write_ignored_xml(id);
        }
    }

    fn settle_step(&mut self) {
        if self.model.is_edit_group_open() {
            return;
        }
        if !self.model.can_redo() {
            self.carried.redo_emptied();
        }
        for id in Arc::make_mut(&mut self.ignored).settle(self.model.undo_depth()) {
            self.write_ignored_xml(id);
        }
        self.weigh_step(HistoryStep::Undo);
        self.forget_dropped_steps();
    }

    // Ignores are forgotten before their cells are written, so every command that forgets
    // them ends here: a write that failed or made no step gets them back.
    pub(crate) fn settled<T>(&mut self, written: Result<T, EngineError>) -> Result<T, EngineError> {
        self.settle_step();
        written
    }

    // Records a change without re-flagging: the ignore and convert bookkeeping keep
    // the sets they hold, while content edits above clear what they cover.
    pub(crate) fn log_bookkeeping(&mut self, sheet: SheetId, range: Range) {
        match self.sheet_key(sheet) {
            Some(key) => self
                .model
                .record_change(key, SheetChange::Content(ContentSpan::of(range))),
            None => self.model.record_unknown(),
        }
    }

    pub(crate) fn cell_text(&self, sheet: SheetId, pos: CellPos) -> Option<String> {
        let model = self.model.get_model();
        let cell = model
            .workbook
            .worksheet(sheet.0)
            .ok()?
            .sheet_data
            .get(row_i32(pos.row), col_i32(pos.col))?;
        let Cell::SharedString { si, .. } = cell else {
            return None;
        };
        model
            .workbook
            .shared_strings
            .get(usize::try_from(*si).ok()?)
            .cloned()
    }

    // The parsed number a flagged cell holds: shared-string text that parses, holding
    // no formula and with its error unignored. The same parser decides as typing
    // into a cell does, except that parenthesized negatives count as numbers too.
    fn number_text_at(&self, sheet: SheetId, pos: CellPos) -> Option<ParsedNumber> {
        let text = self.cell_text(sheet, pos)?;
        if self.ignored.is_ignored(self.sheet_key(sheet)?, pos) {
            return None;
        }
        parse_number_text(&text, self.number_separators)
    }

    // Writes every canonical input as one undo step, resetting a Text format first
    // so the number does not turn back into text on the next edit.
    fn convert_cells(
        &mut self,
        sheet: SheetId,
        cells: &[(CellPos, String)],
    ) -> Result<(), EngineError> {
        self.model
            .edit_keeping_cells(|model| model.begin_edit_group().map_err(rejected))?;
        let applied = cells.iter().try_for_each(|(pos, canonical)| {
            let model = &mut *self.model;
            let reset = model
                .get_cell_style(sheet.0, row_i32(pos.row), col_i32(pos.col))
                .map(|style| style.num_fmt == "@")
                .unwrap_or(false);
            if reset {
                model
                    .update_range_style(&area(sheet, Range::single(*pos)), "num_fmt", "General")
                    .map_err(rejected)?;
            }
            model
                .set_user_input(sheet.0, row_i32(pos.row), col_i32(pos.col), canonical)
                .map_err(rejected)
        });
        let ended = self
            .model
            .edit_keeping_cells(|model| model.end_edit_group().map_err(rejected));
        applied.and(ended)
    }

    fn unconverted_cells(&self, sheet: SheetId, cells: &[CellPos]) -> Vec<CellPos> {
        let model = self.model.get_model();
        let Ok(ws) = model.workbook.worksheet(sheet.0) else {
            return cells.to_vec();
        };
        cells
            .iter()
            .copied()
            .filter(|pos| {
                !matches!(
                    ws.sheet_data.get(row_i32(pos.row), col_i32(pos.col)),
                    Some(Cell::NumberCell { .. })
                )
            })
            .collect()
    }

    fn ignore_replayed(&mut self, op: &IgnoreOp) {
        if op.persistent
            && let Some(range) = op.ranges.hull()
        {
            self.log_bookkeeping(op.sheet, range);
            self.rebuild_ignored_xml(op.sheet);
        }
    }

    fn rebuild_ignored_xml(&mut self, sheet: SheetId) {
        if let Some(id) = self.sheet_key(sheet) {
            self.write_ignored_xml(id);
        }
    }

    fn write_ignored_xml(&mut self, id: u32) {
        let sqref = self.ignored.sqref_for(id);
        self.carried
            .set_number_text_ignores(id, (!sqref.is_empty()).then_some(&sqref));
    }

    fn log_lines(&mut self, sheet: SheetId, op: LineOp) {
        match self.sheet_key(sheet) {
            Some(key) => self.model.record_change(key, SheetChange::Lines(op)),
            None => self.model.record_unknown(),
        }
    }

    // Whether copying cells of `range` carries a style, resolved as IronCalc's copy resolves it:
    // the cell's own, else its row's or column's. A style counts when it differs from the
    // workbook's default beyond `@` and quote prefix. Cheap: one look per distinct style, and a
    // sheet that cannot be read counts as styled.
    pub(crate) fn range_has_style(&self, sheet: SheetId, range: Range) -> bool {
        const MOST_STYLES_COMPARED: usize = 64;
        let model = self.model.get_model();
        let Ok(worksheet) = model.workbook.worksheet(sheet.0) else {
            return true;
        };
        let styles = &model.workbook.styles;
        if self.model.sheet_has_line_styles(sheet) {
            let (first_row, last_row) = (row_i32(range.start.row), row_i32(range.end.row));
            let (first_col, last_col) = (col_i32(range.start.col), col_i32(range.end.col));
            let styled_row = worksheet
                .row_entries_in(first_row, last_row)
                .iter()
                .any(|row| row.custom_format && style_is_beyond_text_format(styles, row.s));
            let styled_column = worksheet.cols.iter().any(|col| {
                col.min <= last_col
                    && col.max >= first_col
                    && col
                        .style
                        .is_some_and(|style| style_is_beyond_text_format(styles, style))
            });
            if styled_row || styled_column {
                return true;
            }
        }
        let mut seen: Vec<i32> = Vec::new();
        for_each_within(&worksheet.sheet_data, range, |_, _, cell| {
            let style = cell.get_style();
            if seen.len() <= MOST_STYLES_COMPARED && !seen.contains(&style) {
                seen.push(style);
            }
        });
        if seen.len() > MOST_STYLES_COMPARED {
            return true;
        }
        seen.iter()
            .any(|&style| style_is_beyond_text_format(styles, style))
    }

    // What a fill takes of a cell: as `input`, but the value of a cell of a data table.
    pub(crate) fn copied_input(&self, sheet: SheetId, pos: CellPos) -> String {
        self.model
            .get_model()
            .get_copied_cell_content(sheet.0, row_i32(pos.row), col_i32(pos.col))
            .unwrap_or_default()
    }

    // Whether each line shares its source formula is settled here and every other line's
    // texts are built, all before a fill opens its undo step, so a cancel seen by `watch`
    // leaves nothing written.
    fn prepare_lines(
        &self,
        sheet: SheetId,
        lines: Vec<(Option<Range>, Range)>,
        text_at: &TextAt,
        watch: &mut Watch,
    ) -> Result<Vec<PreparedLine>, EngineError> {
        let _span = tracing::info_span!("fill_prepare").entered();
        let mut prepared = PreparedLines::default();
        for (source, line) in lines {
            let shared = match source {
                Some(source) => self.shared_line(sheet, source, line)?,
                None => None,
            };
            match shared {
                Some(shared) => {
                    watch.tick(line.cell_count())?;
                    let with = match &shared {
                        PreparedLine::Shared { source, line } if line.rows() == 1 => {
                            self.filled_with(sheet, *source, *line)
                        }
                        _ => None,
                    };
                    prepared.push(shared, with);
                }
                None => {
                    let model = self.model.get_model();
                    let rows = line_rows(model, line, text_at, || watch.tick(1))?;
                    let source = source.map(|source| source.start);
                    prepared.push(PreparedLine::Texts { source, line, rows }, None);
                }
            }
        }
        watch.flush()?;
        Ok(prepared.lines)
    }

    // `line` filled with the formulas of `source` as they are stored, when every cell can hold
    // them so.
    fn shared_line(
        &self,
        sheet: SheetId,
        source: Range,
        line: Range,
    ) -> Result<Option<PreparedLine>, EngineError> {
        let target = area(sheet, line);
        let shared = if source.cell_count() == 1 {
            let source = source.start;
            self.model
                .can_fill_formula((row_i32(source.row), col_i32(source.col)), &target)
                .map(|fills| fills.then_some(PreparedLine::Shared { source, line }))
        } else {
            self.model
                .can_repeat_formulas(&area(sheet, source), &target)
                .map(|repeats| repeats.then_some(PreparedLine::Repeated { source, line }))
        };
        shared.map_err(rejected)
    }

    fn filled_with(&self, sheet: SheetId, source: CellPos, line: Range) -> Option<FilledWith> {
        let worksheet = self.model.get_model().workbook.worksheet(sheet.0).ok()?;
        let (row, col) = (row_i32(source.row), col_i32(source.col));
        let cell = worksheet.cell(row, col)?;
        let mut is_over_cells = false;
        for_each_within(&worksheet.sheet_data, line, |_, _, _| is_over_cells = true);
        Some(FilledWith {
            index: cell.get_formula()?,
            is_dynamic: matches!(cell, Cell::ArrayFormula(_)),
            style: cell.get_style(),
            is_over_cells,
        })
    }

    fn check_lines(&self, sheet: SheetId, lines: &[PreparedLine]) -> Result<(), EngineError> {
        lines.iter().try_for_each(|prepared| match prepared {
            PreparedLine::Texts { rows, .. } => {
                rows.iter().flatten().try_for_each(|text| check_input(text))
            }
            // References only grow towards the end of the line, so its last cell has the
            // longest copy.
            PreparedLine::Shared { source, line } => {
                let longest = self
                    .model
                    .get_model()
                    .extend_to(
                        sheet.0,
                        row_i32(source.row),
                        col_i32(source.col),
                        row_i32(line.end.row),
                        col_i32(line.end.col),
                    )
                    .map_err(rejected)?;
                check_formula_size(&longest)
            }
            PreparedLine::Repeated { source, line } => {
                let model = self.model.get_model();
                let col = col_i32(line.start.col);
                last_repeats(*source, *line).try_for_each(|(from, to)| {
                    let longest = model
                        .extend_to(sheet.0, row_i32(from), col, row_i32(to), col)
                        .map_err(rejected)?;
                    check_input(&longest)
                })
            }
        })
    }

    // Fills each line of `rest` with its source's contents and format, as one undo step. A line
    // whose source holds a plain formula is filled by sharing it, so no text is built or parsed
    // per cell; any other line gets the texts `prepare_lines` built.
    fn fill_lines(
        &mut self,
        sheet: SheetId,
        rest: Range,
        lines: Vec<PreparedLine>,
    ) -> Result<(), EngineError> {
        let unformatted: Vec<(CellPos, Range)> = lines
            .iter()
            .filter_map(|prepared| match prepared {
                PreparedLine::Texts { source, line, .. } => source.map(|source| (source, *line)),
                PreparedLine::Shared { .. } | PreparedLine::Repeated { .. } => None,
            })
            .collect();
        self.in_fill_group(sheet, rest, |book| {
            book.write_lines(sheet, lines)?;
            unformatted.iter().try_for_each(|(source, line)| {
                let _span = tracing::info_span!("fill_styles").entered();
                book.model
                    .write_within(sheet, *line, |model| {
                        model.fill_style(
                            (row_i32(source.row), col_i32(source.col)),
                            &area(sheet, *line),
                        )
                    })
                    .map_err(rejected)
            })
        })
    }

    // One undo step with `rest` selected, or a part of the step that is open, evaluated once at
    // its end rather than per write.
    pub(crate) fn in_fill_group(
        &mut self,
        sheet: SheetId,
        rest: Range,
        write: impl FnOnce(&mut Workbook) -> Result<(), EngineError>,
    ) -> Result<(), EngineError> {
        if self.model.is_edit_group_open() {
            self.model
                .edit_keeping_cells(|model| select(model, sheet, rest))?;
            self.evaluated_once(write)?;
            return self
                .model
                .select_without_invalidation(|model| select(model, sheet, rest));
        }
        self.model.edit_keeping_cells(|model| {
            select(model, sheet, rest)?;
            model.begin_edit_group().map_err(rejected)
        })?;
        let filled = tracing::info_span!("fill_write").in_scope(|| write(self));
        let ended = tracing::info_span!("fill_recalculate").in_scope(|| {
            self.model
                .edit_keeping_cells(|model| model.end_edit_group())
                .map_err(rejected)
        });
        filled?;
        ended?;
        self.model
            .select_without_invalidation(|model| select(model, sheet, rest))
    }

    // Above or left of the source a series runs backwards and copies repeat the pattern
    // backwards, as in Excel.
    pub(crate) fn extend_watched(
        &mut self,
        sheet: SheetId,
        source: Range,
        target: Range,
        mode: FillMode,
        watch: &mut Watch,
    ) -> Result<(), EngineError> {
        let Some(direction) = FillDirection::between(source, target) else {
            return Ok(());
        };
        let columns = direction.fills_columns();
        let rest = direction.past(source, target);
        if rest.cell_count() > MAX_FILL_CELLS {
            return Err(EngineError::FillTooManyCells);
        }
        let lines: Vec<Option<Series>> = (0..source_line_count(source, direction))
            .map(|index| self.series(sheet, source_line(source, direction, index), mode))
            .collect();
        let line_length = if columns {
            source.rows()
        } else {
            u32::from(source.cols())
        };
        let line_of = |area: Range, index: u32| {
            if columns {
                let col = source.start.col.offset(i64::from(index));
                Range::new(
                    CellPos::new(area.start.row, col),
                    CellPos::new(area.end.row, col),
                )
            } else {
                let row = source.start.row.offset(i64::from(index));
                Range::new(
                    CellPos::new(row, area.start.col),
                    CellPos::new(row, area.end.col),
                )
            }
        };
        let lines_to_fill = (0..source_line_count(source, direction))
            .map(|index| {
                let is_copied = matches!(lines.get(index as usize), Some(None));
                let shared = is_copied && (columns || line_length == 1);
                (shared.then(|| line_of(source, index)), line_of(rest, index))
            })
            .collect();
        // As `fill`, the rows a filter hides keep what they hold.
        let skipped = self.skipped_rows(sheet, rest)?;
        let lines_to_fill = crate::auto_filter::lines_around(lines_to_fill, &skipped);
        let styled = self.range_has_style(sheet, source);
        let line_length = i64::from(line_length);
        let (first_row, first_col) = (
            i64::from(source.start.row.get()),
            i64::from(source.start.col.get()),
        );
        let line_and_step = |pos: CellPos| {
            let (row, col) = (i64::from(pos.row.get()), i64::from(pos.col.get()));
            if columns {
                (col - first_col, row - first_row)
            } else {
                (row - first_row, col - first_col)
            }
        };
        let formats: Vec<Vec<SourceFormat>> = (0..source_line_count(source, direction))
            .map(|index| self.source_formats(sheet, source_line(source, direction, index)))
            .collect::<Result<_, _>>()?;
        let format_at = |pos: CellPos| {
            let (line, step) = line_and_step(pos);
            formats[line as usize][step.rem_euclid(line_length) as usize]
        };
        let text_at: &TextAt = &|model, pos| {
            let (row, col) = (i64::from(pos.row.get()), i64::from(pos.col.get()));
            let (line, step) = line_and_step(pos);
            let series = usize::try_from(line)
                .ok()
                .and_then(|line| lines.get(line))
                .and_then(Option::as_ref);
            if let Some(series) = series {
                let text = series.at(step as f64);
                // The style given back later brings the apostrophe; under the Text format one that
                // is written stays in the text.
                return Ok(match text.strip_prefix('\'') {
                    Some(bare) if format_at(pos).loses_apostrophe => bare.to_string(),
                    _ => text,
                });
            }
            let offset = step.rem_euclid(line_length);
            let (from_row, from_col) = if columns {
                (first_row + offset, col)
            } else {
                (row, first_col + offset)
            };
            let from = (from_row as i32 + 1, from_col as i32 + 1);
            // The cell no longer has its own format when a value is entered, so the text is the one
            // that enters that value in the source.
            let to = if format_at(pos).is_formula {
                (row_i32(pos.row), col_i32(pos.col))
            } else {
                from
            };
            model
                .extend_to(sheet.0, from.0, from.1, to.0, to.1)
                .map_err(rejected)
        };
        let prepared = self.prepare_lines(sheet, lines_to_fill, text_at, watch)?;
        let written: Vec<WrittenLine> = prepared
            .iter()
            .filter_map(|prepared| match prepared {
                PreparedLine::Texts { line, rows, .. } => {
                    let index = line_and_step(line.start).0 as usize;
                    let formats = &formats[index];
                    Some(WrittenLine {
                        line: *line,
                        rows,
                        is_series: matches!(lines.get(index), Some(Some(_))),
                        given_back: formats.iter().any(|format| format.given_back),
                        entered_as_default: formats.iter().all(|format| format.entered_under == 0),
                    })
                }
                PreparedLine::Shared { .. } | PreparedLine::Repeated { .. } => None,
            })
            .collect();
        // Asked before any format is written, so a fill that is refused changes nothing.
        self.check_whole_arrays(sheet, &written)?;
        self.check_lines(sheet, &prepared)?;
        let styles = self.fill_styles(sheet, &written, format_at)?;
        self.log_bookkeeping(sheet, rest);
        self.forget_shown_ignores(sheet, rest, &skipped);
        let filled = self.naming_headers(sheet, &[rest], |book| {
            book.in_fill_group(sheet, rest, |book| {
                book.give_styles(sheet, rest, &styles.before, |pos| {
                    format_at(pos).entered_under
                })?;
                book.write_lines(sheet, prepared)?;
                book.give_styles(sheet, rest, &styles.after, |pos| format_at(pos).style)
            })
        });
        self.settled(filled).inspect(|()| {
            if styled {
                self.model.count_copy_edit();
            }
            self.log_filled(sheet, rest, &skipped);
        })
    }

    pub(crate) fn write_number_formats(
        &mut self,
        sheet: SheetId,
        number_formats: &[(Range, String)],
    ) -> Result<(), EngineError> {
        number_formats.iter().try_for_each(|(line, code)| {
            self.model
                .write_within(sheet, *line, |model| {
                    model.update_range_style(&area(sheet, *line), "num_fmt", code)
                })
                .map_err(rejected)
        })
    }

    // Only the user fills: an agent enters each of its cells.
    fn log_filled(&mut self, sheet: SheetId, rest: Range, skipped: &HashSet<u32>) {
        let written = crate::auto_filter::lines_around(vec![((), rest)], skipped);
        self.log_overwritten(sheet, written.into_iter().map(|(_, area)| area));
    }

    // A line written as texts is left with the format of its cells.
    fn write_lines(&mut self, sheet: SheetId, lines: Vec<PreparedLine>) -> Result<(), EngineError> {
        lines.into_iter().try_for_each(|prepared| match prepared {
            PreparedLine::Texts { line, rows, .. } => self.set_inputs(sheet, line.start, &rows),
            // `prepare_lines` asked before the group opened; the lines do not overlap and the
            // group pauses evaluation, so no spill can appear since.
            PreparedLine::Shared { source, line } => {
                self.fill_shared(sheet, source, line, FilledFormat::OfSource)
            }
            PreparedLine::Repeated { source, line } => self.repeat_shared(sheet, source, line),
        })
    }

    // Up to MAX_STYLED_CELLS the range is styled as selected, so a cell typed into later
    // keeps the format as in Excel. A bigger one is cut to the used area, which holds
    // every cell that exists; `None` means the range lies wholly beyond it.
    fn style_target(&self, sheet: SheetId, range: Range) -> Result<Option<Range>, EngineError> {
        if whole_lines(range) || range.cell_count() <= MAX_STYLED_CELLS {
            return Ok(Some(range));
        }
        let Some(used) = range.clip_to(self.used_end(sheet)) else {
            return Ok(None);
        };
        if used.cell_count() > MAX_STYLED_CELLS {
            return Err(EngineError::StyleTooManyCells);
        }
        Ok(Some(used))
    }

    fn formattable(&self, sheet: SheetId, range: Range) -> Result<Range, EngineError> {
        self.style_target(sheet, range)?
            .ok_or(EngineError::StyleTooManyCells)
    }

    fn apply_borders(
        &mut self,
        sheet: SheetId,
        range: Range,
        preset: BorderPreset,
    ) -> Result<(), EngineError> {
        check_border_range(range)?;
        let kind = match preset {
            BorderPreset::All => "All",
            BorderPreset::Outside => "Outer",
            BorderPreset::Bottom => "Bottom",
            BorderPreset::None => "None",
        };
        // BorderArea's fields are private to ironcalc; its serde form is public.
        let border: BorderArea = serde_json::from_value(serde_json::json!({
            "item": { "style": "thin" },
            "type": kind,
        }))
        .map_err(|e| rejected(e.to_string()))?;
        self.sizing_new_columns(sheet, range, |book| {
            book.model
                .set_area_with_border(&area(sheet, range), &border)
                .map_err(rejected)
        })
    }

    // `range` is whole rows or whole columns.
    fn clear_filtered_lines(
        &mut self,
        sheet: SheetId,
        range: Range,
        skipped: &HashSet<u32>,
    ) -> Result<(), EngineError> {
        if range.start.row == RowIdx::default() && range.end.row == RowIdx::LAST {
            return self.clear_filtered_columns(sheet, range, skipped);
        }
        let runs = crate::auto_filter::rows_around(range, skipped);
        // The contents go first: their clear refuses part of an array before it writes
        // anything, so a refusal leaves no step behind.
        self.as_one_undo_step(|book| {
            book.clear_contents(sheet, range)?;
            for (first, last) in &runs {
                let run = Range::new(
                    CellPos::new(*first, range.start.col),
                    CellPos::new(*last, range.end.col),
                );
                book.clear_formats(sheet, run)?;
            }
            Ok(())
        })
    }

    // Cells holding contents (not just a style) inside `range`, read straight from the
    // sheet data: cheaper than `filled_cells`, which formats every input of the sheet.
    fn content_cells_in(&self, sheet: SheetId, range: Range) -> Result<Vec<CellPos>, EngineError> {
        let ws = self
            .model
            .get_model()
            .workbook
            .worksheet(sheet.0)
            .map_err(|_| EngineError::UnknownSheet(sheet))?;
        Ok(content_cells_within(&ws.sheet_data, range))
    }

    // What Excel's AutoFill continues along one source line: numbers (two or more, or one in
    // dollars or when `mode` asks for a series), dates or times (one or more) and text ending
    // in a number ("Item 1"). Anything else repeats, and `Copy` repeats everything.
    fn series(
        &self,
        sheet: SheetId,
        line: impl Iterator<Item = CellPos>,
        mode: FillMode,
    ) -> Option<Series> {
        if mode == FillMode::Copy {
            return None;
        }
        let cells: Vec<(String, CellView)> = line
            .map(|pos| (self.copied_input(sheet, pos), self.cell(sheet, pos)))
            .collect();
        if cells.iter().any(|(input, _)| input.starts_with('=')) {
            return None;
        }
        // Rust also parses "inf", "nan" and "1e999", which Excel keeps as text.
        let plain = |input: &str| {
            input
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite() && value.abs() < 1e290)
        };
        // Dates first: a date loaded from a file may read back as its bare serial.
        let views: Vec<&CellView> = cells.iter().map(|(_, view)| view).collect();
        if let Some(moments) = Moments::of(&views, self.date_system().last_serial()) {
            return Some(Series::Moments(moments));
        }
        if let Some(values) = cells
            .iter()
            .map(|(input, view)| match view.kind {
                ValueKind::Number => plain(input),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
        {
            let continues = values.len() >= 2
                || mode == FillMode::Series
                || is_dollar_amount(&cells[0].1.style.num_fmt);
            return continues.then(|| Series::Numbers(Trend::fit_or_step(&values, 1.0)));
        }
        let parts = cells
            .iter()
            .map(|(input, view)| {
                // The input of a time ends in a number too.
                if view.kind != ValueKind::Text {
                    return None;
                }
                split_trailing_number(input).or_else(|| {
                    let text_digits = view.style.num_fmt == "@"
                        && !input.is_empty()
                        && input.len() <= 15
                        && input.bytes().all(|byte| byte.is_ascii_digit());
                    text_digits
                        .then(|| input.parse().ok().map(|n| (String::new(), n, input.len())))
                        .flatten()
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let (prefix, _, width) = parts[0].clone();
        if parts.iter().any(|(p, _, _)| *p != prefix) {
            return None;
        }
        let numbers: Vec<f64> = parts.iter().map(|(_, n, _)| *n as f64).collect();
        Some(Series::Text {
            prefix,
            width,
            trend: Trend::fit_or_step(&numbers, 1.0),
        })
    }

    pub(crate) fn check_sort_range(&self, sheet: SheetId, range: Range) -> Result<(), EngineError> {
        if range.cell_count() > MAX_FILL_CELLS {
            return Err(EngineError::SortTooManyCells);
        }
        // Excel refuses too: merged areas would stay put while their contents move.
        match self
            .merged(sheet)
            .into_iter()
            .find(|merge| merge.intersects(&range))
        {
            Some(merge) => Err(EngineError::MergedCells(merge)),
            None => Ok(()),
        }
    }

    // Pairs of 1-based `(source, target)` rows reordering `rows` (which lie in `range`) by
    // the `key` column with Excel's order: numbers, text (ignoring case), logicals, errors,
    // and blanks always last; ties keep their order. `None` when nothing moves.
    pub(crate) fn sorted_moves(
        &self,
        sheet: SheetId,
        range: Range,
        rows: &[RowIdx],
        key: ColIdx,
        descending: bool,
    ) -> Result<Option<Vec<(i32, i32)>>, EngineError> {
        if rows.len() < 2 {
            return Ok(None);
        }
        let keys: Vec<SortKey> = rows
            .iter()
            .map(|row| SortKey::of(&self.cell(sheet, CellPos::new(*row, key))))
            .collect();
        let mut order: Vec<usize> = (0..rows.len()).collect();
        order.sort_by(|a, b| SortKey::compare(&keys[*a], &keys[*b], descending));
        if order.iter().enumerate().all(|(at, from)| at == *from) {
            return Ok(None);
        }
        let sheet_data = &self
            .model
            .get_model()
            .workbook
            .worksheet(sheet.0)
            .map_err(|_| EngineError::UnknownSheet(sheet))?
            .sheet_data;
        if holds_fixed_array(sheet_data, range) {
            return Err(EngineError::ArrayCellsKept);
        }
        let moves = order
            .into_iter()
            .zip(rows)
            .map(|(from, to)| (row_i32(rows[from]), row_i32(*to)))
            .collect();
        Ok(Some(moves))
    }

    // What the sheet keeps on its cells and goes with them, asked before the first cell is
    // written, so a refusal leaves everything as it was. `moves` runs only for a sheet that
    // has any.
    fn following_rows(
        &self,
        sheet: SheetId,
        moves: impl FnOnce() -> Result<RowMoves, EngineError>,
    ) -> Result<Option<Followed>, EngineError> {
        match self.sheet_key(sheet) {
            Some(id) if self.carried.may_follow_rows(id) => {
                let file = self.saved.current();
                let copied = file
                    .map(|file| file.contents.copied_around(id))
                    .unwrap_or_default();
                self.carried.following_rows(id, &moves()?, copied)
            }
            _ => Ok(None),
        }
    }

    // Before the step is settled, which weighs it with what this keeps for its undo.
    fn follow_rows(&mut self, sheet: SheetId, followed: Option<Followed>) {
        if let (Some(id), Some(followed)) = (self.sheet_key(sheet), followed) {
            let depth = self.depth_before_last_edit();
            self.carried.follow_rows(id, followed, depth);
        }
    }

    fn depth_before_last_edit(&self) -> usize {
        // Outside an edit group the edit is already the last step of the model.
        let group_open = self.model.is_edit_group_open();
        self.model
            .undo_depth()
            .saturating_sub(usize::from(!group_open))
    }

    pub(crate) fn apply_row_moves(
        &mut self,
        sheet: SheetId,
        range: Range,
        moves: &[(i32, i32)],
        skipped: &HashSet<u32>,
    ) -> Result<(), EngineError> {
        let followed = self.following_rows(sheet, || Ok(RowMoves::sorted(range, moves)))?;
        let styled = self.range_has_style(sheet, range);
        self.forget_shown_ignores(sheet, range, skipped);
        self.log_bookkeeping(sheet, range);
        let written = self
            .model
            .write_removing_within(sheet, range, |model| {
                model.reorder_rows(&area(sheet, range), moves)
            })
            .map_err(rejected);
        if written.is_ok() {
            self.follow_rows(sheet, followed);
        }
        self.settled(written)?;
        self.log_move(sheet, CellMove::Mixed(range));
        self.model.count_moved_edit();
        if styled {
            self.model.count_copy_edit();
        }
        Ok(())
    }

    pub fn new_empty() -> Result<Workbook, EngineError> {
        let model =
            UserModel::new_empty("Book1", LOCALE, timezone(), LANGUAGE).map_err(rejected)?;
        Ok(Workbook {
            model: CachedModel::new(model),
            carried: Carried::default(),
            saved: SavedSlot::default(),
            opened: Vec::new(),
            last_sheet_change: SheetChangeCause::Command,
            ignored: Arc::default(),
            held_step: None,
            number_separators: ENGLISH,
            display_language: Language::English,
        })
    }

    pub fn set_number_separators(&mut self, separators: Separators) {
        self.number_separators = separators;
    }

    // Whether the latest undo or redo popped a session-only ignore; the app uses it
    // to leave a document whose file did not change unmarked.
    pub fn take_transient_undo_step(&mut self) -> bool {
        Arc::make_mut(&mut self.ignored).take_transient_step()
    }

    // Columns where `is_text` holds get Excel's Text format `@` as their column style, so cells
    // inherit it and empty fields create no cell.
    pub fn from_inputs_with_text(
        rows: &[Vec<String>],
        is_text: impl Fn(ColIdx) -> bool,
    ) -> Result<Workbook, EngineError> {
        Workbook::from_csv(rows, is_text, Language::English)
    }

    // As `from_inputs_with_text`, with the dates that have a time written as in `dates`.
    pub fn from_csv(
        rows: &[Vec<String>],
        is_text: impl Fn(ColIdx) -> bool,
        dates: Language,
    ) -> Result<Workbook, EngineError> {
        let height = rows.len() as u64;
        let width = rows.iter().map(Vec::len).max().unwrap_or(0) as u64;
        if height > u64::from(zenkai_types::MAX_ROWS) || width > u64::from(zenkai_types::MAX_COLS) {
            return Err(EngineError::Rejected(format!(
                "{height} rows by {width} columns do not fit in a sheet"
            )));
        }
        let width_cols = usize::try_from(width).unwrap_or(0);
        let text_cols: Vec<bool> = (0..width_cols)
            .map(|col_index| {
                u16::try_from(col_index)
                    .ok()
                    .and_then(ColIdx::new)
                    .is_some_and(&is_text)
            })
            .collect();
        for row in rows {
            for (col_index, field) in row.iter().enumerate() {
                if !text_cols.get(col_index).copied().unwrap_or(false) {
                    check_formula_size(field)?;
                }
            }
        }
        let mut model =
            Model::new_empty("Book1", LOCALE, timezone(), LANGUAGE).map_err(rejected)?;
        let text_style = if text_cols.iter().any(|&col| col) {
            Some(default_style_with_format(&mut model, "@")?)
        } else {
            None
        };
        let mut time_styles: std::collections::HashMap<Option<String>, i32> =
            std::collections::HashMap::new();
        // Cells are populated before `ws.cols` so General columns pay no column-list scan
        // inside `set_user_input`.
        for (row_index, row) in rows.iter().enumerate() {
            let row_num = row_index as i32 + 1;
            for (col_index, field) in row.iter().enumerate() {
                if field.is_empty() {
                    continue;
                }
                let col_num = col_index as i32 + 1;
                if let Some(style) =
                    text_style.filter(|_| text_cols.get(col_index).copied().unwrap_or(false))
                {
                    model
                        .set_cell_with_string(0, row_num, col_num, field, style)
                        .map_err(rejected)?;
                } else if let Some(TypedTime { value, format }) =
                    read_csv_time(field, dates, DateSystem::Date1900)
                {
                    let style_index = match time_styles.get(&format) {
                        Some(&index) => index,
                        None => {
                            let code = format.as_deref().unwrap_or("general");
                            let index = default_style_with_format(&mut model, code)?;
                            time_styles.insert(format, index);
                            index
                        }
                    };
                    model
                        .workbook
                        .worksheet_mut(0)
                        .map_err(rejected)?
                        .set_cell_with_number(row_num, col_num, value, style_index)
                        .map_err(rejected)?;
                } else {
                    model
                        .set_user_input(0, row_num, col_num, field.clone())
                        .map_err(rejected)?;
                }
            }
        }
        if let Some(style_index) = text_style {
            let default_width =
                column_units::default_stored_width(column_units::DEFAULT_BASE_CHARACTERS);
            let ws_cols = &mut model.workbook.worksheet_mut(0).map_err(rejected)?.cols;
            let mut push_run = |min, max| {
                ws_cols.push(ironcalc::base::types::Col {
                    min,
                    max,
                    width: default_width,
                    custom_width: false,
                    hidden: false,
                    style: Some(style_index),
                });
            };
            let mut run: Option<(i32, i32)> = None;
            for (col_index, &col_is_text) in text_cols.iter().enumerate() {
                let col_num = col_index as i32 + 1;
                match (col_is_text, &mut run) {
                    (true, Some((_, max))) => *max = col_num,
                    (true, None) => run = Some((col_num, col_num)),
                    (false, _) => {
                        if let Some((min, max)) = run.take() {
                            push_run(min, max);
                        }
                    }
                }
            }
            if let Some((min, max)) = run {
                push_run(min, max);
            }
        }
        let mut user_model = UserModel::from_model(model);
        user_model.evaluate();
        Ok(warmed(
            user_model,
            Carried::default(),
            SavedSlot::default(),
            Vec::new(),
        ))
    }

    pub fn from_xlsx_bytes(bytes: &[u8], name: &str) -> Result<Workbook, EngineError> {
        Workbook::from_book(read_book(bytes, name)?.workbook)
    }

    pub(crate) fn from_book(
        book: ironcalc::base::types::Workbook,
    ) -> Result<Workbook, EngineError> {
        let model = engine_model(book, &AtomicBool::new(false))?;
        let carried = unmanaged_tables(&model);
        evaluated(model, carried, SavedSlot::default(), Vec::new())
    }

    // `settings` are by position among the file's worksheets, the order IronCalc loads them
    // in. The file is remembered by the values it stores, before the engine recalculates
    // them, so a sheet whose stored values were stale is written again by the next save.
    pub(crate) fn from_file(
        book: ironcalc::base::types::Workbook,
        beside: ReadBeside,
        file: Option<FileOnDisk<'_>>,
        known: Option<KnownFile>,
        opened: &[Unsupported],
        cancel: &AtomicBool,
    ) -> Result<Workbook, EngineError> {
        let model =
            tracing::info_span!("open_engine_model").in_scope(|| engine_model(book, cancel))?;
        let mut carried = carried_by_position(&model, beside.settings, beside.tables)
            .with_links(beside.links)
            .with_details(beside.details)
            .with_text_runs(beside.text_runs);
        let path = known.as_ref().map(|known| known.path.clone());
        carried.read_links_of(path.as_deref());
        let saved = SavedSlot::default();
        saved.set_known(known);
        saved.read_links_of(path.as_deref());
        if let Some(file) = file {
            saved.set(
                tracing::info_span!("open_saved_parts")
                    .in_scope(|| crate::saved::opened(file, ModelData::of(&model), &carried)),
            );
        }
        // The sheets tell which validations a save would lose, while they know of any.
        let told = |kind: &Unsupported| {
            *kind == Unsupported::DataValidation && carried.knows_validations()
        };
        let opened = opened.iter().copied().filter(|kind| !told(kind)).collect();
        evaluated(model, carried, saved, opened)
    }

    pub fn last_sheet_change(&self) -> SheetChangeCause {
        self.last_sheet_change
    }

    // Notes read from a file whose notes a save drops are only shown.
    pub fn saves_notes(&self, sheet: SheetId) -> bool {
        self.sheet_key(sheet)
            .is_some_and(|id| self.carried.saves_notes(id))
    }

    pub fn takes_new_notes(&self, sheet: SheetId) -> Result<(), EngineError> {
        let id = self
            .sheet_key(sheet)
            .ok_or(EngineError::UnknownSheet(sheet))?;
        self.carried.takes_new_notes(id)
    }

    // What the opening notice lists: notes that are shown, and their drawing when nothing
    // else counts as an image, are not among what Zenkai cannot show.
    pub fn unshown_unsupported(&self, kinds: &[Unsupported]) -> Vec<Unsupported> {
        let mut hide_comments = false;
        let mut drawings = BTreeSet::new();
        for sheet in &self.model.get_model().workbook.worksheets {
            let Some(settings) = self.carried.get(sheet.sheet_id) else {
                continue;
            };
            match settings.elements.notes_shown() {
                NotesShown::NoNotes => {}
                NotesShown::Plain { drawing } => {
                    hide_comments = true;
                    drawings.extend(drawing.map(str::to_ascii_lowercase));
                }
                NotesShown::NotAll => return kinds.to_vec(),
            }
        }
        let hide_images = hide_comments
            && self.saved.current().is_some_and(|file| {
                for alloc in file.contents.allocated_notes.iter().flatten() {
                    drawings.insert(alloc.drawing.to_ascii_lowercase());
                }
                file.contents.held.images_only_in(&drawings)
            });
        kinds
            .iter()
            .copied()
            .filter(|kind| {
                !(hide_comments && *kind == Unsupported::Comments)
                    && !(hide_images && *kind == Unsupported::Images)
            })
            .collect()
    }

    pub(crate) fn sheet_states(&self) -> Vec<SheetSnapshot> {
        self.model
            .get_model()
            .workbook
            .worksheets
            .iter()
            .map(|ws| SheetSnapshot {
                id: ws.sheet_id,
                name: ws.name.clone(),
                state: ws.state.clone(),
                color: color_key(&ws.color),
            })
            .collect()
    }

    fn is_only_visible(&self, sheet: SheetId) -> bool {
        let states = self.model.get_worksheets_properties();
        let visible = |index: usize| {
            states
                .get(index)
                .is_some_and(|props| props.state == "visible")
        };
        visible(sheet.0 as usize) && (0..states.len()).filter(|index| visible(*index)).count() < 2
    }

    // The sheet a save writes as the active tab: a hidden one would open a workbook on a
    // sheet Excel does not show. After a change that hid it, the next visible sheet to its
    // right takes its place, else the nearest on its left; nothing moves when none is visible.
    fn keep_selection_visible(&mut self) {
        let visible: Vec<bool> = self
            .model
            .get_worksheets_properties()
            .iter()
            .map(|props| props.state == "visible")
            .collect();
        let selected = self.model.get_selected_sheet() as usize;
        if visible.get(selected).copied().unwrap_or(false) {
            return;
        }
        let to = (selected + 1..visible.len())
            .find(|index| visible[*index])
            .or_else(|| {
                (0..selected.min(visible.len()))
                    .rev()
                    .find(|index| visible[*index])
            });
        if let Some(to) = to {
            self.set_selected_sheet_index(to);
        }
    }

    fn set_selected_sheet_index(&mut self, index: usize) {
        let selected = u32::try_from(index).unwrap_or(0);
        if let Err(error) = self
            .model
            .select_without_invalidation(|model| model.set_selected_sheet(selected))
        {
            tracing::warn!(%error, "the active sheet could not be set");
        }
    }

    // The app's own active sheet, so what a save writes as the active tab is what was
    // shown; a sheet that is not visible is never selected.
    pub fn select_sheet(&mut self, sheet: SheetId) {
        let visible = self
            .model
            .get_worksheets_properties()
            .get(sheet.0 as usize)
            .is_some_and(|props| props.state == "visible");
        if visible && self.model.get_selected_sheet() != sheet.0 {
            self.set_selected_sheet_index(sheet.0 as usize);
        }
    }

    // The sheet in front: the one its file was saved on until `select_sheet` or an edit changes it.
    pub fn selected_sheet(&self) -> SheetId {
        SheetId(self.model.get_selected_sheet())
    }

    pub fn zoom(&self, sheet: SheetId) -> SheetZoom {
        self.sheet_key(sheet)
            .map_or_else(SheetZoom::default, |id| self.carried.zoom(id))
    }

    // As in Excel, a zoom is no edit: undo does not see it and nothing counts it as a change.
    // The next save writes it. `key` is a sheet's `sheet_key`.
    pub fn set_zoom(&mut self, key: u32, zoom: SheetZoom) {
        self.carried.set_zoom(key, zoom);
    }

    // The identity of a sheet that its place in the workbook does not change.
    pub fn sheet_key(&self, sheet: SheetId) -> Option<u32> {
        self.model.sheet_key(sheet.0)
    }

    fn sheet_name(&self, sheet: SheetId) -> Option<String> {
        let worksheet = self.model.get_model().workbook.worksheet(sheet.0).ok()?;
        Some(worksheet.name.clone())
    }

    fn table_names(&self, sheet: SheetId) -> Vec<String> {
        let book = &self.model.get_model().workbook;
        let worksheet = book.worksheets.get(sheet.0 as usize);
        worksheet
            .into_iter()
            .flat_map(|worksheet| tables_on(book, worksheet))
            .map(|table| table.name.clone())
            .collect()
    }

    // Runs `edit`, the row or column insert or delete `op` describes, handing it the tables
    // it carries along, then shifts the tables, settings and ignored errors kept outside the
    // model.
    pub(crate) fn edit_lines(
        &mut self,
        sheet: SheetId,
        op: LineOp,
        edit: impl FnOnce(&mut Self) -> Result<(), EngineError>,
    ) -> Result<(), EngineError> {
        self.edit_lines_before(sheet, op, &[], edit)
    }

    // As `edit_lines`, for a command that deletes the columns of `later` after this edit.
    fn edit_lines_before(
        &mut self,
        sheet: SheetId,
        op: LineOp,
        later: &[(ColIdx, u16)],
        edit: impl FnOnce(&mut Self) -> Result<(), EngineError>,
    ) -> Result<(), EngineError> {
        let mut moves = self
            .sheet_key(sheet)
            .and_then(|id| self.carried.sheet_tables(id))
            .map(|tables| table_moves(tables, op, self.display_language))
            .unwrap_or_default();
        let headers = self.headers_of_new_columns(sheet, op);
        for (first, count) in later {
            moves.delete_later(col_i32(*first), i32::from(*count));
        }
        if !moves.is_empty() {
            self.model
                .edit_keeping_cells(|model| model.carry_tables(moves));
        }
        if let Err(error) = edit(self) {
            // An edit that stopped before taking the moves must not leave them to the next.
            self.model
                .edit_keeping_cells(|model| model.carry_tables(TableMoves::default()));
            return Err(error);
        }
        self.log_lines(sheet, op);
        self.log_move(sheet, CellMove::Lines(op));
        // First, as a table is dropped when its header cells do not hold its columns.
        let named = self.write_headers(sheet, &headers);
        self.lines_moved(sheet, op);
        self.shift_ignores(sheet, op);
        self.settle_step();
        named
    }

    // Deletes several runs of columns, given from left to right and apart from each other, as
    // one command: a table reference that names a column of any run becomes #REF!.
    pub fn delete_column_runs(
        &mut self,
        sheet: SheetId,
        runs: &[(ColIdx, u16)],
    ) -> Result<(), EngineError> {
        self.as_one_undo_step(|book| {
            for (index, (at, count)) in runs.iter().enumerate().rev() {
                book.delete_columns_before(sheet, *at, *count, &runs[..index])?;
            }
            Ok(())
        })
    }

    fn delete_columns_before(
        &mut self,
        sheet: SheetId,
        at: ColIdx,
        count: u16,
        later: &[(ColIdx, u16)],
    ) -> Result<(), EngineError> {
        let delete = |book: &mut Workbook| {
            book.model
                .delete_columns(sheet.0, col_i32(at), i32::from(count))
                .map_err(rejected)
        };
        let op = LineOp {
            axis: LineAxis::Column,
            change: LineChange::Delete,
            at: u32::from(at.get()),
            count: u32::from(count),
        };
        if self.deletes_criteria(sheet, at, count)? {
            // The filter is applied again only once the tables kept outside the model moved
            // with the delete, so its failure cannot leave them apart from the parser's.
            self.as_one_undo_step(|book| {
                book.edit_lines_before(sheet, op, later, delete)?;
                book.reapply_filter(sheet)
            })
        } else {
            self.edit_lines_before(sheet, op, later, delete)
        }
    }

    fn lines_moved(&mut self, sheet: SheetId, op: LineOp) {
        if let Some(id) = self.sheet_key(sheet) {
            let depth = self.depth_before_last_edit();
            self.carried.lines_moved(
                id,
                op,
                self.display_language,
                &self.model.get_model().workbook,
                depth,
            );
            self.sync_parser_tables(DroppedTables::KeepTheirReads);
        }
    }

    pub(crate) fn sync_parser_tables(&mut self, dropped: DroppedTables) {
        let book = &self.model.get_model().workbook;
        if book.tables.is_empty() {
            return;
        }
        let parser_tables = self.carried.defined_tables(book);
        self.model.edit_keeping_cells(|model| match dropped {
            DroppedTables::KeepTheirReads => {
                model.set_parser_tables_keeping_dropped_reads(parser_tables)
            }
            DroppedTables::Unresolved => model.set_parser_tables(parser_tables),
        });
    }

    // The ids of the sheets a replayed step moves rows or columns on, read before the
    // replay while the step's sheet indices still hold; every sheet when the step both moves
    // some and changes the sheets themselves.
    fn replay_moves(&mut self, step: HistoryStep) -> Option<Vec<u32>> {
        if !self.model.can_redo() {
            self.carried.redo_emptied();
        }
        let (moved, lines) = match step {
            HistoryStep::Undo => (
                self.model.sheets_moved_by_undo(),
                self.model.lines_moved_by_undo(),
            ),
            HistoryStep::Redo => (
                self.model.sheets_moved_by_redo(),
                self.model.lines_moved_by_redo(),
            ),
        };
        let none = lines.filter(Vec::is_empty).map(|_| Vec::new());
        moved
            .or(none)?
            .into_iter()
            .map(|index| self.model.sheet_key(index))
            .collect()
    }

    // A row-level save copies what the model does not hold from the file, which a
    // replayed move would leave in the wrong place. Only the sheets that step moved
    // count; a failed replay may have stopped anywhere, so it counts every sheet.
    fn history_replayed(&mut self, moved: Option<Vec<u32>>, replayed: bool, step: HistoryStep) {
        let depth = self.model.undo_depth();
        // Before the ignored errors, which write into the settings a delete's undo restores.
        self.carried.deletes_replayed(step, depth, replayed);
        self.carried.sheet_changes_replayed(step, depth, replayed);
        let lines_moved = moved.as_ref().is_some_and(|ids| !ids.is_empty());
        if lines_moved || self.carried.rows_followed_by(step, depth) {
            if replayed {
                self.carried.move_replayed(step);
            } else {
                self.carried.move_replay_failed(step);
            }
        }
        if replayed {
            self.carried.sheet_delete_replayed(step, depth);
            for id in Arc::make_mut(&mut self.ignored).replayed(step, depth) {
                self.write_ignored_xml(id);
            }
        } else {
            self.carried.sheet_delete_replay_failed(step, depth);
            Arc::make_mut(&mut self.ignored).replay_failed(step, depth);
        }
        let sheet_ids = match moved.filter(|_| replayed) {
            Some(ids) => ids,
            None => {
                let worksheets = &self.model.get_model().workbook.worksheets;
                worksheets.iter().map(|ws| ws.sheet_id).collect()
            }
        };
        self.carried.history_replayed(sheet_ids);
        // A replay that failed part way may have left formulas reading anything.
        self.sync_parser_tables(if replayed {
            DroppedTables::KeepTheirReads
        } else {
            DroppedTables::Unresolved
        });
    }

    // Called after `lines_moved`, which takes the sheet's elements as they were.
    fn shift_ignores(&mut self, sheet: SheetId, op: LineOp) {
        // Inside an edit group the model holds the move once the group ends, one step deeper.
        let depth = self.model.undo_depth() + usize::from(self.model.is_edit_group_open());
        if let Some(id) = self.sheet_key(sheet)
            && Arc::make_mut(&mut self.ignored).lines_moved(id, op, depth)
        {
            self.rebuild_ignored_xml(sheet);
        }
    }

    // Copies what a save of this workbook to `path` writes; take it under the read lock and
    // write it with `save_xlsx` after releasing the lock.
    pub fn save_snapshot(
        &self,
        path: &std::path::Path,
        target: SaveTarget,
    ) -> Result<SaveSnapshot, EngineError> {
        self.save_snapshot_within(path, target, TextLimits::OF_AN_OPEN)
    }

    fn left_to_excel(&self) -> LeftToExcel {
        match self.model.has_cell_edits() {
            true => self.model.get_model().left_to_excel(),
            false => LeftToExcel::Nothing,
        }
    }

    pub(crate) fn save_snapshot_within(
        &self,
        path: &std::path::Path,
        target: SaveTarget,
        text_limits: TextLimits,
    ) -> Result<SaveSnapshot, EngineError> {
        let model = self.model.get_model();
        let history = match self.model.undo_depth() {
            0 => History::Untouched,
            _ => History::Edited,
        };
        crate::save::snapshot(
            Asked {
                path,
                target,
                history,
                text_limits,
                left: self.left_to_excel(),
            },
            model,
            &self.carried,
            &self.saved,
            &self.opened,
        )
    }

    // The one way a single cell is written: `write` gets the model and the cell's row and
    // column, and decides when the workbook is evaluated.
    fn write_cell<T>(
        &mut self,
        sheet: SheetId,
        pos: CellPos,
        text: &str,
        write: impl FnOnce(&mut UserModel<'static>, i32, i32) -> Result<T, String>,
    ) -> Result<T, EngineError> {
        check_input(text)?;
        self.model
            .write_within(sheet, Range::new(pos, pos), |model| {
                write(model, row_i32(pos.row), col_i32(pos.col))
            })
            .map_err(rejected)
    }

    // Enters `text` in the cell alone, whatever the cell is for the sheet.
    pub(crate) fn enter_in_cell(
        &mut self,
        sheet: SheetId,
        pos: CellPos,
        text: &str,
    ) -> Result<(), EngineError> {
        self.log_content(sheet, Range::single(pos));
        let written = self.write_cell(sheet, pos, text, |model, row, col| {
            model.set_user_input(sheet.0, row, col, text)
        });
        self.settled(written)
    }

    // IronCalc visits every cell of an area it clears, so only the cells holding contents
    // are cleared, as rectangles of them: the work and the undo record follow the contents,
    // never the selection (a whole sheet has 17 billion cells), and gaps get no empty cells
    // that would grow the used area. All rectangles go in one call, so one undo step. As
    // in Excel, rows a filter hides keep their contents.
    pub(crate) fn clear_contents(
        &mut self,
        sheet: SheetId,
        range: Range,
    ) -> Result<(), EngineError> {
        let skipped = self.skipped_rows(sheet, range)?;
        let mut cells = self.content_cells_in(sheet, range)?;
        cells.retain(|cell| !skipped.contains(&cell.row.get()));
        if cells.is_empty() {
            return Ok(());
        }
        let areas: Vec<Area> = covering_rectangles(cells)
            .into_iter()
            .map(|rectangle| area(sheet, rectangle))
            .collect();
        self.forget_shown_ignores(sheet, range, &skipped);
        let cleared = self
            .model
            .clear_within(sheet, range, |model| {
                model.range_clear_contents_of_areas(&area(sheet, range), &areas)
            })
            .map_err(rejected);
        // A refused clear writes nothing, and the log would tell the app that it did.
        if cleared.is_ok() {
            self.log_bookkeeping(sheet, range);
        }
        self.settled(cleared)
    }

    // `set_input` with the edit, the recalculation and the refresh of the used areas timed
    // apart, for the edit benchmark.
    pub fn set_input_profiled(
        &mut self,
        sheet: SheetId,
        pos: CellPos,
        text: &str,
    ) -> Result<EditProfile, EngineError> {
        let profile = self.write_cell(sheet, pos, text, |model, row, col| {
            profiled(model, |model| model.set_user_input(sheet.0, row, col, text))
        })?;
        Ok(self.warmed(profile))
    }

    // Whether the last evaluation went over every formula, for the benchmark.
    pub fn last_recalculation(&self) -> RecalcMode {
        recalc_mode(&self.model)
    }

    pub fn undo_depth(&self) -> usize {
        self.model.undo_depth()
    }

    // A cancelled command takes back the step it made, if it made one past `depth`, and the
    // history keeps every step it had before the command.
    pub fn take_back_past(&mut self, depth: usize) -> Result<(), EngineError> {
        if self.model.undo_depth() > depth {
            self.undo()?;
            // The edit emptied the redo side, so this only drops the step just taken back.
            self.model.clear_redo();
            self.model.restore_dropped_steps();
        }
        Ok(())
    }

    // `edit` may move rows or columns; what those moves took is folded into the one entry of the
    // step. Inside a step that is open, the edits join it.
    pub fn as_one_undo_step<T>(
        &mut self,
        edit: impl FnOnce(&mut Workbook) -> Result<T, EngineError>,
    ) -> Result<T, EngineError> {
        self.in_one_step(FailedStep::KeepsWritten, edit)
    }

    // As `as_one_undo_step`, but an edit that fails is taken back and leaves no step. Inside a
    // step that is open, that step decides. `edit` must not move rows or columns.
    pub fn as_one_undo_step_or_nothing<T>(
        &mut self,
        edit: impl FnOnce(&mut Workbook) -> Result<T, EngineError>,
    ) -> Result<T, EngineError> {
        self.in_one_step(FailedStep::TakenBack, edit)
    }

    fn in_one_step<T>(
        &mut self,
        failed: FailedStep,
        edit: impl FnOnce(&mut Workbook) -> Result<T, EngineError>,
    ) -> Result<T, EngineError> {
        if self.model.is_edit_group_open() {
            return edit(self);
        }
        self.model
            .edit_keeping_cells(|model| {
                model.begin_edit_group()?;
                // A group pauses evaluation; each edit here evaluates as it would alone, so
                // reads between them (the widening) see computed formula values.
                model.resume_evaluation();
                Ok::<(), String>(())
            })
            .map_err(rejected)?;
        self.carried.open_move_step();
        let moves_seen = self.moves_seen();
        let edited = edit(self);
        let taken_back = edited.is_err() && failed == FailedStep::TakenBack;
        let ended = if taken_back {
            self.model.abandon_edit_group()
        } else {
            self.model
                .edit_keeping_cells(|model| model.end_edit_group())
        }
        .map_err(rejected);
        if taken_back {
            self.carried
                .sheet_changes_taken_back(self.model.undo_depth());
            self.carried.abandon_move_step();
            self.sync_parser_tables(DroppedTables::Unresolved);
        } else {
            self.carried.close_move_step();
        }
        self.settle_step();
        if taken_back {
            ended?;
            self.model.forget_moves_after(moves_seen);
            return edited;
        }
        let value = edited?;
        ended?;
        Ok(value)
    }

    // `undo` and `redo` timed like `set_input_profiled`, for the edit benchmark.
    pub fn undo_profiled(&mut self) -> Result<EditProfile, EngineError> {
        self.step_profiled(HistoryStep::Undo)
    }

    pub fn redo_profiled(&mut self) -> Result<EditProfile, EngineError> {
        self.step_profiled(HistoryStep::Redo)
    }

    pub fn next_undo_is_structural(&self) -> bool {
        match self.model.sheets_moved_by_undo() {
            None => true,
            Some(sheets) if !sheets.is_empty() => true,
            Some(_) => self.model.undo_moves_lines(),
        }
    }

    pub fn next_redo_is_structural(&self) -> bool {
        match self.model.sheets_moved_by_redo() {
            None => true,
            Some(sheets) if !sheets.is_empty() => true,
            Some(_) => self.model.redo_moves_lines(),
        }
    }

    fn step_history(&mut self, step: HistoryStep) -> Result<EditProfile, EngineError> {
        let had_step = match step {
            HistoryStep::Undo => self.model.can_undo(),
            HistoryStep::Redo => self.model.can_redo(),
        };
        let before = had_step.then(|| self.sheet_states());
        let cells_moved = self.moves_of_step(step);
        let moved = self.replay_moves(step);
        let started = Instant::now();
        let (taken, result) = self.model.take_step(step);
        let edit = started.elapsed();
        Arc::make_mut(&mut self.ignored).model_stepped(self.model.undo_depth());
        self.history_replayed(moved, result.is_ok(), step);
        // Evaluated only now: the replay leaves the tables SUBTOTAL reads where they were.
        let started = Instant::now();
        let evaluated = self.model.finish_step(taken);
        let recalculation = started.elapsed();
        // The step is on the other side now, and what it holds changed places with the sheets.
        self.weigh_step(match step {
            HistoryStep::Undo => HistoryStep::Redo,
            HistoryStep::Redo => HistoryStep::Undo,
        });
        if let Some(before) = &before {
            self.log_step(step, cells_moved.filter(|_| result.is_ok()), before);
        }
        if had_step && result.is_ok() && before.as_deref() != Some(self.sheet_states().as_slice()) {
            self.last_sheet_change = match step {
                HistoryStep::Undo => SheetChangeCause::Undo,
                HistoryStep::Redo => SheetChangeCause::Command,
            };
        }
        self.keep_selection_visible();
        result.map_err(rejected)?;
        Ok(EditProfile {
            edit,
            recalculation,
            mode: if evaluated {
                recalc_mode(&self.model)
            } else {
                RecalcMode::Nothing
            },
            warm_used_areas: Duration::ZERO,
        })
    }

    fn step_profiled(&mut self, step: HistoryStep) -> Result<EditProfile, EngineError> {
        let profile = self.step_history(step)?;
        Ok(self.warmed(profile))
    }

    fn warmed(&self, mut profile: EditProfile) -> EditProfile {
        let started = Instant::now();
        self.warm_used_areas();
        profile.warm_used_areas = started.elapsed();
        profile
    }

    // The file the workbook came from as it last read or wrote it, also when a save cannot copy
    // from it; `None` if it did not come from a file.
    pub fn file_stamp(&self) -> Option<crate::saved::Stamp> {
        self.saved.known().map(|file| file.stamp)
    }

    // For a workbook just opened from a copy for recovery of `file`, None when the file is not
    // known: the relative links of the copy are still those of that file.
    pub fn read_links_of(&mut self, file: Option<&std::path::Path>) {
        self.saved.read_links_of(file);
        self.carried.read_links_of(file);
    }

    // The file the workbook came from is also at `to`, unchanged, and saves copy from there.
    pub fn file_moved(&self, from: &std::path::Path, to: &std::path::Path) {
        self.saved.moved(from, to);
    }

    pub fn format_edits(&self) -> crate::model::FormatEdits {
        self.model.format_edits()
    }

    // The changes made after the one numbered `seen`; `None` when some were dropped.
    pub fn changes_since(&self, seen: u64) -> Option<Vec<zenkai_types::LoggedChange>> {
        self.model.changes_since(seen)
    }

    // For a workbook built with the commands a change is logged for, once it is built.
    pub fn forget_changes(&mut self) {
        self.model.forget_changes();
    }

    // For what typing a cell does on its own (widening a column, wrapping text): it is content
    // entry, so the commands it runs are not counted as formatting.
    pub fn without_counting<T>(&mut self, edit: impl FnOnce(&mut Workbook) -> T) -> T {
        let before = self.model.format_edits();
        let result = edit(self);
        self.model.set_format_edits(before);
        result
    }

    // Call on a background thread after building or editing, so the UI thread never walks a sheet.
    pub fn warm_used_areas(&self) {
        for sheet in self.sheets() {
            self.model.used_end(sheet.id);
        }
    }

    #[cfg(test)]
    pub(crate) fn walked_end(&self, sheet: SheetId) -> Option<CellPos> {
        self.model.walked_end(sheet)
    }

    pub(crate) fn resolve(&self, color: &Color) -> Option<Rgb> {
        match color {
            Color::None => None,
            other => Rgb::parse_hex(&self.model.resolve_color(other)),
        }
    }

    // The alignment `cell` would report, read from the style index alone: no value is
    // formatted and no style is copied, so a scan over empty cells stays cheap.
    pub fn h_align(&self, sheet: SheetId, pos: CellPos) -> HAlign {
        let model = self.model.get_model();
        // IronCalc fails here only for a sheet that does not exist, which aligns nothing.
        let Ok(index) = model.get_cell_style_index(sheet.0, row_i32(pos.row), col_i32(pos.col))
        else {
            return HAlign::default();
        };
        self.style_align(index)
    }

    pub(crate) fn style_align(&self, index: i32) -> HAlign {
        let styles = &self.model.get_model().workbook.styles;
        let xf = usize::try_from(index)
            .ok()
            .and_then(|index| styles.cell_xfs.get(index));
        h_align_of(xf.and_then(|xf| xf.alignment.as_ref()))
    }

    fn border_color(&self, side: &Option<BorderItem>) -> Option<Rgb> {
        side.as_ref().and_then(|item| self.resolve(&item.color))
    }

    pub(crate) fn style_view(&self, style: &Style) -> CellStyle {
        let align = h_align_of(style.alignment.as_ref());
        let valign = v_align_of(style.alignment.as_ref());
        let rotation = rotation_of(style.alignment.as_ref().and_then(|a| a.text_rotation));
        CellStyle {
            valign,
            wrap: style.alignment.as_ref().is_some_and(|a| a.wrap_text),
            shrink: style.alignment.as_ref().is_some_and(|a| a.shrink_to_fit),
            rotation,
            bold: style.font.b,
            italic: style.font.i,
            underline: underline_of(style.font.u),
            strike: style.font.strike,
            font_name: style.font.name.clone(),
            // A file may hold any size; the grid draws the nearest one Excel allows.
            font_size: Some(FontSize::nearest(style.font.sz).points() as f32),
            font_color: self.resolve(&style.font.color),
            fill: self.resolve(&style.fill.color),
            align,
            border_top: style.border.top.is_some(),
            border_left: style.border.left.is_some(),
            border_bottom: style.border.bottom.is_some(),
            border_right: style.border.right.is_some(),
            border_colors: BorderColors {
                top: self.border_color(&style.border.top),
                left: self.border_color(&style.border.left),
                bottom: self.border_color(&style.border.bottom),
                right: self.border_color(&style.border.right),
            },
            num_fmt: style.num_fmt.clone(),
        }
    }

    // One undo step for every area, or nothing when one of them is refused.
    pub fn clear_all_areas(&mut self, sheet: SheetId, areas: &[Range]) -> Result<(), EngineError> {
        self.naming_headers(sheet, areas, |book| {
            book.as_one_undo_step_or_nothing(|book| {
                let mut skipped = HashSet::new();
                for &range in areas {
                    let here = book.skipped_rows(sheet, range)?;
                    book.clear_all_cells(sheet, range, &here)?;
                    skipped.extend(here);
                }
                book.clear_notes(sheet, areas, &skipped)
            })
        })
    }

    // As `clear`, the rows a filter hides keep what they hold.
    fn clear_all_cells(
        &mut self,
        sheet: SheetId,
        range: Range,
        skipped: &HashSet<u32>,
    ) -> Result<(), EngineError> {
        if whole_lines(range) {
            self.log_bookkeeping(sheet, range);
            if !skipped.is_empty() {
                return self.clear_filtered_lines(sheet, range, skipped);
            }
            self.clear_contents(sheet, range)?;
            return self.clear_formats(sheet, range);
        }
        let Some(clipped) = range.clip_to(self.used_end(sheet)) else {
            return Ok(());
        };
        let Some(used) = self.style_target(sheet, clipped)? else {
            return Ok(());
        };
        self.log_bookkeeping(sheet, range);
        self.forget_shown_ignores(sheet, used, skipped);
        if skipped.is_empty() {
            return self
                .model
                .range_clear_all(&area(sheet, used))
                .map_err(rejected);
        }
        for (first, last) in crate::auto_filter::rows_around(used, skipped) {
            let run = Range::new(
                CellPos::new(first, used.start.col),
                CellPos::new(last, used.end.col),
            );
            self.model
                .range_clear_all(&area(sheet, run))
                .map_err(rejected)?;
        }
        Ok(())
    }

    fn delete_notes_matching(
        &mut self,
        sheet: SheetId,
        areas: &[Range],
        skipped: Option<&HashSet<u32>>,
    ) -> Result<NotesDeleted, EngineError> {
        let id = self
            .sheet_key(sheet)
            .ok_or(EngineError::UnknownSheet(sheet))?;
        match self.carried.notes_state(id) {
            NotesState::None => return Ok(NotesDeleted::default()),
            NotesState::Unreadable => return Err(EngineError::NotesUnreadable),
            NotesState::Readable => {}
        }
        if areas.is_empty() {
            return Ok(NotesDeleted::default());
        }
        let merges = self.merged(sheet);
        let (outcome, taken) = self.carried.delete_notes(id, areas, &merges, skipped)?;
        if let Some(taken) = taken {
            self.model
                .edit_keeping_cells(|model| model.push_empty_step());
            let depth = self.depth_before_last_edit();
            self.carried.record_notes_change(id, taken, depth);
            self.settle_step();
        }
        Ok(outcome)
    }

    // Notes that could not be read stay as the file has them, and the cells are cleared.
    fn clear_notes(
        &mut self,
        sheet: SheetId,
        areas: &[Range],
        skipped: &HashSet<u32>,
    ) -> Result<(), EngineError> {
        let skipped = (!skipped.is_empty()).then_some(skipped);
        match self.delete_notes_matching(sheet, areas, skipped) {
            Ok(_) | Err(EngineError::NotesUnreadable) => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn apply_style_path(
        &mut self,
        sheet: SheetId,
        target: Range,
        path: &str,
        value: &str,
    ) -> Result<(), EngineError> {
        self.sizing_new_columns(sheet, target, |book| {
            book.model
                .write_within(sheet, target, |model| {
                    model.update_range_style(&area(sheet, target), path, value)
                })
                .map_err(rejected)
        })
    }
}

pub(crate) fn h_align_of(alignment: Option<&Alignment>) -> HAlign {
    match alignment.map(|a| &a.horizontal) {
        Some(HorizontalAlignment::Left) => HAlign::Left,
        Some(HorizontalAlignment::Center) => HAlign::Center,
        Some(HorizontalAlignment::CenterContinuous) => HAlign::CenterContinuous,
        Some(HorizontalAlignment::Right) => HAlign::Right,
        _ => HAlign::General,
    }
}

pub(crate) fn v_align_of(alignment: Option<&Alignment>) -> VAlign {
    match alignment.map(|a| &a.vertical) {
        Some(VerticalAlignment::Top) => VAlign::Top,
        Some(VerticalAlignment::Center) => VAlign::Center,
        Some(VerticalAlignment::Justify) => VAlign::Justify,
        Some(VerticalAlignment::Distributed) => VAlign::Distributed,
        _ => VAlign::Bottom,
    }
}

// The file's `textRotation` to the screen: 0 or absent is flat, 1..90 rise, 91..180
// fall (90 minus the value), 255 is stacked; anything else draws flat but is kept.
pub(crate) fn rotation_of(raw: Option<u16>) -> Rotation {
    match raw {
        None | Some(0) => Rotation::Off,
        Some(255) => Rotation::Stacked,
        Some(value @ 1..=90) => Rotation::Degrees(value as i16),
        Some(value @ 91..=180) => Rotation::Degrees(90 - value as i16),
        Some(kept) => Rotation::Kept(kept),
    }
}

// The screen back to the file: flat writes nothing, negative angles write 90 minus
// the angle, stacked writes 255, and a kept value writes itself back untouched.
fn raw_rotation_of(rotation: Rotation) -> Option<u16> {
    match rotation {
        Rotation::Off => None,
        Rotation::Degrees(angle) if angle >= 0 => Some(angle as u16),
        Rotation::Degrees(angle) => Some((90 - angle) as u16),
        Rotation::Stacked => Some(255),
        Rotation::Kept(raw) => Some(raw),
    }
}

impl Engine for Workbook {
    fn sheets(&self) -> Vec<SheetInfo> {
        (0u32..)
            .zip(self.model.get_worksheets_properties())
            .map(|(index, props)| SheetInfo {
                id: SheetId(index),
                visibility: match props.state.as_str() {
                    "hidden" => SheetVisibility::Hidden,
                    "veryHidden" => SheetVisibility::VeryHidden,
                    _ => SheetVisibility::Visible,
                },
                color: self.resolve(&props.color),
                name: props.name,
            })
            .collect()
    }

    fn cell(&self, sheet: SheetId, pos: CellPos) -> CellView {
        let (row, col) = (row_i32(pos.row), col_i32(pos.col));
        let model = self.model.get_model();
        let Some(text) = self.shown_text(sheet, pos) else {
            return CellView {
                text: UNREADABLE_CELL.to_string(),
                kind: ValueKind::Error,
                ..CellView::default()
            };
        };
        let stored_type = model
            .workbook
            .worksheet(sheet.0)
            .map(|worksheet| worksheet.cell(row, col).map(Cell::get_type));
        let is_error = matches!(stored_type, Ok(Some(CellType::ErrorValue)));
        let (kind, number) = match model.get_cell_value_by_index(sheet.0, row, col) {
            Ok(ironcalc::base::cell::CellValue::Number(n)) => (ValueKind::Number, Some(n)),
            Ok(ironcalc::base::cell::CellValue::Boolean(_)) => (ValueKind::Bool, None),
            Ok(ironcalc::base::cell::CellValue::String(_)) if is_error => (ValueKind::Error, None),
            Ok(ironcalc::base::cell::CellValue::String(_)) => (ValueKind::Text, None),
            _ => (ValueKind::Empty, None),
        };
        let style = self
            .model
            .get_cell_style(sheet.0, row, col)
            .map(|s| self.style_view(&s))
            .unwrap_or_default();
        CellView {
            text,
            kind,
            number,
            style,
        }
    }

    // A formula returning "" counts as filled, as it does for Ctrl+Arrow in Excel. The
    // stored value is read without formatting, so a scan over a column of hundreds of
    // thousands of cells does not build a string per cell.
    fn contents(&self, sheet: SheetId) -> Result<impl Fn(CellPos) -> Contents + Sync, EngineError> {
        let cell_at = self.cell_lookup(sheet)?;
        Ok(move |pos| cell_at(pos).map_or(Contents::Empty, contents_of))
    }

    fn input(&self, sheet: SheetId, pos: CellPos) -> String {
        self.model
            .get_cell_content(sheet.0, row_i32(pos.row), col_i32(pos.col))
            .unwrap_or_default()
    }

    fn set_input(&mut self, sheet: SheetId, pos: CellPos, text: &str) -> Result<(), EngineError> {
        self.naming_headers(sheet, &[Range::single(pos)], |book| {
            book.enter_in_cell(sheet, pos, text)?;
            book.formula_typed_over_header(sheet, pos)
        })
    }

    // One engine paste, so a whole paste, import or fill is a single undo step.
    fn set_inputs(
        &mut self,
        sheet: SheetId,
        origin: CellPos,
        rows: &[Vec<String>],
    ) -> Result<(), EngineError> {
        let height = rows.len() as u64;
        let width = rows.iter().map(Vec::len).max().unwrap_or(0) as u64;
        if u64::from(origin.row.get()) + height > u64::from(zenkai_types::MAX_ROWS)
            || u64::from(origin.col.get()) + width > u64::from(zenkai_types::MAX_COLS)
        {
            return Err(EngineError::Rejected(format!(
                "{height} rows by {width} columns starting at {origin} do not fit in a sheet"
            )));
        }
        rows.iter()
            .flatten()
            .try_for_each(|text| check_input(text))?;
        if rows.is_empty() || width == 0 {
            return Ok(());
        }
        let end = CellPos::new(
            origin
                .row
                .offset(i64::try_from(height).unwrap_or(i64::MAX) - 1),
            origin
                .col
                .offset(i64::try_from(width).unwrap_or(i64::MAX) - 1),
        );
        let target = Range::new(origin, end);
        let plan = {
            let sheet_data = &self
                .model
                .get_model()
                .workbook
                .worksheet(sheet.0)
                .map_err(|_| EngineError::UnknownSheet(sheet))?
                .sheet_data;
            plan_inputs(sheet_data, origin, rows, width as usize)?
        };
        self.log_content(sheet, target);
        let written = self.model.write_within(sheet, target, |model| {
            // Inside a caller's edit group the begin fails and the caller ends the group.
            let own_group = model.begin_edit_group().is_ok();
            let was_paused = model.is_evaluation_paused();
            model.pause_evaluation();
            let writing = tracing::info_span!("inputs_write").entered();
            let mut written = plan.tail.iter().try_for_each(|pos| {
                model
                    .range_clear_contents(&Area {
                        sheet: sheet.0,
                        row: row_i32(pos.row),
                        column: col_i32(pos.col),
                        width: 1,
                        height: 1,
                    })
                    .map_err(rejected)
            });
            for run in &plan.runs {
                if written.is_err() {
                    break;
                }
                written = paste_run(model, sheet, run.origin, run.rows);
            }
            if written.is_ok() {
                written = select(model, sheet, target);
            }
            drop(writing);
            let _span = tracing::info_span!("inputs_recalculate").entered();
            let ended = if own_group {
                model.end_edit_group().map_err(rejected)
            } else {
                if !was_paused {
                    model.resume_evaluation();
                    model.evaluate();
                }
                Ok(())
            };
            written.and(ended)
        });
        self.settled(written)
    }

    fn sort(
        &mut self,
        sheet: SheetId,
        range: Range,
        key: ColIdx,
        descending: bool,
    ) -> Result<(), EngineError> {
        self.check_sort_range(sheet, range)?;
        let (rows, skipped) = self.shown_and_hidden_rows(sheet, range)?;
        let (data_rows, target) = match rows.split_first() {
            Some((top, rest @ [_, ..]))
                if *top == range.start.row && self.sort_range_has_header(sheet, range)? =>
            {
                let below = RowIdx::clamped(i64::from(top.get()) + 1);
                (
                    rest,
                    Range::new(CellPos::new(below, range.start.col), range.end),
                )
            }
            _ => (&rows[..], range),
        };
        let Some(moves) = self.sorted_moves(sheet, target, data_rows, key, descending)? else {
            return Ok(());
        };
        self.apply_row_moves(sheet, target, &moves, &skipped)
    }

    fn remove_duplicate_rows(
        &mut self,
        sheet: SheetId,
        range: Range,
        headers: HeaderRow,
        key_columns: &[ColIdx],
    ) -> Result<RemovedRows, EngineError> {
        self.model
            .get_model()
            .workbook
            .worksheet(sheet.0)
            .map_err(|_| EngineError::UnknownSheet(sheet))?;
        let columns: Vec<i32> = key_columns.iter().map(|col| col_i32(*col)).collect();
        let followed = self.following_rows(sheet, || {
            let removed = self
                .model
                .duplicate_rows(&area(sheet, range), headers.rows(), &columns)
                .map_err(engine_error)?;
            Ok(RowMoves::removed(range, &removed))
        })?;
        let styled = self.range_has_style(sheet, range);
        self.log_content(sheet, range);
        let rows = self
            .model
            .write_removing_within(sheet, range, |model| {
                model.remove_duplicate_rows(&area(sheet, range), headers.rows(), &columns)
            })
            .map_err(engine_error);
        if rows.is_ok() {
            self.follow_rows(sheet, followed);
        }
        let rows = self.settled(rows)?;
        if rows.removed > 0 {
            self.log_move(sheet, CellMove::Mixed(range));
            self.model.count_moved_edit();
            if styled {
                self.model.count_copy_edit();
            }
        }
        Ok(rows.into())
    }

    // Ctrl+Enter: `text` typed at `from` goes into every cell of `range`, formulas
    // shifted for each cell, in one undo step. As in Excel, rows a filter hides are skipped.
    fn fill_with(
        &mut self,
        sheet: SheetId,
        from: CellPos,
        text: &str,
        range: Range,
    ) -> Result<(), EngineError> {
        check_input(text)?;
        // Refused before anything is written, so a huge selection leaves no partial edit.
        if range.cell_count() > MAX_FILL_CELLS {
            return Err(EngineError::FillTooManyCells);
        }
        if self.share_typed(sheet, from, text, range)? {
            return Ok(());
        }
        let rows = tracing::info_span!("fill_texts")
            .in_scope(|| self.extended_inputs(sheet, from, text, range))?;
        let skipped = self.skipped_rows(sheet, range)?;
        self.fill_rows(sheet, range, &rows, &skipped)
    }

    fn extend(
        &mut self,
        sheet: SheetId,
        source: Range,
        target: Range,
        mode: FillMode,
    ) -> Result<(), EngineError> {
        let never = AtomicBool::new(false);
        self.extend_watched(sheet, source, target, mode, &mut Watch::cancel_only(&never))
    }

    fn fill_outlook(&self, sheet: SheetId, source: Range, direction: FillDirection) -> FillOutlook {
        let lines = 0..source_line_count(source, direction);
        let continues = |mode| {
            lines.clone().any(|index| {
                self.series(sheet, source_line(source, direction, index), mode)
                    .is_some()
            })
        };
        if continues(FillMode::Auto) {
            FillOutlook::Series
        } else if continues(FillMode::Series) {
            FillOutlook::Copies
        } else {
            FillOutlook::CopiesOnly
        }
    }

    // The scan for the end of the neighbour's data and the fill share one edit, so a run
    // far past the visible rows never costs the UI thread anything.
    fn fill_down_to_data(
        &mut self,
        sheet: SheetId,
        source: Range,
        mode: FillMode,
    ) -> Result<FilledDown, EngineError> {
        let plan = {
            let contents = self.contents(sheet)?;
            plan_fill_down(
                |pos| contents(pos).is_filled(),
                source,
                self.used_end(sheet).row,
            )
        };
        if let FilledDown::Filled { last, .. } = plan {
            let target = Range::new(source.start, CellPos::new(last, source.end.col));
            self.extend(sheet, source, target, mode)?;
        }
        Ok(plan)
    }

    fn copy(&self, sheet: SheetId, range: Range) -> Result<Copied, EngineError> {
        self.copy_unless_cancelled(sheet, range, &AtomicBool::new(false))
    }

    fn paste(
        &mut self,
        sheet: SheetId,
        at: CellPos,
        copied: &Copied,
        cut: bool,
    ) -> Result<(), EngineError> {
        let field = |name: &str| {
            copied
                .payload
                .get(name)
                .cloned()
                .ok_or_else(|| rejected(format!("clipboard payload lacks {name}")))
        };
        let parse = |e: serde_json::Error| rejected(e.to_string());
        let data: ClipboardData = serde_json::from_value(field("data")?).map_err(parse)?;
        let source_sheet: u32 = serde_json::from_value(field("sheet")?).map_err(parse)?;
        let source_range: (i32, i32, i32, i32) =
            serde_json::from_value(field("range")?).map_err(parse)?;
        let conditional_formats: Vec<(String, CfRule)> =
            serde_json::from_value(field("conditional_formats")?).map_err(parse)?;
        let (first_row, first_col, last_row, last_col) = source_range;
        let corner = |row: i32, col: i32| {
            CellPos::new(
                RowIdx::clamped(i64::from(row) - 1),
                ColIdx::clamped(i64::from(col) - 1),
            )
        };
        let copied_part = Range::new(corner(first_row, first_col), corner(last_row, last_col));
        let lines = copied.lines.filter(|_| cut);
        let source = lines.unwrap_or(copied_part);
        let target = Range::new(
            at,
            CellPos::new(
                at.row.offset(i64::from(source.rows()) - 1),
                at.col.offset(i64::from(source.cols()) - 1),
            ),
        );
        self.check_paste_rows(sheet, target)?;
        self.model
            .edit_keeping_cells(|model| select(model, sheet, Range::single(at)))?;
        self.log_content(sheet, target);
        if cut {
            self.log_content(SheetId(source_sheet), source);
        }
        let brings_rules = !conditional_formats.is_empty();
        let write = |model: &mut UserModel<'static>| {
            if let Some(lines) = lines {
                let first = (row_i32(lines.start.row), col_i32(lines.start.col));
                let last = (row_i32(lines.end.row), col_i32(lines.end.col));
                let lines = (first.0, first.1, last.0, last.1);
                return model.paste_cut_lines(source_sheet, source_range, &data, lines);
            }
            model.paste_from_clipboard_with_conditional_formats(
                source_sheet,
                source_range,
                &data,
                &conditional_formats,
                cut,
            )
        };
        let pasted = if cut {
            write(&mut self.model).map_err(rejected)
        } else {
            self.naming_headers(sheet, &[target], |book| {
                book.model
                    .write_within(sheet, target, write)
                    .map_err(rejected)
            })
        };
        let pasted = pasted.inspect(|()| {
            if copied.styled {
                self.model.count_copy_edit();
            }
            // The formats and sizes of whole lines, and the rules over the cells, came too.
            if lines.is_some() || brings_rules {
                self.model.count_style_edit();
            }
            // Other cells' formulas that pointed into the cut range were rewritten too,
            // and none of them is logged.
            if cut {
                self.model.record_unknown();
                self.log_move(SheetId(source_sheet), CellMove::Mixed(source));
                self.log_overwritten(sheet, [target]);
                self.log_move(sheet, CellMove::Cut);
            }
        });
        self.settled(pasted)
    }

    fn paste_special(
        &mut self,
        sheet: SheetId,
        target: Range,
        copied: &Copied,
        content: PasteContent,
        orientation: Orientation,
        blanks: Blanks,
    ) -> Result<Vec<Range>, EngineError> {
        let pasted =
            paste_special::paste_special(self, sheet, target, copied, content, orientation, blanks);
        self.settled(pasted)
    }

    fn math_losses(
        &self,
        sheet: SheetId,
        target: Range,
        math: &MathPaste<'_>,
        cancel: &AtomicBool,
    ) -> Result<Vec<Loss>, EngineError> {
        paste_operation::plan(self, sheet, target, math, cancel).map(|plan| plan.losses)
    }

    fn paste_math(
        &mut self,
        sheet: SheetId,
        target: Range,
        math: &MathPaste<'_>,
        approved: &[Loss],
        cancel: &AtomicBool,
    ) -> Result<MathPasted, EngineError> {
        paste_operation::paste_math(self, sheet, target, math, approved, cancel)
    }

    // Ctrl+D / Ctrl+R: the first row (or column) of the target is extended over the rest
    // with references shifted and its cells' formats copied whole, as in Excel; a single
    // row (or column) extends the one above (or left). Rows a filter hides are skipped.
    fn fill(&mut self, sheet: SheetId, target: Range, down: bool) -> Result<(), EngineError> {
        let source_line = if down {
            if target.rows() == 1 {
                target.start.row.get().checked_sub(1)
            } else {
                Some(target.start.row.get())
            }
        } else if target.cols() == 1 {
            target.start.col.get().checked_sub(1).map(u32::from)
        } else {
            Some(u32::from(target.start.col.get()))
        };
        let Some(source_line) = source_line else {
            return Ok(());
        };
        let rest = match (down, target.rows() == 1, target.cols() == 1) {
            (true, true, _) | (false, _, true) => target,
            (true, false, _) => Range::new(
                CellPos::new(target.start.row.offset(1), target.start.col),
                target.end,
            ),
            (false, _, false) => Range::new(
                CellPos::new(target.start.row, target.start.col.offset(1)),
                target.end,
            ),
        };
        if rest.cell_count() > MAX_FILL_CELLS {
            return Err(EngineError::FillTooManyCells);
        }
        let lines: Vec<(Option<Range>, Range)> = if down {
            (rest.start.col.get()..=rest.end.col.get())
                .map(|col| {
                    let col = ColIdx::clamped(i64::from(col));
                    let source = CellPos::new(RowIdx::clamped(i64::from(source_line)), col);
                    let line = Range::new(
                        CellPos::new(rest.start.row, col),
                        CellPos::new(rest.end.row, col),
                    );
                    (Some(Range::single(source)), line)
                })
                .collect()
        } else {
            (rest.start.row.get()..=rest.end.row.get())
                .map(|row| {
                    let row = RowIdx::clamped(i64::from(row));
                    let source = CellPos::new(row, ColIdx::clamped(i64::from(source_line)));
                    let line = Range::new(
                        CellPos::new(row, rest.start.col),
                        CellPos::new(row, rest.end.col),
                    );
                    (Some(Range::single(source)), line)
                })
                .collect()
        };
        let skipped = self.skipped_rows(sheet, rest)?;
        let lines = crate::auto_filter::lines_around(lines, &skipped);
        let sources = || lines.iter().filter_map(|(source, _)| *source);
        let styled = match (
            sources().map(|source| source.start.row).min(),
            sources().map(|source| source.start.row).max(),
            sources().map(|source| source.start.col).min(),
            sources().map(|source| source.start.col).max(),
        ) {
            (Some(first_row), Some(last_row), Some(first_col), Some(last_col)) => self
                .range_has_style(
                    sheet,
                    Range::new(
                        CellPos::new(first_row, first_col),
                        CellPos::new(last_row, last_col),
                    ),
                ),
            _ => false,
        };
        let never = AtomicBool::new(false);
        let text_at: &TextAt = &|model, pos| {
            let (from_row, from_col) = if down {
                (source_line, u32::from(pos.col.get()))
            } else {
                (pos.row.get(), source_line)
            };
            model
                .extend_to(
                    sheet.0,
                    from_row as i32 + 1,
                    from_col as i32 + 1,
                    row_i32(pos.row),
                    col_i32(pos.col),
                )
                .map_err(rejected)
        };
        let prepared =
            self.prepare_lines(sheet, lines, text_at, &mut Watch::cancel_only(&never))?;
        // Asked before the undo step opens, so a fill that is refused changes nothing.
        self.check_lines(sheet, &prepared)?;
        self.log_bookkeeping(sheet, rest);
        self.forget_shown_ignores(sheet, rest, &skipped);
        let filled = self.naming_headers(sheet, &[rest], |book| {
            book.fill_lines(sheet, rest, prepared)
        });
        self.settled(filled).inspect(|()| {
            if styled {
                self.model.count_copy_edit();
            }
            self.log_filled(sheet, rest, &skipped);
        })
    }

    fn clear_formats(&mut self, sheet: SheetId, range: Range) -> Result<(), EngineError> {
        let Some(target) = self.style_target(sheet, range)? else {
            return Ok(());
        };
        let cleared = self
            .model
            .range_clear_formatting(&area(sheet, target))
            .map_err(rejected);
        if cleared.is_ok() {
            self.model.count_number_format_edit();
            self.model.count_style_edit();
        }
        cleared
    }

    fn clear_all(&mut self, sheet: SheetId, range: Range) -> Result<(), EngineError> {
        self.clear_all_areas(sheet, &[range])
    }

    fn clear(&mut self, sheet: SheetId, range: Range) -> Result<(), EngineError> {
        self.naming_headers(sheet, &[range], |book| book.clear_contents(sheet, range))
    }

    fn apply_style(
        &mut self,
        sheet: SheetId,
        range: Range,
        change: StyleChange,
    ) -> Result<(), EngineError> {
        let flag = |on: bool| if on { "true" } else { "false" }.to_string();
        let hex = |color: Option<Rgb>| color.map_or_else(String::new, |c| format!("#{:06X}", c.0));
        if matches!(
            change,
            StyleChange::Wrap(true) | StyleChange::ShrinkToFit(true)
        ) {
            let target = self.formattable(sheet, range)?;
            let applied = self.as_one_undo_step(|book| {
                let (first, second) = match change {
                    StyleChange::Wrap(_) => ("alignment.wrap_text", "alignment.shrink_to_fit"),
                    _ => ("alignment.shrink_to_fit", "alignment.wrap_text"),
                };
                book.apply_style_path(sheet, target, first, "true")?;
                book.apply_style_path(sheet, target, second, "false")
            });
            if applied.is_ok() {
                self.model.count_style_edit();
            }
            return applied;
        }
        let number_format = matches!(change, StyleChange::NumberFormat(_));
        let (path, value) = match change {
            StyleChange::Bold(on) => ("font.b", flag(on)),
            StyleChange::Italic(on) => ("font.i", flag(on)),
            StyleChange::Underline(on) => ("font.u", flag(on)),
            StyleChange::Strike(on) => ("font.strike", flag(on)),
            StyleChange::Wrap(on) => ("alignment.wrap_text", flag(on)),
            StyleChange::ShrinkToFit(on) => ("alignment.shrink_to_fit", flag(on)),
            StyleChange::Rotation(rotation) => {
                let raw = match rotation {
                    Rotation::Degrees(angle) if !(-90..=90).contains(&angle) => {
                        return Err(rejected(format!(
                            "a text rotation is limited to -90 to 90 degrees, not {angle}"
                        )));
                    }
                    _ => raw_rotation_of(rotation),
                };
                let value = raw.map_or_else(String::new, |raw| raw.to_string());
                let target = self.formattable(sheet, range)?;
                let applied =
                    self.apply_style_path(sheet, target, "alignment.text_rotation", &value);
                if applied.is_ok() {
                    self.model.count_style_edit();
                }
                return applied;
            }
            StyleChange::FontName(name) => ("font.name", name.as_str().to_string()),
            StyleChange::FontSize(size) => ("font.size", size.to_string()),
            StyleChange::Borders(preset) => {
                let applied = self.apply_borders(sheet, range, preset);
                if applied.is_ok() {
                    self.model.count_style_edit();
                }
                return applied;
            }
            StyleChange::FontColor(color) => ("font.color", hex(color)),
            StyleChange::Fill(color) => ("fill.fg_color", hex(color)),
            StyleChange::Align(align) => (
                "alignment.horizontal",
                match align {
                    HAlign::General => "general",
                    HAlign::Left => "left",
                    HAlign::Center => "center",
                    HAlign::Right => "right",
                    HAlign::CenterContinuous => "centerContinuous",
                }
                .to_string(),
            ),
            StyleChange::VAlign(align) => (
                "alignment.vertical",
                match align {
                    VAlign::Top => "top",
                    VAlign::Center => "center",
                    VAlign::Bottom => "bottom",
                    VAlign::Justify => "justify",
                    VAlign::Distributed => "distributed",
                }
                .to_string(),
            ),
            StyleChange::NumberFormat(format) => ("num_fmt", format.code().to_string()),
        };
        let target = self.formattable(sheet, range)?;
        let applied = self.apply_style_path(sheet, target, path, &value);
        if applied.is_ok() {
            if number_format {
                self.model.count_number_format_edit();
            } else {
                self.model.count_style_edit();
            }
        }
        applied
    }

    fn paint_format(
        &mut self,
        source_sheet: SheetId,
        source: Range,
        target_sheet: SheetId,
        target: Range,
    ) -> Result<Range, EngineError> {
        let model = self.model.get_model();
        model
            .workbook
            .worksheet(source_sheet.0)
            .map_err(|_| EngineError::UnknownSheet(source_sheet))?;
        model
            .workbook
            .worksheet(target_sheet.0)
            .map_err(|_| EngineError::UnknownSheet(target_sheet))?;
        let painted = tiled_range(source, target).ok_or(EngineError::PastSheetEdge)?;
        let src_area = area(source_sheet, source);
        let tgt_area = area(target_sheet, target);
        self.sizing_new_columns(target_sheet, painted, |book| {
            let result = book
                .model
                .write_removing_within(target_sheet, painted, |model| {
                    model.paint_format(&src_area, &tgt_area)
                });
            match result {
                Ok(Some(_)) => {
                    book.model.count_number_format_edit();
                    book.model.count_style_edit();
                    Ok(painted)
                }
                Ok(None) => Ok(painted),
                Err(PaintFormatError::PastSheetEdge) => Err(EngineError::PastSheetEdge),
                Err(PaintFormatError::PatternNotSupported) => {
                    Err(EngineError::PaintPatternNotSupported)
                }
                Err(PaintFormatError::TooManyCells) => Err(EngineError::PaintTooManyCells),
                Err(PaintFormatError::Model(message)) => Err(rejected(message)),
            }
        })
    }

    fn set_number_format(
        &mut self,
        sheet: SheetId,
        range: Range,
        code: &str,
    ) -> Result<(), EngineError> {
        check_format_code(code)?;
        let target = self.formattable(sheet, range)?;
        let applied = self.apply_style_path(sheet, target, "num_fmt", code);
        if applied.is_ok() {
            self.model.count_number_format_edit();
        }
        applied
    }

    // IronCalc has no batch write, so each cell is its own undo step; evaluation waits
    // until the last one so the workbook recalculates once.
    fn set_scattered_inputs(
        &mut self,
        sheet: SheetId,
        inputs: &[(CellPos, String)],
    ) -> Result<(), EngineError> {
        for (_, text) in inputs {
            check_input(text)?;
        }
        let cells: Vec<CellPos> = inputs.iter().map(|(pos, _)| *pos).collect();
        self.forget_scattered_ignores(sheet, &cells);
        for pos in cells {
            self.log_bookkeeping(sheet, Range::single(pos));
        }
        self.model.pause_evaluation();
        let written = inputs.iter().try_for_each(|(pos, text)| {
            self.model
                .set_user_input(sheet.0, row_i32(pos.row), col_i32(pos.col), text)
                .map_err(rejected)
        });
        self.model.resume_evaluation();
        self.model.evaluate();
        self.settled(written)
    }

    fn set_rows_hidden(
        &mut self,
        sheet: SheetId,
        range: Range,
        hidden: bool,
    ) -> Result<(), EngineError> {
        let updated = self.model.edit_keeping_cells(|model| {
            model.set_rows_hidden_in_bulk(
                sheet.0,
                row_i32(range.start.row),
                row_i32(range.end.row),
                hidden,
            )
        });
        self.model.invalidate_hidden_rows(sheet);
        updated
            .map_err(rejected)
            .inspect(|()| self.model.count_style_edit())
    }

    fn set_columns_hidden(
        &mut self,
        sheet: SheetId,
        range: Range,
        hidden: bool,
    ) -> Result<(), EngineError> {
        self.model
            .edit_keeping_cells(|model| {
                model.set_columns_hidden_in_bulk(
                    sheet.0,
                    col_i32(range.start.col),
                    col_i32(range.end.col),
                    hidden,
                )
            })
            .map_err(rejected)
            .inspect(|()| self.model.count_style_edit())
    }

    fn undo(&mut self) -> Result<(), EngineError> {
        self.settle_step();
        Arc::make_mut(&mut self.ignored).clear_transient_step();
        if let Some(op) = Arc::make_mut(&mut self.ignored).pop_undo(self.model.undo_depth()) {
            self.ignore_replayed(&op);
            return Ok(());
        }
        self.step_history(HistoryStep::Undo).map(|_| ())
    }

    fn redo(&mut self) -> Result<(), EngineError> {
        self.settle_step();
        Arc::make_mut(&mut self.ignored).clear_transient_step();
        if let Some(op) = Arc::make_mut(&mut self.ignored).pop_redo(self.model.undo_depth()) {
            self.ignore_replayed(&op);
            return Ok(());
        }
        self.step_history(HistoryStep::Redo).map(|_| ())
    }

    fn sizes(&self, sheet: SheetId) -> SheetSizes {
        let Ok(ws) = self.model.get_model().workbook.worksheet(sheet.0) else {
            return SheetSizes::default();
        };
        let width_by_default = self.stored_default_width(ws);
        // Inserting columns keeps the ranges it pushes past the sheet, so undo restores them.
        let entries = ws
            .cols
            .iter()
            .filter(|c| c.min <= i32::from(zenkai_types::MAX_COLS))
            .map(|c| {
                (
                    c.min.max(1),
                    c.max.min(MAX_COL_NUMBER),
                    own_width(c, width_by_default),
                )
            });
        let mut columns: Vec<ColumnSpan> = column_units::first_wins(entries)
            .into_iter()
            .filter_map(|(first, last, width)| {
                Some(ColumnSpan {
                    first: ColIdx::clamped(i64::from(first) - 1),
                    last: ColIdx::clamped(i64::from(last) - 1),
                    width: width?,
                })
            })
            .collect();
        columns.sort_by_key(|span| span.first);
        let (default_column_width, default_row_height) = self.default_sizes_of(ws);
        let default_pixels = default_row_height.unwrap_or(zenkai_types::DEFAULT_ROW_HEIGHT);
        let rows = ws
            .rows
            .iter()
            .filter(|r| r.custom_height || r.hidden || shows_automatic(r.height, default_pixels))
            .map(|r| {
                let height = if r.hidden { 0.0 } else { row_pixels(r.height) };
                (RowIdx::clamped(i64::from(r.r) - 1), height)
            })
            .collect();
        SheetSizes {
            columns,
            rows,
            default_column_width,
            default_row_height,
        }
    }

    fn set_column_width(
        &mut self,
        sheet: SheetId,
        col: ColIdx,
        pixels: f32,
    ) -> Result<(), EngineError> {
        // Excel's widest column is 255 characters; a non-finite drag maps to zero.
        let pixels = if pixels.is_finite() {
            f64::from(pixels)
        } else {
            0.0
        };
        let width = column_units::stored_width(pixels);
        let column = col_i32(col);
        self.model
            .edit_keeping_cells(|model| {
                model.set_columns_width(sheet.0, column, column, width * COLUMN_WIDTH_FACTOR)
            })
            .map_err(rejected)
            .inspect(|()| self.model.count_style_edit())
    }

    fn set_row_height(
        &mut self,
        sheet: SheetId,
        row: RowIdx,
        pixels: f32,
    ) -> Result<(), EngineError> {
        let row = row_i32(row);
        let height = height_of(pixels);
        self.model
            .edit_keeping_cells(|model| model.set_rows_height(sheet.0, row, row, height))
            .map_err(rejected)
            .inspect(|()| self.model.count_style_edit())
    }

    fn set_default_column_width(&mut self, sheet: SheetId, pixels: f32) -> Result<(), EngineError> {
        let pixels = visible_pixels(pixels)?;
        let width = column_units::stored_width(pixels);
        let ws = self
            .model
            .get_model()
            .workbook
            .worksheet(sheet.0)
            .map_err(rejected)?;
        let by_default = self.stored_default_width(ws);
        // Where entries overlap the first decides, and one pushed past the sheet by an
        // insert names no column of it.
        let entries = ws
            .cols
            .iter()
            .filter(|col| col.min <= MAX_COL_NUMBER)
            .map(|col| {
                (
                    col.min.max(1),
                    col.max.min(MAX_COL_NUMBER),
                    !col.hidden && follows_default(col, by_default),
                )
            });
        let styled: Vec<(i32, i32, f64)> = column_units::first_wins(entries)
            .into_iter()
            .filter(|(_, _, follows)| *follows)
            .map(|(first, last, _)| (first, last, width * COLUMN_WIDTH_FACTOR))
            .collect();
        self.as_one_undo_step(|book| {
            book.change_default_sizes(sheet, |sizes| sizes.column_width = Some(width))?;
            if styled.is_empty() {
                return Ok(());
            }
            book.model
                .edit_keeping_cells(|model| model.set_column_widths_by_default(sheet.0, &styled))
                .map_err(rejected)
                .inspect(|()| book.model.count_style_edit())
        })
    }

    fn set_default_row_height(&mut self, sheet: SheetId, pixels: f32) -> Result<(), EngineError> {
        let points = (visible_pixels(pixels)? / PIXELS_PER_POINT).clamp(0.0, MAX_ROW_POINTS);
        // IronCalc reads the first entry that names a row; one a file repeats after it
        // does not say what the row is.
        let mut seen = std::collections::HashSet::new();
        let automatic: Vec<i32> = self
            .model
            .get_model()
            .workbook
            .worksheet(sheet.0)
            .map_err(rejected)?
            .rows
            .iter()
            .filter(|row| seen.insert(row.r))
            .filter(|row| !row.custom_height && !row.hidden)
            .map(|row| row.r)
            .collect();
        self.as_one_undo_step(|book| {
            book.change_default_sizes(sheet, |sizes| sizes.row_height = Some(points))?;
            book.model
                .edit_keeping_cells(|model| {
                    let heights: Vec<(i32, f64)> = automatic
                        .iter()
                        .map(|row| (*row, points * ROW_HEIGHT_FACTOR))
                        .collect();
                    model.set_row_heights(sheet.0, &heights)
                })
                .map_err(rejected)
        })
    }

    fn set_row_heights(
        &mut self,
        sheet: SheetId,
        heights: &[(RowIdx, f32)],
    ) -> Result<(), EngineError> {
        if heights.is_empty() {
            return Ok(());
        }
        let heights: Vec<(i32, f64)> = heights
            .iter()
            .map(|(row, pixels)| (row_i32(*row), height_of(*pixels)))
            .collect();
        self.model
            .edit_keeping_cells(|model| model.set_row_heights(sheet.0, &heights))
            .map_err(rejected)
            .inspect(|()| self.model.count_style_edit())
    }

    fn fit_row_heights(
        &mut self,
        sheet: SheetId,
        heights: &[(RowIdx, f32)],
    ) -> Result<(), EngineError> {
        if heights.is_empty() {
            return Ok(());
        }
        let heights: Vec<(i32, f64)> = heights
            .iter()
            .map(|(row, pixels)| (row_i32(*row), height_of(*pixels)))
            .collect();
        self.model
            .edit_keeping_cells(|model| model.fit_row_heights(sheet.0, &heights))
            .map_err(rejected)
            .inspect(|()| self.model.count_style_edit())
    }

    fn set_column_widths(
        &mut self,
        sheet: SheetId,
        runs: &[(ColIdx, ColIdx, f32)],
    ) -> Result<(), EngineError> {
        if runs.is_empty() {
            return Ok(());
        }
        let runs: Vec<(i32, i32, f64)> = runs
            .iter()
            .map(|(first, last, pixels)| {
                let width = column_units::stored_width(f64::from(*pixels));
                (col_i32(*first), col_i32(*last), width * COLUMN_WIDTH_FACTOR)
            })
            .collect();
        self.model
            .edit_keeping_cells(|model| model.set_column_widths(sheet.0, &runs))
            .map_err(rejected)
            .inspect(|()| self.model.count_style_edit())
    }

    fn column_sizes(&self, sheet: SheetId, cols: &[ColIdx]) -> Vec<LineSize> {
        let Ok(ws) = self.model.get_model().workbook.worksheet(sheet.0) else {
            let missing = LineSize {
                pixels: zenkai_types::DEFAULT_COL_WIDTH,
                own: false,
            };
            return vec![missing; cols.len()];
        };
        let by_default = LineSize {
            pixels: self
                .default_sizes_of(ws)
                .0
                .unwrap_or(zenkai_types::DEFAULT_COL_WIDTH),
            own: false,
        };
        let width_by_default = self.stored_default_width(ws);
        let entries = ws
            .cols
            .iter()
            .filter(|col| col.min <= MAX_COL_NUMBER)
            .map(|col| {
                (
                    col.min.max(1),
                    col.max.min(MAX_COL_NUMBER),
                    own_width(col, width_by_default),
                )
            });
        let mut pieces = column_units::first_wins(entries);
        pieces.sort_by_key(|(first, _, _)| *first);
        cols.iter()
            .map(|col| {
                let at = col_i32(*col);
                let next = pieces.partition_point(|(_, last, _)| *last < at);
                match pieces.get(next) {
                    Some((first, _, Some(pixels))) if *first <= at => LineSize {
                        pixels: *pixels,
                        own: true,
                    },
                    _ => by_default,
                }
            })
            .collect()
    }

    fn row_sizes(&self, sheet: SheetId, rows: &[RowIdx]) -> Vec<LineSize> {
        let Ok(ws) = self.model.get_model().workbook.worksheet(sheet.0) else {
            let missing = LineSize {
                pixels: zenkai_types::DEFAULT_ROW_HEIGHT,
                own: false,
            };
            return vec![missing; rows.len()];
        };
        let by_default = LineSize {
            pixels: self
                .default_sizes_of(ws)
                .1
                .unwrap_or(zenkai_types::DEFAULT_ROW_HEIGHT),
            own: false,
        };
        rows.iter()
            .map(|row| match ws.row_entry(row_i32(*row)) {
                Some(entry) if entry.hidden => LineSize {
                    pixels: 0.0,
                    own: true,
                },
                Some(entry) if entry.custom_height => LineSize {
                    pixels: row_pixels(entry.height),
                    own: true,
                },
                Some(entry) if shows_automatic(entry.height, by_default.pixels) => LineSize {
                    pixels: row_pixels(entry.height),
                    own: false,
                },
                _ => by_default,
            })
            .collect()
    }

    fn frozen(&self, sheet: SheetId) -> (u32, u16) {
        let rows = self.model.get_frozen_rows_count(sheet.0).unwrap_or(0);
        let cols = self.model.get_frozen_columns_count(sheet.0).unwrap_or(0);
        (
            u32::try_from(rows).unwrap_or(0),
            u16::try_from(cols).unwrap_or(0),
        )
    }

    fn set_frozen(&mut self, sheet: SheetId, rows: u32, cols: u16) -> Result<(), EngineError> {
        let rows = i32::try_from(rows).map_err(|e| rejected(e.to_string()))?;
        self.model
            .edit_keeping_cells(|model| {
                // Paused before the group so closing it does not evaluate: freezing panes
                // changes no value, and an evaluation would re-roll volatile formulas.
                let was_paused = model.is_evaluation_paused();
                model.pause_evaluation();
                let set = model.begin_edit_group().and_then(|()| {
                    let frozen = model
                        .set_frozen_rows_count(sheet.0, rows)
                        .and_then(|()| model.set_frozen_columns_count(sheet.0, i32::from(cols)));
                    frozen.and(model.end_edit_group())
                });
                if !was_paused {
                    model.resume_evaluation();
                }
                set
            })
            .map_err(rejected)
            .inspect(|()| self.model.count_style_edit())
    }

    // A sheet the model does not hold reads as shown, the state of a file that says nothing.
    fn gridlines_shown(&self, sheet: SheetId) -> bool {
        self.model.get_show_grid_lines(sheet.0).unwrap_or(true)
    }

    fn set_gridlines_shown(&mut self, sheet: SheetId, shown: bool) -> Result<(), EngineError> {
        self.model
            .edit_keeping_cells(|model| model.set_show_grid_lines(sheet.0, shown))
            .map_err(rejected)
            .inspect(|()| self.model.count_style_edit())
    }

    fn headings_shown(&self, sheet: SheetId) -> bool {
        self.model.get_show_row_col_headers(sheet.0).unwrap_or(true)
    }

    fn set_headings_shown(&mut self, sheet: SheetId, shown: bool) -> Result<(), EngineError> {
        self.model
            .edit_keeping_cells(|model| model.set_show_row_col_headers(sheet.0, shown))
            .map_err(rejected)
            .inspect(|()| self.model.count_style_edit())
    }

    fn insert_rows(&mut self, sheet: SheetId, at: RowIdx, count: u32) -> Result<(), EngineError> {
        let insert = self.row_insert(sheet, at.get(), count)?;
        let op = LineOp {
            axis: LineAxis::Row,
            change: LineChange::Insert,
            at: at.get(),
            count,
        };
        self.insert_rows_filling_tables(sheet, op, |book| {
            book.model
                .insert_rows_with_formats(sheet.0, insert)
                .map_err(rejected)
        })
    }

    fn delete_rows(&mut self, sheet: SheetId, at: RowIdx, count: u32) -> Result<(), EngineError> {
        let rows = i32::try_from(count).map_err(|e| rejected(e.to_string()))?;
        let op = LineOp {
            axis: LineAxis::Row,
            change: LineChange::Delete,
            at: at.get(),
            count,
        };
        self.edit_lines(sheet, op, |book| {
            book.model
                .delete_rows(sheet.0, row_i32(at), rows)
                .map_err(rejected)
        })
    }

    fn insert_columns(
        &mut self,
        sheet: SheetId,
        at: ColIdx,
        count: u16,
    ) -> Result<(), EngineError> {
        let op = LineOp {
            axis: LineAxis::Column,
            change: LineChange::Insert,
            at: u32::from(at.get()),
            count: u32::from(count),
        };
        let ws = self
            .model
            .get_model()
            .workbook
            .worksheet(sheet.0)
            .map_err(rejected)?;
        let width = self.stored_default_width(ws);
        self.insert_columns_into_tables(sheet, op, |book| {
            book.model
                .insert_columns_of_width(sheet.0, col_i32(at), i32::from(count), width)
                .map_err(rejected)
        })
    }

    fn delete_columns(
        &mut self,
        sheet: SheetId,
        at: ColIdx,
        count: u16,
    ) -> Result<(), EngineError> {
        self.delete_columns_before(sheet, at, count, &[])
    }

    fn merged(&self, sheet: SheetId) -> Vec<Range> {
        self.model
            .get_model()
            .workbook
            .worksheet(sheet.0)
            .map(|ws| {
                ws.merge_cells
                    .iter()
                    .filter_map(|m| {
                        let range = Range::parse_a1(m);
                        if range.is_none() {
                            tracing::warn!(merge = %m, "ignoring a merged range that does not parse");
                        }
                        range
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn cell_notes(&self, sheet: SheetId) -> Result<Arc<[CellNote]>, EngineError> {
        let id = self
            .sheet_key(sheet)
            .ok_or(EngineError::UnknownSheet(sheet))?;
        Ok(self.carried.cell_notes(id))
    }

    fn delete_notes(
        &mut self,
        sheet: SheetId,
        areas: &[Range],
    ) -> Result<NotesDeleted, EngineError> {
        self.delete_notes_matching(sheet, areas, None)
    }

    fn set_note_text(
        &mut self,
        sheet: SheetId,
        at: CellPos,
        text: &str,
    ) -> Result<NoteEdit, EngineError> {
        let id = self
            .sheet_key(sheet)
            .ok_or(EngineError::UnknownSheet(sheet))?;
        match self.carried.notes_state(id) {
            NotesState::None => return Err(EngineError::NoteGone),
            NotesState::Unreadable => return Err(EngineError::NotesUnreadable),
            NotesState::Readable => {}
        }
        let (edit, taken) = self.carried.set_note_text(id, at, text)?;
        if let Some(taken) = taken {
            self.model
                .edit_keeping_cells(|model| model.push_empty_step());
            let depth = self.depth_before_last_edit();
            self.carried.record_notes_change(id, taken, depth);
            self.settle_step();
        }
        Ok(edit)
    }

    fn add_note(
        &mut self,
        sheet: SheetId,
        at: CellPos,
        author: Option<&str>,
        text: &str,
    ) -> Result<(), EngineError> {
        let id = self
            .sheet_key(sheet)
            .ok_or(EngineError::UnknownSheet(sheet))?;
        let taken = self.carried.add_note(id, at, author, text)?;
        self.model
            .edit_keeping_cells(|model| model.push_empty_step());
        let depth = self.depth_before_last_edit();
        self.carried.record_notes_change(id, taken, depth);
        self.settle_step();
        Ok(())
    }

    fn number_text_flag(&self, sheet: SheetId, pos: CellPos) -> bool {
        self.number_text_at(sheet, pos).is_some()
    }

    fn number_text_ignored(&self, sheet: SheetId, pos: CellPos) -> bool {
        self.sheet_key(sheet)
            .is_some_and(|id| self.ignored.is_ignored(id, pos))
    }

    fn convert_number_text(
        &mut self,
        sheet: SheetId,
        range: Range,
    ) -> Result<NumberTextOutcome, EngineError> {
        let scan = self.scan_number_text(sheet, range, &AtomicBool::new(false))?;
        self.apply_number_text(sheet, &scan)
    }

    fn scan_number_text(
        &self,
        sheet: SheetId,
        range: Range,
        cancel: &AtomicBool,
    ) -> Result<NumberTextScan, EngineError> {
        let mut cells = self.content_cells_in(sheet, range)?;
        cells.sort_by_key(|pos| (pos.row, pos.col));
        let Some(id) = self.sheet_key(sheet) else {
            return Err(EngineError::UnknownSheet(sheet));
        };
        let mut merged = self.merged(sheet);
        merged.sort_by_key(|area| (area.start.row, area.start.col, area.end.row, area.end.col));
        let hidden: HashSet<u32> = self.model.with_hidden_rows(sheet, |rows| {
            rows.iter()
                .filter_map(|row| u32::try_from(*row - 1).ok())
                .collect()
        })?;
        let mut scan = NumberTextScan::default();
        let mut active: Vec<Range> = Vec::new();
        let mut merge_at = 0;
        for (index, pos) in cells.into_iter().enumerate() {
            if index.is_multiple_of(1024) && cancel.load(Ordering::Relaxed) {
                return Err(EngineError::Cancelled);
            }
            let text = self.cell_text(sheet, pos);
            if text.is_some() && self.ignored.is_ignored(id, pos) {
                continue;
            }
            while merge_at < merged.len() && merged[merge_at].start.row <= pos.row {
                active.push(merged[merge_at]);
                merge_at += 1;
            }
            active.retain(|area| area.end.row >= pos.row);
            if active.iter().any(|area| area.contains(pos)) {
                scan.merged += 1;
                continue;
            }
            let Some(text) = text else {
                continue;
            };
            let Some(parsed) = parse_number_text(&text, self.number_separators) else {
                continue;
            };
            if hidden.contains(&pos.row.get()) {
                scan.hidden = true;
            }
            // Currency, percent and parenthesized text convert as typed, as the
            // decision records; only a bare number can read ambiguously.
            let ambiguous = parsed.affix == Affix::Plain
                && is_ambiguous_text(&text, self.number_separators, parsed.value);
            match skip_reason(&parsed, ambiguous) {
                Some(SkipReason::LossyZeros) => scan.kept_zeros += 1,
                Some(SkipReason::LossyDigits) => scan.kept_long += 1,
                Some(SkipReason::Ambiguous) => scan.ambiguous += 1,
                None => scan.cells.push((pos, parsed.canonical)),
            }
        }
        Ok(scan)
    }

    fn apply_number_text(
        &mut self,
        sheet: SheetId,
        scan: &NumberTextScan,
    ) -> Result<NumberTextOutcome, EngineError> {
        let mut outcome = NumberTextOutcome {
            kept_zeros: scan.kept_zeros,
            kept_long: scan.kept_long,
            ambiguous: scan.ambiguous,
            merged: scan.merged,
            hidden: scan.hidden,
            converted: 0,
        };
        if scan.cells.is_empty() {
            return Ok(outcome);
        }
        self.log_bookkeeping(
            sheet,
            bounding_range(scan.cells.iter().map(|(pos, _)| *pos)),
        );
        self.convert_cells(sheet, &scan.cells)?;
        let converted: Vec<CellPos> = scan.cells.iter().map(|(pos, _)| *pos).collect();
        let failed = self.unconverted_cells(sheet, &converted);
        if !failed.is_empty() {
            tracing::error!(
                sheet = sheet.0,
                failed = failed.len(),
                "converted text stayed text; counting it as skipped"
            );
            outcome.converted = scan.cells.len() as u64 - failed.len() as u64;
            outcome.ambiguous += failed.len() as u64;
        } else {
            outcome.converted = scan.cells.len() as u64;
        }
        Ok(outcome)
    }

    fn flagged_number_text(
        &self,
        sheet: SheetId,
        range: Range,
        cancel: &AtomicBool,
    ) -> Result<Vec<CellPos>, EngineError> {
        let mut flagged = Vec::new();
        for (index, pos) in self.content_cells_in(sheet, range)?.into_iter().enumerate() {
            if index.is_multiple_of(1024) && cancel.load(Ordering::Relaxed) {
                return Err(EngineError::Cancelled);
            }
            if self.number_text_at(sheet, pos).is_some() {
                flagged.push(pos);
            }
        }
        Ok(flagged)
    }

    fn ignore_number_text(
        &mut self,
        sheet: SheetId,
        cells: &[CellPos],
        persistent: bool,
    ) -> Result<usize, EngineError> {
        let Some(id) = self.sheet_key(sheet) else {
            return Err(EngineError::UnknownSheet(sheet));
        };
        let flagged: Vec<CellPos> = cells
            .iter()
            .copied()
            .filter(|pos| self.number_text_at(sheet, *pos).is_some())
            .collect();
        if flagged.is_empty() {
            return Ok(0);
        }
        self.settle_step();
        Arc::make_mut(&mut self.ignored).add(
            sheet,
            id,
            &flagged,
            persistent,
            self.model.undo_depth(),
        )?;
        self.model.clear_redo();
        if persistent {
            self.log_bookkeeping(sheet, bounding_range(flagged.iter().copied()));
            self.rebuild_ignored_xml(sheet);
        }
        Ok(flagged.len())
    }

    fn filled_cells(&self, sheet: SheetId) -> Vec<CellPos> {
        let Ok(ws) = self.model.get_model().workbook.worksheet(sheet.0) else {
            return Vec::new();
        };
        let mut cells: Vec<CellPos> = ws
            .sheet_data
            .iter()
            .map(|(row, col, _)| {
                CellPos::new(
                    RowIdx::clamped(i64::from(row) - 1),
                    ColIdx::clamped(i64::from(col) - 1),
                )
            })
            .collect();
        cells.retain(|pos| !self.input(sheet, *pos).is_empty());
        cells.sort_by_key(|pos| (pos.row, pos.col));
        cells
    }

    fn filled_cells_within(&self, sheet: SheetId, range: Range, limit: usize) -> Vec<CellPos> {
        let mut cells = Vec::new();
        let Ok(ws) = self.model.get_model().workbook.worksheet(sheet.0) else {
            return cells;
        };
        walk_within(&ws.sheet_data, range, true, |row, col, cell| {
            if cells.len() >= limit {
                return ControlFlow::Break(());
            }
            if !matches!(cell, Cell::EmptyCell { .. }) {
                let pos = position(row, col);
                if !self.input(sheet, pos).is_empty() {
                    cells.push(pos);
                }
            }
            ControlFlow::Continue(())
        });
        cells
    }

    fn used_end(&self, sheet: SheetId) -> CellPos {
        self.model.used_end(sheet)
    }

    fn defined_names(&self) -> Vec<DefinedName> {
        // The raw list: the display form re-parses every formula against all names.
        self.model
            .get_model()
            .workbook
            .get_defined_names_with_scope()
            .into_iter()
            .map(|(name, scope, refers_to)| DefinedName {
                name,
                scope: scope.map(SheetId),
                refers_to,
            })
            .collect()
    }

    fn direct_precedents(&self, sheet: SheetId, pos: CellPos) -> Vec<(SheetId, Range)> {
        Workbook::direct_precedents(self, sheet, pos)
    }

    fn direct_dependents(&self, sheet: SheetId, pos: CellPos) -> DirectDependents {
        Workbook::direct_dependents(self, sheet, pos)
    }

    fn unknown_functions(&self) -> &[String] {
        self.model.unknown_functions()
    }

    fn unparsed_formulas(&self) -> usize {
        self.model.unparsed_formulas()
    }

    fn data_tables(&self) -> usize {
        self.model.data_tables()
    }

    fn conditional_formatting_rules_left_out(&self) -> usize {
        self.model.conditional_formatting_rules_left_out()
    }

    fn add_sheet(&mut self) -> Result<SheetId, EngineError> {
        self.model.new_sheet().map_err(rejected)?;
        self.last_sheet_change = SheetChangeCause::Command;
        self.sync_parser_tables(DroppedTables::Unresolved);
        let count = self.model.get_worksheets_properties().len();
        let added = SheetId(u32::try_from(count.saturating_sub(1)).unwrap_or(0));
        // Its key may have been another sheet's, added and undone or deleted before.
        if let Some(key) = self.sheet_key(added) {
            self.set_zoom(key, SheetZoom::default());
        }
        Ok(added)
    }

    // The copy lands right after the source, with formulas that pointed at the source
    // now pointing at the copy, as in Excel.
    fn duplicate_sheet(&mut self, sheet: SheetId) -> Result<(), EngineError> {
        let source = self.sheet_key(sheet).zip(self.sheet_name(sheet));
        let before = self.sheet_states();
        let zoom = self.zoom(sheet);
        let depth = self.model.undo_depth();
        self.model.duplicate_sheet(sheet.0).map_err(rejected)?;
        let copy = self
            .sheet_states()
            .into_iter()
            .find(|now| before.iter().all(|sheet| sheet.id != now.id));
        if let (Some((source, old)), Some(copy)) = (source, copy) {
            let edit = SheetEdit::Renamed {
                old: &old,
                new: &copy.name,
            };
            self.carried.sheet_copied(source, copy.id, edit, depth);
            self.set_zoom(copy.id, zoom);
        }
        self.model.record_unknown();
        self.last_sheet_change = SheetChangeCause::Command;
        self.sync_parser_tables(DroppedTables::Unresolved);
        self.settle_step();
        Ok(())
    }

    fn rename_sheet(&mut self, sheet: SheetId, name: &str) -> Result<(), EngineError> {
        let old = self.sheet_name(sheet).filter(|old| old != name);
        let before = self.sheet_states();
        let depth = self.model.undo_depth();
        self.model.rename_sheet(sheet.0, name).map_err(rejected)?;
        self.log_sheets_since(&before);
        if let Some(old) = old {
            let change = SheetEdit::Renamed {
                old: &old,
                new: name,
            };
            self.carried.sheet_changed(change, depth);
            self.last_sheet_change = SheetChangeCause::Command;
            self.sync_parser_tables(DroppedTables::Unresolved);
            self.settle_step();
        }
        Ok(())
    }

    // Like hiding, deleting never leaves the workbook without a visible sheet.
    fn delete_sheet(&mut self, sheet: SheetId) -> Result<(), EngineError> {
        if self.is_only_visible(sheet) {
            return Err(rejected(
                "the only visible sheet cannot be deleted".to_string(),
            ));
        }
        let id = self.sheet_key(sheet);
        let name = self.sheet_name(sheet);
        let tables = self.table_names(sheet);
        let before = self.sheet_states();
        let depth = self.model.undo_depth();
        self.model.delete_sheet(sheet.0).map_err(rejected)?;
        self.log_sheets_since(&before);
        if let Some(id) = id {
            self.carried.delete_sheet(id, depth);
            if Arc::make_mut(&mut self.ignored).delete_sheet(id, depth) {
                self.write_ignored_xml(id);
            }
            self.carried.sheet_deleted(id, depth);
        }
        if let Some(name) = name {
            let change = SheetEdit::Deleted {
                name: &name,
                tables: &tables,
            };
            self.carried.sheet_changed(change, depth);
        }
        // A sheet added next may take the identity of this one, so what is logged for it
        // no longer says what it did.
        self.model.record_unknown();
        self.last_sheet_change = SheetChangeCause::Command;
        self.keep_selection_visible();
        self.sync_parser_tables(DroppedTables::Unresolved);
        self.settle_step();
        Ok(())
    }

    fn move_sheet(&mut self, sheet: SheetId, to: u32) -> Result<(), EngineError> {
        self.model.move_sheet(sheet.0, to).map_err(rejected)?;
        if sheet.0 != to {
            self.last_sheet_change = SheetChangeCause::Command;
        }
        Ok(())
    }

    // No color on a sheet already showing no color still records an undo step so Ctrl+Z never
    // undoes an unrelated earlier edit.
    fn set_sheet_color(&mut self, sheet: SheetId, color: Option<Rgb>) -> Result<(), EngineError> {
        let color = color.map_or(Color::None, |rgb| Color::Rgb(format!("#{:06X}", rgb.0)));
        let unchanged = color != Color::None
            && self
                .model
                .get_worksheets_properties()
                .get(sheet.0 as usize)
                .is_some_and(|props| props.color == color);
        if unchanged {
            return Ok(());
        }
        self.model
            .edit_keeping_cells(|model| model.set_sheet_color(sheet.0, &color))
            .map_err(rejected)
            .inspect(|()| {
                self.model.count_style_edit();
                self.last_sheet_change = SheetChangeCause::Command;
            })
    }

    // A workbook keeps one visible sheet, so the last one is refused. The model also moves
    // its own selected sheet; the app picks the sheet it shows itself.
    fn hide_sheet(&mut self, sheet: SheetId) -> Result<(), EngineError> {
        let states = self.model.get_worksheets_properties();
        let visible = states
            .iter()
            .filter(|props| props.state == "visible")
            .count();
        let hidable = states
            .get(sheet.0 as usize)
            .is_some_and(|props| props.state == "visible");
        if !hidable || visible < 2 {
            return Err(rejected(
                "a sheet is hidden only while another one stays visible".to_string(),
            ));
        }
        self.model
            .edit_keeping_cells(|model| model.hide_sheet(sheet.0))
            .map_err(rejected)?;
        self.last_sheet_change = SheetChangeCause::Command;
        self.keep_selection_visible();
        Ok(())
    }

    // Only sheets that are hidden, never very hidden ones, and all in one undo step.
    fn unhide_sheets(&mut self, sheets: &[SheetId]) -> Result<(), EngineError> {
        let mut indices: Vec<u32> = sheets.iter().map(|sheet| sheet.0).collect();
        indices.sort_unstable();
        indices.dedup();
        if indices.is_empty() {
            return Ok(());
        }
        let states = self.model.get_worksheets_properties();
        let all_hidden = indices.iter().all(|index| {
            states
                .get(*index as usize)
                .is_some_and(|props| props.state == "hidden")
        });
        if !all_hidden {
            return Err(rejected("only hidden sheets can be unhidden".to_string()));
        }
        self.model
            .edit_keeping_cells(|model| {
                // Paused before the group so closing it does not evaluate: showing a sheet
                // changes no value, and an evaluation would re-roll volatile formulas.
                let was_paused = model.is_evaluation_paused();
                model.pause_evaluation();
                let unhidden = model.begin_edit_group().and_then(|()| {
                    let shown = indices
                        .iter()
                        .try_for_each(|index| model.unhide_sheet(*index));
                    shown.and(model.end_edit_group())
                });
                if !was_paused {
                    model.resume_evaluation();
                }
                unhidden
            })
            .map_err(rejected)?;
        self.last_sheet_change = SheetChangeCause::Command;
        self.keep_selection_visible();
        Ok(())
    }

    fn to_xlsx(&self) -> Result<Vec<u8>, EngineError> {
        let left = self.left_to_excel();
        let plan = crate::save::full_plan(self.model.get_model(), left, &self.carried)?;
        let (xlsx, _) = crate::save::write_full(plan, Cursor::new(Vec::new()))?;
        Ok(xlsx.into_inner())
    }

    // Each filter command is an inherent method of the same name in `auto_filter`, which a
    // call through `Workbook::` finds before the trait's.
    fn auto_filter(&self, sheet: SheetId) -> Option<FilterView> {
        Workbook::auto_filter(self, sheet)
    }

    // On: `range` gets the buttons, its first row the header. Off: every row it hid shows.
    fn toggle_auto_filter(&mut self, sheet: SheetId, range: Range) -> Result<(), EngineError> {
        Workbook::toggle_auto_filter(self, sheet, range)
    }

    fn filter_values(
        &self,
        sheet: SheetId,
        col: ColIdx,
        search: &str,
    ) -> Result<FilterList, EngineError> {
        Workbook::filter_values(self, sheet, col, search)
    }

    // `None` removes the column's criteria.
    fn set_column_filter(
        &mut self,
        sheet: SheetId,
        col: ColIdx,
        shown: Option<ShownValues>,
    ) -> Result<(), EngineError> {
        Workbook::set_column_filter(self, sheet, col, shown)
    }

    fn clear_filters(&mut self, sheet: SheetId) -> Result<(), EngineError> {
        Workbook::clear_filters(self, sheet)
    }

    fn sort_filter(
        &mut self,
        sheet: SheetId,
        col: ColIdx,
        descending: bool,
    ) -> Result<(), EngineError> {
        Workbook::sort_filter(self, sheet, col, descending)
    }
}

enum SortKey {
    Number(f64),
    Text(String),
    Bool(bool),
    Error,
    Blank,
}

impl SortKey {
    fn of(view: &CellView) -> SortKey {
        match view.kind {
            ValueKind::Number => view.number.map_or(SortKey::Blank, SortKey::Number),
            ValueKind::Text => SortKey::Text(view.text.to_lowercase()),
            ValueKind::Bool => SortKey::Bool(view.text.eq_ignore_ascii_case("true")),
            ValueKind::Error => SortKey::Error,
            ValueKind::Empty => SortKey::Blank,
        }
    }

    fn rank(&self) -> u8 {
        match self {
            SortKey::Number(_) => 0,
            SortKey::Text(_) => 1,
            SortKey::Bool(_) => 2,
            SortKey::Error => 3,
            SortKey::Blank => 4,
        }
    }

    fn compare(a: &SortKey, b: &SortKey, descending: bool) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        // Blanks stay last in both directions, as in Excel.
        match (a, b) {
            (SortKey::Blank, SortKey::Blank) => return Ordering::Equal,
            (SortKey::Blank, _) => return Ordering::Greater,
            (_, SortKey::Blank) => return Ordering::Less,
            _ => {}
        }
        let ascending = match (a, b) {
            (SortKey::Number(x), SortKey::Number(y)) => x.total_cmp(y),
            (SortKey::Text(x), SortKey::Text(y)) => x.cmp(y),
            (SortKey::Bool(x), SortKey::Bool(y)) => x.cmp(y),
            _ => a.rank().cmp(&b.rank()),
        };
        if descending {
            ascending.reverse()
        } else {
            ascending
        }
    }
}

// A least-squares line, as Excel's AutoFill trend: the value at step k is first + slope * k.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Trend {
    first: f64,
    slope: f64,
}

impl Trend {
    fn fit(values: &[f64]) -> Trend {
        let n = values.len() as f64;
        let mean_x = (n - 1.0) / 2.0;
        let mean_y = values.iter().sum::<f64>() / n;
        let (mut num, mut den) = (0.0, 0.0);
        for (i, y) in values.iter().enumerate() {
            let dx = i as f64 - mean_x;
            num += dx * (y - mean_y);
            den += dx * dx;
        }
        let slope = if den == 0.0 { 0.0 } else { num / den };
        Trend {
            first: mean_y - slope * mean_x,
            slope,
        }
    }

    // A single value counts up by `lone_step`.
    pub(crate) fn fit_or_step(values: &[f64], lone_step: f64) -> Trend {
        match values {
            [only] => Trend {
                first: *only,
                slope: lone_step,
            },
            _ => Trend::fit(values),
        }
    }

    pub(crate) fn at(self, step: f64) -> f64 {
        self.first + self.slope * step
    }
}

// The text a fill writes at a cell, given the model as it was before the fill.
type TextAt<'a> = dyn Fn(&Model, CellPos) -> Result<String, EngineError> + 'a;

enum PreparedLine {
    // The formula of a cell, over one line or over consecutive rows whose cells get the same.
    Shared {
        source: CellPos,
        line: Range,
    },
    // The formulas of a block of a column, one under the other again and again.
    Repeated {
        source: Range,
        line: Range,
    },
    Texts {
        source: Option<CellPos>,
        line: Range,
        rows: Vec<Vec<String>>,
    },
}

// What a line filled from a cell with a formula is written with.
#[derive(Clone, Copy, PartialEq, Eq)]
struct FilledWith {
    index: i32,
    is_dynamic: bool,
    style: i32,
    // Undo keeps a place for every cell of an area that had any, so an empty line joined to one
    // with cells would take memory it does not take alone.
    is_over_cells: bool,
}

// The lines of a fill in order, the consecutive rows that get the same as one area: a fill of
// each would take an undo entry and an area to recalculate for every row.
#[derive(Default)]
struct PreparedLines {
    lines: Vec<PreparedLine>,
    last: Option<FilledWith>,
}

impl PreparedLines {
    fn push(&mut self, next: PreparedLine, with: Option<FilledWith>) {
        let is_same = with.is_some() && with == self.last;
        if is_same
            && let PreparedLine::Shared { line: below, .. } = &next
            && let Some(PreparedLine::Shared { line, .. }) = self.lines.last_mut()
            && (line.start.col, line.end.col) == (below.start.col, below.end.col)
            && line.end.row < below.start.row
            && line.end.row.offset(1) == below.start.row
        {
            line.end = below.end;
            return;
        }
        self.last = with;
        self.lines.push(next);
    }
}

// The last row of `line` that repeats each row of `source` used in it, with that row.
fn last_repeats(source: Range, line: Range) -> impl Iterator<Item = (RowIdx, RowIdx)> {
    let first = i64::from(source.start.row.get());
    let height = i64::from(source.rows());
    (0..height.min(i64::from(line.rows()))).map(move |up| {
        let to = line.end.row.offset(-up);
        let step = (i64::from(to.get()) - first).rem_euclid(height);
        (source.start.row.offset(step), to)
    })
}

// The texts of the cells of `line`, laid out as rows for `set_inputs`; `each_cell` runs
// once per cell and can stop the building.
fn line_rows(
    model: &Model,
    line: Range,
    text_at: &TextAt,
    mut each_cell: impl FnMut() -> Result<(), EngineError>,
) -> Result<Vec<Vec<String>>, EngineError> {
    let texts = line
        .positions()
        .map(|pos| {
            each_cell()?;
            text_at(model, pos)
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(if line.cols() == 1 {
        texts.into_iter().map(|text| vec![text]).collect()
    } else {
        vec![texts]
    })
}

fn source_line_count(source: Range, direction: FillDirection) -> u32 {
    if direction.fills_columns() {
        u32::from(source.cols())
    } else {
        source.rows()
    }
}

// The cells of the `index`th line of the source, down a column or along a row.
fn source_line(
    source: Range,
    direction: FillDirection,
    index: u32,
) -> impl Iterator<Item = CellPos> {
    let down_columns = direction.fills_columns();
    let length = if down_columns {
        source.rows()
    } else {
        u32::from(source.cols())
    };
    (0..length).map(move |step| {
        if down_columns {
            CellPos::new(
                source.start.row.offset(i64::from(step)),
                source.start.col.offset(i64::from(index)),
            )
        } else {
            CellPos::new(
                source.start.row.offset(i64::from(index)),
                source.start.col.offset(i64::from(step)),
            )
        }
    })
}

#[derive(Clone, Debug)]
enum Series {
    Numbers(Trend),
    Moments(Moments),
    Text {
        prefix: String,
        width: usize,
        trend: Trend,
    },
}

impl Series {
    fn at(&self, step: f64) -> String {
        match self {
            // Twelve decimals hide binary noise such as 0.30000000000000004.
            Series::Numbers(trend) => {
                let rounded = (trend.at(step) * 1e12).round() / 1e12;
                format!("{rounded}")
            }
            // Written as the serial, in a cell that has the source's format: no typed text reads
            // back as serial 0, which Excel shows as 1/0/1900.
            Series::Moments(moments) => moments.at(step).to_string(),
            Series::Text {
                prefix,
                width,
                trend,
            } => {
                let number = trend.at(step).round().max(0.0) as u64;
                format!("{prefix}{number:0width$}")
            }
        }
    }
}

// Formats IronCalc cannot parse (a "[DBNum1]" prefix, "ss.000") still fill as dates when
// a d or y is left once quoted text, escapes and brackets are dropped.
fn has_day_or_year_letter(code: &str) -> bool {
    let mut chars = code.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => chars.by_ref().take_while(|&q| q != '"').for_each(drop),
            '[' => chars.by_ref().take_while(|&q| q != ']').for_each(drop),
            '\\' | '_' | '*' => {
                chars.next();
            }
            'd' | 'y' => return true,
            _ => {}
        }
    }
    false
}

// Read by the Fill Series dialog for its default Type; the table stays here so the
// check cannot drift from the engine.
pub fn is_date_format(code: &str) -> bool {
    use ironcalc::base::formatter::parser::{ParsePart, Parser, TextToken};
    // The lexer reads only lowercase d, m and y; Excel accepts "YYYY-MM-DD" too. Brackets
    // keep their case because "Color 3" and "[H]" are read as written.
    let mut inside_brackets = false;
    let lowered: String = code
        .chars()
        .map(|c| {
            match c {
                '[' => inside_brackets = true,
                ']' => inside_brackets = false,
                _ => {}
            }
            if inside_brackets {
                c
            } else {
                c.to_ascii_lowercase()
            }
        })
        .collect();
    let mut parser = Parser::new(&lowered);
    parser.parse();
    let part = match parser.parts.first() {
        Some(ParsePart::Date(part)) => part,
        Some(ParsePart::Error(_)) => return has_day_or_year_letter(&lowered),
        _ => return false,
    };
    // The parser reads "mm" before any time unit as a month, so a part with a time unit
    // counts as a date only when it also has a day, a year or a month name.
    let mut has_time_unit = false;
    let mut has_month_number = false;
    for token in &part.tokens {
        match token {
            TextToken::Day
            | TextToken::DayPadded
            | TextToken::DayNameShort
            | TextToken::DayName
            | TextToken::MonthNameShort
            | TextToken::MonthName
            | TextToken::MonthLetter
            | TextToken::YearShort
            | TextToken::Year => return true,
            TextToken::Month | TextToken::MonthPadded => has_month_number = true,
            TextToken::Hour
            | TextToken::HourPadded
            | TextToken::Minute
            | TextToken::MinutePadded
            | TextToken::Second
            | TextToken::SecondPadded
            | TextToken::ElapsedHour
            | TextToken::ElapsedHourPadded
            | TextToken::ElapsedMinute
            | TextToken::ElapsedMinutePadded
            | TextToken::ElapsedSecond
            | TextToken::ElapsedSecondPadded
            | TextToken::AMPM => has_time_unit = true,
            _ => {}
        }
    }
    has_month_number && !has_time_unit
}

// "Item 007" splits into ("Item ", 7, 3); text without trailing digits does not split.
fn split_trailing_number(text: &str) -> Option<(String, u64, usize)> {
    let digits = text.len() - text.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    if digits == 0 || digits > 15 || digits == text.len() {
        return None;
    }
    let (prefix, number) = text.split_at(text.len() - digits);
    Some((prefix.to_string(), number.parse().ok()?, digits))
}

pub fn format_preview(
    value: f64,
    code: &str,
    date_system: DateSystem,
    language: Language,
) -> Result<String, EngineError> {
    check_format_code(code)?;
    let locale = match language {
        Language::English => ironcalc::base::locale::get_locale(LOCALE).map_err(rejected)?,
        Language::Spanish => crate::date_names::spanish_names(),
    };
    let formatted = ironcalc::base::formatter::format::format_number_with_date_system(
        value,
        code,
        locale,
        date_system.into(),
    );
    match formatted.error {
        Some(error) => Err(EngineError::BadFormatCode(error)),
        None => Ok(formatted.text),
    }
}

fn engine_model(
    mut book: ironcalc::base::types::Workbook,
    cancel: &AtomicBool,
) -> Result<Model<'static>, EngineError> {
    crate::theme_slots::sanitize(&mut book.theme);
    let mut model = Model::from_workbook(book, LANGUAGE).map_err(model_error)?;
    crate::auto_filter::narrow_kept_rows(&mut model, cancel)?;
    Ok(model)
}

fn model_error(error: String) -> EngineError {
    if error.starts_with(ironcalc::base::open_budget::BUDGET_REFUSAL_PREFIX) {
        EngineError::TooLarge(error)
    } else {
        EngineError::InvalidFile(error)
    }
}

// The first evaluation can still refuse the file: the text its formulas return is only
// known once evaluated. A refused model is dropped half evaluated, never shown.
fn evaluated(
    model: Model<'static>,
    carried: Carried,
    saved: SavedSlot,
    opened: Vec<Unsupported>,
) -> Result<Workbook, EngineError> {
    let asks = |model: &Model| {
        let settings = &model.workbook.settings;
        settings.calculation.full_calculation_on_load
    };
    let asked = asks(&model);
    let mut model = UserModel::from_model(model);
    tracing::info_span!("open_evaluate")
        .in_scope(|| model.evaluate_opened())
        .map_err(model_error)?;
    if asked && !asks(model.get_model()) {
        saved.asks_for_circles(&model.get_model().workbook);
    }
    Ok(warmed(model, carried, saved, opened))
}

// A woken workbook held these results in memory when it was hibernated, so evaluating
// it again is not charged to the open budget, and waking never refuses it for that.
pub(crate) fn evaluated_user_model(
    mut model: UserModel<'static>,
    carried: Carried,
    saved: SavedSlot,
    opened: Vec<Unsupported>,
) -> Workbook {
    tracing::info_span!("open_evaluate").in_scope(|| model.evaluate());
    warmed(model, carried, saved, opened)
}

fn warmed(
    mut model: UserModel<'static>,
    carried: Carried,
    saved: SavedSlot,
    opened: Vec<Unsupported>,
) -> Workbook {
    model.keep_apart_strings_with_fonts(&carried.text_runs().numbers());
    let ignored = Arc::new(ignored_from_carried(&model, &carried));
    let workbook = Workbook {
        model: CachedModel::new(model),
        carried,
        saved,
        opened,
        last_sheet_change: SheetChangeCause::Command,
        ignored,
        held_step: None,
        number_separators: ENGLISH,
        display_language: Language::English,
    };
    tracing::info_span!("open_warm_used_areas").in_scope(|| workbook.warm_used_areas());
    workbook
}

fn ignored_from_carried(model: &UserModel<'static>, carried: &Carried) -> IgnoredNumbers {
    let parts = model
        .get_model()
        .workbook
        .worksheets
        .iter()
        .filter_map(|sheet| {
            let (numbers, _) = carried.get(sheet.sheet_id)?.elements.ignored_error_parts();
            (!numbers.is_empty()).then_some((sheet.sheet_id, numbers))
        });
    IgnoredNumbers::from_parts(parts)
}

fn unmanaged_tables(model: &Model<'_>) -> Carried {
    if model.workbook.tables.is_empty() {
        return Carried::default();
    }
    let tables = model
        .workbook
        .worksheets
        .iter()
        .map(|sheet| {
            (
                sheet.sheet_id,
                SheetTables::Unmanaged {
                    dropped_by_move: false,
                },
            )
        })
        .collect();
    Carried::with_tables(std::collections::HashMap::new(), tables)
}

fn carried_by_position(
    model: &Model<'_>,
    settings: Vec<SheetSettings>,
    sheet_tables: Vec<Option<Vec<zenkai_xlsx_reader::SheetTablePart>>>,
) -> Carried {
    let ids: Vec<u32> = model
        .workbook
        .worksheets
        .iter()
        .map(|sheet| sheet.sheet_id)
        .collect();
    if ids.len() != settings.len() {
        tracing::error!(
            sheets = ids.len(),
            read = settings.len(),
            "sheet settings do not match the loaded sheets; they are not kept"
        );
        return unmanaged_tables(model);
    }
    let aligned_tables = sheet_tables.len() == ids.len();
    let mut carried_tables = std::collections::HashMap::new();
    let mut carried_settings = std::collections::HashMap::with_capacity(ids.len());
    for (index, (sheet, settings)) in model.workbook.worksheets.iter().zip(settings).enumerate() {
        let settings = SheetSettings {
            tab_color_read: color_key(&sheet.color),
            ..settings
        };
        if aligned_tables {
            let rel_ids = settings.elements.table_part_rel_ids();
            let kept = settings.elements.relationships() != Relationships::Dropped;
            let parts = sheet_tables.get(index).and_then(Option::as_deref);
            carried_tables.insert(sheet.sheet_id, build_sheet_tables(parts, &rel_ids, kept));
        } else if !model.workbook.tables.is_empty() {
            carried_tables.insert(
                sheet.sheet_id,
                SheetTables::Unmanaged {
                    dropped_by_move: false,
                },
            );
        }
        carried_settings.insert(sheet.sheet_id, settings);
    }
    Carried::with_tables(carried_settings, carried_tables)
}

#[cfg(test)]
mod fill_prepare_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use ironcalc::base::open_budget::{ARRAY_CAP_REFUSAL_PREFIX, BUDGET_REFUSAL_PREFIX};
    use ironcalc::error::XlsxError;

    #[test]
    fn a_row_height_a_file_makes_up_never_reaches_the_pixels() {
        assert_eq!(row_pixels(f64::NAN), 0.0);
        assert_eq!(row_pixels(f64::NEG_INFINITY), 0.0);
        assert_eq!(row_pixels(-3.0), 0.0);
        assert_eq!(row_pixels(1.0e-300), 0.0);
        assert_eq!(row_pixels(1.0e308), 546.0);
        assert_eq!(row_pixels(409.5), 546.0);
        assert_eq!(row_pixels(15.0), 20.0);
    }

    #[test]
    fn an_automatic_height_never_passes_excels_tallest_row() {
        let mut book = Workbook::new_empty().unwrap();
        let sheet = SheetId(0);
        let pos = CellPos::default();
        book.apply_style(
            sheet,
            Range::single(pos),
            StyleChange::FontSize(FontSize::from_whole_points(409)),
        )
        .unwrap();
        book.set_input(sheet, pos, "one\ntwo").unwrap();
        let height = book.model.get_model().get_row_height(0, 1).unwrap();
        // The stored height is in points, capped at Excel's tallest row.
        assert_eq!(height / ROW_HEIGHT_FACTOR, MAX_ROW_POINTS);
    }

    fn counts(book: &Workbook) -> (u64, u64, u64) {
        let edits = book.format_edits();
        (edits.numbers, edits.other, edits.moved)
    }

    #[test]
    fn successful_format_commands_are_counted_and_typing_is_not() {
        let mut book = Workbook::new_empty().unwrap();
        let a1 = Range::single(CellPos::default());
        book.set_input(SheetId(0), CellPos::default(), "0.5")
            .unwrap();
        assert_eq!(counts(&book), (0, 0, 0));
        book.set_number_format(SheetId(0), a1, "0.00%").unwrap();
        book.apply_style(SheetId(0), a1, StyleChange::Bold(true))
            .unwrap();
        book.apply_style(
            SheetId(0),
            a1,
            StyleChange::NumberFormat(zenkai_types::NumberFormat::Number),
        )
        .unwrap();
        let counted = book.format_edits();
        assert_eq!((counted.numbers, counted.other), (2, 1));
        assert!(
            book.set_number_format(SheetId(0), a1, &"x".repeat(300))
                .is_err()
        );
        assert_eq!(book.format_edits(), counted);
    }

    #[test]
    fn only_commands_that_can_change_a_style_or_move_lines_are_counted_after_they_succeed() {
        let sheet = SheetId(0);
        let a1 = CellPos::default();
        let b2 = CellPos::new(RowIdx::clamped(1), ColIdx::clamped(1));
        let c3 = CellPos::new(RowIdx::clamped(2), ColIdx::clamped(2));
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(sheet, a1, "0.5").unwrap();
        book.set_inputs(sheet, a1, &[vec!["1".to_string(), "2".to_string()]])
            .unwrap();
        book.set_scattered_inputs(sheet, &[(a1, "3".to_string())])
            .unwrap();
        book.clear(sheet, Range::single(a1)).unwrap();
        book.undo().unwrap();
        book.redo().unwrap();
        let rows = Range::new(a1, CellPos::new(RowIdx::clamped(1), ColIdx::clamped(1)));
        book.fill_with(sheet, a1, "x", rows).unwrap();
        let copied = book.copy(sheet, Range::single(a1)).unwrap();
        book.paste(sheet, b2, &copied, false).unwrap();
        book.fill(sheet, rows, true).unwrap();
        book.extend(sheet, Range::single(a1), rows, FillMode::Auto)
            .unwrap();
        book.rename_sheet(sheet, "Renamed").unwrap();
        book.add_sheet().unwrap();
        book.move_sheet(sheet, 1).unwrap();
        book.duplicate_sheet(sheet).unwrap();
        assert_eq!(counts(&book), (0, 0, 1));
        let sheet = book.sheets()[0].id;

        book.insert_rows(sheet, RowIdx::clamped(1), 1).unwrap();
        book.delete_rows(sheet, RowIdx::clamped(1), 1).unwrap();
        book.insert_columns(sheet, ColIdx::clamped(1), 1).unwrap();
        book.delete_columns(sheet, ColIdx::clamped(1), 1).unwrap();
        assert_eq!(counts(&book), (0, 0, 1));

        book.set_column_width(sheet, ColIdx::clamped(0), 120.0)
            .unwrap();
        book.set_row_height(sheet, RowIdx::clamped(0), 40.0)
            .unwrap();
        book.set_rows_hidden(sheet, Range::single(c3), true)
            .unwrap();
        book.set_frozen(sheet, 1, 0).unwrap();
        let counted = book.format_edits();
        assert_eq!((counted.numbers, counted.other, counted.moved), (0, 4, 1));

        book.apply_style(sheet, Range::single(b2), StyleChange::Bold(true))
            .unwrap();
        let styled = book.copy(sheet, Range::single(b2)).unwrap();
        let before = book.format_edits();
        book.paste(sheet, c3, &styled, false).unwrap();
        let after = book.format_edits();
        assert_eq!(
            (after.numbers, after.other),
            (before.numbers + 1, before.other + 1)
        );

        let before = book.format_edits();
        book.without_counting(|book| book.set_column_width(sheet, ColIdx::clamped(1), 90.0))
            .unwrap();
        assert_eq!(book.format_edits(), before);
    }

    fn content(row: u32, col: u32, rows: u32, cols: u32) -> SheetChange {
        SheetChange::Content(ContentSpan {
            row,
            col,
            rows,
            cols,
        })
    }

    #[test]
    fn every_command_that_writes_content_is_logged_with_its_range_and_in_order() {
        let sheet = SheetId(0);
        let a1 = CellPos::default();
        let b2 = CellPos::new(RowIdx::clamped(1), ColIdx::clamped(1));
        let mut book = Workbook::new_empty().unwrap();
        assert_eq!(book.changes_since(0), Some(Vec::new()));
        book.set_input(sheet, b2, "x").unwrap();
        book.set_inputs(
            sheet,
            a1,
            &[
                vec!["1".to_string(), "2".to_string()],
                vec!["3".to_string()],
            ],
        )
        .unwrap();
        book.insert_rows(sheet, RowIdx::clamped(1), 2).unwrap();
        book.clear(sheet, Range::new(a1, b2)).unwrap();
        let key = book.sheet_key(sheet).unwrap();
        let logged = |change| zenkai_types::LoggedChange { sheet: key, change };
        let lines = SheetChange::Lines(LineOp {
            axis: LineAxis::Row,
            change: LineChange::Insert,
            at: 1,
            count: 2,
        });
        assert_eq!(
            book.changes_since(0),
            Some(vec![
                logged(content(1, 1, 1, 1)),
                logged(content(0, 0, 2, 2)),
                logged(lines),
                logged(content(0, 0, 2, 2)),
            ])
        );
        assert_eq!(book.changes_since(3).unwrap().len(), 1);
        assert_eq!(book.format_edits().seq, 4);
        assert_eq!(counts(&book), (0, 0, 0));
    }

    #[test]
    fn a_log_that_outgrew_its_bound_tells_a_reader_that_fell_behind() {
        let sheet = SheetId(0);
        let mut book = Workbook::new_empty().unwrap();
        for _ in 0..1100 {
            book.insert_rows(sheet, RowIdx::clamped(0), 1).unwrap();
        }
        assert_eq!(book.changes_since(0), None);
        assert_eq!(book.changes_since(1099).unwrap().len(), 1);
        assert_eq!(book.changes_since(1100), Some(Vec::new()));
        assert_eq!(book.changes_since(1101), None);
        book.forget_changes();
        assert_eq!(book.changes_since(0), Some(Vec::new()));
    }

    #[test]
    fn what_a_sheet_does_is_logged_by_its_identity_not_by_its_place() {
        let mut book = Workbook::new_empty().unwrap();
        let first = SheetId(0);
        let key = book.sheet_key(first).unwrap();
        book.add_sheet().unwrap();
        book.move_sheet(first, 1).unwrap();
        let moved = SheetId(1);
        assert_eq!(book.sheet_key(moved), Some(key));
        book.set_input(moved, CellPos::default(), "1").unwrap();
        let logged = book.changes_since(0).unwrap();
        assert_eq!(logged.len(), 1);
        assert_eq!(logged[0].sheet, key);
    }

    #[test]
    fn an_undo_logs_the_content_it_changes_and_a_deleted_sheet_makes_the_log_unknown() {
        let sheet = SheetId(0);
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(sheet, CellPos::default(), "1").unwrap();
        book.apply_style(
            sheet,
            Range::single(CellPos::default()),
            StyleChange::Bold(true),
        )
        .unwrap();
        book.undo().unwrap();
        assert_eq!(book.changes_since(1), Some(Vec::new()));
        book.undo().unwrap();
        let logged = book.changes_since(1).unwrap();
        assert_eq!(logged.len(), 1);
        assert_eq!(logged[0].change, content(0, 0, 1, 1));

        book.add_sheet().unwrap();
        book.delete_sheet(SheetId(1)).unwrap();
        let logged = book.changes_since(2).unwrap();
        assert_eq!(
            logged.last().map(|change| change.change),
            Some(SheetChange::Unknown)
        );
        assert_eq!(book.format_edits().moved, 1);
    }

    #[test]
    fn what_building_a_workbook_did_is_forgotten_and_only_what_follows_counts() {
        let sheet = SheetId(0);
        let a1 = CellPos::default();
        let mut book = Workbook::new_empty().unwrap();
        book.set_inputs(
            sheet,
            a1,
            &[vec!["12.345%".to_string(), "2026-10-25".to_string()]],
        )
        .unwrap();
        book.apply_style(sheet, Range::single(a1), StyleChange::Bold(true))
            .unwrap();
        book.forget_changes();
        assert_eq!(book.format_edits(), crate::model::FormatEdits::default());
        assert_eq!(book.changes_since(0), Some(Vec::new()));
        book.set_column_width(sheet, ColIdx::clamped(0), 90.0)
            .unwrap();
        assert_eq!(counts(&book), (0, 1, 0));
    }

    #[test]
    fn a_copy_of_a_sheet_makes_the_log_unknown_as_a_deleted_one_does() {
        let mut book = Workbook::new_empty().unwrap();
        book.duplicate_sheet(SheetId(0)).unwrap();
        let logged = book.changes_since(0).unwrap();
        assert_eq!(logged.len(), 1);
        assert_eq!(logged[0].change, SheetChange::Unknown);
        assert_eq!(book.format_edits().moved, 1);
    }

    #[test]
    fn cells_rearranged_without_a_line_operation_are_counted_as_moved() {
        let sheet = SheetId(0);
        let a1 = CellPos::default();
        let c1 = CellPos::new(RowIdx::clamped(0), ColIdx::clamped(2));
        let mut book = Workbook::new_empty().unwrap();
        let column: Vec<Vec<String>> = ["3", "1", "2"]
            .iter()
            .map(|n| vec![n.to_string()])
            .collect();
        book.set_inputs(sheet, a1, &column).unwrap();
        let rows = Range::new(a1, CellPos::new(RowIdx::clamped(2), ColIdx::clamped(0)));
        book.sort(sheet, rows, ColIdx::clamped(0), false).unwrap();
        assert_eq!(book.format_edits().moved, 1);

        let copied = book.copy(sheet, Range::single(a1)).unwrap();
        book.paste(sheet, c1, &copied, false).unwrap();
        assert_eq!(book.format_edits().moved, 1);
        book.paste(sheet, c1, &copied, true).unwrap();
        assert_eq!(book.format_edits().moved, 2);
    }

    #[test]
    fn a_cut_paste_makes_the_log_unknown_as_it_rewrites_cells_it_does_not_name() {
        let sheet = SheetId(0);
        let a1 = CellPos::default();
        let c1 = CellPos::new(RowIdx::clamped(0), ColIdx::clamped(2));
        let mut book = Workbook::new_empty().unwrap();
        book.set_inputs(sheet, a1, &[vec!["1".to_string()], vec!["=A1".to_string()]])
            .unwrap();
        book.forget_changes();
        let copied = book.copy(sheet, Range::single(a1)).unwrap();
        book.paste(sheet, c1, &copied, false).unwrap();
        let after_copy = book.changes_since(0).unwrap();
        assert!(!after_copy.iter().any(|c| c.change == SheetChange::Unknown));
        book.paste(sheet, c1, &copied, true).unwrap();
        let after_cut = book.changes_since(0).unwrap();
        assert!(after_cut.iter().any(|c| c.change == SheetChange::Unknown));
    }

    #[test]
    fn date_formats_ignore_quoted_escaped_and_bracketed_letters() {
        for code in [
            "m/d/yyyy",
            "[$-409]d-mmm-yy",
            "YYYY-MM-DD",
            "dddd, mmmm d",
            "mm",
            "d/m/yyyy h:mm",
            "yyyy-mm-dd hh:mm:ss.000",
            "[DBNum1]d/m/yyyy",
        ] {
            assert!(is_date_format(code), "{code}");
        }
        for code in [
            "General",
            "0",
            "0\" days\"",
            "0;[Red]0",
            r"\d0",
            "[Red]0.00",
            "[>100]0",
            "h:mm:ss",
            "mm:ss",
            "h:mm AM/PM",
            "[mm]:ss",
            "[h]:mm",
        ] {
            assert!(!is_date_format(code), "{code}");
        }
    }

    #[test]
    fn a_budget_refusal_reaches_the_user_as_plain_text() {
        let message = format!("{BUDGET_REFUSAL_PREFIX}12.3 GB to open");
        let error = read_error(XlsxError::Workbook(message.clone()));
        assert!(matches!(&error, EngineError::TooLarge(text) if *text == message));
    }

    // A column of formulas returning a thousand characters each, without cached values.
    fn long_text_book() -> ironcalc::base::types::Workbook {
        use ironcalc::base::types::{Cell, FormulaValue};
        let mut model = Model::new_empty("budget", LOCALE, "UTC", LANGUAGE).unwrap();
        for row in 1..=100 {
            model
                .set_user_input(0, row, 1, format!("=REPT(\"x\",1000)&{row}"))
                .unwrap();
        }
        let mut book = model.workbook;
        for row in 1..=100 {
            if let Some(Cell::CellFormula { v, .. }) = book.worksheets[0].sheet_data.get_mut(row, 1)
            {
                *v = FormulaValue::Unevaluated;
            }
        }
        book
    }

    fn opened_within(budget: u64) -> Result<Workbook, EngineError> {
        let book = long_text_book();
        let model = Model::from_workbook_within(book, LANGUAGE, budget).map_err(model_error)?;
        evaluated(model, Carried::default(), SavedSlot::default(), Vec::new())
    }

    #[test]
    fn result_text_past_the_open_budget_refuses_the_file_as_too_large() {
        use ironcalc::base::open_budget::{needed_bytes, open_cost};
        let budget = needed_bytes(open_cost(&long_text_book()));
        let error = opened_within(budget).map(|_| ()).unwrap_err();
        assert!(
            matches!(&error, EngineError::TooLarge(text) if text.starts_with(BUDGET_REFUSAL_PREFIX)),
            "{error}"
        );
    }

    #[test]
    fn result_text_within_the_open_budget_opens_evaluated() {
        let book = opened_within(u64::MAX).unwrap();
        let pos = CellPos::parse_a1("A42").unwrap();
        assert_eq!(
            book.cell(SheetId(0), pos).text,
            format!("{}42", "x".repeat(1000))
        );
    }

    #[test]
    fn any_other_import_error_stays_an_invalid_file() {
        let error = read_error(XlsxError::Workbook("bad sheet".to_string()));
        assert!(matches!(error, EngineError::InvalidFile(_)));
    }

    #[test]
    fn array_cap_refusals_reach_the_user_as_refusals() {
        let over_single = format!(
            "{ARRAY_CAP_REFUSAL_PREFIX}: an array formula covers 1000001 cells, more than the 1000000 supported"
        );
        let over_sheet = format!(
            "{ARRAY_CAP_REFUSAL_PREFIX}: the array formulas of sheet Sheet1 claim more than 4000000 cells"
        );
        for message in [over_single, over_sheet] {
            let error = read_error(XlsxError::Workbook(message.clone()));
            assert!(
                matches!(&error, EngineError::Unsafe(text) if *text == message),
                "{error}"
            );
        }
    }

    #[test]
    fn hundreds_of_defined_names_are_all_listed_with_their_target() {
        let mut book = Workbook::new_empty().unwrap();
        let sheet = book.sheets()[0].name.clone();
        for index in 0..300 {
            let target = format!("{sheet}!$A${}", index + 1);
            book.model
                .new_defined_name(&format!("Name{index}"), None, &target)
                .unwrap();
        }
        let names = book.defined_names();
        assert_eq!(names.len(), 300);
        for (index, listed) in names.iter().enumerate() {
            assert_eq!(listed.name, format!("Name{index}"));
            assert_eq!(listed.scope, None);
            assert!(listed.refers_to.ends_with(&format!("$A${}", index + 1)));
        }
    }

    #[test]
    fn defined_names_list_their_scope_and_target() {
        let mut book = Workbook::new_empty().unwrap();
        let sheet = book.sheets()[0].name.clone();
        book.model
            .new_defined_name("Total", None, &format!("{sheet}!$B$2:$B$9"))
            .unwrap();
        book.model
            .new_defined_name("Local", Some(0), &format!("{sheet}!$A$1"))
            .unwrap();
        let names = book.defined_names();
        let find = |name: &str| names.iter().find(|n| n.name == name).unwrap();
        assert_eq!(find("Total").scope, None);
        assert_eq!(find("Local").scope, Some(SheetId(0)));
        assert!(find("Total").refers_to.ends_with("$B$2:$B$9"));
    }

    #[test]
    fn text_format_and_quote_prefix_do_not_count_as_lost_csv_formatting() {
        let sheet = SheetId(0);
        let a1 = CellPos::default();
        let a2 = CellPos::new(RowIdx::clamped(1), ColIdx::clamped(0));
        let a3 = CellPos::new(RowIdx::clamped(2), ColIdx::clamped(0));
        let b1 = CellPos::new(RowIdx::clamped(0), ColIdx::clamped(1));
        let rows = vec![
            vec!["00123".to_string(), "5".to_string()],
            vec!["=1+1".to_string(), "6".to_string()],
        ];
        let mut book = Workbook::from_inputs_with_text(&rows, |col| col.get() == 0).unwrap();
        assert_eq!(book.cell(sheet, a1).text, "00123");
        assert_eq!(book.cell(sheet, a2).text, "=1+1");
        assert_eq!(book.cell(sheet, a1).style.num_fmt, "@");
        assert_eq!(book.cell(sheet, b1).style.num_fmt, "general");
        assert!(!book.range_has_style(sheet, Range::new(a1, a2)));

        book.set_input(sheet, b1, "'00123").unwrap();
        assert!(!book.range_has_style(sheet, Range::single(b1)));

        book.fill(sheet, Range::single(a2), true).unwrap();
        book.extend(sheet, Range::single(a2), Range::new(a2, a3), FillMode::Auto)
            .unwrap();
        let copied = book.copy(sheet, Range::single(a1)).unwrap();
        book.paste(sheet, a3, &copied, false).unwrap();
        assert_eq!(counts(&book), (0, 0, 0));
        assert_eq!(book.cell(sheet, a3).style.num_fmt, "@");

        book.apply_style(sheet, Range::single(a1), StyleChange::Bold(true))
            .unwrap();
        assert!(book.range_has_style(sheet, Range::single(a1)));
    }

    #[test]
    fn typing_into_a_text_column_keeps_inputs_as_text_and_empty_fields_create_no_cell() {
        let sheet = SheetId(0);
        let at = |row, col| CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col));
        let rows = vec![
            vec!["00123".to_string(), "1".to_string()],
            vec![String::new(), "2".to_string()],
        ];
        let mut book = Workbook::from_inputs_with_text(&rows, |col| col.get() == 0).unwrap();
        let ws = book.model.get_model().workbook.worksheet(0).unwrap();
        assert!(ws.cell(2, 1).is_none());
        assert_eq!(book.cell(sheet, at(0, 0)).text, "00123");

        book.set_input(sheet, at(2, 0), "0008").unwrap();
        book.set_input(sheet, at(3, 0), "08/10/2026").unwrap();
        book.set_input(sheet, at(4, 0), "=1+1").unwrap();
        book.set_input(sheet, at(5, 0), "12345678901234567")
            .unwrap();
        book.insert_rows(sheet, RowIdx::clamped(1), 1).unwrap();
        book.set_input(sheet, at(1, 0), "0099").unwrap();

        for (pos, expected) in [
            (at(1, 0), "0099"),
            (at(3, 0), "0008"),
            (at(4, 0), "08/10/2026"),
            (at(5, 0), "=1+1"),
            (at(6, 0), "12345678901234567"),
        ] {
            let view = book.cell(sheet, pos);
            assert_eq!(view.kind, ValueKind::Text, "{pos}");
            assert_eq!(view.text, expected, "{pos}");
            assert_eq!(view.number, None, "{pos}");
            assert_eq!(view.style.num_fmt, "@", "{pos}");
        }
    }

    #[test]
    fn dragging_digits_in_a_text_column_counts_up_keeping_the_width() {
        let sheet = SheetId(0);
        let at = |row, col| CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col));
        let rows = vec![vec!["00123".to_string()]];
        let mut book = Workbook::from_inputs_with_text(&rows, |col| col.get() == 0).unwrap();

        book.extend(
            sheet,
            Range::single(at(0, 0)),
            Range::new(at(0, 0), at(2, 0)),
            FillMode::Auto,
        )
        .unwrap();
        for (row, expected) in [(1, "00124"), (2, "00125")] {
            let view = book.cell(sheet, at(row, 0));
            assert_eq!(view.kind, ValueKind::Text, "row {row}");
            assert_eq!(view.text, expected, "row {row}");
            assert_eq!(view.style.num_fmt, "@", "row {row}");
        }
    }

    #[test]
    fn adjacent_text_columns_coalesce_into_column_ranges() {
        let sheet = SheetId(0);
        let at = |row, col| CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col));
        let rows = vec![vec![
            "001".to_string(),
            "=1+1".to_string(),
            "3".to_string(),
            "'quoted".to_string(),
            "5".to_string(),
        ]];

        let all_text = Workbook::from_inputs_with_text(&rows, |_| true).unwrap();
        let cols = &all_text
            .model
            .get_model()
            .workbook
            .worksheet(0)
            .unwrap()
            .cols;
        assert_eq!(cols.len(), 1);
        assert_eq!((cols[0].min, cols[0].max), (1, 5));
        for (col, expected) in ["001", "=1+1", "3", "'quoted", "5"].into_iter().enumerate() {
            let view = all_text.cell(sheet, at(0, col as i64));
            assert_eq!(view.kind, ValueKind::Text);
            assert_eq!(view.text, expected);
            assert_eq!(view.style.num_fmt, "@");
        }

        let sparse =
            Workbook::from_inputs_with_text(&rows, |col| matches!(col.get(), 0 | 1 | 3)).unwrap();
        let cols = &sparse.model.get_model().workbook.worksheet(0).unwrap().cols;
        assert_eq!(cols.len(), 2);
        assert_eq!((cols[0].min, cols[0].max), (1, 2));
        assert_eq!((cols[1].min, cols[1].max), (4, 4));
        assert_eq!(sparse.cell(sheet, at(0, 0)).kind, ValueKind::Text);
        assert_eq!(sparse.cell(sheet, at(0, 1)).text, "=1+1");
        assert_eq!(sparse.cell(sheet, at(0, 2)).number, Some(3.0));
        assert_eq!(sparse.cell(sheet, at(0, 3)).text, "'quoted");
        assert_eq!(sparse.cell(sheet, at(0, 4)).number, Some(5.0));
    }

    #[test]
    fn sheet_states_compare_a_nan_tint_equal_to_itself() {
        let model = Model::new_empty("nan-tint", LOCALE, "UTC", LANGUAGE).unwrap();
        let mut raw = model.workbook;
        raw.worksheets[0].color = Color::Theme(4, f64::NAN);
        let mut book = Workbook::from_book(raw).unwrap();
        assert_eq!(book.sheet_states(), book.sheet_states());
        book.set_input(SheetId(0), CellPos::default(), "1").unwrap();
        book.undo().unwrap();
        assert_eq!(book.last_sheet_change(), SheetChangeCause::Command);
    }

    // A first flush equals the second, empty one only when nothing was queued.
    fn assert_nothing_queued(book: &mut Workbook) {
        let flushed = book.model.flush_send_queue();
        assert_eq!(flushed, book.model.flush_send_queue());
    }

    #[test]
    fn edits_undo_and_redo_are_held_once_in_the_history_and_never_queued() {
        let sheet = SheetId(0);
        let at = |row, col| CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col));
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(sheet, at(0, 0), "7").unwrap();
        book.as_one_undo_step(|book| {
            book.set_input(sheet, at(1, 0), "=A1*2")?;
            book.apply_style(sheet, Range::single(at(0, 0)), StyleChange::Bold(true))
        })
        .unwrap();
        book.paint_format(
            sheet,
            Range::single(at(0, 0)),
            sheet,
            Range::new(at(0, 1), at(99, 100)),
        )
        .unwrap();
        assert_nothing_queued(&mut book);

        book.undo().unwrap();
        book.undo().unwrap();
        assert!(!book.cell(sheet, at(50, 50)).style.bold);
        assert!(!book.cell(sheet, at(0, 0)).style.bold);
        assert_eq!(book.input(sheet, at(1, 0)), "");
        assert_eq!(book.input(sheet, at(0, 0)), "7");
        assert_nothing_queued(&mut book);

        book.redo().unwrap();
        book.redo().unwrap();
        assert_eq!(book.cell(sheet, at(1, 0)).text, "14");
        assert!(book.cell(sheet, at(0, 0)).style.bold);
        assert!(book.cell(sheet, at(50, 50)).style.bold);
        assert_nothing_queued(&mut book);
    }

    #[test]
    fn file_rotation_maps_to_the_screen_and_back() {
        assert_eq!(rotation_of(None), Rotation::Off);
        assert_eq!(rotation_of(Some(0)), Rotation::Off);
        assert_eq!(rotation_of(Some(45)), Rotation::Degrees(45));
        assert_eq!(rotation_of(Some(90)), Rotation::Degrees(90));
        assert_eq!(rotation_of(Some(135)), Rotation::Degrees(-45));
        assert_eq!(rotation_of(Some(180)), Rotation::Degrees(-90));
        assert_eq!(rotation_of(Some(255)), Rotation::Stacked);
        assert_eq!(rotation_of(Some(200)), Rotation::Kept(200));
        assert_eq!(raw_rotation_of(Rotation::Off), None);
        assert_eq!(raw_rotation_of(Rotation::Degrees(45)), Some(45));
        assert_eq!(raw_rotation_of(Rotation::Degrees(-45)), Some(135));
        assert_eq!(raw_rotation_of(Rotation::Degrees(90)), Some(90));
        assert_eq!(raw_rotation_of(Rotation::Degrees(-90)), Some(180));
        assert_eq!(raw_rotation_of(Rotation::Stacked), Some(255));
        assert_eq!(raw_rotation_of(Rotation::Kept(200)), Some(200));
    }

    #[test]
    fn rotation_applies_saves_reopens_and_undoes() {
        let sheet = SheetId(0);
        let cell = CellPos::default();
        let single = Range::single(cell);
        let mut book = Workbook::new_empty().unwrap();
        for rotation in [
            Rotation::Degrees(45),
            Rotation::Degrees(-45),
            Rotation::Degrees(90),
            Rotation::Degrees(-90),
            Rotation::Stacked,
        ] {
            book.apply_style(sheet, single, StyleChange::Rotation(rotation))
                .unwrap();
            assert_eq!(book.cell(sheet, cell).style.rotation, rotation);
            let reopened = Workbook::from_xlsx_bytes(&book.to_xlsx().unwrap(), "rotation").unwrap();
            assert_eq!(reopened.cell(sheet, cell).style.rotation, rotation);
        }
        book.apply_style(sheet, single, StyleChange::Rotation(Rotation::Off))
            .unwrap();
        assert_eq!(book.cell(sheet, cell).style.rotation, Rotation::Off);
        book.undo().unwrap();
        assert_eq!(book.cell(sheet, cell).style.rotation, Rotation::Stacked);
        book.redo().unwrap();
        assert_eq!(book.cell(sheet, cell).style.rotation, Rotation::Off);
        let rejected =
            book.apply_style(sheet, single, StyleChange::Rotation(Rotation::Degrees(91)));
        assert!(rejected.is_err());
    }

    #[test]
    fn a_kept_rotation_survives_save_without_edits() {
        let sheet = SheetId(0);
        let cell = CellPos::default();
        let single = Range::single(cell);
        let mut book = Workbook::new_empty().unwrap();
        book.apply_style(sheet, single, StyleChange::Rotation(Rotation::Kept(200)))
            .unwrap();
        assert_eq!(book.cell(sheet, cell).style.rotation, Rotation::Kept(200));
        let reopened = Workbook::from_xlsx_bytes(&book.to_xlsx().unwrap(), "kept").unwrap();
        assert_eq!(
            reopened.cell(sheet, cell).style.rotation,
            Rotation::Kept(200)
        );
    }

    #[test]
    fn a_session_ignore_undoes_and_redoes() {
        let sheet = SheetId(0);
        let a1 = CellPos::default();
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(sheet, a1, "'49").unwrap();
        assert!(book.number_text_flag(sheet, a1));
        let cells = book
            .flagged_number_text(sheet, Range::single(a1), &AtomicBool::new(false))
            .unwrap();
        assert_eq!(cells, vec![a1]);
        assert_eq!(book.ignore_number_text(sheet, &cells, false).unwrap(), 1);
        assert!(book.number_text_ignored(sheet, a1));
        assert!(!book.number_text_flag(sheet, a1));
        book.undo().unwrap();
        assert!(!book.number_text_ignored(sheet, a1));
        assert!(book.number_text_flag(sheet, a1));
        book.redo().unwrap();
        assert!(book.number_text_ignored(sheet, a1));
        assert!(!book.number_text_flag(sheet, a1));
    }

    // Text numbers in A1, A5 and B2, with A5 ignored and another rule kept on B2.
    fn book_with_an_ignore_and_another_rule() -> Workbook {
        book_with_rules(concat!(
            r#"<ignoredError sqref="A5" numberStoredAsText="1"/>"#,
            r#"<ignoredError sqref="B2" evaluatedFormula="1"/>"#
        ))
    }

    fn book_with_rules(rules: &str) -> Workbook {
        let mut book = Workbook::new_empty().unwrap();
        let sheet = SheetId(0);
        for (cell, text) in [("A1", "'1"), ("A5", "'5"), ("B2", "'2")] {
            book.set_input(sheet, CellPos::parse_a1(cell).unwrap(), text)
                .unwrap();
        }
        let part = format!(
            r#"<worksheet xmlns="{}"><sheetData/><ignoredErrors>{rules}</ignoredErrors></worksheet>"#,
            "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
        );
        let mut budget = crate::sheet_elements::ElementBudget::workbook();
        let settings = crate::sheet_settings::read(&part, &mut budget);
        let id = book.sheet_key(sheet).unwrap();
        book.carried =
            crate::sheet_settings::Carried::new(std::collections::HashMap::from([(id, settings)]));
        book.ignored = Arc::new(ignored_from_carried(&book.model, &book.carried));
        book
    }

    fn ignored_parts(book: &Workbook) -> (Vec<String>, Vec<String>) {
        let id = book.sheet_key(SheetId(0)).unwrap();
        book.carried
            .get(id)
            .map(|settings| settings.elements.ignored_error_parts())
            .unwrap_or_default()
    }

    // A later save of the same book copies from the file of the one before, so `dir` must
    // outlive them all.
    fn reopened(book: &Workbook, dir: &std::path::Path) -> Workbook {
        let path = dir.join("book.xlsx");
        let target = crate::save::SaveTarget::Document;
        crate::save::save_xlsx(book.save_snapshot(&path, target).unwrap()).unwrap();
        crate::file::open_xlsx(&path).unwrap().workbook
    }

    #[test]
    fn whole_lines_ignore_their_cells_through_save_edit_and_reopen() {
        let sheet = SheetId(0);
        let ignored = |book: &Workbook| {
            ["A1", "A5", "B2"]
                .map(|at| book.number_text_ignored(sheet, CellPos::parse_a1(at).unwrap()))
        };
        for (sqref, read, edited, left) in [
            ("A:A", [true, true, false], "A5", "A1:A4 A6:A1048576"),
            ("2:2", [false, false, true], "B2", "A2 C2:XFD2"),
        ] {
            let rule = format!(r#"<ignoredError sqref="{sqref}" numberStoredAsText="1"/>"#);
            let mut book = book_with_rules(&rule);
            let dir = tempfile::tempdir().unwrap();
            assert_eq!(ignored(&book), read);
            let saved = reopened(&book, dir.path());
            assert_eq!(ignored_parts(&saved).0, [sqref]);
            assert_eq!(ignored(&saved), read);
            let edited = CellPos::parse_a1(edited).unwrap();
            book.set_input(sheet, edited, "'6").unwrap();
            assert!(book.number_text_flag(sheet, edited));
            let saved = reopened(&book, dir.path());
            assert_eq!(ignored_parts(&saved).0, [left]);
            assert!(saved.number_text_flag(sheet, edited));
            book.undo().unwrap();
            assert_eq!(ignored(&book), read);
            assert_eq!(ignored(&reopened(&book, dir.path())), read);
        }
    }

    #[test]
    fn a_move_below_another_rule_shifts_the_ignore_and_keeps_the_rule() {
        let sheet = SheetId(0);
        let mut book = book_with_an_ignore_and_another_rule();
        let read = ignored_parts(&book);
        assert_eq!(read.0, ["A5"]);
        assert_eq!(read.1.len(), 1);
        book.insert_rows(sheet, RowIdx::clamped(2), 1).unwrap();
        let shifted = (vec!["A6".to_string()], read.1.clone());
        assert_eq!(ignored_parts(&book), shifted);
        let dir = tempfile::tempdir().unwrap();
        let saved = reopened(&book, dir.path());
        assert_eq!(ignored_parts(&saved), shifted);
        assert!(saved.number_text_ignored(sheet, CellPos::parse_a1("A6").unwrap()));
        assert!(saved.number_text_flag(sheet, CellPos::parse_a1("A1").unwrap()));
        book.undo().unwrap();
        assert_eq!(ignored_parts(&book), read);
        book.redo().unwrap();
        assert_eq!(ignored_parts(&book), shifted);
    }

    #[test]
    fn a_move_above_another_rule_drops_the_rule_alone_and_its_undo_gives_it_back() {
        let sheet = SheetId(0);
        let mut book = book_with_an_ignore_and_another_rule();
        let read = ignored_parts(&book);
        book.delete_rows(sheet, RowIdx::clamped(0), 1).unwrap();
        let shifted = (vec!["A4".to_string()], Vec::new());
        assert_eq!(ignored_parts(&book), shifted);
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(ignored_parts(&reopened(&book, dir.path())), shifted);
        book.undo().unwrap();
        assert_eq!(ignored_parts(&book), read);
        assert_eq!(ignored_parts(&reopened(&book, dir.path())), read);
    }

    #[test]
    fn an_edit_undone_after_a_move_leaves_the_saved_ignores_as_they_were() {
        let sheet = SheetId(0);
        let mut book = book_with_an_ignore_and_another_rule();
        let read = ignored_parts(&book);
        book.add_sheet().unwrap();
        book.insert_rows(SheetId(1), RowIdx::clamped(0), 1).unwrap();
        book.set_input(sheet, CellPos::parse_a1("A5").unwrap(), "'6")
            .unwrap();
        book.undo().unwrap();
        book.undo().unwrap();
        assert!(book.number_text_ignored(sheet, CellPos::parse_a1("A5").unwrap()));
        assert_eq!(ignored_parts(&book), read);
    }

    #[test]
    fn a_combined_ignore_survives_and_an_edited_cell_is_forgotten_through_save_and_reopen() {
        use std::collections::HashMap;

        let sheet = SheetId(0);
        let id = Workbook::new_empty().unwrap().sheet_key(sheet).unwrap();
        let a1 = CellPos::default();
        let b2 = CellPos::new(RowIdx::clamped(1), ColIdx::clamped(1));
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(sheet, a1, "'49").unwrap();
        book.set_input(sheet, b2, "'12").unwrap();
        let part = concat!(
            r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
            r#"<sheetData/>"#,
            r#"<ignoredErrors><ignoredError sqref="A1 B2" numberStoredAsText="1" evaluatedFormula="1"/>"#,
            r#"</ignoredErrors></worksheet>"#
        );
        let mut budget = crate::sheet_elements::ElementBudget::workbook();
        let settings = crate::sheet_settings::read(part, &mut budget);
        book.carried = crate::sheet_settings::Carried::new(HashMap::from([(id, settings)]));
        let (numbers, _) = book
            .carried
            .get(id)
            .map(|kept| kept.elements.ignored_error_parts())
            .unwrap();
        book.ignored = Arc::new(IgnoredNumbers::from_parts([(id, numbers)]));
        assert!(book.number_text_ignored(sheet, a1));
        assert!(book.number_text_ignored(sheet, b2));
        book.set_input(sheet, a1, "50").unwrap();
        assert!(!book.number_text_ignored(sheet, a1));
        assert!(book.number_text_ignored(sheet, b2));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        crate::save::save_xlsx(
            book.save_snapshot(&path, crate::save::SaveTarget::Document)
                .unwrap(),
        )
        .unwrap();
        let reopened = crate::file::open_xlsx(&path).unwrap().workbook;
        let sheet = reopened.sheets()[0].id;
        let id = reopened.sheet_key(sheet).unwrap();
        assert!(!reopened.number_text_ignored(sheet, a1));
        assert!(reopened.number_text_ignored(sheet, b2));
        let (_, others) = reopened
            .carried
            .get(id)
            .map(|kept| kept.elements.ignored_error_parts())
            .unwrap();
        assert!(
            others.iter().any(|rule| rule.contains("evaluatedFormula")),
            "{others:?}"
        );
    }
}

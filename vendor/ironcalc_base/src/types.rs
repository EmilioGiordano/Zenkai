use bitcode::{Decode, Encode};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fmt::Display};

use crate::{
    cell_store::CellStore, cf_types::ConditionalFormatting, data_table::DataTable,
    expressions::token::Error,
};

fn default_as_false() -> bool {
    false
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone, Default)]
#[serde(untagged)]
pub enum Color {
    Rgb(String),
    /// Theme slot index and tint. Tint ∈ [-1, 1]: positive lightens, negative darkens.
    Theme(i32, f64),
    /// No color — equivalent to OOXML `<color auto="1"/>` or absence of `<color>`.
    #[default]
    None,
}

/// Valid hex colors are #FFAABB
/// #fff is not valid
fn is_valid_hex_color(color: &str) -> bool {
    if color.chars().count() != 7 {
        return false;
    }
    if !color.starts_with('#') {
        return false;
    }
    if let Ok(z) = i32::from_str_radix(&color[1..], 16) {
        if (0..=0xffffff).contains(&z) {
            return true;
        }
    }
    false
}

impl Color {
    pub fn is_none(&self) -> bool {
        matches!(self, Color::None)
    }

    pub fn is_some(&self) -> bool {
        !matches!(self, Color::None)
    }

    /// Resolves the color to a `#RRGGBB` string, consulting the workbook theme when needed.
    /// Returns an empty string for `Color::None`.
    pub fn to_rgb(&self, theme: &Theme) -> String {
        match self {
            Color::Rgb(s) => s.clone(),
            Color::Theme(idx, tint) => theme.resolve(*idx, *tint),
            Color::None => String::new(),
        }
    }

    pub fn from_rgb(color: &str) -> Result<Self, String> {
        if is_valid_hex_color(color) {
            return Ok(Color::Rgb(color.to_string()));
        }
        Err(format!("Invalid color: '{}'.", color))
    }

    /// Parses a color from the JS/WASM parameter format:
    /// - `""` => `Color::None`
    /// - `"#RRGGBB"` => `Color::Rgb(...)`
    /// - `"[index, tint]"` => `Color::Theme(index, tint)`
    pub fn from_param(s: &str) -> Result<Self, String> {
        if s.is_empty() {
            return Ok(Color::None);
        }
        if is_valid_hex_color(s) {
            return Ok(Color::Rgb(s.to_string()));
        }
        if let Some(inner) = s.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let mut parts = inner.splitn(2, ',');
            if let (Some(idx_str), Some(tint_str)) = (parts.next(), parts.next()) {
                if let (Ok(idx), Ok(tint)) = (
                    idx_str.trim().parse::<i32>(),
                    tint_str.trim().parse::<f64>(),
                ) {
                    return Ok(Color::Theme(idx, tint));
                }
            }
        }
        Err(format!("Invalid color: '{}'.", s))
    }
}

#[derive(Encode, Decode, Debug, PartialEq, Eq, Clone)]
pub struct Metadata {
    pub application: String,
    pub app_version: String,
    pub creator: String,
    pub last_modified_by: String,
    pub created: String,       // "2020-08-06T21:20:53Z",
    pub last_modified: String, //"2020-11-20T16:24:35"
}

/// The day a workbook's date serials count from (`workbookPr date1904` in xlsx).
#[derive(Encode, Decode, Debug, PartialEq, Eq, Clone, Copy, Default)]
pub enum DateSystem {
    /// Serial 1 is 1 January 1900, and serial 60 Excel's fictitious 29 February 1900.
    #[default]
    Date1900,
    /// Serial 0 is 1 January 1904, as in Excel for Mac before 2011.
    Date1904,
}

/// The version of Excel's functions a workbook is calculated with (`xlwcv:version setVersion` in
/// xlsx). It decides how LEN, MID, FIND, SEARCH and REPLACE count a character outside the Basic
/// Multilingual Plane, such as an emoji.
#[derive(Encode, Decode, Debug, PartialEq, Eq, Clone, Copy, Default)]
pub enum CompatibilityVersion {
    /// It counts as two. What a file that says nothing means.
    #[default]
    Version1,
    /// It counts as one.
    Version2,
}

/// When Excel calculates a workbook (`calcPr calcMode` in xlsx).
#[derive(Encode, Decode, Debug, PartialEq, Eq, Clone, Copy, Default)]
pub enum CalculationMode {
    #[default]
    Automatic,
    /// Automatic but for the data tables.
    AutomaticExceptTables,
    Manual,
}

/// How Excel shows references (`calcPr refMode` in xlsx). A file always holds them as A1.
#[derive(Encode, Decode, Debug, PartialEq, Eq, Clone, Copy, Default)]
pub enum ReferenceStyle {
    #[default]
    A1,
    R1C1,
}

/// The calculation options a workbook keeps for Excel (`calcPr` in xlsx). They are only
/// carried from the import to the export: IronCalc calculates in the same way with any of them.
#[derive(Encode, Decode, Debug, PartialEq, Clone)]
pub struct CalculationSettings {
    pub mode: CalculationMode,
    pub full_calculation_on_load: bool,
    pub reference_style: ReferenceStyle,
    pub iterate: bool,
    /// The most iterations of a circular reference, from 1 to [Self::MAX_ITERATIONS].
    pub iterate_count: u32,
    /// The iterations end once no value changes by more than this, which is never negative.
    pub iterate_delta: f64,
    /// False calculates with the numbers as displayed.
    pub full_precision: bool,
    /// Whether a workbook in manual mode is calculated before each save.
    pub calculate_on_save: bool,
    pub concurrent: bool,
    /// The threads the user chose, from 1 to [Self::MAX_THREADS]; `None` leaves it to Excel.
    pub concurrent_threads: Option<u32>,
    pub force_full_calculation: bool,
}

impl CalculationSettings {
    /// The most iterations Excel takes.
    pub const MAX_ITERATIONS: u32 = 32_767;
    /// The most calculation threads Excel takes.
    pub const MAX_THREADS: u32 = 1_024;
}

/// What a file that says nothing means.
impl Default for CalculationSettings {
    fn default() -> Self {
        CalculationSettings {
            mode: CalculationMode::Automatic,
            full_calculation_on_load: false,
            reference_style: ReferenceStyle::A1,
            iterate: false,
            iterate_count: 100,
            iterate_delta: 0.001,
            full_precision: true,
            calculate_on_save: true,
            concurrent: true,
            concurrent_threads: None,
            force_full_calculation: false,
        }
    }
}

#[derive(Encode, Decode, Debug, PartialEq, Clone)]
pub struct WorkbookSettings {
    pub tz: String,
    pub locale: String,
    pub date_system: DateSystem,
    pub calculation: CalculationSettings,
    pub compatibility_version: CompatibilityVersion,
}

/// A Workbook View tracks of the selected sheet for each view
#[derive(Encode, Decode, Debug, PartialEq, Clone)]
pub struct WorkbookView {
    /// The index of the currently selected sheet.
    pub sheet: u32,
    /// The current width of the window
    pub window_width: i64,
    /// The current height of the window
    pub window_height: i64,
}

/// An internal representation of an IronCalc Workbook
#[derive(Encode, Decode, Debug, PartialEq, Clone)]
pub struct Workbook {
    pub shared_strings: Vec<String>,
    pub defined_names: Vec<DefinedName>,
    pub worksheets: Vec<Worksheet>,
    pub styles: Styles,
    pub name: String,
    pub settings: WorkbookSettings,
    pub metadata: Metadata,
    pub tables: HashMap<String, Table>,
    pub views: HashMap<u32, WorkbookView>,
    pub theme: Theme,
}

/// A defined name. The `sheet_id` is the sheet index in case the name is local
#[derive(Encode, Decode, Debug, PartialEq, Eq, Clone)]
pub struct DefinedName {
    pub name: String,
    pub formula: String,
    pub sheet_id: Option<u32>,
    /// What a file says of it besides its name and its sheet, such as `hidden` or `comment`:
    /// each attribute with its value as the file has it, `_xHHHH_` sequences included.
    pub attributes: Vec<(String, String)>,
}

/// * state:
///   18.18.68 ST_SheetState (Sheet Visibility Types)
///   hidden, veryHidden, visible
#[derive(Encode, Decode, Debug, PartialEq, Eq, Clone)]
pub enum SheetState {
    Visible,
    Hidden,
    VeryHidden,
}

impl Display for SheetState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            SheetState::Visible => write!(formatter, "visible"),
            SheetState::Hidden => write!(formatter, "hidden"),
            SheetState::VeryHidden => write!(formatter, "veryHidden"),
        }
    }
}

/// Represents the state of the worksheet as seen by the user. This includes
/// details such as the currently selected cell, the visible range, and the
/// position of the viewport.
#[derive(Encode, Decode, Debug, PartialEq, Clone)]
pub struct WorksheetView {
    /// The row index of the currently selected cell.
    pub row: i32,
    /// The column index of the currently selected cell.
    pub column: i32,
    /// The selected range in the worksheet, specified as [start_row, start_column, end_row, end_column].
    pub range: [i32; 4],
    /// The row index of the topmost visible cell in the worksheet view.
    pub top_row: i32,
    /// The column index of the leftmost visible cell in the worksheet view.
    pub left_column: i32,
}

/// Internal representation of a worksheet Excel object
#[derive(Encode, Decode, Debug, PartialEq, Clone)]
pub struct Worksheet {
    pub dimension: String,
    pub cols: Vec<Col>,
    /// Sorted by row. The entries of a row keep the order the file gave them, and the
    /// first is the one in force; [Worksheet::row_entry] finds it by binary search.
    pub rows: Vec<Row>,
    pub name: String,
    pub sheet_data: CellStore,
    pub shared_formulas: Vec<String>,
    pub sheet_id: u32,
    pub state: SheetState,
    pub color: Color,
    pub merge_cells: Vec<String>,
    pub comments: Vec<Comment>,
    pub frozen_rows: i32,
    pub frozen_columns: i32,
    pub views: HashMap<u32, WorksheetView>,
    /// Whether or not to show the grid lines in the worksheet
    pub show_grid_lines: bool,
    /// Whether or not to show the row numbers and column letters of the worksheet
    pub show_row_col_headers: bool,
    pub conditional_formatting: Vec<ConditionalFormatting>,
    /// The sheet's AutoFilter, if it has one
    pub auto_filter: Option<AutoFilter>,
    /// The sizes rows and columns take when they have no entry of their own.
    pub default_sizes: DefaultSizes,
}

/// What `sheetFormatPr` sets for the rows and columns of a sheet that have no entry.
/// `None` leaves the size to the file or the application.
#[derive(Encode, Decode, Debug, PartialEq, Clone, Copy, Default)]
pub struct DefaultSizes {
    /// Row height in points.
    pub row_height: Option<f64>,
    /// Column width in the unit of [Col::width].
    pub column_width: Option<f64>,
}

/// A sheet's AutoFilter: the area it covers, its header row first, the criteria of its
/// columns and the rows it hides. Rows it hides are hidden rows of the sheet too; they are
/// listed here so that removing a criterion never shows a row hidden by hand.
// ECMA-376-1:2016 section 18.3.1.2
#[derive(Encode, Decode, Debug, PartialEq, Eq, Clone)]
pub struct AutoFilter {
    pub first_row: i32,
    pub first_column: i32,
    pub last_row: i32,
    pub last_column: i32,
    /// At most one per column, sorted by `column`
    pub columns: Vec<FilterColumn>,
    /// The data rows the filter hides, sorted
    pub filtered_rows: Vec<i32>,
    /// The data rows the `Kept` rules hide, sorted. A file does not say which rule hid a
    /// row, so the kept rules share them.
    pub kept_rows: Vec<i32>,
    /// The last sort of the range, kept for Excel's Reapply
    pub sort_state: Option<SortState>,
    /// Its `<extLst>` as written in the file, written back as it is; empty when it has none
    pub extensions: String,
}

// ECMA-376-1:2016 section 18.3.2.7
#[derive(Encode, Decode, Debug, PartialEq, Eq, Clone)]
pub struct FilterColumn {
    /// Offset from the first column of the filter, the file's `colId`
    pub column: i32,
    pub criteria: FilterCriteria,
    pub hidden_button: bool,
    pub show_button: bool,
}

#[derive(Encode, Decode, Debug, PartialEq, Eq, Clone)]
pub enum FilterCriteria {
    /// The column filters nothing
    None,
    /// Rows whose shown text matches one of `values`, ignoring case, are shown, and empty
    /// cells when `blank`
    Values { values: Vec<String>, blank: bool },
    /// A rule IronCalc does not evaluate (custom, dynamic, colour, icon, top 10 or date
    /// filters), as the children of its `<filterColumn>`, written back as they are
    Kept(String),
}

// ECMA-376-1:2016 section 18.3.1.92
#[derive(Encode, Decode, Debug, PartialEq, Eq, Clone)]
pub struct SortState {
    pub first_row: i32,
    pub first_column: i32,
    pub last_row: i32,
    pub last_column: i32,
    pub conditions: Vec<SortCondition>,
    /// Its other attributes as written in the file, escaped, each with a leading space
    pub attributes: String,
    /// Its `<extLst>` as written in the file; empty when it has none
    pub extensions: String,
}

// ECMA-376-1:2016 section 18.3.1.91
#[derive(Encode, Decode, Debug, PartialEq, Eq, Clone)]
pub struct SortCondition {
    pub first_row: i32,
    pub first_column: i32,
    pub last_row: i32,
    pub last_column: i32,
    pub descending: bool,
    /// Its other attributes as written in the file, escaped, each with a leading space
    pub attributes: String,
}

// ECMA-376-1:2016 section 18.3.1.73
#[derive(Encode, Decode, Debug, PartialEq, Clone)]
pub struct Row {
    /// Row index
    pub r: i32,
    pub height: f64,
    // Whether the file gave the row a height, or a person did. Without one `height` is only
    // the default, and the row is saved with no `ht`.
    pub has_height: bool,
    pub custom_format: bool,
    pub custom_height: bool,
    pub s: i32,
    pub hidden: bool,
}

impl Row {
    // An entry that says nothing the sheet does not already say, such as the one hiding a
    // row creates: showing the row takes it back.
    pub(crate) fn is_bare(&self) -> bool {
        let Row {
            r: _,
            height: _,
            has_height,
            custom_format,
            custom_height,
            s,
            hidden,
        } = self;
        !has_height && !custom_format && !custom_height && *s == 0 && !hidden
    }
}

// ECMA-376-1:2016 section 18.3.1.13
#[derive(Encode, Decode, Debug, PartialEq, Clone)]
pub struct Col {
    // Column definitions are defined on ranges, unlike rows which store unique, per-row entries.
    /// First column affected by this record. Settings apply to column in \[min, max\] range.
    pub min: i32,
    /// Last column affected by this record. Settings apply to column in \[min, max\] range.
    pub max: i32,
    pub width: f64,
    pub custom_width: bool,
    pub hidden: bool,
    pub style: Option<i32>,
}

impl Col {
    /// True for the entry IronCalc itself makes for a column nobody sized: the default
    /// width, not marked as custom.
    pub fn has_default_width(&self) -> bool {
        !self.custom_width
            && self.width
                == crate::constants::DEFAULT_COLUMN_WIDTH / crate::constants::COLUMN_WIDTH_FACTOR
    }
}

/// Cell type enum matching Excel TYPE() function values.
#[derive(Debug, Eq, PartialEq)]
pub enum CellType {
    Number = 1,
    Text = 2,
    LogicalValue = 4,
    ErrorValue = 16,
    Array = 64,
    CompoundData = 128,
}

/// The evaluated value stored in a formula cell.
/// `Unevaluated` is a transient state that only exists during evaluation.
#[derive(Encode, Decode, Debug, Clone, PartialEq)]
pub enum FormulaValue {
    Unevaluated,
    Boolean(bool),
    Number(f64),
    Text(String),
    // Boxed so the common variants keep `Cell` small.
    Error(Box<ErrorValue>),
    // Kept from an opened file for a formula calling an unknown function; never recalculated.
    Cached(Box<CachedValue>),
    // Kept from an opened file for a formula of a circular reference, until an edit changes
    // what it reads. Never recalculated while it is kept.
    Circular(Box<CachedValue>),
}

#[derive(Encode, Decode, Debug, Clone, PartialEq)]
pub enum CachedValue {
    Boolean(bool),
    Number(f64),
    Text(String),
    Error(ErrorValue),
}

#[derive(Encode, Decode, Debug, Clone, PartialEq)]
pub struct ErrorValue {
    pub ei: Error,
    // Origin cell reference, e.g. "Sheet3!C4"
    pub o: String,
    // Human-readable error message, e.g. "Not implemented function"
    pub m: String,
    // What a file wrote for a value read as this error that the error does not write back.
    pub stored: Option<Box<StoredValue>>,
}

/// The type a file gave a formula value the model reads as an error.
#[derive(Encode, Decode, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StoredKind {
    Error,
    SharedString,
    Date,
}

/// A formula value as a file wrote it: its type, the text of its `<v>` and its value
/// metadata index `vm`.
#[derive(Encode, Decode, Debug, Clone, PartialEq, Eq, Hash)]
pub struct StoredValue {
    pub kind: StoredKind,
    pub text: String,
    pub vm: Option<u32>,
}

impl FormulaValue {
    pub fn error(ei: Error, o: String, m: String) -> Self {
        FormulaValue::Error(Box::new(ErrorValue {
            ei,
            o,
            m,
            stored: None,
        }))
    }

    /// A formula value a file wrote as `kind`, with `value` and value metadata `vm`, that the
    /// model reads as `ei`. What the file wrote is kept whenever `ei` would not write it back.
    pub fn read_as_error(
        kind: StoredKind,
        ei: Error,
        o: String,
        value: Option<&str>,
        vm: Option<&str>,
    ) -> Self {
        // A vm that is not an index points nowhere and is not written back.
        let vm = vm.and_then(|vm| vm.parse::<u32>().ok());
        let (m, text) = match kind {
            StoredKind::Error => {
                let text = value.unwrap_or("#ERROR!");
                let as_named = vm.is_none() && text == ei.to_string();
                (text.to_string(), (!as_named).then_some(text))
            }
            StoredKind::SharedString | StoredKind::Date => (ei.to_string(), value),
        };
        let stored = text.map(|text| {
            Box::new(StoredValue {
                kind,
                text: text.to_string(),
                vm,
            })
        });
        FormulaValue::Error(Box::new(ErrorValue { ei, o, m, stored }))
    }

    pub fn is_cached(&self) -> bool {
        matches!(self, FormulaValue::Cached(_) | FormulaValue::Circular(_))
    }

    pub fn freeze(&mut self) -> bool {
        if self.is_cached() {
            return true;
        }
        match std::mem::replace(self, FormulaValue::Unevaluated).into_cached() {
            Some(cached) => {
                *self = FormulaValue::Cached(cached);
                true
            }
            None => false,
        }
    }

    fn into_cached(self) -> Option<Box<CachedValue>> {
        let cached = match self {
            FormulaValue::Unevaluated => return None,
            FormulaValue::Boolean(b) => CachedValue::Boolean(b),
            FormulaValue::Number(n) => CachedValue::Number(n),
            FormulaValue::Text(s) => CachedValue::Text(s),
            FormulaValue::Error(error) => CachedValue::Error(*error),
            FormulaValue::Cached(cached) | FormulaValue::Circular(cached) => return Some(cached),
        };
        Some(Box::new(cached))
    }

    /// The value kept as that of a cell in a circular reference, when there is one.
    pub(crate) fn into_circular(self) -> Option<FormulaValue> {
        self.into_cached().map(FormulaValue::Circular)
    }

    /// Gives a frozen value back to the evaluation, which replaces it.
    pub(crate) fn thaw(&mut self) {
        *self = match std::mem::replace(self, FormulaValue::Unevaluated) {
            FormulaValue::Cached(cached) | FormulaValue::Circular(cached) => match *cached {
                CachedValue::Boolean(b) => FormulaValue::Boolean(b),
                CachedValue::Number(n) => FormulaValue::Number(n),
                CachedValue::Text(s) => FormulaValue::Text(s),
                CachedValue::Error(error) => FormulaValue::Error(Box::new(error)),
            },
            evaluated => evaluated,
        };
    }

    pub fn number(&self) -> Option<f64> {
        match self {
            FormulaValue::Number(n) => Some(*n),
            FormulaValue::Cached(cached) | FormulaValue::Circular(cached) => match &**cached {
                CachedValue::Number(n) => Some(*n),
                CachedValue::Boolean(_) | CachedValue::Text(_) | CachedValue::Error(_) => None,
            },
            FormulaValue::Unevaluated
            | FormulaValue::Boolean(_)
            | FormulaValue::Text(_)
            | FormulaValue::Error(_) => None,
        }
    }
}

/// The value stored in a spill cell (no formula, no origin tracking).
#[derive(Encode, Decode, Debug, Clone, PartialEq)]
pub enum SpillValue {
    Boolean(bool),
    Number(f64),
    Text(String),
    Error(Error),
}

/// Whether an array formula is a CSE (Ctrl+Shift+Enter) formula, a dynamic formula or a what-if
/// data table.
#[derive(Encode, Decode, Debug, Clone, PartialEq, Eq, Hash)]
pub enum ArrayKind {
    /// Ctrl+Shift+Enter array formula: fills a fixed declared range.
    Cse,
    /// Dynamic array formula: spills into adjacent cells automatically.
    Dynamic,
    /// What-if data table: fills a fixed range with the values of the file, never evaluated.
    DataTable(DataTable),
}

// A cell in a worksheet.
// Every cell has a style index (s) pointing to cell_xfs in the workbook styles.
// Other fields:
// * `f`    — formula index into the sheet's shared_formulas list
// * `si`   — shared string index (SharedString cells only)
// * `v`    — evaluated value (formula/spill cells)
// * `r`    — spill range (width, height) for array/dynamic formula anchors
// * `kind` — Cse, Dynamic or DataTable for array formula anchors
// * `a`    — anchor cell (row, column) for spill cells
#[derive(Encode, Decode, Debug, Clone, PartialEq)]
pub enum Cell {
    EmptyCell { s: i32 },
    BooleanCell { v: bool, s: i32 },
    NumberCell { v: f64, s: i32 },
    // Maybe we should not have this type. In Excel this is just a string
    ErrorCell { ei: Error, s: i32 },
    // Always a shared string
    SharedString { si: i32, s: i32 },
    // A regular (non-array) formula cell.
    // `v` is `Unevaluated` transiently during evaluation, then holds the result.
    CellFormula { f: i32, s: i32, v: FormulaValue },
    // The anchor of an array or dynamic formula. Boxed, with the spill cell below, to keep
    // `Cell` at 32 bytes.
    ArrayFormula(Box<ArrayFormulaCell>),
    // A spill cell: holds a value produced by an array/dynamic formula at `a` (row, column).
    SpillCell(Box<SpillCellValue>),
}

// `kind` distinguishes CSE, dynamic and data table; `r` is the spill range (width, height).
// `v` is `Unevaluated` transiently during evaluation, then holds the anchor cell result.
#[derive(Encode, Decode, Debug, Clone, PartialEq)]
pub struct ArrayFormulaCell {
    pub f: i32,
    pub s: i32,
    pub r: (i32, i32),
    pub kind: ArrayKind,
    pub v: FormulaValue,
}

#[derive(Encode, Decode, Debug, Clone, PartialEq)]
pub struct SpillCellValue {
    pub s: i32,
    pub a: (i32, i32),
    pub v: SpillValue,
}

impl Default for Cell {
    fn default() -> Self {
        Cell::EmptyCell { s: 0 }
    }
}

#[derive(Encode, Decode, Debug, PartialEq, Eq, Clone)]
pub struct Comment {
    pub text: String,
    pub author_name: String,
    pub author_id: Option<String>,
    pub cell_ref: String,
}

// ECMA-376-1:2016 section 18.5.1.2
#[derive(Encode, Decode, Debug, PartialEq, Eq, Clone)]
pub struct Table {
    pub name: String,
    pub display_name: String,
    pub sheet_name: String,
    pub reference: String,
    pub totals_row_count: u32,
    pub header_row_count: u32,
    pub header_row_dxf_id: Option<u32>,
    pub data_dxf_id: Option<u32>,
    pub totals_row_dxf_id: Option<u32>,
    pub columns: Vec<TableColumn>,
    pub style_info: TableStyleInfo,
    pub has_filters: bool,
}

// totals_row_label vs totals_row_function might be mutually exclusive. Use an enum?
// the totals_row_function is an enum not String methinks
#[derive(Encode, Decode, Debug, PartialEq, Eq, Clone)]
pub struct TableColumn {
    pub id: u32,
    pub name: String,
    pub totals_row_label: Option<String>,
    pub header_row_dxf_id: Option<u32>,
    pub data_dxf_id: Option<u32>,
    pub totals_row_dxf_id: Option<u32>,
    pub totals_row_function: Option<String>,
}

impl Default for TableColumn {
    fn default() -> Self {
        TableColumn {
            id: 0,
            name: "Column".to_string(),
            totals_row_label: None,
            totals_row_function: None,
            data_dxf_id: None,
            header_row_dxf_id: None,
            totals_row_dxf_id: None,
        }
    }
}

#[derive(Encode, Decode, Debug, PartialEq, Eq, Clone, Default)]
pub struct TableStyleInfo {
    pub name: Option<String>,
    pub show_first_column: bool,
    pub show_last_column: bool,
    pub show_row_stripes: bool,
    pub show_column_stripes: bool,
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone, Default)]
pub struct DxfFont {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strike: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub u: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub b: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub i: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sz: Option<i32>,
    #[serde(skip_serializing_if = "Color::is_none")]
    #[serde(default)]
    pub color: Color,
}

// Dxf stands for "Differential Formatting". It is used in places like:
// * conditional formatting
// * tables
// to specify partial formatting that overrides the cell formatting.
#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone, Default)]
pub struct Dxf {
    pub font: Option<DxfFont>,
    pub fill: Option<Fill>,
    pub border: Option<DxfBorder>,
    pub num_fmt: Option<NumFmt>,
    pub alignment: Option<Alignment>,
}

/// The border of a [Dxf]. A side that is `None` stays as it was.
#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone, Default)]
pub struct DxfBorder {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left: Option<DxfBorderSide>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub right: Option<DxfBorderSide>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top: Option<DxfBorderSide>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bottom: Option<DxfBorderSide>,
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone)]
pub enum DxfBorderSide {
    /// Written without a line: it takes away the one that was there.
    Empty,
    Line(BorderItem),
}

#[derive(Encode, Decode, Debug, PartialEq, Clone)]
pub struct Styles {
    pub num_fmts: Vec<NumFmt>,
    pub fonts: Vec<Font>,
    pub fills: Vec<Fill>,
    pub borders: Vec<Border>,
    pub cell_style_xfs: Vec<CellStyleXfs>,
    pub cell_xfs: Vec<CellXfs>,
    pub cell_styles: Vec<CellStyles>,
    pub dxfs: Vec<Dxf>,
}

impl Default for Styles {
    fn default() -> Self {
        Styles {
            num_fmts: vec![],
            fonts: vec![Default::default()],
            fills: vec![Default::default(), Default::default()],
            borders: vec![Default::default()],
            cell_style_xfs: vec![Default::default()],
            cell_xfs: vec![Default::default()],
            cell_styles: vec![Default::default()],
            dxfs: vec![],
        }
    }
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone)]
pub struct Style {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alignment: Option<Alignment>,
    pub num_fmt: String,
    pub fill: Fill,
    pub font: Font,
    pub border: Border,
    pub quote_prefix: bool,
}

impl Default for Style {
    fn default() -> Self {
        Style {
            alignment: None,
            num_fmt: "general".to_string(),
            fill: Fill::default(),
            font: Font::default(),
            border: Border::default(),
            quote_prefix: false,
        }
    }
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Eq, Clone)]
pub struct NumFmt {
    pub num_fmt_id: i32,
    pub format_code: String,
}

impl Default for NumFmt {
    fn default() -> Self {
        NumFmt {
            num_fmt_id: 0,
            format_code: "general".to_string(),
        }
    }
}

// ST_FontScheme simple type (§18.18.33).
// Usually major fonts are used for styles like headings,
// and minor fonts are used for body and paragraph text.
#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Eq, Clone)]
#[serde(rename_all = "lowercase")]
#[derive(Default)]
pub enum FontScheme {
    #[default]
    Minor,
    Major,
    None,
}

impl Display for FontScheme {
    fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            FontScheme::Minor => write!(formatter, "minor"),
            FontScheme::Major => write!(formatter, "major"),
            FontScheme::None => write!(formatter, "none"),
        }
    }
}

// ST_UnderlineValues simple type (§18.18.85).
#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Eq, Clone, Copy, Default)]
#[serde(rename_all = "camelCase")]
pub enum FontUnderline {
    #[default]
    None,
    Single,
    Double,
    SingleAccounting,
    DoubleAccounting,
}

impl FontUnderline {
    pub fn is_none(&self) -> bool {
        *self == FontUnderline::None
    }
}

impl Display for FontUnderline {
    fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            FontUnderline::None => write!(formatter, "none"),
            FontUnderline::Single => write!(formatter, "single"),
            FontUnderline::Double => write!(formatter, "double"),
            FontUnderline::SingleAccounting => write!(formatter, "singleAccounting"),
            FontUnderline::DoubleAccounting => write!(formatter, "doubleAccounting"),
        }
    }
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone)]
pub struct Font {
    #[serde(default = "default_as_false")]
    #[serde(skip_serializing_if = "is_false")]
    pub strike: bool,
    #[serde(default)]
    #[serde(skip_serializing_if = "FontUnderline::is_none")]
    pub u: FontUnderline,
    #[serde(default = "default_as_false")]
    #[serde(skip_serializing_if = "is_false")]
    pub b: bool,
    #[serde(default = "default_as_false")]
    #[serde(skip_serializing_if = "is_false")]
    pub i: bool,
    // In points; Excel allows fractional sizes such as 10.5.
    pub sz: f64,
    #[serde(skip_serializing_if = "Color::is_none")]
    #[serde(default)]
    pub color: Color,
    pub name: String,
    // This is the font family fallback
    // 1 -> serif
    // 2 -> sans serif
    // 3 -> monospaced
    // ...
    pub family: i32,
    pub scheme: FontScheme,
}

impl Font {
    /// Apart, to compare with it without making a font.
    pub(crate) const DEFAULT_COLOR: Color = Color::None;
}

impl Default for Font {
    fn default() -> Self {
        Font {
            strike: false,
            u: FontUnderline::None,
            b: false,
            i: false,
            sz: 12.0,
            color: Font::DEFAULT_COLOR,
            name: "Inter".to_string(),
            family: 2,
            scheme: FontScheme::Minor,
        }
    }
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone, Default)]
pub struct Fill {
    #[serde(skip_serializing_if = "Color::is_none")]
    #[serde(default)]
    pub color: Color,
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Eq, Clone)]
#[serde(rename_all = "lowercase")]
#[derive(Default)]
pub enum HorizontalAlignment {
    Center,
    CenterContinuous,
    Distributed,
    Fill,
    #[default]
    General,
    Justify,
    Left,
    Right,
}

// Note that alignment in "General" depends on type

impl HorizontalAlignment {
    fn is_default(&self) -> bool {
        self == &HorizontalAlignment::default()
    }
}

// FIXME: Is there a way to generate this automatically?
impl Display for HorizontalAlignment {
    fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            HorizontalAlignment::Center => write!(formatter, "center"),
            HorizontalAlignment::CenterContinuous => write!(formatter, "centerContinuous"),
            HorizontalAlignment::Distributed => write!(formatter, "distributed"),
            HorizontalAlignment::Fill => write!(formatter, "fill"),
            HorizontalAlignment::General => write!(formatter, "general"),
            HorizontalAlignment::Justify => write!(formatter, "justify"),
            HorizontalAlignment::Left => write!(formatter, "left"),
            HorizontalAlignment::Right => write!(formatter, "right"),
        }
    }
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Eq, Clone)]
#[serde(rename_all = "lowercase")]
#[derive(Default)]
pub enum VerticalAlignment {
    #[default]
    Bottom,
    Center,
    Distributed,
    Justify,
    Top,
}

impl VerticalAlignment {
    fn is_default(&self) -> bool {
        self == &VerticalAlignment::default()
    }
}

impl Display for VerticalAlignment {
    fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            VerticalAlignment::Bottom => write!(formatter, "bottom"),
            VerticalAlignment::Center => write!(formatter, "center"),
            VerticalAlignment::Distributed => write!(formatter, "distributed"),
            VerticalAlignment::Justify => write!(formatter, "justify"),
            VerticalAlignment::Top => write!(formatter, "top"),
        }
    }
}

// 1762
#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Eq, Clone, Default)]
pub struct Alignment {
    #[serde(default)]
    #[serde(skip_serializing_if = "HorizontalAlignment::is_default")]
    pub horizontal: HorizontalAlignment,
    #[serde(skip_serializing_if = "VerticalAlignment::is_default")]
    #[serde(default)]
    pub vertical: VerticalAlignment,
    #[serde(default = "default_as_false")]
    #[serde(skip_serializing_if = "is_false")]
    pub wrap_text: bool,
    #[serde(default = "default_as_false")]
    #[serde(skip_serializing_if = "is_false")]
    pub shrink_to_fit: bool,
    // The file's raw `textRotation`: 0 or absent is flat, 255 is stacked. Kept as read,
    // including the out-of-range 181..254 seen in the wild, so a save never loses data.
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_rotation: Option<u16>,
}

#[derive(Encode, Decode, Debug, PartialEq, Eq, Clone)]
pub struct CellStyleXfs {
    pub num_fmt_id: i32,
    pub font_id: i32,
    pub fill_id: i32,
    pub border_id: i32,
    pub apply_number_format: bool,
    pub apply_border: bool,
    pub apply_alignment: bool,
    pub apply_protection: bool,
    pub apply_font: bool,
    pub apply_fill: bool,
}

impl Default for CellStyleXfs {
    fn default() -> Self {
        CellStyleXfs {
            num_fmt_id: 0,
            font_id: 0,
            fill_id: 0,
            border_id: 0,
            apply_number_format: true,
            apply_border: true,
            apply_alignment: true,
            apply_protection: true,
            apply_font: true,
            apply_fill: true,
        }
    }
}

/// The formatting categories a named style includes — Excel's "Style Includes"
/// checkboxes, stored as the `apply*` attributes of the style's `cellStyleXfs`
/// record. Applying the style to a cell only stamps the included categories.
/// The default (like "Normal") includes everything; the built-in "Percent",
/// for example, includes only the number format.
#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Eq, Clone, Copy)]
#[serde(default)]
pub struct StyleIncludes {
    pub number_format: bool,
    pub font: bool,
    pub fill: bool,
    pub border: bool,
    pub alignment: bool,
    pub protection: bool,
}

impl Default for StyleIncludes {
    fn default() -> Self {
        StyleIncludes {
            number_format: true,
            font: true,
            fill: true,
            border: true,
            alignment: true,
            protection: true,
        }
    }
}

#[derive(Encode, Decode, Debug, PartialEq, Eq, Clone, Default)]
pub struct CellXfs {
    pub xf_id: i32,
    pub num_fmt_id: i32,
    pub font_id: i32,
    pub fill_id: i32,
    pub border_id: i32,
    pub apply_number_format: bool,
    pub apply_border: bool,
    pub apply_alignment: bool,
    pub apply_protection: bool,
    pub apply_font: bool,
    pub apply_fill: bool,
    pub quote_prefix: bool,
    pub alignment: Option<Alignment>,
}

#[derive(Encode, Decode, Debug, PartialEq, Eq, Clone)]
pub struct CellStyles {
    pub name: String,
    pub xf_id: i32,
    pub builtin_id: i32,
}

impl Default for CellStyles {
    fn default() -> Self {
        CellStyles {
            name: "normal".to_string(),
            xf_id: 0,
            builtin_id: 0,
        }
    }
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Eq, PartialOrd, Clone)]
#[serde(rename_all = "lowercase")]
// From the lightest to the heaviest, which is the one a shared edge shows.
pub enum BorderStyle {
    Hair,
    Dotted,
    DashDotDot,
    DashDot,
    Dashed,
    Thin,
    MediumDashDotDot,
    SlantDashDot,
    MediumDashDot,
    MediumDashed,
    Medium,
    Thick,
    Double,
}

impl Display for BorderStyle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            BorderStyle::Thin => write!(formatter, "thin"),
            BorderStyle::Thick => write!(formatter, "thick"),
            BorderStyle::SlantDashDot => write!(formatter, "slantDashDot"),
            BorderStyle::MediumDashed => write!(formatter, "mediumDashed"),
            BorderStyle::MediumDashDotDot => write!(formatter, "mediumDashDotDot"),
            BorderStyle::MediumDashDot => write!(formatter, "mediumDashDot"),
            BorderStyle::Medium => write!(formatter, "medium"),
            BorderStyle::Double => write!(formatter, "double"),
            BorderStyle::Dotted => write!(formatter, "dotted"),
            BorderStyle::Hair => write!(formatter, "hair"),
            BorderStyle::Dashed => write!(formatter, "dashed"),
            BorderStyle::DashDot => write!(formatter, "dashDot"),
            BorderStyle::DashDotDot => write!(formatter, "dashDotDot"),
        }
    }
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone)]
pub struct BorderItem {
    pub style: BorderStyle,
    #[serde(skip_serializing_if = "Color::is_none")]
    #[serde(default)]
    pub color: Color,
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Clone, Default)]
pub struct Border {
    #[serde(default = "default_as_false")]
    #[serde(skip_serializing_if = "is_false")]
    pub diagonal_up: bool,
    #[serde(default = "default_as_false")]
    #[serde(skip_serializing_if = "is_false")]
    pub diagonal_down: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left: Option<BorderItem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub right: Option<BorderItem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top: Option<BorderItem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bottom: Option<BorderItem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diagonal: Option<BorderItem>,
}

/// Information need to show a sheet tab in the UI
/// The color is serialized only if it is not Color::None
#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub struct SheetProperties {
    pub name: String,
    pub state: String,
    pub sheet_id: u32,
    #[serde(skip_serializing_if = "Color::is_none")]
    #[serde(default)]
    pub color: Color,
}

#[derive(Serialize, Deserialize, Encode, Decode, Debug, PartialEq, Eq, Clone)]
pub struct Theme {
    pub name: String,
    pub dk1: String,
    pub lt1: String,
    pub dk2: String,
    pub lt2: String,
    pub accent1: String,
    pub accent2: String,
    pub accent3: String,
    pub accent4: String,
    pub accent5: String,
    pub accent6: String,
    pub hlink: String,
    pub fol_hlink: String,
}

impl Default for Theme {
    fn default() -> Self {
        Theme {
            name: "Office".to_string(),
            dk1: "#000000".to_string(),
            lt1: "#FFFFFF".to_string(),
            dk2: "#44546A".to_string(),
            lt2: "#E7E6E6".to_string(),
            accent1: "#4472C4".to_string(),
            accent2: "#ED7D31".to_string(),
            accent3: "#A5A5A5".to_string(),
            accent4: "#FFC000".to_string(),
            accent5: "#5B9BD5".to_string(),
            accent6: "#70AD47".to_string(),
            hlink: "#0563C1".to_string(),
            fol_hlink: "#954F72".to_string(),
        }
    }
}

impl Theme {
    /// Resolves a `theme="N"` attribute (and optional `tint`) to an `#RRGGBB` string.
    /// Applies the OOXML dk/lt swap for indices 0–3.
    pub fn resolve(&self, theme_index: i32, tint: f64) -> String {
        use crate::colors::hex_with_tint_to_rgb;
        let color = match theme_index {
            0 => &self.lt1,
            1 => &self.dk1,
            2 => &self.lt2,
            3 => &self.dk2,
            4 => &self.accent1,
            5 => &self.accent2,
            6 => &self.accent3,
            7 => &self.accent4,
            8 => &self.accent5,
            9 => &self.accent6,
            10 => &self.hlink,
            11 => &self.fol_hlink,
            _ => &self.dk1,
        };
        hex_with_tint_to_rgb(color, tint)
    }
}

#[cfg(test)]
mod test {
    use super::*;
    #[test]
    fn test_is_valid_hex_color() {
        assert!(is_valid_hex_color("#000000"));
        assert!(is_valid_hex_color("#ffffff"));

        assert!(!is_valid_hex_color("000000"));
        assert!(!is_valid_hex_color("ffffff"));

        assert!(!is_valid_hex_color("#gggggg"));

        // Not obvious cases unrecognized as colors
        assert!(!is_valid_hex_color("#ffffff "));
        assert!(!is_valid_hex_color("#fff")); // CSS shorthand
        assert!(!is_valid_hex_color("#ffffff00")); // with alpha channel
    }
}

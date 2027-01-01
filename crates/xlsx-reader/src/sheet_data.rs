use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use ironcalc::base::cell_store::CellStore;
use ironcalc::base::data_table::DataTable;
use ironcalc::base::expressions::utils::{
    column_to_number, is_valid_column_number, is_valid_row, parse_reference_a1,
};
use ironcalc::base::open_budget::{ArrayCells, cell_text_bytes};
use ironcalc::base::types::{Cell, Row};
use ironcalc::import::{RichErrors, has_whole_data_table, keeps_data_table_value};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use zenkai_types::MAX_ROW_POINTS;

mod merge;
mod runs;
mod shared_runs;
mod values;
mod xml;

use crate::ReadError;
use crate::limits::{self, BYTES_PER_UNIQUE_STRING};
use crate::shapes::{ShapeReader, Sharing, SheetNames};
use crate::text::parse_bool_false;
pub(crate) use shared_runs::runs_of_items;
use values::{ValueCell, excel_refuses, formula_cell};

// Anything the checker in the engine's preflight looks at; inside <sheetData> only <f> is
// expected, so any other one means a file this reader does not handle. That includes the
// phonetic runs of an inline string, which only the preflight of a whole sheet reports.
const CHECKED_ELEMENTS: &[&[u8]] = &[
    b"cfvo",
    b"formula",
    b"formula1",
    b"formula2",
    b"definedName",
    b"hyperlinks",
    b"dataValidations",
    b"autoFilter",
    b"sheetProtection",
    b"customSheetViews",
    b"customWorkbookViews",
    b"scenarios",
    b"cellWatches",
    b"sparklineGroups",
    b"conditionalFormattings",
    b"slicerList",
    b"timelineRefs",
    b"workbookProtection",
    b"rPh",
];

const DEFAULT_ROW_HEIGHT: f64 = 14.5;

// One string of a sheet. Equal texts share one, but for a text with fonts of its own: only those
// written alike share theirs, or a save would give the fonts of one cell to another.
#[derive(Clone)]
#[cfg_attr(test, derive(Debug, PartialEq))]
pub(crate) struct SheetText {
    pub(crate) text: Arc<str>,
    pub(crate) fonts: Option<TextFonts>,
}

#[derive(Clone)]
#[cfg_attr(test, derive(Debug, PartialEq))]
pub(crate) struct TextFonts {
    // The content of the <is> as the file writes it.
    pub(crate) source: Arc<str>,
    // The content of the <si> that holds the same, or None when the fonts are not kept.
    pub(crate) runs: Option<Arc<str>>,
}

// The cells of a sheet in document order, built straight into the model's cell store as
// the pieces of its XML are read. Cells listed in `string_cells` hold a sheet-local string
// index and every formula cell, listed in `formula_cells` in the order of `events`, holds
// an index into `events`; both are resolved once all sheets are read, because IronCalc
// numbers strings and formulas in document order. Formula texts are owned so row pieces
// can be dropped as the worksheet streams in, one per shape: `shapes` gives the job of
// each shape met so far.
#[derive(Default)]
#[cfg_attr(test, derive(Debug, PartialEq))]
pub(crate) struct SheetCells {
    pub(crate) rows: Vec<Row>,
    pub(crate) data: CellStore,
    pub(crate) strings: Vec<SheetText>,
    pub(crate) string_cells: Vec<Slot>,
    pub(crate) formula_cells: Vec<Slot>,
    pub(crate) events: Vec<FormulaEvent>,
    pub(crate) jobs: Vec<FormulaJob>,
    pub(crate) shapes: HashMap<Box<[u8]>, usize>,
    string_index: HashMap<Arc<str>, usize>,
    // By the source of the fonts.
    fonts_index: HashMap<Arc<str>, usize>,
    first_row: i32,
    last_row: i32,
    // The highest style index a row or cell names; one past cellXfs is left to IronCalc.
    pub(crate) highest_style: i32,
    cell_count: u64,
    string_bytes: u64,
    job_bytes: u64,
    result_text_bytes: u64,
    pub(crate) refused_value: bool,
}

// What the memory budget is charged for, so a piece pays for the difference it added.
#[derive(Clone, Copy, Default)]
pub(crate) struct Totals {
    pub(crate) cells: u64,
    pub(crate) formulas: u64,
    pub(crate) shapes: u64,
    pub(crate) rows: u64,
    pub(crate) bytes: u64,
    pub(crate) result_text: u64,
}

impl SheetCells {
    // The sheet-local index of the text, added when no string had it before.
    fn intern_with(&mut self, text: &str, shared: impl FnOnce() -> Arc<str>) -> i32 {
        let index = match self.string_index.get(text) {
            Some(index) => *index,
            None => {
                let next = self.strings.len();
                let shared = shared();
                self.string_bytes += shared.len() as u64 + BYTES_PER_UNIQUE_STRING;
                self.string_index.insert(shared.clone(), next);
                self.strings.push(SheetText {
                    text: shared,
                    fonts: None,
                });
                next
            }
        };
        i32::try_from(index).unwrap_or(i32::MAX)
    }

    // The text is charged twice, as `assemble` adds a plain one.
    fn intern_with_fonts(&mut self, text: Arc<str>, fonts: TextFonts) -> i32 {
        let index = match self.fonts_index.get(&fonts.source) {
            Some(index) => *index,
            None => {
                let next = self.strings.len();
                let kept = fonts.runs.as_ref().map_or(0, |runs| runs.len());
                let bytes = 2 * text.len() + fonts.source.len() + kept;
                self.string_bytes += bytes as u64 + 2 * BYTES_PER_UNIQUE_STRING;
                self.fonts_index.insert(Arc::clone(&fonts.source), next);
                self.strings.push(SheetText {
                    text,
                    fonts: Some(fonts),
                });
                next
            }
        };
        i32::try_from(index).unwrap_or(i32::MAX)
    }

    pub(crate) fn totals(&self) -> Totals {
        Totals {
            cells: self.cell_count,
            formulas: self.events.len() as u64,
            shapes: self.jobs.len() as u64,
            rows: self.data.row_count() as u64,
            bytes: self.string_bytes.saturating_add(self.job_bytes),
            result_text: self.result_text_bytes,
        }
    }
}

#[derive(Clone, Copy)]
#[cfg_attr(test, derive(Debug, PartialEq))]
pub(crate) struct Slot {
    pub(crate) row: i32,
    pub(crate) column: i32,
}

#[cfg_attr(test, derive(Debug, PartialEq))]
pub(crate) enum FormulaEvent {
    Convert { job: usize },
    SharedAnchor { si: i32, job: usize },
    SharedChild { si: i32 },
}

#[cfg_attr(test, derive(Debug, PartialEq))]
pub(crate) struct FormulaJob {
    pub(crate) text: String,
    pub(crate) row: i32,
    pub(crate) column: i32,
    pub(crate) array: bool,
    pub(crate) sharing: Sharing,
}

pub(crate) fn unreadable(error: impl ToString) -> ReadError {
    ReadError::Unreadable(error.to_string())
}

// IronCalc reads a style index that is not a non-negative number as the default style.
fn style_index(attribute: Option<&str>) -> i32 {
    attribute
        .and_then(|s| s.parse::<i32>().ok())
        .filter(|style| *style >= 0)
        .unwrap_or(0)
}

// Of a data table that a save would not write back as it is.
fn unread_data_table() -> ReadError {
    unreadable("data table formulas")
}

fn unsupported(what: &str) -> ReadError {
    ReadError::Unsupported(what.to_string())
}

// Reads a run of whole <row> elements, the content of <sheetData> or a piece of it, into
// `cells`. True when an array formula claims rows past the last one read: a later piece
// would read those cells without knowing their anchor.
pub(crate) fn scan_rows_into(
    cells: &mut SheetCells,
    rows: &str,
    prefixes: &[Vec<u8>],
    names: SheetNames<'_>,
) -> Result<bool, ReadError> {
    let mut reader = Reader::from_str(rows);
    let config = reader.config_mut();
    config.check_end_names = true;
    config.check_comments = true;
    let mut scanner = Scanner {
        rows,
        reader,
        prefixes,
        sheet_name: names.sheet,
        rich_errors: names.rich_errors,
        shapes: ShapeReader::new(names),
        array_cells: HashMap::new(),
        array_cells_claimed: ArrayCells::default(),
        data_tables: HashMap::new(),
        spill_end: 0,
        row_buffer: Vec::new(),
        cells,
    };
    scanner.rows()?;
    let spills = scanner.spill_end > scanner.cells.last_row;
    if !spills && !scanner.has_whole_data_tables() {
        return Err(unread_data_table());
    }
    Ok(spills)
}

#[cfg(test)]
pub(crate) fn scan_rows(
    rows: &str,
    prefixes: &[Vec<u8>],
    names: SheetNames<'_>,
) -> Result<SheetCells, ReadError> {
    let mut cells = SheetCells::default();
    scan_rows_into(&mut cells, rows, prefixes, names)?;
    Ok(cells)
}

struct Scanner<'a, 's> {
    rows: &'a str,
    reader: Reader<&'a [u8]>,
    prefixes: &'s [Vec<u8>],
    sheet_name: &'s str,
    rich_errors: Option<&'s RichErrors>,
    shapes: ShapeReader<'s>,
    array_cells: HashMap<(i32, i32), (i32, i32)>,
    array_cells_claimed: ArrayCells,
    // The size of each data table of this piece, by its first cell.
    data_tables: HashMap<(i32, i32), (i32, i32)>,
    // The last row an array formula of this piece reaches.
    spill_end: i32,
    row_buffer: Vec<(i32, Cell)>,
    cells: &'s mut SheetCells,
}

struct CellXml<'a> {
    values: usize,
    value: Option<Cow<'a, str>>,
    inline: Option<InlineText>,
    formulas: usize,
    formula: Option<FormulaXml<'a>>,
    has_data_table: bool,
}

struct InlineText {
    text: String,
    fonts: Option<TextFonts>,
}

struct FormulaXml<'a> {
    kind: Option<String>,
    reference: Option<String>,
    si: Option<String>,
    calculate_always: bool,
    text: Option<Cow<'a, str>>,
    // Only those of a data table.
    all_attributes: Vec<(String, String)>,
}

enum CellArray {
    None,
    Dynamic(i32, i32),
    Cse(i32, i32),
    DataTable(DataTable, (i32, i32)),
}

impl<'a> Scanner<'a, '_> {
    fn rows(&mut self) -> Result<(), ReadError> {
        loop {
            match self.next()? {
                Event::Start(start) if start.local_name().as_ref() == b"row" => {
                    self.row(&start, false)?;
                }
                Event::Empty(start) if start.local_name().as_ref() == b"row" => {
                    self.row(&start, true)?;
                }
                // Blank text between rows, including carriage returns from
                // Windows line endings, is not a cell.
                Event::Text(text) if Self::is_blank(&text) => {}
                Event::Eof => return Ok(()),
                _ => return Err(unsupported("something other than a row in sheetData")),
            }
        }
    }

    fn row(&mut self, start: &BytesStart<'_>, empty: bool) -> Result<(), ReadError> {
        let [r, ht, custom_height, s, custom_format, hidden] = self.attributes(
            start,
            [
                b"r",
                b"ht",
                b"customHeight",
                b"s",
                b"customFormat",
                b"hidden",
            ],
        )?;
        let mut row_index = match r {
            Some(r) => Some(r.parse::<i32>().map_err(unreadable)?),
            None => None,
        };
        if let Some(r) = row_index
            && !is_valid_row(r)
        {
            return Err(unreadable("a row index outside the sheet"));
        }
        let (has_height, height) = match ht {
            Some(ht) => (
                true,
                match ht.parse::<f64>() {
                    Ok(ht) if ht.is_finite() && ht >= 0.0 => ht.min(MAX_ROW_POINTS),
                    _ => DEFAULT_ROW_HEIGHT,
                },
            ),
            None => (false, DEFAULT_ROW_HEIGHT),
        };
        let custom_height = parse_bool_false(custom_height.as_deref());
        let style = style_index(s.as_deref());
        self.cells.highest_style = self.cells.highest_style.max(style);
        let custom_format = parse_bool_false(custom_format.as_deref());
        let hidden = parse_bool_false(hidden.as_deref());
        if let Some(r) = row_index
            && (custom_height || custom_format || style != 0 || has_height || hidden)
        {
            self.cells.rows.push(Row {
                r,
                height,
                has_height,
                s: style,
                custom_height,
                custom_format,
                hidden,
            });
        }
        let mut cells = std::mem::take(&mut self.row_buffer);
        cells.clear();
        if !empty {
            loop {
                match self.next()? {
                    Event::Start(start) if start.local_name().as_ref() == b"c" => {
                        self.cell(&start, false, &mut row_index, &mut cells)?;
                    }
                    Event::Empty(start) if start.local_name().as_ref() == b"c" => {
                        self.cell(&start, true, &mut row_index, &mut cells)?;
                    }
                    Event::End(_) => break,
                    _ => return Err(unsupported("something other than a cell in a row")),
                }
            }
        }
        let row_index = row_index.ok_or_else(|| unreadable("a row without a row index"))?;
        if self.cells.last_row >= row_index {
            return Err(unsupported("rows out of order"));
        }
        if self.cells.first_row == 0 {
            self.cells.first_row = row_index;
        }
        self.cells.last_row = row_index;
        self.cells.cell_count += cells.len() as u64;
        self.cells.data.insert_row(row_index, cells.drain(..));
        self.row_buffer = cells;
        Ok(())
    }

    fn cell(
        &mut self,
        start: &BytesStart<'_>,
        empty: bool,
        row_index: &mut Option<i32>,
        cells: &mut Vec<(i32, Cell)>,
    ) -> Result<(), ReadError> {
        let [r, s, t, vm, cm] = self.attributes(start, [b"r", b"s", b"t", b"vm", b"cm"])?;
        let cell_ref = r.ok_or_else(|| unreadable("a cell without a reference"))?;
        let (r_index, column_index) = cell_position(&cell_ref)
            .ok_or_else(|| unreadable(format!("invalid cell reference {cell_ref}")))?;
        if row_index.is_none() {
            *row_index = Some(r_index);
        }
        let stored_row = row_index.unwrap_or(r_index);
        if let Some((last, _)) = cells.last()
            && *last >= column_index
        {
            return Err(unsupported("cells out of order"));
        }
        let content = if empty {
            CellXml {
                values: 0,
                value: None,
                inline: None,
                formulas: 0,
                formula: None,
                has_data_table: false,
            }
        } else {
            self.cell_content()?
        };
        if content.formulas > 1 && content.has_data_table {
            return Err(unread_data_table());
        }
        let value = if content.values == 1 {
            Some(content.value.unwrap_or(Cow::Borrowed("")))
        } else {
            None
        };
        let cell_type = match t.as_deref() {
            Some(t) => t,
            None if value.is_none() => "empty",
            None => "n",
        };
        self.cells.refused_value |= excel_refuses(cell_type, value.as_deref());
        let style = style_index(s.as_deref());
        self.cells.highest_style = self.cells.highest_style.max(style);

        let mut formula_event = None;
        let mut array = CellArray::None;
        if content.formulas == 1
            && let Some(formula) = content.formula
        {
            let mut kind = formula.kind.as_deref().unwrap_or("normal");
            if kind == "normal" && formula.calculate_always && formula.text.is_none() {
                kind = "hint-volatile";
            }
            let has_text = formula.text.is_some();
            let text = formula.text.unwrap_or(Cow::Borrowed(""));
            match kind {
                "shared" => {
                    let si = formula
                        .si
                        .ok_or_else(|| unreadable("a shared formula without si"))?
                        .parse::<i32>()
                        .map_err(unreadable)?;
                    formula_event = Some(match formula.reference {
                        Some(_) => FormulaEvent::SharedAnchor {
                            si,
                            job: self.job(text, &cell_ref, false)?,
                        },
                        None => FormulaEvent::SharedChild { si },
                    });
                }
                "dataTable" => {
                    let attributes = formula.all_attributes.iter();
                    let attributes =
                        attributes.map(|(name, value)| (name.as_str(), value.as_str()));
                    let keeps_value =
                        keeps_data_table_value(cell_type, value.as_deref(), vm.as_deref());
                    let read = DataTable::read(attributes, r_index, column_index)
                        .filter(|_| keeps_value && cm.is_none() && !has_text)
                        .ok_or_else(unread_data_table)?;
                    let first = (r_index, column_index);
                    let overlaps = self.claim_array_cells(first, read.size, stored_row)?;
                    if overlaps {
                        return Err(unread_data_table());
                    }
                    self.data_tables.insert(first, read.size);
                    array = CellArray::DataTable(read.table, read.size);
                    formula_event = Some(FormulaEvent::Convert {
                        job: self.job(Cow::Owned(read.formula), &cell_ref, true)?,
                    });
                }
                "array" => {
                    let range = formula
                        .reference
                        .ok_or_else(|| unreadable("an array formula without a ref"))?;
                    let (row1, column1, row2, column2) = parse_range(&range)
                        .ok_or_else(|| unreadable(format!("invalid range {range}")))?;
                    if row1 != r_index || column1 != column_index {
                        return Err(unreadable("an array formula outside its anchor"));
                    }
                    if row2 < row1 || column2 < column1 {
                        return Err(unreadable("an array formula range runs backwards"));
                    }
                    let (width, height) = (column2 - column1 + 1, row2 - row1 + 1);
                    self.claim_array_cells((row1, column1), (width, height), stored_row)?;
                    array = if cm.as_deref() == Some("1") {
                        CellArray::Dynamic(width, height)
                    } else {
                        CellArray::Cse(width, height)
                    };
                    formula_event = Some(FormulaEvent::Convert {
                        job: self.job(text, &cell_ref, true)?,
                    });
                }
                "normal" => {
                    formula_event = Some(FormulaEvent::Convert {
                        job: self.job(text, &cell_ref, false)?,
                    });
                }
                "hint-volatile" => {}
                other => return Err(unreadable(format!("invalid formula type {other}"))),
            }
        }
        let anchor = if self.array_cells.is_empty() {
            None
        } else {
            self.array_cells.get(&(r_index, column_index)).copied()
        };
        if anchor.is_some_and(|first| self.data_tables.contains_key(&first))
            && (content.formulas > 0
                || !keeps_data_table_value(cell_type, value.as_deref(), vm.as_deref()))
        {
            return Err(unread_data_table());
        }
        let place = Slot {
            row: stored_row,
            column: column_index,
        };
        let cell = match formula_event {
            Some(event) => {
                let f = i32::try_from(self.cells.events.len()).map_err(unreadable)?;
                self.cells.events.push(event);
                self.cells.formula_cells.push(place);
                formula_cell(
                    f,
                    style,
                    array,
                    self.formula_value(
                        cell_type,
                        value.as_deref(),
                        vm.as_deref(),
                        &cell_ref,
                        content.inline,
                    ),
                )
            }
            None => self.value_cell(ValueCell {
                cell_type,
                value: value.as_deref(),
                metadata: vm.as_deref(),
                style,
                anchor,
                inline: content.inline,
                place,
            }),
        };
        self.cells.result_text_bytes += cell_text_bytes(&cell);
        cells.push((column_index, cell));
        Ok(())
    }

    // Marks the cells an array formula of `size` fills from `first` as part of it. Returns
    // whether another one filled any of them.
    fn claim_array_cells(
        &mut self,
        first: (i32, i32),
        size: (i32, i32),
        stored_row: i32,
    ) -> Result<bool, ReadError> {
        let (width, height) = size;
        let area = i64::from(width).saturating_mul(i64::from(height));
        if area > limits::MAX_FORMULA_AREA as i64 {
            return Err(unsupported("an array formula larger than the limit"));
        }
        if !self.array_cells_claimed.claim(area as u64) {
            return Err(ReadError::Unsafe(format!(
                "the array formulas of sheet {} claim more than {} cells",
                self.sheet_name,
                limits::MAX_ARRAY_CELLS_PER_SHEET
            )));
        }
        let mut overlaps = self.array_cells.contains_key(&first);
        for row in first.0..first.0 + height {
            for column in first.1..first.1 + width {
                if (row, column) != first {
                    overlaps |= self.array_cells.insert((row, column), first).is_some();
                }
            }
        }
        self.spill_end = self.spill_end.max(stored_row.saturating_add(height - 1));
        Ok(overlaps)
    }

    fn has_whole_data_tables(&self) -> bool {
        self.data_tables.iter().all(|(&(row, column), &size)| {
            has_whole_data_table(&self.cells.data, row, column, size)
        })
    }

    fn job(&mut self, text: Cow<'_, str>, cell_ref: &str, array: bool) -> Result<usize, ReadError> {
        // The preflight checker used to refuse hostile formulas before the rows were
        // read; with the rows streaming, each formula is checked as it arrives, with
        // the same refusal instead of a fallback.
        limits::check_formula_text(&text)
            .map_err(|too_big| ReadError::Unsafe(too_big.to_string()))?;
        let (row, column) = formula_context(cell_ref)?;
        let Some(key) = self.shapes.key(&text, row, column, array) else {
            return Ok(self.push_job(text, row, column, array, Sharing::PerCell));
        };
        let Some(&found) = self.cells.shapes.get(key) else {
            let key: Box<[u8]> = key.into();
            self.cells.job_bytes += key.len() as u64;
            let job = self.push_job(text, row, column, array, Sharing::Single);
            self.cells.shapes.insert(key, job);
            return Ok(job);
        };
        let representative = &mut self.cells.jobs[found];
        if representative.sharing == Sharing::Single {
            representative.sharing = self.shapes.sharing_of(representative);
        }
        match representative.sharing {
            Sharing::Shared => Ok(found),
            Sharing::Single | Sharing::PerCell => {
                Ok(self.push_job(text, row, column, array, Sharing::PerCell))
            }
        }
    }

    fn push_job(
        &mut self,
        text: Cow<'_, str>,
        row: i32,
        column: i32,
        array: bool,
        sharing: Sharing,
    ) -> usize {
        self.cells.job_bytes += text.len() as u64;
        self.cells.jobs.push(FormulaJob {
            text: text.into_owned(),
            row,
            column,
            array,
            sharing,
        });
        self.cells.jobs.len() - 1
    }

    fn intern(&mut self, text: String) -> i32 {
        self.cells.intern_with(&text, || Arc::from(text.as_str()))
    }

    fn string_cell(&mut self, text: String, s: i32, place: Slot) -> Cell {
        self.cells.string_cells.push(place);
        Cell::SharedString {
            si: self.intern(text),
            s,
        }
    }

    fn inline_cell(&mut self, inline: InlineText, s: i32, place: Slot) -> Cell {
        match inline.fonts {
            None => self.string_cell(inline.text, s, place),
            Some(fonts) => {
                self.cells.string_cells.push(place);
                let text = Arc::from(inline.text);
                Cell::SharedString {
                    si: self.cells.intern_with_fonts(text, fonts),
                    s,
                }
            }
        }
    }
}

// IronCalc reads a formula's own cell from "<sheet>!<cell>": the leading letters are the
// column and everything after them the row.
fn formula_context(cell_ref: &str) -> Result<(i32, i32), ReadError> {
    let split = cell_ref
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(cell_ref.len());
    let (column, row) = cell_ref.split_at(split);
    let row = row.parse::<i32>().map_err(unreadable)?;
    let column = column_to_number(column).map_err(unreadable)?;
    Ok((row, column))
}

// IronCalc's `parse_reference_a1`, without its allocations for the plain "B12" form.
// Both spellings are checked against the sheet limits, so no out-of-range row or
// column ever reaches the model.
pub(crate) fn cell_position(cell_ref: &str) -> Option<(i32, i32)> {
    let bytes = cell_ref.as_bytes();
    let letters = bytes.iter().take_while(|b| b.is_ascii_uppercase()).count();
    let digits = &bytes[letters..];
    if (1..=3).contains(&letters) && !digits.is_empty() && digits.iter().all(u8::is_ascii_digit) {
        let column = bytes[..letters]
            .iter()
            .fold(0i32, |n, b| n * 26 + i32::from(b - b'A' + 1));
        let row = cell_ref.get(letters..)?.parse::<i32>().ok()?;
        if is_valid_column_number(column) && is_valid_row(row) {
            return Some((row, column));
        }
        return None;
    }
    parse_reference_a1(cell_ref)
        .filter(|r| is_valid_row(r.row) && is_valid_column_number(r.column))
        .map(|r| (r.row, r.column))
}

pub(crate) fn parse_range(range: &str) -> Option<(i32, i32, i32, i32)> {
    let parts: Vec<&str> = range.split(':').collect();
    match parts.as_slice() {
        [single] => parse_reference_a1(single).map(|r| (r.row, r.column, r.row, r.column)),
        [left, right] => {
            let (left, right) = (parse_reference_a1(left)?, parse_reference_a1(right)?);
            Some((left.row, left.column, right.row, right.column))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(rows: &str) -> Result<SheetCells, ReadError> {
        scan_rows(rows, &[Vec::new()], crate::shapes::sheet1())
    }

    fn array_row(row: u32, reference: &str) -> String {
        format!(r#"<row r="{row}"><c r="A{row}"><f t="array" ref="{reference}">1</f></c></row>"#)
    }

    #[test]
    fn each_distinct_string_is_charged_once_beyond_its_text() {
        let rows = r#"<row r="1"><c r="A1" t="inlineStr"><is><t>ab</t></is></c><c r="B1" t="inlineStr"><is><t>ab</t></is></c><c r="C1" t="inlineStr"><is><t>cde</t></is></c></row>"#;
        let cells = scan(rows).unwrap();
        assert_eq!(cells.totals().bytes, 2 + 3 + 2 * BYTES_PER_UNIQUE_STRING);
    }

    #[test]
    fn the_text_each_formula_caches_is_charged_as_result_text() {
        let rows = r#"<row r="1"><c r="A1" t="str"><f>LOWER(D1)</f><v>abcd</v></c><c r="B1" t="inlineStr"><f>UPPER(D1)</f><is><t>efghij</t></is></c><c r="C1" t="e"><f>1/0</f><v>#DIV/0!</v></c><c r="D1" t="inlineStr"><is><t>shared</t></is></c><c r="E1"><f>1+1</f><v>2</v></c></row>"#;
        let cells = scan(rows).unwrap();
        // The error holds its origin, "Sheet1!C1", beside its message.
        assert_eq!(cells.totals().result_text, 4 + 6 + 9 + 7);
    }

    #[test]
    fn a_line_end_written_in_a_cell_is_one_line_feed_and_a_referenced_one_stays() {
        let texts = "a\r\nb\rc\nd&#13;&#10;e\r&#10;f_x000D_\n";
        let rows = format!(
            "<row r=\"1\"><c r=\"A1\" t=\"inlineStr\"><is><t>{texts}</t></is></c>\
             <c r=\"B1\" t=\"str\"><v>{texts}</v></c></row>"
        );
        let cells = scan(&rows).unwrap();
        let read = "a\nb\nc\nd\r\ne\n\nf";
        let strings: Vec<&str> = cells.strings.iter().map(|string| &*string.text).collect();
        assert_eq!(strings, [format!("{read}\r\n")]);
    }

    #[test]
    fn a_filled_formula_is_one_shape_and_distinct_ones_are_one_each() {
        let rows = |formula: &dyn Fn(u32) -> String| -> String {
            (1..=50)
                .map(|n| {
                    format!(
                        r#"<row r="{n}"><c r="B{n}"><f>{}</f></c></row>"#,
                        formula(n)
                    )
                })
                .collect()
        };
        let filled = scan(&rows(&|n| format!("A{n}*2"))).unwrap().totals();
        let distinct = scan(&rows(&|n| format!("A{n}*{n}"))).unwrap().totals();
        assert_eq!((filled.formulas, filled.shapes), (50, 1));
        assert_eq!((distinct.formulas, distinct.shapes), (50, 50));
        // Each distinct shape keeps its own text and key.
        assert!(distinct.bytes > 25 * filled.bytes);
    }

    #[test]
    fn many_array_formulas_together_are_refused() {
        let rows: String = (1..=5)
            .map(|n| array_row(n, &format!("A{n}:A{}", n + 900_000)))
            .collect();
        assert!(matches!(scan(&rows), Err(ReadError::Unsafe(_))));
    }

    #[test]
    fn an_array_range_running_backwards_is_left_to_ironcalc() {
        assert!(matches!(
            scan(&array_row(5, "A5:A1")),
            Err(ReadError::Unreadable(_))
        ));
    }

    #[test]
    fn a_few_array_formulas_are_read() {
        let rows: String = (1..=3)
            .map(|n| array_row(n, &format!("A{n}:B{n}")))
            .collect();
        assert!(scan(&rows).is_ok());
    }

    #[test]
    fn a_shared_formula_covering_a_whole_column_is_read() {
        let rows = r#"<row r="1"><c r="A1"><f t="shared" ref="A1:A1048576" si="0">B1*2</f><v>0</v></c></row>"#;
        assert!(scan(rows).is_ok());
    }

    #[test]
    fn blank_text_between_rows_is_ignored() {
        let rows = "<row r=\"1\"><c r=\"A1\"><v>1</v></c></row>\n  \r\n <row r=\"2\"><c r=\"A2\"><v>2</v></c></row>\r\n";
        let cells = scan(rows).unwrap();
        assert_eq!(cells.data.row_count(), 2);
    }

    #[test]
    fn row_indexes_outside_the_sheet_are_left_to_ironcalc() {
        for rows in [
            r#"<row r="0"><c r="A1"><v>1</v></c></row>"#,
            r#"<row r="1048577"><c r="A1"><v>1</v></c></row>"#,
            r#"<row r="2147483647"><c r="A1"><v>1</v></c></row>"#,
        ] {
            assert!(
                matches!(scan(rows), Err(ReadError::Unreadable(_))),
                "{rows}"
            );
        }
    }

    #[test]
    fn row_heights_outside_excels_range_are_bounded() {
        let rows: String = ["inf", "-inf", "NaN", "-5", "1e300", "409.5", "15"]
            .iter()
            .enumerate()
            .map(|(index, ht)| format!(r#"<row r="{}" ht="{ht}" customHeight="1"/>"#, index + 1))
            .collect();
        let cells = scan(&rows).unwrap();
        let heights: Vec<f64> = cells.rows.iter().map(|row| row.height).collect();
        assert_eq!(
            heights,
            [
                DEFAULT_ROW_HEIGHT,
                DEFAULT_ROW_HEIGHT,
                DEFAULT_ROW_HEIGHT,
                DEFAULT_ROW_HEIGHT,
                MAX_ROW_POINTS,
                MAX_ROW_POINTS,
                15.0
            ]
        );
    }

    #[test]
    fn a_zero_height_hidden_row_stays_hidden() {
        let cells = scan(r#"<row r="1" ht="0" hidden="1"/>"#).unwrap();
        assert_eq!(cells.rows.len(), 1);
        assert_eq!(cells.rows[0].height, 0.0);
        assert!(cells.rows[0].hidden);
    }

    #[test]
    fn attributes_run_together_are_left_to_ironcalc_as_roxmltree_refuses_them() {
        for (rows, separated) in [
            (r#"<row r="1048576"aspans="1:1"/>"#, false),
            (r#"<row r="1"><c r="A1"t="s"><v>0</v></c></row>"#, false),
            (
                r#"<row r="1"><c r="A1" s='1't="n"><v>0</v></c></row>"#,
                false,
            ),
            (
                r#"<row r="1"><c r="A1"><f t="shared"ref="A1" si="0">1</f></c></row>"#,
                false,
            ),
            (
                r#"<row r="1"><c r="A1"><v x="1"y="2">1</v></c></row>"#,
                false,
            ),
            ("<row r=\"1\"\tx='a=\"1\"b'\r\n spans = \"1:1\" />", true),
            (r#"<row r="1"><c r="A1" t="n"><v>0</v></c></row>"#, true),
        ] {
            let document = format!("<sheetData>{rows}</sheetData>");
            assert_eq!(
                roxmltree::Document::parse(&document).is_ok(),
                separated,
                "{rows}"
            );
            let scanned = scan(rows);
            if separated {
                assert!(scanned.is_ok(), "{rows}");
            } else {
                assert!(matches!(scanned, Err(ReadError::Unreadable(_))), "{rows}");
            }
        }
    }

    #[test]
    fn cell_references_outside_the_sheet_are_left_to_ironcalc() {
        for rows in [
            r#"<row r="1"><c r="A1048577"><v>1</v></c></row>"#,
            r#"<row r="1"><c r="XFE1"><v>1</v></c></row>"#,
            r#"<row r="1"><c r="A1"><f t="array" ref="A1:B1048577">1</f></c></row>"#,
        ] {
            assert!(
                matches!(scan(rows), Err(ReadError::Unreadable(_))),
                "{rows}"
            );
        }
    }

    fn inline_item(content: &str) -> SheetText {
        let rows = format!(r#"<row r="1"><c r="A1" t="inlineStr"><is>{content}</is></c></row>"#);
        let prefixes = [Vec::new(), b"x".to_vec()];
        let cells = scan_rows(&rows, &prefixes, crate::shapes::sheet1()).unwrap();
        cells.strings[0].clone()
    }

    #[test]
    fn the_fonts_inside_a_text_are_kept_as_a_shared_string_writes_them() {
        let kept = [
            (
                r#"<r><t>a </t></r><r><rPr><b val="1" /><rFont val="A:B"></rFont></rPr><t>b&amp;_x0041_</t></r><phoneticPr fontId="1"/>"#,
                "a b&A",
                r#"<r><t xml:space="preserve">a </t></r><r><rPr><b val="1"/><rFont val="A:B"></rFont></rPr><t>b&amp;A</t></r>"#,
            ),
            (
                r#"<r><rPr/><t/></r><r><rPr><i/></rPr><t>c</t></r>"#,
                "c",
                r#"<r><t></t></r><r><rPr><i/></rPr><t>c</t></r>"#,
            ),
        ];
        for (content, text, runs) in kept {
            let read = inline_item(content);
            assert_eq!(&*read.text, text);
            assert_eq!(read.fonts.unwrap().runs, Some(Arc::from(runs)));
        }
    }

    // The text is saved without them: a part with such an item may not open again.
    #[test]
    fn fonts_of_another_shape_than_excels_are_not_kept() {
        for content in [
            "<si><r><rPr><b/></rPr><t>a</t></r></si>",
            "<r><rPr><si/></rPr><t>a</t></r>",
            "<r><rPr><x:b/></rPr><t>a</t></r>",
            r#"<r><rPr><b x:val="1"/></rPr><t>a</t></r>"#,
            "<r><rPr><rFont val=\"\u{1}\"/></rPr><t>a</t></r>",
            "<r><t>a</t><rPr><b/></rPr></r>",
            "<r><rPr><b/></rPr></r><r><t>a</t></r>",
            "<t>a</t><r><rPr><b/></rPr><t></t></r>",
        ] {
            let read = inline_item(content);
            assert_eq!(&*read.text, "a", "{content}");
            assert_eq!(read.fonts.unwrap().runs, None, "{content}");
        }
        assert_eq!(inline_item("<r><t>a</t></r>").fonts, None);
    }

    #[test]
    fn the_fonts_of_a_prefixed_text_are_kept_without_the_prefix() {
        let rows = r#"<x:row r="1"><x:c r="A1" t="inlineStr"><x:is><x:r><x:rPr><x:b/></x:rPr><x:t>a</x:t></x:r></x:is></x:c></x:row>"#;
        let cells = scan_rows(rows, &[b"x".to_vec()], crate::shapes::sheet1()).unwrap();
        let runs = cells.strings[0].fonts.clone().unwrap().runs;
        let kept = "<r><rPr><b/></rPr><t>a</t></r>";
        assert_eq!(runs, Some(Arc::from(kept)));
    }

    #[test]
    fn only_texts_with_the_same_fonts_share_a_number() {
        let cell = |place: &str, font: &str| {
            format!(r#"<c r="{place}" t="inlineStr"><is><r>{font}<t>ab</t></r></is></c>"#)
        };
        let bold = "<rPr><b/></rPr>";
        let rows = [
            cell("A1", bold),
            cell("B1", ""),
            cell("C1", bold),
            cell("D1", "<rPr><i/></rPr>"),
            cell("E1", ""),
        ];
        let rows = format!(r#"<row r="1">{}</row>"#, rows.concat());
        let cells = scan_rows(&rows, &[Vec::new()], crate::shapes::sheet1()).unwrap();
        let numbers: Vec<i32> = (1..=5)
            .map(|column| match cells.data.get(1, column) {
                Some(Cell::SharedString { si, .. }) => *si,
                other => panic!("{other:?} is not a string"),
            })
            .collect();
        assert_eq!(numbers, [0, 1, 0, 2, 1]);
    }
}

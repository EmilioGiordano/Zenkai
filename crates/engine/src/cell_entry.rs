// What a cell held, kept so that it can be written back later with the same value, type and
// number format, where its input alone would come back as a text or another date.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use ironcalc::base::types::{ArrayKind, CachedValue, Cell, FormulaValue, SpillValue};
use zenkai_types::{CellPos, Range, SheetId};

use crate::error::EngineError;
use crate::model::position;
use crate::rectangles::covering_rectangles;
use crate::text_convert::TargetFormat;
use crate::typed_entry::exact_input;
use crate::workbook::{Engine, Workbook, area, col_i32, rejected, row_i32};

const GENERAL: &str = "general";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CellEntry {
    content: EntryContent,
    // The format the content is written under: General over a number or a formula with the format
    // of texts, which written there would be a text.
    written_under: EntryFormat,
    shown_under: EntryFormat,
}

#[derive(Clone, Debug, PartialEq)]
enum EntryContent {
    Input(String),
    // The formula of another cell spills here, so there is nothing to write back.
    Spilled(Spill),
    // The first cell of a formula entered with Ctrl+Shift+Enter, with its columns and rows.
    Array { formula: String, size: (i32, i32) },
    // Another cell of the array formula that starts there.
    ArrayPart(CellPos),
    Stored(Box<StoredFormula>),
    // Another cell of the array with stored values that starts there.
    StoredPart { start: CellPos, value: SpillValue },
}

// A formula that is never evaluated, as it calls a function that is not known or reads another
// workbook, with the value its file has for it. Entered again it would lose that value.
#[derive(Clone, Debug, PartialEq)]
struct StoredFormula {
    formula: String,
    value: CachedValue,
    // Its columns and rows, when it is the first cell of an array.
    array: Option<(ArrayKind, (i32, i32))>,
}

// The value of a circular reference is stored too, but only until what it reads changes.
fn stored_value(cell: &Cell) -> Option<&CachedValue> {
    match cell.formula_value()? {
        FormulaValue::Cached(value) => Some(value),
        _ => None,
    }
}

fn stored_text_bytes(value: &CachedValue) -> usize {
    match value {
        CachedValue::Text(text) => text.len(),
        CachedValue::Error(error) => {
            let stored = error.stored.as_ref().map_or(0, |stored| stored.text.len());
            error.o.len() + error.m.len() + stored
        }
        CachedValue::Number(_) | CachedValue::Boolean(_) => 0,
    }
}

// Where the formula that spills over a cell is, and its text, which the cells of one read share.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Spill {
    anchor: CellPos,
    formula: Arc<str>,
}

type SpillFormulas = HashMap<CellPos, Arc<str>>;

impl Default for EntryContent {
    fn default() -> EntryContent {
        EntryContent::Input(String::new())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum EntryFormat {
    #[default]
    General,
    Code(String),
}

impl EntryFormat {
    fn of(code: String) -> EntryFormat {
        if code == GENERAL {
            EntryFormat::General
        } else {
            EntryFormat::Code(code)
        }
    }

    fn code(&self) -> &str {
        match self {
            EntryFormat::General => GENERAL,
            EntryFormat::Code(code) => code,
        }
    }

    fn bytes(&self) -> usize {
        match self {
            EntryFormat::General => 0,
            EntryFormat::Code(code) => code.len(),
        }
    }
}

impl CellEntry {
    // The bytes of its number formats and stored values, which a file can make long.
    pub fn bytes_besides_input(&self) -> usize {
        let stored = match &self.content {
            EntryContent::Stored(stored) => stored_text_bytes(&stored.value),
            EntryContent::StoredPart {
                value: SpillValue::Text(text),
                ..
            } => text.len(),
            _ => 0,
        };
        self.written_under.bytes() + self.shown_under.bytes() + stored
    }

    pub fn has_format_of(&self, other: &CellEntry) -> bool {
        self.shown_under == other.shown_under
    }

    pub fn with_format_of(self, other: &CellEntry) -> CellEntry {
        CellEntry {
            shown_under: other.shown_under.clone(),
            ..self
        }
    }

    pub fn formula(&self) -> Option<&str> {
        match &self.content {
            // Under the format of texts it would be entered as a text.
            EntryContent::Input(input) if self.written_under.code() != "@" => Some(input.as_str()),
            EntryContent::Array { formula, .. } => Some(formula.as_str()),
            EntryContent::Stored(stored) => Some(stored.formula.as_str()),
            _ => None,
        }
        .filter(|text| text.starts_with('='))
    }

    pub(crate) fn with_formula(self, formula: String) -> CellEntry {
        let content = match self.content {
            EntryContent::Array { size, .. } => EntryContent::Array { formula, size },
            EntryContent::Stored(stored) => {
                EntryContent::Stored(Box::new(StoredFormula { formula, ..*stored }))
            }
            _ => EntryContent::Input(formula),
        };
        CellEntry { content, ..self }
    }

    // The cell with the formula that spills over it, and that formula.
    pub fn spill(&self) -> Option<(CellPos, &Arc<str>)> {
        match &self.content {
            EntryContent::Spilled(spill) => Some((spill.anchor, &spill.formula)),
            _ => None,
        }
    }

    pub(crate) fn with_spill(self, anchor: CellPos, formula: Arc<str>) -> CellEntry {
        CellEntry {
            content: EntryContent::Spilled(Spill { anchor, formula }),
            ..self
        }
    }

    // A cell under a spill holds nothing of its own, so another formula there is no change.
    pub fn has_content_of(&self, other: &CellEntry) -> bool {
        let both_spilled = self.spill().is_some() && other.spill().is_some();
        both_spilled || self.content == other.content
    }

    // Whether only a write in the cell itself can make it hold something else than this, left by a
    // write over `before`. A spill may cover a cell, or leave it, for a write elsewhere.
    pub fn waits_for_a_write(&self, before: &CellEntry) -> bool {
        let has_own = match &self.content {
            EntryContent::Input(input) => !input.is_empty(),
            EntryContent::Array { .. } | EntryContent::Stored(_) => true,
            EntryContent::Spilled(_)
            | EntryContent::ArrayPart(_)
            | EntryContent::StoredPart { .. } => false,
        };
        // Else a format, which no log of what was written tells of, is what it left.
        has_own && !self.has_content_of(before)
    }

    pub fn is_unchanged_from(&self, before: &CellEntry) -> bool {
        self.has_content_of(before)
            && self.written_under == before.written_under
            && self.shown_under == before.shown_under
    }

    // The first cell of the array formula that the entry, read at `pos`, shares with other cells.
    // Those can only be written back together.
    pub fn shared_array(&self, pos: CellPos) -> Option<CellPos> {
        match self.array_size() {
            Some(size) if size != (1, 1) => Some(pos),
            Some(_) => None,
            None => self.content.array_start(),
        }
    }

    // How many cells the array formula has, for the first of them.
    pub fn array_cells(&self) -> Option<usize> {
        let (width, height) = self.array_size()?;
        usize::try_from(i64::from(width) * i64::from(height)).ok()
    }

    fn array_size(&self) -> Option<(i32, i32)> {
        match &self.content {
            EntryContent::Array { size, .. } => Some(*size),
            EntryContent::Stored(stored) => stored.array.as_ref().map(|(_, size)| *size),
            _ => None,
        }
    }

    // An empty string for what no input enters, and for a cell that the first one of a spill or
    // of an array formula gives.
    fn input(&self) -> &str {
        match &self.content {
            EntryContent::Input(input) => input,
            EntryContent::Spilled(_)
            | EntryContent::Array { .. }
            | EntryContent::ArrayPart(_)
            | EntryContent::Stored(_)
            | EntryContent::StoredPart { .. } => "",
        }
    }
}

impl EntryContent {
    // The first cell of the array formula, for the others.
    fn array_start(&self) -> Option<CellPos> {
        match self {
            EntryContent::ArrayPart(start) | EntryContent::StoredPart { start, .. } => Some(*start),
            _ => None,
        }
    }

    fn is_stored(&self) -> bool {
        matches!(
            self,
            EntryContent::Stored(_) | EntryContent::StoredPart { .. }
        )
    }

    // The formula and the cell to write as they are, for one that no input enters. The formula of
    // the cell is set when it is written.
    fn kept_cell(&self, style: i32) -> Option<(Option<String>, Cell)> {
        match self {
            EntryContent::Stored(stored) => {
                let value = FormulaValue::Cached(Box::new(stored.value.clone()));
                let cell = match &stored.array {
                    Some((kind, size)) => {
                        Cell::new_array_formula(0, style, *size, kind.clone(), value)
                    }
                    None => Cell::CellFormula {
                        f: 0,
                        s: style,
                        v: value,
                    },
                };
                Some((Some(stored.formula.clone()), cell))
            }
            EntryContent::StoredPart { start, value } => {
                let start = (row_i32(start.row), col_i32(start.col));
                Some((None, Cell::new_spill_cell(style, start, value.clone())))
            }
            _ => None,
        }
    }
}

impl From<&str> for CellEntry {
    fn from(input: &str) -> CellEntry {
        CellEntry {
            content: EntryContent::Input(input.to_string()),
            ..CellEntry::default()
        }
    }
}

impl Workbook {
    pub fn cell_entry(&self, sheet: SheetId, pos: CellPos) -> CellEntry {
        self.read_entry(sheet, pos, &mut SpillFormulas::new())
    }

    // Whether the cell shows a value that a formula elsewhere spills over it.
    pub fn is_spilled_over(&self, sheet: SheetId, pos: CellPos) -> bool {
        self.cell_entry(sheet, pos).spill().is_some()
    }

    // Whether the cell is in an array formula over several cells, which only changes whole.
    pub(crate) fn is_part_of_array(&self, sheet: SheetId, pos: CellPos) -> bool {
        match self.entry_content(sheet, pos, &mut SpillFormulas::new()) {
            EntryContent::Array { size, .. } => size != (1, 1),
            EntryContent::Stored(stored) => stored
                .array
                .is_some_and(|(kind, size)| kind != ArrayKind::Dynamic && size != (1, 1)),
            EntryContent::ArrayPart(_) | EntryContent::StoredPart { .. } => true,
            EntryContent::Input(_) | EntryContent::Spilled(_) => false,
        }
    }

    // The entry of each cell, reading once the formula that spills over many.
    pub fn cell_entries(
        &self,
        sheet: SheetId,
        cells: impl IntoIterator<Item = CellPos>,
    ) -> Vec<CellEntry> {
        let mut spills = SpillFormulas::new();
        cells
            .into_iter()
            .map(|pos| self.read_entry(sheet, pos, &mut spills))
            .collect()
    }

    fn read_entry(&self, sheet: SheetId, pos: CellPos, spills: &mut SpillFormulas) -> CellEntry {
        let holds_text = matches!(
            self.stored_cell(sheet, pos),
            None | Some(Cell::EmptyCell { .. } | Cell::SharedString { .. })
        );
        let code = self.number_format(sheet, pos);
        let written_under = if !holds_text && TargetFormat::of_code(&code) == TargetFormat::Text {
            EntryFormat::General
        } else {
            EntryFormat::of(code.clone())
        };
        CellEntry {
            content: self.entry_content(sheet, pos, spills),
            written_under,
            shown_under: EntryFormat::of(code),
        }
    }

    // Whether the cell has the value, text or formula that a write over `before` left, under any
    // format unless the format is all it changed; a cell under a spill, that the same formula
    // spills there. Where the write left a spill that is gone since, the cell is still as written.
    pub fn still_holds(
        &self,
        sheet: SheetId,
        pos: CellPos,
        written: &CellEntry,
        before: &CellEntry,
    ) -> bool {
        if written.has_content_of(before) {
            return self.cell_entry(sheet, pos) == *written;
        }
        let content = self.entry_content(sheet, pos, &mut SpillFormulas::new());
        let spill_gone = || {
            matches!(written.content, EntryContent::Spilled(_))
                && content == EntryContent::default()
                && content != before.content
        };
        content == written.content || spill_gone()
    }

    // Writes back what `cell_entry` read, as one undo step. An array formula is written whole or
    // refused, and a refused write changes nothing.
    pub fn restore_entries(
        &mut self,
        sheet: SheetId,
        origin: CellPos,
        rows: &[Vec<CellEntry>],
    ) -> Result<(), EngineError> {
        let arrays = whole_arrays(origin, rows)?;
        let width = rows.iter().map(Vec::len).max().unwrap_or(0);
        let end = CellPos::new(
            origin.row.offset(rows.len() as i64 - 1),
            origin.col.offset(width as i64 - 1),
        );
        let block = Range::new(origin, end);
        let inputs: Vec<Vec<String>> = rows
            .iter()
            .map(|row| row.iter().map(|entry| entry.input().to_string()).collect())
            .collect();
        self.as_one_undo_step_or_nothing(|book| {
            book.give_formats(sheet, origin, rows, |entry| entry.written_under.code())?;
            book.set_inputs(sheet, origin, &inputs)?;
            book.enter_arrays(sheet, block, &arrays)?;
            book.write_stored(sheet, origin, block, rows)?;
            // Entering a formula can give the cell the format of what it reads.
            book.give_formats(sheet, origin, rows, |entry| entry.shown_under.code())
        })
    }

    fn stored_cell(&self, sheet: SheetId, pos: CellPos) -> Option<&Cell> {
        self.model
            .get_model()
            .workbook
            .worksheet(sheet.0)
            .ok()?
            .cell(row_i32(pos.row), col_i32(pos.col))
    }

    // Whether `text` is the formula of a data table of one cell. Excel takes a value over the
    // table, but its formula is not one that can be typed.
    pub(crate) fn is_data_table_formula(&self, sheet: SheetId, pos: CellPos, text: &str) -> bool {
        self.stored_cell(sheet, pos)
            .is_some_and(|cell| cell.data_table().is_some())
            && self.same_input(sheet, pos) == text
    }

    // The input that enters the same text, value or formula in the cell itself.
    fn same_input(&self, sheet: SheetId, pos: CellPos) -> String {
        let (row, col) = (row_i32(pos.row), col_i32(pos.col));
        self.model
            .get_model()
            .extend_to(sheet.0, row, col, row, col)
            .unwrap_or_default()
    }

    fn entry_content(
        &self,
        sheet: SheetId,
        pos: CellPos,
        spills: &mut SpillFormulas,
    ) -> EntryContent {
        let cell = self.stored_cell(sheet, pos);
        if let Some(value) = cell.and_then(stored_value) {
            return EntryContent::Stored(Box::new(StoredFormula {
                formula: self.same_input(sheet, pos),
                value: value.clone(),
                array: match cell {
                    Some(Cell::ArrayFormula(array)) => Some((array.kind.clone(), array.r)),
                    _ => None,
                },
            }));
        }
        match cell {
            Some(Cell::NumberCell { v, .. }) => EntryContent::Input(exact_input(*v)),
            Some(Cell::ArrayFormula(array)) if array.kind == ArrayKind::Cse => {
                EntryContent::Array {
                    formula: self.same_input(sheet, pos),
                    size: array.r,
                }
            }
            Some(Cell::SpillCell(spill)) => {
                let start = position(spill.a.0, spill.a.1);
                match self.stored_cell(sheet, start) {
                    Some(first) if stored_value(first).is_some() => EntryContent::StoredPart {
                        start,
                        value: spill.v.clone(),
                    },
                    Some(Cell::ArrayFormula(array)) if array.kind == ArrayKind::Cse => {
                        EntryContent::ArrayPart(start)
                    }
                    _ => EntryContent::Spilled(Spill {
                        anchor: start,
                        formula: spills
                            .entry(start)
                            .or_insert_with(|| self.same_input(sheet, start).into())
                            .clone(),
                    }),
                }
            }
            _ => EntryContent::Input(self.same_input(sheet, pos)),
        }
    }

    // Evaluates once however many arrays there are; `block` holds all of them.
    fn enter_arrays(
        &mut self,
        sheet: SheetId,
        block: Range,
        arrays: &[(Range, &str)],
    ) -> Result<(), EngineError> {
        if arrays.is_empty() {
            return Ok(());
        }
        self.model
            .write_within(sheet, block, |model| {
                let was_paused = model.is_evaluation_paused();
                model.pause_evaluation();
                let entered = arrays.iter().try_for_each(|(range, formula)| {
                    let area = area(sheet, *range);
                    model.set_user_array_formula(
                        area.sheet,
                        area.row,
                        area.column,
                        area.width,
                        area.height,
                        formula,
                    )
                });
                if !was_paused {
                    model.resume_evaluation();
                    model.evaluate();
                }
                entered
            })
            .map_err(rejected)
    }

    // Writes the cells that no input enters, all of them before anything is evaluated.
    fn write_stored(
        &mut self,
        sheet: SheetId,
        origin: CellPos,
        block: Range,
        rows: &[Vec<CellEntry>],
    ) -> Result<(), EngineError> {
        let mut cells = Vec::new();
        for (down, row) in (0..).zip(rows) {
            for (across, entry) in (0..).zip(row) {
                if !entry.content.is_stored() {
                    continue;
                }
                let pos = CellPos::new(origin.row.offset(down), origin.col.offset(across));
                let (row, col) = (row_i32(pos.row), col_i32(pos.col));
                let style = self
                    .model
                    .get_model()
                    .get_cell_style_index(sheet.0, row, col);
                let stored = entry.content.kept_cell(style.map_err(rejected)?);
                cells.extend(stored.map(|(formula, cell)| (row, col, formula, cell)));
            }
        }
        if cells.is_empty() {
            return Ok(());
        }
        self.model
            .write_within(sheet, block, |model| model.set_kept_cells(sheet.0, cells))
            .map_err(rejected)
    }

    fn give_formats(
        &mut self,
        sheet: SheetId,
        origin: CellPos,
        rows: &[Vec<CellEntry>],
        format_of: impl Fn(&CellEntry) -> &str,
    ) -> Result<(), EngineError> {
        let mut cells_of: BTreeMap<&str, Vec<CellPos>> = BTreeMap::new();
        for (down, row) in (0..).zip(rows) {
            for (across, entry) in (0..).zip(row) {
                let pos = CellPos::new(origin.row.offset(down), origin.col.offset(across));
                let code = format_of(entry);
                if self.number_format(sheet, pos) != code {
                    cells_of.entry(code).or_default().push(pos);
                }
            }
        }
        let formats: Vec<(Range, String)> = cells_of
            .into_iter()
            .flat_map(|(code, cells)| {
                covering_rectangles(cells)
                    .into_iter()
                    .map(move |range| (range, code.to_string()))
            })
            .collect();
        self.write_number_formats(sheet, &formats)
    }

    fn number_format(&self, sheet: SheetId, pos: CellPos) -> String {
        self.model
            .get_model()
            .get_style_for_cell(sheet.0, row_i32(pos.row), col_i32(pos.col))
            .map_or_else(|_| GENERAL.to_string(), |style| style.num_fmt)
    }
}

// The range and formula of each array formula of a block that has to be entered, refused when the
// block has only a part of one, or of one with stored values.
fn whole_arrays(
    origin: CellPos,
    rows: &[Vec<CellEntry>],
) -> Result<Vec<(Range, &str)>, EngineError> {
    let content_at = |pos: CellPos| {
        let down = pos.row.get().checked_sub(origin.row.get())?;
        let across = pos.col.get().checked_sub(origin.col.get())?;
        let entry = rows.get(down as usize)?.get(usize::from(across))?;
        Some(&entry.content)
    };
    let mut arrays = Vec::new();
    let (mut parts, mut parts_of_arrays) = (0_u64, 0_u64);
    for (down, row) in (0..).zip(rows) {
        for (across, entry) in (0..).zip(row) {
            if entry.content.array_start().is_some() {
                parts += 1;
            }
            let Some((width, height)) = entry.array_size() else {
                continue;
            };
            let start = CellPos::new(origin.row.offset(down), origin.col.offset(across));
            let end = CellPos::new(
                start.row.offset(i64::from(height) - 1),
                start.col.offset(i64::from(width) - 1),
            );
            let range = Range::new(start, end);
            let is_part = |pos| content_at(pos).and_then(EntryContent::array_start) == Some(start);
            if !range.positions().all(|pos| pos == start || is_part(pos)) {
                return Err(EngineError::PartOfArray);
            }
            parts_of_arrays += range.cell_count() - 1;
            if let EntryContent::Array { formula, .. } = &entry.content {
                arrays.push((range, formula.as_str()));
            }
        }
    }
    if parts != parts_of_arrays {
        return Err(EngineError::PartOfArray);
    }
    Ok(arrays)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::collections::HashSet;
    use std::io::{Cursor, Read};

    use ironcalc::base::UserModel;
    use ironcalc::base::types::ArrayKind;
    use zenkai_types::Language;

    use super::*;
    use crate::edit_profile::RecalcMode;
    use crate::workbook::LANGUAGE;
    use crate::yearless_date::YearlessDates;

    const SHEET: SheetId = SheetId(0);

    fn at(a1: &str) -> CellPos {
        CellPos::parse_a1(a1).unwrap()
    }

    // `=B1:B3*2` entered with Ctrl+Shift+Enter over A1:A3, and over D1 alone.
    fn arrays() -> Workbook {
        let mut book = Workbook::new_empty().unwrap();
        let rows = ["1", "2", "3"].map(|text| vec![text.to_string()]);
        book.set_inputs(SHEET, at("B1"), &rows).unwrap();
        for (column, height) in [(1, 3), (4, 1)] {
            book.model
                .set_user_array_formula(0, 1, column, 1, height, "=B1:B3*2")
                .unwrap();
        }
        assert_eq!(shown(&book, "A1:A3"), ["2", "4", "6"]);
        book
    }

    fn shown(book: &Workbook, range: &str) -> Vec<String> {
        Range::parse_a1(range)
            .unwrap()
            .positions()
            .map(|pos| book.cell(SHEET, pos).text)
            .collect()
    }

    fn column<const N: usize>(book: &Workbook, cells: [&str; N]) -> Vec<Vec<CellEntry>> {
        cells
            .map(|a1| vec![book.cell_entry(SHEET, at(a1))])
            .to_vec()
    }

    fn array_at(book: &Workbook, a1: &str) -> Option<(ArrayKind, (i32, i32))> {
        let pos = at(a1);
        let model = book.model.get_model();
        match model
            .workbook
            .worksheet(0)
            .unwrap()
            .cell(row_i32(pos.row), col_i32(pos.col))
        {
            Some(Cell::ArrayFormula(array)) => Some((array.kind.clone(), array.r)),
            _ => None,
        }
    }

    #[test]
    fn an_array_formula_written_over_comes_back_whole() {
        for over in ["x", "4", "", "=1+1"] {
            let mut book = arrays();
            let kept = column(&book, ["A1", "A2", "A3"]);
            let rows = vec![vec![over.to_string()]; 3];
            book.set_inputs(SHEET, at("A1"), &rows).unwrap();
            let written = shown(&book, "A1:A3");
            assert_eq!(array_at(&book, "A1"), None);
            book.restore_entries(SHEET, at("A1"), &kept).unwrap();
            assert_eq!(array_at(&book, "A1"), Some((ArrayKind::Cse, (1, 3))));
            assert_eq!(shown(&book, "A1:A3"), ["2", "4", "6"], "{over}");
            book.undo().unwrap();
            assert_eq!(shown(&book, "A1:A3"), written, "{over}");
            assert_eq!(array_at(&book, "A1"), None);
            book.redo().unwrap();
            assert_eq!(array_at(&book, "A1"), Some((ArrayKind::Cse, (1, 3))));
            assert_eq!(shown(&book, "A1:A3"), ["2", "4", "6"], "{over}");
            assert!(book.set_input(SHEET, at("A2"), "9").is_err());
        }
    }

    // The value the file holds, as opening it would calculate A1 again.
    #[test]
    fn a_formula_above_an_array_that_comes_back_is_right_and_saved_so() {
        let saved_as = |book: &Workbook, value: &str| {
            let package = Cursor::new(book.to_xlsx().unwrap());
            let mut sheet = String::new();
            zip::ZipArchive::new(package)
                .unwrap()
                .by_name("xl/worksheets/sheet1.xml")
                .unwrap()
                .read_to_string(&mut sheet)
                .unwrap();
            sheet.contains(&format!(r#"<c r="A1"><f>A3*2</f><v>{value}</v></c>"#))
        };
        let mut book = Workbook::new_empty().unwrap();
        book.model
            .set_user_array_formula(0, 2, 1, 1, 2, "={5;7}")
            .unwrap();
        book.set_input(SHEET, at("A1"), "=A3*2").unwrap();
        let kept = column(&book, ["A2", "A3"]);
        let over = vec![vec!["1".to_string()]; 2];
        book.set_inputs(SHEET, at("A2"), &over).unwrap();
        assert_eq!(shown(&book, "A1:A3"), ["2", "1", "1"]);

        book.restore_entries(SHEET, at("A2"), &kept).unwrap();
        assert_eq!(shown(&book, "A1:A3"), ["14", "5", "7"]);
        assert!(saved_as(&book, "14"));
        book.undo().unwrap();
        assert_eq!(shown(&book, "A1:A3"), ["2", "1", "1"]);
        assert!(saved_as(&book, "2"));
        book.redo().unwrap();
        assert_eq!(shown(&book, "A1:A3"), ["14", "5", "7"]);
        assert!(saved_as(&book, "14"));
    }

    #[test]
    fn an_array_formula_in_one_cell_comes_back_as_one() {
        let mut book = arrays();
        let kept = vec![vec![book.cell_entry(SHEET, at("D1"))]];
        book.set_input(SHEET, at("D1"), "x").unwrap();
        book.restore_entries(SHEET, at("D1"), &kept).unwrap();
        assert_eq!(array_at(&book, "D1"), Some((ArrayKind::Cse, (1, 1))));
        assert_eq!(shown(&book, "D1:D2"), ["2", ""]);
    }

    #[test]
    fn a_part_of_an_array_formula_is_refused_and_changes_nothing() {
        let mut book = arrays();
        let kept = column(&book, ["A1", "A2", "A3"]);
        let rows = vec![vec!["10%".to_string()]; 3];
        book.clear_all(SHEET, Range::parse_a1("A1:A3").unwrap())
            .unwrap();
        book.set_inputs(SHEET, at("A1"), &rows).unwrap();
        let depth = book.undo_depth();
        for (origin, part) in [("A1", &kept[..2]), ("A2", &kept[1..])] {
            assert!(book.restore_entries(SHEET, at(origin), part).is_err());
            assert_eq!(shown(&book, "A1:A3"), ["10%", "10%", "10%"], "{origin}");
            assert_eq!(book.undo_depth(), depth);
        }
    }

    #[test]
    fn a_date_refused_by_an_array_leaves_the_format_alone() {
        let dates = YearlessDates {
            language: Language::English,
            this_year: 2026,
        };
        let format = |book: &Workbook, a1: &str| book.cell(SHEET, at(a1)).style.num_fmt.clone();
        let mut book = arrays();
        let steps = book.model.undo_depth();
        assert!(book.enter_typed(SHEET, at("A2"), "3/5", dates).is_err());
        let area = Range::parse_a1("A3:A4").unwrap();
        assert!(
            book.fill_typed(SHEET, at("A3"), "3/5", area, dates)
                .is_err()
        );
        for a1 in ["A2", "A3", "A4"] {
            assert_eq!(format(&book, a1), "general", "{a1}");
        }
        assert_eq!(book.model.undo_depth(), steps);
        book.enter_typed(SHEET, at("A4"), "3/5", dates).unwrap();
        assert_ne!(format(&book, "A4"), "general");
    }

    #[test]
    fn a_typed_text_is_said_to_be_refused_exactly_when_it_is() {
        let dates = YearlessDates {
            language: Language::English,
            this_year: 2026,
        };
        let too_long = format!("=1{}", "+1".repeat(5_000));
        for text in ["7", "=B1", too_long.as_str()] {
            // A2 is inside an array, D1 is an array of one cell, F2 is under a spill.
            for a1 in ["A1", "A2", "A4", "B1", "D1", "F1", "F2", "G1"] {
                let mut book = arrays();
                book.set_input(SHEET, at("F1"), "=SEQUENCE(3)").unwrap();
                let refusal = book.typed_refusal(SHEET, at(a1), text);
                let written = book.enter_typed(SHEET, at(a1), text, dates);
                assert_eq!(
                    refusal.map(|error| error.to_string()),
                    written.err().map(|error| error.to_string()),
                    "{a1}: {} characters",
                    text.len()
                );
            }
        }
    }

    #[test]
    fn a_fill_is_said_to_be_refused_exactly_when_it_is() {
        let dates = YearlessDates {
            language: Language::English,
            this_year: 2026,
        };
        let too_long = format!("=1{}", "+1".repeat(5_000));
        for text in ["7", "3/5", "=B1", too_long.as_str()] {
            for a1 in [
                "A1", "A1:A3", "A1:B4", "A2:A3", "A3:A6", "C1:D2", "F1:F2", "G1:G5",
            ] {
                let mut book = arrays();
                book.set_input(SHEET, at("F1"), "=SEQUENCE(3)").unwrap();
                let area = Range::parse_a1(a1).unwrap();
                let refused = book.fill_refusal(SHEET, text, &[area]).is_some();
                let written = book.fill_typed(SHEET, area.start, text, area, dates);
                assert_eq!(refused, written.is_err(), "{a1}: {written:?}");
            }
        }
    }

    // The array now over the cells refuses the write after the formats were given.
    #[test]
    fn a_refused_restore_leaves_the_formats_as_they_were() {
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SHEET, at("A1"), "10%").unwrap();
        let kept = vec![vec![book.cell_entry(SHEET, at("A1"))]];
        book.clear_all(SHEET, Range::single(at("A1"))).unwrap();
        book.model
            .set_user_array_formula(0, 1, 1, 1, 2, "=B1:B2*2")
            .unwrap();
        let (before, depth) = (book.cell(SHEET, at("A1")), book.undo_depth());
        assert!(book.restore_entries(SHEET, at("A1"), &kept).is_err());
        assert_eq!(book.cell(SHEET, at("A1")), before);
        assert_eq!(book.undo_depth(), depth);
    }

    fn assert_as_fully_evaluated(book: &Workbook, step: &str) {
        let mut fresh = UserModel::from_bytes(&book.model.to_bytes(), LANGUAGE).unwrap();
        fresh.evaluate();
        let cells = |model: &UserModel<'_>| -> Vec<(i32, i32, Cell)> {
            let sheet = &model.get_model().workbook.worksheets[0];
            let cells = sheet.sheet_data.iter();
            cells
                .map(|(row, col, cell)| (row, col, cell.clone()))
                .collect()
        };
        assert!(cells(&book.model) == cells(&fresh), "after {step}");
    }

    // More cells than the 256 that the engine keeps as one area.
    #[test]
    fn a_time_and_a_rejected_write_inside_a_filled_area_are_as_a_full_evaluation() {
        let mut book = Workbook::new_empty().unwrap();
        let numbers: Vec<Vec<String>> = (1..=400).map(|row| vec![row.to_string()]).collect();
        book.set_inputs(SHEET, at("A1"), &numbers).unwrap();
        for (a1, text) in [("H1", "=SUM(C1:C400)"), ("H2", "=C200+C201*2")] {
            book.set_input(SHEET, at(a1), text).unwrap();
        }
        let empty_depth = book.undo_depth();
        let filled = Range::new(at("C1"), at("C400"));
        book.fill_with(SHEET, at("C1"), "=$A1*2", filled).unwrap();
        let formulas: HashSet<Option<i32>> = filled
            .positions()
            .map(|pos| book.stored_cell(SHEET, pos).and_then(Cell::get_formula))
            .collect();
        assert_eq!(formulas.len(), 1, "one formula in every cell");
        assert_as_fully_evaluated(&book, "the fill");

        let spanish = YearlessDates {
            language: Language::Spanish,
            this_year: 2026,
        };
        book.enter_typed(SHEET, at("C100"), "10:30", spanish)
            .unwrap();
        assert_eq!(book.cell(SHEET, at("C100")).number, Some(0.4375));
        assert_as_fully_evaluated(&book, "the time");
        book.set_input(SHEET, at("A300"), "7").unwrap();
        assert_eq!(book.last_recalculation(), RecalcMode::Incremental);
        assert_as_fully_evaluated(&book, "a cell the area reads");

        let entries = |book: &Workbook| -> Vec<Vec<CellEntry>> {
            ["C99", "C100", "C101", "C102"]
                .map(|a1| vec![book.cell_entry(SHEET, at(a1))])
                .to_vec()
        };
        let held = entries(&book);
        let written = ["11:45", "5", "", "=A1"].map(|text| vec![text.to_string()]);
        book.set_inputs(SHEET, at("C99"), &written).unwrap();
        assert_as_fully_evaluated(&book, "the write of an agent");
        book.restore_entries(SHEET, at("C99"), &held).unwrap();
        assert_eq!(entries(&book), held);
        assert_eq!(book.input(SHEET, at("C101")), "=$A101*2");
        assert_as_fully_evaluated(&book, "its reject");

        let shown_at_the_end = shown(&book, "C98:C103");
        let mut undone = 0;
        while book.undo_depth() > empty_depth {
            book.undo().unwrap();
            undone += 1;
            assert_as_fully_evaluated(&book, &format!("undo {undone}"));
        }
        assert_eq!(shown(&book, "C98:C103"), [""; 6]);
        for redone in 1..=undone {
            book.redo().unwrap();
            assert_as_fully_evaluated(&book, &format!("redo {redone}"));
        }
        assert_eq!(shown(&book, "C98:C103"), shown_at_the_end);
    }
}

// What a cell held, kept so that it can be written back later with the same value, type and
// number format, where its input alone would come back as a text or another date.

use std::collections::BTreeMap;

use ironcalc::base::types::Cell;
use zenkai_types::{CellPos, Range, SheetId};

use crate::error::EngineError;
use crate::rectangles::covering_rectangles;
use crate::text_convert::TargetFormat;
use crate::typed_entry::exact_input;
use crate::workbook::{Engine, Workbook, col_i32, row_i32};

const GENERAL: &str = "general";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CellEntry {
    input: String,
    format: EntryFormat,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum EntryFormat {
    #[default]
    General,
    Code(String),
    // The format of texts over a number or a formula, which written there would be a text.
    TextOverValue(String),
}

impl CellEntry {
    // The bytes of its texts.
    pub fn bytes(&self) -> usize {
        self.input.len()
            + match &self.format {
                EntryFormat::General => 0,
                EntryFormat::Code(code) | EntryFormat::TextOverValue(code) => code.len(),
            }
    }

    fn format_to_write(&self) -> &str {
        match &self.format {
            EntryFormat::Code(code) => code,
            EntryFormat::General | EntryFormat::TextOverValue(_) => GENERAL,
        }
    }

    fn format_to_leave(&self) -> &str {
        match &self.format {
            EntryFormat::Code(code) | EntryFormat::TextOverValue(code) => code,
            EntryFormat::General => GENERAL,
        }
    }
}

impl From<&str> for CellEntry {
    fn from(input: &str) -> CellEntry {
        CellEntry {
            input: input.to_string(),
            format: EntryFormat::General,
        }
    }
}

impl Workbook {
    pub fn cell_entry(&self, sheet: SheetId, pos: CellPos) -> CellEntry {
        let model = self.model.get_model();
        let (row, col) = (row_i32(pos.row), col_i32(pos.col));
        let cell = model
            .workbook
            .worksheet(sheet.0)
            .ok()
            .and_then(|ws| ws.cell(row, col));
        let input = match cell {
            Some(Cell::NumberCell { v, .. }) => exact_input(*v),
            // The input that enters the same text, value or formula in the cell itself.
            _ => model
                .extend_to(sheet.0, row, col, row, col)
                .unwrap_or_default(),
        };
        let holds_text = matches!(
            cell,
            None | Some(Cell::EmptyCell { .. } | Cell::SharedString { .. })
        );
        let format = match self.number_format(sheet, pos) {
            code if code == GENERAL => EntryFormat::General,
            code if !holds_text && TargetFormat::of_code(&code) == TargetFormat::Text => {
                EntryFormat::TextOverValue(code)
            }
            code => EntryFormat::Code(code),
        };
        CellEntry { input, format }
    }

    // Writes back what `cell_entry` read, as one undo step.
    pub fn restore_entries(
        &mut self,
        sheet: SheetId,
        origin: CellPos,
        rows: &[Vec<CellEntry>],
    ) -> Result<(), EngineError> {
        let inputs: Vec<Vec<String>> = rows
            .iter()
            .map(|row| row.iter().map(|entry| entry.input.clone()).collect())
            .collect();
        self.as_one_undo_step(|book| {
            book.give_formats(sheet, origin, rows, CellEntry::format_to_write)?;
            book.set_inputs(sheet, origin, &inputs)?;
            // Entering a formula can give the cell the format of what it reads.
            book.give_formats(sheet, origin, rows, CellEntry::format_to_leave)
        })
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

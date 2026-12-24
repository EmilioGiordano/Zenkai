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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use ironcalc::base::types::ArrayKind;

    use super::*;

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

    fn column(book: &Workbook, cells: [&str; 3]) -> Vec<Vec<CellEntry>> {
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
}

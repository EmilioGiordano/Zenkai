// Writes the file of a case and opens it.

use std::path::Path;

use rust_xlsxwriter::{
    DocProperties, ExcelDateTime, Format, Note, Url, Workbook as Source, Worksheet,
};
use zenkai_types::{SheetId, ShownValues};

use super::{COLUMNS, Carried, Case, Content, Place, row_format};
use crate::file::open_xlsx;
use crate::save::{SaveTarget, save_xlsx};
use crate::sort_properties::formulas::formula_outside;
use crate::sort_properties::{DATA, pos};
use crate::workbook::{Engine, Workbook};

// Of each row above the table. A row with a height and no cells takes its place in a block of the
// cell store, and costs far less than one with cells.
const FILLER_HEIGHT: u8 = 18;
pub(in crate::sort_properties) const OTHER: SheetId = SheetId(1);

impl Case {
    fn write_row(&self, sheet: &mut Worksheet, index: usize) {
        let case = &self.rows[index];
        let row = self.first_row() + u32::try_from(index).unwrap();
        if let Some(format) = case.format {
            sheet.set_row_format(row, &row_format(format)).unwrap();
        }
        if let Some(height) = case.height {
            sheet.set_row_height(row, height).unwrap();
        }
        if case.hidden {
            sheet.set_row_hidden(row).unwrap();
        }
        for column in 0..COLUMNS {
            let (content, format) = self.content(index, column);
            write_value(sheet, (row, column), &content, format.as_ref());
        }
        match self.carried_by(index) {
            Some((column, Carried::Note)) => {
                let note = Note::new(Case::label(row));
                sheet.insert_note(row, column, &note).unwrap();
            }
            Some((column, Carried::Link(text))) => {
                let url = Url::new("https://example.com/")
                    .set_text(text)
                    .set_tip(Case::label(row));
                let format = self.content(index, column).1.unwrap_or_default();
                sheet
                    .write_url_with_format(row, column, url, &format)
                    .unwrap();
            }
            None => {}
        }
    }

    fn write_source(&self, path: &Path, edit: impl FnOnce(&mut Worksheet)) {
        let mut book = Source::new();
        // The same for every file, for two of a case to be equal.
        let created = ExcelDateTime::from_ymd(2026, 12, 27).unwrap();
        book.set_properties(&DocProperties::new().set_creation_datetime(&created));
        let sheet = book.add_worksheet().set_name("Data").unwrap();
        if let Some((column, format)) = self.column_format {
            sheet
                .set_column_format(column, &row_format(format))
                .unwrap();
        }
        if let Place::After(rows) = self.place {
            for row in 0..rows {
                sheet.set_row_height(row, FILLER_HEIGHT).unwrap();
            }
        }
        for index in 0..self.rows.len() {
            self.write_row(sheet, index);
        }
        for beside in &self.on_the_rows {
            beside.write(sheet, self.range());
        }
        edit(sheet);
        let other = book.add_worksheet().set_name("Other").unwrap();
        for index in 0..u32::try_from(self.rows.len()).unwrap() {
            let row = self.first_row() + index;
            other.write_number(row, 0, f64::from(index) * 1.5).unwrap();
            other
                .write_string(row, 1, format!("other {index}"))
                .unwrap();
        }
        let untouched = book.add_worksheet().set_name("Untouched").unwrap();
        untouched.write_string(0, 0, "as it was").unwrap();
        for over in &self.over_the_cells {
            over.write(&mut book, self.range(), self.asked());
        }
        book.save(path).unwrap();
    }

    fn type_formulas(&self, book: &mut Workbook) {
        for index in 0..self.rows.len() {
            let row = self.first_row() + u32::try_from(index).unwrap();
            for column in 0..COLUMNS {
                let text = match self.content(index, column).0 {
                    Content::Error(text) => text.to_string(),
                    Content::Formula(formula) => formula.text(row),
                    _ => continue,
                };
                book.set_input(DATA, pos(row, column), &text).unwrap();
            }
        }
        let outside: Vec<Vec<String>> = (self.first_row()..)
            .zip((0..COLUMNS).cycle())
            .take(self.rows.len())
            .map(|(row, column)| vec![formula_outside(row, column)])
            .collect();
        book.set_inputs(OTHER, pos(self.first_row(), 2), &outside)
            .unwrap();
        let range = self.range();
        let total = format!("=SUM(Data!{range})+COUNTA(Data!{range})");
        book.set_input(OTHER, pos(self.first_row(), 3), &total)
            .unwrap();
        for over in &self.over_the_cells {
            over.type_in(book, range);
        }
    }

    fn filter_rows(&self, book: &mut Workbook) {
        let Some((column, filtered_out)) = self.filter else {
            return;
        };
        book.toggle_auto_filter(DATA, self.asked()).unwrap();
        let Some(filtered_out) = filtered_out else {
            return;
        };
        let column = pos(0, column).col;
        let list = book.filter_values(DATA, column, "").unwrap();
        let values = list
            .items
            .into_iter()
            .map(|item| item.text)
            .filter(|text| !text.eq_ignore_ascii_case(filtered_out))
            .collect();
        let shown = ShownValues {
            values,
            blanks: true,
        };
        book.set_column_filter(DATA, column, Some(shown)).unwrap();
    }

    // The workbook of `dir`/book.xlsx, half of the times as it opens after a save.
    pub(in crate::sort_properties) fn open(&self, dir: &Path) -> Workbook {
        self.open_edited(dir, |_| {}, |_| {})
    }

    pub(in crate::sort_properties) fn open_edited(
        &self,
        dir: &Path,
        edit: impl FnOnce(&mut Worksheet),
        edit_file: impl FnOnce(&Path),
    ) -> Workbook {
        let path = dir.join("book.xlsx");
        self.write_source(&path, edit);
        edit_file(&path);
        let mut book = open_xlsx(&path).unwrap().workbook;
        book.as_one_undo_step(|book| {
            // Evaluated once, when the step ends.
            book.model.pause_evaluation();
            self.type_formulas(book);
            Ok(())
        })
        .unwrap();
        self.filter_rows(&mut book);
        if !self.reopened {
            return book;
        }
        save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
        open_xlsx(&path).unwrap().workbook
    }
}

fn write_value(
    sheet: &mut Worksheet,
    (row, column): (u32, u16),
    content: &Content,
    format: Option<&Format>,
) {
    let written = match (content, format) {
        (Content::Number(number), Some(format)) => {
            sheet.write_number_with_format(row, column, *number, format)
        }
        (Content::Number(number), None) => sheet.write_number(row, column, *number),
        (Content::Text(text), Some(format)) if !text.is_empty() => {
            sheet.write_string_with_format(row, column, *text, format)
        }
        (Content::Text(text), None) => sheet.write_string(row, column, *text),
        (Content::Bool(on), Some(format)) => {
            sheet.write_boolean_with_format(row, column, *on, format)
        }
        (Content::Bool(on), None) => sheet.write_boolean(row, column, *on),
        (Content::WithFonts(text), format) => {
            let (bold, plain) = (Format::new().set_bold(), Format::new());
            let parts = [(&bold, &text[..3]), (&plain, &text[3..])];
            match format {
                Some(format) => sheet.write_rich_string_with_format(row, column, &parts, format),
                None => sheet.write_rich_string(row, column, &parts),
            }
        }
        (_, Some(format)) => sheet.write_blank(row, column, format),
        (_, None) => return,
    };
    written.unwrap();
}

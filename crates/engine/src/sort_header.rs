// Excel's guess for "My data has headers" when a sort starts from a selection: the first
// row is a header when its filled cells are all text and either a column holds text over
// values that are all typed (numbers, dates, logicals, errors), or a text cell of it is
// formatted unlike every cell below it. Without such a signal, a column of mixed text
// and numbers included, the range sorts whole.

use std::collections::HashMap;

use ironcalc::base::Model;
use ironcalc::base::cell::CellValue;
use ironcalc::base::types::{CellType, Style, Worksheet};
use zenkai_types::{ColIdx, Range, RowIdx, SheetId};

use crate::error::EngineError;
use crate::workbook::{Workbook, col_i32, rejected, row_i32};

enum Content {
    Blank,
    Text,
    Typed,
}

fn content(
    model: &Model,
    sheet: SheetId,
    row: RowIdx,
    col: ColIdx,
) -> Result<Content, EngineError> {
    let (row, column) = (row_i32(row), col_i32(col));
    let stored = model
        .workbook
        .worksheet(sheet.0)
        .map_err(|_| EngineError::UnknownSheet(sheet))?
        .cell(row, column);
    Ok(match stored {
        None => Content::Blank,
        Some(cell) if matches!(cell.get_type(), CellType::ErrorValue) => Content::Typed,
        Some(_) => match model
            .get_cell_value_by_index(sheet.0, row, column)
            .map_err(rejected)?
        {
            CellValue::String(text) if !text.is_empty() => Content::Text,
            CellValue::Number(_) | CellValue::Boolean(_) => Content::Typed,
            CellValue::String(_) | CellValue::None => Content::Blank,
        },
    })
}

// Number formats are left out: a text header shows none, and typed data below is already
// a signal of its own.
fn same_look(a: &Style, b: &Style) -> bool {
    a.font == b.font && a.fill == b.fill && a.border == b.border && a.alignment == b.alignment
}

// `rows` are the rows of `range` the sort reads, top to bottom.
pub(crate) fn sort_has_header(
    book: &Workbook,
    sheet: SheetId,
    range: Range,
    rows: &[RowIdx],
) -> Result<bool, EngineError> {
    let Some((&first, below)) = rows.split_first() else {
        return Ok(false);
    };
    if below.is_empty() || first != range.start.row {
        return Ok(false);
    }
    let model = book.model.get_model();
    let mut titled = Vec::new();
    for col in range.start.col.get()..=range.end.col.get() {
        let col = ColIdx::clamped(i64::from(col));
        match content(model, sheet, first, col)? {
            Content::Blank => {}
            Content::Text => titled.push(col),
            Content::Typed => return Ok(false),
        }
    }
    for col in &titled {
        if typed_below(model, sheet, *col, below)? {
            return Ok(true);
        }
    }
    if titled.is_empty() {
        return Ok(false);
    }
    let worksheet = model
        .workbook
        .worksheet(sheet.0)
        .map_err(|_| EngineError::UnknownSheet(sheet))?;
    let row_styles = row_styles(worksheet);
    for col in &titled {
        if formatted_apart(model, (sheet, worksheet), &row_styles, (first, *col), below)? {
            return Ok(true);
        }
    }
    Ok(false)
}

// The style each row's own entry gives the cells it holds no cell for, read as
// `Model::get_cell_style_index` reads them (the first entry naming a row), once for the
// whole range instead of a walk over the entries for every empty cell.
fn row_styles(worksheet: &Worksheet) -> HashMap<i32, Option<i32>> {
    let mut styles = HashMap::new();
    for entry in &worksheet.rows {
        styles
            .entry(entry.r)
            .or_insert(entry.custom_format.then_some(entry.s));
    }
    styles
}

fn typed_below(
    model: &Model,
    sheet: SheetId,
    col: ColIdx,
    below: &[RowIdx],
) -> Result<bool, EngineError> {
    let mut typed = false;
    for row in below {
        match content(model, sheet, *row, col)? {
            Content::Text => return Ok(false),
            Content::Typed => typed = true,
            Content::Blank => {}
        }
    }
    Ok(typed)
}

fn formatted_apart(
    model: &Model,
    (sheet, worksheet): (SheetId, &Worksheet),
    row_styles: &HashMap<i32, Option<i32>>,
    (header, col): (RowIdx, ColIdx),
    below: &[RowIdx],
) -> Result<bool, EngineError> {
    let column = col_i32(col);
    let column_style = worksheet
        .column_styles(column, column)
        .map_err(rejected)?
        .first()
        .copied()
        .unwrap_or_default();
    let style_index = |row: RowIdx| {
        let row = row_i32(row);
        worksheet.cell(row, column).map_or_else(
            || {
                row_styles
                    .get(&row)
                    .copied()
                    .flatten()
                    .unwrap_or(column_style)
            },
            |cell| cell.get_style(),
        )
    };
    // The model reads a style through a cell; an empty cell walks the row entries, done once
    // per distinct style here.
    let style_at = |row: RowIdx| {
        model
            .get_style_for_cell(sheet.0, row_i32(row), column)
            .map_err(rejected)
    };
    let header_index = style_index(header);
    let header = style_at(header)?;
    // One entry per distinct style index, so it never outgrows the workbook's style table.
    let mut looks_alike: HashMap<i32, bool> = HashMap::from([(header_index, true)]);
    for row in below {
        let index = style_index(*row);
        let alike = match looks_alike.get(&index) {
            Some(alike) => *alike,
            None => {
                let alike = same_look(&header, &style_at(*row)?);
                looks_alike.insert(index, alike);
                alike
            }
        };
        if alike {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId, StyleChange};

    use super::sort_has_header;
    use crate::workbook::{Engine, Workbook};

    const SHEET: SheetId = SheetId(0);

    fn at(row: i64, col: i64) -> CellPos {
        CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col))
    }

    fn book(rows: &[&[&str]]) -> Workbook {
        let mut book = Workbook::new_empty().unwrap();
        let rows: Vec<Vec<String>> = rows
            .iter()
            .map(|row| row.iter().map(ToString::to_string).collect())
            .collect();
        book.set_inputs(SHEET, at(0, 0), &rows).unwrap();
        book
    }

    fn guess(book: &Workbook, height: i64, width: i64) -> bool {
        let range = Range::new(at(0, 0), at(height - 1, width - 1));
        let rows: Vec<RowIdx> = (0..height).map(RowIdx::clamped).collect();
        sort_has_header(book, SHEET, range, &rows).unwrap()
    }

    #[test]
    fn text_over_numbers_dates_logicals_and_errors_is_a_header() {
        let book = book(&[
            &["Name", "When", "Paid", "Check"],
            &["Ana", "2024-01-15", "TRUE", "=1/0"],
            &["Bo", "", "FALSE", "=NA()"],
        ]);
        assert!(guess(&book, 3, 4));
    }

    #[test]
    fn text_over_a_column_that_mixes_text_and_numbers_is_data() {
        let book = book(&[&["b"], &["3"], &[""], &["1"], &["a"]]);
        assert!(!guess(&book, 5, 1));
    }

    #[test]
    fn text_over_text_formatted_alike_is_data() {
        let book = book(&[&["Fruit"], &["cherry"], &["apple"]]);
        assert!(!guess(&book, 3, 1));
    }

    #[test]
    fn a_number_in_the_first_row_is_data() {
        let book = book(&[&["Name", "2024"], &["Ana", "1"], &["Bo", "2"]]);
        assert!(!guess(&book, 3, 2));
    }

    #[test]
    fn an_empty_first_row_is_data() {
        let book = book(&[&["", ""], &["1", "2"], &["3", "4"]]);
        assert!(!guess(&book, 3, 2));
    }

    #[test]
    fn a_bold_first_row_over_plain_text_is_a_header() {
        let mut book = book(&[&["Fruit"], &["cherry"], &["apple"]]);
        book.apply_style(SHEET, Range::single(at(0, 0)), StyleChange::Bold(true))
            .unwrap();
        assert!(guess(&book, 3, 1));
    }

    #[test]
    fn a_first_row_formatted_like_a_row_below_is_data() {
        let mut book = book(&[&["Fruit"], &["cherry"], &["apple"]]);
        book.apply_style(SHEET, Range::single(at(0, 0)), StyleChange::Bold(true))
            .unwrap();
        book.apply_style(SHEET, Range::single(at(2, 0)), StyleChange::Bold(true))
            .unwrap();
        assert!(!guess(&book, 3, 1));
    }

    #[test]
    fn a_row_formatted_like_the_first_far_down_makes_it_data() {
        let mut rows: Vec<&[&str]> = vec![&["Fruit"]];
        rows.extend(std::iter::repeat_n(&["kiwi"][..], 20));
        let mut book = book(&rows);
        book.apply_style(SHEET, Range::single(at(0, 0)), StyleChange::Bold(true))
            .unwrap();
        assert!(guess(&book, 21, 1));
        book.apply_style(SHEET, Range::single(at(19, 0)), StyleChange::Bold(true))
            .unwrap();
        assert!(!guess(&book, 21, 1));
    }

    #[test]
    fn a_range_that_does_not_start_at_its_first_read_row_has_no_header() {
        let book = book(&[&["Name", "Amount"], &["Ana", "1"], &["Bo", "2"]]);
        let range = Range::new(at(0, 0), at(2, 1));
        let rows = [RowIdx::clamped(1), RowIdx::clamped(2)];
        assert!(!sort_has_header(&book, SHEET, range, &rows).unwrap());
    }
}

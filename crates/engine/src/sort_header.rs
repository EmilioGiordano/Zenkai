// Excel's guess for "My data has headers" when a sort starts from a selection: the first
// row is a header when its filled cells are all text and either a column holds text over
// values that are all typed (numbers, dates, logicals, errors), or a text cell of it is
// formatted unlike every cell below it. Without such a signal, a column of mixed text
// and numbers included, the range sorts whole.

use std::collections::{HashMap, HashSet};
use std::ops::ControlFlow;

use ironcalc::base::Model;
use ironcalc::base::cell::CellValue;
use ironcalc::base::types::{Cell, CellType, Worksheet};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

use crate::auto_filter::worksheet;
use crate::error::EngineError;
use crate::model::{position, walk_within};
use crate::workbook::{Workbook, col_i32, rejected, row_i32, same_look};

enum Content {
    Blank,
    Text,
    Typed,
}

fn content(model: &Model, sheet: SheetId, pos: CellPos) -> Result<Content, EngineError> {
    let (row, column) = (row_i32(pos.row), col_i32(pos.col));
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
        let title = CellPos::new(first, ColIdx::clamped(i64::from(col)));
        match content(model, sheet, title)? {
            Content::Blank => {}
            Content::Text => titled.push(title),
            Content::Typed => return Ok(false),
        }
    }
    if titled.is_empty() {
        return Ok(false);
    }
    let table = Table {
        model,
        sheet,
        worksheet: worksheet(model, sheet)?,
        range,
        titled,
        below,
    };
    Ok(table.any_typed_below()? || table.any_formatted_apart()?)
}

struct Table<'a> {
    model: &'a Model<'a>,
    sheet: SheetId,
    worksheet: &'a Worksheet,
    range: Range,
    // The cells of the first row with a text, by column.
    titled: Vec<CellPos>,
    below: &'a [RowIdx],
}

#[derive(Clone, Default)]
struct ColumnStyles {
    of_cells: HashSet<i32>,
    // How many rows of each row style have a cell in the column.
    with_cell: HashMap<Option<i32>, usize>,
}

impl Table<'_> {
    // Each cell below a title, with the place of its title. The blank slots are not walked: a
    // range can have thousands of columns and a million rows with few cells in them.
    fn for_each_below(
        &self,
        mut visit: impl FnMut(usize, CellPos, &Cell) -> Result<(), EngineError>,
    ) -> Result<(), EngineError> {
        let mut visited = Ok(());
        walk_within(
            &self.worksheet.sheet_data,
            self.range,
            false,
            |row, col, cell| {
                let pos = position(row, col);
                let title = self
                    .titled
                    .binary_search_by_key(&pos.col, |title| title.col);
                if let Ok(title) = title
                    && self.below.binary_search(&pos.row).is_ok()
                {
                    visited = visit(title, pos, cell);
                }
                match visited {
                    Ok(()) => ControlFlow::Continue(()),
                    Err(_) => ControlFlow::Break(()),
                }
            },
        );
        visited
    }

    fn any_typed_below(&self) -> Result<bool, EngineError> {
        let mut with_text = vec![false; self.titled.len()];
        let mut typed = vec![false; self.titled.len()];
        self.for_each_below(|title, pos, _| {
            match content(self.model, self.sheet, pos)? {
                Content::Text => with_text[title] = true,
                Content::Typed => typed[title] = true,
                Content::Blank => {}
            }
            Ok(())
        })?;
        Ok(typed
            .iter()
            .zip(&with_text)
            .any(|(typed, with_text)| *typed && !with_text))
    }

    // Number formats are left out: a text header shows none, and typed data below is already
    // a signal of its own.
    fn any_formatted_apart(&self) -> Result<bool, EngineError> {
        let row_styles = row_styles(self.worksheet);
        let row_style = |row: RowIdx| row_styles.get(&row_i32(row)).copied().flatten();
        let mut rows_with_style: HashMap<Option<i32>, usize> = HashMap::new();
        for row in self.below {
            *rows_with_style.entry(row_style(*row)).or_default() += 1;
        }
        let mut columns = vec![ColumnStyles::default(); self.titled.len()];
        self.for_each_below(|title, pos, cell| {
            columns[title].of_cells.insert(cell.get_style());
            *columns[title]
                .with_cell
                .entry(row_style(pos.row))
                .or_default() += 1;
            Ok(())
        })?;
        let styles = &self.model.workbook.styles.cell_xfs;
        let alike = |one: i32, two: i32| {
            let style = |index: i32| usize::try_from(index).ok().and_then(|at| styles.get(at));
            style(one)
                .zip(style(two))
                .is_some_and(|(one, two)| same_look(&self.model.workbook.styles, one, two))
        };
        for (title, column) in self.titled.iter().zip(columns) {
            let number = col_i32(title.col);
            let column_style = self
                .worksheet
                .column_styles(number, number)
                .map_err(rejected)?
                .first()
                .copied()
                .unwrap_or_default();
            let of_blanks = rows_with_style
                .iter()
                .filter(|(style, rows)| column.with_cell.get(*style) != Some(*rows))
                .map(|(style, _)| style.unwrap_or(column_style));
            let header = self.worksheet.get_style(row_i32(title.row), number);
            if !of_blanks
                .chain(column.of_cells.iter().copied())
                .any(|shown| alike(header, shown))
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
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

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use zenkai_types::{
        CellPos, ColIdx, HAlign, MAX_COLS, MAX_ROWS, Range, Rgb, RowIdx, SheetId, StyleChange,
        ValueKind,
    };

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

    const WIDTH: usize = 3;
    const HEIGHT: usize = 6;

    #[derive(Clone, Debug)]
    struct Sheet {
        cells: Vec<Vec<(&'static str, bool)>>,
        formatted_rows: Vec<bool>,
        formatted_columns: Vec<bool>,
        skipped: Vec<bool>,
        // Of the columns, the rows and the cells.
        formats: [StyleChange; 3],
    }

    fn sheet() -> impl Strategy<Value = Sheet> {
        let text = prop::sample::select(vec!["", "", "", "a", "b", "1", "TRUE", "=1/0"]);
        let row = prop::collection::vec((text, prop::bool::weighted(0.3)), WIDTH);
        let title = prop::sample::select(vec!["Title", "Title", "Title", ""]);
        let titles = prop::collection::vec((title, prop::bool::weighted(0.7)), WIDTH);
        let some = |count| prop::collection::vec(prop::bool::weighted(0.3), count);
        let format = prop::sample::select(vec![
            StyleChange::Bold(true),
            StyleChange::Fill(Some(Rgb(0xFF_FF_00))),
            StyleChange::FontColor(Some(Rgb(0xFF_00_00))),
            StyleChange::Align(HAlign::Center),
        ]);
        (
            (titles, prop::collection::vec(row, HEIGHT - 1)),
            some(HEIGHT),
            some(WIDTH),
            some(HEIGHT),
            [format.clone(), format.clone(), format],
        )
            .prop_map(
                |((titles, below), formatted_rows, formatted_columns, skipped, formats)| Sheet {
                    cells: std::iter::once(titles).chain(below).collect(),
                    formatted_rows,
                    formatted_columns,
                    skipped,
                    formats,
                },
            )
    }

    impl Sheet {
        fn open(&self) -> Workbook {
            let mut book = Workbook::new_empty().unwrap();
            let format = |book: &mut Workbook, range: Range, change: &StyleChange| {
                book.apply_style(SHEET, range, change.clone()).unwrap();
            };
            let [of_columns, of_rows, of_cells] = &self.formats;
            let last = (i64::from(MAX_ROWS) - 1, i64::from(MAX_COLS) - 1);
            for column in (0..WIDTH).filter(|column| self.formatted_columns[*column]) {
                let column = column as i64;
                let whole = Range::new(at(0, column), at(last.0, column));
                format(&mut book, whole, of_columns);
            }
            for row in (0..HEIGHT).filter(|row| self.formatted_rows[*row]) {
                let whole = Range::new(at(row as i64, 0), at(row as i64, last.1));
                format(&mut book, whole, of_rows);
            }
            for (row, cells) in (0..).zip(&self.cells) {
                for (column, (text, with_format)) in (0..).zip(cells) {
                    book.set_input(SHEET, at(row, column), text).unwrap();
                    if *with_format {
                        format(&mut book, Range::single(at(row, column)), of_cells);
                    }
                }
            }
            book
        }

        // As the guess is told at the top, with every slot looked at.
        fn has_header(&self, book: &Workbook) -> bool {
            let below = || (1..HEIGHT).filter(|row| !self.skipped[*row]);
            let kind = |row: usize, column: usize| book.cell(SHEET, at(row as i64, column as i64));
            let titled: Vec<usize> = (0..WIDTH)
                .filter(|column| kind(0, *column).kind == ValueKind::Text)
                .collect();
            let typed = |column: &usize| {
                let kinds = || below().map(|row| kind(row, *column).kind);
                kinds().all(|kind| kind != ValueKind::Text)
                    && kinds().any(|kind| kind != ValueKind::Empty)
            };
            let apart = |column: &usize| {
                let title = kind(0, *column).style;
                below().all(|row| kind(row, *column).style != title)
            };
            below().next().is_some() && (titled.iter().any(typed) || titled.iter().any(apart))
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]

        #[test]
        fn the_guess_is_that_of_a_look_at_every_slot(sheet in sheet()) {
            let book = sheet.open();
            let rows: Vec<RowIdx> = (0..HEIGHT)
                .filter(|row| *row == 0 || !sheet.skipped[*row])
                .map(|row| RowIdx::clamped(row as i64))
                .collect();
            let range = Range::new(at(0, 0), at(HEIGHT as i64 - 1, WIDTH as i64 - 1));
            let guess = sort_has_header(&book, SHEET, range, &rows).unwrap();
            prop_assert_eq!(guess, sheet.has_header(&book));
        }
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

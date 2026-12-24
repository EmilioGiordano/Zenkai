// Columns of formulas filled in one go, inside a table and outside it, while the table loses
// and gains columns.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use rust_xlsxwriter::{Table, TableColumn, Workbook as Source};
use zenkai_types::{CellPos, ColIdx, Range, SheetId};

use crate::XlsxReader;
use crate::file::{open_xlsx, open_xlsx_with};
use crate::fill::FillMode;
use crate::save::{SaveTarget, save_xlsx};
use crate::workbook::{Engine, Workbook};

const HEADERS: [&str; 6] = ["Item", "Quantity", "Middle", "Extra", "Price", "Line"];
const TABLE_SHEET: SheetId = SheetId(0);
const OTHER_SHEET: SheetId = SheetId(1);
// Enough for the engine to keep each filled column as one area. After an edit the few are
// evaluated on their own, and the many with the whole workbook once a column they read goes.
const FEW_ROWS: u32 = 260;
const MANY_ROWS: u32 = 1_100;
// The values are checked on the sheet's row 201.
const CHECKED: u32 = 200;

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn column(name: &str) -> ColIdx {
    pos(&format!("{name}1")).col
}

// The table Sales over A1:F{rows + 1} and, on its first row, the formulas still to fill.
fn sales_book(path: &Path, rows: u32) -> Workbook {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for row in 1..=rows {
        for (column, value) in (0..).zip([row, row, 10 * row, 1000, 100 + row, 0]) {
            sheet.write_number(row, column, value).unwrap();
        }
    }
    let columns = HEADERS.map(|header| TableColumn::new().set_header(header));
    let table = Table::new().set_name("Sales").set_columns(&columns);
    sheet.add_table(0, 0, rows, 5, &table).unwrap();
    source.add_worksheet();
    source.save(path).unwrap();

    let mut book = open_xlsx(path).unwrap().workbook;
    for (sheet, first, formula) in [
        (
            TABLE_SHEET,
            "F2",
            "=Sales[[#This Row],[Quantity]]*Sales[[#This Row],[Price]]",
        ),
        (TABLE_SHEET, "H2", "=Sales[[#This Row],[Price]]*2"),
        (
            TABLE_SHEET,
            "I2",
            "=SUM(Sales[[#This Row],[Quantity]:[Price]])",
        ),
        (TABLE_SHEET, "J2", "=SUM(Sales[Line])+H2"),
        (TABLE_SHEET, "K2", "=SUM(Sales[Quantity])+B2"),
        (OTHER_SHEET, "A2", "=Sales[[#This Row],[Quantity]]+1"),
    ] {
        book.set_input(sheet, pos(first), formula).unwrap();
    }
    book
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    FillInside,
    FillOutside,
    FillOtherSheet,
    DeleteExtra,
    InsertAfterQuantity,
    TypeInNewColumn,
    DeletePrice,
}

const STEPS: [Step; 7] = [
    Step::FillInside,
    Step::FillOutside,
    Step::FillOtherSheet,
    Step::DeleteExtra,
    Step::InsertAfterQuantity,
    Step::TypeInNewColumn,
    Step::DeletePrice,
];

fn take(book: &mut Workbook, step: Step, rows: u32) {
    let last = rows + 1;
    let range = |columns: [&str; 2]| {
        Range::parse_a1(&format!("{}2:{}{last}", columns[0], columns[1])).unwrap()
    };
    match step {
        Step::FillInside => book.fill(TABLE_SHEET, range(["F", "F"]), true),
        Step::FillOutside => book.fill(TABLE_SHEET, range(["H", "K"]), true),
        // As the fill handle does.
        Step::FillOtherSheet => book.extend(
            OTHER_SHEET,
            Range::single(pos("A2")),
            range(["A", "A"]),
            FillMode::Auto,
        ),
        Step::DeleteExtra => book.delete_columns(TABLE_SHEET, column("D"), 1),
        Step::InsertAfterQuantity => book.insert_columns(TABLE_SHEET, column("C"), 1),
        Step::TypeInNewColumn => {
            book.set_input(TABLE_SHEET, pos(&format!("C{}", CHECKED + 1)), "5")
        }
        Step::DeletePrice => book.delete_columns(TABLE_SHEET, column("E"), 1),
    }
    .unwrap();
}

// Line, the four columns outside the table and the one on the other sheet, on the checked row.
fn checked_values(book: &Workbook, columns: &str) -> Vec<String> {
    let row = CHECKED + 1;
    columns
        .chars()
        .map(|column| (TABLE_SHEET, format!("{column}{row}")))
        .chain([(OTHER_SHEET, format!("A{row}"))])
        .map(|(sheet, at)| book.cell(sheet, pos(&at)).text)
        .collect()
}

fn assert_values(book: &Workbook, step: Step, rows: u32) {
    let quantities: u32 = (1..=rows).sum();
    let lines: u32 = (1..=rows).map(|row| row * (100 + row)).sum();
    let reads_line = (lines + 600).to_string();
    let reads_quantity = (quantities + CHECKED).to_string();
    let (columns, span) = match step {
        Step::FillInside | Step::FillOutside => return,
        Step::FillOtherSheet => ("FHIJK", "3500"),
        Step::DeleteExtra => ("EGHIJ", "2500"),
        Step::InsertAfterQuantity => ("FHIJK", "2500"),
        Step::TypeInNewColumn => ("FHIJK", "2505"),
        Step::DeletePrice => {
            let lost = "#REF!";
            assert_eq!(
                checked_values(book, "EGHIJ"),
                [lost, lost, lost, lost, &reads_quantity, "201"],
                "{step:?}, {rows} rows"
            );
            return;
        }
    };
    assert_eq!(
        checked_values(book, columns),
        ["60000", "600", span, &reads_line, &reads_quantity, "201"],
        "{step:?}, {rows} rows"
    );
}

fn assert_as_a_full_evaluation(book: &Workbook, step: &str) {
    let model = book.model.get_model();
    let mut full = ironcalc::base::Model::from_bytes(&model.to_bytes(), "en").unwrap();
    full.set_parser_tables(model.parser_tables().clone());
    full.evaluate();
    let sheets = model.workbook.worksheets.iter();
    for (kept, full) in sheets.zip(&full.workbook.worksheets) {
        assert!(kept.sheet_data == full.sheet_data, "{step}: {}", kept.name);
    }
}

// What was entered and what is shown on the rows where a filled column starts and ends, those
// past it, and two in its middle.
fn contents(book: &Workbook, rows: u32) -> Vec<(String, String)> {
    let mut contents = Vec::new();
    for row in [1, 2, 3, 150, CHECKED + 1, rows, rows + 1, rows + 2] {
        for sheet in [TABLE_SHEET, OTHER_SHEET] {
            for column in "ABCDEFGHIJKL".chars() {
                let at = pos(&format!("{column}{row}"));
                contents.push((book.input(sheet, at), book.cell(sheet, at).text));
            }
        }
    }
    contents
}

fn assert_saved_and_reopened(book: &Workbook, path: &Path, step: Step, rows: u32) {
    let snapshot = book.save_snapshot(path, SaveTarget::Copy).unwrap();
    assert_eq!(snapshot.dropped(), &[], "{step:?}");
    save_xlsx(snapshot).unwrap();
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let reopened = open_xlsx_with(path, reader).unwrap().workbook;
        assert_eq!(
            contents(&reopened, rows),
            contents(book, rows),
            "{step:?}, reopened"
        );
        assert_as_a_full_evaluation(&reopened, "reopened");
    }
}

#[test]
fn filled_columns_follow_a_table_that_loses_and_gains_columns() {
    let dir = tempfile::tempdir().unwrap();
    let saved = dir.path().join("saved.xlsx");
    for rows in [FEW_ROWS, MANY_ROWS] {
        let mut book = sales_book(&dir.path().join("sales.xlsx"), rows);
        let mut states = vec![contents(&book, rows)];
        for step in STEPS {
            let full_before = book.model.get_model().full_evaluations();
            take(&mut book, step, rows);
            let in_full = book.model.get_model().full_evaluations() > full_before;
            if step == Step::DeletePrice {
                assert_eq!(in_full, rows == MANY_ROWS, "{step:?}, {rows} rows");
            } else if rows == FEW_ROWS {
                assert!(!in_full, "{step:?}");
            }
            assert_values(&book, step, rows);
            assert_as_a_full_evaluation(&book, &format!("{step:?}, {rows} rows"));
            if matches!(step, Step::TypeInNewColumn | Step::DeletePrice) {
                assert_saved_and_reopened(&book, &saved, step, rows);
            }
            states.push(contents(&book, rows));
        }

        for (step, before) in STEPS.iter().zip(&states).rev() {
            book.undo().unwrap();
            let undone = format!("{step:?} undone, {rows} rows");
            assert_eq!(&contents(&book, rows), before, "{undone}");
            assert_as_a_full_evaluation(&book, &undone);
        }
        for (step, after) in STEPS.iter().zip(&states[1..]) {
            book.redo().unwrap();
            let redone = format!("{step:?} redone, {rows} rows");
            assert_eq!(&contents(&book, rows), after, "{redone}");
            assert_values(&book, *step, rows);
            assert_as_a_full_evaluation(&book, &redone);
        }
    }
}

// A column filled as one area whose formula reads a name: every value follows the name, through
// undo, redo, a save and a new open, and so does an error the name gives.
#![allow(clippy::unwrap_used)]

use std::io::Read;
use std::path::Path;

use ironcalc::base::UserModel;
use ironcalc::base::types::Cell;
use rust_xlsxwriter::Workbook as Source;
use zenkai_types::{CellPos, Range, SheetId};

use crate::file::{Unsupported, open_xlsx, open_xlsx_with};
use crate::save::{SaveTarget, save_xlsx};
use crate::workbook::{Engine, Workbook};
use crate::xlsx_read::XlsxReader;

const SHEET: SheetId = SheetId(0);
// More than the 256 cells the engine keeps as one area from.
const ROWS: i32 = 400;

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

const NAMES: [(&str, &str); 4] = [
    ("Rate", "=0.21"),
    ("Zero", "=0"),
    (
        "Guess",
        "=_xlfn.FORECAST.ETS(5,Sheet1!$A$1:$A$4,Sheet1!$A$1:$A$4)",
    ),
    ("Circle", "=Sheet1!$B$1+MYMACRO(1)"),
];

// A1:A400 hold 1 to 400.
fn opened(path: &Path) -> Workbook {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for (row, value) in (0u32..).zip(1..=ROWS) {
        sheet.write_number(row, 0, f64::from(value)).unwrap();
    }
    for (name, formula) in NAMES {
        source.define_name(name, formula).unwrap();
    }
    source.save(path).unwrap();
    open_xlsx(path).unwrap().workbook
}

#[track_caller]
fn assert_one_formula(book: &Workbook) {
    let sheet = &book.model.get_model().workbook.worksheets[0];
    let formulas: Vec<Option<i32>> = (1..=ROWS)
        .map(|row| match sheet.cell(row, 2) {
            Some(Cell::CellFormula { f, .. }) => Some(*f),
            _ => None,
        })
        .collect();
    assert!(formulas[0].is_some());
    assert!(formulas.iter().all(|formula| *formula == formulas[0]));
}

#[track_caller]
fn assert_rate(book: &Workbook, rate: f64) {
    let mut whole = UserModel::from_bytes(&book.model.to_bytes(), "en").unwrap();
    whole.evaluate();
    let sheets =
        [book.model.get_model(), whole.get_model()].map(|model| &model.workbook.worksheets[0]);
    for row in 1..=ROWS {
        let expected = f64::from(row) * rate + 1.0;
        let number = book.cell(SHEET, pos(&format!("B{row}"))).number.unwrap();
        assert!(
            (number - expected).abs() <= expected * 1e-12,
            "B{row} is {number}, not {expected}"
        );
        let [kept, evaluated] = sheets.map(|sheet| sheet.cell(row, 2));
        assert_eq!(kept, evaluated, "B{row}");
    }
    assert_eq!(sheets[0].sheet_data, sheets[1].sheet_data);
}

fn fill_column_b(book: &mut Workbook, formula: &str) {
    book.set_input(SHEET, pos("B1"), formula).unwrap();
    let column = Range::new(pos("B1"), pos(&format!("B{ROWS}")));
    book.fill(SHEET, column, true).unwrap();
    assert_one_formula(book);
}

fn set_rate(book: &mut Workbook, formula: &str) {
    book.model
        .update_defined_name("Rate", None, "Rate", None, formula)
        .unwrap();
}

#[test]
fn a_filled_column_follows_the_name_its_formula_reads() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("filled.xlsx");
    let mut book = opened(&path);
    fill_column_b(&mut book, "=A1*Rate+1");
    assert_rate(&book, 0.21);

    set_rate(&mut book, "=0.5");
    assert_rate(&book, 0.5);
    book.undo().unwrap();
    assert_rate(&book, 0.21);
    book.redo().unwrap();
    assert_rate(&book, 0.5);

    save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
    let mut book = open_xlsx(&path).unwrap().workbook;
    assert_one_formula(&book);
    assert_rate(&book, 0.5);
    set_rate(&mut book, "=2");
    assert_rate(&book, 2.0);
    book.undo().unwrap();
    assert_rate(&book, 0.5);
}

#[track_caller]
fn assert_shows(book: &Workbook, code: &str) {
    for row in 1..=ROWS {
        let shown = book.cell(SHEET, pos(&format!("B{row}"))).text;
        assert_eq!(shown, code, "B{row}");
    }
}

// What the file holds of each cell of column B, past its reference.
fn stored_column_b(path: &Path) -> Vec<String> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut sheet = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut sheet)
        .unwrap();
    let cells: Vec<String> = sheet
        .split("<c r=\"B")
        .skip(1)
        .map(|cell| cell.split("</c>").next().unwrap().to_string())
        .collect();
    assert_eq!(cells.len(), 400);
    cells
}

// Fills column B, saves it into its file and as a whole new one, and gives `check` what each file
// holds. Both show `code` in every cell again, whatever reads them.
#[track_caller]
fn assert_error_kept(formula: &str, code: &str, check: impl Fn(&[String])) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("edited.xlsx");
    let mut book = opened(&path);
    fill_column_b(&mut book, formula);
    assert_shows(&book, code);

    let whole = dir.path().join("whole.xlsx");
    std::fs::write(&whole, book.to_xlsx().unwrap()).unwrap();
    let is_shared = |cell: &String| cell.contains("t=\"shared\"");
    assert!(stored_column_b(&whole).iter().all(is_shared));
    let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(!snapshot.dropped().contains(&Unsupported::ErrorValues));
    save_xlsx(snapshot).unwrap();
    for file in [&path, &whole] {
        check(&stored_column_b(file));
        for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
            let reopened = open_xlsx_with(file, reader).unwrap().workbook;
            assert_one_formula(&reopened);
            assert_shows(&reopened, code);
        }
    }
}

#[test]
fn an_error_excel_lacks_is_saved_with_no_value_in_every_cell_of_a_filled_column() {
    for (formula, code) in [
        ("=SUM(A1,Guess)", "#N/IMPL!"),
        ("=SUM(A1,Circle)", "#CIRC!"),
    ] {
        assert_error_kept(formula, code, |cells| {
            for (row, cell) in (1..).zip(cells) {
                assert!(!cell.contains("<v"), "{formula}, B{row}: {cell}");
            }
        });
    }
}

#[test]
fn an_error_excel_has_keeps_its_code_in_a_formula_with_a_name() {
    assert_error_kept("=A1/Zero", "#DIV/0!", |cells| {
        for (row, cell) in (1..).zip(cells) {
            assert!(cell.contains("t=\"e\""), "B{row}: {cell}");
            assert!(cell.contains("<v>#DIV/0!</v>"), "B{row}: {cell}");
        }
    });
}

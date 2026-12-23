// A name of a range is read as the range it points at: a plain formula of a file takes one cell
// of it where Excel does, and a typed one keeps it whole when the file is opened again.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read};

use rust_xlsxwriter::{Formula, Workbook as Source};
use zenkai_engine::{Engine, Workbook, XlsxReader, open_xlsx_with};
use zenkai_types::{CellPos, ColIdx, RowIdx, SheetId};

const SHEET: SheetId = SheetId(0);
const READERS: [XlsxReader; 2] = [XlsxReader::IronCalc, XlsxReader::Fast];
const NAMES: [(&str, &str); 5] = [
    ("rates", "=Sheet1!$A$1:$A$3"),
    ("kinds", "=Sheet1!$B$1:$B$3"),
    ("whole", "=Sheet1!$A:$A"),
    ("rate", "=Sheet1!$A$2"),
    ("quoted", "='My data'!$A$1:$A$3"),
];

struct Case {
    // As Excel shows the plain formula, which the file holds without the `@`.
    shown: &'static str,
    plain: &'static str,
    typed: &'static str,
    is_array: bool,
}

// In row 2, over 1, 2 and 3; x, y and x; and 10, 20 and 30 in the other sheet.
const CASES: [Case; 6] = [
    Case {
        shown: "SUM(@rates*2)",
        plain: "4",
        typed: "12",
        is_array: true,
    },
    Case {
        shown: "SUM((@kinds=\"x\")*1)",
        plain: "0",
        typed: "2",
        is_array: true,
    },
    Case {
        shown: "MAX(@quoted-@rates)",
        plain: "18",
        typed: "27",
        is_array: true,
    },
    Case {
        shown: "SUM(rates)",
        plain: "6",
        typed: "6",
        is_array: false,
    },
    Case {
        shown: "SUM(whole)",
        plain: "6",
        typed: "6",
        is_array: false,
    },
    Case {
        shown: "SUM(rate*2)",
        plain: "4",
        typed: "4",
        is_array: false,
    },
];
const PLAIN_COLUMN: u16 = 4;
const TYPED_COLUMN: u16 = 14;

fn cell(first_column: u16, index: u16) -> CellPos {
    CellPos::new(
        RowIdx::new(1).unwrap(),
        ColIdx::new(first_column + index).unwrap(),
    )
}

fn source() -> Vec<u8> {
    let mut source = Source::new();
    for (name, address) in NAMES {
        source.define_name(name, address).unwrap();
    }
    let sheet = source.add_worksheet();
    for (row, (rate, kind)) in (0..).zip([(1.0, "x"), (2.0, "y"), (3.0, "x")]) {
        sheet.write_number(row, 0, rate).unwrap();
        sheet.write_string(row, 1, kind).unwrap();
    }
    for (index, case) in (0..).zip(&CASES) {
        let formula = Formula::new(format!("={}", case.shown.replace('@', "")));
        sheet
            .write_formula(1, PLAIN_COLUMN + index, formula.set_result(case.plain))
            .unwrap();
    }
    let other = source.add_worksheet().set_name("My data").unwrap();
    for (row, amount) in (0..).zip([10.0, 20.0, 30.0]) {
        other.write_number(row, 0, amount).unwrap();
    }
    source.save_to_buffer().unwrap()
}

fn check(book: &Workbook, when: &str) {
    for (index, case) in (0..).zip(&CASES) {
        let plain = cell(PLAIN_COLUMN, index);
        let typed = cell(TYPED_COLUMN, index);
        assert_eq!(book.input(SHEET, plain), format!("={}", case.shown));
        assert_eq!(
            book.cell(SHEET, plain).text,
            case.plain,
            "{when}: {}",
            case.shown
        );
        let formula = format!("={}", case.shown.replace('@', ""));
        assert_eq!(book.input(SHEET, typed), formula);
        assert_eq!(
            book.cell(SHEET, typed).text,
            case.typed,
            "{when}: {formula}"
        );
    }
}

fn recalculate(book: &mut Workbook) {
    for (cell, value) in [("A1", "1"), ("A2", "2"), ("B1", "x"), ("B2", "y")] {
        let at = CellPos::parse_a1(cell).unwrap();
        book.set_input(SHEET, at, "0").unwrap();
        book.set_input(SHEET, at, value).unwrap();
    }
}

fn saved_arrays(bytes: &[u8]) -> usize {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut xml = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml.matches("t=\"array\"").count()
}

#[test]
fn formulas_over_names_are_read_as_over_their_ranges() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("names.xlsx");
    let saved = dir.path().join("saved.xlsx");
    std::fs::write(&path, source()).unwrap();
    for reader in READERS {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        for (index, case) in (0..).zip(&CASES) {
            let formula = format!("={}", case.shown.replace('@', ""));
            book.set_input(SHEET, cell(TYPED_COLUMN, index), &formula)
                .unwrap();
        }
        recalculate(&mut book);
        check(&book, "typed");
        let bytes = book.to_xlsx().unwrap();
        let arrays = CASES.iter().filter(|case| case.is_array).count();
        assert_eq!(saved_arrays(&bytes), arrays);
        std::fs::write(&saved, bytes).unwrap();
        let mut reopened = open_xlsx_with(&saved, reader).unwrap().workbook;
        check(&reopened, "reopened");
        recalculate(&mut reopened);
        check(&reopened, "reopened and recalculated");
    }
}

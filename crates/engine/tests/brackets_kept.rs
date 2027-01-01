// Spec: the brackets typed in a formula, and the lack of them, come back from a saved file with
// the same text and the same value.
#![allow(clippy::unwrap_used)]

use zenkai_engine::{Engine, SaveTarget, Workbook, XlsxReader, open_xlsx_with, save_xlsx};
use zenkai_types::{CellPos, RowIdx, SheetId};

const SHEET: SheetId = SheetId(0);

const FORMULAS: [(&str, f64); 20] = [
    ("=1^1^1+B1", 1.0),
    ("=1^(1^1)+B1", 1.0),
    ("=(1^1)^1+B1", 1.0),
    ("=2^3^2+B1", 64.0),
    ("=2^(3^2)+B1", 512.0),
    ("=(2^3)^2+B1", 64.0),
    ("=-1^2+B1", 1.0),
    ("=(-1)^2+B1", 1.0),
    ("=-(1^2)+B1", -1.0),
    ("=0-1^2+B1", -1.0),
    ("=-2^3^2+B1", 64.0),
    ("=2^-1^2+B1", 0.25),
    ("=2^3^2%+B1", 1.0424658),
    ("=1-(1-1)+B1", 1.0),
    ("=1-1-1+B1", -1.0),
    ("=(1-1)-1+B1", -1.0),
    ("=1/(1/1)+B1", 1.0),
    ("=8/(4/2)+B1", 4.0),
    ("=8/4/2+B1", 1.0),
    ("=5-(3+1)+B1", 1.0),
];

fn cell_of(index: usize) -> CellPos {
    CellPos::new(
        RowIdx::clamped(i64::try_from(index).unwrap()),
        CellPos::default().col,
    )
}

fn b1() -> CellPos {
    CellPos::parse_a1("B1").unwrap()
}

fn assert_kept(book: &Workbook, in_b1: f64) {
    for (index, (formula, value)) in FORMULAS.iter().enumerate() {
        let cell = cell_of(index);
        assert_eq!(&book.input(SHEET, cell), formula);
        let shown: f64 = book.cell(SHEET, cell).text.parse().unwrap();
        assert!(
            (shown - value - in_b1).abs() < 1e-5,
            "{formula} gives {shown}, not {value} and {in_b1}"
        );
    }
}

#[test]
fn the_brackets_of_a_formula_keep_its_value_in_a_saved_file() {
    let mut book = Workbook::new_empty().unwrap();
    for (index, (formula, _)) in FORMULAS.iter().enumerate() {
        book.set_input(SHEET, cell_of(index), formula).unwrap();
    }
    book.set_input(SHEET, b1(), "0").unwrap();
    assert_kept(&book, 0.0);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("book.xlsx");
    save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut opened = open_xlsx_with(&path, reader).unwrap();
        assert_eq!(opened.fallback, None);
        assert_kept(&opened.workbook, 0.0);
        // The values above are those of the file; these are of the formulas read from it.
        opened.workbook.set_input(SHEET, b1(), "10").unwrap();
        assert_kept(&opened.workbook, 10.0);
    }
}

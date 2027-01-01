// A formula a command takes to where it reads past the last row or the last column holds #REF!
// there, as it does before the first ones, in the workbook and in the file.
#![allow(clippy::unwrap_used)]

use zenkai_engine::{
    Blanks, Engine, EngineError, FillMode, HeaderRow, Orientation, PasteContent, Workbook,
    open_xlsx,
};
use zenkai_types::{CellPos, Range, SheetId};

const SHEET: SheetId = SheetId(0);

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

fn reopened(book: &Workbook) -> Workbook {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    std::fs::write(&path, book.to_xlsx().unwrap()).unwrap();
    open_xlsx(&path).unwrap().workbook
}

// `typed` are cells and their texts, `expected` the cells `edit` changes and what they hold after
// it.
fn assert_edit(
    typed: &[(&str, &str)],
    edit: impl FnOnce(&mut Workbook) -> Result<(), EngineError>,
    expected: &[(&str, &str)],
) {
    let mut book = Workbook::new_empty().unwrap();
    book.add_sheet().unwrap();
    for (cell, text) in typed {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    let inputs = |book: &Workbook| -> Vec<String> {
        expected
            .iter()
            .map(|(cell, _)| book.input(SHEET, at(cell)))
            .collect()
    };
    let before = inputs(&book);
    let texts: Vec<&str> = expected.iter().map(|(_, text)| *text).collect();
    edit(&mut book).unwrap();
    assert_eq!(inputs(&book), texts);
    for (cell, text) in expected.iter().filter(|(_, text)| text.contains("#REF!")) {
        assert_eq!(book.cell(SHEET, at(cell)).text, "#REF!", "{cell} {text}");
    }
    assert_eq!(inputs(&reopened(&book)), texts);
    book.undo().unwrap();
    assert_eq!(inputs(&book), before);
    book.redo().unwrap();
    assert_eq!(inputs(&book), texts);
}

// One row, or one column, before the last one, reading the last one.
const LAST_ROW: [(&str, &str); 1] = [("B1048575", "=C1048576+1")];
const LAST_COLUMN: [(&str, &str); 1] = [("XFC1", "=XFD2+1")];
const PAST_ROW: [(&str, &str); 1] = [("B1048576", "=#REF!+1")];
const PAST_COLUMN: [(&str, &str); 1] = [("XFD1", "=#REF!+1")];

#[test]
fn a_sort() {
    assert_edit(
        &[
            ("A1048575", "2"),
            ("A1048576", "1"),
            ("B1048575", "=C1048576"),
        ],
        |book| book.sort(SHEET, range("A1048575:B1048576"), at("A1").col, false),
        &[
            ("A1048575", "1"),
            ("B1048575", ""),
            ("A1048576", "2"),
            ("B1048576", "=#REF!"),
        ],
    );
}

// As measured in Excel, where a copy behaves otherwise: the part of a range that is left on the
// sheet stays, and a reference with the name of a sheet goes on reading the cells it read.
#[test]
fn a_sorted_range() {
    assert_edit(
        &[
            ("A1048575", "2"),
            ("A1048576", "1"),
            ("B1048575", "=SUM(C1048575:C1048576)"),
        ],
        |book| book.sort(SHEET, range("A1048575:B1048576"), at("A1").col, false),
        &[("B1048575", ""), ("B1048576", "=SUM(C1048576:C1048576)")],
    );
    assert_edit(
        &[("A1", "3"), ("A2", "2"), ("A3", "1"), ("B3", "=SUM(C1:C2)")],
        |book| book.sort(SHEET, range("A1:B3"), at("A1").col, false),
        &[("B1", "=SUM(#REF!)"), ("B3", "")],
    );
    for (typed, sorted) in [
        ("=SUM(C1:C2)", "=SUM(C1:C1)"),
        ("=SUM(C1:C$5)", "=SUM(C1:C$5)"),
        ("=SUM(C$1:C1)", "=SUM(C$1:C1)"),
        ("=SUM(C$5:C1)", "=SUM(C1:C$5)"),
        ("=SUM(C:C)", "=SUM(C:C)"),
        ("=SUM(Sheet2!C1:C2)", "=SUM(Sheet2!C1:C2)"),
        ("=SUM(Sheet2!C1)", "=SUM(Sheet2!C1)"),
        ("=SUM(Sheet1!C1:C2)", "=SUM(Sheet1!C1:C2)"),
    ] {
        assert_edit(
            &[("A1", "2"), ("A2", "1"), ("B2", typed)],
            |book| book.sort(SHEET, range("A1:B2"), at("A1").col, false),
            &[("B1", sorted), ("B2", "")],
        );
    }
}

// Its rows only go up, so only the first row can be passed.
#[test]
fn remove_duplicates() {
    let remove = |area: &'static str| {
        move |book: &mut Workbook| {
            book.remove_duplicate_rows(SHEET, range(area), HeaderRow::Absent, &[at("A1").col])
                .map(|_| ())
        }
    };
    assert_edit(
        &[("A1", "1"), ("A2", "1"), ("A3", "2"), ("B3", "=C1+1")],
        remove("A1:B3"),
        &[("B2", "=#REF!+1"), ("B3", "")],
    );
    assert_edit(
        &[
            ("A1048574", "1"),
            ("A1048575", "1"),
            ("A1048576", "2"),
            ("B1048576", "=C1048576+1"),
        ],
        remove("A1048574:B1048576"),
        &[("B1048575", "=C1048575+1"), ("B1048576", "")],
    );
}

#[test]
fn a_copied_cell() {
    let paste = |from: &'static str, to: &'static str| {
        move |book: &mut Workbook| {
            let copied = book.copy(SHEET, range(from))?;
            book.paste(SHEET, at(to), &copied, false)
        }
    };
    assert_edit(&LAST_ROW, paste("B1048575", "B1048576"), &PAST_ROW);
    assert_edit(&LAST_COLUMN, paste("XFC1", "XFD1"), &PAST_COLUMN);
}

// As measured in Excel, which keeps no half of a range.
#[test]
fn a_copied_range() {
    for (from, typed, to, lost) in [
        ("B2", "=SUM(A$1:C1)", "B1", "=SUM(#REF!)"),
        ("B2", "=SUM(Sheet1!A1:C2)+1", "B1", "=SUM(#REF!)+1"),
        ("B1048575", "=SUM(A$1:C1048576)", "B1048576", "=SUM(#REF!)"),
        ("XFC1", "=SUM(XFC2:XFD2)", "XFD1", "=SUM(#REF!)"),
    ] {
        assert_edit(
            &[(from, typed)],
            |book| {
                let copied = book.copy(SHEET, range(from))?;
                book.paste(SHEET, at(to), &copied, false)
            },
            &[(to, lost)],
        );
    }
}

#[test]
fn paste_special() {
    let paste = |from: &'static str, to: &'static str, orientation| {
        move |book: &mut Workbook| {
            let copied = book.copy(SHEET, range(from))?;
            let (content, blanks) = (PasteContent::Formulas, Blanks::Paste);
            book.paste_special(SHEET, range(to), &copied, content, orientation, blanks)
                .map(|_| ())
        }
    };
    let as_copied = Orientation::AsCopied;
    assert_edit(
        &LAST_ROW,
        paste("B1048575", "B1048576", as_copied),
        &PAST_ROW,
    );
    assert_edit(&LAST_COLUMN, paste("XFC1", "XFD1", as_copied), &PAST_COLUMN);
    // Turned over, a cell to the right is one below, and one below is to the right.
    let transposed = Orientation::Transposed;
    assert_edit(
        &[("A1", "=B1+1")],
        paste("A1", "B1048576", transposed),
        &PAST_ROW,
    );
    assert_edit(
        &[("A1", "=A2+1")],
        paste("A1", "XFD1", transposed),
        &PAST_COLUMN,
    );
}

// Excel leaves a cut formula reading the cells it read.
#[test]
fn a_cut_cell() {
    assert_edit(
        &LAST_ROW,
        |book| {
            let cut = book.copy(SHEET, range("B1048575"))?;
            book.paste(SHEET, at("B1048576"), &cut, true)
        },
        &[("B1048575", ""), ("B1048576", "=C1048576+1")],
    );
}

#[test]
fn fill_down_and_right() {
    let rows = range("B1048575:B1048576");
    assert_edit(&LAST_ROW, |book| book.fill(SHEET, rows, true), &PAST_ROW);
    let columns = range("XFC1:XFD1");
    assert_edit(
        &LAST_COLUMN,
        |book| book.fill(SHEET, columns, false),
        &PAST_COLUMN,
    );
}

#[test]
fn the_fill_handle() {
    let extend = |from: &'static str, over: &'static str| {
        move |book: &mut Workbook| book.extend(SHEET, range(from), range(over), FillMode::Auto)
    };
    assert_edit(
        &LAST_ROW,
        extend("B1048575", "B1048575:B1048576"),
        &PAST_ROW,
    );
    assert_edit(&LAST_COLUMN, extend("XFC1", "XFC1:XFD1"), &PAST_COLUMN);
}

#[test]
fn one_formula_entered_in_a_selection() {
    let enter = |over: &'static str, text: &'static str| {
        move |book: &mut Workbook| book.fill_with(SHEET, range(over).start, text, range(over))
    };
    assert_edit(
        &[],
        enter("B1048575:B1048576", "=C1048576+1"),
        &[LAST_ROW, PAST_ROW].concat(),
    );
    assert_edit(
        &[],
        enter("XFC1:XFD1", "=XFD2+1"),
        &[LAST_COLUMN, PAST_COLUMN].concat(),
    );
}

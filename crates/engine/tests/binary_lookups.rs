// Spec: the searches that halve a range give the answers of Excel 16 (measured, #1093) over repeats,
// blanks and values out of order, as typed and after an edit and its undo.
#![allow(clippy::unwrap_used)]

use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, SheetId};

const SHEET: SheetId = SheetId(0);

const CELLS: [(&str, &str); 17] = [
    ("E1", "3"),
    ("E2", "3"),
    ("E3", "5"),
    ("F1", "5"),
    ("F2", "3"),
    ("F3", "3"),
    ("G1", "1"),
    ("G2", "3"),
    ("G4", "3"),
    ("G5", "3"),
    ("G6", "5"),
    ("G7", "6"),
    ("H1", "1"),
    ("H2", "9"),
    ("H3", "2"),
    ("H4", "8"),
    ("H5", "3"),
];

// Z1 and column W are blank. `#` stands for each match mode: -1, 0 and 1.
const ANSWERS: [(&str, &str); 9] = [
    ("XMATCH(Z1,W:W,#,2)", "1"),
    ("XMATCH(Z1,W:W,#,-2)", "1048576"),
    ("XMATCH(3,E1:E3,#,2)", "1"),
    ("XMATCH(3,F1:F3,#,-2)", "3"),
    ("XMATCH(3,G1:G7,#,2)", "2"),
    ("ROW(XLOOKUP(3,G1:G7,G1:G7,,#,2))", "2"),
    ("MATCH(4,H1:H5)", "3"),
    ("MATCH(4,H1:H500)", "5"),
    ("MATCH(4,H:H)", "1"),
];

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn mismatches(book: &Workbook, when: &str) -> Vec<String> {
    let mut mismatches = Vec::new();
    for (row, (formula, expected)) in (1..).zip(ANSWERS) {
        for column in ["A", "B", "C"] {
            let shown = book.cell(SHEET, at(&format!("{column}{row}"))).text;
            if shown != expected {
                mismatches.push(format!(
                    "{when}, {column}: {formula} is {shown}, not {expected}"
                ));
            }
        }
    }
    mismatches
}

#[test]
fn a_binary_search_answers_as_excel_does() {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, value) in CELLS {
        book.set_input(SHEET, at(cell), value).unwrap();
    }
    for (row, (formula, _)) in (1..).zip(ANSWERS) {
        for (column, mode) in [("A", "-1"), ("B", "0"), ("C", "1")] {
            let formula = format!("={}", formula.replace('#', mode));
            book.set_input(SHEET, at(&format!("{column}{row}")), &formula)
                .unwrap();
        }
    }
    let mut found = mismatches(&book, "typed");
    // The last used row goes from 9 to 500, which a whole column does not notice.
    book.set_input(SHEET, at("R500"), "1").unwrap();
    found.extend(mismatches(&book, "after R500"));
    book.undo().unwrap();
    found.extend(mismatches(&book, "undone"));
    assert!(found.is_empty(), "{}", found.join("\n"));
}

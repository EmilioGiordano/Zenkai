// Spec: a saved file names a table only while it holds it. What reads a table that an undo
// brought back after a save left it out is written as the cells it covers now (#955), unless the
// save writes every part, and the table with them (#1186).
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::io::Read;
use std::path::Path;

use rust_xlsxwriter::{Formula, Note, Table, TableColumn, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Unsupported, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, RowIdx, SheetId};

const DRAWN: SheetId = SheetId(0);
const PLAIN: SheetId = SheetId(1);
const DRAWN_PART: &str = "xl/worksheets/sheet1.xml";
const DRAWN_RELS: &str = "xl/worksheets/_rels/sheet1.xml.rels";
const PLAIN_PART: &str = "xl/worksheets/sheet2.xml";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Beside {
    Nothing,
    FirstTable,
    FirstTableAndNote,
}

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

fn row(index: u32) -> RowIdx {
    RowIdx::new(index).unwrap()
}

fn table(name: &str, quantity: &str) -> Table {
    let columns = ["Item", quantity].map(|header| TableColumn::new().set_header(header));
    Table::new().set_name(name).set_columns(&columns)
}

// Drawn holds First over A1:B4, with 1, 2 and 3, and Second over A10:B13, with 4, 5 and 6. Both
// sheets sum Second, and Plain also First and what the name `sold` reads.
fn opened(path: &Path, beside: Beside, sold: &str) -> Workbook {
    let mut source = Source::new();
    let drawn = source.add_worksheet().set_name("Drawn").unwrap();
    for (index, value) in [
        (1, 1.0),
        (2, 2.0),
        (3, 3.0),
        (10, 4.0),
        (11, 5.0),
        (12, 6.0),
    ] {
        drawn.write_string(index, 0, "x").unwrap();
        drawn.write_number(index, 1, value).unwrap();
    }
    if beside != Beside::Nothing {
        drawn.add_table(0, 0, 3, 1, &table("First", "Q1")).unwrap();
    }
    drawn
        .add_table(9, 0, 12, 1, &table("Second", "Q2"))
        .unwrap();
    if beside == Beside::FirstTableAndNote {
        drawn.insert_note(0, 5, &Note::new("beside")).unwrap();
    }
    let of_second = || Formula::new("=SUM(Second[Q2])").set_result("15");
    drawn.write_formula(0, 3, of_second()).unwrap();
    let plain = source.add_worksheet().set_name("Plain").unwrap();
    plain.write_formula(0, 1, of_second()).unwrap();
    if beside != Beside::Nothing {
        let of_first = Formula::new("=SUM(First[Q1])").set_result("6");
        plain.write_formula(1, 1, of_first).unwrap();
    }
    let of_name = Formula::new("=SUM(sold)").set_result("15");
    plain.write_formula(2, 1, of_name).unwrap();
    source.define_name("sold", &format!("={sold}")).unwrap();
    source.save(path).unwrap();
    open_xlsx(path).unwrap().workbook
}

const SOLD_AS_CELLS: &str = "Drawn!$B$11:$B$13";

fn part(path: &Path, name: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn save_to(book: &Workbook, path: &Path, target: SaveTarget) -> Vec<Unsupported> {
    let snapshot = book.save_snapshot(path, target).unwrap();
    let dropped = snapshot.dropped().to_vec();
    save_xlsx(snapshot).unwrap();
    dropped
}

fn save(book: &Workbook, path: &Path) -> Vec<Unsupported> {
    save_to(book, path, SaveTarget::Document)
}

fn assert_formula(path: &Path, sheet: &str, cell: &str, formula: &str, value: &str) {
    let xml = part(path, sheet);
    let start = xml.find(&format!("<c r=\"{cell}\"")).unwrap();
    let element = &xml[start..start + xml[start..].find("</c>").unwrap()];
    assert!(element.contains(&format!("<f>{formula}</f>")), "{element}");
    assert!(element.contains(&format!("<v>{value}</v>")), "{element}");
}

fn assert_opens_with_the_values(path: &Path) {
    let reopened = open_xlsx(path).unwrap().workbook;
    assert_eq!(reopened.cell(DRAWN, at("D1")).text, "15");
    for cell in ["B1", "B3"] {
        assert_eq!(reopened.cell(PLAIN, at(cell)).text, "15", "{cell}");
    }
}

// Both formulas over Second read its cells, `rows` of column B, and nothing names the table.
fn assert_second_as_cells(path: &Path, rows: (u32, u32)) {
    let cells = format!("$B${}:$B${}", rows.0, rows.1);
    assert_formula(path, DRAWN_PART, "D1", &format!("SUM({cells})"), "15");
    assert_formula(path, PLAIN_PART, "B1", &format!("SUM(Drawn!{cells})"), "15");
    for name in [DRAWN_PART, PLAIN_PART, "xl/workbook.xml"] {
        let xml = part(path, name);
        assert!(!xml.contains("Second["), "{name}: {xml}");
    }
    assert_opens_with_the_values(path);
}

// The file holds First, by its name, and lost Second.
fn assert_only_first_is_linked(path: &Path) {
    let rels = part(path, DRAWN_RELS);
    assert!(rels.contains("tables/table1.xml"), "{rels}");
    assert!(!rels.contains("tables/table2.xml"), "{rels}");
    assert_formula(path, PLAIN_PART, "B2", "SUM(First[Q1])", "6");
}

fn assert_second_by_name(path: &Path) {
    assert_formula(path, DRAWN_PART, "D1", "SUM(Second[Q2])", "15");
    assert_formula(path, PLAIN_PART, "B1", "SUM(Second[Q2])", "15");
    let rels = part(path, DRAWN_RELS);
    assert!(rels.contains("tables/table2.xml"), "{rels}");
    assert_opens_with_the_values(path);
}

fn delete_header_of_second(book: &mut Workbook) {
    book.delete_rows(DRAWN, row(9), 1).unwrap();
}

fn assert_shown_by_name(book: &Workbook) {
    assert_eq!(book.input(DRAWN, at("D1")), "=SUM(Second[Q2])");
    assert_eq!(book.input(PLAIN, at("B1")), "=SUM(Second[Q2])");
    assert_eq!(book.cell(PLAIN, at("B1")).text, "15");
}

#[test]
fn a_table_an_undo_brings_back_after_a_save_is_written_as_its_cells() {
    for beside in [Beside::FirstTable, Beside::FirstTableAndNote] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = opened(&path, beside, SOLD_AS_CELLS);
        delete_header_of_second(&mut book);
        assert_eq!(save(&book, &path), [Unsupported::Tables], "{beside:?}");
        assert_second_as_cells(&path, (10, 12));
        assert_only_first_is_linked(&path);

        book.undo().unwrap();
        assert_shown_by_name(&book);
        assert_eq!(save(&book, &path), [Unsupported::Tables], "{beside:?}");
        assert_second_as_cells(&path, (11, 13));
        assert_only_first_is_linked(&path);
        assert_shown_by_name(&book);
    }
}

#[test]
fn later_saves_keep_writing_the_cells_of_a_table_the_file_lost() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path, Beside::FirstTable, SOLD_AS_CELLS);
    delete_header_of_second(&mut book);
    save(&book, &path);
    book.undo().unwrap();
    save(&book, &path);

    // Nothing changed, so the parts are copied.
    let written = part(&path, PLAIN_PART);
    assert_eq!(save(&book, &path), []);
    assert_eq!(part(&path, PLAIN_PART), written);
    assert_second_as_cells(&path, (11, 13));

    // Only the rows around the new cell are written again, and then those of the formula.
    for cell in ["D60", "D1"] {
        book.set_input(PLAIN, at(cell), "7").unwrap();
        save(&book, &path);
        assert_second_as_cells(&path, (11, 13));
        assert_only_first_is_linked(&path);
    }

    // Between the tables: the formulas keep their text and the cells they read move.
    book.insert_rows(DRAWN, row(5), 1).unwrap();
    save(&book, &path);
    assert_second_as_cells(&path, (12, 14));
    assert_only_first_is_linked(&path);
    book.undo().unwrap();
    save(&book, &path);
    assert_second_as_cells(&path, (11, 13));
    assert_only_first_is_linked(&path);
    assert_shown_by_name(&book);
}

#[test]
fn a_table_that_goes_and_comes_back_between_saves_is_always_written_as_its_cells() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path, Beside::FirstTable, SOLD_AS_CELLS);
    delete_header_of_second(&mut book);
    save(&book, &path);
    for _ in 0..2 {
        book.undo().unwrap();
        save(&book, &path);
        assert_second_as_cells(&path, (11, 13));
        assert_only_first_is_linked(&path);
        book.redo().unwrap();
        save(&book, &path);
        assert_second_as_cells(&path, (10, 12));
        assert_only_first_is_linked(&path);
    }
}

#[test]
fn an_undo_before_any_save_keeps_the_table_and_its_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path, Beside::FirstTable, "Second[Q2]");
    delete_header_of_second(&mut book);
    book.undo().unwrap();
    assert_eq!(save(&book, &path), []);
    assert_second_by_name(&path);
    assert_formula(&path, PLAIN_PART, "B2", "SUM(First[Q1])", "6");
    assert!(part(&path, "xl/workbook.xml").contains(">Second[Q2]<"));

    book.redo().unwrap();
    assert_eq!(save(&book, &path), [Unsupported::Tables]);
    assert_second_as_cells(&path, (10, 12));
    assert_only_first_is_linked(&path);
}

#[test]
fn a_save_as_after_the_undo_writes_the_cells_of_the_table_the_file_lost() {
    for target in [SaveTarget::Document, SaveTarget::Copy] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = opened(&path, Beside::FirstTable, SOLD_AS_CELLS);
        delete_header_of_second(&mut book);
        save(&book, &path);
        book.undo().unwrap();
        let other = dir.path().join("other.xlsx");
        save_to(&book, &other, target);
        assert_second_as_cells(&other, (11, 13));
        assert_only_first_is_linked(&other);
    }
}

// Another kind of file than the one opened, so the first save writes every part.
#[test]
fn a_whole_save_after_the_undo_writes_both_tables() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("book.xlsx");
    let mut book = opened(&source, Beside::FirstTable, "Second[Q2]");
    let path = dir.path().join("whole.xlsm");
    delete_header_of_second(&mut book);
    save(&book, &path);
    assert_second_as_cells(&path, (10, 12));
    book.undo().unwrap();
    for _ in 0..2 {
        assert_eq!(save(&book, &path), []);
        assert_second_by_name(&path);
        assert_formula(&path, PLAIN_PART, "B2", "SUM(First[Q1])", "6");
    }
}

#[test]
fn a_name_that_reads_a_table_the_file_lost_is_written_as_its_cells() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path, Beside::FirstTable, "Second[Q2]");
    let assert_sold = |cells: &str| {
        let xml = part(&path, "xl/workbook.xml");
        assert!(xml.contains(&format!(">{cells}</definedName>")), "{xml}");
    };
    delete_header_of_second(&mut book);
    save(&book, &path);
    assert_sold("Drawn!$B$10:$B$12");
    assert_second_as_cells(&path, (10, 12));

    book.undo().unwrap();
    let dropped = save(&book, &path);
    assert!(dropped.contains(&Unsupported::Tables), "{dropped:?}");
    assert_sold(SOLD_AS_CELLS);
    assert_second_as_cells(&path, (11, 13));

    // The text of the name stays, and the cells it reads move.
    book.insert_rows(DRAWN, row(5), 1).unwrap();
    save(&book, &path);
    assert_sold("Drawn!$B$12:$B$14");
    assert_second_as_cells(&path, (12, 14));
    assert_shown_by_name(&book);
}

#[test]
fn the_only_table_of_a_sheet_is_written_as_its_cells_once_the_file_lost_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path, Beside::Nothing, SOLD_AS_CELLS);
    delete_header_of_second(&mut book);
    assert_eq!(save(&book, &path), [Unsupported::Tables]);
    assert_second_as_cells(&path, (10, 12));
    book.undo().unwrap();
    assert_eq!(save(&book, &path), [Unsupported::Tables]);
    assert_second_as_cells(&path, (11, 13));
    assert_eq!(save(&book, &path), []);
    assert_second_as_cells(&path, (11, 13));
    assert_shown_by_name(&book);
}

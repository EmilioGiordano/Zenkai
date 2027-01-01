// Spec: a table a save left out because a header did not name its column goes back into the file
// with the save after the header does (#1164). One that was deleted does not (#955).
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::collections::BTreeSet;
use std::io::Read;
use std::path::Path;

use rust_xlsxwriter::{Formula, Note, Table, TableColumn, Workbook as Source, Worksheet};
use zenkai_engine::{Engine, SaveTarget, Unsupported, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, Range, RowIdx, SheetId};

const DATA: SheetId = SheetId(0);
const OTHER: SheetId = SheetId(1);
const DATA_PART: &str = "xl/worksheets/sheet1.xml";
const DATA_RELS: &str = "xl/worksheets/_rels/sheet1.xml.rels";
const OTHER_PART: &str = "xl/worksheets/sheet2.xml";

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

fn table(name: &str) -> Table {
    let columns = ["Name", "Qty"].map(|header| TableColumn::new().set_header(header));
    Table::new().set_name(name).set_columns(&columns)
}

// Data holds Ventas over A1:B4, with 2, 3 and 4 in Qty, and Compras over A10:B13. Data!E1 and
// Other!A1 sum Qty of Ventas.
fn opened(path: &Path) -> Workbook {
    opened_with(path, |_| {})
}

fn opened_with(path: &Path, edit: impl Fn(&mut Worksheet)) -> Workbook {
    let mut source = Source::new();
    let data = source.add_worksheet().set_name("Data").unwrap();
    data.add_table(0, 0, 3, 1, &table("Ventas")).unwrap();
    data.add_table(9, 0, 12, 1, &table("Compras")).unwrap();
    for (row, value) in [(1, 2.0), (2, 3.0), (3, 4.0)] {
        data.write_string(row, 0, "x").unwrap();
        data.write_number(row, 1, value).unwrap();
    }
    let sum = || Formula::new("=SUM(Ventas[Qty])").set_result("9");
    data.write_formula(0, 4, sum()).unwrap();
    edit(data);
    let other = source.add_worksheet().set_name("Other").unwrap();
    other.write_formula(0, 0, sum()).unwrap();
    source.save(path).unwrap();
    open_xlsx(path).unwrap().workbook
}

fn try_part(path: &Path, name: &str) -> Option<String> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    archive
        .by_name(name)
        .ok()?
        .read_to_string(&mut text)
        .unwrap();
    Some(text)
}

fn part(path: &Path, name: &str) -> String {
    try_part(path, name).unwrap()
}

fn save(book: &Workbook, path: &Path) -> Vec<Unsupported> {
    let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    let dropped = snapshot.dropped().to_vec();
    save_xlsx(snapshot).unwrap();
    dropped
}

// Blank headers and rows give no names, so the save leaves the tables of the sheet out.
fn lose_the_table(book: &mut Workbook, path: &Path) {
    book.clear(DATA, Range::parse_a1("A1:B4").unwrap()).unwrap();
    assert_eq!(save(book, path), [Unsupported::Tables]);
    assert_eq!(try_part(path, DATA_RELS), None);
    for name in [DATA_PART, OTHER_PART] {
        let xml = part(path, name);
        assert!(!xml.contains("Ventas["), "{name}: {xml}");
    }
}

fn assert_both_tables(path: &Path) {
    let rels = part(path, DATA_RELS);
    for target in ["tables/table1.xml", "tables/table2.xml"] {
        assert_eq!(rels.matches(target).count(), 1, "{rels}");
    }
    let data = part(path, DATA_PART);
    assert_eq!(data.matches("<tablePart ").count(), 2, "{data}");
    for name in [DATA_PART, OTHER_PART] {
        let xml = part(path, name);
        assert!(xml.contains("<f>SUM(Ventas[Qty])</f>"), "{name}: {xml}");
    }
    let mut reopened = open_xlsx(path).unwrap().workbook;
    assert_eq!(reopened.input(DATA, at("E1")), "=SUM(Ventas[Qty])");
    assert_eq!(reopened.cell(OTHER, at("A1")).text, "9");
    reopened.set_input(DATA, at("B1"), "Units").unwrap();
    assert_eq!(reopened.input(OTHER, at("A1")), "=SUM(Ventas[Units])");
}

#[test]
fn a_table_goes_back_into_the_file_once_its_headers_name_its_columns() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    lose_the_table(&mut book, &path);
    book.undo().unwrap();
    for _ in 0..2 {
        assert_eq!(save(&book, &path), []);
        assert_both_tables(&path);
    }
    book.redo().unwrap();
    assert_eq!(save(&book, &path), [Unsupported::Tables]);
    book.undo().unwrap();
    assert_eq!(save(&book, &path), []);
    assert_both_tables(&path);
}

// Other edits are saved while the file has no table, and more follow once it is back.
#[test]
fn a_table_goes_back_with_what_was_edited_meanwhile() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    lose_the_table(&mut book, &path);
    book.set_input(OTHER, at("D9"), "7").unwrap();
    save(&book, &path);
    assert_eq!(try_part(&path, DATA_RELS), None);
    book.undo().unwrap();
    book.undo().unwrap();
    book.set_input(DATA, at("H1"), "8").unwrap();
    assert_eq!(save(&book, &path), []);
    assert_both_tables(&path);

    book.set_input(DATA, at("B1"), "Units").unwrap();
    assert_eq!(save(&book, &path), []);
    let columns = part(&path, "xl/tables/table1.xml");
    assert!(columns.contains(r#"name="Units""#), "{columns}");
    assert!(part(&path, OTHER_PART).contains("Ventas[Units]"));
}

#[test]
fn a_copy_saved_elsewhere_has_the_table_back_too() {
    for target in [SaveTarget::Document, SaveTarget::Copy] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = opened(&path);
        lose_the_table(&mut book, &path);
        book.undo().unwrap();
        let other = dir.path().join("other.xlsx");
        let snapshot = book.save_snapshot(&other, target).unwrap();
        assert_eq!(snapshot.dropped(), []);
        save_xlsx(snapshot).unwrap();
        assert_both_tables(&other);
    }
}

// A table the file lost by a deletion does not come back with one it lost by a header (#955).
#[test]
fn a_table_deleted_before_stays_out() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    book.delete_rows(DATA, RowIdx::new(9).unwrap(), 1).unwrap();
    assert_eq!(save(&book, &path), [Unsupported::Tables]);
    lose_the_table(&mut book, &path);
    book.undo().unwrap();
    book.undo().unwrap();
    save(&book, &path);
    let rels = part(&path, DATA_RELS);
    assert!(rels.contains("tables/table1.xml"), "{rels}");
    assert!(!rels.contains("tables/table2.xml"), "{rels}");
    let data = part(&path, DATA_PART);
    assert_eq!(data.matches("<tablePart ").count(), 1, "{data}");
    assert!(part(&path, OTHER_PART).contains("<f>SUM(Ventas[Qty])</f>"));
}

// Such a save writes every part, and no table, so it has to tell before it writes.
#[test]
fn a_save_tells_of_the_table_a_name_reads_before_it_loses_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut source = Source::new();
    let data = source.add_worksheet().set_name("Data").unwrap();
    data.add_table(0, 0, 3, 1, &table("Ventas")).unwrap();
    source.define_name("sold", "=Ventas[Qty]").unwrap();
    source.save(&path).unwrap();
    let before = std::fs::read(&path).unwrap();
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.clear(DATA, Range::parse_a1("A1:B4").unwrap()).unwrap();

    let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(snapshot.dropped().contains(&Unsupported::Tables));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    save_xlsx(snapshot).unwrap();
    assert_eq!(try_part(&path, "xl/tables/table1.xml"), None);
    let names = part(&path, "xl/workbook.xml");
    assert!(names.contains(">Data!$B$2:$B$4</definedName>"), "{names}");
}

// The one note of Data, whose links share the part of those of the tables.
fn assert_note(path: &Path, cell: &str, text: &str) {
    let rels = part(path, DATA_RELS);
    let rels = roxmltree::Document::parse(&rels).unwrap();
    let links: Vec<(&str, &str)> = rels
        .root_element()
        .children()
        .map(|link| {
            let kind = link.attribute("Type").unwrap().rsplit('/').next().unwrap();
            (link.attribute("Id").unwrap(), kind)
        })
        .collect();
    let ids: BTreeSet<&str> = links.iter().map(|(id, _)| *id).collect();
    assert_eq!(ids.len(), links.len(), "{links:?}");
    let of_kind = |wanted: &str| {
        let found: Vec<&str> = links
            .iter()
            .filter(|(_, kind)| *kind == wanted)
            .map(|(id, _)| *id)
            .collect();
        found
    };
    assert_eq!(of_kind("comments").len(), 1, "{links:?}");
    let drawing = of_kind("vmlDrawing");
    assert_eq!(drawing.len(), 1, "{links:?}");
    let data = part(path, DATA_PART);
    let expected = format!(r#"<legacyDrawing r:id="{}"/>"#, drawing[0]);
    assert_eq!(data.matches("<legacyDrawing ").count(), 1, "{data}");
    assert!(data.contains(&expected), "{expected}: {data}");
    let notes = open_xlsx(path).unwrap().workbook.cell_notes(DATA).unwrap();
    let notes: Vec<_> = notes.iter().map(|note| (note.at, &*note.text)).collect();
    assert_eq!(notes, [(at(cell), text)]);
}

fn with_note(sheet: &mut Worksheet) {
    let note = Note::new("beside").add_author_prefix(false);
    sheet.insert_note(0, 7, &note).unwrap();
}

#[test]
fn a_table_goes_back_beside_a_note_of_the_sheet() {
    for read in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = match read {
            true => opened_with(&path, with_note),
            false => {
                let mut book = opened(&path);
                book.add_note(DATA, at("H1"), None, "beside").unwrap();
                book
            }
        };
        for _ in 0..2 {
            book.clear(DATA, Range::parse_a1("A1:B4").unwrap()).unwrap();
            assert_eq!(save(&book, &path), [Unsupported::Tables], "{read}");
            assert!(!part(&path, DATA_PART).contains("<tablePart "), "{read}");
            assert_note(&path, "H1", "beside");
            book.undo().unwrap();
            assert_eq!(save(&book, &path), [], "{read}");
            assert_both_tables(&path);
            assert_note(&path, "H1", "beside");
        }

        // The saves after it find the note where this one left it.
        book.insert_rows(DATA, RowIdx::new(0).unwrap(), 1).unwrap();
        assert_eq!(save(&book, &path), [], "{read}");
        assert_note(&path, "H2", "beside");
        book.set_note_text(DATA, at("H2"), "changed").unwrap();
        assert_eq!(save(&book, &path), [], "{read}");
        assert_note(&path, "H2", "changed");
        for _ in 0..2 {
            book.undo().unwrap();
        }
        assert_eq!(save(&book, &path), [], "{read}");
        assert_both_tables(&path);
        assert_note(&path, "H1", "beside");
    }
}

// The file has neither when the undo brings both back.
#[test]
fn a_table_and_a_note_go_back_together() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened_with(&path, with_note);
    let note = Range::parse_a1("H1:H1").unwrap();
    book.delete_notes(DATA, &[note]).unwrap();
    book.clear(DATA, Range::parse_a1("A1:B4").unwrap()).unwrap();
    assert!(save(&book, &path).contains(&Unsupported::Tables));
    for _ in 0..2 {
        book.undo().unwrap();
    }
    for _ in 0..2 {
        assert_eq!(save(&book, &path), []);
        assert_both_tables(&path);
        assert_note(&path, "H1", "beside");
    }
}

// The sheet was read with a note, and the file it goes back into has no part for one.
#[test]
fn a_note_goes_into_the_file_after_its_tables() {
    for added in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = opened_with(&path, with_note);
        let note = Range::parse_a1("H1:H1").unwrap();
        book.delete_notes(DATA, &[note]).unwrap();
        book.clear(DATA, Range::parse_a1("A1:B4").unwrap()).unwrap();
        save(&book, &path);
        book.undo().unwrap();
        save(&book, &path);
        assert_both_tables(&path);
        let (cell, text) = match added {
            true => {
                book.add_note(DATA, at("H2"), None, "new").unwrap();
                ("H2", "new")
            }
            false => {
                book.undo().unwrap();
                ("H1", "beside")
            }
        };
        for _ in 0..2 {
            assert_eq!(save(&book, &path), [], "{added}");
            assert_both_tables(&path);
            assert_note(&path, cell, text);
        }
    }
}

// The file holds the note all along, so nothing is told of it.
#[test]
fn an_undone_edit_of_a_note_beside_linked_tables_is_no_loss() {
    for cell_too in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = opened_with(&path, with_note);
        book.clear(DATA, Range::parse_a1("A1:B4").unwrap()).unwrap();
        save(&book, &path);
        book.undo().unwrap();
        assert_eq!(save(&book, &path), []);
        book.set_note_text(DATA, at("H1"), "changed").unwrap();
        book.undo().unwrap();
        if cell_too {
            book.set_input(DATA, at("J9"), "1").unwrap();
        }
        assert_eq!(save(&book, &path), [], "{cell_too}");
        assert_both_tables(&path);
        assert_note(&path, "H1", "beside");
    }
}

// Only one of the tables goes back: the other was deleted before.
#[test]
fn a_note_stays_beside_the_one_table_that_goes_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened_with(&path, with_note);
    book.delete_rows(DATA, RowIdx::new(9).unwrap(), 1).unwrap();
    save(&book, &path);
    book.clear(DATA, Range::parse_a1("A1:B4").unwrap()).unwrap();
    save(&book, &path);
    for _ in 0..2 {
        book.undo().unwrap();
    }
    save(&book, &path);
    for text in ["changed", "again"] {
        book.set_note_text(DATA, at("H1"), text).unwrap();
        save(&book, &path);
        let data = part(&path, DATA_PART);
        assert_eq!(data.matches("<tablePart ").count(), 1, "{data}");
        assert_note(&path, "H1", text);
    }
}

// Excel keeps a sheet's notes and its tables through a row or column move (#517): each note
// goes to its cell's new place, the table to its new range, and the save writes both.

use std::collections::BTreeSet;
use std::path::Path;

use zenkai_engine::{Engine, Unsupported, Workbook, open_xlsx};
use zenkai_types::{CellPos, ColIdx, RowIdx};

use super::{
    Beside, RELATIONSHIPS, SHEET, SHEET_PART, SHEET_RELS, Saved, Step, TABLE, apply,
    assert_notes_follow, assert_sheet_links, cell, edit_part, entries, labels, part, save,
    write_source, zipped,
};

const OPENED: &str = "K21:M24";
// Above the table, below it, and on its rows to its right.
const NOTES: [(u32, u16); 3] = [(2, 1), (25, 3), (22, 14)];

fn notes() -> Vec<CellPos> {
    NOTES
        .iter()
        .map(|&(row, column)| cell(row, column))
        .collect()
}

const SECOND_TABLE: &str = "xl/tables/table2.xml";

fn opened(dir: &Path) -> Workbook {
    let source = dir.join("source.xlsx");
    write_source(&source, &notes(), true, Beside::Table);
    open_xlsx(&source).unwrap().workbook
}

fn table_ref(bytes: &[u8]) -> String {
    part_ref(bytes, TABLE)
}

fn part_ref(bytes: &[u8], name: &str) -> String {
    let table = part(bytes, name).unwrap();
    let document = roxmltree::Document::parse(&table).unwrap();
    document
        .root_element()
        .attribute("ref")
        .unwrap()
        .to_string()
}

fn referenced_ids(sheet: &str) -> BTreeSet<String> {
    let document = roxmltree::Document::parse(sheet).unwrap();
    document
        .descendants()
        .flat_map(|node| node.attributes())
        .filter(|attribute| attribute.namespace() == Some(RELATIONSHIPS))
        .map(|attribute| attribute.value().to_string())
        .collect()
}

fn declared_kinds(bytes: &[u8]) -> (BTreeSet<String>, BTreeSet<String>) {
    let rels = part(bytes, SHEET_RELS).unwrap();
    let document = roxmltree::Document::parse(&rels).unwrap();
    let mut ids = BTreeSet::new();
    let mut kinds = BTreeSet::new();
    for node in document
        .descendants()
        .filter(|node| node.has_tag_name("Relationship"))
    {
        ids.insert(node.attribute("Id").unwrap().to_string());
        kinds.insert(
            node.attribute("Type")
                .unwrap()
                .rsplit('/')
                .next()
                .unwrap()
                .to_string(),
        );
    }
    (ids, kinds)
}

// The save lost nothing, every note is on its label's cell, the table spans `reference`,
// and the sheet points at both through relationships the file declares.
fn assert_both(saved: &Saved, book: &Workbook, reference: &str) {
    assert!(saved.dropped.is_empty(), "{:?}", saved.dropped);
    assert_notes_follow(&saved.bytes, &labels(book, NOTES.len()), true);
    assert_eq!(table_ref(&saved.bytes), reference);
    let sheet = part(&saved.bytes, SHEET_PART).unwrap();
    assert!(sheet.contains("<legacyDrawing "), "{sheet}");
    assert!(sheet.contains("<tableParts "), "{sheet}");
    let (ids, kinds) = declared_kinds(&saved.bytes);
    assert!(referenced_ids(&sheet).is_subset(&ids), "{sheet}");
    assert_sheet_links(&saved.bytes);
    for kind in ["table", "comments", "vmlDrawing", "threadedComment"] {
        assert!(kinds.contains(kind), "{kind}: {kinds:?}");
    }
}

// Every note is on its label's cell, and the sheet points at nothing but the notes.
fn assert_notes_without_tables(saved: &Saved, book: &Workbook) {
    assert_notes_follow(&saved.bytes, &labels(book, NOTES.len()), true);
    assert_sheet_links(&saved.bytes);
    let (_, kinds) = declared_kinds(&saved.bytes);
    let notes = ["comments", "threadedComment", "vmlDrawing"].map(str::to_string);
    assert_eq!(kinds, BTreeSet::from(notes));
}

// As `assert_both`, in a file that lost the second of two tables.
fn assert_notes_and_first_table(saved: &Saved, book: &Workbook, reference: &str) {
    assert_notes_follow(&saved.bytes, &labels(book, NOTES.len()), true);
    assert_sheet_links(&saved.bytes);
    assert_eq!(table_ref(&saved.bytes), reference);
    let rels = part(&saved.bytes, SHEET_RELS).unwrap();
    assert!(rels.contains("tables/table1.xml"), "{rels}");
    assert!(!rels.contains("tables/table2.xml"), "{rels}");
}

// Each move against where the table spans after it.
const CASES: [(Step, &str); 10] = [
    (Step::InsertRows(0, 2), "K23:M26"),
    (Step::DeleteRows(0, 1), "K20:M23"),
    // Takes the note above the table with its row.
    (Step::DeleteRows(2, 1), "K20:M23"),
    (Step::InsertRows(22, 1), "K21:M25"),
    (Step::InsertColumns(0, 1), "L21:N24"),
    (Step::DeleteColumns(0, 1), "J21:L24"),
    // Takes the note to the right of the table with its column.
    (Step::DeleteColumns(14, 1), "K21:M24"),
    // Inside the table, which keeps the columns that are left and takes the new ones.
    (Step::InsertColumns(11, 1), "K21:N24"),
    (Step::InsertColumns(12, 2), "K21:O24"),
    (Step::DeleteColumns(11, 1), "K21:L24"),
];

#[test]
fn each_move_beside_a_table_carries_the_notes_and_the_table_through_undo_and_redo() {
    for (step, moved_to) in CASES {
        let dir = tempfile::tempdir().unwrap();
        let mut book = opened(dir.path());
        let path = dir.path().join("book.xlsx");
        apply(&mut book, step);
        assert_both(&save(&book, &path), &book, moved_to);
        book.undo().unwrap();
        let back: Vec<Option<CellPos>> = notes().into_iter().map(Some).collect();
        assert_eq!(labels(&book, NOTES.len()), back, "{step:?}");
        assert_both(&save(&book, &path), &book, OPENED);
        book.redo().unwrap();
        assert_both(&save(&book, &path), &book, moved_to);
    }
}

#[test]
fn several_moves_in_one_step_beside_a_table_carry_both_and_undo_as_one() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(dir.path());
    let path = dir.path().join("book.xlsx");
    book.as_one_undo_step(|book| {
        book.insert_rows(SHEET, RowIdx::new(22).unwrap(), 1)?;
        book.insert_columns(SHEET, ColIdx::new(0).unwrap(), 2)?;
        book.delete_rows(SHEET, RowIdx::new(0).unwrap(), 1)
    })
    .unwrap();
    let moved = labels(&book, NOTES.len());
    assert_eq!(
        moved,
        [Some(cell(1, 3)), Some(cell(25, 5)), Some(cell(22, 16))]
    );
    assert_both(&save(&book, &path), &book, "M20:O24");
    book.undo().unwrap();
    assert_both(&save(&book, &path), &book, OPENED);
    book.redo().unwrap();
    assert_eq!(labels(&book, NOTES.len()), moved);
    assert_both(&save(&book, &path), &book, "M20:O24");
}

#[test]
fn a_file_saved_after_a_move_beside_a_table_moves_both_again_once_reopened() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(dir.path());
    let first = dir.path().join("first.xlsx");
    book.insert_rows(SHEET, RowIdx::new(0).unwrap(), 1).unwrap();
    assert_both(&save(&book, &first), &book, "K22:M25");

    let mut reopened = open_xlsx(&first).unwrap().workbook;
    assert_eq!(labels(&reopened, NOTES.len()), labels(&book, NOTES.len()));
    reopened
        .insert_columns(SHEET, ColIdx::new(0).unwrap(), 1)
        .unwrap();
    let second = dir.path().join("second.xlsx");
    assert_both(&save(&reopened, &second), &reopened, "L22:N25");

    let again = open_xlsx(&second).unwrap().workbook;
    assert_eq!(labels(&again, NOTES.len()), labels(&reopened, NOTES.len()));
}

// On both sides of the new column, in the table's own cells.
#[test]
fn notes_on_table_cells_move_with_a_column_inserted_inside_the_table() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.xlsx");
    let path = dir.path().join("book.xlsx");
    let on_the_table = [cell(22, 10), cell(22, 11), cell(23, 12)];
    write_source(&source, &on_the_table, true, Beside::Table);
    let mut book = open_xlsx(&source).unwrap().workbook;
    apply(&mut book, Step::InsertColumns(11, 1));
    let moved = [cell(22, 10), cell(22, 12), cell(23, 13)].map(Some);
    assert_eq!(labels(&book, moved.len()), moved);
    assert_both(&save(&book, &path), &book, "K21:N24");
    let reopened = open_xlsx(&path).unwrap().workbook;
    assert_eq!(labels(&reopened, moved.len()), moved);

    book.undo().unwrap();
    assert_eq!(labels(&book, moved.len()), on_the_table.map(Some));
    assert_both(&save(&book, &path), &book, OPENED);
}

// Zenkai drops a table that loses its header row; the notes stay, on their cells.
#[test]
fn a_deleted_header_row_drops_the_table_and_keeps_the_notes() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(dir.path());
    let path = dir.path().join("book.xlsx");
    let first = [cell(2, 1), cell(25, 3), cell(22, 14)].map(Some);
    let moved = [cell(2, 1), cell(24, 3), cell(21, 14)].map(Some);
    apply(&mut book, Step::DeleteRows(20, 1));
    assert_eq!(labels(&book, NOTES.len()), moved);
    let saved = save(&book, &path);
    assert_eq!(saved.dropped, [Unsupported::Tables]);
    assert_notes_without_tables(&saved, &book);

    // Later saves into the file that lost the table lose nothing more.
    book.set_input(SHEET, cell(0, 0), "edited").unwrap();
    let edited = save(&book, &path);
    assert_eq!(edited.dropped, []);
    assert_notes_without_tables(&edited, &book);
    apply(&mut book, Step::InsertRows(0, 2));
    let shifted = save(&book, &path);
    assert_eq!(shifted.dropped, []);
    assert_notes_without_tables(&shifted, &book);
    let mut reopened = open_xlsx(&path).unwrap().workbook;
    apply(&mut reopened, Step::InsertColumns(0, 1));
    let again = save(&reopened, &dir.path().join("again.xlsx"));
    assert_eq!(again.dropped, []);
    assert_notes_without_tables(&again, &reopened);

    // The insert, the edit and the delete.
    for _ in 0..3 {
        book.undo().unwrap();
    }
    assert_eq!(labels(&book, NOTES.len()), first);
    let undone = save(&book, &path);
    assert_eq!(undone.dropped, [Unsupported::Tables]);
    assert_notes_without_tables(&undone, &book);
    let told = save(&book, &path);
    assert_eq!(told.dropped, []);
    assert_notes_without_tables(&told, &book);
    // The workbook has its table again, and the file does not.
    apply(&mut book, Step::InsertRows(0, 1));
    let shifted = save(&book, &path);
    assert_eq!(shifted.dropped, []);
    assert_notes_without_tables(&shifted, &book);
}

#[test]
fn undo_and_redo_of_a_dropped_table_before_a_save_keep_the_notes() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(dir.path());
    let path = dir.path().join("book.xlsx");
    apply(&mut book, Step::DeleteRows(20, 1));
    book.undo().unwrap();
    assert_both(&save(&book, &path), &book, OPENED);
    book.redo().unwrap();
    let redone = save(&book, &path);
    assert_eq!(redone.dropped, [Unsupported::Tables]);
    assert_notes_without_tables(&redone, &book);
}

// A save that writes every part writes no notes, whatever the file it leaves behind holds.
#[test]
fn a_whole_save_after_a_dropped_table_still_reports_the_notes() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(dir.path());
    apply(&mut book, Step::DeleteRows(20, 1));
    save(&book, &dir.path().join("book.xlsx"));
    let whole = save(&book, &dir.path().join("book.xlsm"));
    assert!(
        whole.dropped.contains(&Unsupported::Comments),
        "{:?}",
        whole.dropped
    );
    assert_eq!(part(&whole.bytes, SHEET_RELS), None);
}

#[test]
fn a_relationships_part_spelled_another_way_keeps_the_notes_of_a_dropped_table() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.xlsx");
    write_source(&source, &notes(), true, Beside::Table);
    let spelled = "xl//worksheets/_rels/sheet1.xml.rels";
    let mut parts = entries(&std::fs::read(&source).unwrap());
    let rels = parts
        .iter_mut()
        .find(|(name, _)| name == SHEET_RELS)
        .unwrap();
    rels.0 = spelled.to_string();
    std::fs::write(&source, zipped(&parts)).unwrap();
    let mut book = open_xlsx(&source).unwrap().workbook;
    apply(&mut book, Step::DeleteRows(20, 1));
    let saved = save(&book, &dir.path().join("book.xlsx"));
    assert_eq!(saved.dropped, [Unsupported::Tables]);
    assert_notes_follow(&saved.bytes, &labels(&book, NOTES.len()), true);
    let rels = part(&saved.bytes, spelled).unwrap();
    assert!(!rels.contains("relationships/table\""), "{rels}");
    assert!(rels.contains("relationships/comments\""), "{rels}");
}

// A hostile file whose relationships point at a table the sheet does not list in tableParts:
// the table is loaded but never shifted, so the notes beside it cannot keep the relationships
// whole, and a move drops them and says so instead of saving the table on its old range.
#[test]
fn a_table_the_sheet_does_not_list_keeps_a_move_from_carrying_the_notes() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.xlsx");
    write_source(&source, &notes(), true, Beside::Table);
    let mut parts = entries(&std::fs::read(&source).unwrap());
    edit_part(&mut parts, SHEET_PART, |sheet| {
        let start = sheet.find("<tableParts").unwrap();
        let end = sheet.find("</tableParts>").unwrap() + "</tableParts>".len();
        format!("{}{}", &sheet[..start], &sheet[end..])
    });
    std::fs::write(&source, zipped(&parts)).unwrap();
    let mut book = open_xlsx(&source).unwrap().workbook;
    apply(&mut book, Step::InsertRows(22, 1));
    let saved = save(&book, &dir.path().join("book.xlsx"));
    assert!(
        saved.dropped.contains(&Unsupported::Comments),
        "{:?}",
        saved.dropped
    );
    let rels = part(&saved.bytes, SHEET_RELS);
    let stale = rels.is_some_and(|rels| rels.contains("relationships/table\""))
        && table_ref(&saved.bytes) != "K21:M25";
    assert!(!stale, "the table part keeps {}", table_ref(&saved.bytes));
}

#[test]
fn a_column_inserted_inside_the_second_of_two_tables_keeps_both_and_the_notes() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.xlsx");
    write_source(&source, &notes(), true, Beside::TwoTables);
    let mut book = open_xlsx(&source).unwrap().workbook;
    let path = dir.path().join("book.xlsx");
    apply(&mut book, Step::InsertColumns(17, 1));
    let saved = save(&book, &path);
    assert_both(&saved, &book, OPENED);
    assert_eq!(part_ref(&saved.bytes, SECOND_TABLE), "Q21:S24");
    book.undo().unwrap();
    let undone = save(&book, &path);
    assert_both(&undone, &book, OPENED);
    assert_eq!(part_ref(&undone.bytes, SECOND_TABLE), "Q21:R24");
}

// One of two tables drops: the one left keeps its relationship, and so do the notes. Undo
// before a save brings all of them back.
#[test]
fn a_move_that_drops_one_of_two_tables_keeps_the_notes_and_undo_brings_all_back() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.xlsx");
    write_source(&source, &notes(), true, Beside::TwoTables);
    let mut parts = entries(&std::fs::read(&source).unwrap());
    // A query describes the columns of its table in another part, so an insert drops it.
    edit_part(&mut parts, SECOND_TABLE, |table| {
        table.replacen("<table ", r#"<table tableType="queryTable" "#, 1)
    });
    std::fs::write(&source, zipped(&parts)).unwrap();
    let mut book = open_xlsx(&source).unwrap().workbook;
    let path = dir.path().join("book.xlsx");
    // Inside the second table, past the first.
    apply(&mut book, Step::InsertColumns(17, 1));
    let snapshot = book
        .save_snapshot(
            &dir.path().join("check.xlsx"),
            zenkai_engine::SaveTarget::Copy,
        )
        .unwrap();
    assert_eq!(snapshot.dropped(), [Unsupported::Tables]);
    book.undo().unwrap();
    let undone = save(&book, &path);
    assert_both(&undone, &book, OPENED);
    assert_eq!(part_ref(&undone.bytes, SECOND_TABLE), "Q21:R24");

    book.redo().unwrap();
    let lossy = save(&book, &path);
    assert_eq!(lossy.dropped, [Unsupported::Tables]);
    assert_notes_and_first_table(&lossy, &book, OPENED);

    // Both follow a later move into the file that lost the other table, and its undo.
    apply(&mut book, Step::InsertRows(0, 2));
    let shifted = save(&book, &path);
    assert_eq!(shifted.dropped, []);
    assert_notes_and_first_table(&shifted, &book, "K23:M26");
    book.undo().unwrap();
    let back = save(&book, &path);
    assert_eq!(back.dropped, []);
    assert_notes_and_first_table(&back, &book, OPENED);

    // The workbook has the second table again, and the file does not.
    book.undo().unwrap();
    let after_undo = save(&book, &path);
    assert_eq!(after_undo.dropped, [Unsupported::Tables]);
    assert_notes_and_first_table(&after_undo, &book, OPENED);
    assert_eq!(save(&book, &path).dropped, []);

    // The file has nothing but the notes once the first table goes too.
    apply(&mut book, Step::DeleteRows(20, 1));
    let none_left = save(&book, &path);
    assert_eq!(none_left.dropped, [Unsupported::Tables]);
    assert_notes_without_tables(&none_left, &book);
}

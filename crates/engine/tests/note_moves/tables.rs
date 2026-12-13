// Excel keeps a sheet's notes and its tables through a row or column move (#517): each note
// goes to its cell's new place, the table to its new range, and the save writes both.

use std::collections::BTreeSet;
use std::path::Path;

use zenkai_engine::{Engine, Unsupported, Workbook, open_xlsx};
use zenkai_types::{CellPos, ColIdx, RowIdx};

use super::{
    Beside, SHEET, SHEET_RELS, Saved, Step, TABLE, apply, assert_notes_follow, cell, labels, part,
    save, write_source,
};

const SHEET_PART: &str = "xl/worksheets/sheet1.xml";
const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const OPENED: &str = "K21:M24";
// Above the table, below it, and on its rows to its right.
const NOTES: [(u32, u16); 3] = [(2, 1), (25, 3), (22, 14)];

fn notes() -> Vec<CellPos> {
    NOTES
        .iter()
        .map(|&(row, column)| cell(row, column))
        .collect()
}

fn opened(dir: &Path) -> Workbook {
    let source = dir.join("source.xlsx");
    write_source(&source, &notes(), true, Beside::Table);
    open_xlsx(&source).unwrap().workbook
}

fn table_ref(bytes: &[u8]) -> String {
    let table = part(bytes, TABLE).unwrap();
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
    for kind in ["table", "comments", "vmlDrawing", "threadedComment"] {
        assert!(kinds.contains(kind), "{kind}: {kinds:?}");
    }
}

// Each move against where the table spans after it.
const CASES: [(Step, &str); 7] = [
    (Step::InsertRows(0, 2), "K23:M26"),
    (Step::DeleteRows(0, 1), "K20:M23"),
    // Takes the note above the table with its row.
    (Step::DeleteRows(2, 1), "K20:M23"),
    (Step::InsertRows(22, 1), "K21:M25"),
    (Step::InsertColumns(0, 1), "L21:N24"),
    (Step::DeleteColumns(0, 1), "J21:L24"),
    // Takes the note to the right of the table with its column.
    (Step::DeleteColumns(14, 1), "K21:M24"),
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

// Zenkai drops a table whose columns a move changes; the notes' relationships go with the
// table's, and the save says so for both.
#[test]
fn a_column_inserted_inside_the_table_drops_it_and_reports_the_notes_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(dir.path());
    apply(&mut book, Step::InsertColumns(11, 1));
    let saved = save(&book, &dir.path().join("book.xlsx"));
    for kind in [Unsupported::Tables, Unsupported::Comments] {
        assert!(saved.dropped.contains(&kind), "{:?}", saved.dropped);
    }
    let sheet = part(&saved.bytes, SHEET_PART).unwrap();
    assert!(!sheet.contains("<legacyDrawing "), "{sheet}");
    assert!(!sheet.contains("<tableParts "), "{sheet}");
    assert_eq!(part(&saved.bytes, SHEET_RELS), None);
}

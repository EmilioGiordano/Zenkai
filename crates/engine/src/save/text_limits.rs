// Spec: a save keeps the spaces of every text, and writes no list of texts past what an open
// reads while the texts the cells hold fit.
use std::io::Read;
use std::path::Path;

use zenkai_types::{CellPos, SheetId};

use super::tests::edit_part;
use super::{SaveTarget, save_xlsx};
use crate::file::open_xlsx;
use crate::workbook::{Engine, Workbook};

fn strings_part(path: &Path) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    archive
        .by_name("xl/sharedStrings.xml")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn save_within(book: &Workbook, path: &Path, limit: u64) -> String {
    let snapshot = book.save_snapshot(path, SaveTarget::Document);
    save_xlsx(snapshot.unwrap().with_strings_limit(limit)).unwrap();
    strings_part(path)
}

const MARKED: &str = "<si><t xml:space=\"preserve\">";

#[test]
fn a_save_marks_the_spaces_at_the_ends_of_texts_past_any_limit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    // A workbook never saved, so its save writes every part.
    let typed = || {
        let mut book = Workbook::new_empty().unwrap();
        type_in(&mut book, "A1", "  first  ");
        book
    };

    // A full write.
    let marked = save_within(&typed(), &path, u64::MAX);
    assert!(marked.contains(MARKED), "{marked}");
    let limit = marked.len() as u64 - 1;
    assert_eq!(save_within(&typed(), &path, limit), marked);

    // A patch marks the older text of a file without marks, and the one it appends.
    edit_part(&path, "xl/sharedStrings.xml", |part| {
        part.replace(MARKED, "<si><t>")
    });
    let mut book = open_xlsx(&path).unwrap().workbook;
    type_in(&mut book, "B1", "  second  ");
    let patched = save_within(&book, &path, limit);
    for text in ["first", "second"] {
        let item = format!("{MARKED}  {text}  </t></si>");
        assert!(patched.contains(&item), "{patched}");
    }
    assert!(!patched.contains("uniqueCount"), "not a patch: {patched}");
}

fn type_in(book: &mut Workbook, cell: &str, text: &str) {
    let cell = CellPos::parse_a1(cell).unwrap();
    book.set_input(SheetId(0), cell, text).unwrap();
}

fn assert_reads(path: &Path, expected: [&str; 3]) {
    let book = open_xlsx(path).unwrap().workbook;
    let read =
        ["A1", "A2", "A3"].map(|cell| book.input(SheetId(0), CellPos::parse_a1(cell).unwrap()));
    assert_eq!(read, expected);
}

// The history keeps the text replaced in A2, between two others the cells hold.
fn type_and_replace(book: &mut Workbook) {
    type_in(book, "A2", "replaced");
    type_in(book, "A3", "a < b");
    type_in(book, "A2", "last");
}

const REPLACED: &str = "<si><t>replaced</t></si>";
const EMPTY: &str = "<si><t></t></si>";

// After a save without the replaced text: it comes back with an undo, and goes again.
fn assert_undone_and_saved_again(book: &mut Workbook, path: &Path, limit: u64) {
    book.undo().unwrap();
    let undone = save_within(book, path, limit);
    assert!(undone.contains(REPLACED), "{undone}");
    assert_reads(path, ["first", "replaced", "a < b"]);
    book.redo().unwrap();
    type_in(book, "A1", "other");
    let again = save_within(book, path, limit);
    assert!(!again.contains(REPLACED), "{again}");
    assert_reads(path, ["other", "last", "a < b"]);
}

#[test]
fn a_full_save_past_the_limit_leaves_out_the_texts_no_cell_holds() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let typed = || {
        let mut book = Workbook::new_empty().unwrap();
        type_in(&mut book, "A1", "first");
        type_and_replace(&mut book);
        book
    };
    let whole = save_within(&typed(), &path, u64::MAX);
    assert!(whole.contains(REPLACED), "{whole}");
    let limit = whole.len() as u64;
    assert_eq!(save_within(&typed(), &path, limit), whole);

    let mut book = typed();
    let used = save_within(&book, &path, limit - 1);
    assert_eq!(used, whole.replace(REPLACED, EMPTY));
    assert_reads(&path, ["first", "last", "a < b"]);
    assert_undone_and_saved_again(&mut book, &path, limit - 1);
}

#[test]
fn a_patched_save_past_the_limit_leaves_out_the_texts_no_cell_holds() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let opened = || {
        let mut book = Workbook::new_empty().unwrap();
        type_in(&mut book, "A1", "first");
        save_within(&book, &path, u64::MAX);
        let mut book = open_xlsx(&path).unwrap().workbook;
        type_and_replace(&mut book);
        book
    };
    let whole = save_within(&opened(), &path, u64::MAX);
    assert!(whole.contains(REPLACED), "{whole}");
    assert!(!whole.contains("uniqueCount"), "not a patch: {whole}");
    // The limit counts the list as it was before the patch took its counts out.
    let roomy = whole.len() as u64 + 1_000;
    assert_eq!(save_within(&opened(), &path, roomy), whole);

    let mut book = opened();
    let limit = whole.len() as u64 - 1;
    let used = save_within(&book, &path, limit);
    assert_eq!(used, whole.replace(REPLACED, EMPTY));
    assert_reads(&path, ["first", "last", "a < b"]);
    assert_undone_and_saved_again(&mut book, &path, limit);
}

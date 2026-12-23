// Spec: merged ranges move, grow and shrink with the rows and columns inserted and deleted,
// as in Excel 16. One left with a single cell stops being merged, and one that loses every
// cell goes. Undo and redo give back the exact list, and a saved file holds what is shown.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use rust_xlsxwriter::{Format, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

const SHEET: SheetId = SheetId(0);

#[derive(Clone, Copy, Debug)]
enum Edit {
    InsertRows(u32, u32),
    DeleteRows(u32, u32),
    InsertColumns(u16, u16),
    DeleteColumns(u16, u16),
}

impl Edit {
    // Lines are numbered from 1, as Excel shows them.
    fn apply(self, book: &mut Workbook) {
        match self {
            Edit::InsertRows(at, count) => {
                book.insert_rows(SHEET, RowIdx::new(at - 1).unwrap(), count)
            }
            Edit::DeleteRows(at, count) => {
                book.delete_rows(SHEET, RowIdx::new(at - 1).unwrap(), count)
            }
            Edit::InsertColumns(at, count) => {
                book.insert_columns(SHEET, ColIdx::new(at - 1).unwrap(), count)
            }
            Edit::DeleteColumns(at, count) => {
                book.delete_columns(SHEET, ColIdx::new(at - 1).unwrap(), count)
            }
        }
        .unwrap();
    }
}

fn range(text: &str) -> Range {
    Range::parse_a1(text).unwrap()
}

fn merged_book(path: &Path, merges: &[&str]) -> Workbook {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for merge in merges {
        let area = range(merge);
        sheet
            .merge_range(
                area.start.row.get(),
                area.start.col.get(),
                area.end.row.get(),
                area.end.col.get(),
                merge,
                &Format::new(),
            )
            .unwrap();
    }
    source.save(path).unwrap();
    open_xlsx(path).unwrap().workbook
}

fn merges(book: &Workbook) -> Vec<Range> {
    let mut merges = book.merged(SHEET);
    merges.sort_by_key(|area| (area.start.row, area.start.col, area.end.row, area.end.col));
    merges
}

fn ranges(texts: &[&str]) -> Vec<Range> {
    let mut ranges: Vec<Range> = texts.iter().map(|text| range(text)).collect();
    ranges.sort_by_key(|area| (area.start.row, area.start.col, area.end.row, area.end.col));
    ranges
}

fn saved_merges(book: &Workbook, path: &Path) -> Vec<Range> {
    save_xlsx(book.save_snapshot(path, SaveTarget::Copy).unwrap()).unwrap();
    merges(&open_xlsx(path).unwrap().workbook)
}

fn assert_edit(merged: &[&str], edit: Edit, expected: &[&str]) {
    let dir = tempfile::tempdir().unwrap();
    let mut book = merged_book(&dir.path().join("merges.xlsx"), merged);
    let start = book.merged(SHEET);
    edit.apply(&mut book);
    let edited = book.merged(SHEET);
    assert_eq!(merges(&book), ranges(expected), "{edit:?}");
    assert_eq!(
        saved_merges(&book, &dir.path().join("edited.xlsx")),
        ranges(expected),
        "{edit:?} saved"
    );
    book.undo().unwrap();
    assert_eq!(book.merged(SHEET), start, "{edit:?} undone");
    assert_eq!(
        saved_merges(&book, &dir.path().join("undone.xlsx")),
        ranges(merged),
        "{edit:?} undone and saved"
    );
    book.redo().unwrap();
    assert_eq!(book.merged(SHEET), edited, "{edit:?} redone");
}

#[test]
fn merges_follow_rows_as_in_excel() {
    let merged = ["M2:N4", "M6:N6", "P2:P3"];
    assert_edit(
        &merged,
        Edit::InsertRows(2, 1),
        &["M3:N5", "M7:N7", "P3:P4"],
    );
    assert_edit(
        &merged,
        Edit::InsertRows(3, 1),
        &["M2:N5", "M7:N7", "P2:P4"],
    );
    assert_edit(&merged, Edit::DeleteRows(2, 1), &["M2:N3", "M5:N5"]);
    assert_edit(&merged, Edit::DeleteRows(2, 2), &["M2:N2", "M4:N4"]);
}

#[test]
fn merges_follow_columns_as_they_follow_rows() {
    let merged = ["B13:D14", "F13:F14", "B16:C16"];
    assert_edit(
        &merged,
        Edit::InsertColumns(2, 1),
        &["C13:E14", "G13:G14", "C16:D16"],
    );
    assert_edit(
        &merged,
        Edit::InsertColumns(3, 1),
        &["B13:E14", "G13:G14", "B16:D16"],
    );
    assert_edit(&merged, Edit::DeleteColumns(2, 1), &["B13:C14", "E13:E14"]);
    assert_edit(&merged, Edit::DeleteColumns(2, 2), &["B13:B14", "D13:D14"]);
}

#[test]
fn a_merge_moves_with_the_value_it_shows() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = merged_book(&dir.path().join("merges.xlsx"), &["F8:G8"]);
    Edit::InsertRows(4, 1).apply(&mut book);
    assert_eq!(book.merged(SHEET), [range("F9:G9")]);
    let shown = CellPos::parse_a1("F9").unwrap();
    assert_eq!(book.cell(SHEET, shown).text, "F8:G8");
}

#[test]
fn an_edit_past_a_merge_leaves_it() {
    assert_edit(&["B2:C3"], Edit::InsertRows(4, 2), &["B2:C3"]);
    assert_edit(&["B2:C3"], Edit::DeleteRows(4, 2), &["B2:C3"]);
    assert_edit(&["B2:C3"], Edit::InsertColumns(4, 2), &["B2:C3"]);
    assert_edit(&["B2:C3"], Edit::DeleteColumns(4, 2), &["B2:C3"]);
}

#[test]
fn undo_and_redo_walk_back_through_several_edits() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = merged_book(
        &dir.path().join("merges.xlsx"),
        &["M2:N4", "M6:N6", "P2:P3", "A2:B9"],
    );
    let edits = [
        Edit::DeleteRows(2, 1),
        Edit::InsertRows(3, 2),
        Edit::DeleteColumns(13, 1),
        Edit::DeleteRows(2, 3),
        Edit::InsertColumns(1, 1),
        Edit::DeleteRows(1, 20),
    ];
    let mut states = vec![book.merged(SHEET)];
    for edit in edits {
        edit.apply(&mut book);
        states.push(book.merged(SHEET));
    }
    assert!(states.last().unwrap().is_empty());
    for _ in 0..2 {
        for state in states.iter().rev().skip(1) {
            book.undo().unwrap();
            assert_eq!(&book.merged(SHEET), state);
        }
        for state in states.iter().skip(1) {
            book.redo().unwrap();
            assert_eq!(&book.merged(SHEET), state);
        }
    }
}

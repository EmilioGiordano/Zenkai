// Text orientation: -90 to 90 degrees and vertical stacked text, read, set and kept
// through save and reopen, with the 181 to 254 file values kept untouched until changed.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use zenkai_engine::{Engine, SaveTarget, Workbook, XlsxReader, open_xlsx_with, save_xlsx};
use zenkai_types::{CellPos, Range, Rotation, SheetId, StyleChange};

const SHEET: SheetId = SheetId(0);

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

fn range(text: &str) -> Range {
    Range::parse_a1(text).unwrap()
}

fn rotation_of(book: &Workbook, text: &str) -> Rotation {
    book.cell(SHEET, at(text)).style.rotation
}

fn saved_and_reopened(book: &Workbook, path: &Path) -> [Workbook; 2] {
    save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap();
    [XlsxReader::Fast, XlsxReader::IronCalc]
        .map(|reader| open_xlsx_with(path, reader).unwrap().workbook)
}

fn rotated_book() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, rotation) in [
        ("B2", Rotation::Degrees(45)),
        ("C2", Rotation::Degrees(-45)),
        ("D2", Rotation::Degrees(90)),
        ("E2", Rotation::Degrees(-90)),
        ("F2", Rotation::Stacked),
        ("G2", Rotation::Off),
    ] {
        book.set_input(SHEET, at(cell), cell).unwrap();
        book.apply_style(SHEET, range(cell), StyleChange::Rotation(rotation))
            .unwrap();
    }
    book
}

#[test]
fn rotated_headers_survive_save_and_reopen_on_both_readers() {
    let dir = tempfile::tempdir().unwrap();
    let document = dir.path().join("rotation.xlsx");
    let book = rotated_book();
    for reopened in saved_and_reopened(&book, &document) {
        assert_eq!(rotation_of(&reopened, "B2"), Rotation::Degrees(45));
        assert_eq!(rotation_of(&reopened, "C2"), Rotation::Degrees(-45));
        assert_eq!(rotation_of(&reopened, "D2"), Rotation::Degrees(90));
        assert_eq!(rotation_of(&reopened, "E2"), Rotation::Degrees(-90));
        assert_eq!(rotation_of(&reopened, "F2"), Rotation::Stacked);
        assert_eq!(rotation_of(&reopened, "G2"), Rotation::Off);
    }
}

#[test]
fn a_kept_value_survives_save_and_is_replaced_on_change() {
    let dir = tempfile::tempdir().unwrap();
    let document = dir.path().join("kept.xlsx");
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, at("A1"), "kept").unwrap();
    book.apply_style(
        SHEET,
        range("A1"),
        StyleChange::Rotation(Rotation::Kept(200)),
    )
    .unwrap();
    for reopened in saved_and_reopened(&book, &document) {
        assert_eq!(rotation_of(&reopened, "A1"), Rotation::Kept(200));
    }
    book.apply_style(
        SHEET,
        range("A1"),
        StyleChange::Rotation(Rotation::Degrees(45)),
    )
    .unwrap();
    assert_eq!(rotation_of(&book, "A1"), Rotation::Degrees(45));
    for reopened in saved_and_reopened(&book, &document) {
        assert_eq!(rotation_of(&reopened, "A1"), Rotation::Degrees(45));
    }
}

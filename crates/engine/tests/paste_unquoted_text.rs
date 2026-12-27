// Issue 937: a file may hold a text that starts with `=`, `+` or `-`, or that reads as a
// number, without the mark of a quoted text. A copy of it is the same text, as in Excel.
#![allow(clippy::unwrap_used)]

use rust_xlsxwriter::Workbook as XlsxWriter;
use zenkai_engine::{Blanks, Engine, Orientation, PasteContent, Workbook, open_xlsx};
use zenkai_types::{CellPos, CellView, Range, SheetId, ValueKind};

const SHEET: SheetId = SheetId(0);
const TEXTS: [&str; 6] = ["=1+1", "+5", "-3+1", "=A9", "00123", "TRUE"];

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

// The texts in A1:A6, and the number 7 in A9.
fn book_from_a_file() -> Workbook {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("texts.xlsx");
    let mut writer = XlsxWriter::new();
    let sheet = writer.add_worksheet();
    for (row, text) in (0..).zip(TEXTS) {
        sheet.write_string(row, 0, text).unwrap();
    }
    sheet.write_number(8, 0, 7.0).unwrap();
    writer.save(&path).unwrap();
    open_xlsx(&path).unwrap().workbook
}

fn cells(book: &Workbook, a1: &str) -> Vec<CellView> {
    range(a1)
        .positions()
        .map(|pos| book.cell(SHEET, pos))
        .collect()
}

fn assert_texts(book: &Workbook, a1: &str, expected: &[&str], case: &str) {
    for (cell, text) in cells(book, a1).iter().zip(expected) {
        assert_eq!(cell.kind, ValueKind::Text, "{case}: {text}");
        assert_eq!(cell.text, *text, "{case}");
    }
}

#[test]
fn a_copy_and_a_cut_of_a_text_paste_the_text() {
    for cut in [false, true] {
        let mut book = book_from_a_file();
        let copied = book.copy(SHEET, range("A1:A6")).unwrap();
        book.paste(SHEET, at("C1"), &copied, cut).unwrap();
        assert_texts(&book, "C1:C6", &TEXTS, &format!("cut {cut}"));
    }
}

#[test]
fn every_paste_special_of_a_text_pastes_the_text() {
    for content in [PasteContent::All, PasteContent::Formulas] {
        for blanks in [Blanks::Paste, Blanks::Skip] {
            for (orientation, target) in [
                (Orientation::AsCopied, "C1:C6"),
                (Orientation::Transposed, "C1:H1"),
            ] {
                let mut book = book_from_a_file();
                let copied = book.copy(SHEET, range("A1:A6")).unwrap();
                book.paste_special(SHEET, range(target), &copied, content, orientation, blanks)
                    .unwrap();
                let case = format!("{content:?} {blanks:?} {orientation:?}");
                assert_texts(&book, target, &TEXTS, &case);
            }
        }
    }
}

#[test]
fn a_text_pasted_over_a_selection_fills_it_with_the_text() {
    for (source, text) in [("A1", TEXTS[0]), ("A4", TEXTS[3])] {
        let mut book = book_from_a_file();
        let copied = book.copy(SHEET, range(source)).unwrap();
        book.paste_special(
            SHEET,
            range("C1:D3"),
            &copied,
            PasteContent::All,
            Orientation::AsCopied,
            Blanks::Paste,
        )
        .unwrap();
        assert_texts(&book, "C1:D3", &[text; 6], source);
    }
}

#[test]
fn the_formulas_of_a_cell_formatted_as_text_are_pasted_as_text() {
    for text in TEXTS {
        let mut book = Workbook::new_empty().unwrap();
        book.set_number_format(SHEET, range("A1"), "@").unwrap();
        book.set_input(SHEET, at("A1"), text).unwrap();
        let copied = book.copy(SHEET, range("A1")).unwrap();
        book.paste_special(
            SHEET,
            range("C1:C2"),
            &copied,
            PasteContent::Formulas,
            Orientation::AsCopied,
            Blanks::Paste,
        )
        .unwrap();
        assert_texts(&book, "C1:C2", &[text; 2], text);
        assert_eq!(book.cell(SHEET, at("C1")).style.num_fmt, "general");
    }
}

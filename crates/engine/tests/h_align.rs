// The cheap alignment read used while building Center Across Selection runs agrees with the
// alignment a full cell read reports, wherever the style comes from.
#![allow(clippy::unwrap_used)]

use rust_xlsxwriter::{Format, FormatAlign, Workbook as Source};
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, HAlign, SheetId};

const SHEET: SheetId = SheetId(0);

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

fn styled_book() -> Workbook {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    let across = Format::new().set_align(FormatAlign::CenterAcross);
    sheet.write_string(0, 1, "Title").unwrap();
    sheet.write_blank(0, 2, &across).unwrap();
    sheet
        .write_string_with_format(0, 3, "Shown", &across)
        .unwrap();
    sheet
        .set_row_format(4, &Format::new().set_align(FormatAlign::Right))
        .unwrap();
    sheet
        .set_column_format(6, &Format::new().set_align(FormatAlign::CenterAcross))
        .unwrap();
    Workbook::from_xlsx_bytes(&source.save_to_buffer().unwrap(), "aligned").unwrap()
}

fn agrees(book: &Workbook, cell: &str, expected: HAlign) {
    let pos = at(cell);
    assert_eq!(book.h_align(SHEET, pos), expected, "{cell}");
    assert_eq!(book.cell(SHEET, pos).style.align, expected, "{cell}");
}

#[test]
fn a_cell_styled_directly_reports_its_own_alignment() {
    let book = styled_book();
    agrees(&book, "C1", HAlign::CenterContinuous);
    agrees(&book, "D1", HAlign::CenterContinuous);
}

#[test]
fn an_empty_cell_takes_the_alignment_of_its_row_style() {
    agrees(&styled_book(), "B5", HAlign::Right);
}

#[test]
fn an_empty_cell_takes_the_alignment_of_its_column_style() {
    agrees(&styled_book(), "G10", HAlign::CenterContinuous);
}

#[test]
fn a_row_style_wins_over_a_column_style_for_an_empty_cell() {
    agrees(&styled_book(), "G5", HAlign::Right);
}

#[test]
fn an_empty_unstyled_cell_and_plain_text_are_general() {
    let book = styled_book();
    agrees(&book, "A1", HAlign::General);
    agrees(&book, "B1", HAlign::General);
    agrees(&book, "Z100", HAlign::General);
}

#[test]
fn a_sheet_that_does_not_exist_aligns_nothing() {
    assert_eq!(styled_book().h_align(SheetId(7), at("A1")), HAlign::General);
}

// Paste Special formulas of one cell over a calculated column with a note and a link, against
// the same paste on each cell in turn.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read};
use std::path::Path;

use rust_xlsxwriter::{Format, Note, Table, TableColumn, Workbook as Source};
use zenkai_engine::{
    Blanks, Copied, Engine, Orientation, PasteContent, SaveTarget, Workbook, open_xlsx, save_xlsx,
};
use zenkai_types::{CellPos, CellStyle, Range, SheetId};

const SHEET: SheetId = SheetId(0);
const ROWS: u32 = 20;
const PASTED: &str = "=Sales[[#This Row],[Quantity]]*Sales[[#This Row],[Price]]";

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

// The table Sales over A1:C21, whose column Total is calculated.
fn write_sales(path: &Path) {
    let mut book = Source::new();
    let sheet = book.add_worksheet();
    for row in 1..=ROWS {
        sheet.write_number(row, 0, row).unwrap();
        sheet.write_number(row, 1, 10).unwrap();
    }
    let columns = [
        TableColumn::new().set_header("Quantity"),
        TableColumn::new().set_header("Price"),
        TableColumn::new()
            .set_header("Total")
            .set_formula("Sales[@Quantity]+1")
            .set_format(Format::new().set_num_format("0.00")),
    ];
    let table = Table::new().set_name("Sales").set_columns(&columns);
    sheet.add_table(0, 0, ROWS, 2, &table).unwrap();
    sheet.insert_note(4, 2, &Note::new("checked")).unwrap();
    sheet.write_url(6, 2, "https://example.com/").unwrap();
    book.save(path).unwrap();
}

fn shown(book: &Workbook) -> Vec<(String, String, CellStyle)> {
    (1..=ROWS + 2)
        .flat_map(|row| ["A", "B", "C", "D", "E"].map(|column| at(&format!("{column}{row}"))))
        .map(|pos| {
            let cell = book.cell(SHEET, pos);
            (book.input(SHEET, pos), cell.text, cell.style)
        })
        .collect()
}

fn paste(book: &mut Workbook, copied: &Copied, target: Range) {
    book.paste_special(
        SHEET,
        target,
        copied,
        PasteContent::Formulas,
        Orientation::AsCopied,
        Blanks::Paste,
    )
    .unwrap();
}

fn part(path: &Path, name: &str) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut xml = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

fn hyperlinks(path: &Path) -> String {
    let sheet = part(path, "xl/worksheets/sheet1.xml");
    let start = sheet.find("<hyperlinks>").unwrap();
    let end = sheet.find("</hyperlinks>").unwrap();
    sheet[start..end].to_string()
}

#[test]
fn formulas_pasted_over_a_calculated_column_are_those_of_each_cell_pasted_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sales.xlsx");
    write_sales(&path);
    let [mut once, mut each] = [(), ()].map(|()| {
        let mut book = open_xlsx(&path).unwrap().workbook;
        book.set_input(SHEET, at("E2"), PASTED).unwrap();
        book
    });
    let before = shown(&once);
    let copied = once.copy(SHEET, Range::single(at("E2"))).unwrap();
    paste(&mut once, &copied, Range::parse_a1("C2:C21").unwrap());
    for row in 2..=ROWS + 1 {
        paste(&mut each, &copied, Range::single(at(&format!("C{row}"))));
    }

    let after = shown(&once);
    assert_eq!(after, shown(&each));
    assert_eq!(once.input(SHEET, at("C21")), PASTED);
    assert_eq!(once.cell(SHEET, at("C21")).text, "200.00");

    let [saved_once, saved_each] =
        [(&once, "once.xlsx"), (&each, "each.xlsx")].map(|(book, name)| {
            let path = dir.path().join(name);
            save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
            assert_eq!(shown(&open_xlsx(&path).unwrap().workbook), after, "{name}");
            (hyperlinks(&path), part(&path, "xl/comments1.xml"))
        });
    assert_eq!(saved_once, saved_each);
    let (links, notes) = saved_once;
    assert!(links.contains("ref=\"C7\""), "{links}");
    assert!(notes.contains("checked"), "{notes}");

    once.undo().unwrap();
    assert_eq!(shown(&once), before);
    once.redo().unwrap();
    assert_eq!(shown(&once), after);
}

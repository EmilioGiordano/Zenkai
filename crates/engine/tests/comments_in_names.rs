// Spec: the formula of a defined name is all its text. XML allows a comment anywhere inside
// it, which is no part of the formula, and the saved name reads the same cells.
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::path::Path;

use rust_xlsxwriter::{Formula, Workbook as Source};
use zenkai_engine::{
    Engine, SaveTarget, Workbook, XlsxReader, open_xlsx, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, RowIdx, SheetId};

const DATA: SheetId = SheetId(0);
const TOTAL: &str = "SUM(Data!$A$1:$A$3)";

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

// A1:A3 hold 1, 2 and 3, and B1 the name `total`, whose text in the file is `written`.
fn write_source(path: &Path, written: &str) {
    write_source_of(path, (0, 1), TOTAL, written);
}

// The name reads `formula`, and the cell of `uses` holds `=total`.
fn write_source_of(path: &Path, uses: (u32, u16), formula: &str, written: &str) {
    let mut source = Source::new();
    let sheet = source.add_worksheet().set_name("Data").unwrap();
    for (row, value) in (0..).zip([1.0, 2.0, 3.0]) {
        sheet.write_number(row, 0, value).unwrap();
    }
    sheet
        .write_formula(uses.0, uses.1, Formula::new("=total").set_result("6"))
        .unwrap();
    source.define_name("total", &format!("={formula}")).unwrap();
    source.save(path).unwrap();

    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().to_string();
        let mut content = Vec::new();
        entry.read_to_end(&mut content).unwrap();
        if name == "xl/workbook.xml" {
            let text = String::from_utf8(content).unwrap();
            assert!(text.contains(formula), "{text}");
            content = text.replace(formula, written).into_bytes();
        }
        writer
            .start_file(name, zip::write::FileOptions::default())
            .unwrap();
        writer.write_all(&content).unwrap();
    }
    drop(archive);
    std::fs::write(path, writer.finish().unwrap().into_inner()).unwrap();
}

fn assert_name_reads_the_three_cells(book: &Workbook, shown: &str) {
    let names = book.defined_names();
    assert_eq!(names.len(), 1);
    assert_eq!(names[0].refers_to, TOTAL);
    assert_eq!(book.cell(DATA, at("B1")).text, shown);
}

#[test]
fn a_comment_inside_a_defined_name_does_not_cut_its_formula() {
    let dir = tempfile::tempdir().unwrap();
    for written in [
        "SUM(Data!$A$1:<!-- to the last -->$A$3)",
        "<!-- all of them -->SUM(Data!$A$1:$A$3)",
        "SUM(<!-- a --><![CDATA[Data!$A$1]]>:<!-- b -->$A$3)<!-- c -->",
    ] {
        let path = dir.path().join("names.xlsx");
        write_source(&path, written);
        for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
            let opened = open_xlsx_with(&path, reader).unwrap();
            assert_eq!(opened.fallback, None, "{reader:?} {written}");
            assert_name_reads_the_three_cells(&opened.workbook, "6");
        }

        let mut book = open_xlsx(&path).unwrap().workbook;
        book.set_input(DATA, at("A3"), "10").unwrap();
        assert_name_reads_the_three_cells(&book, "13");
        // The list of sheets changes too, so the save writes the names again.
        book.add_sheet().unwrap();
        let saved = dir.path().join("saved.xlsx");
        save_xlsx(book.save_snapshot(&saved, SaveTarget::Document).unwrap()).unwrap();
        assert_name_reads_the_three_cells(&open_xlsx(&saved).unwrap().workbook, "13");
    }
}

#[test]
fn a_defined_name_with_a_comment_moves_with_its_cells_and_is_saved_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("names.xlsx");
    write_source(&path, "SUM(Data!$A$1:<!-- to the last -->$A$3)");
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.insert_rows(DATA, RowIdx::new(0).unwrap(), 1).unwrap();
    save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
    let reopened = open_xlsx(&path).unwrap().workbook;
    for book in [&book, &reopened] {
        assert_eq!(book.defined_names()[0].refers_to, "SUM(Data!$A$2:$A$4)");
        assert_eq!(book.cell(DATA, at("B2")).text, "6");
    }
}

// Excel reads one cell of a range named in a plain formula, the one on its row, which the
// reader only knows from the formula of the name.
#[test]
fn a_cell_that_names_a_range_with_a_comment_reads_the_cell_on_its_row() {
    const RANGE: &str = "Data!$A$1:$A$3";
    let dir = tempfile::tempdir().unwrap();
    for written in [
        RANGE,
        "<!-- all of them -->Data!$A$1:$A$3",
        "Data!$A$1:<!-- to the last -->$A$3",
        "Data!$A$1:$A$3<!-- all of them -->\n    ",
    ] {
        let path = dir.path().join("range.xlsx");
        write_source_of(&path, (1, 1), RANGE, written);
        for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
            let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
            assert_eq!(
                book.input(DATA, at("B2")),
                "=@total",
                "{reader:?} {written}"
            );
            book.set_input(DATA, at("A2"), "20").unwrap();
            assert_eq!(book.cell(DATA, at("B2")).text, "20", "{reader:?} {written}");
        }
    }
}

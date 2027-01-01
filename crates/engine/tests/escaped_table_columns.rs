// Spec: a table part writes a line break in the name of a column as `_x000a_`, and the column is
// still the one its header cell and the formulas name (#1163).
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::io::{Cursor, Read, Write};
use std::path::Path;

use rust_xlsxwriter::{Formula, Table, TableColumn, Workbook as Source};
use zenkai_engine::{
    Engine, SaveTarget, Unsupported, Workbook, XlsxReader, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, SheetId};

const DATA: SheetId = SheetId(0);
const TABLE_PART: &str = "xl/tables/table1.xml";

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

// How a file writes the second header of its table in each place.
struct Written {
    header: &'static str,
    in_cell: &'static str,
    in_part: &'static str,
    in_formulas: &'static str,
}

const LINE_BREAK: Written = Written {
    header: "a\nb",
    in_cell: "a\nb",
    in_part: "a_x000a_b",
    in_formulas: "a\nb",
};

const ALL: [Written; 5] = [
    LINE_BREAK,
    Written {
        in_part: "a_x000A_b",
        ..LINE_BREAK
    },
    Written {
        in_part: "a&#10;b",
        ..LINE_BREAK
    },
    Written {
        in_formulas: "a_x000a_b",
        ..LINE_BREAK
    },
    // The text of an escape, which is escaped itself.
    Written {
        header: "a_x000a_b",
        in_cell: "a_x005F_x000a_b",
        in_part: "a_x005F_x000a_b",
        in_formulas: "a_x005F_x000a_b",
    },
];

impl Written {
    fn case(&self) -> String {
        format!("{} {}", self.in_part, self.in_formulas)
    }
}

// Ventas over A1:C4, with 2, 3 and 4 in the second column and its double in Twice, which the
// table calculates. E1 and the name `sold` sum the second column, and E2 reads the name.
fn write(path: &Path, written: &Written) {
    let mut source = Source::new();
    let data = source.add_worksheet();
    let twice = || Formula::new("=Ventas[[#This Row],[Qty]]*2");
    let columns = [
        TableColumn::new().set_header("Name"),
        TableColumn::new().set_header("Qty"),
        TableColumn::new().set_header("Twice").set_formula(twice()),
    ];
    let table = Table::new().set_name("Ventas").set_columns(&columns);
    data.add_table(0, 0, 3, 2, &table).unwrap();
    for (row, value, double) in [(1, 2.0, "4"), (2, 3.0, "6"), (3, 4.0, "8")] {
        data.write_string(row, 0, "x").unwrap();
        data.write_number(row, 1, value).unwrap();
        data.write_formula(row, 2, twice().set_result(double))
            .unwrap();
    }
    let sum = Formula::new("=SUM(Ventas[Qty])").set_result("9");
    data.write_formula(0, 4, sum).unwrap();
    data.write_formula(1, 4, Formula::new("=SUM(sold)").set_result("9"))
        .unwrap();
    source.define_name("sold", "=Ventas[Qty]").unwrap();
    source.save(path).unwrap();
    name_second_column(path, written);
}

fn name_second_column(path: &Path, written: &Written) {
    edit_parts(path, |name, xml| {
        let xml = xml
            .replace(r#"name="Qty""#, &format!(r#"name="{}""#, written.in_part))
            .replace("[Qty]", &format!("[{}]", written.in_formulas))
            .replace("<t>Qty</t>", &format!("<t>{}</t>", written.in_cell));
        assert!(!xml.contains("Qty"), "{name}: {xml}");
        xml
    });
}

fn edit_parts(path: &Path, edit: impl Fn(&str, &str) -> String) {
    let mut archive = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().to_string();
        let mut xml = String::new();
        entry.read_to_string(&mut xml).unwrap();
        let xml = edit(&name, &xml);
        writer
            .start_file(name, zip::write::FileOptions::default())
            .unwrap();
        writer.write_all(xml.as_bytes()).unwrap();
    }
    writer.finish().unwrap();
}

fn opened(path: &Path, reader: XlsxReader) -> Workbook {
    open_xlsx_with(path, reader).unwrap().workbook
}

fn save(book: &Workbook, path: &Path) -> Vec<Unsupported> {
    let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    let dropped = snapshot.dropped().to_vec();
    save_xlsx(snapshot).unwrap();
    dropped
}

fn table_part(path: &Path) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    let mut part = archive.by_name(TABLE_PART).unwrap();
    part.read_to_string(&mut text).unwrap();
    text
}

fn shown(book: &Workbook, cell: &str) -> String {
    book.cell(DATA, at(cell)).text
}

#[test]
fn a_formula_follows_the_cells_of_a_column_with_an_escaped_name() {
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        for written in &ALL {
            let case = format!("{}, {reader:?}", written.case());
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("book.xlsx");
            write(&path, written);
            let mut book = opened(&path, reader);
            assert_eq!(shown(&book, "B1"), written.header, "{case}");
            book.set_input(DATA, at("B2"), "5").unwrap();
            assert_eq!(shown(&book, "C2"), "10", "{case}");
            assert_eq!(shown(&book, "E1"), "12", "{case}");
            assert_eq!(shown(&book, "E2"), "12", "{case}");
        }
    }
}

#[test]
fn an_edit_elsewhere_keeps_the_table_and_the_name_as_the_file_wrote_it() {
    for written in &ALL {
        let case = written.case();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        write(&path, written);
        let mut book = opened(&path, XlsxReader::Fast);
        book.set_input(DATA, at("G9"), "7").unwrap();
        assert_eq!(save(&book, &path), [], "{case}");
        let table = table_part(&path);
        let name = format!(r#"name="{}""#, written.in_part);
        assert!(table.contains(&name), "{case}: {table}");

        let mut again = opened(&path, XlsxReader::Fast);
        again.set_input(DATA, at("B2"), "5").unwrap();
        for (cell, text) in [("C2", "10"), ("E1", "12"), ("E2", "12")] {
            assert_eq!(shown(&again, cell), text, "{case}, {cell}");
        }
        assert_eq!(save(&again, &path), [], "{case}");
    }
}

#[test]
fn a_new_text_names_the_column_and_undo_gives_the_old_name_back() {
    for written in &ALL {
        let case = written.case();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        write(&path, written);
        let mut book = opened(&path, XlsxReader::Fast);
        book.set_input(DATA, at("B1"), "Amount").unwrap();
        assert_eq!(book.input(DATA, at("E1")), "=SUM(Ventas[Amount])", "{case}");
        assert_eq!(save(&book, &path), [], "{case}");
        let table = table_part(&path);
        assert!(table.contains(r#"name="Amount""#), "{case}: {table}");
        assert!(table.contains("[Amount]]*2"), "{case}: {table}");
        let mut again = opened(&path, XlsxReader::Fast);
        again.set_input(DATA, at("B2"), "5").unwrap();
        assert_eq!(shown(&again, "E2"), "12", "{case}");

        book.undo().unwrap();
        assert_eq!(shown(&book, "B1"), written.header, "{case}");
        assert_eq!(save(&book, &path), [], "{case}");
        let table = table_part(&path);
        let name = format!(r#"name="{}""#, written.in_part);
        assert!(table.contains(&name), "{case}: {table}");
    }
}

#[test]
fn a_column_inserted_beside_one_with_an_escaped_name_keeps_it() {
    for written in &ALL {
        let case = written.case();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        write(&path, written);
        let mut book = opened(&path, XlsxReader::Fast);
        book.insert_columns(DATA, at("B1").col, 1).unwrap();
        assert_eq!(shown(&book, "C1"), written.header, "{case}");
        assert_eq!(save(&book, &path), [], "{case}");
        let table = table_part(&path);
        let name = format!(r#"name="{}""#, written.in_part);
        assert!(table.contains(&name), "{case}: {table}");
        let mut again = opened(&path, XlsxReader::Fast);
        again.set_input(DATA, at("C2"), "5").unwrap();
        assert_eq!(shown(&again, "D2"), "10", "{case}");
        assert_eq!(shown(&again, "F2"), "12", "{case}");
    }
}

// A file has no other form for some characters, so the texts of a formula keep their escapes.
#[test]
fn a_new_name_leaves_the_texts_of_a_formula_as_the_file_wrote_them() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    write(&path, &LINE_BREAK);
    let text = "]]*LEN(\"a_x0001_b_xD800_\")<";
    edit_parts(&path, |name, xml| match name == TABLE_PART {
        true => xml.replace("]]*2<", text),
        false => xml.to_string(),
    });
    let before = table_part(&path);
    assert!(before.contains(text), "{before}");
    let mut book = opened(&path, XlsxReader::Fast);
    book.set_input(DATA, at("B1"), "a_x000a_b").unwrap();
    assert_eq!(save(&book, &path), []);
    let after = before
        .replace(r#"name="a_x000a_b""#, r#"name="a_x005f_x000a_b""#)
        .replace("[a\nb]", "[a_x005F_x000a_b]");
    assert_eq!(table_part(&path), after);
}

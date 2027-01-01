// Spec: a formula holds the text it was written with after any number of saves, also when the text
// reads as an escape of the file format, `_x0041_`, which a file writes `_x005F_x0041_` (#1174).
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::io::{Cursor, Read, Write};
use std::path::Path;

use ironcalc::base::cf_types::CfRule;
use rust_xlsxwriter::{ConditionalFormatFormula, Format, Formula, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Workbook, XlsxReader, open_xlsx_with, save_xlsx};
use zenkai_types::{CellPos, Range, SheetId};

const DATA: SheetId = SheetId(0);
const SHEET_PART: &str = "xl/worksheets/sheet1.xml";
const WORKBOOK_PART: &str = "xl/workbook.xml";
const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

fn opened(path: &Path, reader: XlsxReader) -> Workbook {
    open_xlsx_with(path, reader).unwrap().workbook
}

fn save(book: &Workbook, path: &Path) {
    save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap();
}

fn part(path: &Path, name: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    let mut part = archive.by_name(name).unwrap();
    part.read_to_string(&mut text).unwrap();
    text
}

#[test]
fn a_formula_typed_again_after_each_save_keeps_its_text() {
    for reader in READERS {
        for (typed, shown) in [
            ("=\"_x0041_\"&\"z\"", "_x0041_z"),
            ("=\"_x005F_x0041_\"", "_x005F_x0041_"),
            ("=\"a_x000a_\"&\"_xlfn_\"", "a_x000a__xlfn_"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("book.xlsx");
            let mut book = Workbook::new_empty().unwrap();
            for _ in 0..3 {
                book.set_input(DATA, at("G1"), typed).unwrap();
                assert_eq!(book.cell(DATA, at("G1")).text, shown, "{reader:?}");
                save(&book, &path);
                book = opened(&path, reader);
                assert_eq!(book.input(DATA, at("G1")), typed, "{reader:?}");
            }
        }
    }
}

#[test]
fn a_column_of_formulas_keeps_its_text() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = Workbook::new_empty().unwrap();
        let filled = Range::parse_a1("B1:B4").unwrap();
        book.fill_with(DATA, at("B1"), "=A1&\"_x0041_\"", filled)
            .unwrap();
        for _ in 0..2 {
            save(&book, &path);
            book = opened(&path, reader);
            book.set_input(DATA, at("A4"), "1").unwrap();
            assert_eq!(book.input(DATA, at("B4")), "=A4&\"_x0041_\"", "{reader:?}");
            assert_eq!(book.cell(DATA, at("B4")).text, "1_x0041_", "{reader:?}");
        }
    }
}

// The cell A1, the name `NAMED` and a rule over C1, whose formulas hold `text` as it is in the file.
// A2 reads the name.
fn write(path: &Path, text: &str) {
    let mut source = Source::new();
    let data = source.add_worksheet();
    data.write_formula(0, 0, Formula::new("=\"MARK\"&\"z\""))
        .unwrap();
    data.write_formula(1, 0, Formula::new("=NAMED")).unwrap();
    let rule = ConditionalFormatFormula::new()
        .set_rule("=$B$1=\"MARK\"")
        .set_format(Format::new().set_bold());
    data.add_conditional_format(0, 2, 0, 2, &rule).unwrap();
    source.define_name("NAMED", "=\"MARK\"").unwrap();
    source.save(path).unwrap();
    replace_in_parts(path, "MARK", text);
}

fn replace_in_parts(path: &Path, from: &str, to: &str) {
    let mut archive = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().to_string();
        let mut xml = String::new();
        entry.read_to_string(&mut xml).unwrap();
        writer
            .start_file(name, zip::write::FileOptions::default())
            .unwrap();
        writer.write_all(xml.replace(from, to).as_bytes()).unwrap();
    }
    writer.finish().unwrap();
}

fn rule_of(path: &Path) -> String {
    let bytes = std::fs::read(path).unwrap();
    let book = ironcalc::import::load_from_xlsx_bytes(&bytes, "rule", "en", "UTC").unwrap();
    match &book.worksheets[0].conditional_formatting[0].cf_rule {
        CfRule::Formula { formula, .. } => formula.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_formulas_of_a_file_are_read_without_their_escapes_and_written_with_them() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        write(&path, "_x005F_x0041_");
        for _ in 0..2 {
            let mut book = opened(&path, reader);
            assert_eq!(
                book.input(DATA, at("A1")),
                "=\"_x0041_\"&\"z\"",
                "{reader:?}"
            );
            book.set_input(DATA, at("D1"), "=NAMED").unwrap();
            assert_eq!(book.cell(DATA, at("D1")).text, "_x0041_", "{reader:?}");
            assert_eq!(rule_of(&path), "=$B$1=\"_x0041_\"", "{reader:?}");
            save(&book, &path);
            for (name, times) in [(SHEET_PART, 2), (WORKBOOK_PART, 1)] {
                let xml = part(&path, name).replace("&quot;", "\"");
                let written = xml.matches("\"_x005F_x0041_\"").count();
                assert_eq!(written, times, "{reader:?}, {name}: {xml}");
                assert!(!xml.contains("_x005F_x005F_"), "{reader:?}, {name}: {xml}");
            }
        }
    }
}

// The names of sheets and the defined names keep the escapes of the file, and so does what reads
// them.
#[test]
fn a_sheet_and_a_name_that_read_as_an_escape_are_still_found() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        write(&path, "text");
        replace_in_parts(&path, "NAMED", "_x005F_x0042_");
        let mut book = opened(&path, reader);
        book.rename_sheet(DATA, "_x0041_").unwrap();
        book.set_input(DATA, at("E1"), "3").unwrap();
        book.set_input(DATA, at("E2"), "=_x0041_!E1*2").unwrap();
        for value in ["4", "5"] {
            save(&book, &path);
            book = opened(&path, reader);
            book.set_input(DATA, at("E1"), value).unwrap();
            let doubled = (value.parse::<u32>().unwrap() * 2).to_string();
            assert_eq!(book.cell(DATA, at("E2")).text, doubled, "{reader:?}");
            let of_name = book.input(DATA, at("A2"));
            book.set_input(DATA, at("A2"), &of_name).unwrap();
            assert_eq!(book.cell(DATA, at("A2")).text, "text", "{reader:?}");
        }
    }
}

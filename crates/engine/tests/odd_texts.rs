// Spec: opening never fails for a text a file may hold, and a text the user has in a cell is
// there after a save. XML cannot hold U+FFFE and U+FFFF, which the save writes as Excel's
// `_xHHHH_`.
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::path::Path;

use rust_xlsxwriter::{Note, Workbook as Source};
use zenkai_engine::{
    Engine, SaveTarget, Workbook, XlsxReader, open_xlsx, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, SheetId};

const SHEET: SheetId = SheetId(0);

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn save(book: &Workbook, path: &Path) {
    save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap();
}

fn assert_reopens(file: &Path, inputs: &[(&str, &str)]) {
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let opened = open_xlsx_with(file, reader).unwrap();
        assert_eq!(opened.fallback, None, "{reader:?}");
        for (at, text) in inputs {
            assert_eq!(
                opened.workbook.input(SHEET, pos(at)),
                *text,
                "{reader:?} {at}"
            );
        }
    }
}

#[test]
fn texts_with_characters_xml_cannot_hold_are_kept_by_every_save() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("texts.xlsx");
    let typed = [
        ("A1", "\u{FFFE}start"),
        ("A2", "mid\u{FFFF}dle"),
        ("A3", "\u{FFFD}\u{E000}"),
    ];
    let mut book = Workbook::new_empty().unwrap();
    for (at, text) in typed {
        book.set_input(SHEET, pos(at), text).unwrap();
    }
    save(&book, &file);
    assert_reopens(&file, &typed);

    let mut book = open_xlsx(&file).unwrap().workbook;
    book.set_input(SHEET, pos("A4"), "later\u{FFFE}").unwrap();
    save(&book, &file);
    assert_reopens(&file, &typed);
    assert_reopens(&file, &[("A4", "later\u{FFFE}")]);
}

fn with_empty_comment_text(file: &Path) {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(file).unwrap()).unwrap();
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let mut emptied = false;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().to_string();
        let mut content = Vec::new();
        entry.read_to_end(&mut content).unwrap();
        if name.starts_with("xl/comments") {
            let text = String::from_utf8(content).unwrap();
            assert!(text.contains("<t>gone</t>"), "{text}");
            content = text.replace("<t>gone</t>", "<t/>").into_bytes();
            emptied = true;
        }
        writer
            .start_file(name, zip::write::FileOptions::default())
            .unwrap();
        writer.write_all(&content).unwrap();
    }
    assert!(emptied);
    std::fs::write(file, writer.finish().unwrap().into_inner()).unwrap();
}

#[test]
fn a_workbook_with_an_empty_comment_opens_with_its_formulas() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("comment.xlsx");
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    sheet.write_formula(0, 0, "=1+1").unwrap();
    let note = Note::new("gone").add_author_prefix(false);
    sheet.insert_note(0, 0, &note).unwrap();
    source.save(&file).unwrap();
    with_empty_comment_text(&file);
    assert_reopens(&file, &[("A1", "=1+1")]);
}

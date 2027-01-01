// Spec: opening never fails for a text a file may hold, and a text the user has in a cell is
// there after a save. XML cannot hold U+FFFE and U+FFFF, which the save writes as Excel's
// `_xHHHH_`. A text added to a file is where other programs look for it and in the encoding
// they read it with.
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

fn edit_part(file: &Path, part: &str, edit: impl Fn(&str) -> String) {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(file).unwrap()).unwrap();
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let mut edited = false;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().to_string();
        let mut content = Vec::new();
        entry.read_to_end(&mut content).unwrap();
        if name.starts_with(part) {
            let text = String::from_utf8(content).unwrap();
            let changed = edit(&text);
            assert_ne!(changed, text);
            content = changed.into_bytes();
            edited = true;
        }
        writer
            .start_file(name, zip::write::FileOptions::default())
            .unwrap();
        writer.write_all(&content).unwrap();
    }
    assert!(edited);
    std::fs::write(file, writer.finish().unwrap().into_inner()).unwrap();
}

fn read_part(file: &Path, part: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(file).unwrap()).unwrap();
    let mut text = String::new();
    let mut entry = archive.by_name(part).unwrap();
    entry.read_to_string(&mut text).unwrap();
    text
}

fn save_commented(file: &Path) {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    sheet.write_formula(0, 0, "=1+1").unwrap();
    let note = Note::new("gone").add_author_prefix(false);
    sheet.insert_note(0, 0, &note).unwrap();
    source.save(file).unwrap();
}

#[test]
fn a_workbook_with_an_empty_comment_opens_with_its_formulas() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("comment.xlsx");
    save_commented(&file);
    edit_part(&file, "xl/comments", |text| {
        text.replace("<t>gone</t>", "<t/>")
    });
    assert_reopens(&file, &[("A1", "=1+1")]);
}

#[test]
fn a_workbook_with_line_breaks_between_its_comments_opens_with_its_formulas() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("comment.xlsx");
    save_commented(&file);
    edit_part(&file, "xl/comments", |text| {
        text.replace("<comment ", "\n  <comment ")
            .replace("</comment>", "</comment>\n")
    });
    assert_reopens(&file, &[("A1", "=1+1")]);
}

#[test]
fn an_escaped_character_of_a_text_inside_its_cell_is_read_and_saved() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("inline.xlsx");
    let mut source = Source::new();
    source.add_worksheet().write_number(0, 0, 1.0).unwrap();
    source.save(&file).unwrap();
    edit_part(&file, "xl/worksheets/sheet1.xml", |text| {
        text.replace(
            r#"<c r="A1"><v>1</v></c>"#,
            r#"<c r="A1" t="inlineStr"><is><t>a_x0009_b_x005F_x0009_</t></is></c>"#,
        )
    });
    let read = [("A1", "a\tb_x0009_")];
    assert_reopens(&file, &read);

    let mut book = open_xlsx(&file).unwrap().workbook;
    book.set_input(SHEET, pos("B1"), "new").unwrap();
    save(&book, &file);
    assert_reopens(&file, &read);
}

#[test]
fn a_text_added_to_a_file_goes_before_the_extensions_and_is_declared_as_utf8() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("strings.xlsx");
    let mut source = Source::new();
    source.add_worksheet().write_string(0, 0, "old").unwrap();
    source.save(&file).unwrap();
    let part = "xl/sharedStrings.xml";
    let extensions = r#"<extLst><ext uri="{0}"/></extLst></sst>"#;
    edit_part(&file, part, |text| {
        text.replace("UTF-8", "ISO-8859-1")
            .replace("<sst ", r#"<sst xmlns:q='urn:a"b' "#)
            .replace("</sst>", extensions)
    });

    let mut book = open_xlsx(&file).unwrap().workbook;
    book.set_input(SHEET, pos("A2"), "año").unwrap();
    save(&book, &file);
    let saved = read_part(&file, part);
    assert!(saved.contains(r#"encoding="UTF-8""#), "{saved}");
    assert!(saved.contains(r#"xmlns:q='urn:a"b'"#), "{saved}");
    let end = format!("<si><t>año</t></si>{extensions}");
    assert!(saved.ends_with(&end), "{saved}");
    assert_reopens(&file, &[("A1", "old"), ("A2", "año")]);
}

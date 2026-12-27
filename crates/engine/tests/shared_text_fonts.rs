// The fonts inside a text of the shared list, which the model does not hold (#971).
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use rust_xlsxwriter::{Format, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, SheetId};

const FIRST: SheetId = SheetId(0);
const SECOND: SheetId = SheetId(1);
const LETTERS: &str = "plain bold";
const PLAIN: &str = "<si><t>plain bold</t></si>";

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

// A1 of the first sheet holds a word in bold, and the second sheet holds the same with a word in
// italics.
fn source(dir: &Path) -> PathBuf {
    let path = dir.join("shared.xlsx");
    let mut book = Source::new();
    for font in [Format::new().set_bold(), Format::new().set_italic()] {
        let plain = Format::new();
        let sheet = book.add_worksheet();
        sheet
            .write_rich_string(0, 0, &[(&plain, "plain "), (&font, "bold")])
            .unwrap();
        sheet.write_string(1, 0, "other").unwrap();
    }
    book.save(&path).unwrap();
    path
}

fn part(path: &Path, name: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    let mut entry = archive.by_name(name).unwrap();
    entry.read_to_string(&mut text).unwrap();
    text
}

// The <si> of the shared string a cell of the first or the second sheet names.
fn item(path: &Path, sheet: usize, cell: &str) -> String {
    let xml = part(path, &format!("xl/worksheets/sheet{sheet}.xml"));
    let sheet = roxmltree::Document::parse(&xml).unwrap();
    let cell = sheet
        .descendants()
        .find(|node| node.attribute("r") == Some(cell))
        .unwrap();
    assert_eq!(cell.attribute("t"), Some("s"));
    let value = cell.children().find(|node| node.has_tag_name("v")).unwrap();
    let number: usize = value.text().unwrap().parse().unwrap();
    let xml = part(path, "xl/sharedStrings.xml");
    let list = roxmltree::Document::parse(&xml).unwrap();
    let mut items = list.descendants().filter(|node| node.has_tag_name("si"));
    let item = items.nth(number).unwrap();
    xml[item.range()].to_string()
}

fn save(book: &Workbook, path: &Path) {
    save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap();
}

// The save after the undo of a deleted sheet writes the whole file.
fn write_whole(book: &mut Workbook, path: &Path) {
    book.delete_sheet(SECOND).unwrap();
    save(book, path);
    book.undo().unwrap();
    save(book, path);
}

#[test]
fn a_word_in_bold_of_the_shared_list_stays_in_a_file_written_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let before = [1, 2].map(|sheet| item(&path, sheet, "A1"));
    assert!(before[0].contains("<b/>"), "{before:?}");
    assert!(before[1].contains("<i/>"), "{before:?}");
    let mut book = open_xlsx(&path).unwrap().workbook;
    write_whole(&mut book, &path);
    assert_eq!([1, 2].map(|sheet| item(&path, sheet, "A1")), before);
    let reopened = open_xlsx(&path).unwrap().workbook;
    assert_eq!(reopened.input(FIRST, at("A1")), LETTERS);
}

#[test]
fn a_text_typed_like_one_of_the_shared_list_with_a_word_in_bold_is_plain() {
    for whole in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = source(dir.path());
        let before = item(&path, 1, "A1");
        let mut book = open_xlsx(&path).unwrap().workbook;
        book.set_input(FIRST, at("B1"), LETTERS).unwrap();
        match whole {
            true => write_whole(&mut book, &path),
            false => save(&book, &path),
        }
        assert_eq!(item(&path, 1, "B1"), PLAIN, "written whole: {whole}");
        assert_eq!(item(&path, 1, "A1"), before, "written whole: {whole}");

        // The next text typed in the saved file is plain too.
        let mut book = open_xlsx(&path).unwrap().workbook;
        book.set_input(FIRST, at("C1"), LETTERS).unwrap();
        save(&book, &path);
        assert_eq!(item(&path, 1, "C1"), PLAIN, "written whole: {whole}");
    }
}

// Gives B1 of the first sheet the letters of A1, held by the cell itself.
fn hold_the_letters_in_b1(path: &Path) {
    let bytes = std::fs::read(path).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let mut content = Vec::new();
        entry.read_to_end(&mut content).unwrap();
        if entry.name() == "xl/worksheets/sheet1.xml" {
            let cell = format!(r#"</c><c r="B1" t="inlineStr"><is><t>{LETTERS}</t></is></c>"#);
            let sheet = String::from_utf8(content).unwrap();
            content = sheet.replacen("</c>", &cell, 1).into_bytes();
        }
        writer
            .start_file(entry.name(), zip::write::FileOptions::default())
            .unwrap();
        writer.write_all(&content).unwrap();
    }
    std::fs::write(path, writer.finish().unwrap().into_inner()).unwrap();
}

#[test]
fn a_plain_text_held_by_its_cell_does_not_take_the_fonts_of_the_shared_list() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    hold_the_letters_in_b1(&path);
    let before = item(&path, 1, "A1");
    let mut book = open_xlsx(&path).unwrap().workbook;
    assert_eq!(book.input(FIRST, at("B1")), LETTERS);
    write_whole(&mut book, &path);
    assert_eq!(item(&path, 1, "B1"), PLAIN);
    assert_eq!(item(&path, 1, "A1"), before);
}

#[test]
fn a_cell_left_as_it_was_keeps_its_fonts() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let before = item(&path, 1, "A1");
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(FIRST, at("A1"), LETTERS).unwrap();
    save(&book, &path);
    assert_eq!(item(&path, 1, "A1"), before);
}

#[test]
fn a_text_typed_after_the_book_was_out_of_memory_is_plain() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let before = item(&path, 1, "A1");
    let dump = dir.path().join("dump");
    let kept = open_xlsx(&path).unwrap().workbook.hibernate(&dump).unwrap();
    let mut book = Workbook::wake(&dump, &kept).unwrap();
    book.set_input(FIRST, at("B1"), LETTERS).unwrap();
    save(&book, &path);
    assert_eq!(item(&path, 1, "B1"), PLAIN);
    assert_eq!(item(&path, 1, "A1"), before);
}

#[test]
fn a_save_adds_to_the_list_only_the_texts_typed() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let list = |path: &Path| part(path, "xl/sharedStrings.xml");
    let items = |path: &Path| list(path).matches("<si>").count();
    let (as_opened, count) = (list(&path), items(&path));
    for round in 1..=3 {
        let mut book = open_xlsx(&path).unwrap().workbook;
        book.set_input(FIRST, at("D1"), &round.to_string()).unwrap();
        save(&book, &path);
        match round {
            1 => assert_eq!(list(&path), as_opened),
            _ => assert_eq!(items(&path), count + round - 1),
        }
        let mut book = open_xlsx(&path).unwrap().workbook;
        let text = format!("typed in round {round}");
        book.set_input(FIRST, at(&format!("E{round}")), &text)
            .unwrap();
        save(&book, &path);
        assert_eq!(items(&path), count + round);
    }
}

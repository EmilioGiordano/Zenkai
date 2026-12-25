// Spec: a workbook Zenkai saves opens again, however much text it holds, and a save that
// would write a file it could not open leaves the one on disk as it was.
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::path::Path;

use zenkai_engine::{
    Engine, EngineError, SaveTarget, Unsupported, Workbook, XlsxReader, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, ColIdx, RowIdx, SheetId};

const SHEET: SheetId = SheetId(0);
const STRINGS_PART: &str = "xl/sharedStrings.xml";
const PICTURE: &str = "xl/media/image1.png";
const WHOLE_PART_BYTES: usize = 64 * 1024 * 1024;
// Below the characters Excel allows in a cell.
const TEXT_BYTES: usize = 31_000;
const TEXTS: usize = WHOLE_PART_BYTES / TEXT_BYTES + 20;

fn cell(row: usize) -> CellPos {
    CellPos::new(RowIdx::clamped(row as i64), ColIdx::clamped(0))
}

// Ten copies of each block of letters: quick to compress, and far below the ratio of a zip
// bomb.
fn text(number: usize, bytes: usize) -> String {
    let mut state = number as u64 + 1;
    let mut text = String::with_capacity(bytes + 1_000);
    while text.len() < bytes {
        let block: String = (0..100)
            .map(|_| {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                char::from(b'a' + ((state >> 33) % 26) as u8)
            })
            .collect();
        text.push_str(&block.repeat(10));
    }
    text.truncate(bytes);
    text
}

fn save(book: &Workbook, path: &Path) -> Result<(), EngineError> {
    save_xlsx(book.save_snapshot(path, SaveTarget::Document)?)
}

fn strings_bytes(path: &Path) -> u64 {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    archive.by_name(STRINGS_PART).unwrap().size()
}

fn assert_holds_the_texts(book: &Workbook, from: usize) {
    for row in from..TEXTS {
        assert!(
            book.input(SHEET, cell(row)) == text(row, TEXT_BYTES),
            "row {row} reads back another text"
        );
    }
}

fn small_file(path: &Path) {
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    for row in 0..TEXTS {
        sheet
            .write_string(row as u32, 0, format!("text {row}"))
            .unwrap();
    }
    source.save(path).unwrap();
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reader {
    Streaming,
    // A comment among the rows leaves the file to it.
    Fallback,
}

// More text than the whole-part cap, not compressed so that opening it takes less. The first
// text has a phonetic run.
fn large_file(path: &Path, reader: Reader) {
    small_file(path);
    let bytes = std::fs::read(path).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let stored =
        zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().to_string();
        let mut body = String::new();
        entry.read_to_string(&mut body).unwrap();
        if name == STRINGS_PART {
            let items: String = (0..TEXTS)
                .map(|row| {
                    let run = match row {
                        0 => "<rPh sb=\"0\" eb=\"1\"><t>read</t></rPh>",
                        _ => "",
                    };
                    format!("<si><t>{}</t>{run}</si>", text(row, TEXT_BYTES))
                })
                .collect();
            body = format!(
                "<sst xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">{items}</sst>"
            );
            assert!(body.len() > WHOLE_PART_BYTES);
        } else if name == "xl/worksheets/sheet1.xml" && reader == Reader::Fallback {
            body = body.replacen("<sheetData>", "<sheetData><!-- not streamed -->", 1);
        }
        writer.start_file(name, stored).unwrap();
        writer.write_all(body.as_bytes()).unwrap();
    }
    writer.finish().unwrap();
}

#[test]
fn texts_past_the_whole_part_cap_written_whole_open_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("typed.xlsx");
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = (0..TEXTS).map(|row| vec![text(row, TEXT_BYTES)]).collect();
    book.set_inputs(SHEET, cell(0), &rows).unwrap();
    drop(rows);
    save(&book, &path).unwrap();
    drop(book);
    assert!(strings_bytes(&path) > WHOLE_PART_BYTES as u64);

    let opened = open_xlsx_with(&path, XlsxReader::Fast).unwrap();
    assert_eq!(opened.fallback, None);
    assert_holds_the_texts(&opened.workbook, 0);
}

// The save copies the texts, all of them compressed again, and adds one.
#[test]
fn texts_past_the_whole_part_cap_open_save_and_open_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("texts.xlsx");
    large_file(&path, Reader::Streaming);
    let opened = open_xlsx_with(&path, XlsxReader::Fast).unwrap();
    assert_eq!(opened.fallback, None);
    assert_eq!(opened.unsupported, [Unsupported::Phonetic]);
    let mut book = opened.workbook;
    book.set_input(SHEET, cell(0), "typed later").unwrap();
    save(&book, &path).unwrap();
    drop(book);
    assert!(strings_bytes(&path) > WHOLE_PART_BYTES as u64);

    let book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    assert_eq!(book.input(SHEET, cell(0)), "typed later");
    assert_holds_the_texts(&book, 1);
}

#[test]
fn texts_past_the_whole_part_cap_open_on_the_fallback_reader() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fallback.xlsx");
    large_file(&path, Reader::Fallback);
    let opened = open_xlsx_with(&path, XlsxReader::Fast).unwrap();
    assert!(opened.fallback.is_some(), "IronCalc's reader opens it");
    assert_eq!(opened.unsupported, [Unsupported::Phonetic]);
    assert_holds_the_texts(&opened.workbook, 0);
}

#[test]
fn a_save_that_would_not_open_again_leaves_the_file_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kept.xlsx");
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, cell(0), "kept").unwrap();
    save(&book, &path).unwrap();
    // Only a save that copies the parts it does not change keeps a picture.
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path);
    let mut writer = zip::ZipWriter::new_append(file.unwrap()).unwrap();
    writer
        .start_file(PICTURE, zip::write::FileOptions::default())
        .unwrap();
    writer.finish().unwrap();
    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    let before = std::fs::read(&path).unwrap();

    book.set_input(SHEET, cell(1), &text(1, WHOLE_PART_BYTES + 1))
        .unwrap();
    let error = save(&book, &path).unwrap_err();
    assert!(matches!(error, EngineError::VerifyFailed(_)), "{error}");
    let message = error.to_string();
    assert!(message.contains(STRINGS_PART), "{message}");
    assert!(message.contains("left untouched"), "{message}");
    assert!(
        message.contains("a cell holds a text larger than 64 MB; shorten it"),
        "{message}"
    );
    assert!(std::fs::read(&path).unwrap() == before, "the file changed");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

    // The history still holds the long text.
    book.set_input(SHEET, cell(1), "shorter").unwrap();
    save(&book, &path).unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
    assert!(archive.by_name(PICTURE).is_ok());
    let reopened = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    assert_eq!(reopened.input(SHEET, cell(0)), "kept");
    assert_eq!(reopened.input(SHEET, cell(1)), "shorter");
}

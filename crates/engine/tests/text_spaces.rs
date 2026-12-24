// Spec: a text keeps the spaces, tabs and line breaks at its ends through every save. Excel
// trims an element's content unless it says xml:space="preserve".
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::path::Path;

use proptest::prelude::*;
use rust_xlsxwriter::{Formula, Workbook as Source};
use zenkai_engine::{
    Engine, SaveTarget, Workbook, XlsxReader, open_xlsx, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, ColIdx, RowIdx, SheetId};

const SHEET: SheetId = SheetId(0);
const STRINGS_PART: &str = "xl/sharedStrings.xml";
const SHEET_PART: &str = "xl/worksheets/sheet1.xml";
const TEXTS: [&str; 6] = [
    "  two spaces",
    "trailing ",
    "\ttabbed\t",
    "\nbroken\r\n",
    "   ",
    "in  side",
];

fn pos(row: i64, col: i64) -> CellPos {
    CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col))
}

fn save(book: &Workbook, path: &Path) {
    save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap();
}

fn part(file: &Path, name: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(file).unwrap()).unwrap();
    let mut text = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn assert_reopens(file: &Path, inputs: &[(CellPos, &str)]) {
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let book = open_xlsx_with(file, reader).unwrap().workbook;
        for (at, text) in inputs {
            assert_eq!(book.input(SHEET, *at), *text, "{reader:?} {at:?}");
        }
    }
}

// Every <t> with white space at an end says so, no other one does, and each text is there.
fn assert_strings_written(file: &Path, texts: &[&str]) {
    let xml = part(file, STRINGS_PART);
    let document = roxmltree::Document::parse(&xml).unwrap();
    let mut written = Vec::new();
    for node in document
        .descendants()
        .filter(|node| node.tag_name().name() == "t")
    {
        let text = node.text().unwrap_or_default();
        let padded = [text.chars().next(), text.chars().last()]
            .iter()
            .any(|end| matches!(end, Some(' ' | '\t' | '\n' | '\r')));
        let preserved =
            node.attribute(("http://www.w3.org/XML/1998/namespace", "space")) == Some("preserve");
        assert_eq!(preserved, padded, "{text:?} in {xml}");
        written.push(text.to_string());
    }
    for text in texts {
        assert!(written.iter().any(|held| held == text), "{text:?}: {xml}");
    }
}

fn in_first_column<'a>(texts: &[&'a str]) -> Vec<(CellPos, &'a str)> {
    texts
        .iter()
        .zip(0..)
        .map(|(text, row)| (pos(row, 0), *text))
        .collect()
}

fn typed(inputs: &[(CellPos, &str)]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (at, text) in inputs {
        book.set_input(SHEET, *at, text).unwrap();
    }
    book
}

#[test]
fn a_first_save_keeps_the_spaces_of_typed_texts_and_formula_results() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("book.xlsx");
    let mut inputs = in_first_column(&TEXTS);
    // A formula, a dynamic array and the cell it spills into.
    inputs.push((pos(0, 1), "=\" x \""));
    inputs.push((pos(0, 2), "=A1:A2"));
    let book = typed(&inputs);
    save(&book, &file);

    assert_strings_written(&file, &TEXTS);
    assert!(part(&file, STRINGS_PART).contains("<t>in  side</t>"));
    let sheet = part(&file, SHEET_PART);
    for value in ["  two spaces", " x ", "trailing "] {
        let element = format!("<v xml:space=\"preserve\">{value}</v>");
        assert!(sheet.contains(&element), "{value:?}: {sheet}");
    }
    assert_reopens(&file, &inputs);
}

#[test]
fn a_formula_result_without_spaces_at_its_ends_is_written_as_before() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("book.xlsx");
    save(&typed(&[(pos(0, 0), "=\"a b\"")]), &file);
    let sheet = part(&file, SHEET_PART);
    assert!(sheet.contains("<v>a b</v>"), "{sheet}");
}

// Written by another application, which marks its own padded strings.
fn another_applications_file(path: &Path) {
    let mut book = Source::new();
    let sheet = book.add_worksheet();
    sheet.write_string(0, 0, "  theirs  ").unwrap();
    sheet.write_string(1, 0, "plain").unwrap();
    sheet
        .write_formula(2, 0, Formula::new("=A1").set_result("  theirs  "))
        .unwrap();
    book.save(path).unwrap();
}

#[test]
fn a_save_after_one_edit_keeps_the_spaces_of_old_and_new_texts() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("book.xlsx");
    another_applications_file(&file);
    let mut book = open_xlsx(&file).unwrap().workbook;
    book.set_input(SHEET, pos(3, 0), "  added ").unwrap();
    book.set_input(SHEET, pos(4, 0), "=A4").unwrap();
    save(&book, &file);

    // The strings part was appended to, not written again: it lost its counts.
    assert!(!part(&file, STRINGS_PART).contains("uniqueCount"));
    assert_strings_written(&file, &["  theirs  ", "plain", "  added "]);
    let sheet = part(&file, SHEET_PART);
    assert!(
        sheet.contains("<v xml:space=\"preserve\">  added </v>"),
        "{sheet}"
    );
    assert_reopens(
        &file,
        &[
            (pos(0, 0), "  theirs  "),
            (pos(2, 0), "=A1"),
            (pos(3, 0), "  added "),
        ],
    );
}

#[test]
fn a_save_after_renaming_a_sheet_keeps_the_spaces_of_every_text() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("book.xlsx");
    another_applications_file(&file);
    let mut book = open_xlsx(&file).unwrap().workbook;
    book.rename_sheet(SHEET, "Renamed").unwrap();
    save(&book, &file);

    assert!(part(&file, STRINGS_PART).contains("uniqueCount"));
    assert_strings_written(&file, &["  theirs  ", "plain"]);
    assert_reopens(&file, &[(pos(0, 0), "  theirs  "), (pos(1, 0), "plain")]);
}

fn with_part_edited(source: &Path, target: &Path, name: &str, edit: impl Fn(&str) -> String) {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(source).unwrap()).unwrap();
    let mut written = zip::ZipWriter::new(std::fs::File::create(target).unwrap());
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        if entry.name() == name {
            bytes = edit(std::str::from_utf8(&bytes).unwrap()).into_bytes();
        }
        written
            .start_file(entry.name(), zip::write::FileOptions::default())
            .unwrap();
        written.write_all(&bytes).unwrap();
    }
    written.finish().unwrap();
}

#[test]
fn a_header_that_keeps_its_spaces_still_says_so_after_a_save() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.xlsx");
    let file = dir.path().join("book.xlsx");
    let mut theirs = Source::new();
    let sheet = theirs.add_worksheet();
    sheet.set_header("&Cmarked");
    sheet.set_footer("&Cplain");
    theirs.save(&source).unwrap();
    with_part_edited(&source, &file, SHEET_PART, |xml| {
        let marked = xml.replace(
            "<oddHeader>&amp;Cmarked</oddHeader>",
            "<oddHeader xml:space=\"preserve\">&amp;C  padded  </oddHeader>",
        );
        assert_ne!(marked, xml);
        marked
    });

    for edit in [false, true] {
        let mut book = open_xlsx(&file).unwrap().workbook;
        if edit {
            book.set_input(SHEET, pos(0, 0), "1").unwrap();
        } else {
            book.rename_sheet(SHEET, "Renamed").unwrap();
        }
        save(&book, &file);
        let sheet = part(&file, SHEET_PART);
        assert!(
            sheet.contains("<oddHeader xml:space=\"preserve\">&amp;C  padded  </oddHeader>"),
            "{sheet}"
        );
        assert!(
            sheet.contains("<oddFooter>&amp;Cplain</oddFooter>"),
            "{sheet}"
        );
    }
}

// No letters that spell a boolean or an error, and nothing that reads as a number.
fn text() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => "[ \t\r\n]{0,3}[xyzé&<_]([xyzé&<_ \n]{0,5}[xyzé&<_])?[ \t\r\n]{0,3}",
        1 => "[ \t\r\n]{1,4}",
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn every_text_survives_each_kind_of_save(
        texts in prop::collection::vec(text(), 1..6),
        added in text(),
    ) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("book.xlsx");
        let mut texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        let mut book = typed(&in_first_column(&texts));
        save(&book, &file);
        assert_strings_written(&file, &texts);
        assert_reopens(&file, &in_first_column(&texts));

        let at = pos(i64::try_from(texts.len()).unwrap(), 0);
        book.set_input(SHEET, at, &added).unwrap();
        texts.push(&added);
        save(&book, &file);
        assert_strings_written(&file, &texts);
        assert_reopens(&file, &in_first_column(&texts));

        book.rename_sheet(SHEET, "Renamed").unwrap();
        save(&book, &file);
        assert_strings_written(&file, &texts);
        assert_reopens(&file, &in_first_column(&texts));
    }
}

// Spec: a text keeps the spaces, tabs and line breaks at its ends through every save. Excel
// trims an element's content unless it says xml:space="preserve".
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::path::Path;

use proptest::prelude::*;
use rust_xlsxwriter::{Chart, ChartType, Formula, Workbook as Source};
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
        let opened = open_xlsx_with(file, reader).unwrap();
        assert_eq!(opened.fallback, None, "{reader:?}");
        let book = opened.workbook;
        for (at, text) in inputs {
            assert_eq!(book.input(SHEET, *at), *text, "{reader:?} {at:?}");
        }
    }
}

fn assert_marked_when_padded(node: roxmltree::Node, xml: &str) {
    let text = node.text().unwrap_or_default();
    let padded = [text.chars().next(), text.chars().last()]
        .iter()
        .any(|end| matches!(end, Some(' ' | '\t' | '\n' | '\r')));
    let preserved =
        node.attribute(("http://www.w3.org/XML/1998/namespace", "space")) == Some("preserve");
    assert_eq!(preserved, padded, "{text:?} in {xml}");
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
        assert_marked_when_padded(node, &xml);
        written.push(node.text().unwrap_or_default().to_string());
    }
    for text in texts {
        assert!(written.iter().any(|held| held == text), "{text:?}: {xml}");
    }
}

fn assert_results_written(file: &Path, results: usize) {
    let xml = part(file, SHEET_PART);
    let document = roxmltree::Document::parse(&xml).unwrap();
    let mut seen = 0;
    for value in document.descendants().filter(|node| {
        node.tag_name().name() == "v"
            && node.parent().and_then(|cell| cell.attribute("t")) == Some("str")
    }) {
        assert_marked_when_padded(value, &xml);
        seen += 1;
    }
    assert_eq!(seen, results, "{xml}");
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

const PRESERVE: &str = " xml:space=\"preserve\"";
const UNMARKED_TEXTS: [&str; 5] = ["  two spaces", "trailing ", "\ttabbed\t", "   ", "plain"];

// What Zenkai 0.1.4 left: padded strings without the attribute. Returns the part as it was
// with it, which is what a repair must give back byte for byte.
fn unmarked_file(dir: &Path, file: &Path, edit: impl Fn(&str) -> String) -> (String, String) {
    let source = dir.join("source.xlsx");
    let mut theirs = Source::new();
    let sheet = theirs.add_worksheet();
    for (text, row) in UNMARKED_TEXTS.iter().zip(0..) {
        sheet.write_string(row, 0, *text).unwrap();
    }
    theirs.save(&source).unwrap();
    let marked = edit(&part(&source, STRINGS_PART));
    let unmarked = marked.replace(PRESERVE, "");
    with_part_edited(&source, file, STRINGS_PART, |_| unmarked.clone());
    (marked, unmarked)
}

fn opened_fast(file: &Path) -> Workbook {
    let opened = open_xlsx(file).unwrap();
    assert_eq!(opened.fallback, None);
    opened.workbook
}

#[test]
fn a_save_of_an_edit_marks_the_strings_the_file_left_unmarked() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("book.xlsx");
    // Another cell, the same text in another cell, the same text again in its own cell.
    for (at, input) in [
        (pos(0, 1), "7"),
        (pos(0, 2), "  two spaces"),
        (pos(0, 0), "  two spaces"),
    ] {
        let (marked, unmarked) = unmarked_file(dir.path(), &file, str::to_string);
        assert_ne!(marked, unmarked);
        let mut book = opened_fast(&file);
        book.set_input(SHEET, at, input).unwrap();
        save(&book, &file);
        assert_eq!(part(&file, STRINGS_PART), marked, "{input:?} at {at:?}");
        assert_reopens(&file, &in_first_column(&UNMARKED_TEXTS));

        book.set_input(SHEET, pos(9, 9), "8").unwrap();
        save(&book, &file);
        assert_eq!(part(&file, STRINGS_PART), marked, "a second save");
    }
}

#[test]
fn a_save_that_appends_strings_marks_the_old_ones_too() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("book.xlsx");
    unmarked_file(dir.path(), &file, str::to_string);
    let mut book = opened_fast(&file);
    book.set_input(SHEET, pos(5, 0), "new ").unwrap();
    save(&book, &file);
    assert!(!part(&file, STRINGS_PART).contains("uniqueCount"));
    let mut texts = UNMARKED_TEXTS.to_vec();
    texts.push("new ");
    assert_strings_written(&file, &texts);
    assert_reopens(&file, &in_first_column(&texts));
}

#[test]
fn the_texts_of_rich_runs_are_marked_and_phonetic_ones_are_left() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("book.xlsx");
    let (marked, _) = unmarked_file(dir.path(), &file, |xml| {
        let runs = concat!(
            "<si><r><t xml:space=\"preserve\">Hello </t></r>",
            "<r><rPr><b/></rPr><t>wide</t></r>",
            "<r><t xml:space=\"preserve\"> world</t></r>",
            "<rPh sb=\"0\" eb=\"1\"><t>reading</t></rPh></si>",
        );
        let with_runs = xml.replace("<si><t>plain</t></si>", runs);
        assert_ne!(with_runs, xml);
        with_runs
    });
    // A padded phonetic text stays as the file has it.
    let padded = |xml: &str| xml.replace("<t>reading</t>", "<t> reading </t>");
    let unmarked = padded(&part(&file, STRINGS_PART));
    with_part_edited(&file, &dir.path().join("padded.xlsx"), STRINGS_PART, |_| {
        unmarked.clone()
    });
    std::fs::copy(dir.path().join("padded.xlsx"), &file).unwrap();

    let mut book = opened_fast(&file);
    book.set_input(SHEET, pos(0, 1), "7").unwrap();
    save(&book, &file);
    assert_eq!(part(&file, STRINGS_PART), padded(&marked));
    assert_eq!(
        opened_fast(&file).input(SHEET, pos(4, 0)),
        "Hello wide world"
    );
}

#[test]
fn a_save_without_edits_leaves_the_strings_as_they_were() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("book.xlsx");
    let (_, unmarked) = unmarked_file(dir.path(), &file, str::to_string);
    save(&opened_fast(&file), &file);
    assert_eq!(part(&file, STRINGS_PART), unmarked);
}

#[test]
fn a_recovery_copy_leaves_the_strings_to_the_save_of_the_document() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("book.xlsx");
    let copy = dir.path().join("recovery.xlsx");
    let (marked, unmarked) = unmarked_file(dir.path(), &file, str::to_string);
    let mut book = opened_fast(&file);
    book.set_input(SHEET, pos(0, 1), "7").unwrap();
    save_xlsx(book.save_snapshot(&copy, SaveTarget::Copy).unwrap()).unwrap();
    assert_eq!(part(&copy, STRINGS_PART), unmarked);
    save(&book, &file);
    assert_eq!(part(&file, STRINGS_PART), marked);
}

#[test]
fn a_part_with_nothing_to_repair_keeps_its_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("book.xlsx");
    another_applications_file(&file);
    let before = part(&file, STRINGS_PART);
    let mut book = opened_fast(&file);
    book.set_input(SHEET, pos(0, 1), "7").unwrap();
    save(&book, &file);
    assert_eq!(part(&file, STRINGS_PART), before);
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
        let formulas: Vec<String> = (1..=texts.len() + 1).map(|row| format!("=A{row}")).collect();
        let cells = |texts: &[&str]| {
            let mut cells: Vec<(CellPos, String)> = Vec::new();
            for ((text, formula), row) in texts.iter().zip(&formulas).zip(0..) {
                cells.push((pos(row, 0), text.to_string()));
                cells.push((pos(row, 1), formula.clone()));
            }
            cells
        };
        let check = |texts: &[&str]| {
            assert_strings_written(&file, texts);
            assert_results_written(&file, texts.len());
            let cells = cells(texts);
            let inputs: Vec<(CellPos, &str)> =
                cells.iter().map(|(at, text)| (*at, text.as_str())).collect();
            assert_reopens(&file, &inputs);
        };
        let mut book = Workbook::new_empty().unwrap();
        for (at, text) in cells(&texts) {
            book.set_input(SHEET, at, &text).unwrap();
        }
        save(&book, &file);
        check(&texts);

        // On top of the first save, which the second copies from.
        let row = i64::try_from(texts.len()).unwrap();
        book.set_input(SHEET, pos(row, 0), &added).unwrap();
        book.set_input(SHEET, pos(row, 1), &formulas[texts.len()]).unwrap();
        texts.push(&added);
        save(&book, &file);
        check(&texts);

        book.rename_sheet(SHEET, "Renamed").unwrap();
        save(&book, &file);
        check(&texts);
    }
}

#[test]
fn a_comment_in_the_strings_part_keeps_the_save_copying_the_charts() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.xlsx");
    let file = dir.path().join("book.xlsx");
    let mut theirs = Source::new();
    let sheet = theirs.add_worksheet();
    sheet.write_string(0, 0, "  theirs  ").unwrap();
    sheet.write_number(1, 0, 5).unwrap();
    let mut chart = Chart::new(ChartType::Column);
    chart.add_series().set_values("Sheet1!$A$2:$A$3");
    sheet.insert_chart(4, 4, &chart).unwrap();
    theirs.save(&source).unwrap();
    let comment = "<!-- </sst -->";
    with_part_edited(&source, &file, STRINGS_PART, |xml| {
        xml.replacen("<si>", &format!("{comment}<si>"), 1)
    });

    let mut book = opened_fast(&file);
    book.set_input(SHEET, pos(2, 0), "  added ").unwrap();
    save(&book, &file);

    assert!(part(&file, STRINGS_PART).contains(comment));
    assert_strings_written(&file, &["  theirs  ", "  added "]);
    assert!(part(&file, "xl/charts/chart1.xml").contains("Sheet1!$A$2:$A$3"));
    assert_reopens(&file, &[(pos(0, 0), "  theirs  "), (pos(2, 0), "  added ")]);
}

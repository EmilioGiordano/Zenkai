// A relative link of a cell is read from the folder of its workbook. Excel, saving into another
// folder, writes the link again so that it still opens the same file (#771).
#![allow(clippy::unwrap_used)]

use std::fs::{File, create_dir_all};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use rust_xlsxwriter::{DocProperties, Formula, Url, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, SheetId};

const RELS: &str = "xl/worksheets/_rels/sheet1.xml.rels";

fn linked_book(path: &Path, targets: &[&str]) {
    create_dir_all(path.parent().unwrap()).unwrap();
    let mut book = Source::new();
    let sheet = book.add_worksheet();
    for (row, target) in (0u32..).zip(targets) {
        sheet.write_url(row, 0, Url::new(*target)).unwrap();
    }
    book.save(path).unwrap();
}

fn part(file: &Path, name: &str) -> String {
    let mut archive = zip::ZipArchive::new(File::open(file).unwrap()).unwrap();
    let mut text = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn save(book: &Workbook, path: &Path, kind: SaveTarget) {
    create_dir_all(path.parent().unwrap()).unwrap();
    save_xlsx(book.save_snapshot(path, kind).unwrap()).unwrap();
}

fn targets(path: &Path) -> Vec<String> {
    part(path, RELS)
        .split("Target=\"")
        .skip(1)
        .map(|rest| rest.split('"').next().unwrap().to_string())
        .collect()
}

fn opened(targets: &[&str]) -> (tempfile::TempDir, PathBuf, Workbook) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("x").join("from.xlsx");
    linked_book(&file, targets);
    let book = open_xlsx(&file).unwrap().workbook;
    (dir, file, book)
}

#[test]
fn a_copy_in_another_folder_links_to_the_same_files() {
    let (dir, _, book) = opened(&["file:///Book.xlsx", "file:///sub/Other.xlsx"]);
    for (folder, expected) in [
        ("x/sub", ["../Book.xlsx", "Other.xlsx"]),
        ("y", ["../x/Book.xlsx", "../x/sub/Other.xlsx"]),
        ("", ["x/Book.xlsx", "x/sub/Other.xlsx"]),
    ] {
        let copy = dir.path().join(folder).join("copy.xlsx");
        save(&book, &copy, SaveTarget::Document);
        assert_eq!(targets(&copy), expected, "{folder}");
    }
}

#[test]
fn an_edited_copy_links_to_the_same_files() {
    let (dir, _, mut book) = opened(&["file:///Book.xlsx"]);
    let cell = CellPos::parse_a1("C9").unwrap();
    book.set_input(SheetId(0), cell, "5").unwrap();
    let copy = dir.path().join("x/sub/copy.xlsx");
    save(&book, &copy, SaveTarget::Document);
    assert_eq!(targets(&copy), ["../Book.xlsx"]);
}

#[test]
fn a_save_in_the_same_folder_leaves_the_links_as_they_are() {
    let (dir, file, book) = opened(&["file:///Book.xlsx", "file:///sub/../Other.xlsx"]);
    let before = part(&file, RELS);
    let copy = dir.path().join("x/copy.xlsx");
    save(&book, &copy, SaveTarget::Document);
    assert_eq!(part(&copy, RELS), before);
    save(&book, &copy, SaveTarget::Document);
    assert_eq!(part(&copy, RELS), before);
}

#[test]
fn only_relative_links_change() {
    let (dir, _, book) = opened(&[
        "https://example.com/Book.xlsx",
        "mailto:a@example.com",
        "file:///C:/data/Book.xlsx",
        "file:///Book.xlsx",
    ]);
    let copy = dir.path().join("x/sub/copy.xlsx");
    save(&book, &copy, SaveTarget::Document);
    let written = targets(&copy);
    assert_eq!(
        written[..2],
        ["https://example.com/Book.xlsx", "mailto:a@example.com"]
    );
    assert!(written[2].ends_with("C:/data/Book.xlsx"), "{written:?}");
    assert!(!written[2].contains(".."), "{written:?}");
    assert_eq!(written[3], "../Book.xlsx");
}

#[test]
fn a_folder_whose_name_needs_escaping_is_written_as_an_address() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("50% of #1 & co").join("from.xlsx");
    linked_book(&file, &["file:///Book.xlsx"]);
    let book = open_xlsx(&file).unwrap().workbook;
    let copy = dir.path().join("y/copy.xlsx");
    save(&book, &copy, SaveTarget::Document);
    assert_eq!(
        targets(&copy),
        ["../50%25%20of%20%231%20&amp;%20co/Book.xlsx"]
    );
    let back = open_xlsx(&copy).unwrap().workbook;
    save(&back, &file, SaveTarget::Document);
    assert_eq!(targets(&file), ["Book.xlsx"]);
}

// Copies for recovery go to a folder of the app. Restored and saved where the workbook was, or
// anywhere else, the links are those of the workbook, not of the copy.
#[test]
fn recovered_work_links_to_the_files_of_the_workbook() {
    let links = ["Book.xlsx", "sub/Other.xlsx"];
    let (dir, file, book) = opened(&["file:///Book.xlsx", "file:///sub/Other.xlsx"]);
    let kept = dir.path().join("app/recovery/kept.xlsx");
    save(&book, &kept, SaveTarget::Copy);
    assert_eq!(targets(&kept), links);
    let mut recovered = open_xlsx(&kept).unwrap().workbook;
    recovered.read_links_of(Some(&file));
    let again = dir.path().join("app/recovery/again.xlsx");
    save(&recovered, &again, SaveTarget::Copy);
    assert_eq!(targets(&again), links);
    save(&recovered, &file, SaveTarget::Document);
    assert_eq!(targets(&file), links);
    let moved = dir.path().join("y/moved.xlsx");
    save(&recovered, &moved, SaveTarget::Document);
    assert_eq!(targets(&moved), ["../x/Book.xlsx", "../x/sub/Other.xlsx"]);
}

#[test]
fn recovered_work_of_an_unknown_file_keeps_its_links() {
    let (dir, _, book) = opened(&["file:///Book.xlsx"]);
    let kept = dir.path().join("app/recovery/kept.xlsx");
    save(&book, &kept, SaveTarget::Copy);
    let mut recovered = open_xlsx(&kept).unwrap().workbook;
    recovered.read_links_of(None);
    for name in ["y/once.xlsx", "twice.xlsx"] {
        let copy = dir.path().join(name);
        save(&recovered, &copy, SaveTarget::Document);
        assert_eq!(targets(&copy), ["Book.xlsx"]);
    }
}

// With a base for its links, a workbook reads them from there wherever it is.
#[test]
fn links_read_from_the_base_of_the_workbook_do_not_change() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("x/from.xlsx");
    create_dir_all(file.parent().unwrap()).unwrap();
    let mut book = Source::new();
    book.set_properties(&DocProperties::new().set_hyperlink_base("C:/base"));
    let url = Url::new("file:///Book.xlsx");
    book.add_worksheet().write_url(0, 0, url).unwrap();
    book.save(&file).unwrap();
    let copy = dir.path().join("x/sub/copy.xlsx");
    let book = open_xlsx(&file).unwrap().workbook;
    save(&book, &copy, SaveTarget::Document);
    assert_eq!(targets(&copy), ["Book.xlsx"]);
}

const LINK: &str = "xl/externalLinks/externalLink1.xml";
const LINK_RELS: &str = "xl/externalLinks/_rels/externalLink1.xml.rels";

// With a formula that reads the workbook `target`, which the library cannot write.
fn book_reading_another(path: &Path, base: &str, target: &str) {
    create_dir_all(path.parent().unwrap()).unwrap();
    let mut book = Source::new();
    book.set_properties(&DocProperties::new().set_hyperlink_base(base));
    let formula = Formula::new("=[1]Sheet1!A1").set_result("5");
    book.add_worksheet().write_formula(0, 0, formula).unwrap();
    let bytes = book.save_to_buffer().unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut written = zip::ZipWriter::new(File::create(path).unwrap());
    let options = zip::write::FileOptions::default();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let mut text = String::new();
        entry.read_to_string(&mut text).unwrap();
        for (before, added) in [
            (
                "</Types>",
                r#"<Override PartName="/xl/externalLinks/externalLink1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.externalLink+xml"/>"#,
            ),
            (
                "<calcPr",
                r#"<externalReferences><externalReference r:id="rId99"/></externalReferences>"#,
            ),
        ] {
            text = text.replace(before, &format!("{added}{before}"));
        }
        if entry.name() == "xl/_rels/workbook.xml.rels" {
            text = text.replace(
                "</Relationships>",
                r#"<Relationship Id="rId99" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLink" Target="externalLinks/externalLink1.xml"/></Relationships>"#,
            );
        }
        written.start_file(entry.name(), options).unwrap();
        written.write_all(text.as_bytes()).unwrap();
    }
    let rels = format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLinkPath" Target="{target}" TargetMode="External"/></Relationships>"#
    );
    let link = r#"<externalLink xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><externalBook xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:id="rId1"><sheetNames><sheetName val="Sheet1"/></sheetNames></externalBook></externalLink>"#;
    for (name, text) in [(LINK, link), (LINK_RELS, &rels)] {
        written.start_file(name, options).unwrap();
        written.write_all(text.as_bytes()).unwrap();
    }
    written.finish().unwrap();
}

#[test]
fn a_formula_of_a_copy_reads_the_same_workbook() {
    for base in ["", "C:/base"] {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("x/from.xlsx");
        book_reading_another(&file, base, "Book.xlsx");
        let book = open_xlsx(&file).unwrap().workbook;
        let copy = dir.path().join("x/sub/copy.xlsx");
        save(&book, &copy, SaveTarget::Document);
        let written = part(&copy, LINK_RELS);
        assert!(written.contains(r#"Target="../Book.xlsx""#), "{written}");
        assert_eq!(part(&copy, LINK), part(&file, LINK));
    }
}

// A file of another kind is written whole, with the links read when the workbook was opened.
#[test]
fn a_save_that_writes_every_part_reads_the_same_workbook() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("x/from.xlsx");
    book_reading_another(&file, "", "Book.xlsx");
    let book = open_xlsx(&file).unwrap().workbook;
    let target = |file: &Path| part(file, LINK_RELS).contains(r#"Target="../../x/Book.xlsx""#);
    let first = dir.path().join("y/copy.xlsx");
    save(&book, &first, SaveTarget::Document);
    let whole = dir.path().join("y/deep/copy.xlsm");
    save(&book, &whole, SaveTarget::Document);
    assert!(target(&whole), "{}", part(&whole, LINK_RELS));
    let kept = dir.path().join("recovery/kept.xlsx");
    save(&book, &kept, SaveTarget::Copy);
    assert!(target(&kept), "{}", part(&kept, LINK_RELS));
}

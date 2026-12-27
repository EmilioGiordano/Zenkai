// A relative link of a cell is read from the folder of its workbook. Excel, saving into another
// folder, writes the link again so that it still opens the same file (#771).
#![allow(clippy::unwrap_used)]

use std::fs::{File, create_dir_all};
use std::io::Read;
use std::path::{Path, PathBuf};

use rust_xlsxwriter::{DocProperties, Url, Workbook as Source};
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
    let (dir, _, book) = opened(&["external:Book.xlsx", "external:sub/Other.xlsx"]);
    for (folder, expected) in [
        ("x/sub", ["../Book.xlsx", "Other.xlsx"]),
        ("y", ["../x/Book.xlsx", "../x/sub/Other.xlsx"]),
        ("", ["x/Book.xlsx", "x/sub/Other.xlsx"]),
    ] {
        let copy = dir.path().join(folder).join("copy.xlsx");
        save(&book, &copy, SaveTarget::Copy);
        assert_eq!(targets(&copy), expected, "{folder}");
    }
}

#[test]
fn an_edited_copy_links_to_the_same_files() {
    let (dir, _, mut book) = opened(&["external:Book.xlsx"]);
    let cell = CellPos::parse_a1("C9").unwrap();
    book.set_input(SheetId(0), cell, "5").unwrap();
    let copy = dir.path().join("x/sub/copy.xlsx");
    save(&book, &copy, SaveTarget::Document);
    assert_eq!(targets(&copy), ["../Book.xlsx"]);
}

#[test]
fn a_save_in_the_same_folder_leaves_the_links_as_they_are() {
    let (dir, file, book) = opened(&["external:Book.xlsx", "external:sub/../Other.xlsx"]);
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
        "external:Book.xlsx",
    ]);
    let copy = dir.path().join("x/sub/copy.xlsx");
    save(&book, &copy, SaveTarget::Copy);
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
    linked_book(&file, &["external:Book.xlsx"]);
    let book = open_xlsx(&file).unwrap().workbook;
    let copy = dir.path().join("y/copy.xlsx");
    save(&book, &copy, SaveTarget::Copy);
    assert_eq!(
        targets(&copy),
        ["../50%25%20of%20%231%20&amp;%20co/Book.xlsx"]
    );
    let back = open_xlsx(&copy).unwrap().workbook;
    save(&back, &file, SaveTarget::Document);
    assert_eq!(targets(&file), ["Book.xlsx"]);
}

// The work kept in the recovery folder is opened from there and saved where the workbook was.
#[test]
fn work_recovered_from_another_folder_links_to_the_same_files() {
    let (dir, file, book) = opened(&["external:Book.xlsx", "external:sub/Other.xlsx"]);
    let kept = dir.path().join("app/recovery/kept.xlsx");
    save(&book, &kept, SaveTarget::Copy);
    let recovered = open_xlsx(&kept).unwrap().workbook;
    save(&recovered, &file, SaveTarget::Document);
    assert_eq!(targets(&file), ["Book.xlsx", "sub/Other.xlsx"]);
}

// With a base for its links, a workbook reads them from there wherever it is.
#[test]
fn links_read_from_the_base_of_the_workbook_do_not_change() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("x/from.xlsx");
    create_dir_all(file.parent().unwrap()).unwrap();
    let mut book = Source::new();
    book.set_properties(&DocProperties::new().set_hyperlink_base("C:/base"));
    let url = Url::new("external:Book.xlsx");
    book.add_worksheet().write_url(0, 0, url).unwrap();
    book.save(&file).unwrap();
    let copy = dir.path().join("x/sub/copy.xlsx");
    let book = open_xlsx(&file).unwrap().workbook;
    save(&book, &copy, SaveTarget::Copy);
    assert_eq!(targets(&copy), ["Book.xlsx"]);
}

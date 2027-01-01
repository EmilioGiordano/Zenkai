// What a defined name holds besides its text, such as its comment or that it is hidden, follows
// the name through edits, undo and every way of saving (#1172).
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use zenkai_types::{CellPos, Range, RowIdx, SheetId};

use crate::file::open_xlsx_with;
use crate::save::{SaveTarget, save_xlsx};
use crate::workbook::{Engine, Workbook};
use crate::xlsx_read::XlsxReader;

const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];
const WORKBOOK_PART: &str = "xl/workbook.xml";
// Only a save that copies the part from the file keeps it.
const COPIED: &str = r#"<fileVersion appName="xl"/>"#;
const FIRST: SheetId = SheetId(0);

// The text `_x000a_` is how Excel writes a line break, so it stays as it is.
const EVERY: &str = concat!(
    r#"comment="a &lt; b &amp; &quot;c&quot;&#10;_x000a_d" customMenu="Menu" description="What" "#,
    r#"help="Help" statusBar="Bar" hidden="1" function="1" vbProcedure="0" xlm="false" "#,
    r#"functionGroupId="14" shortcutKey="k" publishToServer="true" workbookParameter="1""#,
);
const EVERY_READ: &str = concat!(
    " comment=a < b & \"c\"\n_x000a_d customMenu=Menu description=What function=1 ",
    "functionGroupId=14 help=Help hidden=1 publishToServer=true shortcutKey=k statusBar=Bar ",
    "vbProcedure=0 workbookParameter=1 xlm=false",
);

fn workbook_part(path: &Path) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    let mut part = archive.by_name(WORKBOOK_PART).unwrap();
    part.read_to_string(&mut text).unwrap();
    text
}

fn save(book: &Workbook, path: &Path, target: SaveTarget) {
    save_xlsx(book.save_snapshot(path, target).unwrap()).unwrap();
}

// Changes the workbook part of the file with `change`.
fn change_workbook_part(path: &Path, change: impl Fn(String) -> String) {
    let mut plain = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..plain.len() {
        let mut entry = plain.by_index(index).unwrap();
        let mut text = String::new();
        entry.read_to_string(&mut text).unwrap();
        if entry.name() == WORKBOOK_PART {
            text = change(text);
        }
        zip.start_file(entry.name(), zip::write::FileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    std::fs::write(path, zip.finish().unwrap().into_inner()).unwrap();
}

fn with_before(text: &str, tag: &str, added: &str) -> String {
    assert!(text.contains(tag), "{text}");
    text.replacen(tag, &format!("{added}{tag}"), 1)
}

// The file of `book` with `names` after its own ones.
fn file_of(book: &Workbook, dir: &Path, names: &str) -> PathBuf {
    let path = dir.join("book.xlsx");
    save(book, &path, SaveTarget::Document);
    change_workbook_part(&path, |text| {
        let text = with_before(&text, "<bookViews>", COPIED);
        with_before(&text, "</definedNames>", names)
    });
    path
}

fn two_sheets() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.add_sheet().unwrap();
    book.select_sheet(FIRST);
    book
}

fn name(attributes: &str) -> String {
    format!(r#"<definedName name="Rate" {attributes}>Sheet1!$A$1</definedName>"#)
}

fn open(path: &Path, reader: XlsxReader) -> Workbook {
    let opened = open_xlsx_with(path, reader).unwrap();
    assert_eq!(opened.fallback, None, "{reader:?}");
    opened.workbook
}

fn open_with_names(dir: &Path, names: &str) -> Workbook {
    open(&file_of(&two_sheets(), dir, names), XlsxReader::Fast)
}

// Another kind of file, so no part is copied.
fn saved_whole(book: &Workbook, dir: &Path) -> PathBuf {
    let path = dir.join("whole.xlsm");
    if path.exists() {
        std::fs::remove_file(&path).unwrap();
    }
    save(book, &path, SaveTarget::Document);
    assert!(!workbook_part(&path).contains(COPIED), "a part was copied");
    path
}

// Each name of the file with the place of its sheet, and then its other attributes, sorted.
fn written(path: &Path) -> Vec<String> {
    let part = workbook_part(path);
    let document = roxmltree::Document::parse(&part).unwrap();
    document
        .descendants()
        .filter(|node| node.has_tag_name("definedName"))
        .map(|node| {
            let sheet = node.attribute("localSheetId");
            let sheet = sheet.map(|place| format!("@{place}")).unwrap_or_default();
            let mut held: Vec<String> = node
                .attributes()
                .filter(|held| !["name", "localSheetId"].contains(&held.name()))
                .map(|held| format!(" {}={}", held.name(), held.value()))
                .collect();
            held.sort();
            let name = node.attribute("name").unwrap();
            format!("{name}{sheet}:{}", held.concat())
        })
        .collect()
}

fn names_of(book: &Workbook, dir: &Path) -> Vec<String> {
    written(&saved_whole(book, dir))
}

fn refers_to(path: &Path) -> String {
    let part = workbook_part(path);
    let document = roxmltree::Document::parse(&part).unwrap();
    let mut nodes = document.descendants();
    let name = nodes.find(|node| node.has_tag_name("definedName")).unwrap();
    name.text().unwrap().to_string()
}

#[test]
fn a_whole_save_keeps_every_attribute_of_a_name() {
    let names = format!(
        r#"{}<definedName name="Local" localSheetId="1" hidden="1">Sheet2!$A$1</definedName>"#,
        name(EVERY)
    );
    let expected = [
        format!("Rate:{EVERY_READ}"),
        "Local@1: hidden=1".to_string(),
    ];
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let source = file_of(&two_sheets(), dir.path(), &names);
        assert_eq!(written(&source), expected);
        let whole = saved_whole(&open(&source, reader), dir.path());
        assert_eq!(written(&whole), expected, "{reader:?}");
        for reader in READERS {
            let again = open(&whole, reader);
            assert_eq!(names_of(&again, dir.path()), expected, "{reader:?}");
        }
    }
}

#[test]
fn a_whole_save_keeps_the_comment_of_a_name_that_excel_wrote() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../vendor/ironcalc/tests/calc_tests/LOGICAL/LAMBDA.xlsx");
    let expected = "Temperature: comment=Fahrenheit".to_string();
    assert!(written(&source).contains(&expected));
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let book = open_xlsx_with(&source, reader).unwrap().workbook;
        let names = names_of(&book, dir.path());
        assert!(names.contains(&expected), "{reader:?} {names:?}");
    }
}

#[test]
fn a_save_that_copies_the_names_and_a_recovery_copy_keep_their_attributes() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_of(&two_sheets(), dir.path(), &name(EVERY));
    let mut book = open(&source, XlsxReader::Fast);
    book.insert_rows(FIRST, RowIdx::new(0).unwrap(), 1).unwrap();
    let copy = dir.path().join("recovery.tmp");
    save(&book, &copy, SaveTarget::Copy);
    save(&book, &source, SaveTarget::Document);
    assert!(workbook_part(&source).contains(COPIED));

    let expected = [format!("Rate:{EVERY_READ}")];
    for path in [&source, &copy] {
        assert_eq!(written(path), expected);
        assert_eq!(refers_to(path), "Sheet1!$A$2");
        let whole = names_of(&open(path, XlsxReader::Fast), dir.path());
        assert_eq!(whole, expected);
    }
}

#[test]
fn a_name_that_is_renamed_or_points_elsewhere_keeps_its_attributes() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = open_with_names(dir.path(), &name(EVERY));
    for (new_name, scope, place) in [
        ("Rate", None, ""),
        ("Tax", None, ""),
        ("Tax", Some(1), "@1"),
    ] {
        book.model
            .update_defined_name("Rate", None, new_name, scope, "=Sheet1!$B$2")
            .unwrap();
        let changed = [format!("{new_name}{place}:{EVERY_READ}")];
        let whole = saved_whole(&book, dir.path());
        assert_eq!(written(&whole), changed);
        assert_eq!(refers_to(&whole), "Sheet1!$B$2");
        book.undo().unwrap();
        assert_eq!(names_of(&book, dir.path()), [format!("Rate:{EVERY_READ}")]);
        book.redo().unwrap();
        assert_eq!(names_of(&book, dir.path()), changed);
        book.undo().unwrap();
    }
}

#[test]
fn undoing_the_deletion_of_a_name_gives_back_its_attributes() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = open_with_names(dir.path(), &name(EVERY));
    let expected = [format!("Rate:{EVERY_READ}")];
    for round in 0..2 {
        book.model.delete_defined_name("Rate", None).unwrap();
        assert!(names_of(&book, dir.path()).is_empty());
        book.undo().unwrap();
        assert_eq!(names_of(&book, dir.path()), expected);
        book.redo().unwrap();
        assert!(names_of(&book, dir.path()).is_empty());

        let dump = dir.path().join(format!("dump{round}.bin"));
        let kept = book.hibernate(&dump).unwrap();
        book = Workbook::wake(&dump, &kept).unwrap();
        book.undo().unwrap();
        assert_eq!(names_of(&book, dir.path()), expected);
    }
}

// The save goes over the file, whose workbook part still has the attributes of the first one.
#[test]
fn a_name_made_again_after_its_deletion_has_no_attributes() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_of(&two_sheets(), dir.path(), &name(EVERY));
    let mut book = open(&source, XlsxReader::Fast);
    book.model.delete_defined_name("Rate", None).unwrap();
    book.model
        .new_defined_name("Rate", None, "=Sheet1!$A$1")
        .unwrap();
    save(&book, &source, SaveTarget::Document);
    assert_eq!(written(&source), ["Rate:"]);
}

#[test]
fn the_names_of_a_sheet_keep_their_attributes_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let names = concat!(
        r#"<definedName name="Global" comment="All">Sheet1!$A$1</definedName>"#,
        r#"<definedName name="Local" localSheetId="0" hidden="1">Sheet1!$A$1</definedName>"#,
    );
    let mut book = open_with_names(dir.path(), names);
    let start = ["Global: comment=All", "Local@0: hidden=1"];
    let now = |book: &Workbook| names_of(book, dir.path());
    assert_eq!(now(&book), start);

    book.rename_sheet(FIRST, "Data").unwrap();
    assert_eq!(now(&book), start);
    book.undo().unwrap();
    assert_eq!(now(&book), start);

    // A name that reads the sheet is copied with it, as in Excel.
    let copied = [
        "Global: comment=All",
        "Local@0: hidden=1",
        "Local@1: hidden=1",
        "Global@1: comment=All",
    ];
    book.duplicate_sheet(FIRST).unwrap();
    assert_eq!(now(&book), copied);
    book.undo().unwrap();
    assert_eq!(now(&book), start);
    book.redo().unwrap();
    assert_eq!(now(&book), copied);
    book.undo().unwrap();

    book.delete_sheet(FIRST).unwrap();
    assert_eq!(now(&book), ["Global: comment=All"]);
    book.undo().unwrap();
    assert_eq!(now(&book), start);
}

// Excel refuses a file with an attribute twice, and so does the parser that reads the names here.
#[test]
fn the_names_of_a_filter_and_of_a_print_area_are_written_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = two_sheets();
    let filtered = Range::new(
        CellPos::parse_a1("A1").unwrap(),
        CellPos::parse_a1("B3").unwrap(),
    );
    let rows = vec![vec!["a".to_string(), "b".to_string()]; 3];
    book.set_inputs(FIRST, filtered.start, &rows).unwrap();
    book.toggle_auto_filter(FIRST, filtered).unwrap();
    let names = concat!(
        r#"<definedName name="_xlnm.Print_Area" localSheetId="0">Sheet1!$A$1:$B$2</definedName>"#,
        r#"<definedName name="_xlnm._FilterDatabase" localSheetId="1" hidden="1">"#,
        r#"Sheet2!$A$1:$B$2</definedName>"#,
    );
    let source = file_of(&book, dir.path(), names);
    for reader in READERS {
        assert_eq!(
            names_of(&open(&source, reader), dir.path()),
            [
                "_xlnm.Print_Area@0:",
                "_xlnm._FilterDatabase@1: hidden=1",
                "_xlnm._FilterDatabase@0: hidden=1",
            ]
        );
    }
}

// Excel refuses a file with any of the ones left out.
#[test]
fn an_attribute_outside_the_schema_is_left_out_and_the_others_are_kept() {
    let attributes = concat!(
        r#"xmlns:m="urn:made-up" m:hidden="1" hidden="yes" function="2" functionGroupId="-1" "#,
        r#"unknown="1" comment="kept" xlm=" 1 ""#,
    );
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let source = file_of(&two_sheets(), dir.path(), &name(attributes));
        assert_eq!(
            names_of(&open(&source, reader), dir.path()),
            ["Rate: comment=kept xlm= 1 "]
        );
    }
}

// `functionGroupId` counts the groups Excel has and then these.
#[test]
fn a_whole_save_keeps_the_groups_of_functions_that_names_are_in() {
    let groups = concat!(
        r#"<functionGroups builtInGroupCount="19"><functionGroup name="Mine &amp; yours"/>"#,
        r#"<functionGroup/></functionGroups>"#,
    );
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let source = file_of(&two_sheets(), dir.path(), &name(r#"functionGroupId="20""#));
        change_workbook_part(&source, |text| with_before(&text, "<definedNames>", groups));
        let whole = saved_whole(&open(&source, reader), dir.path());
        assert!(
            workbook_part(&whole).contains(&format!("</sheets>{groups}<definedNames>")),
            "{}",
            workbook_part(&whole)
        );
        assert_eq!(written(&whole), ["Rate: functionGroupId=20"]);
    }
}

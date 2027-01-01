// What a defined name holds besides its text, such as its comment or that it is hidden, follows
// the name through edits, undo and every way of saving (#1172).
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use zenkai_types::{CellPos, Range, RowIdx, SheetId};

use crate::file::{Unsupported, open_xlsx_with};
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
    r#"help="Help" statusBar="Bar" hidden="1" publishToServer="true" workbookParameter="1""#,
);
const EVERY_READ: &str = concat!(
    " comment=a < b & \"c\"\n_x000a_d customMenu=Menu description=What help=Help hidden=1 ",
    "publishToServer=true statusBar=Bar workbookParameter=1",
);

fn workbook_part(path: &Path) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    let mut part = archive.by_name(WORKBOOK_PART).unwrap();
    part.read_to_string(&mut text).unwrap();
    text
}

// What the save tells that it drops.
fn save(book: &Workbook, path: &Path, target: SaveTarget) -> Vec<Unsupported> {
    let snapshot = book.save_snapshot(path, target).unwrap();
    let dropped = snapshot.dropped().to_vec();
    save_xlsx(snapshot).unwrap();
    dropped
}

// The file with each part as `change` gives it from its name and its text, and with `added`.
fn rewrite(path: &Path, change: impl Fn(&str, String) -> String, added: &[(&str, &str)]) {
    let mut plain = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::FileOptions::default();
    for index in 0..plain.len() {
        let mut entry = plain.by_index(index).unwrap();
        let mut text = String::new();
        entry.read_to_string(&mut text).unwrap();
        zip.start_file(entry.name(), options).unwrap();
        let text = change(entry.name(), text);
        zip.write_all(text.as_bytes()).unwrap();
    }
    for (name, text) in added {
        zip.start_file(*name, options).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    std::fs::write(path, zip.finish().unwrap().into_inner()).unwrap();
}

fn with_before(text: &str, tag: &str, added: &str) -> String {
    assert!(text.contains(tag), "{text}");
    text.replacen(tag, &format!("{added}{tag}"), 1)
}

// Writes `book` with `names` after its own ones.
fn write_with_names(book: &Workbook, path: &Path, names: &str) {
    save(book, path, SaveTarget::Document);
    let change = |part: &str, text: String| match part {
        WORKBOOK_PART => {
            let text = with_before(&text, "<bookViews>", COPIED);
            with_before(&text, "</definedNames>", names)
        }
        _ => text,
    };
    rewrite(path, change, &[]);
}

fn file_of(book: &Workbook, dir: &Path, names: &str) -> PathBuf {
    let path = dir.join("book.xlsx");
    write_with_names(book, &path, names);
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

// With no file to copy parts from, a save writes every one.
fn saved_whole(book: &Workbook, dir: &Path) -> PathBuf {
    let path = dir.join("whole.xlsm");
    if path.exists() {
        std::fs::remove_file(&path).unwrap();
    }
    book.saved.set(None);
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
        r#"xmlns:m="urn:made-up" m:hidden="1" hidden="yes" publishToServer="2" "#,
        r#"unknown="1" comment="kept" workbookParameter=" 1 ""#,
    );
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let source = file_of(&two_sheets(), dir.path(), &name(attributes));
        assert_eq!(
            names_of(&open(&source, reader), dir.path()),
            ["Rate: comment=kept workbookParameter= 1 "]
        );
    }
}

const MACROS_PART: &str = "xl/vbaProject.bin";
const OF_A_MACRO: &str =
    r#"comment="kept" function="1" vbProcedure="1" xlm="1" functionGroupId="14" shortcutKey="k""#;
const OF_A_MACRO_READ: &str =
    "Rate: comment=kept function=1 functionGroupId=14 shortcutKey=k vbProcedure=1 xlm=1";

fn file_with_macros(dir: &Path) -> PathBuf {
    let path = dir.join("macros.xlsm");
    write_with_names(&two_sheets(), &path, &name(OF_A_MACRO));
    let change = |part: &str, text: String| match part {
        "[Content_Types].xml" => with_before(
            &text,
            "</Types>",
            r#"<Override PartName="/xl/vbaProject.bin" ContentType="application/vnd.ms-office.vbaProject"/>"#,
        ),
        "xl/_rels/workbook.xml.rels" => with_before(
            &text,
            "</Relationships>",
            r#"<Relationship Id="rIdMacros" Type="http://schemas.microsoft.com/office/2006/relationships/vbaProject" Target="vbaProject.bin"/>"#,
        ),
        _ => text,
    };
    rewrite(&path, change, &[(MACROS_PART, "the macros")]);
    path
}

fn has_macros(path: &Path) -> bool {
    let archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    archive.file_names().any(|name| name == MACROS_PART)
}

#[test]
fn a_save_that_copies_the_macros_keeps_what_a_name_says_of_its_macro() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_with_macros(dir.path());
    let mut book = open(&source, XlsxReader::Fast);
    book.insert_rows(FIRST, RowIdx::new(0).unwrap(), 1).unwrap();
    assert!(save(&book, &source, SaveTarget::Document).is_empty());
    assert!(has_macros(&source));
    assert_eq!(written(&source), [OF_A_MACRO_READ]);
    assert_eq!(refers_to(&source), "Sheet1!$A$2");

    book.model
        .update_defined_name("Rate", None, "Rate", None, "=Sheet1!$B$2")
        .unwrap();
    assert!(save(&book, &source, SaveTarget::Document).is_empty());
    assert!(has_macros(&source));
    assert_eq!(written(&source), [OF_A_MACRO_READ]);
    assert_eq!(refers_to(&source), "Sheet1!$B$2");
}

// Which macro a name is means nothing once the macros are gone, and the save tells that they are.
#[test]
fn a_whole_save_drops_what_a_name_says_of_its_macro_with_the_macros() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let source = file_with_macros(dir.path());
        let book = open(&source, reader);
        let whole = dir.path().join("whole.xlsx");
        assert_eq!(
            save(&book, &whole, SaveTarget::Document),
            [Unsupported::Macros]
        );
        assert!(!has_macros(&whole));
        assert_eq!(written(&whole), ["Rate: comment=kept"]);

        // A save over the file writes everything once a name is another one.
        let mut book = open(&source, reader);
        book.model
            .update_defined_name("Rate", None, "Tax", None, "=Sheet1!$A$1")
            .unwrap();
        assert_eq!(
            save(&book, &source, SaveTarget::Document),
            [Unsupported::Macros]
        );
        assert!(!has_macros(&source));
        assert_eq!(written(&source), ["Tax: comment=kept"]);
    }
}

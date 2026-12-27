// Spec: open + save without edits leaves the file equivalent, and an edit is never lost. The
// readers open the shared strings, the styles, the document properties and the workbook with
// its relationships by a fixed name; a writer may spell those entries with other case or with empty or `.`
// segments. Their contents must still load, and a save write each part where the package
// keeps it.
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use rust_xlsxwriter::{DocProperties, Format, Formula, Image, Workbook as Source};
use zenkai_engine::{
    Engine, ReaderComparison, SaveTarget, Unsupported, Workbook, XlsxReader, compare_readers,
    open_xlsx, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, CellView, Range, SheetId, StyleChange};

mod support;
use support::pixel_png::PIXEL_PNG;

const SHARED_STRINGS: &str = "xl/sharedStrings.xml";
const STYLES: &str = "xl/styles.xml";
const WORKBOOK: &str = "xl/workbook.xml";
const WORKBOOK_RELS: &str = "xl/_rels/workbook.xml.rels";
const CORE: &str = "docProps/core.xml";
const APP: &str = "docProps/app.xml";
const CONTENT_TYPES: &str = "[Content_Types].xml";
const CHAIN: &str = "xl/calcChain.xml";
const CHAIN_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/calcChain";
const SHEET: SheetId = SheetId(0);

// The entries each package renames, from their plain name.
const SPELLINGS: [&[(&str, &str)]; 10] = [
    &[(SHARED_STRINGS, "xl/SharedStrings.xml")],
    &[(STYLES, "xl/Styles.xml")],
    &[(SHARED_STRINGS, "xl/x/../sharedStrings.xml")],
    // Through a folder the readers skip, which the spelled part is not in.
    &[(SHARED_STRINGS, "xl/media/../sharedStrings.xml")],
    &[(STYLES, "xl/media/../styles.xml")],
    &[
        (SHARED_STRINGS, "XL/SHAREDSTRINGS.XML"),
        (STYLES, "xl/./styles.xml"),
    ],
    &[(WORKBOOK, "xl//workbook.xml")],
    &[
        (WORKBOOK, "xl//workbook.xml"),
        (WORKBOOK_RELS, "xl/_rels//Workbook.xml.rels"),
    ],
    &[(CORE, "docProps/Core.xml"), (APP, "docProps//app.xml")],
    &[(CORE, "xl/media/../../docProps/core.xml")],
];

type Entries = Vec<(String, Vec<u8>)>;

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

// Text cells, which live in the shared strings, a bold number with its own format, which
// lives in the styles, a formula over the text, an author in the document properties, and a
// picture, so that the unsupported kinds compared are not two empty lists.
fn plain(dir: &Path) -> PathBuf {
    let path = dir.join("plain.xlsx");
    let mut book = Source::new();
    book.set_properties(&DocProperties::new().set_author("Ada"));
    let bold = Format::new().set_bold().set_num_format("0.00");
    let data = book.add_worksheet().set_name("Data").unwrap();
    data.write_string(0, 0, "alpha").unwrap();
    data.write_string(1, 0, "beta").unwrap();
    data.write_number_with_format(0, 1, 1.5, &bold).unwrap();
    data.write_formula(0, 2, Formula::new("=A1&\"!\"").set_result("alpha!"))
        .unwrap();
    data.insert_image(4, 2, &Image::new_from_buffer(&PIXEL_PNG).unwrap())
        .unwrap();
    book.save(&path).unwrap();
    path
}

fn entries(path: &Path) -> Entries {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    (0..archive.len())
        .map(|index| {
            let mut entry = archive.by_index(index).unwrap();
            let mut content = Vec::new();
            entry.read_to_end(&mut content).unwrap();
            (entry.name().to_string(), content)
        })
        .collect()
}

fn write_entries(path: &Path, entries: &Entries) {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, content) in entries {
        writer
            .start_file(name.as_str(), zip::write::FileOptions::default())
            .unwrap();
        writer.write_all(content).unwrap();
    }
    std::fs::write(path, writer.finish().unwrap().into_inner()).unwrap();
}

fn names(entries: &Entries) -> BTreeSet<String> {
    entries.iter().map(|(name, _)| name.clone()).collect()
}

fn renamed(mut entries: Entries, renames: &[(&str, &str)]) -> Entries {
    for (from, to) in renames {
        entries.iter_mut().find(|(name, _)| name == from).unwrap().0 = to.to_string();
    }
    entries
}

fn text_of(entries: &Entries, name: &str) -> String {
    let (_, content) = entries.iter().find(|(part, _)| part == name).unwrap();
    String::from_utf8(content.clone()).unwrap()
}

fn spelled(plain: &Path, index: usize) -> PathBuf {
    let path = plain.with_file_name(format!("spelled{index}.xlsx"));
    write_entries(&path, &renamed(entries(plain), SPELLINGS[index]));
    path
}

fn cells(book: &Workbook) -> Vec<CellView> {
    ["A1", "A2", "A3", "B1", "B2", "C1"]
        .map(|a1| book.cell(SHEET, pos(a1)))
        .to_vec()
}

#[test]
fn parts_read_by_name_open_under_another_spelling() {
    let dir = tempfile::tempdir().unwrap();
    let plain = plain(dir.path());
    for index in 0..SPELLINGS.len() {
        let spelled = spelled(&plain, index);
        // It compares the document properties too, which IronCalc's reader is tested to find
        // under another spelling.
        let compared = compare_readers(&std::fs::read(&spelled).unwrap());
        assert!(
            matches!(compared, ReaderComparison::Same),
            "{index}: {compared:?}"
        );
        for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
            let twin = open_xlsx_with(&plain, reader).unwrap();
            assert!(twin.unsupported.contains(&Unsupported::Images));
            let opened = open_xlsx_with(&spelled, reader).unwrap();
            assert_eq!(opened.fallback, None, "{index} {reader:?}");
            assert_eq!(opened.unsupported, twin.unsupported, "{index} {reader:?}");
            let book = &opened.workbook;
            assert_eq!(cells(book), cells(&twin.workbook), "{index} {reader:?}");
            assert_eq!(
                book.cell(SHEET, pos("A1")).text,
                "alpha",
                "{index} {reader:?}"
            );
            assert_eq!(
                book.cell(SHEET, pos("C1")).text,
                "alpha!",
                "{index} {reader:?}"
            );
            let number = book.cell(SHEET, pos("B1"));
            assert_eq!(number.text, "1.50", "{index} {reader:?}");
            assert!(number.style.bold, "{index} {reader:?}");
        }
    }
}

// A new text appends to the shared strings and a new format to the styles, so a save that
// copies from the file writes both parts again.
#[test]
fn parts_read_by_name_are_saved_where_the_package_keeps_them() {
    let dir = tempfile::tempdir().unwrap();
    let plain = plain(dir.path());
    for index in 0..SPELLINGS.len() {
        let spelled = spelled(&plain, index);
        for edit in [false, true] {
            let opened = open_xlsx(&spelled).unwrap();
            assert_eq!(opened.fallback, None, "{index}");
            let mut book = opened.workbook;
            if edit {
                book.set_input(SHEET, pos("A3"), "gamma").unwrap();
                book.set_input(SHEET, pos("B2"), "2").unwrap();
                book.apply_style(
                    SHEET,
                    Range::parse_a1("B2").unwrap(),
                    StyleChange::Bold(true),
                )
                .unwrap();
            }
            let expected = cells(&book);
            let target = dir.path().join(format!("saved{index}.xlsx"));
            let snapshot = book.save_snapshot(&target, SaveTarget::Document).unwrap();
            assert!(snapshot.dropped().is_empty(), "{:?}", snapshot.dropped());
            save_xlsx(snapshot).unwrap();
            assert_eq!(
                names(&entries(&target)),
                names(&entries(&spelled)),
                "{index} {edit}"
            );
            for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
                let reopened = open_xlsx_with(&target, reader).unwrap();
                assert_eq!(reopened.fallback, None, "{index} {edit} {reader:?}");
                assert_eq!(
                    cells(&reopened.workbook),
                    expected,
                    "{index} {edit} {reader:?}"
                );
            }
        }
    }
}

// The save leaves out a calculation chain with its relationship and its content type, from
// the parts under whatever spelling the package keeps them.
#[test]
fn a_chain_is_cut_out_of_package_parts_spelled_another_way() {
    let dir = tempfile::tempdir().unwrap();
    let plain = plain(dir.path());
    let mut crafted = entries(&plain);
    for (name, content) in crafted.iter_mut() {
        let (from, to) = match name.as_str() {
            WORKBOOK_RELS => (
                "</Relationships>",
                format!(
                    r#"<Relationship Id="rId99" Type="{CHAIN_TYPE}" Target="calcChain.xml"/></Relationships>"#
                ),
            ),
            CONTENT_TYPES => (
                "</Types>",
                format!(
                    r#"<Override PartName="/{CHAIN}" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.calcChain+xml"/></Types>"#
                ),
            ),
            _ => continue,
        };
        let text = String::from_utf8(content.clone()).unwrap();
        assert!(text.contains(from), "{name}");
        *content = text.replace(from, &to).into_bytes();
    }
    crafted.push((
        CHAIN.to_string(),
        br#"<calcChain xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><c r="C1" i="1"/></calcChain>"#.to_vec(),
    ));
    let rels = "xl/_rels/Workbook.xml.rels";
    let types = "[content_types].xml";
    let crafted = renamed(crafted, &[(WORKBOOK_RELS, rels), (CONTENT_TYPES, types)]);
    let document = dir.path().join("chain.xlsx");
    write_entries(&document, &crafted);
    let mut book = open_xlsx(&document).unwrap().workbook;
    book.set_input(SHEET, pos("A1"), "kiwi").unwrap();
    save_xlsx(book.save_snapshot(&document, SaveTarget::Document).unwrap()).unwrap();
    let saved = entries(&document);
    let mut kept = names(&crafted);
    kept.remove(CHAIN);
    assert_eq!(names(&saved), kept);
    assert!(!text_of(&saved, rels).contains(CHAIN_TYPE));
    assert!(!text_of(&saved, types).contains(CHAIN));
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let reopened = open_xlsx_with(&document, reader).unwrap().workbook;
        assert_eq!(reopened.cell(SHEET, pos("C1")).text, "kiwi!", "{reader:?}");
    }
}

// A required part the package really lacks still refuses the file.
#[test]
fn a_package_without_its_workbook_part_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let plain = plain(dir.path());
    for missing in [WORKBOOK, WORKBOOK_RELS, STYLES] {
        let mut parts = entries(&plain);
        parts.retain(|(name, _)| name != missing);
        let document = dir.path().join("missing.xlsx");
        write_entries(&document, &parts);
        for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
            assert!(
                open_xlsx_with(&document, reader).is_err(),
                "{missing} {reader:?}"
            );
        }
    }
}

fn with_copy(
    mut entries: Entries,
    from: &str,
    to: &str,
    edit: impl Fn(String) -> String,
) -> Entries {
    let copy = edit(text_of(&entries, from)).into_bytes();
    entries.push((to.to_string(), copy));
    entries
}

// An entry of the exact name is the part, whatever another entry spelling it holds.
#[test]
fn an_exact_entry_wins_over_one_spelling_it_another_way() {
    let dir = tempfile::tempdir().unwrap();
    let plain = plain(dir.path());
    let decoy = with_copy(
        entries(&plain),
        SHARED_STRINGS,
        "xl//sharedStrings.xml",
        |text| text.replace("alpha", "decoy"),
    );
    let document = dir.path().join("decoy.xlsx");
    write_entries(&document, &decoy);
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let opened = open_xlsx_with(&document, reader).unwrap();
        assert_eq!(opened.fallback, None, "{reader:?}");
        assert_eq!(
            opened.workbook.cell(SHEET, pos("A1")).text,
            "alpha",
            "{reader:?}"
        );
    }
    let mut book = open_xlsx(&document).unwrap().workbook;
    book.set_input(SHEET, pos("A3"), "gamma").unwrap();
    let expected = cells(&book);
    save_xlsx(book.save_snapshot(&document, SaveTarget::Document).unwrap()).unwrap();
    let saved = entries(&document);
    assert_eq!(names(&saved), names(&decoy));
    assert!(text_of(&saved, "xl//sharedStrings.xml").contains("decoy"));
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let reopened = open_xlsx_with(&document, reader).unwrap().workbook;
        assert_eq!(cells(&reopened), expected, "{reader:?}");
    }
}

// Two entries spelling the shared strings, neither by its exact name, leave no way to tell
// which one holds the text; the file is refused instead of opening with every text empty.
#[test]
fn two_spellings_of_a_part_read_by_name_refuse_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let plain = plain(dir.path());
    let spelled = renamed(
        entries(&plain),
        &[(SHARED_STRINGS, "xl//sharedStrings.xml")],
    );
    let twice = with_copy(
        spelled,
        "xl//sharedStrings.xml",
        "XL/sharedStrings.xml",
        |text| text,
    );
    let document = dir.path().join("twice.xlsx");
    write_entries(&document, &twice);
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let error = open_xlsx_with(&document, reader).err();
        assert!(
            error
                .as_ref()
                .is_some_and(|error| error.to_string().contains("xl/sharedStrings.xml")),
            "{reader:?}: {error:?}"
        );
    }
}

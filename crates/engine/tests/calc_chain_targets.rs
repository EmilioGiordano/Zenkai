// Spec: an edit is never lost. A save that copies from the file on disk leaves out its stale
// calculation chain, which Excel rebuilds. A file whose calcChain relationship names another
// part must keep that part, and lose only the relationship.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::path::Path;

use rust_xlsxwriter::{Format, Image, Note, Table, Workbook as Source};
use zenkai_engine::{
    Engine, SaveTarget, Workbook, XlsxReader, open_xlsx, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, SheetId};

mod support;
use support::pixel_png::PIXEL_PNG;

const CONTENT_TYPES_PART: &str = "[Content_Types].xml";
const RELS_PART: &str = "xl/_rels/workbook.xml.rels";
const CHAIN_PART: &str = "xl/calcChain.xml";
const CHAIN_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/calcChain";
const CHAIN_CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.calcChain+xml";

type Entries = Vec<(String, Vec<u8>)>;

// Data holds shared strings, one of them bold; Notes, never edited, a note, a picture and a
// table.
fn base_file(path: &Path) {
    let mut book = Source::new();
    let bold = Format::new().set_bold();
    let data = book.add_worksheet().set_name("Data").unwrap();
    for (row, fruit) in ["apple", "pear", "fig"].iter().enumerate() {
        data.write_string(row as u32, 0, *fruit).unwrap();
        data.write_number(row as u32, 1, row as f64).unwrap();
    }
    data.write_string_with_format(0, 0, "apple", &bold).unwrap();
    let notes = book.add_worksheet().set_name("Notes").unwrap();
    notes.write_number(0, 0, 7.0).unwrap();
    notes.insert_note(0, 0, &Note::new("checked")).unwrap();
    notes
        .insert_image(2, 2, &Image::new_from_buffer(&PIXEL_PNG).unwrap())
        .unwrap();
    notes.write_string(0, 3, "Name").unwrap();
    notes.write_string(0, 4, "Size").unwrap();
    notes.add_table(0, 3, 2, 4, &Table::new()).unwrap();
    book.save(path).unwrap();
}

fn entries(path: &Path) -> Entries {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    (0..archive.len())
        .map(|index| {
            let mut entry = archive.by_index(index).unwrap();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            (entry.name().to_string(), bytes)
        })
        .collect()
}

fn write_entries(path: &Path, entries: &Entries) {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        writer
            .start_file(name.as_str(), zip::write::FileOptions::default())
            .unwrap();
        writer.write_all(bytes).unwrap();
    }
    std::fs::write(path, writer.finish().unwrap().into_inner()).unwrap();
}

fn text_of(entries: &Entries, name: &str) -> String {
    let (_, bytes) = entries.iter().find(|(part, _)| part == name).unwrap();
    String::from_utf8(bytes.clone()).unwrap()
}

fn replaced(entries: Entries, name: &str, edit: impl Fn(String) -> String) -> Entries {
    entries
        .into_iter()
        .map(|(part, bytes)| match part == name {
            true => {
                let text = String::from_utf8(bytes).unwrap();
                let changed = edit(text.clone());
                assert_ne!(changed, text, "{name} was not changed");
                (part, changed.into_bytes())
            }
            false => (part, bytes),
        })
        .collect()
}

fn with_chain_relationship(entries: Entries, target: &str) -> Entries {
    replaced(entries, RELS_PART, |text| {
        text.replace(
            "</Relationships>",
            &format!(
                r#"<Relationship Id="rId99" Type="{CHAIN_TYPE}" Target="{target}"/></Relationships>"#
            ),
        )
    })
}

fn overrides(content_types: &str) -> BTreeSet<String> {
    let document = roxmltree::Document::parse(content_types).unwrap();
    document
        .descendants()
        .filter(|node| node.has_tag_name("Override"))
        .filter_map(|node| node.attribute("PartName"))
        .map(str::to_string)
        .collect()
}

fn names(entries: &Entries) -> BTreeSet<String> {
    entries.iter().map(|(name, _)| name.clone()).collect()
}

fn texts(book: &Workbook, sheet: u32) -> Vec<String> {
    (1..=3)
        .flat_map(|row| ["A", "B"].map(|col| format!("{col}{row}")))
        .map(|a1| {
            book.cell(SheetId(sheet), CellPos::parse_a1(&a1).unwrap())
                .text
        })
        .collect()
}

// Saves `document` after `edit` and checks that every value and the bold style read back,
// whichever reader opens the file.
fn saved_after_edit(document: &Path, edit: &str, case: &str) -> Entries {
    let mut book = open_xlsx(document).unwrap().workbook;
    let b1 = CellPos::parse_a1("B1").unwrap();
    book.set_input(SheetId(0), b1, edit).unwrap();
    let saved = save_xlsx(book.save_snapshot(document, SaveTarget::Document).unwrap());
    assert!(saved.is_ok(), "{case}, {edit}: {saved:?}");
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let reopened = open_xlsx_with(document, reader).unwrap().workbook;
        for sheet in [0, 1] {
            assert_eq!(
                texts(&reopened, sheet),
                texts(&book, sheet),
                "{case}, {edit}, {reader:?}"
            );
        }
        assert!(
            reopened.cell(SheetId(0), CellPos::default()).style.bold,
            "{case}, {edit}, {reader:?}"
        );
    }
    entries(document)
}

fn chain_relationships(entries: &Entries) -> usize {
    text_of(entries, RELS_PART).matches(CHAIN_TYPE).count()
}

// Every part and content type of the crafted file is still there, and no calcChain
// relationship is.
fn only_the_relationship_lost(crafted: &Entries, saved: &Entries, case: &str) {
    let missing: Vec<_> = names(crafted).difference(&names(saved)).cloned().collect();
    assert!(missing.is_empty(), "{case}: lost {missing:?}");
    let types = |entries: &Entries| overrides(&text_of(entries, CONTENT_TYPES_PART));
    let lost: Vec<_> = types(crafted).difference(&types(saved)).cloned().collect();
    assert!(lost.is_empty(), "{case}: lost the types of {lost:?}");
    assert_eq!(chain_relationships(saved), 0, "{case}");
}

fn renamed(entries: Entries, from: &str, to: &str) -> Entries {
    assert!(entries.iter().any(|(name, _)| name == from), "{from}");
    entries
        .into_iter()
        .map(|(name, bytes)| match name == from {
            true => (to.to_string(), bytes),
            false => (name, bytes),
        })
        .collect()
}

fn with_override(entries: Entries, part: &str, content_type: &str) -> Entries {
    replaced(entries, CONTENT_TYPES_PART, |text| {
        text.replace(
            "</Types>",
            &format!(r#"<Override PartName="/{part}" ContentType="{content_type}"/></Types>"#),
        )
    })
}

#[test]
fn a_chain_naming_another_part_loses_only_its_relationship() {
    let dir = tempfile::tempdir().unwrap();
    let plain = dir.path().join("plain.xlsx");
    base_file(&plain);
    let parts = entries(&plain);
    let under_xl = |prefix: &str| {
        let (name, _) = parts
            .iter()
            .find(|(name, _)| name.starts_with(prefix))
            .unwrap();
        name.trim_start_matches("xl/").to_string()
    };
    let comments = under_xl("xl/comments");
    let picture = under_xl("xl/media/");
    let mut targets: Vec<String> = [
        "sharedStrings.xml",
        "SHAREDSTRINGS.XML",
        "/xl/sharedStrings.xml",
        "styles.xml",
        "/XL/Styles.xml",
        "worksheets/sheet1.xml",
        "worksheets/sheet2.xml",
        "workbook.xml",
        "theme/theme1.xml",
        "_rels/workbook.xml.rels",
        "/[Content_Types].xml",
        "/_rels/.rels",
    ]
    .map(str::to_string)
    .into();
    targets.extend([comments, picture]);
    for target in &targets {
        for edit in ["99", "kiwi"] {
            let document = dir.path().join("book.xlsx");
            let crafted = with_chain_relationship(parts.clone(), target);
            write_entries(&document, &crafted);
            let saved = saved_after_edit(&document, edit, target);
            only_the_relationship_lost(&crafted, &saved, &format!("{target}, {edit}"));
        }
    }
}

#[test]
fn a_real_chain_is_left_out_with_its_content_type() {
    let dir = tempfile::tempdir().unwrap();
    let plain = dir.path().join("plain.xlsx");
    base_file(&plain);
    let mut crafted = with_chain_relationship(entries(&plain), "calcChain.xml");
    crafted = with_override(crafted, CHAIN_PART, CHAIN_CONTENT_TYPE);
    crafted.push((
        CHAIN_PART.to_string(),
        br#"<calcChain xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><c r="B1" i="1"/></calcChain>"#.to_vec(),
    ));
    for edit in ["99", "kiwi"] {
        let document = dir.path().join("book.xlsx");
        write_entries(&document, &crafted);
        let saved = saved_after_edit(&document, edit, CHAIN_PART);
        let mut kept = names(&crafted);
        kept.remove(CHAIN_PART);
        assert_eq!(names(&saved), kept, "{edit}");
        let types = overrides(&text_of(&saved, CONTENT_TYPES_PART));
        let mut kept_types = overrides(&text_of(&crafted, CONTENT_TYPES_PART));
        kept_types.remove(&format!("/{CHAIN_PART}"));
        assert_eq!(types, kept_types, "{edit}");
        assert_eq!(chain_relationships(&saved), 0, "{edit}");
    }
}

// A hostile file can spell an entry name so it differs from the target that names it. A file
// no reader opens has nothing a save could lose; one that opens must keep every part.
#[test]
fn a_chain_naming_a_part_through_an_unusual_entry_name_loses_only_its_relationship() {
    let dir = tempfile::tempdir().unwrap();
    let plain = dir.path().join("plain.xlsx");
    base_file(&plain);
    let parts = entries(&plain);
    let cases = [
        (
            "xl/comments1.xml",
            "xl/a/../comments1.xml",
            "a/../comments1.xml",
        ),
        (
            "xl/theme/theme1.xml",
            "xl/./theme/theme1.xml",
            "./theme/theme1.xml",
        ),
        (
            "xl/tables/table1.xml",
            "xl//tables/table1.xml",
            "/xl//tables/table1.xml",
        ),
    ];
    let mut saved_cases = Vec::new();
    for (from, to, target) in cases {
        for edit in ["99", "kiwi"] {
            let document = dir.path().join("book.xlsx");
            let crafted = with_chain_relationship(renamed(parts.clone(), from, to), target);
            write_entries(&document, &crafted);
            if open_xlsx(&document).is_err() {
                continue;
            }
            let saved = saved_after_edit(&document, edit, to);
            only_the_relationship_lost(&crafted, &saved, &format!("{to}, {edit}"));
            saved_cases.push(to);
        }
    }
    assert!(
        saved_cases.contains(&"xl/./theme/theme1.xml"),
        "{saved_cases:?}"
    );
}

// Only a part that is a calculation chain is ever left out, even when nothing names it.
#[test]
fn a_part_that_is_not_a_calc_chain_is_never_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let plain = dir.path().join("plain.xlsx");
    base_file(&plain);
    let mut extra = with_override(entries(&plain), "xl/extra.xml", "application/xml");
    extra.push((
        "xl/extra.xml".to_string(),
        br#"<extra xmlns="urn:x"/>"#.to_vec(),
    ));
    let unnamed_core = replaced(entries(&plain), "_rels/.rels", |text| {
        let document = roxmltree::Document::parse(&text).unwrap();
        let core = document
            .descendants()
            .find(|node| node.attribute("Target") == Some("docProps/core.xml"))
            .unwrap()
            .range();
        format!("{}{}", &text[..core.start], &text[core.end..])
    });
    let cases = [
        (extra, "extra.xml"),
        (unnamed_core.clone(), "/docProps/core.xml"),
        (unnamed_core, "../docProps/app.xml"),
    ];
    for (parts, target) in cases {
        for edit in ["99", "kiwi"] {
            let document = dir.path().join("book.xlsx");
            let crafted = with_chain_relationship(parts.clone(), target);
            write_entries(&document, &crafted);
            let saved = saved_after_edit(&document, edit, target);
            only_the_relationship_lost(&crafted, &saved, &format!("{target}, {edit}"));
        }
    }
}

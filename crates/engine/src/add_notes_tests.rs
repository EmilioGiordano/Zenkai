use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read, Write};
use std::path::Path;

use proptest::prelude::*;
use zenkai_types::{CellNote, CellPos, ColIdx, NoteEdit, NoteKind, NotesDeleted, RowIdx, SheetId};

use crate::duplicates::HeaderRow;
use crate::error::EngineError;
use crate::file::{Unsupported, open_xlsx, open_xlsx_with};
use crate::notes_test_fixture::{
    Fixture, HEADER_PICTURE_VML, SECOND, SHEET, at, note_summary, range, read_part, save_over,
    write_fixture,
};
use crate::save::{SaveTarget, save_xlsx};
use crate::workbook::{Engine, Workbook};
use crate::xlsx_read::XlsxReader;

const MAIN_NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const VML_NS: &str = "urn:schemas-microsoft-com:vml";
const OFFICE_NS: &str = "urn:schemas-microsoft-com:office:office";
const EXCEL_NS: &str = "urn:schemas-microsoft-com:office:excel";

const THREADED_B3: &str = concat!(
    r#"<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
    r#"<threadedComment ref="B3" id="{AA}"><text>reply</text></threadedComment>"#,
    r#"</ThreadedComments>"#,
);

const BUTTON_ONLY_VML: &str = concat!(
    r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" "#,
    r#"xmlns:o="urn:schemas-microsoft-com:office:office" "#,
    r#"xmlns:x="urn:schemas-microsoft-com:office:excel">"#,
    r#"<o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="1"/></o:shapelayout>"#,
    r##"<v:shape id="_x0000_s2001" type="#_x0000_t201">"##,
    r#"<x:ClientData ObjectType="Button"><x:Anchor>2, 0, 2, 0, 3, 0, 3, 0</x:Anchor>"#,
    r#"</x:ClientData></v:shape></xml>"#,
);

fn norm(name: &str) -> String {
    name.trim_start_matches('/').to_ascii_lowercase()
}

fn rels_owner(rels_part: &str) -> String {
    let lower = norm(rels_part);
    if lower == "_rels/.rels" {
        return String::new();
    }
    let Some(stripped) = lower.strip_suffix(".rels") else {
        return String::new();
    };
    if let Some((dir, file)) = stripped.rsplit_once("/_rels/") {
        format!("{dir}/{file}")
    } else if let Some(file) = stripped.strip_prefix("_rels/") {
        file.to_string()
    } else {
        stripped.to_string()
    }
}

fn resolve_target(owner: &str, target: &str) -> String {
    let raw = if let Some(abs) = target.strip_prefix('/') {
        abs.to_string()
    } else if let Some((dir, _)) = owner.rsplit_once('/') {
        format!("{dir}/{target}")
    } else {
        target.to_string()
    };
    let mut segments: Vec<&str> = Vec::new();
    for segment in raw.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    segments.join("/").to_ascii_lowercase()
}

fn assert_valid_note_package(path: &Path) {
    let bytes = std::fs::read(path).unwrap();
    assert_valid_note_package_bytes(&bytes);
}

fn assert_valid_note_package_bytes(bytes: &[u8]) {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut parts: HashMap<String, Vec<u8>> = HashMap::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let key = norm(entry.name());
        let mut body = Vec::new();
        entry.read_to_end(&mut body).unwrap();
        assert!(
            parts.insert(key.clone(), body).is_none(),
            "duplicate archive entry {key}"
        );
    }

    // [Content_Types].xml: Defaults before Overrides, every part covered.
    let types_xml = std::str::from_utf8(
        parts
            .get("[content_types].xml")
            .expect("missing [Content_Types].xml"),
    )
    .unwrap();
    let types_doc = roxmltree::Document::parse(types_xml).unwrap();
    let mut defaults = HashSet::new();
    let mut overrides = HashSet::new();
    let mut seen_override = false;
    for child in types_doc
        .root_element()
        .children()
        .filter(|node| node.is_element())
    {
        match child.tag_name().name() {
            "Default" => {
                assert!(
                    !seen_override,
                    "Default appeared after Override in [Content_Types].xml: {types_xml}"
                );
                let ext = child.attribute("Extension").unwrap().to_ascii_lowercase();
                assert!(child.attribute("ContentType").is_some());
                defaults.insert(ext);
            }
            "Override" => {
                seen_override = true;
                let part = norm(child.attribute("PartName").unwrap());
                assert!(child.attribute("ContentType").is_some());
                assert!(overrides.insert(part.clone()), "duplicate Override {part}");
            }
            other => panic!("unexpected element {other} in [Content_Types].xml"),
        }
    }
    for name in parts.keys() {
        if name == "[content_types].xml" {
            continue;
        }
        let ext = name.rsplit_once('.').map_or("", |(_, ext)| ext);
        assert!(
            overrides.contains(name) || defaults.contains(ext),
            "part {name} has no content type in {types_xml}"
        );
    }

    // Every .rels parses, has unique Ids, and every internal Target resolves to a part.
    let mut rels_by_owner: HashMap<String, HashMap<String, (String, String)>> = HashMap::new();
    for (name, body) in &parts {
        if !name.ends_with(".rels") {
            continue;
        }
        let xml = std::str::from_utf8(body).unwrap();
        let doc = roxmltree::Document::parse(xml).unwrap();
        let owner = rels_owner(name);
        let mut ids = HashSet::new();
        let mut map = HashMap::new();
        for node in doc
            .root_element()
            .children()
            .filter(|node| node.is_element() && node.tag_name().name() == "Relationship")
        {
            let id = node.attribute("Id").unwrap().to_string();
            assert!(ids.insert(id.clone()), "duplicate rId {id} in {name}");
            let rel_type = node.attribute("Type").unwrap().to_string();
            let target = node.attribute("Target").unwrap();
            if node.attribute("TargetMode") != Some("External") {
                let resolved = resolve_target(&owner, target);
                assert!(
                    parts.contains_key(&resolved),
                    "dangling relationship {id} -> {target} ({resolved}) in {name}"
                );
                map.insert(id, (rel_type, resolved));
            }
        }
        rels_by_owner.insert(owner, map);
    }

    // Check every worksheet's <legacyDrawing>, comments part, and VML drawing part.
    let wb_rels = rels_by_owner
        .get("xl/workbook.xml")
        .expect("missing xl/_rels/workbook.xml.rels");
    for (rel_type, sheet_part) in wb_rels.values() {
        if !rel_type.ends_with("/worksheet") {
            continue;
        }
        let sheet_xml = std::str::from_utf8(parts.get(sheet_part).unwrap()).unwrap();
        let sheet_doc = roxmltree::Document::parse(sheet_xml).unwrap();
        let root = sheet_doc.root_element();
        let children: Vec<&str> = root
            .children()
            .filter(|node| node.is_element())
            .map(|node| node.tag_name().name())
            .collect();
        if let Some(legacy_pos) = children.iter().position(|name| *name == "legacyDrawing") {
            for before in [
                "sheetData",
                "mergeCells",
                "conditionalFormatting",
                "dataValidations",
                "hyperlinks",
                "pageMargins",
                "pageSetup",
                "headerFooter",
                "rowBreaks",
                "colBreaks",
                "ignoredErrors",
                "drawing",
            ] {
                if let Some(pos) = children.iter().position(|name| *name == before) {
                    assert!(
                        pos < legacy_pos,
                        "<{before}> must precede <legacyDrawing> in {sheet_part}: {children:?}"
                    );
                }
            }
            for after in [
                "legacyDrawingHF",
                "drawingHF",
                "picture",
                "oleObjects",
                "controls",
                "tableParts",
                "extLst",
            ] {
                if let Some(pos) = children.iter().position(|name| *name == after) {
                    assert!(
                        legacy_pos < pos,
                        "<legacyDrawing> must precede <{after}> in {sheet_part}: {children:?}"
                    );
                }
            }
        }

        let sheet_rels = rels_by_owner.get(sheet_part);
        let legacy_id = root
            .children()
            .find(|node| node.is_element() && node.tag_name().name() == "legacyDrawing")
            .and_then(|node| node.attribute((REL_NS, "id")));
        let comments_part = sheet_rels.and_then(|rels| {
            rels.values()
                .find(|(kind, _)| kind.ends_with("/comments"))
                .map(|(_, target)| target.clone())
        });
        if let Some(comments_part) = comments_part {
            let legacy_id = legacy_id.expect("comments rel without <legacyDrawing>");
            let (_, vml_part) = sheet_rels
                .unwrap()
                .get(legacy_id)
                .expect("<legacyDrawing> r:id missing from sheet .rels");
            let comments_xml = std::str::from_utf8(parts.get(&comments_part).unwrap()).unwrap();
            let comments_doc = roxmltree::Document::parse(comments_xml).unwrap();
            let author_count = comments_doc
                .descendants()
                .filter(|node| node.has_tag_name((MAIN_NS, "author")))
                .count();
            let mut comment_cells = HashSet::new();
            for comment in comments_doc
                .descendants()
                .filter(|node| node.has_tag_name((MAIN_NS, "comment")))
            {
                let cell = CellPos::parse_a1(comment.attribute("ref").unwrap()).unwrap();
                assert!(
                    comment_cells.insert(cell),
                    "duplicate comment ref {cell} in {comments_part}"
                );
                if let Some(author_id) = comment.attribute("authorId") {
                    let index: usize = author_id.parse().unwrap();
                    assert!(
                        index < author_count,
                        "authorId {index} out of bounds ({author_count}) in {comments_part}"
                    );
                }
            }

            let vml_xml = std::str::from_utf8(parts.get(vml_part).unwrap()).unwrap();
            let vml_doc = roxmltree::Document::parse(vml_xml).unwrap();
            let mut shape_ids = HashSet::new();
            for node in vml_doc.descendants().filter(|node| node.is_element()) {
                if let Some(id) = node.attribute("id") {
                    assert!(
                        shape_ids.insert(id.to_string()),
                        "duplicate VML id {id} in {vml_part}"
                    );
                }
            }
            let shapetypes = vml_doc
                .root_element()
                .children()
                .filter(|node| {
                    node.has_tag_name((VML_NS, "shapetype"))
                        && (node.attribute((OFFICE_NS, "spt")) == Some("202")
                            || node.attribute("id") == Some("_x0000_t202"))
                })
                .count();
            assert!(
                shapetypes <= 1,
                "multiple note shapetypes ({shapetypes}) in {vml_part}"
            );
            if !comment_cells.is_empty() {
                assert_eq!(shapetypes, 1, "missing note shapetype in {vml_part}");
            }

            let mut shape_cells = HashSet::new();
            for shape in vml_doc
                .root_element()
                .children()
                .filter(|node| node.has_tag_name((VML_NS, "shape")))
            {
                let Some(client) = shape
                    .children()
                    .find(|node| node.has_tag_name((EXCEL_NS, "ClientData")))
                else {
                    continue;
                };
                if client.attribute("ObjectType") != Some("Note") {
                    continue;
                }
                let row: u32 = client
                    .children()
                    .find(|node| node.has_tag_name((EXCEL_NS, "Row")))
                    .unwrap()
                    .text()
                    .unwrap()
                    .trim()
                    .parse()
                    .unwrap();
                let col: u16 = client
                    .children()
                    .find(|node| node.has_tag_name((EXCEL_NS, "Column")))
                    .unwrap()
                    .text()
                    .unwrap()
                    .trim()
                    .parse()
                    .unwrap();
                let cell = CellPos::new(RowIdx::new(row).unwrap(), ColIdx::new(col).unwrap());
                assert!(
                    shape_cells.insert(cell),
                    "duplicate VML note shape for {cell} in {vml_part}"
                );
                if let Some(anchor_node) = client
                    .children()
                    .find(|node| node.has_tag_name((EXCEL_NS, "Anchor")))
                {
                    let nums: Vec<u32> = anchor_node
                        .text()
                        .unwrap()
                        .split(',')
                        .map(|n| n.trim().parse().unwrap())
                        .collect();
                    assert_eq!(nums.len(), 8, "anchor must have 8 numbers: {nums:?}");
                    assert!(nums[0] <= nums[4] && nums[4] <= u32::from(ColIdx::LAST.get()));
                    assert!(nums[2] <= nums[6] && nums[6] <= RowIdx::LAST.get());
                }
            }
            assert_eq!(
                comment_cells, shape_cells,
                "comments and VML note shapes do not match 1-to-1 for {sheet_part}"
            );
        }
    }
}

fn plain_xlsx(path: &Path, sheets: usize) {
    let mut source = rust_xlsxwriter::Workbook::new();
    for index in 0..sheets {
        let sheet = source.add_worksheet();
        sheet.write_number(0, 0, (index + 1) as f64 * 10.0).unwrap();
        sheet.write_string(0, 1, "alpha").unwrap();
        sheet.write_number(1, 0, 5.0).unwrap();
        sheet.write_string(1, 1, "beta").unwrap();
        sheet.write_number(2, 0, 15.0).unwrap();
        sheet.write_string(2, 1, "gamma").unwrap();
    }
    source.save(path).unwrap();
}

fn authored_summary(
    book: &Workbook,
    sheet: SheetId,
) -> Vec<(CellPos, Option<String>, String, bool)> {
    book.cell_notes(sheet)
        .unwrap()
        .iter()
        .map(|note| {
            (
                note.at,
                note.author.as_deref().map(str::to_string),
                note.text.to_string(),
                note.styled,
            )
        })
        .collect()
}

fn assert_both_readers_agree(
    path: &Path,
    sheet: SheetId,
    expected: &[(CellPos, Option<String>, String, bool)],
) {
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let opened = open_xlsx_with(path, reader).unwrap();
        assert_eq!(
            authored_summary(&opened.workbook, sheet),
            expected,
            "{reader:?}"
        );
    }
}

fn write_custom_sheet_fixture(
    path: &Path,
    sheet_suffix: &str,
    extra_rels: &str,
    extra_parts: &[(&str, &str)],
    with_table: bool,
) {
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    sheet.write_number(0, 0, 1.0).unwrap();
    sheet.write_string(0, 1, "one").unwrap();
    if with_table {
        let table = rust_xlsxwriter::Table::new();
        sheet.add_table(3, 0, 5, 1, &table).unwrap();
    }
    let base = source.save_to_buffer().unwrap();

    let mut archive = zip::ZipArchive::new(Cursor::new(base)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::FileOptions::default();
    let mut existing_rels = None;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().to_string();
        let mut body = Vec::new();
        entry.read_to_end(&mut body).unwrap();
        if name.eq_ignore_ascii_case("xl/worksheets/_rels/sheet1.xml.rels") {
            existing_rels = Some(String::from_utf8(body).unwrap());
            continue;
        }
        if name == "xl/worksheets/sheet1.xml" && !sheet_suffix.is_empty() {
            let mut xml = String::from_utf8(body).unwrap();
            if !xml.contains("xmlns:r=") {
                xml = xml.replacen(
                    "<worksheet",
                    r#"<worksheet xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#,
                    1,
                );
            }
            if let Some(table_pos) = xml.find("<tableParts") {
                xml.insert_str(table_pos, sheet_suffix);
            } else {
                xml = xml.replacen("</worksheet>", &format!("{sheet_suffix}</worksheet>"), 1);
            }
            body = xml.into_bytes();
        }
        if name == "[Content_Types].xml"
            && extra_parts.iter().any(|(part, _)| part.ends_with(".vml"))
        {
            let mut xml = String::from_utf8(body).unwrap();
            if !xml.contains(r#"Extension="vml""#) {
                xml = xml.replacen(
                    "<Override",
                    r#"<Default Extension="vml" ContentType="application/vnd.openxmlformats-officedocument.vmlDrawing"/><Override"#,
                    1,
                );
            }
            for (part, _) in extra_parts {
                if part.ends_with(".xml") && part.contains("comments") {
                    xml = xml.replacen(
                        "</Types>",
                        &format!(
                            r#"<Override PartName="/{part}" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml"/></Types>"#
                        ),
                        1,
                    );
                }
            }
            body = xml.into_bytes();
        }
        out.start_file(name, options).unwrap();
        out.write_all(&body).unwrap();
    }
    if !extra_rels.is_empty() || existing_rels.is_some() {
        let rels = match existing_rels {
            Some(existing) => existing.replacen(
                "</Relationships>",
                &format!("{extra_rels}</Relationships>"),
                1,
            ),
            None => format!(
                concat!(
                    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
                    r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
                    "{}</Relationships>",
                ),
                extra_rels
            ),
        };
        out.start_file("xl/worksheets/_rels/sheet1.xml.rels", options)
            .unwrap();
        out.write_all(rels.as_bytes()).unwrap();
    }
    for (name, body) in extra_parts {
        out.start_file(*name, options).unwrap();
        out.write_all(body.as_bytes()).unwrap();
    }
    std::fs::write(path, out.finish().unwrap().into_inner()).unwrap();
}

#[test]
fn add_note_validation_author_normalization_utf16_limit_and_undo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("existing.xlsx");
    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author><author>tc</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>existing</t></text></comment>"#,
        r#"<comment ref="B3" authorId="1"><text><t>[Threaded comment]&#10;placeholder</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &path,
        &Fixture {
            comments,
            vml_cells: &["A1", "B3"],
            threaded: Some(THREADED_B3),
            ..Fixture::default()
        },
    );

    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    book.set_input(SHEET, at("E5"), "redo-guard").unwrap();
    book.undo().unwrap();
    assert!(book.can_redo());
    assert_eq!(book.undo_depth(), 0);

    // Refused: NoteExists on plain note and threaded comment, empty text, unknown sheet.
    assert!(matches!(
        book.add_note(SHEET, at("A1"), Some("Bob"), "dup"),
        Err(EngineError::NoteExists)
    ));
    assert!(matches!(
        book.add_note(SHEET, at("B3"), Some("Bob"), "dup threaded"),
        Err(EngineError::NoteExists)
    ));
    assert!(matches!(
        book.add_note(SHEET, at("C1"), Some("Bob"), ""),
        Err(EngineError::Rejected(_))
    ));
    assert!(matches!(
        book.add_note(SheetId(9), at("C1"), Some("Bob"), "nope"),
        Err(EngineError::UnknownSheet(SheetId(9)))
    ));
    assert_eq!(book.undo_depth(), 0);
    assert!(book.can_redo());

    // Author normalization: trimmed, single-line, control chars -> space, max 255 chars, empty -> None.
    book.add_note(SHEET, at("C1"), Some("  \t\r\n  "), "blank author")
        .unwrap();
    assert_eq!(book.undo_depth(), 1);
    assert!(!book.can_redo());

    let long_author = format!("  line1\r\nline2\x01{}  ", "x".repeat(300));
    book.add_note(SHEET, at("C2"), Some(&long_author), "lineA\r\nlineB\rlineC")
        .unwrap();
    assert_eq!(book.undo_depth(), 2);

    let notes = book.cell_notes(SHEET).unwrap();
    let c1 = notes.iter().find(|n| n.at == at("C1")).unwrap();
    assert_eq!(c1.author, None);
    assert_eq!(c1.text.as_ref(), "blank author");
    assert!(!c1.styled);

    let c2 = notes.iter().find(|n| n.at == at("C2")).unwrap();
    let expected_author: String = format!("line1 line2 {}", "x".repeat(300))
        .chars()
        .take(255)
        .collect();
    assert_eq!(c2.author.as_deref(), Some(expected_author.as_str()));
    assert_eq!(c2.text.as_ref(), "lineA\nlineB\nlineC");
    assert!(!c2.styled);

    // UTF-16 32,767 limit including author line and without splitting surrogate pairs.
    let long_ascii = "a".repeat(32_770);
    book.add_note(SHEET, at("D1"), Some("Alice"), &long_ascii)
        .unwrap();
    let long_emoji = "😀".repeat(16_385);
    book.add_note(SHEET, at("D2"), None, &long_emoji).unwrap();

    let notes = book.cell_notes(SHEET).unwrap();
    let d1 = notes.iter().find(|n| n.at == at("D1")).unwrap();
    // "Alice:\n" is 7 UTF-16 units.
    assert_eq!(d1.text.encode_utf16().count(), 32_767 - 7);
    let d2 = notes.iter().find(|n| n.at == at("D2")).unwrap();
    assert_eq!(d2.text.chars().count(), 16_383);
    assert_eq!(d2.text.encode_utf16().count(), 32_766);

    // Undo and redo each step.
    book.undo().unwrap();
    assert!(
        book.cell_notes(SHEET)
            .unwrap()
            .iter()
            .all(|n| n.at != at("D2"))
    );
    book.redo().unwrap();
    assert!(
        book.cell_notes(SHEET)
            .unwrap()
            .iter()
            .any(|n| n.at == at("D2"))
    );

    // NotesNotSaved on standard reader when sheet already has display_notes.
    let mut standard = open_xlsx_with(&path, XlsxReader::IronCalc)
        .unwrap()
        .workbook;
    assert!(matches!(
        standard.add_note(SHEET, at("C1"), Some("Bob"), "nope"),
        Err(EngineError::NotesNotSaved)
    ));
    assert!(!standard.can_undo());

    // NotesUnreadable in both readers.
    let unread_path = dir.path().join("unread.xlsx");
    write_fixture(
        &unread_path,
        &Fixture {
            comments: concat!(
                r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
                r#"<authors><author>Alice</author></authors><commentList>"#,
                r#"<comment ref="A1" authorId="0"><text><t>one</t></text></comment>"#,
                r#"</commentList></comments>"#,
            ),
            vml_cells: &["A1"],
            with_foreign_shape: true,
            ..Fixture::default()
        },
    );
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut unread = open_xlsx_with(&unread_path, reader).unwrap().workbook;
        assert!(matches!(
            unread.add_note(SHEET, at("B1"), Some("Bob"), "x"),
            Err(EngineError::NotesUnreadable)
        ));
    }
}

#[test]
fn created_note_xml_format_author_dedup_and_roundtrip_both_readers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("format.xlsx");
    let mut book = Workbook::new_empty().unwrap();

    let tricky = "  line1\r\nline2 <&>\"' 😀 _x0041_ \x01  ";
    let expected_tricky = "  line1\nline2 <&>\"' 😀 _x0041_ \x01  ";
    book.add_note(SHEET, at("A1"), Some("Alice & Co"), tricky)
        .unwrap();
    book.add_note(SHEET, at("B2"), Some("Alice & Co"), "second by Alice")
        .unwrap();
    book.add_note(SHEET, at("C3"), None, "no author note")
        .unwrap();
    book.add_note(SHEET, at("D4"), None, "second no author")
        .unwrap();

    save_over(&book, &path);
    assert_valid_note_package(&path);

    let comments_xml = read_part(&path, "xl/comments1.xml");
    let doc = roxmltree::Document::parse(&comments_xml).unwrap();
    let authors: Vec<String> = doc
        .descendants()
        .filter(|n| n.has_tag_name((MAIN_NS, "author")))
        .map(|n| n.text().unwrap_or_default().to_string())
        .collect();
    // Deduplicated: one "Alice & Co" and one empty "".
    assert_eq!(authors, vec!["Alice & Co".to_string(), String::new()]);
    assert!(comments_xml.contains(r#"<rPr><b/><sz val="9"/><color indexed="81"/><rFont val="Tahoma"/><family val="2"/></rPr><t>Alice &amp; Co:</t>"#));
    assert!(comments_xml.contains(r#"<rPr><sz val="9"/><color indexed="81"/><rFont val="Tahoma"/><family val="2"/></rPr><t xml:space="preserve">&#xA;"#));

    let expected = vec![
        (
            at("A1"),
            Some("Alice & Co".to_string()),
            expected_tricky.to_string(),
            false,
        ),
        (
            at("B2"),
            Some("Alice & Co".to_string()),
            "second by Alice".to_string(),
            false,
        ),
        (at("C3"), None, "no author note".to_string(), false),
        (at("D4"), None, "second no author".to_string(), false),
    ];
    assert_both_readers_agree(&path, SHEET, &expected);
}

#[test]
fn operations_on_created_notes_match_read_notes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ops.xlsx");
    let mut book = Workbook::new_empty().unwrap();
    book.set_inputs(
        SHEET,
        at("A1"),
        &[
            vec!["30".to_string(), "thirty".to_string()],
            vec!["10".to_string(), "ten".to_string()],
            vec!["10".to_string(), "ten".to_string()],
            vec!["20".to_string(), "twenty".to_string()],
        ],
    )
    .unwrap();
    book.add_sheet().unwrap();

    book.add_note(SHEET, at("A1"), Some("Alice"), "n30")
        .unwrap();
    book.add_note(SHEET, at("A2"), None, "n10a").unwrap();
    book.add_note(SHEET, at("A3"), None, "n10b").unwrap();
    book.add_note(SHEET, at("A4"), Some("Bob"), "n20").unwrap();

    // Edit and undo/redo.
    assert_eq!(
        book.set_note_text(SHEET, at("A1"), "n30-edited").unwrap(),
        NoteEdit::Written
    );
    book.undo().unwrap();
    assert_eq!(book.cell_notes(SHEET).unwrap()[0].text.as_ref(), "n30");
    book.redo().unwrap();
    assert_eq!(
        book.cell_notes(SHEET).unwrap()[0].text.as_ref(),
        "n30-edited"
    );

    // Insert/delete rows & columns.
    book.insert_rows(SHEET, RowIdx::new(0).unwrap(), 1).unwrap();
    assert_eq!(book.cell_notes(SHEET).unwrap()[0].at, at("A2"));
    book.delete_rows(SHEET, RowIdx::new(0).unwrap(), 1).unwrap();
    assert_eq!(book.cell_notes(SHEET).unwrap()[0].at, at("A1"));
    book.insert_columns(SHEET, ColIdx::new(0).unwrap(), 1)
        .unwrap();
    assert_eq!(book.cell_notes(SHEET).unwrap()[0].at, at("B1"));
    book.delete_columns(SHEET, ColIdx::new(0).unwrap(), 1)
        .unwrap();
    assert_eq!(book.cell_notes(SHEET).unwrap()[0].at, at("A1"));

    // Remove Duplicates removes row 3 (duplicate 10) and shifts A4 -> A3.
    let removed = book
        .remove_duplicate_rows(
            SHEET,
            range("A1:B4"),
            HeaderRow::Absent,
            &[ColIdx::new(0).unwrap()],
        )
        .unwrap();
    assert_eq!(removed.removed, 1);
    assert_eq!(
        note_summary(&book, SHEET),
        vec![
            (at("A1"), NoteKind::Note, "n30-edited".to_string()),
            (at("A2"), NoteKind::Note, "n10a".to_string()),
            (at("A3"), NoteKind::Note, "n20".to_string()),
        ]
    );

    // Sort ascending puts 10 at A1, 20 at A2, 30 at A3.
    book.sort(SHEET, range("A1:B3"), ColIdx::new(0).unwrap(), false)
        .unwrap();
    assert_eq!(
        note_summary(&book, SHEET),
        vec![
            (at("A1"), NoteKind::Note, "n10a".to_string()),
            (at("A2"), NoteKind::Note, "n20".to_string()),
            (at("A3"), NoteKind::Note, "n30-edited".to_string()),
        ]
    );

    // Duplicate sheet drops notes just like read notes.
    book.duplicate_sheet(SHEET).unwrap();
    assert!(book.cell_notes(SheetId(1)).unwrap().is_empty());
    book.undo().unwrap();

    // Delete sheet + undo restores created notes.
    book.delete_sheet(SHEET).unwrap();
    assert!(book.cell_notes(SHEET).unwrap().is_empty());
    book.undo().unwrap();
    assert_eq!(book.cell_notes(SHEET).unwrap().len(), 3);

    // Delete note + undo.
    assert_eq!(
        book.delete_notes(SHEET, &[range("A2")]).unwrap(),
        NotesDeleted {
            deleted: vec![at("A2")],
            threads_kept: 0,
        }
    );
    assert_eq!(book.cell_notes(SHEET).unwrap().len(), 2);
    book.undo().unwrap();
    assert_eq!(book.cell_notes(SHEET).unwrap().len(), 3);

    // Abandoned edit group rolls back created notes cleanly.
    let depth = book.undo_depth();
    let rolled_back = book.as_one_undo_step_or_nothing(|book| {
        book.add_note(SHEET, at("D4"), Some("Temp"), "rolled back")?;
        Err::<(), _>(EngineError::Rejected("abort".to_string()))
    });
    assert!(rolled_back.is_err());
    assert_eq!(book.undo_depth(), depth);
    assert!(
        book.cell_notes(SHEET)
            .unwrap()
            .iter()
            .all(|n| n.at != at("D4"))
    );

    // Recovery copy preserves created notes.
    let copy_path = dir.path().join("recovery.xlsx");
    let copy_snap = book.save_snapshot(&copy_path, SaveTarget::Copy).unwrap();
    save_xlsx(copy_snap).unwrap();
    assert_valid_note_package(&copy_path);
    let recovered = open_xlsx(&copy_path).unwrap().workbook;
    assert_eq!(note_summary(&recovered, SHEET), note_summary(&book, SHEET));

    // Hibernation and wake preserve created notes and undo/redo.
    let dump = dir.path().join("book.zkh");
    let kept = book.hibernate(&dump).unwrap();
    let mut woken = Workbook::wake(&dump, &kept).unwrap();
    assert_eq!(note_summary(&woken, SHEET), note_summary(&book, SHEET));
    woken.undo().unwrap(); // undoes sort
    assert_eq!(
        note_summary(&woken, SHEET)[0],
        (at("A1"), NoteKind::Note, "n30-edited".to_string())
    );
    woken.redo().unwrap();
    assert_eq!(
        note_summary(&woken, SHEET)[0],
        (at("A1"), NoteKind::Note, "n10a".to_string())
    );

    // Undo history weight accounts for created notes and limit drops old steps.
    let before_bytes = woken.undo_history_bytes();
    woken
        .add_note(SHEET, at("F1"), Some("Heavy"), &"Z".repeat(4096))
        .unwrap();
    woken.add_note(SHEET, at("F2"), None, "small").unwrap();
    assert!(woken.undo_history_bytes() > before_bytes);
    woken.limit_undo_history(1);
    woken.add_note(SHEET, at("F3"), None, "drops old").unwrap();
    assert!(woken.dropped_undo_steps() > 0);

    save_over(&woken, &path);
    assert_valid_note_package(&path);
}

#[test]
fn save_existing_comments_and_vml_keeps_neighbours_byte_for_byte() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("4a.xlsx");
    let neighbour = concat!(
        r#"<comment ref="A1" authorId="0" shapeId="0" xr:uid="{AA}">"#,
        r#"<text><r><rPr><b/></rPr><t>kept neighbour</t></r></text></comment>"#,
    );
    let comments = format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" "#,
            r#"xmlns:xr="http://schemas.microsoft.com/office/spreadsheetml/2014/revision">"#,
            r#"<authors><author>Alice</author></authors><commentList>{}</commentList></comments>"#,
        ),
        neighbour
    );
    write_fixture(
        &path,
        &Fixture {
            with_form_control: true,
            comments: &comments,
            vml_cells: &["A1"],
            ..Fixture::default()
        },
    );

    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    book.add_note(SHEET, at("C3"), Some("Alice"), "added beside")
        .unwrap();
    save_over(&book, &path);

    let saved_comments = read_part(&path, "xl/comments1.xml");
    assert!(saved_comments.contains(neighbour), "{saved_comments}");
    let saved_vml = read_part(&path, "xl/drawings/vmlDrawing1.vml");
    assert!(saved_vml.contains(r#"ObjectType="Button""#), "{saved_vml}");
    assert_eq!(saved_vml.matches(r#"ObjectType="Note""#).count(), 2);

    assert_both_readers_agree(
        &path,
        SHEET,
        &[
            (at("A1"), None, "kept neighbour".to_string(), true),
            (
                at("C3"),
                Some("Alice".to_string()),
                "added beside".to_string(),
                false,
            ),
        ],
    );
}

#[test]
fn save_patch_without_notes_avoids_taken_parts_and_keeps_existing_rels() {
    let dir = tempfile::tempdir().unwrap();

    // 1. Sheet with no .rels at all.
    let bare_path = dir.path().join("4b-bare.xlsx");
    plain_xlsx(&bare_path, 1);
    let mut bare = open_xlsx_with(&bare_path, XlsxReader::Fast)
        .unwrap()
        .workbook;
    bare.add_note(SHEET, at("B2"), Some("Alice"), "first on bare")
        .unwrap();
    save_over(&bare, &bare_path);
    assert_valid_note_package(&bare_path);
    assert_both_readers_agree(
        &bare_path,
        SHEET,
        &[(
            at("B2"),
            Some("Alice".to_string()),
            "first on bare".to_string(),
            false,
        )],
    );

    // 2. Sheet with existing table .rels AND unmodeled xl/comments1.xml & vmlDrawing1.vml in archive.
    let busy_path = dir.path().join("4b-busy.xlsx");
    write_custom_sheet_fixture(
        &busy_path,
        "",
        "",
        &[
            ("xl/comments1.xml", "<comments/>"),
            ("xl/drawings/vmlDrawing1.vml", "<xml/>"),
        ],
        true,
    );
    let mut busy = open_xlsx_with(&busy_path, XlsxReader::Fast)
        .unwrap()
        .workbook;
    busy.add_note(SHEET, at("A1"), Some("Bob"), "avoids taken")
        .unwrap();
    save_over(&busy, &busy_path);
    assert_valid_note_package(&busy_path);

    // Must preserve unmodeled parts and allocate comments2 / vmlDrawing2.
    assert_eq!(read_part(&busy_path, "xl/comments1.xml"), "<comments/>");
    assert_eq!(
        read_part(&busy_path, "xl/drawings/vmlDrawing1.vml"),
        "<xml/>"
    );
    assert!(read_part(&busy_path, "xl/comments2.xml").contains("avoids taken"));
    assert!(read_part(&busy_path, "xl/drawings/vmlDrawing2.vml").contains(r#"ObjectType="Note""#));
    let rels = read_part(&busy_path, "xl/worksheets/_rels/sheet1.xml.rels");
    assert!(rels.contains("table1.xml"), "{rels}");
    assert!(rels.contains("comments2.xml"), "{rels}");
    assert!(rels.contains("vmlDrawing2.vml"), "{rels}");
    assert_both_readers_agree(
        &busy_path,
        SHEET,
        &[(
            at("A1"),
            Some("Bob".to_string()),
            "avoids taken".to_string(),
            false,
        )],
    );
}

#[test]
fn save_new_workbook_full_save_and_to_xlsx() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("4c-new.xlsx");
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, at("A1"), "42").unwrap();
    book.add_note(SHEET, at("A1"), Some("Alice"), "on new book")
        .unwrap();

    // to_xlsx writes a valid package with the note.
    let bytes = book.to_xlsx().unwrap();
    assert_valid_note_package_bytes(&bytes);
    let from_bytes_path = dir.path().join("4c-bytes.xlsx");
    std::fs::write(&from_bytes_path, &bytes).unwrap();
    assert_both_readers_agree(
        &from_bytes_path,
        SHEET,
        &[(
            at("A1"),
            Some("Alice".to_string()),
            "on new book".to_string(),
            false,
        )],
    );

    // Full save via save_snapshot.
    save_over(&book, &path);
    assert_valid_note_package(&path);
    assert_both_readers_agree(
        &path,
        SHEET,
        &[(
            at("A1"),
            Some("Alice".to_string()),
            "on new book".to_string(),
            false,
        )],
    );

    // Forced full save after opening an existing workbook (delete sheet + undo).
    let forced_path = dir.path().join("4c-forced.xlsx");
    plain_xlsx(&forced_path, 2);
    let mut opened = open_xlsx_with(&forced_path, XlsxReader::Fast)
        .unwrap()
        .workbook;
    opened
        .add_note(SHEET, at("B1"), None, "survives full save")
        .unwrap();
    opened.delete_sheet(SECOND).unwrap();
    opened.undo().unwrap();
    save_over(&opened, &forced_path);
    assert_valid_note_package(&forced_path);
    assert_both_readers_agree(
        &forced_path,
        SHEET,
        &[(at("B1"), None, "survives full save".to_string(), false)],
    );
}

#[test]
fn save_several_sheets_get_first_note_in_one_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("4d-multi.xlsx");
    plain_xlsx(&path, 2);
    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    let third = book.add_sheet().unwrap();

    book.add_note(SHEET, at("A1"), Some("Alice"), "sheet1 note")
        .unwrap();
    book.add_note(SECOND, at("B2"), Some("Bob"), "sheet2 note")
        .unwrap();
    book.add_note(third, at("C3"), None, "sheet3 note").unwrap();

    save_over(&book, &path);
    assert_valid_note_package(&path);

    let types_xml = read_part(&path, "[Content_Types].xml");
    assert_eq!(types_xml.matches(r#"Extension="vml""#).count(), 1);
    assert_both_readers_agree(
        &path,
        SHEET,
        &[(
            at("A1"),
            Some("Alice".to_string()),
            "sheet1 note".to_string(),
            false,
        )],
    );
    assert_both_readers_agree(
        &path,
        SECOND,
        &[(
            at("B2"),
            Some("Bob".to_string()),
            "sheet2 note".to_string(),
            false,
        )],
    );
    assert_both_readers_agree(
        &path,
        third,
        &[(at("C3"), None, "sheet3 note".to_string(), false)],
    );
}

#[test]
fn save_repeated_saves_and_deleting_all_notes_before_and_after_save() {
    let dir = tempfile::tempdir().unwrap();

    // Delete all notes before first save -> no comments/VML parts written.
    let before_path = dir.path().join("4e-before.xlsx");
    plain_xlsx(&before_path, 1);
    let mut before = open_xlsx_with(&before_path, XlsxReader::Fast)
        .unwrap()
        .workbook;
    before
        .add_note(SHEET, at("A1"), Some("Alice"), "ephemeral")
        .unwrap();
    before.delete_notes(SHEET, &[range("A1")]).unwrap();
    save_over(&before, &before_path);
    assert_valid_note_package(&before_path);
    assert!(!read_part(&before_path, "xl/worksheets/sheet1.xml").contains("legacyDrawing"));
    assert_both_readers_agree(&before_path, SHEET, &[]);

    // Multi-save cycle: add -> Save 1 -> cell-only edit (Rows) -> Save 2 -> freeze (Whole unchanged notes) ->
    // Save 3 -> add + edit + delete -> Save 4 -> delete all -> Save 5 -> undo delete -> Save 6 ->
    // undo back to empty -> Save 7.
    let path = dir.path().join("4e-cycle.xlsx");
    plain_xlsx(&path, 1);
    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;

    book.add_note(SHEET, at("A1"), Some("Alice"), "one")
        .unwrap();
    save_over(&book, &path);
    assert_valid_note_package(&path);

    // Cell-only edit triggers row patch, keeping allocated notes intact.
    book.set_input(SHEET, at("D4"), "cell edit").unwrap();
    save_over(&book, &path);
    assert_valid_note_package(&path);
    assert_both_readers_agree(
        &path,
        SHEET,
        &[(
            at("A1"),
            Some("Alice".to_string()),
            "one".to_string(),
            false,
        )],
    );

    // Freeze panes triggers whole sheet rewrite while notes did not move.
    book.set_frozen(SHEET, 1, 0).unwrap();
    save_over(&book, &path);
    assert_valid_note_package(&path);
    assert_both_readers_agree(
        &path,
        SHEET,
        &[(
            at("A1"),
            Some("Alice".to_string()),
            "one".to_string(),
            false,
        )],
    );

    // Second save with add, edit, delete.
    book.add_note(SHEET, at("B2"), Some("Bob"), "two").unwrap();
    book.set_note_text(SHEET, at("A1"), "one-edited").unwrap();
    book.add_note(SHEET, at("C3"), None, "three").unwrap();
    book.delete_notes(SHEET, &[range("B2")]).unwrap();
    save_over(&book, &path);
    assert_valid_note_package(&path);
    assert_both_readers_agree(
        &path,
        SHEET,
        &[
            (
                at("A1"),
                Some("Alice".to_string()),
                "one-edited".to_string(),
                false,
            ),
            (at("C3"), None, "three".to_string(), false),
        ],
    );

    // Delete all notes after save -> valid package with empty comments & VML.
    book.delete_notes(SHEET, &[range("A1:C3")]).unwrap();
    save_over(&book, &path);
    assert_valid_note_package(&path);
    assert_both_readers_agree(&path, SHEET, &[]);

    // Undo deletion and save again -> notes come back.
    book.undo().unwrap();
    save_over(&book, &path);
    assert_valid_note_package(&path);
    assert_both_readers_agree(
        &path,
        SHEET,
        &[
            (
                at("A1"),
                Some("Alice".to_string()),
                "one-edited".to_string(),
                false,
            ),
            (at("C3"), None, "three".to_string(), false),
        ],
    );

    // Add a fresh note after reopening a sheet whose notes were all deleted.
    book.delete_notes(SHEET, &[range("A1:C3")]).unwrap();
    save_over(&book, &path);
    let mut reopened = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    reopened
        .add_note(SHEET, at("E5"), Some("Cara"), "after empty reopen")
        .unwrap();
    save_over(&reopened, &path);
    assert_valid_note_package(&path);
    assert_both_readers_agree(
        &path,
        SHEET,
        &[(
            at("E5"),
            Some("Cara".to_string()),
            "after empty reopen".to_string(),
            false,
        )],
    );
}

#[test]
fn save_form_controls_refused_and_legacy_drawing_hf_handled() {
    let dir = tempfile::tempdir().unwrap();

    // Form control legacyDrawing without comments is refused, never losing the button.
    let ctrl_path = dir.path().join("4f-ctrl.xlsx");
    write_custom_sheet_fixture(
        &ctrl_path,
        r#"<legacyDrawing r:id="rId1"/>"#,
        r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing" Target="../drawings/vmlDrawing1.vml"/>"#,
        &[("xl/drawings/vmlDrawing1.vml", BUTTON_ONLY_VML)],
        false,
    );
    let mut ctrl = open_xlsx_with(&ctrl_path, XlsxReader::Fast)
        .unwrap()
        .workbook;
    assert!(matches!(
        ctrl.takes_new_notes(SHEET),
        Err(EngineError::NotesBesideControls)
    ));
    assert!(matches!(
        ctrl.add_note(SHEET, at("A1"), Some("Alice"), "cannot share"),
        Err(EngineError::NotesBesideControls)
    ));
    assert!(!ctrl.can_undo());
    ctrl.set_input(SHEET, at("A2"), "edited").unwrap();
    save_over(&ctrl, &ctrl_path);
    assert_eq!(
        read_part(&ctrl_path, "xl/drawings/vmlDrawing1.vml"),
        BUTTON_ONLY_VML
    );

    // legacyDrawingHF (header picture) without comments allows adding a note cleanly.
    let hf_path = dir.path().join("4f-hf.xlsx");
    write_custom_sheet_fixture(
        &hf_path,
        r#"<legacyDrawingHF r:id="rId1"/>"#,
        r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing" Target="../drawings/vmlDrawing1.vml"/>"#,
        &[("xl/drawings/vmlDrawing1.vml", HEADER_PICTURE_VML)],
        false,
    );
    let mut hf = open_xlsx_with(&hf_path, XlsxReader::Fast).unwrap().workbook;
    hf.add_note(SHEET, at("B2"), Some("Alice"), "with header pic")
        .unwrap();
    save_over(&hf, &hf_path);
    assert_valid_note_package(&hf_path);
    assert_eq!(
        read_part(&hf_path, "xl/drawings/vmlDrawing1.vml"),
        HEADER_PICTURE_VML
    );
    let sheet_xml = read_part(&hf_path, "xl/worksheets/sheet1.xml");
    let legacy_at = sheet_xml.find("<legacyDrawing ").unwrap();
    let hf_at = sheet_xml.find("<legacyDrawingHF ").unwrap();
    assert!(legacy_at < hf_at, "{sheet_xml}");
    assert_both_readers_agree(
        &hf_path,
        SHEET,
        &[(
            at("B2"),
            Some("Alice".to_string()),
            "with header pic".to_string(),
            false,
        )],
    );
}

#[test]
fn save_vml_shape_hidden_and_edge_cell_anchors() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("4g-edges.xlsx");
    let mut book = Workbook::new_empty().unwrap();
    let cells = ["A1", "B3", "XFA1", "XFB1", "XFD1", "A1048576", "XFD1048576"];
    for cell in cells {
        book.add_note(SHEET, at(cell), Some("Alice"), cell).unwrap();
    }
    save_over(&book, &path);
    assert_valid_note_package(&path);

    let vml = read_part(&path, "xl/drawings/vmlDrawing1.vml");
    assert!(!vml.contains("Visible"), "{vml}");
    assert_eq!(vml.matches("visibility:hidden").count(), cells.len());
    let doc = roxmltree::Document::parse(&vml).unwrap();
    for shape in doc
        .root_element()
        .children()
        .filter(|n| n.has_tag_name((VML_NS, "shape")))
    {
        let client = shape
            .children()
            .find(|n| n.has_tag_name((EXCEL_NS, "ClientData")))
            .unwrap();
        let anchor: Vec<u32> = client
            .children()
            .find(|n| n.has_tag_name((EXCEL_NS, "Anchor")))
            .unwrap()
            .text()
            .unwrap()
            .split(',')
            .map(|n| n.trim().parse().unwrap())
            .collect();
        assert_eq!(anchor[4] - anchor[0], 2, "width 2 cols: {anchor:?}");
        assert_eq!(anchor[6] - anchor[2], 4, "height 4 rows: {anchor:?}");
    }

    let expected: Vec<_> = {
        let mut list: Vec<_> = cells
            .iter()
            .map(|cell| (at(cell), Some("Alice".to_string()), cell.to_string(), false))
            .collect();
        list.sort_by_key(|(pos, _, _, _)| (pos.row, pos.col));
        list
    };
    assert_both_readers_agree(&path, SHEET, &expected);
}

#[test]
fn loss_warnings_and_standard_ironcalc_reader_on_sheet_without_notes() {
    let dir = tempfile::tempdir().unwrap();

    // 1. Standard (IronCalc) reader on a file WITHOUT notes can add a note and save it without warning.
    let plain_path = dir.path().join("ironcalc-plain.xlsx");
    plain_xlsx(&plain_path, 1);
    let mut standard = open_xlsx_with(&plain_path, XlsxReader::IronCalc)
        .unwrap()
        .workbook;
    standard
        .add_note(SHEET, at("A1"), Some("Alice"), "via ironcalc")
        .unwrap();
    assert!(standard.saves_notes(SHEET));
    let snap = standard
        .save_snapshot(&plain_path, SaveTarget::Document)
        .unwrap();
    assert!(!snap.dropped().contains(&Unsupported::Comments));
    assert!(!snap.dropped().contains(&Unsupported::Images));
    save_xlsx(snap).unwrap();
    assert_valid_note_package(&plain_path);
    assert_both_readers_agree(
        &plain_path,
        SHEET,
        &[(
            at("A1"),
            Some("Alice".to_string()),
            "via ironcalc".to_string(),
            false,
        )],
    );

    // 2. After Save 1 on Fast reader, unshown_unsupported hides Comments and note-only Images.
    let fast_path = dir.path().join("fast-unshown.xlsx");
    plain_xlsx(&fast_path, 1);
    let mut fast = open_xlsx_with(&fast_path, XlsxReader::Fast)
        .unwrap()
        .workbook;
    fast.add_note(SHEET, at("A1"), Some("Alice"), "hello")
        .unwrap();
    assert!(
        fast.unshown_unsupported(&[Unsupported::Comments])
            .is_empty()
    );
    save_over(&fast, &fast_path);
    assert!(
        fast.unshown_unsupported(&[Unsupported::Comments, Unsupported::Images])
            .is_empty()
    );
    let reopened = open_xlsx(&fast_path).unwrap();
    assert!(
        reopened
            .workbook
            .unshown_unsupported(&reopened.unsupported)
            .is_empty()
    );

    // 3. Forced full save of a file with plain notes does NOT report Comments or Images as dropped.
    let full_path = dir.path().join("full-no-loss.xlsx");
    write_fixture(
        &full_path,
        &Fixture {
            second_sheet: true,
            comments: concat!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
                r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
                r#"<authors><author>Alice</author></authors><commentList>"#,
                r#"<comment ref="A1" authorId="0"><text><t>existing</t></text></comment>"#,
                r#"</commentList></comments>"#,
            ),
            vml_cells: &["A1"],
            ..Fixture::default()
        },
    );
    let mut full_book = open_xlsx_with(&full_path, XlsxReader::Fast)
        .unwrap()
        .workbook;
    full_book
        .add_note(SHEET, at("B2"), Some("Bob"), "added")
        .unwrap();
    full_book.delete_sheet(SECOND).unwrap();
    full_book.undo().unwrap();
    let snap = full_book
        .save_snapshot(&full_path, SaveTarget::Document)
        .unwrap();
    assert!(snap.dropped().is_empty(), "{:?}", snap.dropped());
    save_xlsx(snap).unwrap();
    assert_valid_note_package(&full_path);

    // 4. IronCalc reader: Sheet1 has display notes (refused), Sheet2 has none (allowed and saved).
    let mixed_path = dir.path().join("ironcalc-mixed.xlsx");
    write_fixture(
        &mixed_path,
        &Fixture {
            second_sheet: true,
            comments: concat!(
                r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
                r#"<authors><author>Alice</author></authors><commentList>"#,
                r#"<comment ref="A1" authorId="0"><text><t>read only</t></text></comment>"#,
                r#"</commentList></comments>"#,
            ),
            vml_cells: &["A1"],
            ..Fixture::default()
        },
    );
    let mut mixed = open_xlsx_with(&mixed_path, XlsxReader::IronCalc)
        .unwrap()
        .workbook;
    assert!(matches!(
        mixed.add_note(SHEET, at("B2"), Some("Bob"), "blocked"),
        Err(EngineError::NotesNotSaved)
    ));
    mixed
        .add_note(SECOND, at("A1"), Some("Bob"), "allowed on sheet2")
        .unwrap();
    let out_mixed = dir.path().join("ironcalc-mixed-out.xlsx");
    let snap = mixed
        .save_snapshot(&out_mixed, SaveTarget::Document)
        .unwrap();
    // Sheet1's display notes ARE dropped, so Comments warning stays honest.
    assert!(snap.dropped().contains(&Unsupported::Comments));
    save_xlsx(snap).unwrap();
    assert_valid_note_package(&out_mixed);
    assert_both_readers_agree(
        &out_mixed,
        SECOND,
        &[(
            at("A1"),
            Some("Bob".to_string()),
            "allowed on sheet2".to_string(),
            false,
        )],
    );
}

#[test]
fn save_as_and_recovery_copy_preserve_created_notes() {
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("orig.xlsx");
    let saved_as = dir.path().join("other.xlsx");
    let recovery = dir.path().join("autosave.xlsx");
    plain_xlsx(&original, 1);

    let mut book = open_xlsx_with(&original, XlsxReader::Fast)
        .unwrap()
        .workbook;
    book.add_note(SHEET, at("A1"), Some("Alice"), "draft")
        .unwrap();

    // Recovery copy does not alter the document's saved slot.
    let copy_snap = book.save_snapshot(&recovery, SaveTarget::Copy).unwrap();
    assert!(copy_snap.dropped().is_empty());
    save_xlsx(copy_snap).unwrap();
    assert_valid_note_package(&recovery);

    // Save As to a new path writes the created notes and adopts the new path.
    save_over(&book, &saved_as);
    assert_valid_note_package(&saved_as);

    // Second save to the Save As path updates notes cleanly.
    book.add_note(SHEET, at("B2"), None, "after save as")
        .unwrap();
    save_over(&book, &saved_as);
    assert_valid_note_package(&saved_as);
    assert_both_readers_agree(
        &saved_as,
        SHEET,
        &[
            (
                at("A1"),
                Some("Alice".to_string()),
                "draft".to_string(),
                false,
            ),
            (at("B2"), None, "after save as".to_string(), false),
        ],
    );
}

#[derive(Clone, Debug)]
enum Op {
    Add {
        row: u32,
        col: u16,
        author: Option<&'static str>,
        text: &'static str,
    },
    Edit {
        row: u32,
        col: u16,
        text: &'static str,
    },
    Delete {
        r1: u32,
        c1: u16,
        r2: u32,
        c2: u16,
    },
    InsertRow(u32),
    DeleteRow(u32),
    InsertCol(u16),
    DeleteCol(u16),
    Sort {
        descending: bool,
    },
    Undo,
    Redo,
}

fn prop_op() -> impl Strategy<Value = Op> {
    let author = prop_oneof![Just(None), Just(Some("Alice")), Just(Some("Bob"))];
    let text = prop_oneof![
        Just("alpha"),
        Just("beta\ngamma"),
        Just("a & b <c>"),
        Just("😀 note"),
    ];
    prop_oneof![
        5 => (0u32..5, 0u16..4, author, text).prop_map(|(row, col, author, text)| Op::Add {
            row,
            col,
            author,
            text,
        }),
        3 => (0u32..5, 0u16..4, prop_oneof![Just(""), Just("edited"), Just("x\ny")]).prop_map(
            |(row, col, text)| Op::Edit { row, col, text }
        ),
        3 => (0u32..5, 0u16..4, 0u32..5, 0u16..4).prop_map(|(r1, c1, r2, c2)| Op::Delete {
            r1: r1.min(r2),
            c1: c1.min(c2),
            r2: r1.max(r2),
            c2: c1.max(c2),
        }),
        2 => (0u32..4).prop_map(Op::InsertRow),
        2 => (0u32..4).prop_map(Op::DeleteRow),
        2 => (0u16..3).prop_map(Op::InsertCol),
        2 => (0u16..3).prop_map(Op::DeleteCol),
        2 => any::<bool>().prop_map(|descending| Op::Sort { descending }),
        3 => Just(Op::Undo),
        2 => Just(Op::Redo),
    ]
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ModelState {
    notes: HashMap<CellPos, (Option<String>, String)>,
    cells: HashMap<CellPos, i32>,
}

impl ModelState {
    fn new(seed: bool) -> ModelState {
        let mut notes = HashMap::new();
        if seed {
            notes.insert(at("A1"), (Some("Alice".to_string()), "seed".to_string()));
        }
        let cells = HashMap::from([
            (pos(0, 0), 30),
            (pos(1, 0), 10),
            (pos(2, 0), 20),
            (pos(3, 0), 40),
        ]);
        ModelState { notes, cells }
    }

    fn summary(&self) -> Vec<(CellPos, Option<String>, String)> {
        let mut notes: Vec<_> = self
            .notes
            .iter()
            .map(|(pos, (author, text))| (*pos, author.clone(), text.clone()))
            .collect();
        notes.sort_by_key(|(pos, _, _)| (pos.row, pos.col));
        notes
    }
}

fn shift_map<V>(
    map: HashMap<CellPos, V>,
    move_pos: impl Fn(CellPos) -> Option<CellPos>,
) -> HashMap<CellPos, V> {
    map.into_iter()
        .filter_map(|(p, v)| Some((move_pos(p)?, v)))
        .collect()
}

fn model_notes_of(book: &Workbook) -> Vec<(CellPos, Option<String>, String)> {
    book.cell_notes(SHEET)
        .unwrap()
        .iter()
        .map(|n: &CellNote| {
            (
                n.at,
                n.author.as_deref().map(str::to_string),
                n.text.to_string(),
            )
        })
        .collect()
}

fn pos(row: u32, col: u16) -> CellPos {
    CellPos::new(RowIdx::new(row).unwrap(), ColIdx::new(col).unwrap())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    #[test]
    fn random_note_lifecycle_matches_model_and_reopens_identically_in_both_readers(
        start_kind in 0u8..3,
        ops in prop::collection::vec(prop_op(), 1..18),
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prop-create.xlsx");

        let mut book = match start_kind {
            0 => {
                let mut b = Workbook::new_empty().unwrap();
                for (row, val) in [(0, "30"), (1, "10"), (2, "20"), (3, "40")] {
                    b.set_input(SHEET, pos(row, 0), val).unwrap();
                }
                b
            }
            1 => {
                let mut b = Workbook::new_empty().unwrap();
                for (row, val) in [(0, "30"), (1, "10"), (2, "20"), (3, "40")] {
                    b.set_input(SHEET, pos(row, 0), val).unwrap();
                }
                save_over(&b, &path);
                open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook
            }
            _ => {
                let mut b = Workbook::new_empty().unwrap();
                for (row, val) in [(0, "30"), (1, "10"), (2, "20"), (3, "40")] {
                    b.set_input(SHEET, pos(row, 0), val).unwrap();
                }
                b.add_note(SHEET, at("A1"), Some("Alice"), "seed").unwrap();
                save_over(&b, &path);
                open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook
            }
        };

        let floor_depth = book.undo_depth();
        let mut model = ModelState::new(start_kind == 2);
        let mut undo_stack: Vec<ModelState> = Vec::new();
        let mut redo_stack: Vec<ModelState> = Vec::new();

        for op in ops {
            match op {
                Op::Add { row, col, author, text } => {
                    let cell = pos(row, col);
                    let res = book.add_note(SHEET, cell, author, text);
                    if model.notes.contains_key(&cell) {
                        prop_assert!(matches!(res, Err(EngineError::NoteExists)));
                    } else {
                        prop_assert!(res.is_ok(), "{res:?}");
                        undo_stack.push(model.clone());
                        redo_stack.clear();
                        model.notes.insert(
                            cell,
                            (author.map(str::to_string), text.to_string()),
                        );
                    }
                }
                Op::Edit { row, col, text } => {
                    let cell = pos(row, col);
                    let res = book.set_note_text(SHEET, cell, text);
                    match model.notes.get(&cell).cloned() {
                        None => prop_assert!(matches!(res, Err(EngineError::NoteGone))),
                        Some((author, current)) => {
                            let edit = res.unwrap();
                            if current == text {
                                prop_assert_eq!(edit, NoteEdit::Unchanged);
                            } else if text.is_empty() {
                                prop_assert_eq!(edit, NoteEdit::Deleted);
                                undo_stack.push(model.clone());
                                redo_stack.clear();
                                model.notes.remove(&cell);
                            } else {
                                prop_assert_eq!(edit, NoteEdit::Written);
                                undo_stack.push(model.clone());
                                redo_stack.clear();
                                model.notes.insert(cell, (author, text.to_string()));
                            }
                        }
                    }
                }
                Op::Delete { r1, c1, r2, c2 } => {
                    let area = zenkai_types::Range::new(pos(r1, c1), pos(r2, c2));
                    let outcome = book.delete_notes(SHEET, &[area]).unwrap();
                    let mut expected: Vec<CellPos> = model
                        .notes
                        .keys()
                        .copied()
                        .filter(|p| area.contains(*p))
                        .collect();
                    expected.sort_by_key(|p| (p.row, p.col));
                    prop_assert_eq!(&outcome.deleted, &expected);
                    if !expected.is_empty() {
                        undo_stack.push(model.clone());
                        redo_stack.clear();
                        for p in expected {
                            model.notes.remove(&p);
                        }
                    }
                }
                Op::InsertRow(at_row) => {
                    book.insert_rows(SHEET, RowIdx::new(at_row).unwrap(), 1)
                        .unwrap();
                    undo_stack.push(model.clone());
                    redo_stack.clear();
                    let shift = |p: CellPos| {
                        let r = if p.row.get() >= at_row {
                            p.row.get() + 1
                        } else {
                            p.row.get()
                        };
                        Some(CellPos::new(RowIdx::new(r)?, p.col))
                    };
                    model.notes = shift_map(std::mem::take(&mut model.notes), shift);
                    model.cells = shift_map(std::mem::take(&mut model.cells), shift);
                }
                Op::DeleteRow(at_row) => {
                    book.delete_rows(SHEET, RowIdx::new(at_row).unwrap(), 1)
                        .unwrap();
                    undo_stack.push(model.clone());
                    redo_stack.clear();
                    let shift = |p: CellPos| {
                        if p.row.get() == at_row {
                            return None;
                        }
                        let r = if p.row.get() > at_row {
                            p.row.get() - 1
                        } else {
                            p.row.get()
                        };
                        Some(CellPos::new(RowIdx::new(r)?, p.col))
                    };
                    model.notes = shift_map(std::mem::take(&mut model.notes), shift);
                    model.cells = shift_map(std::mem::take(&mut model.cells), shift);
                }
                Op::InsertCol(at_col) => {
                    book.insert_columns(SHEET, ColIdx::new(at_col).unwrap(), 1)
                        .unwrap();
                    undo_stack.push(model.clone());
                    redo_stack.clear();
                    let shift = |p: CellPos| {
                        let c = if p.col.get() >= at_col {
                            p.col.get() + 1
                        } else {
                            p.col.get()
                        };
                        Some(CellPos::new(p.row, ColIdx::new(c)?))
                    };
                    model.notes = shift_map(std::mem::take(&mut model.notes), shift);
                    model.cells = shift_map(std::mem::take(&mut model.cells), shift);
                }
                Op::DeleteCol(at_col) => {
                    book.delete_columns(SHEET, ColIdx::new(at_col).unwrap(), 1)
                        .unwrap();
                    undo_stack.push(model.clone());
                    redo_stack.clear();
                    let shift = |p: CellPos| {
                        if p.col.get() == at_col {
                            return None;
                        }
                        let c = if p.col.get() > at_col {
                            p.col.get() - 1
                        } else {
                            p.col.get()
                        };
                        Some(CellPos::new(p.row, ColIdx::new(c)?))
                    };
                    model.notes = shift_map(std::mem::take(&mut model.notes), shift);
                    model.cells = shift_map(std::mem::take(&mut model.cells), shift);
                }
                Op::Sort { descending } => {
                    let area = range("A1:D4");
                    let before_depth = book.undo_depth();
                    book.sort(SHEET, area, ColIdx::new(0).unwrap(), descending)
                        .unwrap();
                    let changed = book.undo_depth() > before_depth;
                    if changed {
                        let mut order: Vec<u32> = (0..4).collect();
                        order.sort_by(|&a, &b| {
                            match (model.cells.get(&pos(a, 0)), model.cells.get(&pos(b, 0))) {
                                (None, None) => std::cmp::Ordering::Equal,
                                (None, Some(_)) => std::cmp::Ordering::Greater,
                                (Some(_), None) => std::cmp::Ordering::Less,
                                (Some(x), Some(y)) => {
                                    if descending {
                                        y.cmp(x)
                                    } else {
                                        x.cmp(y)
                                    }
                                }
                            }
                        });
                        undo_stack.push(model.clone());
                        redo_stack.clear();
                        let move_row = |p: CellPos| {
                            if p.row.get() < 4 && p.col.get() < 4 {
                                let new_r = order
                                    .iter()
                                    .position(|&old_r| old_r == p.row.get())
                                    .unwrap() as u32;
                                Some(pos(new_r, p.col.get()))
                            } else {
                                Some(p)
                            }
                        };
                        model.notes = shift_map(std::mem::take(&mut model.notes), move_row);
                        model.cells = shift_map(std::mem::take(&mut model.cells), move_row);
                    }
                }
                Op::Undo => {
                    if let Some(prev) = undo_stack.pop() {
                        prop_assert!(book.undo_depth() > floor_depth);
                        book.undo().unwrap();
                        redo_stack.push(model);
                        model = prev;
                    }
                }
                Op::Redo => {
                    if let Some(next) = redo_stack.pop() {
                        book.redo().unwrap();
                        undo_stack.push(model);
                        model = next;
                    }
                }
            }
            prop_assert_eq!(model_notes_of(&book), model.summary());
        }

        // Save, validate package, and compare reopened notes under both readers.
        save_over(&book, &path);
        assert_valid_note_package(&path);
        let expected = model.summary();
        for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
            let reopened = open_xlsx_with(&path, reader).unwrap().workbook;
            prop_assert_eq!(&model_notes_of(&reopened), &expected);
        }

        // Second save after one more mutation (add or delete).
        if !model.notes.contains_key(&at("H8")) {
            book.add_note(SHEET, at("H8"), Some("Alice"), "second save")
                .unwrap();
            model
                .notes
                .insert(at("H8"), (Some("Alice".to_string()), "second save".to_string()));
        } else {
            book.delete_notes(SHEET, &[range("H8")]).unwrap();
            model.notes.remove(&at("H8"));
        }
        save_over(&book, &path);
        assert_valid_note_package(&path);
        let expected_after = model.summary();
        for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
            let reopened = open_xlsx_with(&path, reader).unwrap().workbook;
            prop_assert_eq!(&model_notes_of(&reopened), &expected_after);
        }
    }
}

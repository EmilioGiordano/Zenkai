use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::sync::Arc;

use zenkai_types::{CellNote, CellPos, ColIdx, NoteKind, Range, RowIdx, SheetId};

use crate::error::EngineError;
use crate::file::{open_xlsx, open_xlsx_with};
use crate::workbook::{Engine, Workbook};
use crate::xlsx_read::XlsxReader;

const SHEET: SheetId = SheetId(0);

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn note(a1: &str, author: Option<&str>, text: &str, kind: NoteKind) -> CellNote {
    CellNote {
        at: at(a1),
        author: author.map(str::to_string),
        text: text.to_string(),
        kind,
    }
}

fn base_sortable_xlsx() -> Vec<u8> {
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    for (row, (number, label)) in [(30.0, "thirty"), (10.0, "ten"), (20.0, "twenty")]
        .into_iter()
        .enumerate()
    {
        sheet.write_number(row as u32, 0, number).unwrap();
        sheet.write_string(row as u32, 1, label).unwrap();
    }
    source.save_to_buffer().unwrap()
}

fn vml_shape(id: u32, a1: &str) -> String {
    let pos = at(a1);
    format!(
        concat!(
            r##"<v:shape id="_x0000_s{}" type="#_x0000_t202" style='width:300pt'>"##,
            r#"<v:textbox><div style='text-align:left'></div></v:textbox>"#,
            r#"<x:ClientData ObjectType="Note"><x:Anchor>1, 2, 3, 4, 5, 6, 7, 8</x:Anchor>"#,
            r#"<x:Row>{}</x:Row><x:Column>{}</x:Column></x:ClientData></v:shape>"#,
        ),
        id,
        pos.row.get(),
        pos.col.get()
    )
}

fn vml_drawing(cells: &[&str]) -> String {
    let shapes: String = cells
        .iter()
        .enumerate()
        .map(|(index, a1)| vml_shape(1025 + index as u32, a1))
        .collect();
    format!(
        concat!(
            r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" "#,
            r#"xmlns:o="urn:schemas-microsoft-com:office:office" "#,
            r#"xmlns:x="urn:schemas-microsoft-com:office:excel">"#,
            r#"<o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="1"/></o:shapelayout>"#,
            r#"<v:shapetype id="_x0000_t202"/>{}</xml>"#,
        ),
        shapes
    )
}

fn write_xlsx_with_notes(path: &Path, comments: &str, vml: &str, threaded: Option<&str>) {
    let base = base_sortable_xlsx();
    let mut archive = zip::ZipArchive::new(Cursor::new(base)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::FileOptions::default();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().to_string();
        if name.eq_ignore_ascii_case("xl/worksheets/_rels/sheet1.xml.rels") {
            continue;
        }
        let mut body = Vec::new();
        entry.read_to_end(&mut body).unwrap();
        if name == "xl/worksheets/sheet1.xml" {
            let mut xml = String::from_utf8(body).unwrap();
            if !xml.contains("xmlns:r=") {
                xml = xml.replacen(
                    "<worksheet",
                    r#"<worksheet xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#,
                    1,
                );
            }
            xml = xml.replacen(
                "</worksheet>",
                r#"<legacyDrawing r:id="rId1"/></worksheet>"#,
                1,
            );
            body = xml.into_bytes();
        }
        out.start_file(name, options).unwrap();
        out.write_all(&body).unwrap();
    }
    let mut rels = String::from(concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing" Target="../drawings/vmlDrawing1.vml"/>"#,
        r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="../comments1.xml"/>"#,
    ));
    if threaded.is_some() {
        rels.push_str(
            r#"<Relationship Id="rId3" Type="http://schemas.microsoft.com/office/2017/10/relationships/threadedComment" Target="../threadedComments/threadedComment1.xml"/>"#,
        );
    }
    rels.push_str("</Relationships>");
    out.start_file("xl/worksheets/_rels/sheet1.xml.rels", options)
        .unwrap();
    out.write_all(rels.as_bytes()).unwrap();
    out.start_file("xl/comments1.xml", options).unwrap();
    out.write_all(comments.as_bytes()).unwrap();
    out.start_file("xl/drawings/vmlDrawing1.vml", options)
        .unwrap();
    out.write_all(vml.as_bytes()).unwrap();
    if let Some(threaded) = threaded {
        out.start_file("xl/threadedComments/threadedComment1.xml", options)
            .unwrap();
        out.write_all(threaded.as_bytes()).unwrap();
    }
    std::fs::write(path, out.finish().unwrap().into_inner()).unwrap();
}

const SAMPLE_COMMENTS: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
    r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
    r#"<authors><author>Alice</author><author>tc</author></authors><commentList>"#,
    r#"<comment ref="B3" authorId="1"><text><t>[Threaded comment]&#10;placeholder</t></text></comment>"#,
    r#"<comment ref="A3" authorId="0"><text><t>twenty note</t></text></comment>"#,
    r#"<comment ref="A1" authorId="0"><text><r><rPr><b/></rPr><t>Alice:</t></r><r><t xml:space="preserve">&#10;thirty note</t></r></text></comment>"#,
    r#"<comment ref="A2" authorId="0"><text><t>Alice:&#10;ten note</t></text></comment>"#,
    r#"</commentList></comments>"#,
);

const SAMPLE_THREADED: &str = concat!(
    r#"<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
    r#"<threadedComment ref="B3" id="{AA}"><text>reply</text></threadedComment>"#,
    r#"</ThreadedComments>"#,
);

fn expected_initial() -> Vec<CellNote> {
    vec![
        note("A1", Some("Alice"), "thirty note", NoteKind::Note),
        note("A2", Some("Alice"), "ten note", NoteKind::Note),
        note("A3", None, "twenty note", NoteKind::Note),
        note("B3", None, "", NoteKind::Threaded),
    ]
}

fn assert_follows_edits(book: &mut Workbook) {
    let initial = book.cell_notes(SHEET).unwrap();
    assert_eq!(&*initial, expected_initial().as_slice());

    book.set_input(SHEET, at("D1"), "unrelated").unwrap();
    let after_edit = book.cell_notes(SHEET).unwrap();
    assert!(Arc::ptr_eq(&initial, &after_edit));
    book.undo().unwrap();

    book.insert_rows(SHEET, RowIdx::new(1).unwrap(), 2).unwrap();
    assert_eq!(
        &*book.cell_notes(SHEET).unwrap(),
        [
            note("A1", Some("Alice"), "thirty note", NoteKind::Note),
            note("A4", Some("Alice"), "ten note", NoteKind::Note),
            note("A5", None, "twenty note", NoteKind::Note),
            note("B5", None, "", NoteKind::Threaded),
        ]
    );
    book.undo().unwrap();
    assert_eq!(
        &*book.cell_notes(SHEET).unwrap(),
        expected_initial().as_slice()
    );

    book.delete_rows(SHEET, RowIdx::new(1).unwrap(), 1).unwrap();
    assert_eq!(
        &*book.cell_notes(SHEET).unwrap(),
        [
            note("A1", Some("Alice"), "thirty note", NoteKind::Note),
            note("A2", None, "twenty note", NoteKind::Note),
            note("B2", None, "", NoteKind::Threaded),
        ]
    );
    book.undo().unwrap();
    assert_eq!(
        &*book.cell_notes(SHEET).unwrap(),
        expected_initial().as_slice()
    );

    let range = Range::parse_a1("A1:B3").unwrap();
    book.sort(SHEET, range, ColIdx::new(0).unwrap(), false)
        .unwrap();
    assert_eq!(
        &*book.cell_notes(SHEET).unwrap(),
        [
            note("A1", Some("Alice"), "ten note", NoteKind::Note),
            note("A2", None, "twenty note", NoteKind::Note),
            note("B2", None, "", NoteKind::Threaded),
            note("A3", Some("Alice"), "thirty note", NoteKind::Note),
        ]
    );
    book.undo().unwrap();
    assert_eq!(
        &*book.cell_notes(SHEET).unwrap(),
        expected_initial().as_slice()
    );
}

#[test]
fn cell_notes_follow_row_edits_sort_and_undo_on_fast_and_standard_readers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.xlsx");
    write_xlsx_with_notes(
        &path,
        SAMPLE_COMMENTS,
        &vml_drawing(&["A1", "A2", "A3", "B3"]),
        Some(SAMPLE_THREADED),
    );
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut opened = open_xlsx_with(&path, reader).unwrap();
        assert_follows_edits(&mut opened.workbook);
    }
}

#[test]
fn sheet_whose_notes_are_not_understood_returns_an_empty_list() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("unreadable_notes.xlsx");
    let broken_vml = vml_drawing(&["A1", "A2", "A3", "B3"]).replace("</xml>", "<v:rect/></xml>");
    write_xlsx_with_notes(&path, SAMPLE_COMMENTS, &broken_vml, Some(SAMPLE_THREADED));

    let mut fast = open_xlsx(&path).unwrap().workbook;
    assert!(fast.cell_notes(SHEET).unwrap().is_empty());
    let range = Range::parse_a1("A1:B3").unwrap();
    assert!(matches!(
        fast.sort(SHEET, range, ColIdx::new(0).unwrap(), false),
        Err(EngineError::NotesCannotMove)
    ));

    let mut standard = open_xlsx_with(&path, XlsxReader::IronCalc)
        .unwrap()
        .workbook;
    assert!(standard.cell_notes(SHEET).unwrap().is_empty());
    assert!(
        standard
            .sort(SHEET, range, ColIdx::new(0).unwrap(), false)
            .is_ok()
    );
}

#[test]
fn empty_and_missing_sheets_handle_cell_notes() {
    let book = Workbook::new_empty().unwrap();
    assert!(book.cell_notes(SHEET).unwrap().is_empty());
    assert!(matches!(
        book.cell_notes(SheetId(7)),
        Err(EngineError::UnknownSheet(SheetId(7)))
    ));
}
